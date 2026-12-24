//! Strangers, broken pages and other websites must not keep people out.

use super::browser::{member, Browser};
use super::sso::{person, scene, went_to, Scene, IN, MAIL};
use super::*;
use crate::auth::caller::Caller;
use crate::auth::session;
use std::time::{Duration, Instant};

const WRONG: &str = "a guess, not the password";

/// So many wrong guesses from `ip` that the address has to wait for long.
async fn lock_address(env: &Env, ip: &str) {
    let address = Caller::address(ip.parse().unwrap());
    for _ in 0..40 {
        let lock = &env.state.auth.caller_lock;
        lock.record_failure(&address, gesso_db::now_ms().unsigned_abs());
    }
    let held = Browser::new(env, ip).sign_in("else@x.test", WRONG).await;
    assert_eq!(held.status, StatusCode::TOO_MANY_REQUESTS);
}

/// One address comes back again and again with codes it made up.
async fn flood(s: &Scene, ip: &'static str, turns: usize) -> tokio::task::JoinSet<Vec<String>> {
    let mut all = tokio::task::JoinSet::new();
    for _ in 0..12 {
        let mut b = Browser::new(&s.env, ip);
        all.spawn(async move {
            let mut places = vec![];
            for _ in 0..turns {
                let begun = b.post("/api/auth/sso/begin", json!({})).await;
                let Some(url) = begun.body["url"].as_str() else {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    continue;
                };
                let url = url::Url::parse(url).unwrap();
                let state = url.query_pairs().find(|(k, _)| k == "state").unwrap().1;
                let iss = url.origin().ascii_serialization();
                let back = format!("/api/auth/sso/callback?code=junk&state={state}&iss={iss}");
                places.push(went_to(&b.get(&back).await).to_owned());
            }
            places
        });
    }
    all
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_address_cannot_stop_everybody_who_comes_back_from_the_provider() {
    let mut s = scene(json!({})).await;
    s.connect_owner().await;
    s.idp.world().slow = Duration::from_millis(400);
    let mut crowd = flood(&s, "10.0.0.66", 40).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let asked = Instant::now();
    let (mut boss, place) = s.sign_in(person("boss", MAIL)).await;
    assert_eq!(place, IN);
    assert!(boss.is_in().await);
    assert!(
        asked.elapsed() < Duration::from_secs(5),
        "{:?}",
        asked.elapsed()
    );
    let mut told = vec![];
    while let Some(places) = crowd.join_next().await {
        told.extend(places.unwrap());
    }
    assert!(told.iter().any(|p| p == "/editor/?sso=wait"));
    let asked = s.idp.world().redeemed.len();
    assert!(asked < 30, "the provider was asked {asked} times");
}

#[tokio::test]
async fn what_another_page_loads_does_not_lock_anybody_out() {
    let mut s = scene(json!({})).await;
    s.connect_owner().await;
    let password = s.password.clone();
    let mut b = s.browser();
    let first = s.leave(&mut b, json!({})).await;
    let second = s.leave(&mut b, json!({})).await;
    for n in 0..60 {
        let forged = format!("/api/auth/sso/callback?code=x&state={}", b64url(&[n; 32]));
        assert_eq!(went_to(&b.get(&forged).await), "/editor/?sso=again");
        // A picture on another website: no cookie comes with it.
        assert_eq!(
            went_to(&s.browser().get(&forged).await),
            "/editor/?sso=again"
        );
    }
    let log = events(&s.env.state).await;
    assert!(!log.contains(&"sso_failed".into()), "{log:?}");
    // Both tabs still count, and so does the password.
    for url in [first, second] {
        let back = s.idp.authorize(&url, person("boss", MAIL));
        assert_eq!(went_to(&b.get(&back).await), IN);
    }
    let r = s.browser().sign_in(MAIL, &password).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
}

#[tokio::test]
async fn a_known_browser_is_not_locked_out_by_strangers_at_its_address() {
    let env = env().await;
    let password = test_secret();
    let mut me = Browser::new(&env, "10.0.0.2");
    me.set_up(MAIL, &password).await;
    lock_address(&env, "10.0.0.2").await;
    me.cookies.remove(session::COOKIE);
    let r = me.sign_in(MAIL, &password).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);

    // A key somebody made up, or one of another account, is no help.
    let mut eve = Browser::new(&env, "10.0.0.2");
    let key = session::new_token().unwrap();
    eve.cookies.insert("__Host-gesso_browser".into(), key);
    let r = eve.sign_in(MAIL, &password).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    let (mut ed, _) = member(&env, &mut me, "viewer", "Ed", &password).await;
    lock_address(&env, "10.0.0.9").await;
    let r = ed.sign_in(MAIL, &password).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    // And guesses in the known browser are counted like all others.
    let mut answers = vec![];
    for _ in 0..8 {
        answers.push(me.sign_in(MAIL, WRONG).await.status);
    }
    assert!(
        answers.contains(&StatusCode::TOO_MANY_REQUESTS),
        "{answers:?}"
    );
}

#[tokio::test]
async fn links_and_the_provider_work_from_a_locked_address() {
    let mut s = scene(json!({})).await;
    s.connect_owner().await;
    let password = s.password.clone();
    let (_, id) = member(&s.env, &mut s.owner, "editor", "Ed", &password).await;
    lock_address(&s.env, "10.0.0.2").await;
    assert_eq!(s.sign_in(person("boss", MAIL)).await.1, IN);
    let made = s
        .owner
        .post("/api/auth/invites", json!({ "role": "viewer" }))
        .await;
    let join = json!({ "token": made.body["token"], "name": "Flo", "email": "flo@x.test",
        "password": password });
    let r = s.browser().post("/api/auth/invite/accept", join).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    let made = s
        .owner
        .post(&format!("/api/auth/users/{id}/reset"), json!({}))
        .await;
    let new = json!({ "key": made.body["token"], "password": test_secret() });
    let r = s.browser().post("/api/auth/password/recover", new).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    // Without a link the address still has to wait.
    let junk = json!({ "key": session::new_token().unwrap(), "password": password });
    let r = s.browser().post("/api/auth/password/recover", junk).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_address_cannot_use_up_the_places_for_passwords() {
    let env = env().await;
    let password = test_secret();
    Browser::new(&env, "10.0.0.1").set_up(MAIL, &password).await;
    let mut crowd = tokio::task::JoinSet::new();
    for n in 0..80 {
        let mut b = Browser::new(&env, "10.0.0.66");
        let who = format!("nobody{n}@x.test");
        crowd.spawn(async move { b.sign_in(&who, WRONG).await.status });
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    let r = Browser::new(&env, "10.0.0.2")
        .sign_in(MAIL, &password)
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    crowd.join_all().await;
}

#[tokio::test]
async fn the_log_groups_what_strangers_repeat() {
    let env = env().await;
    let password = test_secret();
    Browser::new(&env, "10.0.0.1").set_up(MAIL, &password).await;
    for ip in ["10.0.0.66", "10.0.0.67"] {
        for n in 0..32 {
            let mut stranger = Browser::new(&env, ip);
            stranger.sign_in(&format!("nobody{n}@x.test"), WRONG).await;
        }
    }
    let failed: Vec<(i64, Option<i64>)> =
        sqlx::query_as("SELECT edits, since FROM audit_log WHERE event = 'login_failed'")
            .fetch_all(&env.state.pool)
            .await
            .unwrap();
    assert_eq!(failed.len(), 2, "{failed:?}");
    assert!(failed.iter().all(|(n, since)| *n > 20 && since.is_some()));
}

#[tokio::test]
async fn a_passkey_works_from_a_locked_address_in_any_browser() {
    let env = env().await;
    let key = Authenticator::new(1);
    Client::new(&env).setup(&key).await;
    lock_address(&env, "10.0.0.2").await;
    let mut new = Client::from_ip(&env, "10.0.0.2");
    let r = new.login(&key, 1).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    // Being wrong still has to wait.
    let forger = Authenticator::new(5);
    let opts = new.post("/api/auth/login/begin", json!({})).await;
    let challenge = Client::challenge(&opts);
    let (cd, ad, _) = key.assert(&challenge, 2);
    let (_, _, sig) = forger.assert(&challenge, 2);
    let forged = login_json(&key, &cd, &ad, &sig);
    let r = new.post("/api/auth/login/finish", forged).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
}
