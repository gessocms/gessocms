//! Between the check at the door and the write lies time. Whoever is signed
//! out, removed or given another role meanwhile writes nothing any more that
//! gives access or sends what is here somewhere else.

use crate::testkit::{at_once, App, Person, Reply, SITE};
use axum::body::Body;
use axum::http::Method;
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio_stream::StreamExt;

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
    (SELECT json_group_array(json_array(title, active, settings)) FROM forms),
    (SELECT json_group_array(json_array(id, name, settings_json)) FROM sites),
    (SELECT json_group_array(json_array(id, published_at)) FROM pages),
    (SELECT count(*) FROM schedules), (SELECT count(*) FROM media),
    (SELECT count(*) FROM site_extensions), (SELECT count(*) FROM metric_sites),
    (SELECT count(*) FROM ai_credentials), (SELECT count(*) FROM ai_team),
    (SELECT count(*) FROM roles),
    (SELECT count(*) FROM sessions JOIN users ON users.id = user_id WHERE users.name = 'bo'),
    (SELECT json_group_array(json_array(key, value)) FROM meta WHERE key LIKE 'ai%'),
    (SELECT count(*) FROM audit_log))";

/// What visitors see, what leaves for elsewhere and what others may do: the
/// rest of what an owner changes.
struct Settings {
    bo: String,
    page: String,
    revision: String,
    form: String,
    closed: String,
    hook: String,
    invite: String,
}

impl Settings {
    async fn new(owner: &Person, bo: &str, page: &str) -> Self {
        let mut forms = Vec::new();
        for title in ["Contact", "Old"] {
            let fields = json!([{ "label": "Name", "kind": "text", "required": false }]);
            let body = json!({ "title": title, "fields": fields });
            let made = owner.post("/sites/s/forms", body).await.expect(201);
            forms.push(made.json()["id"].as_str().unwrap().to_owned());
        }
        let hook = json!({ "url": "https://hooks.example/old", "events": ["form.submitted"] });
        let hook = owner.post("/webhooks", hook).await.expect(201).json();
        let hook = hook["webhook"]["id"].as_str().or(hook["id"].as_str());
        let invite = json!({ "role": "viewer" });
        owner.post("/api/auth/invites", invite).await.expect(200);
        let invites = owner.get("/api/auth/invites").await.json();
        let approval = owner.get(&format!("/pages/{page}/approval")).await.json();
        Self {
            bo: bo.to_owned(),
            page: page.to_owned(),
            revision: approval["revision"].as_str().unwrap().to_owned(),
            closed: forms.pop().unwrap(),
            form: forms.pop().unwrap(),
            hook: hook.unwrap().to_owned(),
            invite: invites["invites"][0]["id"].as_str().unwrap().to_owned(),
        }
    }

    fn requests(&self) -> Vec<(Method, String, Value)> {
        let Self { bo, page, form, .. } = self;
        let mail = json!({ "notifyEmail": "somebody@else.test" });
        let fields = json!([{ "label": "Name", "kind": "text", "required": false }]);
        let forms = "/sites/s/forms";
        let member = format!("/api/auth/users/{bo}/logout");
        let hook = format!("/webhooks/{}", self.hook);
        let invite = format!("/api/auth/invites/{}", self.invite);
        let closed = format!("{forms}/{}", self.closed);
        let key = json!({ "provider": "anthropic", "key": "sk-test-key-long-enough" });
        let mut team = key.clone();
        for (name, value) in [("on", json!(true)), ("roles", json!(["editor"]))] {
            team[name] = value;
        }
        (team["each"], team["all"]) = (json!(5), json!(50));
        let role = json!({ "name": "Branch", "holds": ["edit"], "reach": "person" });
        [
            (
                Method::POST,
                forms.to_owned(),
                json!({ "title": "New", "fields": fields, "settings": mail }),
            ),
            (
                Method::PATCH,
                format!("{forms}/{form}"),
                json!({ "settings": mail }),
            ),
            (
                Method::POST,
                format!("{forms}/{form}/submissions/delete"),
                json!({ "all": true }),
            ),
            (Method::DELETE, closed, Value::Null),
            (
                Method::PUT,
                "/sites/s/metrics".to_owned(),
                json!({ "enabled": true }),
            ),
            (
                Method::POST,
                "/sites/s/extensions/reading-time/install".to_owned(),
                json!({}),
            ),
            (
                Method::PATCH,
                "/sites/s".to_owned(),
                json!({ "name": "Taken" }),
            ),
            (
                Method::PUT,
                "/connect/limits".to_owned(),
                json!({ "perMinute": 600, "perDay": 100_000, "edits": 100, "kilobytes": 1024 }),
            ),
            (
                Method::PUT,
                "/sites/s/analytics/providers".to_owned(),
                json!({ "tags": [] }),
            ),
            (
                Method::POST,
                format!("/pages/{page}/schedule"),
                json!({ "revision": self.revision, "publish_at": "2099-01-01T00:00:00Z" }),
            ),
            (
                Method::DELETE,
                format!("/pages/{page}/schedule"),
                Value::Null,
            ),
            (Method::POST, format!("/pages/{page}/publish"), Value::Null),
            (Method::POST, format!("/pages/{page}/home"), Value::Null),
            (
                Method::POST,
                format!("/pages/{page}/unpublish"),
                Value::Null,
            ),
            (
                Method::PUT,
                "/sites/s/policy".to_owned(),
                json!({ "requireApproval": true }),
            ),
            (
                Method::POST,
                "/pages".to_owned(),
                json!({ "title": "Late", "slug": "late" }),
            ),
            (Method::PUT, "/ai/key".to_owned(), key),
            (Method::PUT, "/ai/team".to_owned(), team),
            (Method::DELETE, "/ai/team".to_owned(), Value::Null),
            (Method::POST, "/api/auth/roles".to_owned(), role),
            (Method::DELETE, "/ai/key".to_owned(), Value::Null),
            (Method::DELETE, hook, Value::Null),
            (Method::DELETE, "/deploy/netlify".to_owned(), Value::Null),
            (Method::DELETE, invite, Value::Null),
            (Method::POST, member, Value::Null),
        ]
        .into()
    }
}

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
        config.rate_limit_burst = 10_000;
    })
    .await;
    let bo = app.person("bo", "editor").await;
    let page = app.page("about").await;
    sqlx::raw_sql(
        "INSERT INTO sso (id, label, issuer, client_id, metadata, checked_at, rules, updated_at)
             VALUES ('main', 'ID', 'https://id.test', 'c', '{}', 0, '{}', 0);
         INSERT INTO removed_people (id, name, removed_at) VALUES ('gone', 'Gil', 0);
         INSERT INTO deploy_targets (kind, config, auto_deploy, updated_at)
             VALUES ('netlify', '{}', 0, 0);",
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
        let settings = Settings::new(&owner, &bo.id, &page).await;
        let before: String = sqlx::query_scalar(KEPT).fetch_one(&app.pool).await.unwrap();
        let mut ways = requests(&bo.id, &page, &backup);
        ways.extend(settings.requests());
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
        // An upload is long work. Its last step asks like the others, and
        // leaves no file behind.
        let eve = app.person("eve", "editor").await;
        let mut tx = gesso_db::begin_immediate(&app.pool).await.unwrap();
        let meanwhile = async {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let gone = sqlx::query("DELETE FROM users WHERE id = ?").bind(&eve.id);
            gone.execute(&mut *tx).await.unwrap();
            tx.commit().await.unwrap();
        };
        let sent = eve.send_file("/media", "a.svg", SVG, &[]);
        let (reply, ()) = tokio::join!(sent, meanwhile);
        reply.expect(401);
        assert_eq!(files(&app.state.media.dir), 0);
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
    let settings = Settings::new(&owner, &bo.id, &page).await;
    let mut ways = settings.requests();
    ways.extend(requests(&bo.id, &page, &backup));
    ways.sort_by_key(|(method, path, _)| *method == Method::DELETE && path.contains("/users/"));
    for (method, path, body) in ways {
        let reply = owner.call(method.clone(), &path, body).await;
        assert!(reply.status.is_success(), "{method} {path}: {}", reply.text);
    }
}

/// What page editing writes: sections and words, drafts that go back, styles,
/// the look, shared parts, facts of a starter, suggestions that are taken or
/// not, and a page that is put back. Each one works after the one before.
async fn page_edits(owner: &Person, page: &str) -> Vec<(Method, String, Value)> {
    let look = owner.get("/sites/s/appearance").await.expect(200).json();
    let seen = look["revision"].as_i64().unwrap();
    let was = owner.get("/sites/s/appearance/versions").await.json();
    let was = was["versions"][0]["id"].as_str().unwrap().to_owned();
    let root = owner.get(&format!("/pages/{page}")).await.expect(200);
    let root = root.json()["tree"]["id"]
        .as_str()
        .map_or(page.to_owned(), str::to_owned);
    let insert = |id: String| {
        let section = json!({ "op": "insert_section", "parent": root, "index": 0,
                              "section": "opening", "ids": [id] });
        json!({ "keep": true, "patch": [section] })
    };
    let id = || gesso_core::content::new_id();
    let history = format!("/sites/s/pages/{page}");
    let own = json!({ "text": [{ "id": "opening-hours", "name": "Opening hours", "style": { "color": "#ff0000" } }] });
    let facts = json!({ "facts": [
        { "what": "mail", "was": "hello@example.com", "now": "rosa@flowers.test" }
    ] });
    let post = |path: String, body| (Method::POST, path, body);
    let mut ideas = Vec::new();
    for _ in 0..2 {
        let mut idea = insert(id());
        idea["keep"] = json!(false);
        let made = owner.post(&format!("{history}/changes"), idea).await;
        let made = made.expect(201).json();
        ideas.push(made["id"].as_str().unwrap().to_owned());
    }
    vec![
        post(format!("{history}/changes/{}/keep", ideas[0]), json!({})),
        post(format!("{history}/changes/{}/undo", ideas[1]), json!({})),
        post(format!("{history}/changes"), insert(id())),
        post(format!("/pages/{page}/back-to-live"), json!({})),
        post(format!("{history}/changes"), insert(id())),
        post(format!("{history}/versions"), json!({ "name": "Kept" })),
        (
            Method::PUT,
            "/sites/s/design".to_owned(),
            json!({ "revision": seen, "own": own }),
        ),
        post(
            format!("/sites/s/appearance/versions/{was}/restore"),
            json!({ "revision": seen + 1 }),
        ),
        post("/sites/s/parts".to_owned(), json!({ "name": "Hours" })),
        post("/sites/s/start/facts".to_owned(), facts),
        post(format!("/pages/{page}/put-back"), json!({})),
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn page_editing_asks_again_who_writes() {
    const LEFT: &str = "SELECT json_array(
        (SELECT json_group_array(json_array(id, tree_json, title, published_tree_json)) FROM pages),
        (SELECT count(*) FROM changes), (SELECT count(*) FROM versions),
        (SELECT json_group_array(json(settings_json)) FROM sites),
        (SELECT count(*) FROM audit_log))";
    let dir = tempfile::tempdir().unwrap();
    let app = App::on_disk(dir.path(), |config| config.rate_limit_burst = 10_000).await;
    let made = crate::templates::apply(&app.pool, SITE, "portfolio").await;
    made.unwrap();
    let owner = app.person("olga", "owner").await;
    // Two looks and a page that went online twice.
    let start = owner.get("/sites/s/start").await.expect(200).json();
    // The start lists it only until it is online.
    let id = start["pages"][0]["id"].as_str().unwrap();
    let page = format!("/pages/{id}");
    for text in ["First line", "Second line"] {
        let mut look = owner.get("/sites/s/appearance").await.expect(200).json();
        look["footer"] = json!({ "show": true, "text": text, "menu": false });
        owner.put("/sites/s/appearance", look).await.expect(200);
        owner.publish(&page).await.expect(200);
        let title = json!({ "title": text });
        owner.patch(&page, title).await.expect(200);
    }
    owner.publish(&page).await.expect(200);

    let ways = page_edits(&owner, id).await;
    for (n, (role, what, status)) in [
        ("editor", "DELETE FROM sessions WHERE user_id = ?", 401),
        (
            "owner",
            "UPDATE users SET role = 'viewer' WHERE id = ?",
            409,
        ),
        (
            "editor",
            "UPDATE users SET may_design = 0 WHERE id = ?",
            409,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let person = app.person(&format!("{role} {n}"), role).await;
        let design = "UPDATE users SET may_design = 1 WHERE id = ?";
        run(&app, design, &person.id).await;
        let before: String = sqlx::query_scalar(LEFT).fetch_one(&app.pool).await.unwrap();
        let replies = while_waiting(&app, &person, &ways, async |tx| {
            let done = sqlx::query(what).bind(&person.id).execute(&mut **tx).await;
            assert_eq!(done.unwrap().rows_affected(), 1, "{what}");
        });
        for ((method, path, _), reply) in ways.iter().zip(replies.await) {
            assert_eq!(reply.status, status, "{method} {path}: {}", reply.text);
        }
        let after: String = sqlx::query_scalar(LEFT).fetch_one(&app.pool).await.unwrap();
        assert_eq!(after, before, "{what}");
    }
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

const SVG: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"/>"#;

fn files(dir: &Path) -> usize {
    let entries = std::fs::read_dir(dir).into_iter().flatten();
    entries
        .map(|entry| entry.unwrap().path())
        .map(|path| if path.is_dir() { files(&path) } else { 1 })
        .sum()
}

// ------------------------------------------------- while the body arrives

/// The end of a body that is held back until somebody says so.
fn held(start: &str, end: &str, go: watch::Receiver<bool>) -> Body {
    noticed(start, end, go, watch::channel(false).0)
}

/// The same, and says when somebody begins to read it.
fn noticed(
    start: &str,
    end: &str,
    mut go: watch::Receiver<bool>,
    read: watch::Sender<bool>,
) -> Body {
    let (send, parts) = mpsc::channel::<Result<String, std::io::Error>>(1);
    let (start, end) = (start.to_owned(), end.to_owned());
    tokio::spawn(async move {
        let _ = send.send(Ok(start)).await;
        let _ = go.wait_for(|go| *go).await;
        let _ = send.send(Ok(end)).await;
    });
    let parts = tokio_stream::wrappers::ReceiverStream::new(parts);
    Body::from_stream(parts.map(move |part| {
        read.send_replace(true);
        part
    }))
}

const JSON: &str = "application/json";

/// Files go to these. They read the body part by part.
const FORMS: &[&str] = &[
    "/api/editor/media",
    "/api/editor/import",
    "/api/editor/sites/{site}/imports",
    "/api/editor/backups/verify",
];

/// Heavy work, which stands in a line before it reads the body. Here the line
/// is full, because nobody in it gets to the end.
const IN_LINE: &[&str] = &[
    "/api/editor/collections/{id}/addon-files/{addon}/{format}",
    "/api/editor/collections/{id}/own",
    "/api/editor/imports/{id}/choices",
    "/api/editor/imports/{id}/compare",
    "/api/editor/imports/{id}/run",
    "/api/editor/pages/{id}/bound",
    "/api/editor/sites/{site_id}/addon-file",
    "/api/editor/sites/{site_id}/design/preview",
    "/api/editor/sites/{site_id}/pages/drafts",
    "/api/editor/sites/{site}/changes/{change}/picture",
];

/// Every address that changes something, with a body that comes late. Whoever
/// is not who they were when it is there hears so, whatever the address is for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_body_that_comes_late_is_not_taken_from_somebody_else() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::on_disk(dir.path(), |config| config.rate_limit_burst = 10_000).await;
    let page = app.page("about").await;
    let gone = app.person("gone", "owner").await;
    run(&app, "DELETE FROM sessions WHERE user_id = ?", &gone.id).await;
    for (n, (what, status)) in [
        ("DELETE FROM sessions WHERE user_id = ?", 401),
        ("DELETE FROM users WHERE id = ?", 401),
        ("UPDATE users SET role = 'editor' WHERE id = ?", 409),
    ]
    .into_iter()
    .enumerate()
    {
        let owner = app.person(&format!("owner {n}"), "owner").await;
        let mut unheld = Vec::new();
        let mut waiting = Vec::new();
        for (method, path) in crate::demo::changing() {
            let below = ["/api/auth/", "/api/editor/"]
                .iter()
                .any(|b| path.starts_with(b));
            let uri = path.split('/').map(|part| match part {
                "{site}" | "{site_id}" => SITE,
                _ if part.starts_with('{') => &page,
                _ => part,
            });
            let uri = uri.collect::<Vec<_>>().join("/");
            // Without a session: whoever has a link, a key or a password.
            let open = gone.send_body(method.clone(), &uri, JSON, Body::from("{}"));
            // Signing out needs no body, and always works.
            if !below || path == "/api/auth/logout" || open.await.status != 401 {
                continue;
            }
            let (go, held_back) = watch::channel(false);
            let (kind, start, end) = match FORMS.contains(&path) && method == Method::POST {
                true => (
                    "multipart/form-data; boundary=cut",
                    "--cut\r\nContent-Disposition: form-data; name=\"alt\"\r\n\r\nx",
                    "\r\n--cut--\r\n",
                ),
                false => (JSON, "{", "}"),
            };
            let (reads, mut read) = watch::channel(false);
            let body = noticed(start, end, held_back, reads);
            let (owner, verb) = (&owner, method.clone());
            let mut sent = Box::pin(async move { owner.send_body(verb, &uri, kind, body).await });
            // One that reads the body waits for its end.
            let patience = match IN_LINE.contains(&path) {
                true => Duration::from_millis(60),
                false => Duration::from_secs(20),
            };
            let early = tokio::select! {
                biased;
                reply = &mut sent => Ok(reply),
                Ok(_) = read.wait_for(|read| *read) => Err(()),
                () = tokio::time::sleep(patience) => {
                    assert!(IN_LINE.contains(&path), "{method} {path} does nothing");
                    Err(())
                }
            };
            match early {
                Ok(_) => unheld.push(format!("{method} {path}")),
                Err(_) => waiting.push((method, path, sent, go)),
            }
        }
        assert!(
            waiting.len() > 70,
            "{} wait, {unheld:#?} do not",
            waiting.len()
        );
        for path in FORMS {
            assert!(waiting.iter().any(|(_, known, ..)| known == path), "{path}");
        }
        // A form can be over before its body is. Then how long ago somebody was
        // asked about decides.
        tokio::time::sleep(Duration::from_millis(1100)).await;
        let done = sqlx::query(what).bind(&owner.id).execute(&app.pool).await;
        assert_eq!(done.unwrap().rows_affected(), 1);
        for (method, path, sent, go) in waiting {
            go.send(true).unwrap();
            let reply = sent.await;
            // Heavy work stands in a line first, which asks in its own words.
            let in_line = status == 409 && reply.text.contains("Your role has changed.");
            assert!(
                reply.status == status || in_line,
                "{method} {path}: {} {}",
                reply.status,
                reply.text
            );
        }
    }
}

/// Whoever reads a form can stop at its last part. What comes after that does
/// not keep the question away.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_upload_that_goes_on_is_asked_about_on_the_way() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::on_disk(dir.path(), |_| {}).await;
    let owner = app.person("olga", "owner").await;
    let start = format!(
        "--cut\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.svg\"\r\n\
         Content-Type: image/svg+xml\r\n\r\n{}",
        String::from_utf8_lossy(SVG)
    );
    let (go, held_back) = watch::channel(false);
    let body = held(&start, "\r\n--cut--\r\n", held_back);
    let kind = "multipart/form-data; boundary=cut";
    let sent = owner.send_body(Method::POST, "/api/editor/media", kind, body);
    let meanwhile = async {
        // Longer than an answer counts for.
        tokio::time::sleep(Duration::from_millis(1200)).await;
        run(&app, "DELETE FROM users WHERE id = ?", &owner.id).await;
        go.send(true).unwrap();
    };
    let (reply, ()) = tokio::join!(sent, meanwhile);
    reply.expect(401);
    let stored: i64 = sqlx::query_scalar("SELECT count(*) FROM media")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!((stored, files(&app.state.media.dir)), (0, 0));
}

// ------------------------------------------------------- what the code says

/// The code of every file that is not a test, by its place below `src`.
fn sources() -> Vec<(String, String)> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut folders = vec![src.clone()];
    let mut found = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(&src).unwrap();
            let name = name.to_string_lossy().replace('\\', "/");
            if path.is_dir() {
                folders.push(path);
            } else if name.ends_with(".rs") && !name.contains("test") {
                let text = std::fs::read_to_string(&path).unwrap();
                found.push((name, crate::outbound::shipped(&text)));
            }
        }
    }
    found.sort();
    found
}

/// `Asked::Here` skips the question, so only a command may say it.
#[test]
fn no_request_writes_on_the_word_of_the_server() {
    let mut found = sources();
    found.retain(|(_, code)| code.contains("Asked::Here"));
    let found: Vec<_> = found.iter().map(|(name, _)| name.as_str()).collect();
    // The demo lets its visitors in before anybody has a session. Responses to
    // a form expire on their own. A site that moves here is not in place yet,
    // and nobody owns this server. `gesso import` is a command.
    assert_eq!(
        found,
        [
            "auth/guest.rs",
            "auth/reset.rs",
            "forms/mod.rs",
            "host/moving.rs",
            "import/jobs/command.rs"
        ]
    );
}

/// Functions with their names, cut where the next one begins.
fn functions(code: &str) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for line in code.lines() {
        let words = line.trim_start().trim_start_matches("pub");
        let words = match words.split_once(") ") {
            Some((place, rest)) if place.starts_with('(') => rest,
            _ => words.trim_start(),
        };
        let name = words
            .strip_prefix("async ")
            .unwrap_or(words)
            .strip_prefix("fn ");
        if let Some(name) = name {
            let end = |c: char| !c.is_alphanumeric() && c != '_';
            let name = name.split(end).next().unwrap();
            found.push((name.to_owned(), String::new()));
        }
        if let Some((_, text)) = found.last_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    found
}

fn asks(text: &str) -> bool {
    let ways = ["Asked::By(", "user.begin(", "person.begin("];
    ways.iter().any(|way| text.contains(way))
}

/// Writes that do not ask who somebody is, and why.
const UNASKED: &[(&str, &str, &str)] = &[
    (
        "addons/hooks.rs",
        "once",
        "`person` asks for whoever turned the program on",
    ),
    ("addons/hooks.rs", "run_due", "puts down when it runs next"),
    ("addons/hooks.rs", "went", "notes how a program went"),
    ("api_rest/fixture.rs", "seed_blog", "what the tests read"),
    ("appearance.rs", "make_parts", "the start of the server"),
    (
        "audit.rs",
        "export",
        "notes a download that begins right away",
    ),
    (
        "auth/arrival.rs",
        "tell",
        "tells the one it is about, after a sign-in",
    ),
    (
        "auth/handlers/forgot.rs",
        "tell",
        "tells the one it is about, after a new password",
    ),
    (
        "auth/handlers/password.rs",
        "issue_reset",
        "notes what was asked about already",
    ),
    ("auth/handlers/support.rs", "tell", "the server's own work"),
    (
        "backup/nightly.rs",
        "make_now",
        "the clock makes it, and nobody asked for it",
    ),
    (
        "brand/door.rs",
        "ask",
        "the key of the location is who it is",
    ),
    (
        "brand/door.rs",
        "join",
        "the code of the invitation is who it is",
    ),
    (
        "brand/door.rs",
        "leave",
        "the key of the location is who it is",
    ),
    (
        "brand/door.rs",
        "news",
        "only notes that there may be something new",
    ),
    (
        "brand/door.rs",
        "request",
        "the key of the location is who it is",
    ),
    (
        "brand/door.rs",
        "tell",
        "the key of the location is who it is",
    ),
    (
        "brand/door.rs",
        "values",
        "the key of the location is who it is",
    ),
    (
        "brand/join.rs",
        "run_cli",
        "whoever starts the program on the server",
    ),
    ("brand/mod.rs", "opened", "plans a question that is due"),
    ("brand/take.rs", "fetch", "the server's own work"),
    ("brand/take.rs", "fetch_file", "the server's own work"),
    ("brand/take.rs", "look_in", "the server's own work"),
    (
        "brand/take.rs",
        "put_in_place",
        "whoever clicked was asked before the fetching",
    ),
    (
        "brand/take.rs",
        "run",
        "notes that head office did not answer",
    ),
    ("brand/take.rs", "run_for", "the server's own work"),
    ("brand/worker.rs", "ask_again", "the start of the server"),
    ("brand/worker.rs", "office_step", "notes who was told"),
    (
        "collaboration.rs",
        "read_one",
        "marks something of their own as read",
    ),
    (
        "connect/notice.rs",
        "queue_with",
        "tells the one it is about, after the key was made",
    ),
    (
        "connect/tools.rs",
        "begin",
        "asks for the connection and what its person may do",
    ),
    (
        "content/editor_routes.rs",
        "record",
        "notes what is done already",
    ),
    (
        "content/workspace.rs",
        "export",
        "notes a download that begins right away",
    ),
    ("demo/stage.rs", "furnish", "the demo, before anybody comes"),
    // The index of a field that lists are filtered by.
    ("field_indexes.rs", "make", "the server's own work"),
    (
        "forms/mod.rs",
        "export",
        "notes a download that begins right away",
    ),
    ("forms/mod.rs", "receive", "an answer of a visitor"),
    ("host/switch.rs", "turn", "the server's own work"),
    ("host/updates.rs", "replace", "the server's own work"),
    (
        "import/jobs/command.rs",
        "carry_out",
        "whoever starts the program on the server",
    ),
    (
        "import/jobs/command.rs",
        "give_up",
        "takes away what the same command made",
    ),
    (
        "import/jobs/mod.rs",
        "wait_for_turn",
        "the server's own work",
    ),
    (
        "installations/sign_in.rs",
        "token",
        "the other installation shows its own secret",
    ),
    (
        "locations/table.rs",
        "export",
        "notes a download that begins right away",
    ),
    (
        "mail.rs",
        "save_preferences",
        "which mail they get themselves",
    ),
    ("mail.rs", "still", "the server's own work"),
    ("mail.rs", "with_reset_link", "the server's own work"),
    ("mail.rs", "write", "the server's own work"),
    ("manage/mod.rs", "forget_calls", "the server's own work"),
    ("media/uses.rs", "read", "the server's own work"),
    ("metrics.rs", "carry", "visitors have no account"),
    (
        "publish/archive.rs",
        "download",
        "notes a download that begins right away",
    ),
    ("publish/ends.rs", "fire", "the server's own work"),
    (
        "publish/jobs.rs",
        "drop",
        "waits for its turn and writes nothing",
    ),
    ("publish/jobs.rs", "settle", "the server's own work"),
    ("publish/releases/go.rs", "fire", "the server's own work"),
    ("publish/schedule.rs", "report", "the server's own work"),
    ("secretbox.rs", "count", "takes back what it wrote"),
    (
        "secretbox.rs",
        "migrate",
        "a command, and the start of the server",
    ),
    (
        "share/talk.rs",
        "write",
        "a guest with a preview link, asked for by the link",
    ),
    // Expiry closes each suggestion by itself.
    ("suggest/decide.rs", "close", "the server's own work"),
    ("suggest/decide.rs", "close_due", "the server's own work"),
    (
        "suggest/files.rs",
        "begin",
        "asks for the connection and what its person may do",
    ),
    ("suggest/files.rs", "clear", "the server's own work"),
    (
        "takeout/mod.rs",
        "download",
        "notes a download that begins right away",
    ),
    ("templates.rs", "apply", "no request leads here"),
    (
        "webhooks/mod.rs",
        "emit",
        "tells about what is done already",
    ),
];

/// Whoever has a person in hand begins with them: [`AuthUser::begin`]. A write
/// without one is on the list, so that no person gets lost on the way to it.
#[test]
fn a_write_in_somebodys_name_asks_for_them() {
    let mut found = Vec::new();
    for (file, code) in sources() {
        for (name, text) in functions(&code) {
            let theirs = text.split(") ->").next().unwrap().contains("AuthUser");
            let notes = theirs && text.contains("gesso_db::turn(");
            let ways = ["gesso_db::begin_immediate(", "switch::turn("];
            if notes || ways.iter().any(|way| text.contains(way)) {
                found.push((file.clone(), name));
            }
        }
    }
    found.sort();
    let known = UNASKED.iter().map(|(file, name, _)| (*file, *name));
    let found: Vec<_> = found
        .iter()
        .map(|(f, n)| (f.as_str(), n.as_str()))
        .collect();
    assert_eq!(found, known.collect::<Vec<_>>());
}

/// What only owners may do and does not ask again itself, and why.
const OWNERS_ONLY: &[(&str, &str, &str)] = &[
    ("addons/routes.rs", "install", "`Edit::begin` asks"),
    ("addons/routes.rs", "load", "`note` asks"),
    (
        "addons/routes.rs",
        "look",
        "keeps a file for whoever sent it",
    ),
    ("addons/routes.rs", "newest", "`note` asks"),
    ("addons/routes.rs", "preview_waiting", READS),
    ("appearance.rs", "save_analytics", "`commit` asks"),
    ("audit.rs", "export", READS),
    ("audit.rs", "kept", READS),
    ("audit.rs", "list", READS),
    ("backup/here.rs", "may", "`restore` asks after it"),
    ("backup/routes.rs", "create_with_key", "`record` asks"),
    ("backup/routes.rs", "download", "`record` asks"),
    ("backup/routes.rs", "list", READS),
    (
        "backup/routes.rs",
        "produce",
        "`record` or `pack_before` asks",
    ),
    ("backup/routes.rs", "require_owner", "the question itself"),
    (
        "backup/routes.rs",
        "verify",
        "looks at a file and keeps nothing",
    ),
    ("connect/routes.rs", "others", READS),
    ("deploy/mod.rs", "get_one", READS),
    ("deploy/mod.rs", "list", READS),
    ("deploy/mod.rs", "require_owner", "the question itself"),
    ("forms/messages.rs", "list", READS),
    ("forms/mod.rs", "export", READS),
    ("forms/mod.rs", "remove_submission", "`erase` asks"),
    ("forms/mod.rs", "remove_submissions", "`erase` asks"),
    ("forms/mod.rs", "submissions", READS),
    ("host/switch.rs", "show", READS),
    ("host/updates.rs", "show", READS),
    ("mail.rs", "read", READS),
    ("mail.rs", "test", "writes to the address of whoever asks"),
    ("takeout/mod.rs", "download", READS),
    ("webhooks/routes.rs", "deliveries", READS),
    ("webhooks/routes.rs", "event_names", READS),
    ("webhooks/routes.rs", "get_one", READS),
    ("webhooks/routes.rs", "list", READS),
    ("webhooks/routes.rs", "may_have", "the question itself"),
    ("webhooks/routes.rs", "one_delivery", READS),
    ("webhooks/routes.rs", "require_owner", "the question itself"),
    (
        "webhooks/routes.rs",
        "test_delivery",
        "sends a word that says nothing",
    ),
];

const READS: &str = "only reads, and has no body to wait for";

/// Every handler that asks for the right to change settings or the team, and
/// every one behind the door for owners.
#[test]
fn what_only_owners_do_asks_again() {
    let mut found = Vec::new();
    let mut routed = 0;
    for (file, code) in sources() {
        let functions = functions(&code);
        for (name, text) in &functions {
            let needs = [
                "Permission::ManageSettings)?",
                "Permission::ManageTeam)?",
                "Permission::Messages)?",
                "require_owner(",
            ];
            if needs.iter().any(|need| text.contains(need)) && !asks(text) {
                found.push((file.clone(), name.clone()));
            }
        }
        if file != "auth/handlers.rs" {
            continue;
        }
        let doors = code.split("let owner = Router::new()").nth(1).unwrap();
        let doors = doors.split("guard::owner").next().unwrap();
        for method in ["post(", "put(", "patch(", "delete("] {
            for handler in doors.split(method).skip(1) {
                let handler = handler.split(')').next().unwrap();
                let (file, name) = match handler.split_once("::") {
                    Some((module, name)) => (format!("auth/handlers/{module}.rs"), name),
                    None => (file.clone(), handler),
                };
                let all = sources();
                let (_, code) = all.iter().find(|(known, _)| *known == file).unwrap();
                let all = self::functions(code);
                let (_, text) = all.iter().find(|(known, _)| known == name).unwrap();
                let ended_by_db = text.contains("sessions::end_for_member(");
                if name == "names" {
                    continue; // It only reads, and what it reads is a list.
                }
                // One step that several of them share.
                let shared = all.iter().find(|(known, _)| known == "save");
                let shared = text.contains("save(") && shared.is_some_and(|(_, of)| asks(of));
                assert!(asks(text) || ended_by_db || shared, "{file} {name}");
                routed += 1;
            }
        }
    }
    assert!(routed > 10, "{routed}");
    let known = OWNERS_ONLY.iter().map(|(file, name, _)| (*file, *name));
    let mut found: Vec<_> = found
        .iter()
        .map(|(f, n)| (f.as_str(), n.as_str()))
        .collect();
    found.sort_unstable();
    assert_eq!(found, known.collect::<Vec<_>>());
}
