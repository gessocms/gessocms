//! Two-step sign-in, one-time reset links and the role policy.

use super::*;
use crate::auth::totp;

const LOGIN: &str = "/api/auth/password/login";
const POLICY: &str = "/api/auth/two-factor/policy";
const EMAIL: &str = "ada@example.com";

/// An owner who signs in with a password.
async fn owner(env: &Env) -> (Client, String) {
    let password = test_secret();
    let mut c = Client::new(env);
    let done = c.password_setup("Ada", EMAIL, &password).await;
    assert_eq!(done.status, StatusCode::OK, "{:?}", done.body);
    (c, password)
}

fn later(steps: i64) -> i64 {
    gesso_db::now_ms() + steps * 30_000
}

/// Turn it on; returns the app's secret and the recovery codes.
async fn turn_on(c: &mut Client, password: &str) -> (String, Vec<String>) {
    let begun = c
        .post(
            "/api/auth/two-factor/begin",
            json!({ "currentPassword": password }),
        )
        .await;
    assert_eq!(begun.status, StatusCode::OK, "{:?}", begun.body);
    assert_eq!(begun.headers[header::CACHE_CONTROL], "no-store");
    let secret = begun.body["secret"].as_str().unwrap().to_owned();
    assert!(begun.body["uri"].as_str().unwrap().contains(&secret));
    assert!(begun.body["qr"]["path"].as_str().unwrap().starts_with('M'));
    // One step ago, so that the test can use the current one to sign in.
    let code = totp::current_code(&secret, later(-1));
    let on = c
        .post("/api/auth/two-factor/enable", json!({ "code": code }))
        .await;
    assert_eq!(on.status, StatusCode::OK, "{:?}", on.body);
    let codes = on.body["recoveryCodes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap().to_owned())
        .collect();
    (secret, codes)
}

fn credentials(password: &str, code: Option<&str>) -> Value {
    match code {
        Some(code) => json!({ "email": EMAIL, "password": password, "code": code }),
        None => json!({ "email": EMAIL, "password": password }),
    }
}

#[tokio::test]
async fn a_password_alone_no_longer_signs_in() {
    let env = env().await;
    let (mut c, password) = owner(&env).await;
    let mut elsewhere = Client::new(&env);
    let signed = elsewhere.post(LOGIN, credentials(&password, None)).await;
    assert_eq!(signed.status, StatusCode::OK);

    let (secret, codes) = turn_on(&mut c, &password).await;
    assert_eq!(codes.len(), 10);
    assert_eq!(c.get("/api/auth/me").await.status, StatusCode::OK);
    assert_eq!(
        elsewhere.get("/api/auth/me").await.status,
        StatusCode::UNAUTHORIZED,
        "sessions from before are signed out"
    );

    let mut d = Client::new(&env);
    let asked = d.post(LOGIN, credentials(&password, None)).await;
    assert_eq!(asked.status, StatusCode::OK);
    assert_eq!(asked.body, json!({ "twoFactorRequired": true }));
    assert!(d.cookie.is_none());
    let wrong = d.post(LOGIN, credentials("not the password", None)).await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED, "the password first");
    let wrong = d.post(LOGIN, credentials(&password, Some("000000x"))).await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    assert!(d.cookie.is_none());

    let code = totp::current_code(&secret, later(1));
    let ok = d.post(LOGIN, credentials(&password, Some(&code))).await;
    assert_eq!(ok.status, StatusCode::OK, "{:?}", ok.body);
    assert_eq!(d.get("/api/auth/me").await.body["name"], "Ada");
    let replay = Client::new(&env)
        .post(LOGIN, credentials(&password, Some(&code)))
        .await;
    assert_eq!(replay.status, StatusCode::UNAUTHORIZED, "one use");

    // A recovery code works once, however it is typed.
    let typed = codes[0].to_uppercase().replace('-', " ");
    for expected in [StatusCode::OK, StatusCode::UNAUTHORIZED] {
        let r = Client::new(&env)
            .post(LOGIN, credentials(&password, Some(&typed)))
            .await;
        assert_eq!(r.status, expected);
    }
    let status = c.get("/api/auth/two-factor").await.body;
    assert_eq!(
        status,
        json!({ "enabled": true, "codesLeft": 9, "required": false, "password": true })
    );
}

#[tokio::test]
async fn code_guesses_are_limited_across_addresses() {
    let env = env().await;
    let (mut c, password) = owner(&env).await;
    let (_, codes) = turn_on(&mut c, &password).await;
    let mut limited = false;
    for n in 0..12 {
        let r = Client::from_ip(&env, &format!("203.0.113.{n}"))
            .post(LOGIN, credentials(&password, Some("123456")))
            .await;
        limited |= r.status == StatusCode::TOO_MANY_REQUESTS;
    }
    assert!(limited, "a new address must not give new guesses");
    // The wait doubles each time. Make it longer than a busy machine needs to
    // hash the next password.
    let bucket = (
        format!("code:{}", user_id(&mut c).await),
        std::net::Ipv4Addr::UNSPECIFIED.into(),
    );
    for _ in 0..8 {
        let now = u64::try_from(gesso_db::now_ms()).unwrap();
        env.state.auth.account_lock.record_failure(&bucket, now);
    }
    let r = Client::from_ip(&env, "203.0.113.99")
        .post(LOGIN, credentials(&password, Some(&codes[0])))
        .await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn the_secret_is_encrypted_with_the_key_of_the_server() {
    let env = env().await;
    let (mut c, password) = owner(&env).await;
    let (secret, _) = turn_on(&mut c, &password).await;
    let row = gesso_db::two_factor::get(&env.state.pool, &user_id(&mut c).await)
        .await
        .unwrap()
        .unwrap();
    assert!(!row
        .ciphertext
        .windows(8)
        .any(|w| w == &secret.as_bytes()[..8]));

    // Without GESSO_SECRET the server makes a key of its own, and that is enough.
    let tmp = tempfile::tempdir().unwrap();
    let mut config = crate::config::Config {
        secret: None,
        data_dir: tmp.path().to_path_buf(),
        ..test_config()
    };
    config.secret = Some(crate::secretbox::load(&config).unwrap().current);
    let generated = env_with(config).await;
    let (mut c, password) = owner(&generated).await;
    turn_on(&mut c, &password).await;
}

async fn user_id(c: &mut Client) -> String {
    c.get("/api/auth/me").await.body["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[tokio::test]
async fn changing_it_needs_the_password_and_a_code() {
    let env = env().await;
    let (mut c, password) = owner(&env).await;
    let r = c
        .post(
            "/api/auth/two-factor/begin",
            json!({ "currentPassword": "a guess, not the password" }),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let (_, codes) = turn_on(&mut c, &password).await;
    let again = c
        .post(
            "/api/auth/two-factor/begin",
            json!({ "currentPassword": password }),
        )
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT);

    let off = "/api/auth/two-factor/disable";
    let body = |code: &str| json!({ "currentPassword": password, "code": code });
    assert_eq!(
        c.post(off, body("wrong-code")).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let fresh = c.post("/api/auth/two-factor/codes", body(&codes[0])).await;
    assert_eq!(fresh.status, StatusCode::OK);
    let fresh = fresh.body["recoveryCodes"][0].as_str().unwrap().to_owned();
    assert_eq!(
        c.post(off, body(&codes[1])).await.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "the old codes are gone"
    );
    assert_eq!(c.post(off, body(&fresh)).await.status, StatusCode::OK);
    let r = Client::new(&env)
        .post(LOGIN, credentials(&password, None))
        .await;
    assert_eq!(r.body["user"]["name"], "Ada");
}

/// Add a member through an invite; returns their client.
async fn member(env: &Env, owner: &mut Client, email: &str, password: &str) -> Client {
    let invite = owner
        .post("/api/auth/invites", json!({ "role": "editor" }))
        .await;
    let mut c = Client::new(env);
    let joined = c
        .post(
            "/api/auth/invite/accept",
            json!({
                "token": invite.body["token"],
                "name": email.split('@').next().unwrap(),
                "email": email,
                "password": password,
            }),
        )
        .await;
    assert_eq!(joined.status, StatusCode::OK, "{:?}", joined.body);
    c
}

#[tokio::test]
async fn a_required_role_gets_nothing_but_enrolment() {
    let env = env().await;
    let (mut ada, password) = owner(&env).await;
    let bob_password = test_secret();
    let mut bob = member(&env, &mut ada, "bob@example.com", &bob_password).await;
    assert_eq!(
        bob.call(Method::PUT, POLICY, Some(json!({ "roles": [] })))
            .await
            .status,
        StatusCode::FORBIDDEN
    );

    // The owner cannot lock themselves out.
    let all = json!({ "roles": ["owner", "editor"] });
    let r = ada.call(Method::PUT, POLICY, Some(all.clone())).await;
    assert_eq!(r.status, StatusCode::CONFLICT);
    let (_, codes) = turn_on(&mut ada, &password).await;
    let r = ada.call(Method::PUT, POLICY, Some(all)).await;
    assert_eq!(r.body, json!({ "roles": ["owner", "editor"] }));
    assert_eq!(ada.get("/api/editor/ping").await.status, StatusCode::OK);
    let off = ada
        .post(
            "/api/auth/two-factor/disable",
            json!({ "currentPassword": password, "code": codes[0] }),
        )
        .await;
    assert_eq!(off.status, StatusCode::CONFLICT);

    // Bob is still signed in, but only to set up the second step.
    for path in ["/api/editor/ping", "/api/auth/me", "/api/auth/account"] {
        let r = bob.get(path).await;
        assert_eq!(r.status, StatusCode::FORBIDDEN, "{path}");
        assert_eq!(r.body["error"], "two_factor_required");
    }
    let status = bob.get("/api/auth/status").await.body;
    assert_eq!(status["user"], Value::Null);
    assert_eq!(status["twoFactorSetup"]["name"], "bob");
    turn_on(&mut bob, &bob_password).await;
    assert_eq!(bob.get("/api/editor/ping").await.status, StatusCode::OK);
    assert_eq!(
        bob.get("/api/auth/status").await.body["user"]["name"],
        "bob"
    );

    let users = ada.get("/api/auth/users").await.body;
    for user in users["users"].as_array().unwrap() {
        assert_eq!(user["twoFactor"], true);
        assert_eq!(user["passkeys"], 0);
    }
}

#[tokio::test]
async fn a_passkey_counts_as_two_steps() {
    let env = env().await;
    let mut c = Client::new(&env);
    let key = Authenticator::new(1);
    c.setup(&key).await;
    let r = c
        .call(Method::PUT, POLICY, Some(json!({ "roles": ["owner"] })))
        .await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
    assert_eq!(c.get("/api/auth/me").await.status, StatusCode::OK);
    let mut again = Client::new(&env);
    assert_eq!(again.login(&key, 1).await.status, StatusCode::OK);
    assert_eq!(again.get("/api/editor/ping").await.status, StatusCode::OK);
}

#[tokio::test]
async fn an_owner_gives_a_member_a_link_that_works_once() {
    let env = env().await;
    let (mut ada, _) = owner(&env).await;
    let (old, new) = (test_secret(), test_secret());
    let mut bob = member(&env, &mut ada, "bob@example.com", &old).await;
    turn_on(&mut bob, &old).await;
    let bob_id = user_id(&mut bob).await;
    let path = format!("/api/auth/users/{bob_id}/reset");
    assert_eq!(
        bob.post(&path, json!({})).await.status,
        StatusCode::FORBIDDEN,
        "owners only"
    );
    let own = format!("/api/auth/users/{}/reset", user_id(&mut ada).await);
    assert_eq!(ada.post(&own, json!({})).await.status, StatusCode::CONFLICT);

    let link = ada.post(&path, json!({ "removeTwoFactor": true })).await;
    assert_eq!(link.status, StatusCode::OK, "{:?}", link.body);
    assert_eq!(link.headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(
        bob.get("/api/auth/me").await.status,
        StatusCode::OK,
        "nothing changes before the link is used"
    );

    let recover = "/api/auth/password/recover";
    let body = json!({ "key": link.body["token"], "password": new });
    let mut fresh = Client::new(&env);
    let done = fresh.post(recover, body.clone()).await;
    assert_eq!(done.status, StatusCode::OK, "{:?}", done.body);
    assert_eq!(done.body["signInAs"], "bob@example.com");
    assert!(
        fresh.cookie.is_none(),
        "the new password signs in, not the link"
    );
    assert_eq!(
        fresh.post(recover, body).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        bob.get("/api/auth/me").await.status,
        StatusCode::UNAUTHORIZED
    );
    let signed = fresh
        .post(
            LOGIN,
            json!({ "email": "bob@example.com", "password": new }),
        )
        .await;
    assert_eq!(signed.body["user"]["name"], "bob");

    let log = gesso_db::audit::recent(&env.state.pool, 50).await.unwrap();
    for event in ["reset_link_created", "password_recovered", "two_factor_on"] {
        assert!(log.iter().any(|e| e.event == event), "{event}");
    }
}
