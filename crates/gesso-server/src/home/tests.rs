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

/// `kind title` of the open drafts on Home, or of all of them.
async fn drafts(person: &Person, all: bool) -> Vec<String> {
    let path = format!("/sites/s/home?all={all}");
    let home = person.get(&path).await.expect(200).json();
    let rows = home["drafts"].as_array().unwrap();
    rows.iter()
        .map(|row| {
            let (kind, title) = (row["kind"].as_str(), row["title"].as_str());
            format!("{} {}", kind.unwrap(), title.unwrap())
        })
        .collect()
}

/// For drafts that may have been written in the same moment.
fn sorted(mut drafts: Vec<String>) -> Vec<String> {
    drafts.sort();
    drafts
}

async fn collection(owner: &Person, slug: &str) -> String {
    let new = json!({ "name": slug, "slug": slug });
    let made = owner.post("/sites/s/collections", new).await.expect(201);
    made.json()["id"].as_str().unwrap().to_owned()
}

async fn post(person: &Person, collection: &str, title: &str) -> String {
    let new = json!({ "slug": title.replace(' ', "-"), "data": { "title": title } });
    let path = format!("/collections/{collection}/items");
    let made = person.post(&path, new).await.expect(201);
    made.json()["id"].as_str().unwrap().to_owned()
}

/// Home once looked at the newest 200 texts that somebody wrote, published or
/// not. After an import or a busy month the older drafts were gone from it.
#[tokio::test]
async fn an_open_draft_stays_on_home_whatever_went_online_since() {
    let app = App::with(|config| config.rate_limit_burst = 10_000).await;
    let ann = app.person("ann", "owner").await;
    let posts = collection(&ann, "posts").await;
    let change = json!({ "set": { "title": "changed post" } });
    let page = app.page("page").await;
    ann.publish(&format!("/pages/{page}")).await.expect(200);
    let changed = post(&ann, &posts, "post").await;
    ann.publish(&format!("/items/{changed}")).await.expect(200);
    post(&ann, &posts, "new post").await;
    let new = json!({ "title": "new page" });
    ann.post("/pages", new).await.expect(201);
    let path = format!("/items/{changed}");
    ann.patch(&path, change).await.expect(200);
    let title = json!({ "title": "changed page" });
    ann.patch(&format!("/pages/{page}"), title)
        .await
        .expect(200);
    let open = [
        "item changed post",
        "item new post",
        "page changed page",
        "page new page",
    ];
    assert_eq!(sorted(drafts(&ann, false).await), open);

    let mut newer = Vec::new();
    for n in 0..250 {
        newer.push(post(&ann, &posts, &format!("newer-{n}")).await);
    }
    for some in newer.chunks(125) {
        let all = json!({ "action": "publish", "ids": some });
        let path = format!("/collections/{posts}/items/bulk");
        let done = ann.post(&path, all).await.expect(200).json();
        assert!(!done.to_string().contains("\"ok\":false"), "{done}");
    }
    assert_eq!(sorted(drafts(&ann, false).await), open);
    assert_eq!(sorted(drafts(&ann, true).await), open);

    // What goes online leaves the list.
    for path in [format!("/pages/{page}"), format!("/items/{changed}")] {
        ann.publish(&path).await.expect(200);
    }
    assert_eq!(
        sorted(drafts(&ann, true).await),
        ["item new post", "page new page"]
    );
}

/// Who made something, and the words of a block that was taken out before
/// anybody published it, stay noted for good. That made the later changes of
/// others look like those of the person who had made it.
#[tokio::test]
async fn what_others_change_is_theirs_and_not_the_makers() {
    let app = App::with(|config| config.rate_limit_burst = 10_000).await;
    let ann = app.person("ann", "owner").await;
    let ben = app.person("ben", "editor").await;
    let posts = collection(&ann, "posts").await;
    post(&ann, &posts, "old draft").await;
    let mut made = Vec::new();
    for n in 0..110 {
        made.push(post(&ann, &posts, &format!("made {n}")).await);
    }
    let all = json!({ "action": "publish", "ids": made });
    let path = format!("/collections/{posts}/items/bulk");
    let done = ann.post(&path, all).await.expect(200).json();
    assert!(!done.to_string().contains("\"ok\":false"), "{done}");
    for (n, id) in made.iter().enumerate() {
        let title = json!({ "set": { "title": format!("of ben {n}") } });
        ben.patch(&format!("/items/{id}"), title).await.expect(200);
    }
    assert_eq!(drafts(&ann, false).await, ["item old draft"]);
    assert_eq!(drafts(&ann, true).await, ["item old draft"]);
    assert_eq!(drafts(&ben, true).await.len(), 100);

    // Offline again it is a draft that Ann made, with a text of Ben.
    let off = format!("/items/{}/unpublish", made[0]);
    ann.post(&off, json!({})).await.expect(200);
    let both = ["item of ben 0", "item old draft"];
    assert_eq!(sorted(drafts(&ann, true).await), both);
    // And what Ann changes herself is hers as well.
    let title = json!({ "set": { "title": "of ann" } });
    let path = format!("/items/{}", made[1]);
    ann.patch(&path, title).await.expect(200);
    assert_eq!(drafts(&ann, true).await[0], "item of ann");
}

#[tokio::test]
async fn words_that_somebody_took_out_again_are_no_change_of_theirs() {
    let app = App::new().await;
    let ann = app.person("ann", "owner").await;
    let ben = app.person("ben", "editor").await;
    let page = app.page("prices").await;
    let root: String = sqlx::query_scalar("SELECT tree_json ->> 'id' FROM pages WHERE id = ?")
        .bind(&page)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    let id = gesso_core::content::new_id();
    let node = json!({ "id": id, "kind": "text", "children": [],
        "props": { "text": "Roses cost more in the week before the day of the mothers." } });
    let path = format!("/sites/s/pages/{page}/changes");
    for op in [
        json!({ "op": "insert", "parent": root, "index": 0, "node": node }),
        json!({ "op": "remove", "id": id }),
    ] {
        let change = json!({ "keep": true, "patch": [op] });
        ann.post(&path, change).await.expect(201);
    }
    let own = format!("/pages/{page}");
    let title = |to: &str| json!({ "title": to });
    ann.patch(&own, title("Prices")).await.expect(200);
    assert_eq!(drafts(&ann, true).await, ["page Prices"]);
    ann.publish(&own).await.expect(200);
    let left: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM text_authors WHERE target_id = ? AND field = '$words' AND seen = 0",
    )
    .bind(&page)
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert_eq!(left, 1, "the words are kept, should they be put elsewhere");
    ben.patch(&own, title("New prices")).await.expect(200);
    assert_eq!(drafts(&ann, true).await, [""; 0]);
    assert_eq!(drafts(&ben, true).await, ["page New prices"]);
}

/// Somebody limited to a folder or to one page finds nothing else, and nobody
/// finds the pages of another site.
#[tokio::test]
async fn home_keeps_to_the_own_pages() {
    let app = App::new().await;
    let whole = json!(["edit"]);
    let folder = json!([{ "kind": "folder", "at": "austin" }]);
    let tina = app.with_role("tina", whole.clone(), Some(folder)).await;
    let mut ids = Vec::new();
    for slug in ["austin", "austin/team", "austin-north", "boston", "theirs"] {
        ids.push(app.page(slug).await);
    }
    let one = json!([{ "kind": "page", "id": ids[3] }]);
    let paul = app.with_role("paul", whole.clone(), Some(one)).await;
    let gus = app.with_role("gus", whole, None).await;
    // They wrote in all of them while they still could.
    for person in [&tina, &paul, &gus] {
        for (at, id) in ids.iter().enumerate() {
            sqlx::query(
                "INSERT INTO text_authors (target_id, node, field, text, who_json, revision)
                 VALUES (?1, '', '$title', random(), json_array(json_object('user_id', ?2, 'at', ?3)), 1)",
            )
            .bind(id)
                        .bind(&person.id)
            .bind(9 - i64::try_from(at).unwrap())
            .execute(&app.pool)
            .await
            .unwrap();
        }
    }
    sqlx::query(
        "INSERT INTO sites (id, name, domain, created_at) VALUES ('t', 'Other', 'o.test', 0)",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    sqlx::query("UPDATE pages SET site_id = 't' WHERE id = ?")
        .bind(&ids[4])
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(
        drafts(&tina, true).await,
        ["page austin", "page austin/team"]
    );
    assert_eq!(drafts(&paul, true).await, ["page boston"]);
    let all = [
        "page austin",
        "page austin/team",
        "page austin-north",
        "page boston",
    ];
    assert_eq!(drafts(&gus, true).await, all);

    // The same for changes to what is online.
    sqlx::query(
        "UPDATE pages SET published_at = 1, published_slug = slug, published_title = 'Before',
             published_tree_json = tree_json, published_seo_json = seo_json",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    assert_eq!(
        drafts(&tina, true).await,
        ["page austin", "page austin/team"]
    );
    assert_eq!(drafts(&paul, true).await, ["page boston"]);
    assert_eq!(drafts(&gus, true).await, all);
}

#[tokio::test]
async fn home_lists_what_is_open_and_in_reach_and_nothing_else() {
    let app = App::new().await;
    let ann = app.person("ann", "owner").await;
    let ben = app.person("ben", "editor").await;
    assert_eq!(drafts(&ann, true).await, [""; 0]);
    let posts = collection(&ann, "posts").await;
    let news = collection(&ann, "news").await;
    let cleo = app.with_role("cleo", json!(["edit"]), None).await;

    let mut ids = Vec::new();
    for slug in ["a", "b", "c", "d"] {
        ids.push(post(&cleo, &posts, slug).await);
    }
    ids.push(post(&cleo, &news, "e").await);
    let part = json!({ "name": "hours" });
    let part = ann.post("/sites/s/parts", part).await.expect(201).json();
    post(&ben, &posts, "of ben").await;
    assert_eq!(drafts(&ann, true).await, ["part hours"], "{part}");
    assert_eq!(drafts(&ben, true).await, ["item of ben"]);
    let all = ["item a", "item b", "item c", "item d", "item e"];
    assert_eq!(sorted(drafts(&cleo, true).await), all);

    // In the trash, and back again.
    let gone = ann.delete(&format!("/items/{}", ids[3])).await;
    gone.expect(204);
    let left = ["item a", "item b", "item c", "item e"];
    assert_eq!(sorted(drafts(&cleo, true).await), left);
    let back = format!("/items/{}/restore", ids[3]);
    ann.post(&back, json!({})).await.expect(200);
    assert_eq!(sorted(drafts(&cleo, true).await), all);

    // Written in the same moment, they stand in the order of their ids.
    sqlx::query("UPDATE text_authors SET who_json = json_replace(who_json, '$[0].at', 7)")
        .execute(&app.pool)
        .await
        .unwrap();
    let mut same = ids
        .iter()
        .zip(["a", "b", "c", "d", "e"])
        .collect::<Vec<_>>();
    same.sort();
    let same: Vec<_> = same
        .iter()
        .map(|(_, slug)| format!("item {slug}"))
        .collect();
    assert_eq!(drafts(&cleo, true).await, same);

    // Of another site there is nothing, and outside of the own places neither.
    for sql in [
        "INSERT INTO sites (id, name, domain, created_at) VALUES ('t', 'Other', 'other.test', 0)",
        "INSERT INTO collections (id, site_id, name, slug, title_field)
         SELECT 'theirs', 't', name, slug, title_field FROM collections WHERE slug = 'posts'",
    ] {
        sqlx::query(sql).execute(&app.pool).await.unwrap();
    }
    sqlx::query("UPDATE items SET collection_id = 'theirs' WHERE id = ?")
        .bind(&ids[0])
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(drafts(&cleo, true).await.len(), 4);
    let places = json!([{ "kind": "collection", "id": news }]);
    sqlx::query("UPDATE roles SET reach = 'person'")
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET places = ? WHERE id = ?")
        .bind(places.to_string())
        .bind(&cleo.id)
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(drafts(&cleo, true).await, ["item e"]);
}

/// The first screen has six of them and the whole list a hundred, the last
/// edited first, however many are planned before them.
#[tokio::test]
async fn home_shows_the_latest_of_many_drafts() {
    let app = App::new().await;
    let ann = app.person("ann", "owner").await;
    let posts = collection(&ann, "posts").await;
    let count = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 400)";
    for sql in [
        format!(
            "{count} INSERT INTO items (id, collection_id, slug, data_json, position, created_at, updated_at)
             SELECT printf('item%022d', i), '{posts}', 'p' || i, '{{}}', i, 1, i FROM n"
        ),
        format!(
            "{count} INSERT INTO text_authors (target_id, node, field, text, who_json, revision)
             SELECT printf('item%022d', i), '', '$made', 0,
                 json_array(json_object('user_id', '{}', 'edits', 1, 'at', i)), 0 FROM n",
            ann.id
        ),
        format!(
            "{count} INSERT INTO schedules (target_kind, target_id, actor, publish_at, due_at, revision)
             SELECT 'item', printf('item%022d', i), '{}', '2099-01-01T00:00:00.000Z', 4070908800000, 1
             FROM n WHERE i > 150",
            ann.id
        ),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .execute(&app.pool)
            .await
            .unwrap();
    }
    let latest =
        |n: usize| -> Vec<String> { (0..n).map(|i| format!("item p{}", 150 - i)).collect() };
    assert_eq!(drafts(&ann, false).await, latest(6));
    assert_eq!(drafts(&ann, true).await, latest(100));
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

/// The pool of the tests has one connection. Whoever holds it and waits for another
/// one waits for good, and with as many people as connections all of them do.
#[tokio::test]
async fn home_needs_one_connection_where_backups_are_made_every_night() {
    let dir = tempfile::tempdir().unwrap();
    // Only its name counts here: there are no such backups of one in memory.
    let file = format!("sqlite://{}", dir.path().join("gesso.db").display());
    let app = App::with(|config| config.database_url = Some(file)).await;
    assert_eq!(app.pool.options().get_max_connections(), 1);
    assert!(app.state.config.database().file().is_some());
    let owner = app.person("ann", "owner").await;
    let home = owner.get("/sites/s/home");
    let home = tokio::time::timeout(std::time::Duration::from_secs(10), home).await;
    home.expect("it waits for another connection").expect(200);
}
