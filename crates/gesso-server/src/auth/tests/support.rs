//! The door for support, from both sides.

use super::browser::{member, Browser};
use super::*;
use gesso_db::support;

const DOOR: &str = "/api/auth/support";

struct Visit {
    env: Env,
    owner: Browser,
    page: String,
}

impl Visit {
    async fn new() -> Self {
        let pool = crate::http::test_pool().await;
        let mut config = test_config();
        config.rate_limit_burst = 10_000;
        let state = AppState::new(&config, pool);
        let app = crate::http::app_for_test(state.clone());
        let env = Env { app, state };
        let site =
            "INSERT INTO sites (id, name, domain, created_at) VALUES (?,'Studio','s.test',1)";
        sqlx::query(site)
            .bind(crate::testkit::SITE)
            .execute(&env.state.pool)
            .await
            .unwrap();
        let mut owner = Browser::new(&env, "10.0.0.1");
        owner.get("/editor/").await;
        owner.set_up("owner@example.test", &test_secret()).await;
        let page = gesso_core::content::new_id();
        let tree = json!({ "id": gesso_core::content::new_id(), "kind": "root", "children": [] });
        sqlx::query(
            "INSERT INTO pages (id, site_id, slug, title, tree_json, seo_json, updated_at)
             SELECT ?, id, 'about', 'About', ?, '{}', 1 FROM sites",
        )
        .bind(&page)
        .bind(tree.to_string())
        .execute(&env.state.pool)
        .await
        .unwrap();
        let page = format!("/api/editor/pages/{page}");
        Self { env, owner, page }
    }

    async fn let_in(&mut self, level: &str) -> (String, String) {
        let ask =
            json!({ "name": "Ana Reis", "reason": "The menu is gone", "level": level, "hours": 4 });
        let made = self.owner.post(DOOR, ask).await;
        assert_eq!(made.status, 201, "{:?}", made.body);
        let of = |key: &str| made.body[key].as_str().unwrap().to_owned();
        (of("id"), of("token"))
    }

    async fn enter(&self, token: &str) -> (Browser, Reply) {
        let mut guest = Browser::new(&self.env, "10.0.0.8");
        guest.get("/editor/").await;
        let came = guest
            .post(&format!("{DOOR}/enter"), json!({ "token": token }))
            .await;
        (guest, came)
    }

    async fn log(&self) -> Vec<(String, Option<String>)> {
        let filter = gesso_db::audit::Filter::default();
        let rows = gesso_db::audit::list(&self.env.state.pool, &filter, i64::MAX, 200).await;
        let rows = rows.unwrap().into_iter().rev();
        rows.filter(|r| r.actor_name.as_deref() == Some("Ana Reis (support)"))
            .map(|r| (r.event, r.label.or(r.detail)))
            .collect()
    }
}

#[tokio::test]
async fn a_visitor_looks_leaves_a_trail_and_is_gone_when_the_owner_says_so() {
    let mut visit = Visit::new().await;
    let (id, token) = visit.let_in("look").await;
    let mut stranger = Browser::new(&visit.env, "10.0.0.8");
    stranger.get("/editor/").await;
    let ask = json!({ "token": token });
    let shown = stranger.post(&format!("{DOOR}/look"), ask).await;
    assert_eq!(shown.body["site"], "Studio");
    assert_eq!(shown.body["reason"], "The menu is gone");

    let (mut ana, came) = visit.enter(&token).await;
    assert_eq!(came.status, 200, "{:?}", came.body);
    assert_eq!(visit.enter(&token).await.1.status, 404, "works once");
    let status = ana.get("/api/auth/status").await.body;
    assert_eq!(status["visit"]["look"], true);
    assert_eq!(status["user"]["name"], "Ana Reis (support)");

    let page = &visit.page.clone();
    for _ in 0..3 {
        assert_eq!(ana.get(page).await.status, 200);
    }
    assert_eq!(ana.get("/api/editor/media").await.status, 200);
    let change = json!({ "title": "Mine" });
    let changed = ana.call(Method::PATCH, page, Some(change)).await;
    assert_eq!(changed.status, 403);
    let row = |event: &str, what: &str| (event.to_owned(), Some(what.to_owned()));
    assert_eq!(
        visit.log().await,
        [
            row("support.enter", "Ana Reis"),
            row("support.look", "About"),
            row("support.look", "media"),
        ]
    );
    // No member: not on the list, and nobody gives them a role.
    let users = visit.owner.get("/api/auth/users").await.body;
    assert_eq!(users["users"].as_array().unwrap().len(), 1);
    let listed = visit.owner.get(DOOR).await.body["visits"][0].clone();
    let person = format!("/api/auth/users/{}", listed["person"].as_str().unwrap());
    let raise = Some(json!({ "role": "owner" }));
    let raised = visit.owner.call(Method::PATCH, &person, raise).await;
    assert_eq!(raised.status, 404);
    let reset = visit
        .owner
        .post(&format!("{person}/reset"), json!({}))
        .await;
    assert!(!reset.status.is_success(), "{:?}", reset.body);

    let end = format!("{DOOR}/{id}");
    let ended = visit.owner.call(Method::DELETE, &end, None).await;
    assert_eq!(ended.status, 204);
    assert!(!ana.is_in().await);
    assert!(
        visit.log().await.len() == 3,
        "the name outlives the account"
    );
    let listed = visit.owner.get(DOOR).await.body;
    assert!(listed["visits"][0]["endedAt"].is_i64());
}

#[tokio::test]
async fn nobody_from_support_reaches_settings_people_or_a_way_to_come_back() {
    let mut visit = Visit::new().await;
    let (_, token) = visit.let_in("change").await;
    let (mut ana, _) = visit.enter(&token).await;
    let page = &visit.page.clone();
    let change = Some(json!({ "title": "Better" }));
    let changed = ana.call(Method::PATCH, page, change).await;
    assert_eq!(changed.status, 200, "{:?}", changed.body);
    assert!(visit
        .log()
        .await
        .iter()
        .any(|(event, _)| event == "page.update"));
    for shut in [
        "/api/editor/backups",
        "/api/editor/audit",
        "/api/editor/switch",
        "/api/editor/webhooks",
        "/api/auth/users",
        DOOR,
        "/metrics",
        "/healthz/details",
    ] {
        assert_eq!(ana.get(shut).await.status, 403, "{shut}");
    }
    for shut in [
        "/api/auth/password",
        "/api/auth/account",
        "/api/auth/keys/enroll",
        "/api/auth/two-factor/begin",
        "/api/auth/sso/connect",
        "/api/auth/invites",
        "/api/editor/connect/keys",
        "/api/editor/connect/decision",
        "/api/editor/ai/key/test",
        "/api/editor/backups/with-key",
        DOOR,
    ] {
        assert_eq!(ana.post(shut, json!({})).await.status, 403, "{shut}");
    }
    let key = json!({ "provider": "anthropic", "key": "sk-ant-x" });
    let key = ana.put("/api/editor/ai/key", key).await;
    assert_eq!(key.status, 403, "{:?}", key.body);
    let templates = format!("/api/editor/sites/{}/page-templates", crate::testkit::SITE);
    assert_eq!(ana.get(&templates).await.status, 200);
    let seen = ("support.look".to_owned(), Some("page-templates".to_owned()));
    assert!(visit.log().await.contains(&seen));
    let all = json!({ "name": "Studio", "proof": {} });
    assert_eq!(ana.post("/api/editor/erase", all).await.status, 403);
    // Leaving is for good.
    assert_eq!(ana.post("/api/auth/logout", json!({})).await.status, 200);
    let left = "SELECT count(*) FROM users WHERE visits_until IS NOT NULL";
    let left: i64 = sqlx::query_scalar(left)
        .fetch_one(&visit.env.state.pool)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn a_visit_ends_with_its_time_and_with_the_owner_who_opened_the_door() {
    let mut visit = Visit::new().await;
    let pool = visit.env.state.pool.clone();
    let (_, token) = visit.let_in("change").await;
    let (mut ana, _) = visit.enter(&token).await;
    assert!(ana.is_in().await);
    // To the minute, whether or not somebody tidied up.
    sqlx::query("UPDATE users SET visits_until = 5 WHERE visits_until IS NOT NULL")
        .execute(&pool)
        .await
        .unwrap();
    assert!(!ana.is_in().await);
    let later = gesso_db::now_ms() + 5 * 3_600_000;
    assert_eq!(support::sweep(&pool, later).await.unwrap(), None);
    assert!(support::visitors(&pool).await.unwrap().is_empty());

    let password = test_secret();
    let env = Env {
        app: visit.env.app.clone(),
        state: visit.env.state.clone(),
    };
    let (mut second, id) = member(&env, &mut visit.owner, "owner", "Bea", &password).await;
    second.get("/editor/").await;
    let ask = json!({ "name": "Rui", "reason": "Help", "level": "look", "hours": 2 });
    let made = second.post(DOOR, ask).await.body;
    let (mut rui, came) = visit.enter(made["token"].as_str().unwrap()).await;
    assert_eq!(came.status, 200);
    let gone = format!("/api/auth/users/{id}");
    let removed = visit.owner.call(Method::DELETE, &gone, None).await;
    assert!(removed.status.is_success(), "{:?}", removed.body);
    assert!(!rui.is_in().await);
}

#[tokio::test]
async fn only_an_owner_opens_the_door_and_not_for_long() {
    let mut visit = Visit::new().await;
    let env = Env {
        app: visit.env.app.clone(),
        state: visit.env.state.clone(),
    };
    let password = test_secret();
    let (mut ed, _) = member(&env, &mut visit.owner, "editor", "Ed", &password).await;
    ed.get("/editor/").await;
    let ask = |hours: u32, name: &str| json!({ "name": name, "reason": "x", "level": "look", "hours": hours });
    assert_eq!(ed.post(DOOR, ask(1, "Ana")).await.status, 403);
    assert_eq!(visit.owner.post(DOOR, ask(500, "Ana")).await.status, 422);
    assert_eq!(visit.owner.post(DOOR, ask(1, " ")).await.status, 422);
    let (_, came) = visit.enter("guess").await;
    assert_eq!(came.status, 404);
}

impl Visit {
    /// Ana came in and planned her page for later, and made a link to it.
    async fn plan_and_link(&mut self) -> (Browser, String) {
        let (_, token) = self.let_in("change").await;
        let (mut ana, _) = self.enter(&token).await;
        let page = self.page.clone();
        let link = ana
            .post(&format!("{page}/preview-links"), json!({ "days": 30 }))
            .await;
        assert_eq!(link.status, 201, "{:?}", link.body);
        let url = link.body["url"].as_str().unwrap();
        let at = url.split_once("/_preview/").unwrap().1;
        (ana, format!("/_preview/{at}"))
    }

    async fn run(&self, sql: &'static str, value: i64) {
        sqlx::query(sql)
            .bind(value)
            .execute(&self.env.state.pool)
            .await
            .unwrap();
    }

    async fn close(&mut self) {
        let on = json!({ "readOnly": true, "offline": false });
        let done = self.owner.put("/api/editor/switch", on).await;
        assert_eq!(done.status, 200, "{:?}", done.body);
    }
}

const ENDS: &str = "UPDATE users SET visits_until = ? WHERE visits_until IS NOT NULL";

#[tokio::test]
async fn a_plan_of_a_visitor_ends_with_the_visit_whoever_looks_first() {
    use gesso_core::content::Target;
    use gesso_db::schedules;
    let mut visit = Visit::new().await;
    let (_ana, _) = visit.plan_and_link().await;
    let pool = visit.env.state.pool.clone();
    let id = visit.page.rsplit('/').next().unwrap().to_owned();
    let target = Target::page(&id);
    let who = support::visitors(&pool).await.unwrap().remove(0);
    let now = gesso_db::now_ms();
    let at = "2099-01-01T00:00:00.000Z";
    for (until, becomes) in [(now, "failed"), (now + 60_000, "published")] {
        let mut tx = gesso_db::begin_immediate(&pool).await.unwrap();
        schedules::set_in(&mut tx, &target, &who, at, now - 1000)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        visit.run(ENDS, until).await;
        // The account is still there: nobody tidied up.
        schedules::run_due(&pool, now, || ()).await.unwrap();
        let (_, status) = schedules::status(&pool, &target).await.unwrap().unwrap();
        assert_eq!(status, becomes);
    }
}

async fn plan(who: &mut Browser, page: &str) {
    let now = who.get(&format!("{page}/approval")).await.body;
    let ask = json!({ "revision": now["revision"], "publish_at": "2099-01-01T00:00:00Z" });
    let set = who.post(&format!("{page}/schedule"), ask).await;
    assert_eq!(set.status, 200, "{:?}", set.body);
}

/// Whoever leaves or may no longer publish leaves no page behind that promises a
/// time at which nothing happens, and somebody hears of it at once.
#[tokio::test]
async fn a_plan_ends_with_the_right_of_whoever_made_it() {
    let mut visit = Visit::new().await;
    let env = Env {
        app: visit.env.app.clone(),
        state: visit.env.state.clone(),
    };
    let page = visit.page.clone();
    let (mut ana, _) = visit.plan_and_link().await;
    plan(&mut ana, &page).await;
    let door = visit.owner.get(DOOR).await.body["visits"][0]["id"].clone();
    let password = test_secret();
    let (mut bea, id) = member(&env, &mut visit.owner, "editor", "Bea", &password).await;
    bea.get("/editor/").await;
    let bea_is = format!("/api/auth/users/{id}");
    let design = json!({ "role": "editor", "design": true });
    let less = json!({ "role": "contributor" });
    let ends = [
        (
            Method::DELETE,
            format!("{DOOR}/{}", door.as_str().unwrap()),
            None,
            true,
        ),
        // Another switch of the same person changes nothing.
        (Method::PATCH, bea_is.clone(), Some(design), false),
        (Method::PATCH, bea_is, Some(less), true),
    ];
    let told = "SELECT count(*) FROM editorial_notifications
         WHERE kind = 'schedule_stale' AND detail LIKE '%can no longer publish.'
         AND recipient_id = (SELECT id FROM users WHERE role = 'owner')";
    for (n, (way, path, body, over)) in ends.into_iter().enumerate() {
        if n == 1 {
            plan(&mut bea, &page).await;
        }
        let standing = visit.owner.get(&page).await.body["standing"].clone();
        assert_eq!(standing["pending"], "planned");
        let done = visit.owner.call(way, &path, body).await;
        assert!(done.status.is_success(), "{:?}", done.body);
        let standing = visit.owner.get(&page).await.body["standing"].clone();
        assert_eq!(standing["pending"] == "planned", !over, "{standing}");
        crate::publish::schedule::fire_due(&env.state, gesso_db::now_ms())
            .await
            .unwrap();
        // Bea still has an account, so she is the one who is told.
        let owners: i64 = sqlx::query_scalar(told)
            .fetch_one(&env.state.pool)
            .await
            .unwrap();
        assert_eq!(owners, 1);
    }
    let hers = bea.get("/api/editor/notifications").await.body;
    assert_eq!(hers["notifications"][0]["kind"], "schedule_stale");
    assert!(!ana.is_in().await);
}

#[tokio::test]
async fn links_of_a_visitor_end_with_the_visit_also_while_nothing_may_change() {
    let mut visit = Visit::new().await;
    let (_ana, link) = visit.plan_and_link().await;
    let mut client = Browser::new(&visit.env, "10.0.0.20");
    assert_eq!(client.get(&link).await.status, 200);
    visit.close().await;
    visit.run(ENDS, gesso_db::now_ms()).await;
    assert_ne!(client.get(&link).await.status, 200, "nobody tidied up yet");

    // And that happens although the server is closed.
    visit
        .run("UPDATE support_visits SET until = ?", gesso_db::now_ms())
        .await;
    let state = visit.env.state.clone();
    let chores = tokio::spawn(crate::host::chores::run(state)).abort_handle();
    let pool = visit.env.state.pool.clone();
    let mut left = 1;
    for _ in 0..200 {
        left = support::visitors(&pool).await.unwrap().len();
        if left == 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    chores.abort();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn an_owner_opens_and_shuts_the_door_while_nothing_may_change() {
    let mut visit = Visit::new().await;
    visit.close().await;
    let (id, token) = visit.let_in("change").await;
    let ask = json!({ "token": token });
    let shown = visit.owner.post(&format!("{DOOR}/look"), ask).await;
    assert_eq!(shown.status, 200);
    let (mut ana, came) = visit.enter(&token).await;
    assert_eq!(came.status, 200, "{:?}", came.body);
    let page = visit.page.clone();
    assert_eq!(ana.get(&page).await.status, 200);
    let change = Some(json!({ "title": "Mine" }));
    let changed = ana.call(Method::PATCH, &page, change).await;
    assert_eq!(changed.body["error"], "read_only");
    let ended = visit
        .owner
        .call(Method::DELETE, &format!("{DOOR}/{id}"), None)
        .await;
    assert_eq!(ended.status, 204, "{:?}", ended.body);
    assert_eq!(ana.get(&page).await.status, 401);
}

#[tokio::test]
async fn the_same_person_can_come_in_twice() {
    let mut visit = Visit::new().await;
    let env = Env {
        app: visit.env.app.clone(),
        state: visit.env.state.clone(),
    };
    // A member with that name is in nobody's way either.
    let named = "Ana Reis (support)";
    sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES ('m', ?, 'viewer', 1)")
        .bind(named)
        .execute(&env.state.pool)
        .await
        .unwrap();
    let mut guests = Vec::new();
    for _ in 0..3 {
        let (id, token) = visit.let_in("look").await;
        let (guest, came) = visit.enter(&token).await;
        assert_eq!(came.status, 200, "{:?}", came.body);
        guests.push((id, guest));
    }
    // The owner reads the name they wrote.
    assert_eq!(visit.log().await.len(), 3);
    let (first, mut guest) = guests.remove(0);
    let ended = visit
        .owner
        .call(Method::DELETE, &format!("{DOOR}/{first}"), None)
        .await;
    assert_eq!(ended.status, 204);
    assert!(!guest.is_in().await);
    assert!(guests[0].1.is_in().await && guests[1].1.is_in().await);
}

#[tokio::test]
async fn comments_and_home_are_in_the_log_too() {
    let mut visit = Visit::new().await;
    let (_, token) = visit.let_in("change").await;
    let (mut ana, _) = visit.enter(&token).await;
    let site = format!("/api/editor/sites/{}", crate::testkit::SITE);
    for (at, place) in [("inbox", "inbox"), ("desk", "desk")] {
        assert_eq!(ana.get(&format!("{site}/{at}")).await.status, 200, "{at}");
        let row = ("support.look".to_owned(), Some(place.to_owned()));
        assert!(visit.log().await.contains(&row), "{at}");
    }
}
