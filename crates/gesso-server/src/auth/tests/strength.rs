//! How strong a sign-in was goes with the session and with all it makes. A rule
//! or a role that comes later looks at that.

use super::browser::{member, Browser};
use super::sso::{person, scene, went_to, Scene, IN};
use super::*;
use crate::auth::session::hash_token;
use gesso_db::connections::{self, FirstTokens, PickedUp, Pickup};

const NO_STEP: &str = "/editor/?sso=second-step";

fn everybody(role: &str) -> Value {
    json!({ "create": true, "newcomerRole": role })
}

/// The same person after a second step at the provider.
fn with_step(mut who: Value) -> Value {
    who["amr"] = json!(["pwd", "mfa"]);
    who
}

fn gil() -> Value {
    person("gil", "gil@example.test")
}

impl Scene {
    async fn site(&self) {
        let sql = "INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', 's.test', 0)";
        sqlx::query(sql)
            .execute(&self.env.state.pool)
            .await
            .unwrap();
    }

    async fn key(&self, b: &mut Browser) -> Reply {
        let body = json!({ "name": "Script", "level": "look", "days": null });
        b.post("/api/editor/connect/keys", body).await
    }

    /// What an app gets that this browser agreed to and that comes back now.
    async fn app(&self, b: &Browser, code: u8) {
        let session = hash_token(&b.cookies["__Host-gesso_session"]);
        sqlx::query(
            "INSERT INTO ai_codes (code_hash, site_id, user_id, name, client_id, host,
                 redirect_uri, challenge, level, strong, replaces, expires_at)
             SELECT ?1, 's', user_id, 'App', 'c', 'h', 'r', 'c', 'look', strong, 0, ?2
             FROM sessions WHERE token_hash = ?3",
        )
        .bind([code; 32].as_slice())
        .bind(i64::MAX)
        .bind(session.as_slice())
        .execute(&self.env.state.pool)
        .await
        .unwrap();
    }

    /// Whether the token the app picks up for that code works.
    async fn app_works(&self, code: u8) -> bool {
        let family = format!("family-{code}");
        let made = connections::pick_up(
            &self.env.state.pool,
            &Pickup {
                code_hash: &[code; 32],
                client_id: "c",
                redirect_uri: "r",
                challenge: "c",
            },
            &FirstTokens {
                token_hash: &hash_token(&family),
                expires_at: i64::MAX,
                family: &family,
                refresh_hash: &[code; 32],
                rotation_key: &[],
            },
            None,
            gesso_db::now_ms(),
        )
        .await;
        assert!(matches!(made.unwrap(), PickedUp::Made(_)));
        self.works(&family).await
    }

    async fn works(&self, secret: &str) -> bool {
        let found = connections::lookup(
            &self.env.state.pool,
            &hash_token(secret),
            gesso_db::now_ms(),
        )
        .await;
        !found.unwrap().unwrap().needs_two_factor
    }

    async fn policy(&mut self, roles: Value) -> Reply {
        let body = json!({ "roles": roles });
        self.owner.put("/api/auth/two-factor/policy", body).await
    }

    async fn make_editor(&mut self, name: &str) {
        let users = self.owner.get("/api/auth/users").await.body;
        let all = users["users"].as_array().unwrap();
        let found = all.iter().find(|u| u["name"] == name).unwrap();
        let uri = format!("/api/auth/users/{}", found["id"].as_str().unwrap());
        let body = Some(json!({ "role": "editor" }));
        let done = self.owner.call(Method::PATCH, &uri, body).await;
        assert_eq!(done.status, StatusCode::OK, "{:?}", done.body);
    }
}

#[tokio::test]
async fn a_rule_or_a_role_that_comes_later_finds_out_how_strong_a_sign_in_was() {
    for (what, first, provider_asks) in [
        ("then the rule", "editor", false),
        ("then another role", "viewer", false),
        // The owner says that the provider asks everybody.
        ("the rule, and the provider asks everybody", "editor", true),
    ] {
        let mut rules = everybody(first);
        rules["secondStep"] = json!(provider_asks);
        let mut s = scene(rules).await;
        s.site().await;
        if first == "viewer" {
            assert_eq!(s.policy(json!(["editor"])).await.status, StatusCode::OK);
        }
        let (mut weak, place) = s.sign_in(gil()).await;
        assert_eq!(place, IN, "{what}");
        let key = s.key(&mut weak).await.body["key"].clone();
        let key = key.as_str().unwrap().to_owned();
        for code in [1, 2] {
            s.app(&weak, code).await;
        }
        assert!(weak.is_in().await && s.works(&key).await && s.app_works(1).await);

        if first == "viewer" {
            s.make_editor("gil").await;
        } else {
            assert_eq!(s.policy(json!(["editor"])).await.status, StatusCode::OK);
        }
        let strong = provider_asks;
        assert_eq!(weak.is_in().await, strong, "{what}: session");
        assert_eq!(s.works(&key).await, strong, "{what}: key");
        assert_eq!(s.works("family-1").await, strong, "{what}: app");
        assert_eq!(s.app_works(2).await, strong, "{what}: code");
        let again = s.key(&mut weak).await.status;
        assert_eq!(again == StatusCode::CREATED, strong, "{what}: another key");
        if strong {
            continue;
        }
        // The way back is the one they came by, with a second step this time.
        let status = weak.get("/api/auth/status").await.body;
        assert_eq!(status["user"], Value::Null, "{what}");
        let ways = json!({ "name": "gil", "setUp": false, "signIn": false, "provider": true });
        assert_eq!(status["twoFactorSetup"], ways, "{what}");
        let ask = json!({ "again": true });
        assert_eq!(s.round(&mut weak, ask.clone(), gil()).await, NO_STEP);
        assert_eq!(s.round(&mut weak, ask, with_step(gil())).await, IN);
        assert!(weak.is_in().await, "{what}");
        let made = s.key(&mut weak).await;
        assert!(s.works(made.body["key"].as_str().unwrap()).await, "{what}");
    }
}

#[tokio::test]
async fn an_invitation_and_a_reset_link_do_not_make_a_sign_in_stronger() {
    let mut s = scene(json!({})).await;
    let password = s.password.clone();
    let made = s
        .owner
        .post("/api/auth/invites", json!({ "role": "editor" }));
    let invite = json!({ "invite": made.await.body["token"] });
    let mut invited = s.browser();
    let ivy = person("ivy", "ivy@example.test");
    assert_eq!(s.round(&mut invited, invite, ivy).await, IN);
    let (_, id) = member(&s.env, &mut s.owner, "editor", "Pat", &password).await;
    let uri = format!("/api/auth/users/{id}/reset");
    let reset = json!({ "reset": s.owner.post(&uri, json!({})).await.body["token"] });
    let mut restored = s.browser();
    let pat = person("pat", "pat@example.test");
    assert_eq!(s.round(&mut restored, reset, pat).await, IN);
    assert_eq!(s.policy(json!(["editor"])).await.status, StatusCode::OK);
    assert!(!invited.is_in().await && !restored.is_in().await);
}

#[tokio::test]
async fn the_provider_is_asked_to_look_again_only_after_a_weak_sign_in() {
    let s = scene(everybody("editor")).await;
    let first = s.leave(&mut s.browser(), json!({})).await;
    assert!(!first.contains("max_age"));
    let again = s.leave(&mut s.browser(), json!({ "again": true })).await;
    assert!(again.contains("max_age=0"));
}

/// The owner said that the provider asks everybody, and that was wrong.
#[tokio::test]
async fn taking_back_that_the_provider_asks_everybody_counts_for_open_sessions() {
    let mut rules = everybody("editor");
    rules["secondStep"] = json!(true);
    let mut s = scene(rules.clone()).await;
    s.site().await;
    let (mut gil, place) = s.sign_in(gil()).await;
    assert_eq!(place, IN);
    let key = s.key(&mut gil).await.body["key"].clone();
    let key = key.as_str().unwrap();
    s.app(&gil, 1).await;
    assert_eq!(s.policy(json!(["editor"])).await.status, StatusCode::OK);
    // Another change leaves it as it is.
    assert_eq!(s.save(rules).await.status, StatusCode::OK);
    assert!(gil.is_in().await && s.works(key).await);
    assert_eq!(s.save(everybody("editor")).await.status, StatusCode::OK);
    assert!(!gil.is_in().await && !s.works(key).await && !s.app_works(1).await);
}

/// Everybody whose session is too weak hears of a way they can go to the end.
#[tokio::test]
async fn a_weak_session_leads_to_a_way_that_works() {
    let mut s = scene(everybody("editor")).await;
    let password = s.password.clone();
    let (mut pat, _) = member(&s.env, &mut s.owner, "editor", "Pat", &password).await;
    s.connect_owner().await;
    let boss = s.owner_id().await;
    let connect = json!({ "currentPassword": password });
    let begun = pat.post("/api/auth/sso/connect", connect.clone()).await;
    let who = person("pat", "pat@example.test");
    let url = begun.body["url"].as_str().unwrap();
    let back = s.idp.authorize(url, who.clone());
    assert_eq!(went_to(&pat.get(&back).await), "/editor/?sso=connected");
    let (mut weak, _) = s.sign_in(who).await;
    assert_eq!(s.policy(json!(["editor"])).await.status, StatusCode::OK);

    let ways = async |b: &mut Browser| {
        let said = b.get("/api/auth/status").await.body["twoFactorSetup"].clone();
        ["setUp", "signIn", "provider"].map(|way| said[way] == true)
    };
    assert_eq!(ways(&mut weak).await, [true, false, true]);
    // With an app of their own, a password and its code are enough.
    let pool = s.env.state.pool.clone();
    let app = "INSERT INTO two_factor (user_id, nonce, ciphertext, enabled_at, created_at)
        SELECT id, zeroblob(12), zeroblob(40), 1, 1 FROM users WHERE name = 'Pat'";
    sqlx::query(app).execute(&pool).await.unwrap();
    assert_eq!(ways(&mut weak).await, [false, true, true]);
    // Where the provider is required, a password opens nothing.
    let boss_in = s.sign_in(person("boss", super::sso::MAIL)).await.1;
    assert_eq!(boss_in, IN);
    assert_eq!(s.require(&[&boss]).await.status, StatusCode::OK);
    assert_eq!(ways(&mut weak).await, [false, false, true]);
}

/// Somebody can be at the provider for minutes.
#[tokio::test]
async fn a_session_that_ended_meanwhile_connects_nobody() {
    for what in [
        "DELETE FROM sessions",
        "UPDATE sessions SET created_at = 0, seen_at = 0",
        "UPDATE sessions SET expires_at = 1",
    ] {
        let mut s = scene(json!({})).await;
        let begin = json!({ "currentPassword": s.password });
        let begun = s.owner.post("/api/auth/sso/connect", begin).await;
        let url = begun.body["url"].as_str().unwrap();
        let back = s.idp.authorize(url, person("boss", super::sso::MAIL));
        let pool = s.env.state.pool.clone();
        sqlx::query(what).execute(&pool).await.unwrap();
        let answer = s.owner.get(&back).await;
        assert_eq!(went_to(&answer), "/editor/?sso=again", "{what}");
        let connected = gesso_db::sso::connected(&pool).await.unwrap();
        assert!(connected.is_empty(), "{what}");
    }
}
