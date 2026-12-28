//! What a release promises: all of it or none, one review, one plan and one
//! way back.

use super::*;
use crate::testkit::{App, Person, SITE};

const DAY: i64 = 86_400_000;

fn at(from_now: i64) -> String {
    gesso_db::schedules::moment(gesso_db::now_ms() + from_now)
}

async fn new(who: &Person, drafts: &[&str]) -> String {
    let made = who
        .post("/sites/s/releases", json!({ "name": "Spring" }))
        .await;
    let id = made.expect(201).json()["id"].as_str().unwrap().to_owned();
    let of = format!("/releases/{id}/entries");
    if !drafts.is_empty() {
        who.post(&of, json!({ "drafts": drafts })).await.expect(200);
    }
    id
}

async fn seen(who: &Person, id: &str) -> Value {
    let view = who.get(&format!("/releases/{id}")).await.expect(200).json();
    let entries = view["entries"].as_array().unwrap().iter();
    entries
        .map(|entry| json!({ "id": entry["id"], "seen": entry["seen"] }))
        .collect()
}

async fn online(app: &App, page: &str) -> bool {
    sqlx::query_scalar("SELECT published_at IS NOT NULL FROM pages WHERE id = ?")
        .bind(page)
        .fetch_one(&app.pool)
        .await
        .unwrap()
}

async fn slug(app: &App, page: &str, slug: &str) {
    sqlx::query("UPDATE pages SET slug = ?, revision = revision + 1, updated_at = ? WHERE id = ?")
        .bind(slug)
        .bind(gesso_db::now_ms())
        .bind(page)
        .execute(&app.pool)
        .await
        .unwrap();
}

async fn fire(app: &App, id: &str) {
    for sql in [
        "UPDATE releases SET due_at = 1 WHERE id = ?",
        "UPDATE schedules SET due_at = 1 WHERE release_id = ?",
    ] {
        sqlx::query(sql).bind(id).execute(&app.pool).await.unwrap();
    }
    let now = gesso_db::now_ms();
    crate::publish::schedule::fire_due(&app.state, now)
        .await
        .unwrap();
}

#[tokio::test]
async fn everything_goes_online_together_and_comes_back_together() {
    let app = App::new().await;
    let ana = app.person("Ana", "owner").await;
    let (old, new_page, gone) = (
        app.page("old").await,
        app.page("new").await,
        app.page("gone").await,
    );
    ana.publish(&format!("/pages/{old}")).await;
    ana.publish(&format!("/pages/{gone}")).await;
    slug(&app, &old, "moved").await;
    // The new page takes the address that the old one gives up, so the order
    // of the entries would refuse it.
    slug(&app, &new_page, "old").await;
    let id = new(&ana, &[&new_page, &old]).await;
    let of = format!("/releases/{id}");
    let entries = format!("{of}/entries");
    let leaves = json!({ "change": { "kind": "unpublish", "id": gone } });
    ana.post(&entries, leaves).await.expect(200);
    let leads = json!({ "change": { "kind": "redirect.create", "from": "/away", "to": old } });
    ana.post(&entries, leads).await.expect(200);

    let looked = ana
        .post(&format!("{of}/check"), json!({}))
        .await
        .expect(200)
        .json();
    assert_eq!(looked["problems"], json!([]));
    assert!(!online(&app, &new_page).await, "looking changes nothing");

    let body = json!({ "seen": seen(&ana, &id).await });
    let done = ana
        .post(&format!("{of}/publish"), body)
        .await
        .expect(200)
        .json();
    assert_eq!(done["state"], "published");
    assert!(online(&app, &new_page).await && !online(&app, &gone).await);
    let live: Vec<String> = sqlx::query_scalar(
        "SELECT published_slug FROM pages WHERE published_at IS NOT NULL ORDER BY published_slug",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap();
    assert_eq!(live, ["moved", "old"]);

    let back = ana
        .post(&format!("{of}/put-back"), json!({}))
        .await
        .expect(200)
        .json();
    assert_eq!(back["state"], "put_back");
    assert!(!online(&app, &new_page).await && online(&app, &gone).await);
    let live: String = sqlx::query_scalar("SELECT published_slug FROM pages WHERE id = ?")
        .bind(&old)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(live, "old");
    let away: i64 = sqlx::query_scalar("SELECT count(*) FROM redirects WHERE source = 'away'")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(away, 0);
    assert_eq!(app.audit("release.put_back").await.len(), 1);

    // The same again, in a new release.
    let again = json!({ "name": "Spring again", "from": id });
    let again = ana
        .post("/sites/s/releases", again)
        .await
        .expect(201)
        .json();
    assert_eq!(again["entries"].as_array().unwrap().len(), 4);
}

#[tokio::test]
async fn one_thing_in_the_way_keeps_all_of_it_offline() {
    let app = App::new().await;
    let ana = app.person("Ana", "owner").await;
    let (one, two, taken) = (
        app.page("one").await,
        app.page("two").await,
        app.page("taken").await,
    );
    ana.publish(&format!("/pages/{taken}")).await;
    let id = new(&ana, &[&one, &two]).await;
    slug(&app, &two, "taken-2").await;
    sqlx::query("UPDATE pages SET published_slug = 'taken-2' WHERE id = ?")
        .bind(&taken)
        .execute(&app.pool)
        .await
        .unwrap();
    let body = json!({ "seen": seen(&ana, &id).await });
    let refused = ana
        .post(&format!("/releases/{id}/publish"), body.clone())
        .await;
    let refused = refused.expect(422).json();
    assert_eq!(refused["problems"][0]["id"], two.as_str(), "{refused}");
    assert!(!online(&app, &one).await);
    let later = json!({ "publishAt": at(DAY), "seen": body["seen"] });
    ana.post(&format!("/releases/{id}/schedule"), later)
        .await
        .expect(422);
}

#[tokio::test]
async fn what_nobody_saw_does_not_go_online() {
    let app = App::new().await;
    let ana = app.person("Ana", "owner").await;
    let (one, two) = (app.page("one").await, app.page("two").await);
    let id = new(&ana, &[&one]).await;
    let publish = format!("/releases/{id}/publish");
    let old = json!({ "seen": seen(&ana, &id).await });
    let entries = format!("/releases/{id}/entries");
    ana.post(&entries, json!({ "drafts": [two] }))
        .await
        .expect(200);
    let moved = ana.post(&publish, old).await.expect(409).json();
    assert_eq!(moved["what"], "release");
    let old = json!({ "seen": seen(&ana, &id).await });
    slug(&app, &two, "two-2").await;
    let moved = ana.post(&publish, old).await.expect(409).json();
    assert_eq!(moved["what"], "text");
    assert!(!online(&app, &one).await);

    // A draft is in one release at a time.
    let other = ana
        .post("/sites/s/releases", json!({ "name": "Other" }))
        .await
        .expect(201)
        .json();
    let other = format!("/releases/{}/entries", other["id"].as_str().unwrap());
    ana.post(&other, json!({ "drafts": [one] }))
        .await
        .expect(422);
    // Of many that were ticked in a list the others go in, and it says which not.
    let (three, four) = (app.page("three").await, app.page("four").await);
    ana.publish(&format!("/pages/{four}")).await;
    let ticked = json!({ "ticked": [one, three, four] });
    let now = ana.post(&other, ticked).await.expect(200).json();
    assert_eq!(now["entries"].as_array().unwrap().len(), 1);
    assert_eq!(now["entries"][0]["targetId"], three);
    let left = [
        "“one” is in the release “Spring” already.",
        "Visitors see “four” as it is already.",
    ];
    assert_eq!(now["left"], json!(left));
}

#[tokio::test]
async fn a_planned_release_goes_online_as_it_was_planned() {
    let app = App::new().await;
    let ana = app.person("Ana", "owner").await;
    let (one, two) = (app.page("one").await, app.page("two").await);
    let id = new(&ana, &[&one, &two]).await;
    let of = format!("/releases/{id}");
    let later = json!({ "publishAt": at(DAY), "seen": seen(&ana, &id).await });
    let planned = ana
        .post(&format!("{of}/schedule"), later)
        .await
        .expect(200)
        .json();
    assert_eq!(planned["state"], "planned");
    assert_eq!(planned["entries"][0]["standing"]["releaseId"], id.as_str());

    // Nobody moves one of them alone, or changes what is in it.
    let alone = ana
        .call(
            axum::http::Method::DELETE,
            &format!("/pages/{one}/schedule"),
            json!(null),
        )
        .await;
    assert_eq!(alone.expect(409).json()["error"], "in_release");
    let entry = planned["entries"][0]["id"].as_str().unwrap();
    ana.delete(&format!("{of}/entries/{entry}"))
        .await
        .expect(409);

    // Typing goes on, and what was planned goes online.
    slug(&app, &two, "two-later").await;
    fire(&app, &id).await;
    assert!(online(&app, &one).await);
    let live: String = sqlx::query_scalar("SELECT published_slug FROM pages WHERE id = ?")
        .bind(&two)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(live, "two");
    let now = ana.get(&of).await.expect(200).json();
    assert_eq!(now["state"], "published");
    let told: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM editorial_notifications WHERE kind = 'release_published' AND release_id = ?",
    )
    .bind(&id)
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert_eq!(told, 1);
    ana.post(&format!("{of}/put-back"), json!({}))
        .await
        .expect(200);
    assert!(!online(&app, &one).await && !online(&app, &two).await);
}

#[tokio::test]
async fn a_plan_that_cannot_be_kept_says_so_and_publishes_nothing() {
    let app = App::new().await;
    let ana = app.person("Ana", "owner").await;
    let bea = app.person("Bea", "editor").await;
    let (one, two) = (app.page("one").await, app.page("two").await);
    let id = new(&bea, &[&one, &two]).await;
    let of = format!("/releases/{id}");
    let later = json!({ "publishAt": at(DAY), "seen": seen(&bea, &id).await });
    bea.post(&format!("{of}/schedule"), later).await.expect(200);
    sqlx::query("UPDATE users SET role = 'viewer' WHERE id = ?")
        .bind(&bea.id)
        .execute(&app.pool)
        .await
        .unwrap();
    fire(&app, &id).await;
    let now = ana.get(&of).await.expect(200).json();
    assert_eq!(now["state"], "open");
    assert!(
        now["reason"]
            .as_str()
            .unwrap()
            .contains("no longer publish"),
        "{now}"
    );
    assert!(!online(&app, &one).await && !online(&app, &two).await);
    let plans: i64 = sqlx::query_scalar("SELECT count(*) FROM schedules")
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert_eq!(plans, 0);
}

#[tokio::test]
async fn one_review_is_enough_for_all_of_it() {
    let app = App::new().await;
    let ana = app.person("Ana", "owner").await;
    let bea = app.person("Bea", "editor").await;
    let cem = app.person("Cem", "editor").await;
    ana.put("/sites/s/policy", json!({ "requireApproval": true }))
        .await
        .expect(200);
    let (one, two) = (app.page("one").await, app.page("two").await);
    let id = new(&bea, &[&one, &two]).await;
    let of = format!("/releases/{id}");
    let review = format!("{of}/review");
    let ask = json!({
        "action": "submit", "note": "Please", "seen": seen(&bea, &id).await,
        "reviewers": [cem.id], "due_on": "2031-05-01",
    });
    let sent = bea.post(&review, ask).await.expect(200).json();
    assert_eq!(sent["asked"][0]["name"], "Cem");
    assert_eq!(sent["dueOn"], "2031-05-01");
    let body = json!({ "seen": seen(&bea, &id).await });
    bea.post(&format!("{of}/publish"), body).await.expect(409);

    // One row that asks Cem, and none for each draft or for Ana.
    let waiting = |list: &Value| -> Vec<String> {
        let rows = list["waiting"].as_array().unwrap().iter();
        rows.map(|row| row["kind"].as_str().unwrap().to_owned())
            .collect()
    };
    let home = cem.get("/sites/s/desk").await.expect(200).json();
    assert_eq!(waiting(&home), ["release_review"], "{home}");
    let home = ana.get("/sites/s/desk").await.expect(200).json();
    assert!(waiting(&home).is_empty(), "{home}");
    // Nobody is left alone with it when he may not approve any more.
    let role = |role: &'static str| {
        let set = sqlx::query("UPDATE users SET role = ? WHERE id = ?");
        set.bind(role).bind(&cem.id).execute(&app.pool)
    };
    role("viewer").await.unwrap();
    let home = ana.get("/sites/s/desk").await.expect(200).json();
    assert_eq!(waiting(&home), ["release_review"], "{home}");
    role("editor").await.unwrap();

    let yes = |seen: Value| json!({ "action": "approve", "seen": seen });
    bea.post(&review, yes(seen(&bea, &id).await))
        .await
        .expect(403);
    // Something changed since: not the same release any more.
    slug(&app, &two, "two-2").await;
    cem.post(&review, yes(seen(&cem, &id).await))
        .await
        .expect(409);
    let moved = bea.get(&of).await.expect(200).json();
    assert_eq!(moved["moved"], true);
    let ask = json!({ "action": "submit", "seen": seen(&bea, &id).await });
    bea.post(&review, ask).await.expect(200);
    let done = cem
        .post(&review, yes(seen(&cem, &id).await))
        .await
        .expect(200)
        .json();
    assert_eq!(done["review"], "approved");
    let body = json!({ "seen": seen(&bea, &id).await });
    bea.post(&format!("{of}/publish"), body).await.expect(200);
    assert!(online(&app, &one).await && online(&app, &two).await);
}

#[tokio::test]
async fn who_may_do_what_with_a_release() {
    let app = App::new().await;
    let ana = app.person("Ana", "owner").await;
    let kim = app.person("Kim", "contributor").await;
    let vic = app.person("Vic", "viewer").await;
    let one = app.page("one").await;
    let id = new(&ana, &[&one]).await;
    let of = format!("/releases/{id}");
    vic.get(&of).await.expect(403);
    vic.get("/sites/s/releases").await.expect(403);
    kim.get(&of).await.expect(200);
    let body = json!({ "seen": seen(&kim, &id).await });
    kim.post(&format!("{of}/publish"), body).await.expect(403);
    let later = json!({ "publishAt": at(DAY), "seen": seen(&kim, &id).await });
    kim.post(&format!("{of}/schedule"), later).await.expect(403);
    kim.post(&format!("{of}/put-back"), json!({}))
        .await
        .expect(403);
    let change = json!({ "change": { "kind": "unpublish", "id": one } });
    kim.post(&format!("{of}/entries"), change).await.expect(422);
    let _ = SITE;
}

/// A release promises a day, so it says at once when nobody can keep that.
#[tokio::test]
async fn a_plan_ends_with_the_right_of_whoever_made_it() {
    let app = App::new().await;
    let (ana, bea) = (
        app.person("Ana", "owner").await,
        app.person("Bea", "editor").await,
    );
    let page = app.page("one").await;
    let id = new(&bea, &[&page]).await;
    let of = format!("/releases/{id}");
    let plan = json!({ "seen": seen(&bea, &id).await, "publishAt": at(DAY) });
    bea.post(&format!("{of}/schedule"), plan).await.expect(200);
    let less = json!({ "role": "contributor" });
    ana.patch(&format!("/api/auth/users/{}", bea.id), less)
        .await
        .expect(200);
    crate::publish::schedule::fire_due(&app.state, gesso_db::now_ms())
        .await
        .unwrap();
    let now = ana.get(&of).await.expect(200).json();
    assert_eq!(now["state"], "open", "{now}");
    let reason = now["reason"].as_str().unwrap();
    assert!(reason.contains("can no longer publish"), "{reason}");
    assert!(!online(&app, &page).await);
    let left = "SELECT count(*) FROM schedules WHERE status = 'pending'";
    let left: i64 = sqlx::query_scalar(left).fetch_one(&app.pool).await.unwrap();
    assert_eq!(left, 0, "the draft has no plan of its own left");
}

/// A draft of a release says so, and nobody puts it online alone by accident.
#[tokio::test]
async fn one_page_of_a_release_does_not_go_online_alone_unnoticed() {
    let app = App::new().await;
    let ana = app.person("Ana", "owner").await;
    let (one, two) = (app.page("one").await, app.page("two").await);
    ana.publish(&format!("/pages/{one}")).await.expect(200);
    slug(&app, &one, "one-2").await;
    let checks = || async {
        let checks = ana.get(&format!("/pages/{one}/checks")).await;
        checks.expect(200).json()
    };
    let before = checks().await;
    assert_eq!(
        (&before["release"], &before["atOnce"]),
        (&Value::Null, &json!(true))
    );
    let id = new(&ana, &[&one, &two]).await;
    let now = checks().await;
    assert_eq!(now["release"]["name"], "Spring");
    assert_eq!(now["release"]["publishAt"], Value::Null);
    assert_eq!(now["atOnce"], false, "{now}");
    let refused = ana.post(&format!("/pages/{one}/publish"), json!({})).await;
    let refused = refused.expect(409).json();
    assert_eq!(refused["error"], "look_first");
    assert!(refused["message"].as_str().unwrap().contains("“Spring”"));

    let when = at(DAY);
    let later = json!({ "publishAt": when, "seen": seen(&ana, &id).await });
    ana.post(&format!("/releases/{id}/schedule"), later)
        .await
        .expect(200);
    let now = checks().await;
    assert_eq!(now["release"]["publishAt"], when.as_str(), "{now}");
    // Whoever was told may do it.
    let body = json!({ "seen": now["seen"] });
    ana.post(&format!("/pages/{one}/publish"), body)
        .await
        .expect(200);
    assert!(online(&app, &one).await && !online(&app, &two).await);
    // The rest waits for its day, and goes online then.
    fire(&app, &id).await;
    assert!(online(&app, &two).await);
}

/// What can go along says what it is, and in which language.
#[tokio::test]
async fn drafts_to_add_have_a_kind_and_a_language() {
    let app = App::new().await;
    let ana = app.person("Ana", "owner").await;
    let page = app.page("one").await;
    let id = new(&ana, &[]).await;
    let of = format!("/releases/{id}/drafts");
    let found = ana.get(&of).await.expect(200).json();
    assert_eq!(found["drafts"][0]["language"], Value::Null, "{found}");
    let languages = json!({ "languages": ["pt-BR"] });
    ana.patch("/sites/s", languages).await.expect(200);
    let posts = json!({ "name": "Posts", "slug": "posts", "kit": "posts", "route": "posts" });
    let posts = ana.post("/sites/s/collections", posts).await;
    let posts = posts.expect(201).json()["id"].as_str().unwrap().to_owned();
    let item = json!({ "data": { "title": "Hello" }, "slug": "hello" });
    let item = ana.post(&format!("/collections/{posts}/items"), item).await;
    let item = item.expect(201).json()["id"].as_str().unwrap().to_owned();
    for (of, key, title) in [
        (format!("/items/{item}"), "title", "Olá"),
        (format!("/pages/{page}"), "$title", "Um"),
    ] {
        let texts = json!({ "texts": { key: { "text": title } } });
        let of = format!("{of}/languages/pt-BR");
        ana.post(&of, texts).await.expect(201);
    }
    let found = ana.get(&of).await.expect(200).json();
    let find = |title: &str| {
        let all = found["drafts"].as_array().unwrap();
        let one = all.iter().find(|one| one["title"] == title);
        let one = one.unwrap_or_else(|| panic!("no {title}: {found}"));
        (
            one["kind"].clone(),
            one["collection"].clone(),
            one["language"].clone(),
        )
    };
    assert_eq!(
        find("Hello"),
        (json!("item"), json!("Posts"), json!("English"))
    );
    let portuguese = json!("Português");
    assert_eq!(
        find("Olá"),
        (json!("item"), json!("Posts"), portuguese.clone())
    );
    assert_eq!(find("Um"), (json!("page"), Value::Null, portuguese));
}
