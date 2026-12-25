//! What people see and do about connections in the editor.

use super::*;

#[tokio::test]
async fn an_owner_sees_every_connection_and_others_their_own() {
    let app = app().await;
    let owner = app.person("Olga", "owner").await;
    let ed = app.person("Ed", "editor").await;
    let vi = app.person("Vi", "viewer").await;
    let of_ed = key_of(&app, &ed.id, Level::Publish).await;
    let of_vi = key_of(&app, &vi.id, Level::Suggest).await;
    let names = |list: &Value| -> Vec<String> {
        let list = list["connections"].as_array().unwrap().iter();
        let mut names: Vec<String> = list
            .map(|one| format!("{} {} {}", one["person"], one["level"], one["may"]))
            .collect();
        names.sort();
        names
    };
    let list = owner.get("/connect").await.expect(200).json();
    assert_eq!(list["address"], "http://localhost:4848/mcp");
    assert_eq!(list["limits"]["perMinute"], 60);
    assert_eq!(list["limits"]["perDay"], 1000);
    assert_eq!(list["limits"]["edits"], 100);
    assert_eq!(list["limits"]["kilobytes"], 256);
    assert_eq!(
        names(&list),
        [
            "\"Ed\" \"publish\" \"publish\"",
            // More was agreed to than this person may do now.
            "\"Vi\" \"suggest\" \"look\"",
        ]
    );
    let list = ed.get("/connect").await.expect(200).json();
    assert_eq!(names(&list), ["\"Ed\" \"publish\" \"publish\""]);
    assert_eq!(list["limits"], Value::Null);
    let id = list["connections"][0]["id"].as_str().unwrap().to_owned();

    vi.delete(&format!("/connect/{id}")).await.expect(404);
    app.send(modern(&of_ed, "tools/list", json!({})))
        .await
        .expect(200);
    owner.delete(&format!("/connect/{id}")).await.expect(204);
    app.send(modern(&of_ed, "tools/list", json!({})))
        .await
        .expect(401);
    owner.delete(&format!("/connect/{id}")).await.expect(404);
    let list = vi.get("/connect").await.expect(200).json();
    let id = list["connections"][0]["id"].as_str().unwrap().to_owned();
    vi.delete(&format!("/connect/{id}")).await.expect(204);
    app.send(modern(&of_vi, "tools/list", json!({})))
        .await
        .expect(401);
    let ended = app.audit("connection.end").await;
    let by: Vec<_> = ended.into_iter().map(|row| row.1.unwrap()).collect();
    assert_eq!(by, ["Olga", "Vi"]);
}

#[tokio::test]
async fn a_key_is_shown_once_and_ends_when_it_says() {
    let app = app().await;
    let ed = app.person("Ed", "editor").await;
    let body = json!({ "name": " Cursor\u{200b} ", "level": "suggest", "days": 30 });
    let made = ed.post("/connect/keys", body).await.expect(201).json();
    let key = made["key"].as_str().unwrap();
    assert!(key.starts_with("gso_") && key.len() == 47);
    assert_eq!(tool_names(&app, key).await.len(), 3);
    let list = ed.get("/connect").await.expect(200);
    assert!(!list.text.contains(key));
    let list = list.json();
    let line = &list["connections"][0];
    assert_eq!(
        (&line["name"], &line["kind"]),
        (&json!("Cursor"), &json!("key"))
    );
    assert!(line["lastUsedAt"].is_i64());
    sqlx::query("UPDATE ai_connections SET expires_at = 1")
        .execute(&app.pool)
        .await
        .unwrap();
    app.send(modern(key, "tools/list", json!({})))
        .await
        .expect(401);
    for (field, body) in [
        ("name", json!({ "name": " ", "level": "look", "days": 30 })),
        (
            "name",
            json!({ "name": "a".repeat(61), "level": "look", "days": 30 }),
        ),
        ("days", json!({ "name": "A", "level": "look", "days": 31 })),
    ] {
        let reply = ed.post("/connect/keys", body).await.expect(422);
        assert_eq!(reply.json()["field"], field);
    }
    let body = json!({ "name": "Always", "level": "look", "days": null });
    ed.post("/connect/keys", body).await.expect(201);
}

#[tokio::test]
async fn only_an_owner_sets_the_limits() {
    let app = app().await;
    let owner = app.person("Olga", "owner").await;
    let ed = app.person("Ed", "editor").await;
    let body =
        |minute: i64| json!({ "perMinute": minute, "perDay": 50, "edits": 20, "kilobytes": 64 });
    ed.put("/connect/limits", body(10)).await.expect(403);
    owner.put("/connect/limits", body(10)).await.expect(200);
    let list = owner.get("/connect").await.expect(200).json();
    assert_eq!(list["limits"]["perMinute"], 10);
    assert_eq!(list["limits"]["edits"], 20);
    let reply = owner.put("/connect/limits", body(0)).await.expect(422);
    assert_eq!(reply.json()["field"], "perMinute");
    assert_eq!(app.events("connection.limits").await.len(), 1);
}

#[tokio::test]
async fn the_check_says_that_a_site_on_this_computer_is_out_of_reach() {
    let app = app().await;
    let ed = app.person("Ed", "viewer").await;
    let reply = ed.post("/connect/check", json!({})).await.expect(200);
    assert_eq!(reply.json(), json!({ "reach": "computer" }));
}

#[tokio::test]
async fn a_person_hears_that_an_app_was_connected() {
    let app = app().await;
    let ed = app.person("Ed", "editor").await;
    let other = app.person("Olga", "owner").await;
    sqlx::query("UPDATE users SET email = 'ed@studio.test' WHERE id = ?")
        .bind(&ed.id)
        .execute(&app.pool)
        .await
        .unwrap();
    let connect = async |code: &str| {
        let code_hash = crate::auth::hash_secret(code);
        let new = connections::NewCode {
            code_hash: &code_hash,
            site_id: crate::testkit::SITE,
            user_id: &ed.id,
            name: "Claude",
            client_id: "https://claude.ai/client.json",
            host: "claude.ai",
            redirect_uri: "https://claude.ai/back",
            challenge: "c",
            level: Level::Look,
            strong: false,
            replaces: false,
        };
        let now = gesso_db::now_ms();
        connections::add_code(&app.pool, gesso_db::sessions::Asked::Here, &new, now)
            .await
            .unwrap();
        let shown = connections::Pickup {
            code_hash: &code_hash,
            client_id: new.client_id,
            redirect_uri: new.redirect_uri,
            challenge: new.challenge,
        };
        let first = connections::FirstTokens {
            token_hash: &crate::auth::hash_secret(&format!("t{code}")),
            expires_at: now + 1000,
            family: code,
            refresh_hash: &crate::auth::hash_secret(&format!("r{code}")),
            rotation_key: b"key",
        };
        let picked_up = connections::pick_up(&app.pool, &shown, &first, None, now).await;
        let connections::PickedUp::Made(made) = picked_up.unwrap() else {
            panic!("nothing was made");
        };
        super::super::notice::connected(&app.state, &made).await;
    };
    let mails = || async {
        sqlx::query_as::<_, (String, String, String)>(
            "SELECT recipient, subject, body FROM mail_outbox",
        )
        .fetch_all(&app.pool)
        .await
        .unwrap()
    };
    connect("one").await;
    assert!(mails().await.is_empty(), "this site has no mail server");
    let bell = ed.get("/notifications").await.expect(200).json();
    assert_eq!(bell["unreadCount"], 1);
    let notice = &bell["notifications"][0];
    assert_eq!(notice["kind"], "app_connected");
    assert_eq!(notice["pageTitle"], "Claude");
    assert_eq!(notice["detail"], "claude.ai");
    assert_eq!(notice["readAt"], Value::Null);
    let theirs = other.get("/notifications").await.expect(200).json();
    assert_eq!(theirs["notifications"], json!([]));
    let id = notice["id"].as_str().unwrap();
    let read = format!("/notifications/{id}/read");
    other.post(&read, json!({})).await.expect(404);
    ed.post(&read, json!({})).await.expect(204);
    let bell = ed.get("/notifications").await.expect(200).json();
    assert_eq!(bell["unreadCount"], 0);
    assert!(bell["notifications"][0]["readAt"].is_string());

    sqlx::query(
        "INSERT INTO site_mail (site_id, enabled, settings, updated_at) VALUES (?, 1, '{}', 0)",
    )
    .bind(crate::testkit::SITE)
    .execute(&app.pool)
    .await
    .unwrap();
    connect("two").await;
    let mails = mails().await;
    assert_eq!(mails.len(), 1);
    let (to, subject, text) = &mails[0];
    assert_eq!(to, "ed@studio.test");
    assert_eq!(subject, "Claude is now connected to your site");
    assert!(text.contains("claude.ai") && text.contains("http://localhost:4848/editor/"));
    ed.post("/notifications/read-all", json!({}))
        .await
        .expect(204);
    let bell = ed.get("/notifications").await.expect(200).json();
    assert_eq!(bell["unreadCount"], 0);
}

#[tokio::test]
async fn a_person_hears_that_a_key_was_made() {
    let app = app().await;
    let ed = app.person("Ed", "editor").await;
    for change in [
        "UPDATE users SET email = 'ed@studio.test'",
        "INSERT INTO site_mail (site_id, enabled, settings, updated_at)
         SELECT id, 1, '{}', 0 FROM sites",
    ] {
        sqlx::query(change).execute(&app.pool).await.unwrap();
    }
    let body = json!({ "name": "Script", "level": "look", "days": null });
    let made = ed.post("/connect/keys", body).await.expect(201).json();
    let bell = ed.get("/notifications").await.expect(200).json();
    assert_eq!(bell["unreadCount"], 1);
    let notice = &bell["notifications"][0];
    assert_eq!(notice["kind"], "key_made");
    assert_eq!(notice["pageTitle"], "Script");
    let read = format!("/notifications/{}/read", notice["id"].as_str().unwrap());
    ed.post(&read, json!({})).await.expect(204);
    let bell = ed.get("/notifications").await.expect(200).json();
    assert_eq!(bell["unreadCount"], 0);
    let mails: Vec<(String, String)> = sqlx::query_as("SELECT subject, body FROM mail_outbox")
        .fetch_all(&app.pool)
        .await
        .unwrap();
    let [(subject, text)] = mails.as_slice() else {
        panic!("{mails:?}");
    };
    assert_eq!(subject, "A new key for your site: Script");
    assert!(text.contains("Look") && text.contains("/editor/?tab=AI%20apps"));
    assert!(!text.contains(made["key"].as_str().unwrap()));
}

#[tokio::test]
async fn an_owner_reaches_every_connection_however_many_there_are() {
    let app = app().await;
    let olga = app.person("Olga", "owner").await;
    key_of(&app, &olga.id, Level::Look).await;
    for n in 0..5 {
        let who = app.person(&format!("Vi {n}"), "viewer").await;
        for _ in 0..connections::MAX_PER_PERSON {
            key_of(&app, &who.id, Level::Look).await;
        }
    }
    // Many at the same moment, so that the time alone does not tell them apart.
    sqlx::query("UPDATE ai_connections SET created_at = created_at / 100000 * 100000")
        .execute(&app.pool)
        .await
        .unwrap();
    let mut answer = olga.get("/connect").await.expect(200).json();
    let mut ids = Vec::new();
    let mut parts = 0;
    loop {
        parts += 1;
        let lines = answer["connections"].as_array().unwrap();
        if parts == 1 {
            assert_eq!(lines[0]["mine"], true, "her own comes first");
        }
        ids.extend(
            lines
                .iter()
                .map(|one| one["id"].as_str().unwrap().to_owned()),
        );
        let Some(next) = answer["next"].as_str() else {
            break;
        };
        let path = format!("/connect/others?after={next}");
        answer = olga.get(&path).await.expect(200).json();
    }
    assert_eq!(parts, 3);
    assert_eq!(ids.len(), 251);
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 251);
    olga.get("/connect/others?after=x").await.expect(400);
    let ed = app.person("Ed", "editor").await;
    ed.get("/connect/others?after=1-a").await.expect(403);
    let list = ed.get("/connect").await.expect(200).json();
    assert_eq!(
        (&list["connections"], &list["next"]),
        (&json!([]), &Value::Null)
    );
}

#[tokio::test]
async fn what_was_connected_after_the_list_was_loaded_stays_new() {
    let app = app().await;
    let ed = app.person("Ed", "editor").await;
    let make = async |name: &str| {
        let body = json!({ "name": name, "level": "look", "days": null });
        ed.post("/connect/keys", body).await.expect(201);
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    };
    make("First").await;
    let list = ed.get("/notifications").await.expect(200).json();
    let at = list["seen"]["at"].as_str().unwrap();
    make("Second").await;
    let all = format!("/notifications/read-all?at={at}&guests=0");
    ed.post(&all, json!({})).await.expect(204);
    let list = ed.get("/notifications").await.expect(200).json();
    assert_eq!(list["unreadCount"], 1);
    assert_eq!(list["notifications"][0]["pageTitle"], "Second");
    assert_eq!(list["notifications"][0]["readAt"], Value::Null);
    assert!(list["notifications"][1]["readAt"].is_string());
    // The number counts them all, and those that are left out follow.
    for n in 0..25 {
        make(&n.to_string()).await;
    }
    let list = ed.get("/notifications").await.expect(200).json();
    assert_eq!(list["unreadCount"], 26);
    assert_eq!(list["notifications"].as_array().unwrap().len(), 20);
}
