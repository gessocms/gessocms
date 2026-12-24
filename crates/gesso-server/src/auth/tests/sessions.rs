//! How long sessions last, ending them everywhere, new browsers.

use super::browser::{member, Browser};
use super::*;

const MAIL: &str = "owner@example.test";
const HOUR: i64 = 3_600_000;

async fn set_seen(env: &Env, ago: i64) {
    sqlx::query("UPDATE sessions SET seen_at = ?")
        .bind(gesso_db::now_ms() - ago)
        .execute(&env.state.pool)
        .await
        .unwrap();
}

async fn seen_ago(env: &Env) -> i64 {
    let seen: i64 = sqlx::query_scalar("SELECT max(seen_at) FROM sessions")
        .fetch_one(&env.state.pool)
        .await
        .unwrap();
    gesso_db::now_ms() - seen
}

/// The note of the last use is written after the answer.
async fn settle(env: &Env) {
    for _ in 0..200 {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        let busy = &env.state.auth.touching;
        if !busy.load(std::sync::atomic::Ordering::Acquire) {
            return;
        }
    }
    panic!("the last use was never written");
}

#[tokio::test]
async fn an_unused_session_ends_and_an_open_tab_does_not_count_as_use() {
    let env = env().await;
    let password = test_secret();
    let mut me = Browser::new(&env, "10.0.0.1");
    me.set_up(MAIL, &password).await;

    // Asked for by itself, the tab changes nothing.
    set_seen(&env, 2 * HOUR).await;
    me.unattended = true;
    assert!(me.is_in().await);
    settle(&env).await;
    assert!(seen_ago(&env).await >= 2 * HOUR);
    // A person does.
    me.unattended = false;
    assert!(me.is_in().await);
    settle(&env).await;
    assert!(seen_ago(&env).await < HOUR);

    set_seen(&env, 73 * HOUR).await;
    assert!(!me.is_in().await);
    settle(&env).await;
    assert!(!me.is_in().await, "asking does not bring it back");
}

#[tokio::test]
async fn owners_set_how_long_sessions_last() {
    let env = env().await;
    let password = test_secret();
    let mut me = Browser::new(&env, "10.0.0.1");
    me.set_up(MAIL, &password).await;
    let (mut ed, _) = member(&env, &mut me, "editor", "Ed", &password).await;

    let now = me.get("/api/auth/sessions/policy").await.body;
    assert_eq!(now, json!({ "idleMinutes": 4320, "longestMinutes": 10080 }));
    let short = json!({ "idleMinutes": 60, "longestMinutes": 480 });
    let policy = "/api/auth/sessions/policy";
    assert_eq!(ed.get(policy).await.status, StatusCode::FORBIDDEN);
    assert_eq!(
        ed.put(policy, short.clone()).await.status,
        StatusCode::FORBIDDEN
    );
    for bad in [
        json!({ "idleMinutes": 1, "longestMinutes": 480 }),
        json!({ "idleMinutes": 481, "longestMinutes": 480 }),
        json!({ "idleMinutes": 60, "longestMinutes": 200_000 }),
        json!({ "idleMinutes": 60 }),
    ] {
        let refused = me.put(policy, bad).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
    }
    // Even one last noted an hour ago: whoever asks stays signed in.
    set_seen(&env, 2 * HOUR).await;
    assert_eq!(me.put(policy, short.clone()).await.status, StatusCode::OK);
    assert_eq!(me.get(policy).await.body, short);
    assert!(!ed.is_in().await, "unused for longer than the new limit");

    let again = ed.sign_in("ed@example.test", &password).await;
    let cookie = again.headers[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.contains("Max-Age=28800;"), "{cookie}");
    let device = &ed.get("/api/auth/account").await.body["devices"][0];
    let lasts = device["expires"].as_i64().unwrap() - device["created"].as_i64().unwrap();
    assert_eq!(lasts, 8 * HOUR);
    assert_eq!(device["method"], "password");
    assert!(events(&env.state)
        .await
        .contains(&"session_lifetime".into()));
}

#[tokio::test]
async fn signing_out_everywhere_ends_this_session_as_well() {
    let env = env().await;
    let password = test_secret();
    let mut a = Browser::new(&env, "10.0.0.1");
    a.set_up(MAIL, &password).await;
    let mut b = Browser::new(&env, "10.0.0.2");
    assert_eq!(b.sign_in(MAIL, &password).await.status, StatusCode::OK);
    let (mut ed, id) = member(&env, &mut a, "editor", "Ed", &password).await;

    let gone = a.post("/api/auth/logout/everywhere", json!({})).await;
    assert_eq!(gone.status, StatusCode::OK);
    assert!(!a.cookies.contains_key("__Host-gesso_session"));
    assert!(!a.is_in().await && !b.is_in().await);
    assert!(ed.is_in().await, "others are not concerned");

    // An owner ends the sessions of somebody else, an editor cannot.
    let of = |id: &str| format!("/api/auth/users/{id}/logout");
    assert_eq!(
        ed.post(&of(&id), json!({})).await.status,
        StatusCode::FORBIDDEN
    );
    a.sign_in(MAIL, &password).await;
    let done = a.post(&of(&id), json!({})).await;
    assert_eq!(done.body, json!({ "ended": 1 }));
    assert!(!ed.is_in().await && a.is_in().await);
    assert_eq!(
        a.post(&of("nobody"), json!({})).await.status,
        StatusCode::NOT_FOUND
    );
    let log = events(&env.state).await;
    for event in ["logout_everywhere", "session_ended_by_owner"] {
        assert!(log.contains(&event.into()), "{event}");
    }
}

#[tokio::test]
async fn a_new_browser_is_noticed_once_and_can_be_signed_out() {
    let env = env().await;
    let password = test_secret();
    let mut known = Browser::new(&env, "10.0.0.1");
    known.set_up(MAIL, &password).await;
    let list = "/api/auth/browsers";
    assert_eq!(known.get(list).await.body, json!({ "browsers": [] }));
    known.post("/api/auth/logout", json!({})).await;
    known.sign_in(MAIL, &password).await;
    assert_eq!(known.get(list).await.body, json!({ "browsers": [] }));

    let mut thief = Browser::new(&env, "10.6.6.6");
    thief.sign_in(MAIL, &password).await;
    assert_eq!(thief.get(list).await.body, json!({ "browsers": [] }));
    let asked = known.get(list).await.body;
    assert_eq!(asked["browsers"][0]["label"], "Chrome on Mac");
    let id = asked["browsers"][0]["id"].clone();
    let yes = json!({ "id": id, "mine": true });
    assert_eq!(thief.post(list, yes).await.status, StatusCode::NOT_FOUND);
    let no = json!({ "id": id, "mine": false });
    assert_eq!(known.post(list, no).await.status, StatusCode::OK);
    assert!(!thief.is_in().await && known.is_in().await);
    assert_eq!(known.get(list).await.body, json!({ "browsers": [] }));

    let log = events(&env.state).await;
    let count = |name: &str| log.iter().filter(|e| *e == name).count();
    assert_eq!(count("login_new_browser"), 1);
    assert_eq!(count("login_new_browser_answered"), 1);
}

#[tokio::test]
async fn a_new_browser_is_mailed_when_mail_is_set_up() {
    let env = env().await;
    let password = test_secret();
    let mut me = Browser::new(&env, "10.0.0.1");
    me.set_up(MAIL, &password).await;
    let pool = &env.state.pool;
    let waiting = async || -> Vec<(String, String)> {
        sqlx::query_as("SELECT recipient, body FROM mail_outbox")
            .fetch_all(pool)
            .await
            .unwrap()
    };
    Browser::new(&env, "10.0.0.2")
        .sign_in(MAIL, &password)
        .await;
    assert!(waiting().await.is_empty(), "nowhere to send it");

    for sql in [
        "INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', 's.test', 1)",
        "INSERT INTO site_mail (site_id, enabled, settings, updated_at) VALUES ('s', 1, '{}', 1)",
    ] {
        sqlx::query(sql).execute(pool).await.unwrap();
    }
    Browser::new(&env, "10.0.0.3")
        .sign_in(MAIL, &password)
        .await;
    let mail = waiting().await;
    assert_eq!(mail.len(), 1);
    assert_eq!(mail[0].0, MAIL);
    assert!(mail[0].1.contains("Chrome on Mac, from 10.0.0.3"));
    me.sign_in(MAIL, &password).await;
    assert_eq!(waiting().await.len(), 1);
}
