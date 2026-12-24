//! Between the check at the door and the write lies time. Whoever is signed
//! out, removed or given another role meanwhile writes nothing any more that
//! gives access or sends what is here somewhere else.

use crate::testkit::{at_once, App, Person, Reply, SITE};
use axum::http::Method;
use serde_json::{json, Value};
use std::time::Duration;

/// Everything here that somebody gets in with, or that leaves for elsewhere.
const KEPT: &str = "SELECT json_array(
    (SELECT json_group_array(json_array(id, role)) FROM users),
    (SELECT count(*) FROM ai_connections), (SELECT count(*) FROM ai_codes),
    (SELECT count(*) FROM invites), (SELECT count(*) FROM password_resets),
    (SELECT count(*) FROM preview_links), (SELECT count(*) FROM webhooks),
    (SELECT count(*) FROM deploy_targets), (SELECT count(*) FROM site_mail),
    (SELECT json_group_array(json_array(required)) FROM sso),
    (SELECT count(*) FROM removed_people), (SELECT count(*) FROM sso_identities),
    (SELECT json_group_array(json_array(key, value)) FROM meta
        WHERE key IN ('session_idle_ms', 'session_longest_ms')),
    (SELECT count(*) FROM audit_log))";

fn requests(bo: &str, page: &str, backup: &str) -> Vec<(Method, String, Value)> {
    let link = json!({ "days": 7, "comments": false, "note": null, "password": null });
    let one = |method, path: &str, body| (method, path.to_owned(), body);
    let user = format!("/api/auth/users/{bo}");
    vec![
        one(
            Method::POST,
            "/connect/keys",
            json!({ "name": "Script", "level": "look", "days": 30 }),
        ),
        one(
            Method::POST,
            "/api/auth/invites",
            json!({ "role": "owner" }),
        ),
        one(Method::PATCH, &user, json!({ "role": "owner" })),
        one(Method::DELETE, &user, Value::Null),
        one(Method::POST, &format!("{user}/reset"), json!({})),
        one(
            Method::POST,
            &format!("/sites/{SITE}/preview-links"),
            link.clone(),
        ),
        one(Method::POST, &format!("/pages/{page}/preview-links"), link),
        one(
            Method::PUT,
            "/api/auth/sessions/policy",
            json!({ "idleMinutes": 60, "longestMinutes": 6000 }),
        ),
        one(Method::DELETE, "/api/auth/sso", Value::Null),
        one(Method::DELETE, "/api/auth/sso/removed/gone", Value::Null),
        one(
            Method::PUT,
            "/api/auth/sso/required",
            json!({ "required": false }),
        ),
        one(Method::POST, "/api/auth/sso/disconnect", json!({})),
        one(
            Method::POST,
            "/webhooks",
            json!({ "url": "https://hooks.example/in", "events": ["page.published"] }),
        ),
        one(
            Method::PUT,
            "/deploy/netlify",
            json!({ "siteId": "s", "token": "a-token-long-enough", "autoDeploy": true }),
        ),
        one(Method::PUT, "/sites/s/mail", json!({ "from": "a@b.test" })),
        one(Method::POST, "/backups", Value::Null),
        one(Method::GET, &format!("/backups/{backup}"), Value::Null),
    ]
}

async fn run(app: &App, sql: &'static str, id: &str) {
    let done = sqlx::query(sql).bind(id).execute(&app.pool).await;
    assert_eq!(done.unwrap().rows_affected(), 1, "{sql}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_write_that_gives_access_asks_again_who_wants_it() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::on_disk(dir.path(), |config| {
        config.data_dir = dir.path().join("data");
        config.database_url = Some(dir.path().join("gesso.db").display().to_string());
    })
    .await;
    let bo = app.person("bo", "editor").await;
    let page = app.page("about").await;
    sqlx::raw_sql(
        "INSERT INTO sso (id, label, issuer, client_id, metadata, checked_at, rules, updated_at)
             VALUES ('main', 'ID', 'https://id.test', 'c', '{}', 0, '{}', 0);
         INSERT INTO removed_people (id, name, removed_at) VALUES ('gone', 'Gil', 0);",
    )
    .execute(&app.pool)
    .await
    .unwrap();

    // What happens while the requests wait, and what each of them hears.
    let meanwhile = [
        (
            "DELETE FROM sessions WHERE user_id = ?",
            401,
            "unauthorized",
        ),
        ("DELETE FROM users WHERE id = ?", 401, "unauthorized"),
        (
            "UPDATE sessions SET seen_at = 0, created_at = 0 WHERE user_id = ?",
            401,
            "unauthorized",
        ),
        (
            "UPDATE users SET role = 'editor' WHERE id = ?",
            409,
            "conflict",
        ),
        (
            "INSERT INTO meta (key, value) SELECT 'two_factor_roles', role FROM users WHERE id = ?",
            403,
            "two_factor_required",
        ),
    ];
    for (n, (what, status, error)) in meanwhile.into_iter().enumerate() {
        let owner = app.person(&format!("owner {n}"), "owner").await;
        let made = owner.post("/backups", Value::Null).await.expect(201);
        let backup = made.json()["id"].as_str().unwrap().to_owned();
        let before: String = sqlx::query_scalar(KEPT).fetch_one(&app.pool).await.unwrap();
        let ways = requests(&bo.id, &page, &backup);
        let replies = while_waiting(&app, &owner, &ways, async |tx| {
            let done = sqlx::query(what).bind(&owner.id).execute(&mut **tx).await;
            assert_eq!(done.unwrap().rows_affected(), 1, "{what}");
        });
        for ((method, path, _), reply) in ways.iter().zip(replies.await) {
            let heard = (reply.status.as_u16(), reply.json()["error"].clone());
            assert_eq!(
                heard,
                (status, json!(error)),
                "{method} {path} after {what}"
            );
        }
        sqlx::query("DELETE FROM meta WHERE key = 'two_factor_roles'")
            .execute(&app.pool)
            .await
            .unwrap();
        // Nothing but what the test did itself.
        if n > 0 {
            continue;
        }
        let after: String = sqlx::query_scalar(KEPT).fetch_one(&app.pool).await.unwrap();
        assert_eq!(after, before);
    }

    // The same requests work when nothing happens in between.
    let owner = app.person("olga", "owner").await;
    run(
        &app,
        "INSERT INTO sso_identities (issuer, subject, user_id, created_at)
         VALUES ('https://id.test', 'olga', ?, 0)",
        &owner.id,
    )
    .await;
    run(
        &app,
        "INSERT INTO passwords (user_id, password_hash, recovery_hash) VALUES (?, 'h', zeroblob(32))",
        &owner.id,
    )
    .await;
    let made = owner.post("/backups", Value::Null).await.expect(201);
    let backup = made.json()["id"].as_str().unwrap().to_owned();
    let mut ways = requests(&bo.id, &page, &backup);
    ways.sort_by_key(|(method, path, _)| *method == Method::DELETE && path.contains("/users/"));
    for (method, path, body) in ways {
        let reply = owner.call(method.clone(), &path, body).await;
        assert!(reply.status.is_success(), "{method} {path}: {}", reply.text);
    }
}

/// Send all of these while somebody else writes, who does `what` first.
async fn while_waiting(
    app: &App,
    who: &Person,
    ways: &[(Method, String, Value)],
    what: impl AsyncFnOnce(&mut gesso_db::Tx),
) -> Vec<Reply> {
    let mut tx = gesso_db::begin_immediate(&app.pool).await.unwrap();
    let sent = ways
        .iter()
        .map(|(method, path, body)| who.call(method.clone(), path, body.clone()));
    let sent = at_once(sent);
    let meanwhile = async {
        // Time to get past the door.
        tokio::time::sleep(Duration::from_millis(700)).await;
        what(&mut tx).await;
        tx.commit().await.unwrap();
    };
    tokio::join!(sent, meanwhile).0
}

/// `Asked::Here` skips the question, so only a command may say it.
#[test]
fn no_request_writes_on_the_word_of_the_server() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut folders = vec![src.clone()];
    let mut found = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path
                .strip_prefix(&src)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            if path.is_dir() {
                folders.push(path);
            } else if name.ends_with(".rs") && !name.contains("test") {
                let text = std::fs::read_to_string(&path).unwrap();
                let code = text.split("#[cfg(test)]\nmod ").next().unwrap();
                if code.contains("Asked::Here") {
                    found.push(name);
                }
            }
        }
    }
    found.sort();
    // The demo lets its visitors in before anybody has a session.
    assert_eq!(found, ["auth/guest.rs", "auth/reset.rs"]);
}
