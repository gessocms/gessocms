//! AI apps and keys have secrets of their own. Whoever takes their account back
//! can end them together with the other sessions.

use super::*;
use gesso_db::connections::{add_key, count, Level, NewKey};

/// A site, its owner with a password, and `add` for keys of the owner.
struct Site {
    env: Env,
    owner: String,
}

impl Site {
    async fn new() -> (Self, Client, String) {
        let env = env().await;
        sqlx::query(
            "INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', 's.test', 0)",
        )
        .execute(&env.state.pool)
        .await
        .unwrap();
        let password = test_secret();
        let mut c = Client::new(&env);
        let done = c.password_setup("Ada", "ada@example.com", &password).await;
        assert_eq!(done.status, StatusCode::OK, "{:?}", done.body);
        let owner = sqlx::query_scalar("SELECT id FROM users")
            .fetch_one(&env.state.pool)
            .await
            .unwrap();
        (Self { env, owner }, c, password)
    }

    async fn add(&self, keys: usize) {
        for _ in 0..keys {
            let secret = test_secret();
            let new = NewKey {
                site_id: "s",
                user_id: &self.owner,
                name: "Script",
                level: Level::Look,
                strong: false,
                token_hash: secret.as_bytes(),
                expires_at: None,
            };
            let made = add_key(
                &self.env.state.pool,
                gesso_db::sessions::Asked::Here,
                &new,
                None,
                1,
            )
            .await;
            assert!(made.unwrap().is_some());
        }
    }

    async fn left(&self) -> i64 {
        let mut conn = self.env.state.pool.acquire().await.unwrap();
        count(&mut conn, &self.owner, 1).await.unwrap()
    }
}

#[tokio::test]
async fn a_new_password_can_end_apps_and_keys() {
    let (site, mut c, first) = Site::new().await;
    site.add(2).await;
    let path = "/api/auth/password";
    assert_eq!(c.get(path).await.body["connections"], 2);
    assert_eq!(c.get("/api/auth/account").await.body["connections"], 2);
    let next = test_secret();
    let change = |current: &str, new: &str, end: Value| json!({ "currentPassword": current, "password": new, "disable": false, "endConnections": end });
    let wrong = c.post(path, change(&next, &next, json!(true))).await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    let kept = c.post(path, change(&first, &next, json!(false))).await;
    assert_eq!(kept.status, StatusCode::OK, "{:?}", kept.body);
    assert_eq!(site.left().await, 2);
    let ended = c.post(path, change(&next, &first, json!(true))).await;
    assert_eq!(ended.status, StatusCode::OK, "{:?}", ended.body);
    assert_eq!(site.left().await, 0);
    let log = events(&site.env.state).await;
    let ends = log.iter().filter(|event| *event == "connection.end");
    assert_eq!(ends.count(), 2, "each is in the log");
}

#[tokio::test]
async fn signing_out_everywhere_else_can_end_apps_and_keys() {
    let (site, mut c, _) = Site::new().await;
    site.add(1).await;
    let path = "/api/auth/logout/others";
    // As before for whoever sends nothing.
    assert_eq!(
        c.call(Method::POST, path, None).await.status,
        StatusCode::OK
    );
    assert_eq!(c.post(path, json!({})).await.status, StatusCode::OK);
    assert_eq!(site.left().await, 1);
    let end = c.post(path, json!({ "endConnections": true })).await;
    assert_eq!(end.status, StatusCode::OK);
    assert_eq!(site.left().await, 0);
    let wrong = c.post(path, json!({ "endConnection": true })).await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn signing_out_one_session_can_end_apps_and_keys() {
    let (site, mut c, password) = Site::new().await;
    site.add(2).await;
    let path = "/api/auth/devices/revoke";
    let sign_in = json!({ "email": "ada@example.com", "password": password });
    // Leaves the key of that device alone when it says nothing about it.
    for (end, left) in [(None, 2), (Some(false), 2), (Some(true), 0)] {
        let mut other = Client::new(&site.env);
        let signed_in = other
            .post("/api/auth/password/login", sign_in.clone())
            .await;
        assert_eq!(signed_in.status, StatusCode::OK, "{:?}", signed_in.body);
        let devices = c.get("/api/auth/account").await.body["devices"].clone();
        let devices = devices.as_array().unwrap();
        assert_eq!(devices.len(), 2);
        let own = devices.iter().find(|one| one["current"] == true).unwrap();
        let mine = json!({ "id": own["id"], "endConnections": true });
        assert_eq!(c.post(path, mine).await.status, StatusCode::NOT_FOUND);
        assert_eq!(site.left().await, 2, "nothing was signed out");
        let one = devices.iter().find(|one| one["current"] == false).unwrap();
        let mut body = json!({ "id": one["id"] });
        if let Some(end) = end {
            body["endConnections"] = json!(end);
        }
        assert_eq!(c.post(path, body).await.status, StatusCode::OK);
        assert_eq!(site.left().await, left);
        let gone = other.get("/api/auth/me").await.status;
        assert_eq!(gone, StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn what_stays_when_two_steps_go_on_was_confirmed_with_them() {
    use gesso_core::roles::Role;
    let (site, mut c, password) = Site::new().await;
    site.add(2).await;
    let pool = &site.env.state.pool;
    let own = || gesso_db::connections::own(pool, &site.owner, 1);
    let roles = |roles: &'static [Role]| {
        gesso_db::two_factor::set_required_roles(pool, gesso_db::sessions::Asked::Here, roles)
    };
    roles(&[Role::Owner]).await.unwrap();
    let stopped = own().await.unwrap();
    assert_eq!((stopped.working, stopped.stopped), (0, 2));
    // The screen that turns it on asks about them all the same.
    let status = c.get("/api/auth/two-factor").await.body;
    assert_eq!(status["connections"], 0);
    assert_eq!(status["stoppedConnections"], 2);
    let begin = json!({ "currentPassword": password });
    let begun = c.post("/api/auth/two-factor/begin", begin).await;
    let secret = begun.body["secret"].as_str().unwrap();
    let code = crate::auth::totp::current_code(secret, gesso_db::now_ms());
    let body = json!({ "code": code, "endConnections": false });
    let on = c.post("/api/auth/two-factor/enable", body).await;
    assert_eq!(on.status, StatusCode::OK, "{:?}", on.body);
    let kept = own().await.unwrap();
    assert_eq!((kept.working, kept.stopped), (2, 0));
}

#[tokio::test]
async fn removing_a_passkey_can_end_apps_and_keys() {
    let (site, mut c, _) = Site::new().await;
    for (id, keys) in [("one", 1), ("two", 2)] {
        sqlx::query("DELETE FROM passkeys")
            .execute(&site.env.state.pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO passkeys (credential_id, user_id, public_key, sign_count, created_at)
             VALUES (?, ?, x'00', 0, 0)",
        )
        .bind(id)
        .bind(&site.owner)
        .execute(&site.env.state.pool)
        .await
        .unwrap();
        site.add(1).await;
        let end = json!({ "id": id, "endConnections": keys == 2 });
        let removed = c.post("/api/auth/keys/remove", end).await;
        assert_eq!(removed.status, StatusCode::OK, "{:?}", removed.body);
        assert_eq!(site.left().await, if keys == 2 { 0 } else { 1 });
    }
}

#[tokio::test]
async fn turning_on_two_steps_can_end_apps_and_keys() {
    let (site, mut c, password) = Site::new().await;
    site.add(1).await;
    let status = c.get("/api/auth/two-factor").await;
    assert_eq!(status.body["connections"], 1);
    let begin = json!({ "currentPassword": password });
    let begun = c.post("/api/auth/two-factor/begin", begin).await;
    let secret = begun.body["secret"].as_str().unwrap();
    let code = crate::auth::totp::current_code(secret, gesso_db::now_ms());
    let body = json!({ "code": code, "endConnections": true });
    let on = c.post("/api/auth/two-factor/enable", body).await;
    assert_eq!(on.status, StatusCode::OK, "{:?}", on.body);
    assert_eq!(site.left().await, 0);
}
