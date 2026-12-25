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
        "/api/editor/backups/with-key",
        DOOR,
    ] {
        assert_eq!(ana.post(shut, json!({})).await.status, 403, "{shut}");
    }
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
