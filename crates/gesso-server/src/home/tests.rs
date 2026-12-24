use crate::testkit::{App, Person};
use serde_json::{json, Value};

/// `kind title` of everything that waits for somebody.
async fn waiting(person: &Person) -> Vec<String> {
    let desk = person.get("/sites/s/desk").await.expect(200).json();
    let rows = desk["waiting"].as_array().unwrap();
    rows.iter()
        .map(|row| {
            format!(
                "{} {}",
                row["kind"].as_str().unwrap(),
                row["title"].as_str().unwrap()
            )
        })
        .collect()
}

async fn review(person: &Person, page: &str, action: &str, note: &str) {
    let path = format!("/pages/{page}/approval");
    let now = person.get(&path).await.expect(200).json();
    let body = json!({ "action": action, "revision": now["revision"], "note": note });
    person.post(&path, body).await.expect(200);
}

fn titles(rows: &Value) -> Vec<&str> {
    let rows = rows.as_array().unwrap();
    rows.iter()
        .map(|row| row["title"].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn a_review_waits_for_those_who_decide_and_its_answer_for_the_writer() {
    let app = App::new().await;
    let owner = app.person("ann", "owner").await;
    let writer = app.person("will", "contributor").await;
    let reviewer = app.person("ray", "reviewer").await;
    let page = app.page("prices").await;
    writer
        .patch(&format!("/pages/{page}"), json!({ "title": "Prices" }))
        .await
        .expect(200);

    review(&writer, &page, "submit", "Is it right?").await;
    assert_eq!(waiting(&owner).await, ["review Prices"]);
    assert_eq!(waiting(&reviewer).await, ["review Prices"]);
    assert_eq!(waiting(&writer).await, [""; 0]);
    let desk = owner.get("/sites/s/desk").await.json();
    assert_eq!(desk["waiting"][0]["note"], "Is it right?");
    assert_eq!(desk["waiting"][0]["by"], "will");
    assert_eq!(desk["url"], Value::Null);
    // The look says so too: nobody sees the menu that is published now.
    let look = || async { owner.get("/sites/s/appearance").await.expect(200).json() };
    let doc = look().await;
    assert_eq!(doc["offline"], true, "{doc}");
    let path = "/sites/s/appearance";
    let saved = owner.put(path, doc).await.expect(200).json();
    assert_eq!(saved["offline"], Value::Null, "it is not stored: {saved}");

    review(&owner, &page, "request_changes", "The roses cost more.").await;
    assert_eq!(waiting(&owner).await, [""; 0]);
    assert_eq!(waiting(&reviewer).await, [""; 0]);
    assert_eq!(waiting(&writer).await, ["changes Prices"]);

    // An answer that asks for nothing goes once it is read.
    review(&writer, &page, "submit", "").await;
    review(&owner, &page, "approve", "").await;
    assert_eq!(waiting(&writer).await, ["review_approved Prices"]);
    let row = writer.get("/sites/s/desk").await.json()["waiting"][0].clone();
    let read = format!("/notifications/{}/read", row["id"].as_str().unwrap());
    writer.post(&read, json!({})).await.expect(204);
    assert_eq!(waiting(&writer).await, [""; 0]);

    app.person("vera", "viewer")
        .await
        .get("/sites/s/desk")
        .await
        .expect(200);
}

#[tokio::test]
async fn a_request_waits_for_those_who_can_settle_it() {
    let app = App::new().await;
    let owner = app.person("ann", "owner").await;
    let editor = app.person("ed", "editor").await;
    let reviewer = app.person("ray", "reviewer").await;
    let form = json!({ "title": "Survey", "fields": [{ "label": "Name", "kind": "text", "required": true }] });
    let made = owner.post("/sites/s/forms", form).await.expect(201).json();
    owner
        .put("/sites/s/policy", json!({ "requireApproval": true }))
        .await
        .expect(200);
    let ask = json!({ "kind": "form.close", "targetId": made["id"] });
    let writer = app.person("will", "contributor").await;
    writer.post("/sites/s/reviews", ask).await.expect(201);
    assert_eq!(waiting(&owner).await.len(), 1);
    assert_eq!(waiting(&editor).await, waiting(&owner).await);
    // Neither the writer nor a reviewer may close a form.
    assert_eq!(waiting(&reviewer).await, [""; 0]);
    assert_eq!(waiting(&writer).await, [""; 0]);
}

#[tokio::test]
async fn drafts_are_your_own_and_what_is_planned_stands_beside_them() {
    let app = App::new().await;
    let ann = app.person("ann", "owner").await;
    let ben = app.person("ben", "editor").await;
    for (person, slug) in [(&ann, "one"), (&ann, "two"), (&ben, "three")] {
        let page = app.page(slug).await;
        person
            .patch(
                &format!("/pages/{page}"),
                json!({ "title": slug.to_uppercase() }),
            )
            .await
            .expect(200);
        if slug == "two" {
            let at = json!({ "publish_at": "2099-05-07T09:00:00Z" });
            let revision =
                person.get(&format!("/pages/{page}/approval")).await.json()["revision"].clone();
            let mut body = at;
            body["revision"] = revision;
            person
                .post(&format!("/pages/{page}/schedule"), body)
                .await
                .expect(200);
        }
    }
    let home = ann.get("/sites/s/home").await.expect(200).json();
    assert_eq!(titles(&home["drafts"]), ["ONE"]);
    assert_eq!(titles(&home["next"]), ["TWO"]);
    assert_eq!(home["next"][0]["standing"]["pending"], "planned");
    let home = ben.get("/sites/s/home").await.expect(200).json();
    assert_eq!(titles(&home["drafts"]), ["THREE"]);
    assert_eq!(titles(&home["next"]), ["TWO"]);
}

#[tokio::test]
async fn messages_are_new_until_an_owner_looks() {
    let app = App::new().await;
    let owner = app.person("ann", "owner").await;
    let editor = app.person("ed", "editor").await;
    let of = async |person: &Person| {
        person.get("/sites/s/desk").await.expect(200).json()["messages"].clone()
    };
    assert_eq!(of(&owner).await, json!({ "forms": 0, "unread": 0 }));
    let form = json!({ "title": "Survey", "fields": [{ "label": "Name", "kind": "text", "required": true }] });
    let form = owner.post("/sites/s/forms", form).await.expect(201).json();
    let answer = async || {
        sqlx::query(
            "INSERT INTO form_submissions (form_id, answers, created_at) VALUES (?, '[]', 1)",
        )
        .bind(form["id"].as_str())
        .execute(&app.pool)
        .await
        .unwrap();
    };
    answer().await;
    assert_eq!(of(&owner).await, json!({ "forms": 1, "unread": 1 }));
    // Only owners may read them, so nobody else hears how many are new.
    assert_eq!(of(&editor).await, json!({ "forms": 1, "unread": 0 }));
    editor
        .post("/sites/s/messages/seen", json!({}))
        .await
        .expect(403);
    owner
        .post("/sites/s/messages/seen", json!({}))
        .await
        .expect(204);
    assert_eq!(of(&owner).await, json!({ "forms": 1, "unread": 0 }));
    answer().await;
    assert_eq!(of(&owner).await, json!({ "forms": 1, "unread": 1 }));
}
