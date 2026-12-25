use crate::publish::schedule::fire_due;
use crate::testkit::{App, Person, SITE};
use gesso_db::schedules::moment;
use serde_json::{json, Value};

const HOUR: i64 = 3_600_000;

struct Month {
    app: App,
    ana: Person,
    page: String,
    now: i64,
}

impl Month {
    async fn new() -> Self {
        let app = App::new().await;
        let ana = app.person("Ana", "owner").await;
        let page = app.page("market").await;
        let now = gesso_db::now_ms();
        Self {
            app,
            ana,
            page,
            now,
        }
    }

    async fn plan(&self, who: &Person, page: &str, ahead: i64) {
        let of = format!("/pages/{page}");
        let approval = who.get(&format!("{of}/approval")).await.expect(200).json();
        let plan = json!({ "publish_at": moment(self.now + ahead),
            "revision": approval["revision"], "seen": who.seen(&of).await });
        who.post(&format!("{of}/schedule"), plan).await.expect(200);
    }

    async fn view(&self, who: &Person) -> Value {
        let (start, end) = (self.now - HOUR, self.now + 100 * HOUR);
        let path = format!("/dashboard/calendar?site={SITE}&start={start}&end={end}");
        who.get(&path).await.expect(200).json()
    }

    async fn shift(
        &self,
        who: &Person,
        what: &str,
        id: &str,
        from: i64,
        ahead: i64,
    ) -> crate::testkit::Reply {
        let body = json!({ "what": what, "id": id, "from": from, "to": moment(self.now + ahead) });
        who.post(&format!("/sites/{SITE}/calendar"), body).await
    }
}

#[tokio::test]
async fn another_day_keeps_what_was_planned() {
    let month = Month::new().await;
    let (ana, page) = (&month.ana, &month.page);
    month.plan(ana, page, HOUR).await;
    let other = month.app.page("fair").await;
    month.plan(ana, &other, HOUR).await;
    // Written after it was planned, and in no plan.
    ana.patch(&format!("/pages/{page}"), json!({ "title": "Later words" }))
        .await
        .expect(200);
    let before = month.view(ana).await;
    let from = before["schedules"][0]["at"].as_i64().unwrap();

    let bea = month.app.person("Bea", "editor").await;
    let con = month.app.person("Con", "contributor").await;
    month
        .shift(&con, "start", page, from, 5 * HOUR)
        .await
        .expect(403);
    month
        .shift(&bea, "start", page, from, -HOUR)
        .await
        .expect(422);
    month
        .shift(&bea, "start", page, from + 1, 5 * HOUR)
        .await
        .expect(409);
    let done = month
        .shift(&bea, "start", page, from, 5 * HOUR)
        .await
        .expect(200)
        .json();
    assert_eq!(done["at"], month.now + 5 * HOUR);
    // Both were planned for one moment, so they stay together.
    assert_eq!(done["with"][0]["id"], json!(other));
    let news = ana.get("/notifications").await.expect(200).json();
    assert_eq!(news["notifications"][0]["kind"], "schedule_cancelled");
    let after = month.view(ana).await;
    assert_eq!(after["schedules"].as_array().unwrap().len(), 2);

    fire_due(&month.app.state, month.now + 2 * HOUR)
        .await
        .unwrap();
    assert_eq!(month.view(ana).await["schedules"][0]["status"], "pending");
    fire_due(&month.app.state, month.now + 6 * HOUR)
        .await
        .unwrap();
    let live: String = sqlx::query_scalar(
        "SELECT json_extract(v.snapshot_json, '$.title') FROM pages p
         JOIN versions v ON v.id = p.published_version_id WHERE p.id = ?",
    )
    .bind(page)
    .fetch_one(&month.app.pool)
    .await
    .unwrap_or_default();
    assert_ne!(live, "Later words");
}

#[tokio::test]
async fn an_end_and_a_release_are_moved_too() {
    let month = Month::new().await;
    let (ana, page) = (&month.ana, &month.page);
    let of = format!("/pages/{page}");
    ana.publish(&of).await.expect(200);
    let end = json!({ "endAt": moment(month.now + 9 * HOUR) });
    ana.post(&format!("{of}/end"), end).await.expect(200);

    let draft = month.app.page("fair").await;
    let release = json!({ "name": "Spring" });
    let release = ana.post(&format!("/sites/{SITE}/releases"), release).await;
    let release = release.expect(201).json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let at = format!("/releases/{release}");
    let view = ana
        .post(&format!("{at}/entries"), json!({ "drafts": [draft] }))
        .await;
    let seen: Vec<Value> = view.expect(200).json()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| json!({ "id": one["id"], "seen": one["seen"] }))
        .collect();
    let plan = json!({ "publishAt": moment(month.now + 2 * HOUR), "seen": seen });
    ana.post(&format!("{at}/schedule"), plan).await.expect(200);

    let view = month.view(ana).await;
    // What is in the release is not there a second time.
    assert_eq!(view["schedules"], json!([]));
    assert_eq!(view["releases"][0]["name"], "Spring");
    assert_eq!(view["ends"][0]["id"], json!(page));
    let (ends, goes) = (month.now + 9 * HOUR, month.now + 2 * HOUR);
    month
        .shift(ana, "start", &draft, goes, 3 * HOUR)
        .await
        .expect(409);
    month
        .shift(ana, "end", page, ends, 4 * HOUR)
        .await
        .expect(200);
    month
        .shift(ana, "release", &release, goes, 3 * HOUR)
        .await
        .expect(200);
    let view = month.view(ana).await;
    assert_eq!(view["ends"][0]["at"], month.now + 4 * HOUR);
    assert_eq!(view["releases"][0]["at"], month.now + 3 * HOUR);
    fire_due(&month.app.state, month.now + 3 * HOUR)
        .await
        .unwrap();
    assert_eq!(month.view(ana).await["releases"][0]["state"], "published");
}

#[tokio::test]
async fn reviews_stand_on_the_day_they_are_due() {
    let month = Month::new().await;
    let (ana, page) = (&month.ana, &month.page);
    let bea = month.app.person("Bea", "editor").await;
    let of = format!("/pages/{page}/approval");
    let approval = ana.get(&of).await.expect(200).json();
    let ask = json!({ "action": "submit", "revision": approval["revision"],
        "reviewers": [bea.id], "due_on": "2031-05-04" });
    ana.post(&of, ask).await.expect(200);
    let view = month.view(ana).await;
    assert_eq!(view["approvals"][0]["dueOn"], "2031-05-04");
}
