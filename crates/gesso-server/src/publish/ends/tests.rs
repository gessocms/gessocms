use crate::policy::BYPASS_HEADER;
use crate::publish::schedule::fire_due;
use crate::testkit::{App, Person, SITE};
use axum::http::Method;
use gesso_db::schedules::moment;
use serde_json::{json, Value};

const HOUR: i64 = 3_600_000;

fn at(ahead: i64) -> String {
    moment(gesso_db::now_ms() + ahead)
}

async fn online(person: &Person, page: &str) -> bool {
    let list = person.get("/dashboard/pages").await.expect(200).json();
    let pages = list["pages"].as_array().unwrap();
    let page = pages.iter().find(|one| one["id"] == page).unwrap();
    page["standing"]["public"] == true
}

async fn kinds(person: &Person) -> Vec<String> {
    let list = person.get("/notifications").await.expect(200).json();
    let all = list["notifications"].as_array().unwrap();
    let kind = |n: &Value| n["kind"].as_str().unwrap().to_owned();
    all.iter().map(kind).collect()
}

#[tokio::test]
async fn a_page_goes_offline_on_its_day_and_comes_back_when_that_is_planned() {
    let app = App::new().await;
    let ana = app.person("ana", "owner").await;
    let page = app.page("market").await;
    let of = format!("/pages/{page}");
    let end = json!({ "endAt": at(HOUR) });
    // Nobody sees it yet, so there is nothing to end.
    ana.post(&format!("{of}/end"), end.clone())
        .await
        .expect(422);
    ana.publish(&of).await.expect(200);
    let past = json!({ "endAt": at(-HOUR) });
    ana.post(&format!("{of}/end"), past).await.expect(422);
    let set = ana.post(&format!("{of}/end"), end).await.expect(200).json();
    assert_eq!(
        (&set["status"], &set["you"]),
        (&json!("pending"), &json!(true))
    );
    let list = ana.get("/dashboard/pages").await.json();
    assert_eq!(list["pages"][0]["standing"]["endsAt"], set["endAt"]);

    // The next season is planned already.
    ana.patch(&of, json!({ "title": "Market 2031" }))
        .await
        .expect(200);
    let seen = ana.seen(&of).await;
    let approval = ana.get(&format!("{of}/approval")).await.json();
    let plan =
        json!({ "publish_at": at(3 * HOUR), "revision": approval["revision"], "seen": seen });
    ana.post(&format!("{of}/schedule"), plan).await.expect(200);

    let now = gesso_db::now_ms();
    fire_due(&app.state, now).await.unwrap();
    assert!(online(&ana, &page).await, "its hour has not come");
    fire_due(&app.state, now + 2 * HOUR).await.unwrap();
    assert!(!online(&ana, &page).await);
    assert_eq!(kinds(&ana).await, ["end_done"]);
    fire_due(&app.state, now + 4 * HOUR).await.unwrap();
    assert!(online(&ana, &page).await, "the plan was kept");
    assert_eq!(app.audit("page.unpublish").await.len(), 1);
}

#[tokio::test]
async fn whoever_takes_it_off_the_site_ends_the_day_too() {
    let app = App::new().await;
    let ana = app.person("ana", "owner").await;
    let page = app.page("market").await;
    let of = format!("/pages/{page}");
    ana.publish(&of).await.expect(200);
    ana.post(&format!("{of}/end"), json!({ "endAt": at(HOUR) }))
        .await
        .expect(200);
    ana.post(&format!("{of}/unpublish"), Value::Null)
        .await
        .expect(200);
    assert_eq!(
        ana.get(&format!("{of}/end")).await.expect(200).json(),
        Value::Null
    );
    ana.publish(&of).await.expect(200);
    fire_due(&app.state, gesso_db::now_ms() + 2 * HOUR)
        .await
        .unwrap();
    assert!(online(&ana, &page).await);
}

#[tokio::test]
async fn the_day_of_somebody_else_is_shown_before_it_changes() {
    let app = App::new().await;
    let (ana, bea) = (
        app.person("ana", "owner").await,
        app.person("bea", "editor").await,
    );
    let page = app.page("market").await;
    let of = format!("/pages/{page}/end");
    ana.publish(&format!("/pages/{page}")).await.expect(200);
    let set = ana
        .post(&of, json!({ "endAt": at(HOUR) }))
        .await
        .expect(200)
        .json();
    let other = json!({ "endAt": at(2 * HOUR) });
    let refused = bea.post(&of, other).await.expect(409).json();
    assert_eq!(
        (&refused["error"], &refused["end"]),
        (&json!("look_first"), &set["endAt"])
    );
    bea.delete(&of).await.expect(409);
    let known = json!({ "endAt": at(2 * HOUR), "known": set["endAt"] });
    bea.post(&of, known).await.expect(200);
    assert_eq!(kinds(&ana).await, ["end_cancelled"]);
    // People who only write do not decide what visitors see.
    let cleo = app.person("cleo", "contributor").await;
    cleo.post(&of, json!({ "endAt": at(HOUR) }))
        .await
        .expect(403);
    cleo.delete(&of).await.expect(403);
}

#[tokio::test]
async fn an_approval_is_asked_for_and_a_role_that_is_gone_ends_nothing() {
    let app = App::new().await;
    let (ana, bea) = (
        app.person("ana", "owner").await,
        app.person("bea", "editor").await,
    );
    let page = app.page("market").await;
    let of = format!("/pages/{page}/end");
    ana.publish(&format!("/pages/{page}")).await.expect(200);
    bea.post(&of, json!({ "endAt": at(HOUR) }))
        .await
        .expect(200);
    let on = json!({ "requireApproval": true });
    ana.put(&format!("/sites/{SITE}/policy"), on)
        .await
        .expect(200);
    fire_due(&app.state, gesso_db::now_ms() + 2 * HOUR)
        .await
        .unwrap();
    assert!(
        online(&ana, &page).await,
        "the site asks for an approval by now"
    );
    assert_eq!(kinds(&bea).await, ["end_failed"]);

    bea.post(&of, json!({ "endAt": at(HOUR) }))
        .await
        .expect(409);
    let reason = [(BYPASS_HEADER, "Legal%20asked%20for%20it")];
    let body = json!({ "endAt": at(HOUR) });
    ana.call_with(Method::POST, &of, body, &reason)
        .await
        .expect(200);
    let demote = "UPDATE users SET role = 'editor' WHERE id = ?";
    sqlx::query(demote)
        .bind(&ana.id)
        .execute(&app.pool)
        .await
        .unwrap();
    fire_due(&app.state, gesso_db::now_ms() + 2 * HOUR)
        .await
        .unwrap();
    let still = "SELECT published_at IS NOT NULL FROM pages WHERE id = ?";
    let still: bool = sqlx::query_scalar(still)
        .bind(&page)
        .fetch_one(&app.pool)
        .await
        .unwrap();
    assert!(still, "nobody who may do that asks for it any more");
}

/// Nobody waits for a day on which nothing would happen.
#[tokio::test]
async fn the_day_ends_with_the_right_of_whoever_chose_it() {
    let app = App::new().await;
    let (ana, bea) = (
        app.person("ana", "owner").await,
        app.person("bea", "editor").await,
    );
    let page = app.page("market").await;
    let of = format!("/pages/{page}/end");
    ana.publish(&format!("/pages/{page}")).await.expect(200);
    bea.post(&of, json!({ "endAt": at(HOUR) }))
        .await
        .expect(200);
    let less = json!({ "role": "contributor" });
    ana.patch(&format!("/api/auth/users/{}", bea.id), less)
        .await
        .expect(200);

    // Not while the site is closed to changes.
    let switch = |on: bool| json!({ "readOnly": on, "offline": false });
    ana.put("/switch", switch(true)).await.expect(200);
    let soon = std::time::Duration::from_millis(100);
    let work = fire_due(&app.state, gesso_db::now_ms());
    assert!(tokio::time::timeout(soon, work).await.is_err());
    assert_eq!(ana.get(&of).await.json()["status"], "pending");
    ana.put("/switch", switch(false)).await.expect(200);

    fire_due(&app.state, gesso_db::now_ms()).await.unwrap();
    let end = ana.get(&of).await.expect(200).json();
    assert_eq!(end["status"], "failed");
    assert!(online(&ana, &page).await);
    let told = "SELECT detail FROM editorial_notifications WHERE kind = 'end_failed'";
    let told: String = sqlx::query_scalar(told).fetch_one(&app.pool).await.unwrap();
    assert!(told.ends_with("can no longer publish."), "{told}");
}
