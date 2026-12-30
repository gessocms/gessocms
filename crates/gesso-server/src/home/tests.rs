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

    // Until it is online, everybody hears of it who may bring it there.
    let editor = app.person("ed", "editor").await;
    assert_eq!(waiting(&owner).await, ["ready Prices"]);
    assert_eq!(waiting(&editor).await, ["ready Prices"]);
    assert_eq!(waiting(&reviewer).await, [""; 0]);
    let list = "/dashboard/pages?status=approved";
    let found = owner.get(list).await.expect(200).json();
    assert_eq!(found["pages"].as_array().unwrap().len(), 1, "{found}");
    owner.publish(&format!("/pages/{page}")).await.expect(200);
    assert_eq!(waiting(&owner).await, [""; 0]);
    assert_eq!(waiting(&editor).await, [""; 0]);
    let found = owner.get(list).await.expect(200).json();
    assert_eq!(found["pages"], json!([]));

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
async fn a_message_is_new_until_an_owner_has_read_it() {
    let app = App::new().await;
    let owner = app.person("ann", "owner").await;
    let other = app.person("bea", "owner").await;
    let editor = app.person("ed", "editor").await;
    let of = async |person: &Person| {
        person.get("/sites/s/desk").await.expect(200).json()["messages"].clone()
    };
    assert_eq!(of(&owner).await, json!({ "forms": 0, "unread": 0 }));
    let form = json!({ "title": "Survey", "fields": [{ "label": "Name", "kind": "text", "required": true }] });
    let mut forms = Vec::new();
    for _ in 0..2 {
        let made = owner.post("/sites/s/forms", form.clone()).await.expect(201);
        forms.push(made.json()["id"].as_str().unwrap().to_owned());
    }
    // Of another site, which comes later.
    forms.push("theirs".to_owned());
    let answer = async |form: usize, text: &str| -> i64 {
        sqlx::query_scalar(
            "INSERT INTO form_submissions (form_id, answers, created_at) VALUES (?, ?, 1) RETURNING id",
        )
        .bind(&forms[form])
        .bind(json!([text]).to_string())
        .fetch_one(&app.pool)
        .await
        .unwrap()
    };
    let list = async |person: &Person| -> Vec<(String, bool)> {
        let sent = person.get("/sites/s/messages").await.expect(200).json();
        let rows = sent["messages"].as_array().unwrap().clone();
        rows.iter()
            .map(|row| {
                (
                    row["answers"][0].as_str().unwrap().to_owned(),
                    row["read"] == true,
                )
            })
            .collect()
    };
    let read = async |body: Value| owner.post("/sites/s/messages/read", body).await.expect(204);
    let first = answer(0, "one").await;
    let second = answer(1, "two").await;
    let third = answer(0, "three").await;
    // The newest stands first, whatever form it came from. Looking at the list reads nothing.
    let row = |text: &str, read| (text.to_owned(), read);
    assert_eq!(
        list(&owner).await,
        [row("three", false), row("two", false), row("one", false)]
    );
    assert_eq!(of(&owner).await, json!({ "forms": 2, "unread": 3 }));
    let path = format!("/sites/s/messages?form={}", forms[1]);
    let one = owner.get(&path).await.expect(200).json();
    assert_eq!(one["messages"].as_array().unwrap().len(), 1);
    assert_eq!(one["messages"][0]["answers"], json!(["two"]));
    // Only owners may read them, so nobody else hears how many are new.
    assert_eq!(of(&editor).await, json!({ "forms": 2, "unread": 0 }));
    editor.get("/sites/s/messages").await.expect(403);
    editor
        .post("/sites/s/messages/read", json!({ "ids": [first] }))
        .await
        .expect(403);

    read(json!({ "ids": [third] })).await;
    assert_eq!(
        list(&owner).await,
        [row("three", true), row("two", false), row("one", false)]
    );
    assert_eq!(of(&owner).await["unread"], 2);
    assert_eq!(of(&other).await["unread"], 3);
    read(json!({ "ids": [first] })).await;
    assert_eq!(
        list(&owner).await,
        [row("three", true), row("two", false), row("one", true)]
    );
    read(json!({ "ids": [second] })).await;
    assert_eq!(of(&owner).await["unread"], 0);
    // What is read without a gap is one number, not a row for each.
    let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM messages_read")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(kept, 0);

    // Another site keeps its messages to itself, also when its form is asked for.
    for sql in [
        "INSERT INTO sites (id, name, domain, created_at) VALUES ('t', 'Other', 'other.test', 0)",
        "INSERT INTO forms (id, site_id, title, fields, settings, created_at)
         SELECT 'theirs', 't', title, fields, settings, created_at FROM forms LIMIT 1",
    ] {
        sqlx::query(sql).execute(&app.pool).await.unwrap();
    }
    let theirs = answer(2, "not yours").await;
    assert_eq!(list(&owner).await.len(), 3);
    let asked = owner.get("/sites/s/messages?form=theirs").await;
    assert_eq!(asked.expect(200).json()["messages"], json!([]));
    assert_eq!(of(&owner).await, json!({ "forms": 2, "unread": 0 }));
    read(json!({ "ids": [theirs] })).await;
    read(json!({ "upTo": theirs })).await;
    let marked = sqlx::query_scalar::<_, i64>(
        "SELECT (SELECT count(*) FROM messages_read WHERE submission_id = ?1)
              + (SELECT count(*) FROM messages_seen WHERE site_id = 't')",
    );
    let marked = marked.bind(theirs).fetch_one(&app.pool).await.unwrap();
    assert_eq!(marked, 0);

    // What came in after the list was shown stays new.
    let fourth = answer(0, "four").await;
    answer(0, "five").await;
    read(json!({ "upTo": fourth })).await;
    assert_eq!(
        list(&owner).await[..2],
        [row("five", false), row("four", true)]
    );
    assert_eq!(of(&owner).await["unread"], 1);
    for wrong in [json!({}), json!({ "ids": [1], "upTo": 1 })] {
        owner
            .post("/sites/s/messages/read", wrong)
            .await
            .expect(400);
    }
}

#[tokio::test]
async fn messages_come_in_batches() {
    let app = App::new().await;
    let owner = app.person("ann", "owner").await;
    let form = json!({ "title": "Survey", "fields": [{ "label": "Name", "kind": "text", "required": true }] });
    let form = owner.post("/sites/s/forms", form).await.expect(201).json();
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 30)
         INSERT INTO form_submissions (form_id, answers, created_at) SELECT ?, '[\"a\"]', i FROM n",
    )
    .bind(form["id"].as_str())
    .execute(&app.pool)
    .await
    .unwrap();
    let first = owner.get("/sites/s/messages").await.expect(200).json();
    // Whether a mail about new ones would arrive: this server sends none.
    assert_eq!(first["mail"], "none");
    assert_eq!(first["messages"].as_array().unwrap().len(), 25);
    let rest = format!("/sites/s/messages?before={}", first["nextBefore"]);
    let rest = owner.get(&rest).await.expect(200).json();
    assert_eq!(rest["messages"].as_array().unwrap().len(), 5);
    assert_eq!(rest["nextBefore"], Value::Null);
}

/// The writer is told that it was approved, everybody who may publish that it
/// is ready, and nobody twice.
#[tokio::test]
async fn an_approval_is_told_to_everybody_who_may_publish() {
    let app = App::new().await;
    let owner = app.person("ann", "owner").await;
    let editor = app.person("ed", "editor").await;
    app.person("ray", "reviewer").await;
    app.person("vera", "viewer").await;
    let writer = app.person("will", "contributor").await;
    let page = app.page("prices").await;
    let own = format!("/pages/{page}");
    let told = async || -> Vec<(String, String)> {
        let sql = "SELECT u.name, n.detail FROM editorial_notifications n
             JOIN users u ON u.id = n.recipient_id WHERE n.kind = 'review_approved'
             ORDER BY u.name, n.rowid";
        let all = sqlx::query_as(sql).fetch_all(&app.pool).await.unwrap();
        sqlx::query("DELETE FROM editorial_notifications")
            .execute(&app.pool)
            .await
            .unwrap();
        all
    };
    let title = |to: &str| json!({ "title": to });
    writer.patch(&own, title("Prices")).await.expect(200);
    review(&writer, &page, "submit", "").await;
    told().await;
    review(&owner, &page, "approve", "").await;
    let ready = "It is not online yet. It is ready to publish.";
    let expected = [("ed", ready), ("will", "")].map(|(a, b)| (a.to_owned(), b.to_owned()));
    assert_eq!(told().await, expected);

    // Somebody who may publish and sent it reads that it waits for them too.
    editor.patch(&own, title("New prices")).await.expect(200);
    review(&editor, &page, "submit", "").await;
    told().await;
    review(&owner, &page, "approve", "").await;
    assert_eq!(told().await, [("ed".to_owned(), ready.to_owned())]);
    let now = gesso_db::now_ms();
    let window = format!(
        "/dashboard/calendar?site={}&start={now}&end={}",
        crate::testkit::SITE,
        now + 86_400_000
    );
    let calendar = editor.get(&window).await.expect(200).json();
    assert_eq!(calendar["ready"][0]["id"], json!(page), "{calendar}");
    assert_eq!(calendar["approvals"], json!([]));
    editor.publish(&own).await.expect(200);
    let calendar = editor.get(&window).await.expect(200).json();
    assert_eq!(calendar["ready"], json!([]));
}

/// The calendar has what went online by hand on its day, and until when
/// somebody waits for a review of a release.
#[tokio::test]
async fn the_calendar_shows_what_went_online_and_by_when_a_release_is_wanted() {
    let app = App::new().await;
    let owner = app.person("ann", "owner").await;
    app.person("ray", "reviewer").await;
    let (hand, plan) = (app.page("hand").await, app.page("plan").await);
    for page in [&hand, &plan] {
        owner.publish(&format!("/pages/{page}")).await.expect(200);
    }
    let now = gesso_db::now_ms();
    sqlx::query(
        "INSERT INTO schedules (target_kind, target_id, actor, publish_at, due_at, status, revision)
         VALUES ('page', ?, ?, '2026-01-01T00:00:00.000Z', ?, 'published', 1)",
    )
    .bind(&plan)
    .bind(&owner.id)
    .bind(now - 60_000)
    .execute(&app.pool)
    .await
    .unwrap();
    let release = json!({ "name": "Spring" });
    let made = owner
        .post("/sites/s/releases", release)
        .await
        .expect(201)
        .json();
    sqlx::query("UPDATE releases SET review = 'in_review', due_on = '2031-05-04' WHERE id = ?")
        .bind(made["id"].as_str().unwrap())
        .execute(&app.pool)
        .await
        .unwrap();
    let window = |start: i64| {
        let (site, end) = (crate::testkit::SITE, start + 2 * 86_400_000);
        format!("/dashboard/calendar?site={site}&start={start}&end={end}")
    };
    let day = owner
        .get(&window(now - 86_400_000))
        .await
        .expect(200)
        .json();
    let online = day["online"].as_array().unwrap();
    assert_eq!(online.len(), 1, "a plan is shown once: {day}");
    assert_eq!(
        (&online[0]["id"], &online[0]["title"]),
        (&json!(hand), &json!("hand"))
    );
    assert_eq!(day["moreOnline"], false);
    assert_eq!(day["wanted"][0]["dueOn"], "2031-05-04");
    let later = owner
        .get(&window(now + 86_400_000))
        .await
        .expect(200)
        .json();
    assert_eq!(later["online"], json!([]));
}

#[tokio::test]
async fn pages_with_one_title_say_their_language_on_a_site_with_several() {
    let app = App::new().await;
    let owner = app.person("ann", "owner").await;
    let writer = app.person("will", "contributor").await;
    let more = json!({ "languages": ["pt-BR"], "pagesChangeLanguage": true });
    let pages = [app.page("prices").await, app.page("pt-br/precos").await];
    let name = async |title: &str| {
        for page in &pages {
            let body = json!({ "title": title });
            let path = format!("/pages/{page}");
            writer.patch(&path, body).await.expect(200);
        }
    };
    let said = |rows: &Value| -> Vec<String> {
        let rows = rows.as_array().unwrap().iter();
        let mut said: Vec<_> = rows
            .map(|row| format!("{} {}", row["title"], row["language"]))
            .collect();
        said.sort();
        said
    };
    let home = async || writer.get("/sites/s/home").await.expect(200).json();
    name("Maple").await;
    assert_eq!(said(&home().await["drafts"]), [r#""Maple" null"#; 2]);

    owner.patch("/sites/s", more).await.expect(200);
    let both = [
        r#""Maple" "English""#.to_owned(),
        r#""Maple" "Português""#.to_owned(),
    ];
    assert_eq!(said(&home().await["drafts"]), both);
    for page in &pages {
        review(&writer, page, "submit", "").await;
    }
    let desk = owner.get("/sites/s/desk").await.json();
    assert_eq!(said(&desk["waiting"]), both);
    let found = owner.get("/sites/s/find?in=all&q=maple").await.expect(200);
    assert_eq!(said(&found.json()["hits"]), both);
}
