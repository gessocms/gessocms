//! What visitors sent with a form is for the people who may read messages,
//! whichever way somebody else asks.

use super::*;
use crate::testkit::Person;
use std::io::Read;

/// Stands in a message, and nowhere else.
const SECRET: &str = "only-for-who-reads-messages";

/// An answer as text, with the files inside when it is a zip.
fn opened(bytes: &[u8]) -> String {
    let mut text = String::from_utf8_lossy(bytes).into_owned();
    if let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(bytes)) {
        for at in 0..zip.len() {
            let mut file = Vec::new();
            zip.by_index(at).unwrap().read_to_end(&mut file).unwrap();
            text.push_str(&String::from_utf8_lossy(&file));
        }
    }
    text
}

struct Place {
    form: String,
    hook: String,
    delivery: String,
    page: String,
}

/// Every address that answers a read, about this form and its webhook.
async fn reads(person: &Person, at: &Place) -> Vec<String> {
    let mut all = Vec::new();
    for (address, methods) in person.addresses().await {
        // A stream has no end.
        if !methods.contains("GET") || address.ends_with("/stream") {
            continue;
        }
        let own = match () {
            () if address.contains("/webhooks/") => &at.hook,
            () if address.contains("/pages/") => &at.page,
            () => crate::testkit::SITE,
        };
        let filled = [
            ("{form_id}", &*at.form),
            ("{delivery_id}", &*at.delivery),
            ("{site_id}", crate::testkit::SITE),
            ("{site}", crate::testkit::SITE),
            ("{submission_id}", "1"),
            ("{id}", own),
        ];
        let filled = filled.iter();
        all.push(filled.fold(address, |path, (name, id)| path.replace(name, id)));
    }
    all.retain(|path| !path.contains('{'));
    all
}

#[tokio::test]
async fn messages_reach_nobody_who_may_not_read_them() {
    let app = App::with(|config| {
        config.webhook_test_allow_loopback = true;
        config.rate_limit_burst = 1_000_000;
        config.site_limits.site_rate_limit_burst = 1_000_000;
        config.public_api.graphql_introspection = true;
    })
    .await;
    let owner = app.person("olga", "owner").await;
    let form = json!({ "title": "Contact",
        "fields": [{ "label": "Text", "kind": "textarea", "required": true }] });
    let form = owner.post("/sites/s/forms", form).await.expect(201).json();
    let form = form["id"].as_str().unwrap().to_owned();
    let hook = json!({ "url": "http://127.0.0.1:9/", "events": ["form.submitted"] });
    let hook = owner.post("/webhooks", hook).await.expect(201).json();
    let hook = hook["id"].as_str().unwrap().to_owned();
    let sent = app
        .submit(&format!("/forms/{form}"), &format!("field0={SECRET}"))
        .await;
    assert!(sent.is_success() || sent.is_redirection(), "{sent}");
    let delivery: String = sqlx::query_scalar("SELECT id FROM webhook_deliveries")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    let page = app.page("contact").await;
    owner.publish(&format!("/pages/{page}")).await.expect(200);
    let place = Place {
        form: form.clone(),
        hook: hook.clone(),
        delivery,
        page,
    };

    // It is there, and the addresses below are the right ones.
    let all = reads(&owner, &place).await;
    let mut there = Vec::new();
    for path in &all {
        if opened(owner.whole(path).await.text.as_bytes()).contains(SECRET) {
            there.push(path.rsplit('/').next().unwrap().to_owned());
        }
    }
    for kind in [
        "messages",
        "submissions",
        "submissions.csv",
        &*place.delivery,
    ] {
        assert!(there.iter().any(|path| path == kind), "{kind} in {there:?}");
    }

    let every = json!([
        "edit",
        "comment",
        "publish",
        "approve",
        "manageSchema",
        "design",
        "manageAppearance",
        "delete",
        "purge",
        "manageTeam",
        "manageSettings",
        "bypassApproval"
    ]);
    let people = [
        app.person("vera", "viewer").await,
        app.person("edda", "editor").await,
        app.with_role("rita", every, None).await,
    ];
    let mut told = Vec::new();
    for person in &people {
        for path in &all {
            let said = person.whole(path).await;
            assert_ne!(said.status, 429, "{path}");
            if said.text.contains(SECRET) {
                told.push(path.clone());
            }
        }
    }
    assert!(told.is_empty(), "{told:?}");
    let rita = &people[2];
    for path in ["/export.zip", "/content.zip"] {
        let made = rita.get(path).await;
        if made.status == 200 {
            let made = opened(&rita.bytes(path).await);
            assert!(!made.contains(SECRET), "{path}");
        }
    }

    // Nor can they have the next ones sent somewhere.
    let elsewhere = json!({ "url": "http://127.0.0.1:7/", "events": ["form.submitted"] });
    rita.post("/webhooks", elsewhere).await.expect(403);
    let hook = format!("/webhooks/{hook}");
    let moved = json!({ "url": "http://127.0.0.1:7/" });
    rita.patch(&hook, moved).await.expect(403);
    let same = json!({ "enabled": false, "events": ["form.submitted"] });
    rita.patch(&hook, same).await.expect(200);
    let quiet = json!({ "url": "http://127.0.0.1:7/", "events": ["page.published"] });
    let quiet = rita.post("/webhooks", quiet).await.expect(201).json();
    let quiet = format!("/webhooks/{}", quiet["id"].as_str().unwrap());
    let more = json!({ "events": ["page.published", "form.submitted"] });
    rita.patch(&quiet, more).await.expect(403);
    rita.patch(&quiet, json!({ "enabled": false }))
        .await
        .expect(200);
    let form = format!("/sites/s/forms/{form}");
    for settings in [
        json!({ "notifyEmail": "rita@elsewhere.test" }),
        json!({ "smtpHost": "mail.elsewhere.test" }),
    ] {
        let change = json!({ "settings": settings });
        rita.patch(&form, change).await.expect(403);
    }
    let cap = json!({ "settings": { "maxSubmissions": 5 } });
    rita.patch(&form, cap).await.expect(204);

    // An app has no tool for it, whoever connected it.
    let key = key_of(&app, &owner.id, Level::Publish).await;
    for (tool, arguments) in [
        ("get_site", json!({})),
        ("find_content", json!({ "text": SECRET })),
        ("find_content", json!({ "text": "Contact" })),
        ("read_content", json!({ "address": place.form })),
        ("read_content", json!({ "address": "/contact/" })),
    ] {
        let said = use_tool(&app, &key, tool, arguments).await;
        // What was asked for stands in the answer.
        let hidden = said.text.replace(&format!("\\\"{SECRET}\\\""), "");
        assert!(!hidden.contains(SECRET), "{tool}: {}", said.text);
    }

    // The public addresses, and what stands in the folder.
    let schema = json!({ "query": "{ __schema { types { name fields { name } } } }" });
    let schema = Request::post("/graphql")
        .header(header::HOST, "localhost:4848")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(schema.to_string()))
        .unwrap();
    let schema = app.send(schema).await.expect(200).json();
    let types = schema["data"]["__schema"]["types"].as_array().unwrap();
    let own = types
        .iter()
        .filter(|of| !of["name"].as_str().unwrap().starts_with("__"));
    for of in own {
        let of = of.to_string().to_lowercase();
        for word in ["submission", "message", "answer", "form\""] {
            assert!(!of.contains(word), "{word} in {of}");
        }
    }
    assert_eq!(crate::publish::owe(&app.state).pay().await, "ok");
    let mut folders = vec![app.state.public_dir.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let text = opened(&std::fs::read(&path).unwrap());
                assert!(!text.contains(SECRET), "{}", path.display());
            }
        }
    }
}
