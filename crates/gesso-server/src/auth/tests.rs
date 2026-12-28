//! End-to-end tests through the axum router with a software authenticator.

use super::webauthn::testkit::{Authenticator, ORIGIN};
use super::webauthn::{b64url, b64url_decode};
use crate::config::test_config;
use crate::http::AppState;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use axum::middleware;
use axum::routing::get;
use axum::Router;
use serde_json::{json, Value};
use std::net::{IpAddr, SocketAddr};
use tower::ServiceExt;

async fn ok() -> &'static str {
    "ok"
}

mod browser;
mod connections;
mod crowd;
mod ends;
mod forgot;
mod idp;
mod moving;
mod own_roles;
mod removed;
mod sessions;
mod shared_browser;
mod sso;
mod strength;
mod support;
mod two_factor;

struct Env {
    app: Router,
    state: AppState,
}

async fn env() -> Env {
    env_with(test_config()).await
}

async fn env_with(cfg: crate::config::Config) -> Env {
    let pool = crate::http::test_pool().await;
    let state = AppState::new(&cfg, pool);
    // Stand-in editor routes behind the real guards, and those that make keys.
    let editor =
        Router::new()
            .route("/ping", get(ok).post(ok))
            .layer(middleware::from_fn_with_state(
                state.clone(),
                super::guard::editor_api,
            ));
    let app = Router::new()
        .nest("/api/auth", super::router(state.clone()))
        .nest("/api/auth", super::callback_router())
        .nest("/api/editor", editor)
        .nest(
            "/api/editor",
            crate::connect::router().layer(middleware::from_fn_with_state(
                state.clone(),
                super::guard::any_user,
            )),
        )
        .with_state(state.clone());
    Env { app, state }
}

#[derive(Clone)]
struct Client {
    app: Router,
    cookie: Option<String>,
    /// Peer address presented to the server (none = unspecified).
    ip: Option<IpAddr>,
    /// One extra request header.
    header: Option<(&'static str, &'static str)>,
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

impl Client {
    fn new(env: &Env) -> Self {
        Self {
            app: env.app.clone(),
            cookie: None,
            ip: None,
            header: None,
        }
    }

    fn from_ip(env: &Env, ip: &str) -> Self {
        Self {
            ip: Some(ip.parse().unwrap()),
            ..Self::new(env)
        }
    }

    async fn call(&mut self, method: Method, uri: &str, body: Option<Value>) -> Reply {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, ORIGIN);
        if let Some(c) = &self.cookie {
            req = req.header(header::COOKIE, c);
        }
        if let Some((name, value)) = self.header {
            req = req.header(name, value);
        }
        let body = match body {
            Some(b) => {
                req = req.header(header::CONTENT_TYPE, "application/json");
                Body::from(b.to_string())
            }
            None => Body::empty(),
        };
        let mut req = req.body(body).unwrap();
        if let Some(ip) = self.ip {
            req.extensions_mut()
                .insert(ConnectInfo(SocketAddr::new(ip, 50_000)));
        }
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if let Some(sc) = headers
            .get(header::SET_COOKIE)
            .and_then(|v| v.to_str().ok())
        {
            let pair = sc.split(';').next().unwrap();
            if sc.contains("Max-Age=0") {
                self.cookie = None;
            } else {
                self.cookie = Some(pair.to_owned());
            }
        }
        Reply {
            status,
            headers,
            body,
        }
    }

    async fn get(&mut self, uri: &str) -> Reply {
        self.call(Method::GET, uri, None).await
    }

    async fn post(&mut self, uri: &str, body: Value) -> Reply {
        self.call(Method::POST, uri, Some(body)).await
    }

    fn challenge(options: &Reply) -> Vec<u8> {
        b64url_decode(options.body["challenge"].as_str().unwrap()).unwrap()
    }

    /// Run a registration ceremony against `<prefix>/begin` and `/finish`.
    async fn register(&mut self, prefix: &str, begin: Value, a: &Authenticator) -> Reply {
        let opts = self.post(&format!("{prefix}/begin"), begin).await;
        assert_eq!(opts.status, StatusCode::OK, "{:?}", opts.body);
        let (cd, att) = a.register(&Self::challenge(&opts));
        self.post(
            &format!("{prefix}/finish"),
            json!({
                "id": a.credential_id_b64(),
                "clientDataJSON": b64url(&cd),
                "attestationObject": b64url(&att),
            }),
        )
        .await
    }

    async fn login_body(&mut self, a: &Authenticator, count: u32) -> Value {
        let opts = self.post("/api/auth/login/begin", json!({})).await;
        assert_eq!(opts.status, StatusCode::OK);
        let (cd, ad, sig) = a.assert(&Self::challenge(&opts), count);
        login_json(a, &cd, &ad, &sig)
    }

    async fn login(&mut self, a: &Authenticator, count: u32) -> Reply {
        let body = self.login_body(a, count).await;
        self.post("/api/auth/login/finish", body).await
    }

    async fn setup(&mut self, a: &Authenticator) -> Reply {
        self.register("/api/auth/setup", json!({ "name": "Owner" }), a)
            .await
    }

    async fn password_setup(&mut self, name: &str, email: &str, password: &str) -> Reply {
        self.post(
            "/api/auth/setup",
            json!({ "name": name, "email": email, "password": password }),
        )
        .await
    }
}

fn login_json(a: &Authenticator, cd: &[u8], ad: &[u8], sig: &[u8]) -> Value {
    json!({
        "id": a.credential_id_b64(),
        "clientDataJSON": b64url(cd),
        "authenticatorData": b64url(ad),
        "signature": b64url(sig),
    })
}

async fn events(state: &AppState) -> Vec<String> {
    gesso_db::audit::recent(&state.pool, 200)
        .await
        .unwrap()
        .into_iter()
        .map(|e| e.event)
        .collect()
}

fn test_secret() -> String {
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw).unwrap();
    format!("pw-{}", b64url(&raw))
}

#[tokio::test]
async fn password_is_the_default_setup_and_sign_in() {
    let env = env().await;
    let mut c = Client::new(&env);
    let password = test_secret();
    let done = c
        .password_setup("Owner", "owner@example.test", &password)
        .await;
    assert_eq!(done.status, StatusCode::OK);
    assert!(done.body["recoveryKey"].as_str().unwrap().len() > 20);
    assert_eq!(done.body["user"]["role"], "owner");
    assert_eq!(c.get("/api/auth/me").await.body["role"], "owner");
    assert_eq!(c.get("/api/auth/status").await.body["setupRequired"], false);
    assert_eq!(
        c.post("/api/auth/logout", json!({})).await.status,
        StatusCode::OK
    );

    let mut other = Client::new(&env);
    let login = other
        .post(
            "/api/auth/password/login",
            json!({ "email": "owner@example.test", "password": password }),
        )
        .await;
    assert_eq!(login.status, StatusCode::OK);
    assert_eq!(other.get("/api/auth/me").await.body["role"], "owner");
    let again = Client::new(&env)
        .password_setup("Mallory", "mallory@example.test", &password)
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn password_invite_does_not_need_a_passkey() {
    let env = env().await;
    let mut owner = Client::new(&env);
    let password = test_secret();
    let created = owner
        .password_setup("Owner", "owner@example.test", &password)
        .await;
    assert_eq!(created.status, StatusCode::OK);
    let inv = owner
        .post("/api/auth/invites", json!({ "role": "editor" }))
        .await;
    let token = inv.body["token"].as_str().unwrap();
    sqlx::query(
        "INSERT INTO sites (id, name, domain, settings_json, created_at) VALUES ('s', 'Acme', '', '{}', 1)",
    )
    .execute(&env.state.pool)
    .await
    .unwrap();
    let look = || async {
        let body = json!({ "token": token });
        Client::new(&env).post("/api/auth/invite/look", body).await
    };
    let told = look().await;
    assert_eq!(told.status, StatusCode::OK, "{}", told.body);
    assert_eq!(told.body["sender"], "Owner");
    assert_eq!(told.body["role"], "editor");
    assert_eq!(told.body["design"], false);
    assert_eq!(told.body["site"], "Acme");
    let mut guest = Client::new(&env);
    let joined = guest
        .post(
            "/api/auth/invite/accept",
            json!({
                "token": token,
                "name": "Eddie",
                "email": "eddie@example.test",
                "password": password,
            }),
        )
        .await;
    assert_eq!(joined.status, StatusCode::OK);
    assert_eq!(joined.body["user"]["role"], "editor");
    assert!(joined.body["recoveryKey"].as_str().is_some());
    assert_eq!(guest.get("/api/auth/me").await.body["name"], "Eddie");
    assert_eq!(look().await.status, StatusCode::NOT_FOUND, "it was used");
    let late = Client::new(&env)
        .post(
            "/api/auth/invite/accept",
            json!({
                "token": token,
                "name": "Late",
                "email": "late@example.test",
                "password": password,
            }),
        )
        .await;
    assert_eq!(late.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn first_passkey_requires_current_password() {
    let env = env().await;
    let mut c = Client::new(&env);
    let password = test_secret();
    assert_eq!(
        c.password_setup("Owner", "owner@example.test", &password)
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        c.post("/api/auth/keys/enroll", json!({ "name": "Laptop" }))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        c.post(
            "/api/auth/keys/enroll",
            json!({ "name": "Laptop", "currentPassword": test_secret() }),
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
    let a = Authenticator::new(1);
    let opts = c
        .post(
            "/api/auth/keys/enroll",
            json!({ "name": "Laptop", "currentPassword": password }),
        )
        .await;
    assert_eq!(opts.status, StatusCode::OK);
    let (cd, att) = a.register(&Client::challenge(&opts));
    let done = c
        .post(
            "/api/auth/keys/finish",
            json!({
                "id": a.credential_id_b64(),
                "clientDataJSON": b64url(&cd),
                "attestationObject": b64url(&att),
            }),
        )
        .await;
    assert_eq!(done.status, StatusCode::OK);
    assert_eq!(
        c.post(
            "/api/auth/keys/enroll",
            json!({ "name": "Phone", "currentPassword": password }),
        )
        .await
        .status,
        StatusCode::CONFLICT
    );
    let mut other = Client::new(&env);
    assert_eq!(other.login(&a, 1).await.status, StatusCode::OK);
}

#[tokio::test]
async fn password_setup_respects_the_setup_token() {
    let mut cfg = test_config();
    let setup_token = test_secret();
    cfg.setup_token = Some(crate::config::Secret::new(&setup_token));
    let env = env_with(cfg).await;
    let mut c = Client::new(&env);
    let password = test_secret();
    assert_eq!(
        c.password_setup("Owner", "owner@example.test", &password)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let ok = c
        .post(
            "/api/auth/setup",
            json!({
                "name": "Owner",
                "email": "owner@example.test",
                "password": password,
                "setupToken": setup_token,
            }),
        )
        .await;
    assert_eq!(ok.status, StatusCode::OK);
}

#[tokio::test]
async fn setup_login_logout_and_protected_route() {
    let env = env().await;
    let mut c = Client::new(&env);
    let st = c.get("/api/auth/status").await;
    assert_eq!(st.body["setupRequired"], true);
    assert_eq!(
        c.get("/api/editor/ping").await.status,
        StatusCode::UNAUTHORIZED
    );

    let owner = Authenticator::new(1);
    let done = c.setup(&owner).await;
    assert_eq!(done.status, StatusCode::OK, "{:?}", done.body);
    let cookie = done
        .headers
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap();
    for attr in [
        "__Host-gesso_session=",
        "HttpOnly",
        "Secure",
        "SameSite=Lax",
        "Path=/",
    ] {
        assert!(cookie.contains(attr), "{attr} in {cookie}");
    }
    assert_eq!(c.get("/api/editor/ping").await.status, StatusCode::OK);
    assert_eq!(c.get("/api/auth/me").await.body["role"], "owner");
    assert_eq!(c.get("/api/auth/status").await.body["setupRequired"], false);

    // Only the hash is stored.
    let token = c.cookie.clone().unwrap();
    let token = token.split_once('=').unwrap().1.to_owned();
    assert!(gesso_db::sessions::lookup(
        &env.state.pool,
        &super::session::hash_token(&token),
        gesso_db::now_ms()
    )
    .await
    .unwrap()
    .is_some());
    let stored: Vec<(Vec<u8>,)> = sqlx::query_as("SELECT token_hash FROM sessions")
        .fetch_all(&env.state.pool)
        .await
        .unwrap();
    assert!(stored
        .iter()
        .all(|(h,)| h.len() == 32 && h != token.as_bytes()));

    // Logout revokes server-side: the old cookie stops working.
    let old_cookie = c.cookie.clone();
    assert_eq!(
        c.call(Method::POST, "/api/auth/logout", None).await.status,
        StatusCode::OK
    );
    assert!(c.cookie.is_none());
    c.cookie = old_cookie;
    assert_eq!(
        c.get("/api/editor/ping").await.status,
        StatusCode::UNAUTHORIZED
    );
    c.cookie = None;

    // Sign back in with the passkey.
    let login = c.login(&owner, 1).await;
    assert_eq!(login.status, StatusCode::OK, "{:?}", login.body);
    assert_eq!(c.get("/api/editor/ping").await.status, StatusCode::OK);

    let ev = events(&env.state).await;
    for e in ["setup", "login"] {
        assert!(ev.iter().any(|x| x == e), "missing {e} in {ev:?}");
    }
}

#[tokio::test]
async fn status_gives_the_shape_of_the_brush_and_not_the_name_of_the_site() {
    let env = env().await;
    let mut c = Client::new(&env);
    assert_eq!(c.setup(&Authenticator::new(1)).await.status, StatusCode::OK);
    let mut visitor = Client::new(&env);
    assert_eq!(
        visitor.get("/api/auth/status").await.body.get("brush"),
        None,
        "without a site it is the brush of Gesso itself"
    );

    let site = gesso_core::content::Site {
        id: gesso_core::content::new_id(),
        name: "Secret Launch".into(),
        domain: "launch.example".into(),
        settings: serde_json::Map::new(),
        created_at: 0,
    };
    gesso_db::sites::create(&env.state.pool, site)
        .await
        .unwrap();
    let body = visitor.get("/api/auth/status").await.body;
    assert_eq!(body["brush"], gesso_core::brush::code("Secret Launch"));
    let text = body.to_string().to_lowercase();
    assert!(
        !text.contains("secret") && !text.contains("launch"),
        "{text}"
    );
}

#[tokio::test]
async fn setup_closes_after_first_owner() {
    let env = env().await;
    let mut c = Client::new(&env);
    assert_eq!(c.setup(&Authenticator::new(1)).await.status, StatusCode::OK);
    let mut other = Client::new(&env);
    let r = other
        .post("/api/auth/setup/begin", json!({ "name": "Mallory" }))
        .await;
    assert_eq!(r.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn setup_token_blocks_unauthenticated_owner_bootstrap() {
    let mut cfg = test_config();
    cfg.setup_token = Some(crate::config::Secret::new("correct-setup-token"));
    let env = env_with(cfg).await;
    let mut c = Client::new(&env);
    let status = c.get("/api/auth/status").await;
    assert_eq!(status.body["setupRequired"], true);
    assert_eq!(status.body["setupTokenRequired"], true);
    assert_eq!(
        c.post("/api/auth/setup/begin", json!({ "name": "Owner" }))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        c.post(
            "/api/auth/setup/begin",
            json!({ "name": "Owner", "setupToken": "wrong-setup-token" })
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );
    let owner = Authenticator::new(1);
    let opts = c
        .post(
            "/api/auth/setup/begin",
            json!({ "name": "Owner", "setupToken": "correct-setup-token" }),
        )
        .await;
    assert_eq!(opts.status, StatusCode::OK, "{:?}", opts.body);
    let (cd, att) = owner.register(&Client::challenge(&opts));
    let done = c
        .post(
            "/api/auth/setup/finish",
            json!({
                "id": owner.credential_id_b64(),
                "clientDataJSON": b64url(&cd),
                "attestationObject": b64url(&att),
                "setupToken": "correct-setup-token",
            }),
        )
        .await;
    assert_eq!(done.status, StatusCode::OK, "{:?}", done.body);
    assert_eq!(c.get("/api/auth/me").await.body["role"], "owner");
}

#[tokio::test]
async fn only_a_browser_on_this_computer_sets_up_without_a_token() {
    let env = env().await;
    let needed = "setupTokenRequired";
    for ip in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
        let status = Client::from_ip(&env, ip).get("/api/auth/status").await;
        assert_eq!(status.body[needed], false, "{ip}");
    }
    let mut remote = Client::from_ip(&env, "192.168.1.20");
    assert_eq!(remote.get("/api/auth/status").await.body[needed], true);
    let refused = remote
        .password_setup("Mallory", "m@example.com", &test_secret())
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    // A proxy on this computer connects from loopback, whoever is behind it.
    let mut proxied = Client::from_ip(&env, "127.0.0.1");
    proxied.header = Some(("x-forwarded-for", "192.168.1.20"));
    assert_eq!(proxied.get("/api/auth/status").await.body[needed], true);

    // The token from the terminal opens it for them.
    let (token, _) = env.state.auth.setup.announce().unwrap();
    let ok = remote
        .post(
            "/api/auth/setup/begin",
            json!({ "name": "Owner", "setupToken": token }),
        )
        .await;
    assert_eq!(ok.status, StatusCode::OK, "{:?}", ok.body);
}

#[tokio::test]
async fn non_loopback_bind_requires_a_setup_token() {
    let mut cfg = test_config();
    cfg.addr = "0.0.0.0:4848".parse().unwrap();
    let env = env_with(cfg).await;
    let mut c = Client::new(&env);
    assert_eq!(
        c.get("/api/auth/status").await.body["setupTokenRequired"],
        true
    );
    assert_eq!(
        c.post("/api/auth/setup/begin", json!({ "name": "Owner" }))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn loopback_bind_with_public_origin_requires_a_setup_token() {
    let mut cfg = test_config();
    cfg.addr = "127.0.0.1:4848".parse().unwrap();
    cfg.origin = "https://cms.example.com".into();
    cfg.rp_id = "example.com".into();
    let env = env_with(cfg).await;
    let mut c = Client::new(&env);
    assert_eq!(
        c.get("/api/auth/status").await.body["setupTokenRequired"],
        true
    );
    assert_eq!(
        c.post("/api/auth/setup/begin", json!({ "name": "Owner" }))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn concurrent_setups_make_one_owner() {
    let env = env().await;
    let mut a = Client::new(&env);
    let mut b = Client::new(&env);
    let (ka, kb) = (Authenticator::new(1), Authenticator::new(2));
    // Both begin while zero users exist, then race to finish.
    let oa = a
        .post("/api/auth/setup/begin", json!({ "name": "A" }))
        .await;
    let ob = b
        .post("/api/auth/setup/begin", json!({ "name": "B" }))
        .await;
    assert_eq!(oa.status, StatusCode::OK);
    assert_eq!(ob.status, StatusCode::OK);
    let body = |k: &Authenticator, o: &Reply| {
        let (cd, att) = k.register(&Client::challenge(o));
        json!({ "id": k.credential_id_b64(), "clientDataJSON": b64url(&cd), "attestationObject": b64url(&att) })
    };
    let (ba, bb) = (body(&ka, &oa), body(&kb, &ob));
    let (ra, rb) = tokio::join!(
        a.post("/api/auth/setup/finish", ba),
        b.post("/api/auth/setup/finish", bb)
    );
    let mut codes = [ra.status, rb.status];
    codes.sort();
    assert_eq!(codes, [StatusCode::OK, StatusCode::CONFLICT]);
    assert_eq!(gesso_db::users::count(&env.state.pool).await.unwrap(), 1);
}

#[tokio::test]
async fn replayed_and_forged_assertions_fail_generically() {
    let env = env().await;
    let mut c = Client::new(&env);
    let owner = Authenticator::new(1);
    c.setup(&owner).await;
    c.cookie = None;

    let body = c.login_body(&owner, 1).await;
    assert_eq!(
        c.post("/api/auth/login/finish", body.clone()).await.status,
        StatusCode::OK
    );
    c.cookie = None;
    // Same challenge, same signature: the challenge is already consumed.
    let replay = c.post("/api/auth/login/finish", body).await;
    assert_eq!(replay.status, StatusCode::UNAUTHORIZED);
    let replay_body = replay.body.to_string();

    // Wrong origin.
    let opts = c.post("/api/auth/login/begin", json!({})).await;
    let (cd, ad, sig) = owner.assert_with(&Client::challenge(&opts), 2, "https://evil.example");
    let r = c
        .post("/api/auth/login/finish", login_json(&owner, &cd, &ad, &sig))
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);

    // Signature by another key.
    let opts = c.post("/api/auth/login/begin", json!({})).await;
    let thief = Authenticator::new(1); // same credential id, same seed...
    let other = Authenticator::new(5); // ...but sign with a different key
    let (cd, ad, _) = thief.assert(&Client::challenge(&opts), 2);
    let (_, _, sig) = other.assert(&Client::challenge(&opts), 2);
    let r = c
        .post("/api/auth/login/finish", login_json(&owner, &cd, &ad, &sig))
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    // Same body for every failure: no oracle.
    assert_eq!(r.body.to_string(), replay_body);

    // Unknown credential looks identical too.
    let opts = c.post("/api/auth/login/begin", json!({})).await;
    let stranger = Authenticator::new(77);
    let (cd, ad, sig) = stranger.assert(&Client::challenge(&opts), 1);
    let r = c
        .post(
            "/api/auth/login/finish",
            login_json(&stranger, &cd, &ad, &sig),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    assert_eq!(r.body.to_string(), replay_body);

    assert!(events(&env.state).await.iter().any(|e| e == "login_failed"));
}

#[tokio::test]
async fn sign_count_regression_is_rejected() {
    let env = env().await;
    let mut c = Client::new(&env);
    let owner = Authenticator::new(1);
    c.setup(&owner).await;
    assert_eq!(c.login(&owner, 5).await.status, StatusCode::OK);
    assert_eq!(c.login(&owner, 5).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(c.login(&owner, 3).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(c.login(&owner, 6).await.status, StatusCode::OK);
}

#[tokio::test]
async fn expired_challenge_is_rejected() {
    let env = env().await;
    let mut c = Client::new(&env);
    let owner = Authenticator::new(1);
    c.setup(&owner).await;
    c.cookie = None;
    let body = c.login_body(&owner, 1).await;
    sqlx::query("UPDATE challenges SET expires_at = 1")
        .execute(&env.state.pool)
        .await
        .unwrap();
    assert_eq!(
        c.post("/api/auth/login/finish", body).await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn account_lockout_blocks_even_a_valid_login() {
    let env = env().await;
    let mut c = Client::new(&env);
    let owner = Authenticator::new(1);
    c.setup(&owner).await;
    c.cookie = None;
    let forger = Authenticator::new(5);
    for _ in 0..6 {
        let opts = c.post("/api/auth/login/begin", json!({})).await;
        let ch = Client::challenge(&opts);
        let (cd, ad, _) = owner.assert(&ch, 1);
        let (_, _, sig) = forger.assert(&ch, 1);
        let r = c
            .post("/api/auth/login/finish", login_json(&owner, &cd, &ad, &sig))
            .await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    }
    let r = c.login(&owner, 1).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(r.headers.get(header::RETRY_AFTER).is_some());
}

#[tokio::test]
async fn account_lock_is_per_ip_so_a_stranger_cannot_lock_out_the_owner() {
    let env = env().await;
    let owner = Authenticator::new(1);
    Client::new(&env).setup(&owner).await;
    let mut owner_client = Client::from_ip(&env, "203.0.113.7");

    // An attacker at address A knows the credential ID and fails repeatedly.
    let mut attacker = Client::from_ip(&env, "198.51.100.1");
    let forger = Authenticator::new(5);
    for _ in 0..6 {
        let opts = attacker.post("/api/auth/login/begin", json!({})).await;
        let ch = Client::challenge(&opts);
        let (cd, ad, _) = owner.assert(&ch, 1);
        let (_, _, sig) = forger.assert(&ch, 1);
        let r = attacker
            .post("/api/auth/login/finish", login_json(&owner, &cd, &ad, &sig))
            .await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    }
    // From address A the account is now locked, even for a valid assertion.
    let r = attacker.login(&owner, 1).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    // The real owner, from address B, still signs in.
    let r = owner_client.login(&owner, 1).await;
    assert_eq!(r.status, StatusCode::OK, "{:?}", r.body);
}

#[tokio::test]
async fn challenge_flood_from_one_ip_does_not_block_others() {
    let env = env().await;
    let mut flooder = Client::from_ip(&env, "198.51.100.1");
    for _ in 0..5 {
        let r = flooder.post("/api/auth/login/begin", json!({})).await;
        assert_eq!(r.status, StatusCode::OK);
    }
    let r = flooder.post("/api/auth/login/begin", json!({})).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    let mut other = Client::from_ip(&env, "203.0.113.7");
    let r = other.post("/api/auth/login/begin", json!({})).await;
    assert_eq!(r.status, StatusCode::OK);
}

#[tokio::test]
async fn global_challenge_cap_evicts_oldest_instead_of_refusing() {
    let mut env = env().await;
    // Rebuild the app with a tiny global cap.
    let mut state = AppState::new(&test_config(), env.state.pool.clone());
    let mut auth = super::Auth::new(&test_config());
    auth.max_pending_challenges = 2;
    state.auth = std::sync::Arc::new(auth);
    env.app = Router::new()
        .nest("/api/auth", super::router(state.clone()))
        .with_state(state.clone());
    let mut first = Client::from_ip(&env, "10.0.0.1");
    let opts = first.post("/api/auth/login/begin", json!({})).await;
    let oldest = Client::challenge(&opts);
    for ip in ["10.0.0.2", "10.0.0.3"] {
        let r = Client::from_ip(&env, ip)
            .post("/api/auth/login/begin", json!({}))
            .await;
        assert_eq!(r.status, StatusCode::OK);
    }
    let gone =
        gesso_db::sessions::take_challenge(&state.pool, &super::webauthn::sha256(&oldest), 0)
            .await
            .unwrap();
    assert!(gone.is_none(), "oldest challenge should have been evicted");
}

#[tokio::test]
async fn callers_are_locked_after_repeated_failures() {
    let env = env().await;
    let mut c = Client::new(&env);
    let junk =
        json!({ "id": "x", "clientDataJSON": "e30", "authenticatorData": "AA", "signature": "AA" });
    for _ in 0..21 {
        let r = c.post("/api/auth/login/finish", junk.clone()).await;
        assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    }
    let r = c.post("/api/auth/login/finish", junk).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    let guess = json!({ "email": "a@x.test", "password": "a guess, not the password" });
    let r = c.post("/api/auth/password/login", guess).await;
    assert_eq!(r.status, StatusCode::TOO_MANY_REQUESTS);
    // Somebody else at this address may have a passkey that is right.
    let r = c.post("/api/auth/login/begin", json!({})).await;
    assert_eq!(r.status, StatusCode::OK);
}

#[tokio::test]
async fn invites_roles_and_guards() {
    let env = env().await;
    let mut owner = Client::new(&env);
    let owner_key = Authenticator::new(1);
    owner.setup(&owner_key).await;

    // Owner invites a viewer and an editor.
    let redeem = |role: &'static str, seed: u8, name: &'static str| {
        let owner = owner.clone();
        let env_app = env.app.clone();
        async move {
            let mut owner = owner;
            let inv = owner
                .post("/api/auth/invites", json!({ "role": role }))
                .await;
            assert_eq!(inv.status, StatusCode::OK, "{:?}", inv.body);
            let token = inv.body["token"].as_str().unwrap().to_owned();
            let mut guest = Client {
                header: None,
                app: env_app,
                cookie: None,
                ip: None,
            };
            let key = Authenticator::new(seed);
            let done = guest
                .register(
                    "/api/auth/invite",
                    json!({ "token": token, "name": name }),
                    &key,
                )
                .await;
            assert_eq!(done.status, StatusCode::OK, "{:?}", done.body);
            assert_eq!(done.body["user"]["role"], role);
            (guest, token, key)
        }
    };
    let (mut viewer, vtoken, _) = redeem("viewer", 2, "Vera").await;
    let (mut editor, _, _) = redeem("editor", 3, "Eddie").await;

    // Invites are single use.
    let mut late = Client::new(&env);
    let r = late
        .post(
            "/api/auth/invite/begin",
            json!({ "token": vtoken, "name": "Late" }),
        )
        .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);

    // Role guard: 401 / 403 / 200.
    let mut anon = Client::new(&env);
    assert_eq!(
        anon.get("/api/editor/ping").await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        anon.post("/api/editor/ping", json!({})).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(viewer.get("/api/editor/ping").await.status, StatusCode::OK);
    assert_eq!(
        viewer.post("/api/editor/ping", json!({})).await.status,
        StatusCode::FORBIDDEN
    );
    // Design writes are editor-API POSTs: a viewer must get 403 even when the
    // body looks like a style patch.
    assert_eq!(
        viewer
            .post(
                "/api/editor/ping",
                json!([{ "op": "set", "id": "hero-title", "prop": "color", "value": "red" }]),
            )
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        editor.post("/api/editor/ping", json!({})).await.status,
        StatusCode::OK
    );
    assert_eq!(
        owner.post("/api/editor/ping", json!({})).await.status,
        StatusCode::OK
    );

    // Owner-only routes.
    assert_eq!(
        editor.get("/api/auth/users").await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        editor
            .post("/api/auth/invites", json!({ "role": "owner" }))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        anon.get("/api/auth/users").await.status,
        StatusCode::UNAUTHORIZED
    );
    let list = owner.get("/api/auth/users").await;
    assert_eq!(list.body["users"].as_array().unwrap().len(), 3);

    // Role changes apply to live sessions immediately.
    let viewer_id = viewer.get("/api/auth/me").await.body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let patch = owner
        .call(
            Method::PATCH,
            &format!("/api/auth/users/{viewer_id}"),
            Some(json!({ "role": "editor" })),
        )
        .await;
    assert_eq!(patch.status, StatusCode::OK);
    assert_eq!(
        viewer.post("/api/editor/ping", json!({})).await.status,
        StatusCode::OK
    );

    // The last owner cannot be demoted or removed.
    let owner_id = owner.get("/api/auth/me").await.body["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let demote = owner
        .call(
            Method::PATCH,
            &format!("/api/auth/users/{owner_id}"),
            Some(json!({ "role": "viewer" })),
        )
        .await;
    assert_eq!(demote.status, StatusCode::CONFLICT);
    let remove = owner
        .call(Method::DELETE, &format!("/api/auth/users/{owner_id}"), None)
        .await;
    assert_eq!(remove.status, StatusCode::CONFLICT);

    // Removing a user ends their sessions.
    let del = owner
        .call(
            Method::DELETE,
            &format!("/api/auth/users/{viewer_id}"),
            None,
        )
        .await;
    assert_eq!(del.status, StatusCode::OK);
    assert_eq!(
        viewer.get("/api/editor/ping").await.status,
        StatusCode::UNAUTHORIZED
    );

    let ev = events(&env.state).await;
    for e in [
        "setup",
        "invite_created",
        "invite_redeemed",
        "role_changed",
        "user_removed",
    ] {
        assert!(ev.iter().any(|x| x == e), "missing {e} in {ev:?}");
    }
}

#[tokio::test]
async fn malformed_and_oversized_bodies_are_rejected() {
    let env = env().await;
    let mut c = Client::new(&env);
    let r = c.post("/api/auth/setup/begin", json!({ "nope": 1 })).await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = c
        .post("/api/auth/setup/begin", json!({ "name": "  " }))
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let big = "a".repeat(20 * 1024);
    let r = c
        .post("/api/auth/setup/begin", json!({ "name": big }))
        .await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
}

async fn raw_post(
    env: &Env,
    uri: &str,
    content_type: Option<&str>,
    declare_len: bool,
    body: String,
) -> StatusCode {
    let mut req = Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header(header::HOST, "localhost:4848")
        .header(header::ORIGIN, ORIGIN);
    if let Some(ct) = content_type {
        req = req.header(header::CONTENT_TYPE, ct);
    }
    // Without a declared length only the capped read can stop an oversized body.
    if declare_len {
        req = req.header(header::CONTENT_LENGTH, body.len());
    }
    let body = Body::from(body);
    env.app
        .clone()
        .oneshot(req.body(body).unwrap())
        .await
        .unwrap()
        .status()
}

#[tokio::test]
async fn body_size_caps_apply_per_route_before_parsing() {
    let env = env().await;
    // Small routes cap far below the router-wide limit.
    let pad = "a".repeat(2 * 1024);
    let small = json!({ "name": pad }).to_string();
    for declare_len in [false, true] {
        let s = raw_post(
            &env,
            "/api/auth/setup/begin",
            Some("application/json"),
            declare_len,
            small.clone(),
        )
        .await;
        assert_eq!(
            s,
            StatusCode::PAYLOAD_TOO_LARGE,
            "declare_len={declare_len}"
        );
    }
    // Over the router-wide limit, even for a route with a bigger cap.
    let huge =
        json!({ "id": "a", "clientDataJSON": "a".repeat(40 * 1024), "attestationObject": "a" });
    let s = raw_post(
        &env,
        "/api/auth/setup/finish",
        Some("application/json"),
        false,
        huge.to_string(),
    )
    .await;
    assert_eq!(s, StatusCode::PAYLOAD_TOO_LARGE);
    // Within the body cap but over a field cap.
    let long_field =
        json!({ "id": "a", "clientDataJSON": "a".repeat(8 * 1024), "attestationObject": "a" });
    let s = raw_post(
        &env,
        "/api/auth/setup/finish",
        Some("application/json"),
        false,
        long_field.to_string(),
    )
    .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn wrong_content_type_and_unknown_fields_are_rejected() {
    let env = env().await;
    let ok_body = json!({ "name": "Ada" }).to_string();
    for ct in [
        None,
        Some("text/plain"),
        Some("application/x-www-form-urlencoded"),
    ] {
        let s = raw_post(&env, "/api/auth/setup/begin", ct, false, ok_body.clone()).await;
        assert_eq!(s, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{ct:?}");
    }
    let s = raw_post(
        &env,
        "/api/auth/setup/begin",
        Some("application/json; charset=utf-8"),
        false,
        ok_body,
    )
    .await;
    assert_eq!(s, StatusCode::OK);

    let mut c = Client::new(&env);
    let r = c
        .post(
            "/api/auth/setup/begin",
            json!({ "name": "Ada", "role": "owner" }),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    let r = c
        .post(
            "/api/auth/login/finish",
            json!({ "id": "a", "clientDataJSON": "a", "authenticatorData": "a",
                    "signature": "a", "extra": 1 }),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
    // Non-base64url characters are refused before any decoding.
    let r = c
        .post(
            "/api/auth/login/finish",
            json!({ "id": "a b", "clientDataJSON": "a", "authenticatorData": "a",
                    "signature": "a" }),
        )
        .await;
    assert_eq!(r.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn full_app_requires_csrf_on_auth_posts() {
    let app = crate::http::app(&test_config(), crate::http::test_pool().await);
    let res = app
        .oneshot(
            Request::post("/api/auth/login/begin")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn password_requires_scoped_passkey_and_recovery_rotates_all_secrets() {
    let env = env().await;
    let mut c = Client::new(&env);
    let owner = Authenticator::new(1);
    c.setup(&owner).await;
    let password = "example password for testing";
    let next = "another test password only";
    let config =
        |assertion: Value| json!({"assertion":assertion,"password":password,"disable":false});
    let login = |pw: &str| json!({"name":"owner","password":pw});
    let path = "/api/auth/password";
    let wrong = c.login_body(&owner, 1).await;
    assert_eq!(
        c.post(path, config(wrong)).await.status,
        StatusCode::UNAUTHORIZED
    );
    let opts = c.post("/api/auth/password/begin", json!({})).await;
    let (cd, ad, sig) = owner.assert(&Client::challenge(&opts), 2);
    let set = c
        .post(path, config(login_json(&owner, &cd, &ad, &sig)))
        .await;
    assert_eq!(set.status, StatusCode::OK);
    assert_eq!(set.headers[header::CACHE_CONTROL], "no-store");
    let key = set.body["recoveryKey"].as_str().unwrap();
    let mut other = Client::new(&env);
    let signin = "/api/auth/password/login";
    assert_eq!(
        other.post(signin, login(password)).await.status,
        StatusCode::OK
    );
    let reset = json!({"key":key,"password":next});
    let mut recovery = Client::new(&env);
    let endpoint = "/api/auth/password/recover";
    let fresh = recovery.post(endpoint, reset.clone()).await;
    assert_eq!(fresh.status, StatusCode::OK);
    assert_ne!(fresh.body["recoveryKey"], key);
    assert!(recovery.cookie.is_none());
    for client in [&mut c, &mut other] {
        assert_eq!(
            client.get("/api/auth/me").await.status,
            StatusCode::UNAUTHORIZED
        );
    }
    assert_eq!(
        recovery.post(endpoint, reset).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        other.post(signin, login(password)).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(other.post(signin, login(next)).await.status, StatusCode::OK);
    assert_eq!(other.get("/api/auth/me").await.body["role"], "owner");
    let opts = other.post("/api/auth/password/begin", json!({})).await;
    let (cd, ad, sig) = owner.assert(&Client::challenge(&opts), 3);
    let disable = json!({"assertion":login_json(&owner,&cd,&ad,&sig),"password":"","disable":true});
    assert_eq!(other.post(path, disable).await.status, StatusCode::OK);
    assert_eq!(other.get(path).await.body["enabled"], false);
    assert_eq!(
        c.post(signin, login(next)).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(c.login(&owner, 4).await.status, StatusCode::OK);
}

#[tokio::test]
async fn sign_out_others_preserves_current_session() {
    let env = env().await;
    let mut owner = Client::new(&env);
    let a = Authenticator::new(1);
    owner.setup(&a).await;
    let mut other = Client::new(&env);
    assert_eq!(other.login(&a, 1).await.status, StatusCode::OK);
    assert_eq!(
        owner
            .post("/api/auth/logout/others", json!({}))
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(owner.get("/api/auth/me").await.status, StatusCode::OK);
    assert_eq!(
        other.get("/api/auth/me").await.status,
        StatusCode::UNAUTHORIZED
    );
}

impl Client {
    async fn change_key(&mut self, a: &Authenticator, count: u32, id: &str) -> Reply {
        let opts = self.post("/api/auth/keys/verify", json!({"id":id})).await;
        assert_eq!(opts.status, StatusCode::OK);
        let (cd, ad, sig) = a.assert(&Self::challenge(&opts), count);
        self.post(
            "/api/auth/keys/change",
            json!({"id":id,"name":"Backup","assertion":login_json(a,&cd,&ad,&sig)}),
        )
        .await
    }
}

#[tokio::test]
async fn manage_passkeys_and_preserve_a_working_credential() {
    let env = env().await;
    let mut c = Client::new(&env);
    let first = Authenticator::new(1);
    let second = Authenticator::new(2);
    c.setup(&first).await;
    let id = first.credential_id_b64();
    assert!(c
        .post("/api/auth/keys/verify", json!({"id":id}))
        .await
        .status
        .is_client_error());
    let opts = c.change_key(&first, 1, "").await;
    assert_eq!(opts.body["excludeCredentials"][0]["id"], id);
    let (cd, att) = second.register(&Client::challenge(&opts));
    let body = json!({"id":second.credential_id_b64(),"clientDataJSON":b64url(&cd),"attestationObject":b64url(&att)});
    assert_eq!(
        c.post("/api/auth/keys/finish", body.clone()).await.status,
        StatusCode::OK
    );
    assert!(c
        .post("/api/auth/keys/finish", body)
        .await
        .status
        .is_client_error());
    let mut other = Client::new(&env);
    assert_eq!(other.login(&second, 1).await.status, StatusCode::OK);
    let rename = json!({"id":second.credential_id_b64(),"name":"Travel key"});
    assert_eq!(
        c.post("/api/auth/keys/rename", rename).await.status,
        StatusCode::OK
    );
    let keys = c.get("/api/auth/account").await.body;
    assert_eq!(keys["keys"].as_array().unwrap().len(), 2);
    assert!(keys["keys"]
        .as_array()
        .unwrap()
        .iter()
        .any(|k| k["label"] == "Travel key"));
    assert!(c.change_key(&first, 2, &id).await.status.is_client_error());
    assert_eq!(c.change_key(&second, 2, &id).await.status, StatusCode::OK);
    assert_eq!(
        other.get("/api/auth/me").await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        other.login(&first, 3).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(other.login(&second, 3).await.status, StatusCode::OK);
}

#[tokio::test]
async fn profile_and_session_controls_are_account_scoped() {
    let env = env().await;
    let mut c = Client::new(&env);
    let a = Authenticator::new(1);
    c.setup(&a).await;
    let mut second = Client::new(&env);
    second.login(&a, 1).await;
    let mut stranger = Client::new(&env);
    stranger.cookie = Some(super::test_session(&env.state.pool, "Else", "viewer").await);
    let path = "/api/auth/account";
    assert_eq!(
        c.post(path, json!({"name":"  Olive  "})).await.status,
        StatusCode::OK
    );
    assert!(c
        .post(path, json!({"name":"   "}))
        .await
        .status
        .is_client_error());
    let info = c.get(path).await.body;
    assert_eq!(info["displayName"], "Olive");
    assert_eq!(info["name"], "Owner");
    assert_eq!(info["devices"].as_array().unwrap().len(), 2);
    assert_eq!(info["devices"][0]["current"], true);
    assert_eq!(info["devices"][1]["current"], false);
    let target = json!({"id":info["devices"][1]["id"]});
    let revoke = "/api/auth/devices/revoke";
    assert_eq!(
        stranger.post(revoke, target.clone()).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.post(revoke, json!({"id":info["devices"][0]["id"]}))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(c.post(revoke, target).await.status, StatusCode::OK);
    assert_eq!(
        second.get("/api/auth/me").await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(c.get("/api/auth/me").await.status, StatusCode::OK);
}

#[tokio::test]
async fn invite_tracking_is_owner_only_and_revocation_prevents_redemption() {
    let env = env().await;
    let mut owner = Client::new(&env);
    owner.setup(&Authenticator::new(1)).await;
    let mut editor = Client::new(&env);
    editor.cookie = Some(super::test_session(&env.state.pool, "Other", "editor").await);
    let path = "/api/auth/invites";
    let asked = json!({"role":"viewer","forWhom":"  Ana from the shop "});
    let invite = owner.post(path, asked).await;
    let token = invite.body["token"].as_str().unwrap();
    assert_eq!(editor.get(path).await.status, StatusCode::FORBIDDEN);
    let list = owner.get(path).await;
    assert!(!list.body.to_string().contains(token));
    let item = &list.body["invites"][0];
    assert_eq!(item["sender"], "Owner");
    assert_eq!(item["role"], "viewer");
    assert_eq!(item["forWhom"], "Ana from the shop");
    // Whoever holds the link does not read what the team calls them.
    let look = json!({ "token": token });
    let look = Client::new(&env).post("/api/auth/invite/look", look).await;
    assert_eq!(look.status, StatusCode::OK);
    assert!(!look.body.to_string().contains("Ana"));
    let long = json!({"role":"viewer","forWhom":"a".repeat(65)});
    let long = owner.post(path, long).await;
    assert_eq!(long.status, StatusCode::UNPROCESSABLE_ENTITY);
    // Nothing written is an invitation without a name.
    let plain = owner
        .post(path, json!({"role":"viewer","forWhom":" "}))
        .await;
    assert_eq!(plain.status, StatusCode::OK);
    let list = owner.get(path).await;
    let names = list.body["invites"].as_array().unwrap();
    assert!(names.iter().any(|one| one["forWhom"].is_null()));
    assert!(item["usedAt"].is_null());
    let url = format!("{path}/{}", item["id"].as_str().unwrap());
    assert_eq!(
        editor.call(Method::DELETE, &url, None).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        owner.call(Method::DELETE, &url, None).await.status,
        StatusCode::OK
    );
    let mut guest = Client::new(&env);
    let rejected = guest
        .post(
            "/api/auth/invite/begin",
            json!({"token":token,"name":"Guest"}),
        )
        .await;
    assert!(rejected.status.is_client_error());
    let left = owner.get(path).await.body["invites"].clone();
    let left = left.as_array().unwrap();
    assert!(left.len() == 1 && left[0]["forWhom"].is_null());
}
