use crate::testkit::{App, Person, SITE};
use axum::http::Method;
use serde_json::{json, Value};

/// Stands in the code, and nowhere else.
const CODE: &str = "only-owners-read-this";

async fn let_in(owner: &Person, revision: u64) -> Value {
    let html = format!("<form action='https://news.test/in'><!-- {CODE} --></form>");
    let change = json!({ "revision": revision, "on": true, "embeds": [
        { "id": "", "name": "Newsletter", "height": 200, "hosts": ["news.test"], "html": html },
    ] });
    let path = format!("/sites/{SITE}/code");
    owner.put(&path, change).await.expect(200).json()
}

/// Every address that answers a read, with what it may be asked here: this site
/// and the earlier looks of it.
async fn reads(person: &Person) -> Vec<String> {
    let at = format!("/sites/{SITE}/appearance/versions");
    let versions = person.get(&at).await.expect(200).json();
    let versions = versions["versions"].as_array().unwrap().iter();
    let one = |one: &Value| format!("/api/editor{at}/{}", one["id"].as_str().unwrap());
    let mut all: Vec<String> = versions.map(one).collect();
    for (address, methods) in person.addresses().await {
        // A stream has no end.
        if !methods.contains("GET") || address.ends_with("/stream") {
            continue;
        }
        let filled = ["{site_id}", "{site}"].iter();
        let filled = filled.fold(address, |path, name| path.replace(name, SITE));
        let filled = filled.replace("/sites/{id}", &format!("/sites/{SITE}"));
        if !filled.contains('{') {
            all.push(filled);
        }
    }
    all
}

#[tokio::test]
async fn code_from_other_services_is_in_no_answer_but_that_for_owners() {
    let app = App::with(|config| {
        config.rate_limit_burst = 1_000_000;
        config.site_limits.site_rate_limit_burst = 1_000_000;
    })
    .await;
    let owner = app.person("olga", "owner").await;
    let look = format!("/sites/{SITE}/appearance");
    let first = owner.get(&look).await.expect(200).json();
    let first = owner.put(&look, first).await.expect(200).json();
    let_in(&owner, first["revision"].as_u64().unwrap()).await;

    // A look after it keeps the code in what is stored of it.
    let mut doc = owner.get(&look).await.expect(200).json();
    doc["footer"] = json!({ "show": true, "text": "Bye" });
    let saved = owner.put(&look, doc.clone()).await.expect(200);
    assert!(!saved.text.contains(CODE), "{}", saved.text);

    let all = json!([
        "edit",
        "publish",
        "design",
        "manageAppearance",
        "manageSettings"
    ]);
    let people = [
        app.person("vera", "viewer").await,
        app.person("edda", "editor").await,
        app.with_role("rita", all, None).await,
    ];
    for person in &people {
        let reads = reads(person).await;
        for kind in [
            "/appearance",
            "/appearance/versions/",
            "/code",
            "/content.zip",
        ] {
            let there = reads.iter().any(|path| path.contains(kind));
            assert!(there, "{kind} in {reads:?}");
        }
        for path in reads {
            let said = person.whole(&path).await;
            assert_ne!(said.status, 429, "{path}");
            assert!(!said.text.contains(CODE), "{path}: {}", said.text);
        }
    }

    // Whoever may change the look, and gets it back.
    let rita = &people[2];
    let mut doc = rita.get(&look).await.expect(200).json();
    doc["footer"] = json!({ "show": true, "text": "Back soon" });
    let saved = rita.put(&look, doc).await.expect(200);
    assert!(!saved.text.contains(CODE), "{}", saved.text);
    let seen = json!({ "revision": saved.json()["revision"] });
    let versions = rita.get(&format!("{look}/versions")).await.json();
    let last = versions["versions"][1]["id"].as_str().unwrap().to_owned();
    let path = format!("{look}/versions/{last}/restore");
    let back = rita.post(&path, seen).await.expect(200);
    assert_eq!(back.json()["footer"]["text"], "Bye");
    assert!(!back.text.contains(CODE), "{}", back.text);

    // It is there all the same.
    let kept = owner.get(&format!("/sites/{SITE}/code")).await.expect(200);
    assert!(kept.text.contains(CODE), "{}", kept.text);
}

/// It comes to the pages at once, so a role of the site's own that holds the
/// settings is not enough.
#[tokio::test]
async fn only_an_owner_changes_code_from_other_services() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let kept = let_in(&owner, 0).await;
    let runs = json!([
        "edit",
        "publish",
        "design",
        "manageAppearance",
        "manageSettings"
    ]);
    let runs = app.with_role("rita", runs, None).await;
    let path = format!("/sites/{SITE}/code");
    let change = json!({ "revision": kept["revision"], "on": false });
    runs.put(&path, change.clone()).await.expect(403);
    let door = runs.knock(Method::PUT, &format!("/api/editor{path}")).await;
    door.expect(403);
    let seen = runs.get(&path).await.expect(200).json();
    let id = &kept["embeds"][0]["id"];
    let named = json!({ "on": true, "embeds": [{ "id": id, "name": "Newsletter" }] });
    assert_eq!(seen, named);
    owner.put(&path, change).await.expect(200);
}
