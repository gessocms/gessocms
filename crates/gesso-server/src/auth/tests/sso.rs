//! Sign-in with an identity provider, one that behaves and one that does not.

use super::browser::{member, Browser};
use super::idp::{Idp, Key, Token, CLIENT};
use super::*;
use crate::auth::session;
use crate::secretbox::hmac_sha256;

pub(super) const MAIL: &str = "owner@example.test";

pub(super) struct Scene {
    pub(super) env: Env,
    pub(super) idp: Idp,
    pub(super) owner: Browser,
    pub(super) password: String,
}

fn local() -> crate::config::Config {
    let mut config = test_config();
    config.allow_local_sso = true;
    config.secret = Some(crate::config::Secret::new(test_secret()));
    config
}

/// An owner who has set up the provider.
pub(super) async fn scene(rules: Value) -> Scene {
    let env = env_with(local()).await;
    let idp = Idp::start().await;
    let password = test_secret();
    let mut owner = Browser::new(&env, "10.0.0.1");
    owner.set_up(MAIL, &password).await;
    let mut scene = Scene {
        env,
        idp,
        owner,
        password,
    };
    let saved = scene.save(rules).await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
    scene
}

pub(super) fn person(sub: &str, email: &str) -> Value {
    json!({ "sub": sub, "email": email, "email_verified": true, "name": sub })
}

pub(super) fn went_to(reply: &Reply) -> &str {
    assert_eq!(reply.status, StatusCode::SEE_OTHER);
    reply.headers[header::LOCATION].to_str().unwrap()
}

pub(super) const IN: &str = "/editor/";

impl Scene {
    fn settings(&self, rules: Value) -> Value {
        json!({ "label": "Test ID", "issuer": self.idp.issuer(), "clientId": CLIENT,
            "clientSecret": self.idp.world().secret, "rules": rules })
    }

    pub(super) async fn save(&mut self, rules: Value) -> Reply {
        let body = self.settings(rules);
        self.owner.put("/api/auth/sso", body).await
    }

    pub(super) fn browser(&self) -> Browser {
        Browser::new(&self.env, "10.0.0.2")
    }

    /// Leave for the provider; returns its address.
    pub(super) async fn leave(&self, browser: &mut Browser, body: Value) -> String {
        let begun = browser.post("/api/auth/sso/begin", body).await;
        assert_eq!(begun.status, StatusCode::OK, "{:?}", begun.body);
        begun.body["url"].as_str().unwrap().to_owned()
    }

    pub(super) async fn round(&self, browser: &mut Browser, body: Value, who: Value) -> String {
        let url = self.leave(browser, body).await;
        let back = self.idp.authorize(&url, who);
        went_to(&browser.get(&back).await).to_owned()
    }

    /// Sign in with the provider in a new browser.
    pub(super) async fn sign_in(&self, who: Value) -> (Browser, String) {
        let mut browser = self.browser();
        let place = self.round(&mut browser, json!({}), who).await;
        (browser, place)
    }

    /// The owner connects their own account.
    pub(super) async fn connect_owner(&mut self) {
        let proof = json!({ "currentPassword": self.password });
        let begun = self.owner.post("/api/auth/sso/connect", proof).await;
        assert_eq!(begun.status, StatusCode::OK, "{:?}", begun.body);
        let url = begun.body["url"].as_str().unwrap();
        let back = self.idp.authorize(url, person("boss", MAIL));
        let place = self.owner.get(&back).await;
        assert_eq!(went_to(&place), "/editor/?sso=connected");
    }

    pub(super) async fn require(&mut self, exempt: &[&str]) -> Reply {
        let body = json!({ "required": true, "exempt": exempt });
        self.owner.put("/api/auth/sso/required", body).await
    }

    pub(super) async fn owner_id(&mut self) -> String {
        let me = self.owner.get("/api/auth/me").await;
        me.body["id"].as_str().unwrap().to_owned()
    }

    pub(super) async fn last_reason(&self) -> String {
        sqlx::query_scalar(
            "SELECT detail FROM audit_log WHERE event = 'sso_failed' ORDER BY id DESC",
        )
        .fetch_one(&self.env.state.pool)
        .await
        .unwrap()
    }

    pub(super) async fn role(&self, sub: &str) -> Option<String> {
        sqlx::query_scalar(
            "SELECT role FROM users JOIN sso_identities ON user_id = id WHERE subject = ?",
        )
        .bind(sub)
        .fetch_optional(&self.env.state.pool)
        .await
        .unwrap()
    }
}

#[tokio::test]
async fn an_owner_connects_and_signs_in_with_the_provider() {
    let mut s = scene(json!({})).await;
    let status = s.browser().get("/api/auth/status").await.body;
    assert_eq!(
        status["sso"],
        json!({ "label": "Test ID", "required": false })
    );

    // Being signed in is not enough to connect an account.
    for proof in [json!({}), json!({ "currentPassword": test_secret() })] {
        let refused = s.owner.post("/api/auth/sso/connect", proof).await;
        assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    }
    s.connect_owner().await;
    assert!(s.owner.is_in().await, "connecting keeps the session");
    let mine = s.owner.get("/api/auth/sso/mine").await.body;
    assert_eq!(mine["connected"], true);
    assert_eq!(mine["email"], MAIL);

    let (mut other, place) = s.sign_in(person("boss", MAIL)).await;
    assert_eq!(place, IN);
    assert_eq!(other.get("/api/auth/me").await.body["role"], "owner");
    let devices = other.get("/api/auth/account").await.body["devices"].clone();
    assert_eq!(devices[0]["method"], "sso");
    // Whoever has another address by now is still the same person.
    let (_, place) = s.sign_in(person("boss", "new@example.test")).await;
    assert_eq!(place, IN);
}

#[tokio::test]
async fn the_secret_is_sealed_and_never_shown() {
    let mut s = scene(json!({})).await;
    let secret = s.idp.world().secret.clone().unwrap();
    let shown = s.owner.get("/api/auth/sso").await.body;
    assert_eq!(shown["provider"]["hasSecret"], true);
    assert!(!shown.to_string().contains(&secret));
    let stored = gesso_db::sso::get(&s.env.state.pool)
        .await
        .unwrap()
        .unwrap();
    let bytes = stored.ciphertext.clone().unwrap();
    assert!(!bytes.windows(8).any(|w| secret.as_bytes().starts_with(w)));
    assert!(!format!("{stored:?}").contains(&secret));

    // Left out it stays, but not for another client or provider.
    let mut body = s.settings(json!({}));
    body.as_object_mut().unwrap().remove("clientSecret");
    assert_eq!(
        s.owner.put("/api/auth/sso", body.clone()).await.status,
        StatusCode::OK
    );
    s.connect_owner().await;
    body["clientId"] = json!("somebody-else");
    let refused = s.owner.put("/api/auth/sso", body.clone()).await;
    assert_eq!(refused.body["field"], "clientSecret");
    let other = Idp::start().await;
    body["clientId"] = json!(CLIENT);
    body["issuer"] = json!(other.issuer());
    let refused = s.owner.put("/api/auth/sso", body).await;
    assert_eq!(refused.body["field"], "clientSecret");
}

#[tokio::test]
async fn a_client_without_a_secret_works_too() {
    let s = scene(json!({})).await;
    let mut s = Scene { idp: s.idp, ..s };
    s.idp.world().secret = None;
    let mut body = s.settings(json!({}));
    body["clientSecret"] = json!("");
    assert_eq!(
        s.owner.put("/api/auth/sso", body).await.status,
        StatusCode::OK
    );
    s.connect_owner().await;
    assert_eq!(s.sign_in(person("boss", MAIL)).await.1, IN);
}

/// One way to get a token wrong, and the check that has to notice.
type Bad = (&'static str, fn(&mut Token), &'static str);

#[tokio::test]
async fn a_token_that_is_not_the_answer_signs_nobody_in() {
    let mut s = scene(json!({})).await;
    s.connect_owner().await;
    let now = gesso_db::now_ms() / 1000;
    let bad: &[Bad] = &[
        (
            "another issuer",
            |t| t.claims["iss"] = json!("https://evil.test"),
            "token from another issuer",
        ),
        (
            "no issuer",
            |t| t.claims["iss"] = Value::Null,
            "token from another issuer",
        ),
        (
            "another audience",
            |t| t.claims["aud"] = json!("other"),
            "token for another application",
        ),
        (
            "no audience",
            |t| t.claims["aud"] = json!([]),
            "token for another application",
        ),
        (
            "several audiences",
            |t| t.claims["aud"] = json!([CLIENT, "other"]),
            "token for another application",
        ),
        (
            "another party",
            |t| t.claims["azp"] = json!("other"),
            "token for another application",
        ),
        (
            "another nonce",
            |t| t.claims["nonce"] = json!("x"),
            "token of another sign-in",
        ),
        (
            "no nonce",
            |t| {
                t.claims.as_object_mut().unwrap().remove("nonce");
            },
            "token of another sign-in",
        ),
        (
            "expired",
            |t| t.claims["exp"] = json!(t.claims["iat"].as_i64().unwrap() - 61),
            "token expired, or the clocks differ",
        ),
        (
            "no end",
            |t| {
                t.claims.as_object_mut().unwrap().remove("exp");
            },
            "token expired, or the clocks differ",
        ),
        (
            "old",
            |t| t.claims["iat"] = json!(t.claims["iat"].as_i64().unwrap() - 700),
            "token expired, or the clocks differ",
        ),
        (
            "from the future",
            |t| t.claims["iat"] = json!(t.claims["iat"].as_i64().unwrap() + 120),
            "token expired, or the clocks differ",
        ),
        (
            "not valid yet",
            |t| t.claims["nbf"] = json!(t.claims["iat"].as_i64().unwrap() + 120),
            "token expired, or the clocks differ",
        ),
        (
            "nobody",
            |t| t.claims["sub"] = json!(""),
            "token without a subject",
        ),
        (
            "an unknown key",
            |t| t.header["kid"] = json!("two"),
            "token signed with an unknown key",
        ),
        (
            "an unknown extension",
            |t| t.header["crit"] = json!(["exp"]),
            "token not readable",
        ),
        (
            "another algorithm",
            |t| t.header["alg"] = json!("ES384"),
            "token signed with an unknown key",
        ),
        (
            "no algorithm",
            |t| t.header["alg"] = json!("none"),
            "token algorithm not allowed",
        ),
        (
            "no algorithm, in capitals",
            |t| t.header["alg"] = json!("None"),
            "token algorithm not allowed",
        ),
    ];
    for (what, twist, reason) in bad {
        s.idp.world().twist = Some(Box::new(twist));
        let (mut browser, place) = s.sign_in(person("boss", MAIL)).await;
        assert_eq!(place, "/editor/?sso=failed", "{what}");
        assert!(!browser.is_in().await, "{what}");
        assert_eq!(s.last_reason().await, *reason, "{what}");
    }
    // Close to the limits is fine, and so are more audiences with a party.
    let fine: &[fn(&mut Token)] = &[
        |t| t.claims["exp"] = json!(t.claims["iat"].as_i64().unwrap() - 30),
        |t| t.claims["iat"] = json!(t.claims["iat"].as_i64().unwrap() + 30),
        |t| {
            t.claims["aud"] = json!([CLIENT, "other"]);
            t.claims["azp"] = json!(CLIENT);
        },
        |t| {
            t.header.as_object_mut().unwrap().remove("kid");
        },
    ];
    for (n, twist) in fine.iter().enumerate() {
        s.idp.world().twist = Some(Box::new(twist));
        assert_eq!(s.sign_in(person("boss", MAIL)).await.1, IN, "{n}");
    }
    assert!(
        gesso_db::now_ms() / 1000 - now < 30,
        "slow enough to blur the limits"
    );
}

#[tokio::test]
async fn a_token_without_the_right_signature_signs_nobody_in() {
    let mut s = scene(json!({})).await;
    s.connect_owner().await;
    let refused = async |s: &Scene, reason: &str| {
        let (mut browser, place) = s.sign_in(person("boss", MAIL)).await;
        assert_eq!(place, "/editor/?sso=failed", "{reason}");
        assert!(!browser.is_in().await);
        assert_eq!(s.last_reason().await, reason);
    };
    // `alg: none` with nothing behind the last dot.
    s.idp.world().twist = Some(Box::new(|t| t.header = json!({ "alg": "none" })));
    s.idp.world().forge = Some(Box::new(|_| vec![]));
    refused(&s, "token algorithm not allowed").await;
    // Signed with something everybody knows, in the hope it is taken for a
    // shared secret.
    let secret = s.idp.world().secret.clone().unwrap();
    s.idp.world().twist = Some(Box::new(|t| t.header["alg"] = json!("HS256")));
    s.idp.world().forge = Some(Box::new(move |text| {
        hmac_sha256(secret.as_bytes(), text.as_bytes()).to_vec()
    }));
    refused(&s, "token algorithm not allowed").await;
    s.idp.world().twist = None;
    s.idp.world().forge = Some(Box::new(|_| vec![]));
    refused(&s, "token signature wrong").await;
    s.idp.world().forge = Some(Box::new(|_| vec![7; 64]));
    refused(&s, "token signature wrong").await;
    s.idp.world().forge = None;
    // Changed after it was signed.
    s.idp.world().spoil = Some(|token| {
        let mut parts: Vec<String> = token.split('.').map(str::to_owned).collect();
        let claims = String::from_utf8(b64url_decode(&parts[1]).unwrap()).unwrap();
        parts[1] = b64url(
            claims
                .replace("\"name\":\"boss\"", "\"name\":\"evil\"")
                .as_bytes(),
        );
        parts.join(".")
    });
    refused(&s, "token signature wrong").await;
    for spoil in [
        (|_| String::new()) as fn(String) -> String,
        |t| t.replace('.', ""),
        |t| format!("{t}.{t}"),
        |t| format!("!{t}"),
    ] {
        s.idp.world().spoil = Some(spoil);
        refused(&s, "token not readable").await;
    }
}

#[tokio::test]
async fn a_new_key_works_at_once_and_a_withdrawn_one_never_again() {
    let mut s = scene(json!({})).await;
    s.connect_owner().await;
    assert_eq!(s.sign_in(person("boss", MAIL)).await.1, IN);
    s.idp.world().keys.insert(0, Key::ed("two"));
    assert_eq!(s.sign_in(person("boss", MAIL)).await.1, IN);
    // The first key is gone. Somebody who has it still signs with it.
    let old = s.idp.world().keys.remove(1);
    s.idp.world().twist = Some(Box::new(|t| {
        t.header = json!({ "alg": "ES256", "kid": "one" })
    }));
    let stolen = std::sync::Mutex::new(old);
    s.idp.world().forge = Some(Box::new(move |text| {
        stolen.lock().unwrap().sign(text.as_bytes())
    }));
    assert_eq!(
        s.sign_in(person("boss", MAIL)).await.1,
        "/editor/?sso=failed"
    );
    assert_eq!(s.last_reason().await, "token signed with an unknown key");
    // The same with the name of the new key.
    s.idp.world().keys = vec![Key::es("two")];
    s.idp.world().twist = Some(Box::new(|t| {
        t.header = json!({ "alg": "ES256", "kid": "two" })
    }));
    assert_eq!(
        s.sign_in(person("boss", MAIL)).await.1,
        "/editor/?sso=failed"
    );
    assert_eq!(s.last_reason().await, "token signature wrong");
}

#[tokio::test]
async fn an_answer_counts_once_and_only_where_the_question_came_from() {
    let mut s = scene(json!({})).await;
    s.connect_owner().await;
    let mut a = s.browser();
    let url = s.leave(&mut a, json!({})).await;
    let back = s.idp.authorize(&url, person("boss", MAIL));
    let redeemed = s.idp.world().redeemed.len();

    // Somebody else opens the link: with no cookie, or with their own.
    let mut victim = Browser::new(&s.env, "10.0.0.3");
    assert_eq!(went_to(&victim.get(&back).await), "/editor/?sso=again");
    s.leave(&mut victim, json!({})).await;
    assert_eq!(went_to(&victim.get(&back).await), "/editor/?sso=again");
    assert!(!victim.is_in().await);
    assert_eq!(
        s.idp.world().redeemed.len(),
        redeemed,
        "the code went nowhere"
    );

    // It is still good where it belongs, once.
    let cookies = a.cookies.clone();
    assert_eq!(went_to(&a.get(&back).await), IN);
    a.cookies = cookies;
    assert_eq!(went_to(&a.get(&back).await), "/editor/?sso=again");
    assert!(!a.is_in().await);

    // An old code with a new question.
    let url = s.leave(&mut a, json!({})).await;
    let next = s.idp.authorize(&url, person("boss", MAIL));
    let mixed = next.replace(code_of(&next), code_of(&back));
    assert_eq!(went_to(&a.get(&mixed).await), "/editor/?sso=failed");
    assert_eq!(s.last_reason().await, "provider refused the code");

    // Two of a kind, and nothing at all.
    let url = s.leave(&mut a, json!({})).await;
    let back = s.idp.authorize(&url, person("boss", MAIL));
    for odd in [format!("{back}&state=x"), "/api/auth/sso/callback".into()] {
        assert_eq!(went_to(&a.get(&odd).await), "/editor/?sso=again");
    }
    // Too late.
    sqlx::query("UPDATE sso_attempts SET expires_at = 1")
        .execute(&s.env.state.pool)
        .await
        .unwrap();
    assert_eq!(went_to(&a.get(&back).await), "/editor/?sso=again");
}

fn code_of(back: &str) -> &str {
    let from = back.find("code=").unwrap() + 5;
    &back[from..from + back[from..].find('&').unwrap()]
}

#[tokio::test]
async fn a_code_of_another_sign_in_is_refused_by_the_provider_and_by_us() {
    // Somebody puts their own code into the answer of another browser. The
    // verifier does not fit it, and if the provider does not look, the nonce
    // does not either.
    let mut s = scene(json!({})).await;
    s.connect_owner().await;
    let (mut a, mut b) = (s.browser(), s.browser());
    let mine = s.leave(&mut a, json!({})).await;
    let theirs = s.leave(&mut b, json!({})).await;
    let mine = s.idp.authorize(&mine, person("boss", MAIL));
    let theirs = s.idp.authorize(&theirs, person("boss", MAIL));
    let mixed = mine.replace(code_of(&mine), code_of(&theirs));
    assert_eq!(went_to(&a.get(&mixed).await), "/editor/?sso=failed");
    assert_eq!(s.last_reason().await, "provider refused the code");
    // The nonce of the other sign-in, from a provider that does not check.
    s.idp.world().twist = Some(Box::new(|t| {
        t.claims["nonce"] = json!("of-another-sign-in")
    }));
    assert_eq!(
        s.sign_in(person("boss", MAIL)).await.1,
        "/editor/?sso=failed"
    );
    assert_eq!(s.last_reason().await, "token of another sign-in");
}

#[tokio::test]
async fn an_answer_from_another_provider_gives_the_code_to_nobody() {
    let mut s = scene(json!({})).await;
    s.connect_owner().await;
    let redeemed = s.idp.world().redeemed.len();
    for (change, reason) in [
        (
            Some("https%3A%2F%2Fevil.test"),
            "answer from another issuer",
        ),
        (None, "answer without its issuer"),
    ] {
        let mut a = s.browser();
        let url = s.leave(&mut a, json!({})).await;
        let back = s.idp.authorize(&url, person("boss", MAIL));
        let start = back.find("&iss=").unwrap();
        let end = back.find("&session_state").unwrap();
        let iss = change.map_or(String::new(), |iss| format!("&iss={iss}"));
        let mixed = format!("{}{iss}{}", &back[..start], &back[end..]);
        assert_eq!(went_to(&a.get(&mixed).await), "/editor/?sso=failed");
        assert_eq!(s.last_reason().await, reason);
        assert_eq!(
            went_to(&a.get(&back).await),
            "/editor/?sso=again",
            "used up"
        );
    }
    assert_eq!(s.idp.world().redeemed.len(), redeemed);

    // The provider was changed while somebody was away.
    let mut a = s.browser();
    let url = s.leave(&mut a, json!({})).await;
    let back = s.idp.authorize(&url, person("boss", MAIL));
    assert_eq!(s.save(json!({})).await.status, StatusCode::OK);
    assert_eq!(went_to(&a.get(&back).await), "/editor/?sso=again");
    assert_eq!(s.last_reason().await, "settings changed meanwhile");
}

#[tokio::test]
async fn saying_no_and_being_down_have_their_own_words() {
    let mut s = scene(json!({})).await;
    s.connect_owner().await;
    let mut a = s.browser();
    let url = s.leave(&mut a, json!({})).await;
    let back = s.idp.authorize(&url, person("boss", MAIL));
    let no = back.replace("code=", "error=access_denied&error_description=%3Cb%3E&x=");
    assert_eq!(went_to(&a.get(&no).await), "/editor/?sso=canceled");
    let url = s.leave(&mut a, json!({})).await;
    let back = s.idp.authorize(&url, person("boss", MAIL));
    s.idp.world().down = true;
    assert_eq!(went_to(&a.get(&back).await), "/editor/?sso=failed");
    // Its trouble does not lock the owner out of the other way in.
    for _ in 0..12 {
        let url = s.leave(&mut a, json!({})).await;
        let back = s.idp.authorize(&url, person("boss", MAIL));
        a.get(&back).await;
    }
    assert_eq!(a.sign_in(MAIL, &s.password).await.status, StatusCode::OK);
    // A description that is a day old is read again, or used as it is.
    sqlx::query("UPDATE sso SET checked_at = 1")
        .execute(&s.env.state.pool)
        .await
        .unwrap();
    s.leave(&mut a, json!({})).await;
}

#[tokio::test]
async fn a_provider_nobody_could_ask_is_not_blamed() {
    use crate::ai::{egress::Feature, names::waits};
    let mut s = scene(json!({})).await;
    s.connect_owner().await;
    let mut a = s.browser();
    let url = s.leave(&mut a, json!({})).await;
    let back = s.idp.authorize(&url, person("boss", MAIL));
    let pool = &s.env.state.pool;
    let change = "UPDATE sso SET metadata = json_set(metadata, '$.token_endpoint', ?)";
    sqlx::query(change)
        .bind("https://token.signin.waits.test/")
        .execute(pool)
        .await
        .unwrap();
    waits::fill(Feature::SignIn, None, "signin", 4).await;
    assert_eq!(went_to(&a.get(&back).await), "/editor/?sso=busy");
    let logged = s.last_reason().await;
    assert!(logged.contains("not asked"), "{logged}");
    // Nor is the time noted at which it would have been read again.
    let change = "UPDATE sso SET checked_at = 1,
         issuer = 'https://id.signin.waits.test',
         metadata = json_set(metadata, '$.issuer', 'https://id.signin.waits.test')";
    sqlx::query(change).execute(pool).await.unwrap();
    s.leave(&mut a, json!({})).await;
    let checked = sqlx::query_scalar::<_, i64>("SELECT checked_at FROM sso");
    assert_eq!(checked.fetch_one(pool).await.unwrap(), 1);
}

#[tokio::test]
async fn settings_are_for_owners_and_checked_before_they_are_stored() {
    let mut s = scene(json!({})).await;
    let password = s.password.clone();
    let (mut ed, _) = member(&s.env, &mut s.owner, "editor", "Ed", &password).await;
    let body = s.settings(json!({}));
    for (method, uri) in [
        (Method::GET, "/api/auth/sso"),
        (Method::PUT, "/api/auth/sso"),
        (Method::DELETE, "/api/auth/sso"),
        (Method::PUT, "/api/auth/sso/required"),
    ] {
        let sent = (method != Method::GET).then(|| body.clone());
        let refused = ed.call(method.clone(), uri, sent.clone()).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{method} {uri}");
        let refused = s.browser().call(method, uri, sent).await;
        assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
    }
    for (field, value) in [
        ("label", json!(" ")),
        ("clientId", json!("")),
        ("issuer", json!("http://127.0.0.1:1")),
        ("issuer", json!("ftp://id.test")),
        ("issuer", json!(format!("{}/deeper", s.idp.issuer()))),
    ] {
        let mut wrong = body.clone();
        wrong[field] = value;
        let refused = s.owner.put("/api/auth/sso", wrong).await;
        assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(refused.body["field"], field, "{:?}", refused.body);
    }
    s.idp.world().about = json!({ "issuer": "https://evil.test" });
    assert_eq!(s.save(json!({})).await.body["field"], "issuer");
    s.idp.world().about = json!({});
    assert_eq!(
        s.save(json!({ "domains": ["x"] })).await.body["field"],
        "domains"
    );

    // Without the flag, nothing on this computer is asked.
    let env = env_with(test_config()).await;
    let mut owner = Browser::new(&env, "10.0.0.1");
    owner.set_up(MAIL, &password).await;
    let refused = owner.put("/api/auth/sso", body).await;
    assert_eq!(refused.body["field"], "issuer");
    let gone = s.owner.call(Method::DELETE, "/api/auth/sso", None).await;
    assert_eq!(gone.body["provider"], Value::Null);
    let begun = s.browser().post("/api/auth/sso/begin", json!({})).await;
    assert_eq!(begun.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn strangers_stay_out_and_accounts_are_not_taken_over_by_address() {
    let mut s = scene(json!({})).await;
    let password = s.password.clone();
    let (_, place) = s.sign_in(person("eve", "eve@example.test")).await;
    assert_eq!(place, "/editor/?sso=no-account");
    let (mut ed, _) = member(&s.env, &mut s.owner, "editor", "Ed", &password).await;
    let (_, place) = s.sign_in(person("eve", "ed@example.test")).await;
    assert_eq!(place, "/editor/?sso=known-address");

    // Allowed, it needs an address the provider has checked, and is never
    // for an owner.
    assert_eq!(
        s.save(json!({ "matchEmail": true })).await.status,
        StatusCode::OK
    );
    let (_, place) = s.sign_in(person("eve", MAIL)).await;
    assert_eq!(place, "/editor/?sso=known-address");
    let mut unchecked = person("eve", "ed@example.test");
    unchecked["email_verified"] = json!(false);
    assert_eq!(s.sign_in(unchecked).await.1, "/editor/?sso=unconfirmed");
    assert_eq!(
        s.last_reason().await,
        "address not confirmed by the provider"
    );
    assert_eq!(s.sign_in(person("ed", "ed@example.test")).await.1, IN);
    assert_eq!(s.role("ed").await.as_deref(), Some("editor"));
    // From now on somebody else with that address is somebody else.
    let (_, place) = s.sign_in(person("eve", "ed@example.test")).await;
    assert_eq!(place, "/editor/?sso=known-address");
    // And nobody connects as a person who has an account.
    let begun = s
        .owner
        .post(
            "/api/auth/sso/connect",
            json!({ "currentPassword": password }),
        )
        .await;
    let back = s.idp.authorize(
        begun.body["url"].as_str().unwrap(),
        person("ed", "ed@example.test"),
    );
    assert_eq!(went_to(&s.owner.get(&back).await), "/editor/?sso=taken");

    let gone = ed.post("/api/auth/sso/disconnect", json!({})).await;
    assert_eq!(gone.status, StatusCode::OK);
    assert_eq!(s.role("ed").await, None);
}

#[tokio::test]
async fn newcomers_get_an_account_when_an_owner_wants_that() {
    let rules =
        json!({ "create": true, "newcomerRole": "contributor", "domains": ["example.test"] });
    let s = scene(rules).await;
    let (mut ann, place) = s.sign_in(person("Owner", "ann@example.test")).await;
    assert_eq!(place, IN);
    let me = ann.get("/api/auth/me").await.body;
    assert_eq!(
        (&me["role"], &me["name"]),
        (&json!("contributor"), &json!("Owner 2"))
    );
    let account = ann.get("/api/auth/account").await.body;
    assert_eq!(account["email"], "ann@example.test");
    // The only way in cannot be cut.
    let kept = ann.post("/api/auth/sso/disconnect", json!({})).await;
    assert_eq!(kept.status, StatusCode::CONFLICT);
    let (_, place) = s.sign_in(person("x", "x@other.test")).await;
    assert_eq!(place, "/editor/?sso=no-account");
    let log = events(&s.env.state).await;
    assert!(log.contains(&"user_joined".into()) && log.contains(&"sso_login".into()));
    assert!(
        !log.contains(&"login_new_browser".into()),
        "the first sign-in"
    );
}

#[tokio::test]
async fn an_invitation_is_accepted_with_the_provider() {
    let mut s = scene(json!({})).await;
    let made = s
        .owner
        .post("/api/auth/invites", json!({ "role": "editor" }))
        .await;
    let token = made.body["token"].clone();
    let mut ann = s.browser();
    // It stays good when nothing came of it.
    let taken = s
        .round(&mut ann, json!({ "invite": token }), person("ann", MAIL))
        .await;
    assert_eq!(taken, "/editor/?sso=known-address");
    let who = person("ann", "ann@example.test");
    let place = s
        .round(&mut ann, json!({ "invite": token }), who.clone())
        .await;
    assert_eq!(place, IN);
    assert_eq!(s.role("ann").await.as_deref(), Some("editor"));
    let mut bo = s.browser();
    let late = s
        .round(
            &mut bo,
            json!({ "invite": token }),
            person("bo", "bo@example.test"),
        )
        .await;
    assert_eq!(late, "/editor/?sso=invite");
    assert_eq!(s.role("bo").await, None);
    // Somebody who has an account signs in, and leaves the invitation alone.
    let made = s
        .owner
        .post("/api/auth/invites", json!({ "role": "owner" }))
        .await;
    let token = made.body["token"].clone();
    let place = s.round(&mut bo, json!({ "invite": token }), who).await;
    assert_eq!(place, IN);
    assert_eq!(s.role("ann").await.as_deref(), Some("editor"));
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM invites WHERE used_at IS NULL")
        .fetch_one(&s.env.state.pool)
        .await
        .unwrap();
    assert_eq!(left, 1);
}

#[tokio::test]
async fn a_reset_link_connects_an_account() {
    let mut s = scene(json!({})).await;
    let password = s.password.clone();
    let (mut ed, id) = member(&s.env, &mut s.owner, "editor", "Ed", &password).await;
    let link = async |s: &mut Scene, remove: bool| {
        let uri = format!("/api/auth/users/{id}/reset");
        let made = s
            .owner
            .post(&uri, json!({ "removeTwoFactor": remove }))
            .await;
        made.body["token"].clone()
    };
    let reset = link(&mut s, false).await;
    let mut b = s.browser();
    let place = s
        .round(&mut b, json!({ "reset": reset }), person("ed", "x@y.test"))
        .await;
    assert_eq!(place, IN);
    assert_eq!(b.get("/api/auth/me").await.body["name"], "Ed");
    assert!(!ed.is_in().await, "a reset signs out everywhere");
    // Whoever knows the old password is out as well.
    let old = ed.sign_in("ed@example.test", &password).await;
    assert_eq!(old.status, StatusCode::UNAUTHORIZED);
    let mine = b.get("/api/auth/sso/mine").await.body;
    assert_eq!(mine["password"], false);
    let place = s
        .round(&mut b, json!({ "reset": reset }), person("ed", "x@y.test"))
        .await;
    assert_eq!(place, "/editor/?sso=reset", "used up");

    // The authenticator app is not a thing the link gets around quietly.
    sqlx::query("INSERT INTO two_factor (user_id, nonce, ciphertext, enabled_at, created_at) VALUES (?, zeroblob(12), zeroblob(48), 1, 1)")
        .bind(&id)
        .execute(&s.env.state.pool)
        .await
        .unwrap();
    let reset = link(&mut s, false).await;
    let place = s
        .round(&mut b, json!({ "reset": reset }), person("ed2", "x@y.test"))
        .await;
    assert_eq!(place, "/editor/?sso=reset-app");
    let reset = link(&mut s, true).await;
    let place = s
        .round(&mut b, json!({ "reset": reset }), person("ed2", "x@y.test"))
        .await;
    assert_eq!(place, IN);
    assert_eq!(
        s.role("ed").await,
        None,
        "the new person replaces the old one"
    );
}

#[tokio::test]
async fn the_role_follows_the_groups() {
    let rules = json!({ "create": true, "groups": [
        { "group": "staff", "role": "editor" }, { "group": "readers", "role": "viewer" },
        { "group": "bosses", "role": "owner" },
    ]});
    let mut s = scene(rules).await;
    let who = |groups: Value| {
        let mut who = person("ann", "ann@example.test");
        who["groups"] = groups;
        who
    };
    assert_eq!(
        s.sign_in(who(json!(["other"]))).await.1,
        "/editor/?sso=no-group"
    );
    let (mut ann, place) = s.sign_in(who(json!(["staff"]))).await;
    assert_eq!(place, IN);
    assert_eq!(s.role("ann").await.as_deref(), Some("editor"));
    s.sign_in(who(json!(["readers", "bosses"]))).await;
    assert_eq!(s.role("ann").await.as_deref(), Some("owner"));
    s.sign_in(who(json!(["readers"]))).await;
    assert_eq!(s.role("ann").await.as_deref(), Some("viewer"));
    // Out of all of them: no way in, and what was open ends, whatever it was
    // opened with. The role does not stay behind for another way in.
    s.sign_in(who(json!(["bosses"]))).await;
    sqlx::query("UPDATE sessions SET method = 'password'")
        .execute(&s.env.state.pool)
        .await
        .unwrap();
    assert!(ann.is_in().await);
    assert_eq!(s.sign_in(who(json!([]))).await.1, "/editor/?sso=no-group");
    assert!(!ann.is_in().await);
    assert_eq!(s.role("ann").await.as_deref(), Some("viewer"));

    // Too many groups for the token is not the same as none.
    s.sign_in(who(json!(["staff"]))).await;
    let mut many = who(json!([]));
    many["_claim_names"] = json!({ "groups": "src1" });
    assert_eq!(s.sign_in(many).await.1, "/editor/?sso=failed");
    assert_eq!(s.last_reason().await, "too many groups for the token");
    // Some tell the groups at another address.
    s.idp.world().profile = json!({ "groups": ["readers"] });
    let mut thin = who(json!([]));
    thin.as_object_mut().unwrap().remove("groups");
    assert_eq!(s.sign_in(thin.clone()).await.1, IN);
    assert_eq!(s.role("ann").await.as_deref(), Some("viewer"));
    s.idp.world().profile = json!({ "sub": "somebody-else", "groups": ["bosses"] });
    assert_eq!(s.sign_in(thin).await.1, "/editor/?sso=failed");

    s.idp.world().profile = json!({});

    // The last owner stays one, whatever the groups say.
    s.connect_owner().await;
    let mut boss = person("boss", MAIL);
    boss["groups"] = json!(["readers"]);
    assert_eq!(s.sign_in(boss).await.1, IN);
    assert_eq!(s.role("boss").await.as_deref(), Some("owner"));
    // Somebody whose role was given by hand keeps it.
    let password = s.password.clone();
    let made = s
        .owner
        .post("/api/auth/invites", json!({ "role": "reviewer" }))
        .await;
    let mut cy = s.browser();
    let mut cy_is = person("cy", "cy@example.test");
    cy_is["groups"] = json!([]);
    let body = json!({ "invite": made.body["token"] });
    assert_eq!(s.round(&mut cy, body, cy_is.clone()).await, IN);
    assert_eq!(s.sign_in(cy_is).await.1, IN);
    assert_eq!(s.role("cy").await.as_deref(), Some("reviewer"));
    assert!(s.owner.sign_in(MAIL, &password).await.status == StatusCode::OK);
}

#[tokio::test]
async fn losing_every_group_does_not_make_somebody_a_newcomer() {
    let rules = json!({ "create": true, "newcomerRole": "viewer", "groups": [
        { "group": "staff", "role": "editor" },
    ]});
    let mut s = scene(rules.clone()).await;
    let who = |sub: &str, groups: Value| {
        let mut who = person(sub, &format!("{sub}@example.test"));
        who["groups"] = groups;
        who
    };
    // This is what an owner chose for people who were never in one.
    assert_eq!(s.sign_in(who("bo", json!([]))).await.1, IN);
    assert_eq!(s.role("bo").await.as_deref(), Some("viewer"));
    let (mut ann, _) = s.sign_in(who("ann", json!(["staff"]))).await;
    let gone = s.sign_in(who("ann", json!([]))).await.1;
    assert_eq!(gone, "/editor/?sso=no-group");
    assert!(!ann.is_in().await);
    // Back in one, everything is as before.
    let (mut ann, place) = s.sign_in(who("ann", json!(["staff"]))).await;
    assert_eq!(place, IN);
    assert_eq!(s.role("ann").await.as_deref(), Some("editor"));

    // Another list of groups asks everybody again whose role came from it.
    let (mut bo, _) = s.sign_in(who("bo", json!([]))).await;
    assert_eq!(s.save(rules).await.status, StatusCode::OK);
    assert!(ann.is_in().await, "nothing changed");
    let other = json!({ "groups": [{ "group": "crew", "role": "editor" }] });
    assert_eq!(s.save(other).await.status, StatusCode::OK);
    assert!(!ann.is_in().await && bo.is_in().await && s.owner.is_in().await);
}

#[tokio::test]
async fn whom_an_owner_removed_stays_out_until_an_owner_says_so() {
    let rules = json!({ "create": true, "groups": [{ "group": "bosses", "role": "owner" }] });
    let mut s = scene(rules).await;
    let mut gone = person("gone", "gone@example.test");
    gone["groups"] = json!(["bosses"]);
    let (mut b, _) = s.sign_in(gone.clone()).await;
    let users = s.owner.get("/api/auth/users").await.body;
    let user = users["users"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["name"] == "gone")
        .unwrap()
        .clone();
    assert_eq!(
        (&user["sso"], &user["byGroup"]),
        (&json!(true), &json!(true))
    );
    let uri = format!("/api/auth/users/{}", user["id"].as_str().unwrap());
    let removed = s.owner.call(Method::DELETE, &uri, None).await;
    assert_eq!(removed.status, StatusCode::OK, "{:?}", removed.body);
    assert!(!b.is_in().await);
    assert_eq!(s.sign_in(gone.clone()).await.1, "/editor/?sso=removed");
    assert_eq!(s.role("gone").await, None);

    let list = s.owner.get("/api/auth/sso").await.body["removed"].clone();
    assert_eq!(list[0]["name"], "gone");
    let uri = format!("/api/auth/sso/removed/{}", list[0]["id"].as_str().unwrap());
    let stranger = s.browser().call(Method::DELETE, &uri, None).await;
    assert_eq!(stranger.status, StatusCode::UNAUTHORIZED);
    let let_in = s.owner.call(Method::DELETE, &uri, None).await;
    assert_eq!(let_in.body["removed"], json!([]));
    assert_eq!(s.sign_in(gone.clone()).await.1, IN);
    assert_eq!(s.role("gone").await.as_deref(), Some("owner"));

    // An invitation says so as well.
    let users = s.owner.get("/api/auth/users").await.body;
    let all = users["users"].as_array().unwrap();
    let id = all.iter().find(|u| u["name"] == "gone").unwrap()["id"].clone();
    let uri = format!("/api/auth/users/{}", id.as_str().unwrap());
    s.owner.call(Method::DELETE, &uri, None).await;
    let made = s
        .owner
        .post("/api/auth/invites", json!({ "role": "viewer" }))
        .await;
    let body = json!({ "invite": made.body["token"] });
    let place = s.round(&mut s.browser(), body, gone).await;
    assert_eq!(place, IN);
    let list = s.owner.get("/api/auth/sso").await.body["removed"].clone();
    assert_eq!(list, json!([]));
    assert!(events(&s.env.state).await.contains(&"sso_let_in".into()));
}

#[tokio::test]
async fn the_provider_is_asked_again_after_the_time_an_owner_chose() {
    const HOUR: i64 = 3_600_000;
    let open =
        |hours: u32| json!({ "create": true, "newcomerRole": "viewer", "askAgainHours": hours });
    let mut s = scene(open(8)).await;
    let ends = async |s: &Scene| -> i64 {
        let sql = "SELECT max(expires_at - created_at) FROM sessions WHERE method = 'sso'";
        let pool = &s.env.state.pool;
        sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
    };
    let who = person("ann", "ann@example.test");
    let mut b = s.browser();
    let url = s.leave(&mut b, json!({})).await;
    let back = s.idp.authorize(&url, who);
    let reply = b.get(&back).await;
    let cookie = reply.headers.get_all(header::SET_COOKIE).iter();
    let session = cookie
        .map(|c| c.to_str().unwrap())
        .find(|c| c.starts_with(session::COOKIE))
        .unwrap();
    assert!(session.contains("Max-Age=28800"), "{session}");
    assert_eq!(ends(&s).await, 8 * HOUR);
    // A shorter time holds for what is open, a longer one for later.
    s.save(open(1)).await;
    assert_eq!(ends(&s).await, HOUR);
    s.save(open(0)).await;
    assert_eq!(ends(&s).await, HOUR);
    s.sign_in(person("bo", "bo@example.test")).await;
    assert_eq!(ends(&s).await, 7 * 24 * HOUR);
}

#[tokio::test]
async fn a_passkey_proves_who_connects_an_account() {
    let mut s = scene(json!({})).await;
    let key = Authenticator::new(3);
    let enroll = json!({ "name": "Key", "currentPassword": s.password });
    let opts = s.owner.post("/api/auth/keys/enroll", enroll).await;
    let (cd, att) = key.register(&Client::challenge(&opts));
    let added = json!({ "id": key.credential_id_b64(), "clientDataJSON": b64url(&cd),
        "attestationObject": b64url(&att) });
    let added = s.owner.post("/api/auth/keys/finish", added).await;
    assert_eq!(added.status, StatusCode::OK, "{:?}", added.body);
    let opts = s.owner.post("/api/auth/password/begin", json!({})).await;
    let (cd, ad, sig) = key.assert(&Client::challenge(&opts), 1);
    let proof = json!({ "assertion": login_json(&key, &cd, &ad, &sig) });
    let begun = s.owner.post("/api/auth/sso/connect", proof.clone()).await;
    assert_eq!(begun.status, StatusCode::OK, "{:?}", begun.body);
    let again = s.owner.post("/api/auth/sso/connect", proof).await;
    assert_eq!(again.status, StatusCode::UNAUTHORIZED, "it counts once");
    let url = begun.body["url"].as_str().unwrap();
    let back = s.idp.authorize(url, person("boss", MAIL));
    let place = s.owner.get(&back).await;
    assert_eq!(went_to(&place), "/editor/?sso=connected");
}

#[tokio::test]
async fn required_two_step_sign_in_has_to_be_confirmed() {
    let mut s = scene(json!({})).await;
    s.connect_owner().await;
    gesso_db::two_factor::set_required_roles(
        &s.env.state.pool,
        gesso_db::sessions::Asked::Here,
        &[gesso_core::roles::Role::Owner],
    )
    .await
    .unwrap();
    assert_eq!(
        s.sign_in(person("boss", MAIL)).await.1,
        "/editor/?sso=second-step"
    );
    let mut with = person("boss", MAIL);
    with["amr"] = json!(["pwd", "mfa"]);
    let (mut b, place) = s.sign_in(with).await;
    assert_eq!(place, IN);
    assert!(b.is_in().await);
}

#[tokio::test]
async fn when_it_is_required_only_the_chosen_owners_have_another_way() {
    let mut s = scene(json!({})).await;
    let password = s.password.clone();
    let (mut ed, ed_id) = member(&s.env, &mut s.owner, "editor", "Ed", &password).await;
    let me = s.owner_id().await;
    // Not before it is known to work, and not without a way back.
    let refused = s.require(&[&me]).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert!(refused.body["message"]
        .as_str()
        .unwrap()
        .contains("sign in with the provider once"));
    s.connect_owner().await;
    for nobody in [&[][..], &[ed_id.as_str()], &[me.as_str(), &ed_id], &["x"]] {
        assert_eq!(s.require(nobody).await.status, StatusCode::CONFLICT);
        assert!(ed.is_in().await, "nothing happened");
    }
    let made = s
        .owner
        .post("/api/auth/invites", json!({ "role": "viewer" }))
        .await;
    let reset = s
        .owner
        .post(&format!("/api/auth/users/{ed_id}/reset"), json!({}))
        .await;
    let done = s.require(&[&me]).await;
    assert_eq!(done.status, StatusCode::OK, "{:?}", done.body);
    assert_eq!(done.body["provider"]["required"], true);

    assert!(!ed.is_in().await && s.owner.is_in().await);
    let refused = ed.sign_in("ed@example.test", &password).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert_eq!(refused.body["error"], "sso_required");
    // A wrong password says nothing about it.
    let wrong = ed.sign_in("ed@example.test", &test_secret()).await;
    assert_eq!(wrong.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        s.browser().sign_in(MAIL, &password).await.status,
        StatusCode::OK
    );

    // Invitations and reset links that were out there lead to the provider.
    let join = json!({ "token": made.body["token"], "name": "Vi", "email": "vi@example.test", "password": password });
    let refused = s.browser().post("/api/auth/invite/accept", join).await;
    assert_eq!(refused.body["error"], "sso_required");
    let key = reset.body["token"].clone();
    let refused = s
        .browser()
        .post(
            "/api/auth/password/recover",
            json!({ "key": key, "password": test_secret() }),
        )
        .await;
    assert_eq!(refused.body["error"], "sso_required");
    let mut b = s.browser();
    let place = s
        .round(
            &mut b,
            json!({ "reset": key }),
            person("ed", "ed@example.test"),
        )
        .await;
    assert_eq!(place, IN);
    let invite = json!({ "invite": made.body["token"] });
    let place = s
        .round(&mut s.browser(), invite, person("vi", "vi@example.test"))
        .await;
    assert_eq!(place, IN);

    // Neither the provider nor the last way back can be taken away now.
    let kept = s.owner.call(Method::DELETE, "/api/auth/sso", None).await;
    assert_eq!(kept.status, StatusCode::CONFLICT);
    let mut other = s.settings(json!({}));
    other["clientId"] = json!("another-client");
    let kept = s.owner.put("/api/auth/sso", other).await;
    assert_eq!(kept.status, StatusCode::CONFLICT);
    s.owner
        .call(
            Method::PATCH,
            &format!("/api/auth/users/{ed_id}"),
            Some(json!({ "role": "owner" })),
        )
        .await;
    let kept = b
        .call(
            Method::PATCH,
            &format!("/api/auth/users/{me}"),
            Some(json!({ "role": "editor" })),
        )
        .await;
    assert_eq!(kept.status, StatusCode::CONFLICT);
    let kept = b
        .call(Method::DELETE, &format!("/api/auth/users/{me}"), None)
        .await;
    assert_eq!(kept.status, StatusCode::CONFLICT);

    // `gesso reset-owner` opens the door for an owner who was not chosen.
    assert!(gesso_db::sso::exempt(&s.env.state.pool, &ed_id)
        .await
        .unwrap());
    let reset = s
        .owner
        .post(&format!("/api/auth/users/{ed_id}/reset"), json!({}))
        .await;
    let key = reset.body["token"].clone();
    // The provider would take the password away, which is what it is for.
    let ed_is = person("ed", "ed@example.test");
    let place = s.round(&mut b, json!({ "reset": key }), ed_is).await;
    assert_eq!(place, "/editor/?sso=reset-password");
    let new = json!({ "key": key, "password": password });
    let done = s.browser().post("/api/auth/password/recover", new).await;
    assert_eq!(done.status, StatusCode::OK, "the link was not used up");
    assert_eq!(
        ed.sign_in("ed@example.test", &password).await.status,
        StatusCode::OK
    );

    let body = json!({ "required": false });
    assert_eq!(
        s.owner.put("/api/auth/sso/required", body).await.status,
        StatusCode::OK
    );
    let log = events(&s.env.state).await;
    for event in ["sso_saved", "sso_required", "sso_optional", "sso_connected"] {
        assert!(log.contains(&event.into()), "{event}");
    }
}

#[tokio::test]
async fn a_passkey_does_not_get_around_it_either() {
    let mut s = scene(json!({})).await;
    s.connect_owner().await;
    let me = s.owner_id().await;
    let made = s
        .owner
        .post("/api/auth/invites", json!({ "role": "editor" }))
        .await;
    let key = Authenticator::new(7);
    let mut c = Client::from_ip(&s.env, "10.0.0.7");
    let body = json!({ "token": made.body["token"], "name": "Kim" });
    assert_eq!(
        c.register("/api/auth/invite", body, &key).await.status,
        StatusCode::OK
    );
    assert_eq!(c.login(&key, 1).await.status, StatusCode::OK);
    assert_eq!(s.require(&[&me]).await.status, StatusCode::OK);
    let refused = c.login(&key, 2).await;
    assert_eq!(refused.body["error"], "sso_required");
    assert_eq!(c.get("/api/auth/me").await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn one_address_cannot_leave_a_thousand_times() {
    let s = scene(json!({})).await;
    let mut a = s.browser();
    for _ in 0..10 {
        s.leave(&mut a, json!({})).await;
    }
    let held = a.post("/api/auth/sso/begin", json!({})).await;
    assert_eq!(held.status, StatusCode::TOO_MANY_REQUESTS);
    s.leave(&mut Browser::new(&s.env, "10.0.0.5"), json!({}))
        .await;
}

#[test]
fn the_editor_has_words_for_every_reason() {
    let words = include_str!("../../../../../editor/src/auth/ssoWords.ts");
    let server = include_str!("../handlers/sso.rs");
    let shown = |line: &str| {
        let line = line.trim();
        let word = match line.split_once("/editor/?sso=") {
            Some((_, rest)) => rest.split('"').next(),
            None if line.contains("=> (\"") => line.split('"').nth(1),
            None if line.starts_with("Problem::") => line.split('"').nth(1),
            None => None,
        };
        word.filter(|w| !w.contains('{')).map(str::to_owned)
    };
    let reasons: Vec<String> = server.lines().filter_map(shown).collect();
    assert!(reasons.len() > 10);
    for reason in reasons {
        let key = [format!("  {reason}: ("), format!("  '{reason}': (")];
        assert!(
            key.iter().any(|k| words.contains(k)) || reason == "connected",
            "{reason}"
        );
    }
}

#[tokio::test]
async fn the_account_and_the_status_say_what_there_is() {
    let mut s = scene(json!({})).await;
    let account = s.owner.get("/api/auth/account").await.body;
    assert_eq!(
        account["sso"],
        json!({ "label": "Test ID", "connected": false })
    );
    s.connect_owner().await;
    let account = s.owner.get("/api/auth/account").await.body;
    assert_eq!(account["sso"]["connected"], true);
    assert!(s
        .owner
        .get("/api/auth/status")
        .await
        .body
        .get("newBrowser")
        .is_none());
    let password = s.password.clone();
    s.browser().sign_in(MAIL, &password).await;
    let status = s.owner.get("/api/auth/status").await.body;
    assert_eq!(status["newBrowser"], true);
    let gone = s.owner.call(Method::DELETE, "/api/auth/sso", None).await;
    assert_eq!(gone.status, StatusCode::OK);
    assert!(s
        .owner
        .get("/api/auth/account")
        .await
        .body
        .get("sso")
        .is_none());
}

/// The provider takes its time, and an owner saves other rules meanwhile.
#[tokio::test]
async fn rules_saved_while_somebody_is_on_the_way_count_for_them() {
    let bosses = json!([{ "group": "bosses", "role": "owner" }]);
    let open = |more: Value| {
        let mut rules = json!({ "create": true, "newcomerRole": "editor" });
        rules
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        rules
    };
    let changes = [
        (
            "the group gives nothing",
            open(json!({ "groups": bosses })),
            open(json!({})),
        ),
        (
            "the group gives less",
            open(json!({ "groups": bosses })),
            open(json!({ "groups": [{ "group": "bosses", "role": "viewer" }] })),
        ),
        ("nobody new", open(json!({})), json!({ "create": false })),
        (
            "newcomers do less",
            open(json!({})),
            open(json!({ "newcomerRole": "viewer" })),
        ),
        (
            "another domain",
            open(json!({ "domains": ["example.test"] })),
            open(json!({ "domains": ["other.test"] })),
        ),
        (
            "no second step",
            open(json!({ "secondStep": true })),
            open(json!({})),
        ),
        (
            "shorter sessions",
            open(json!({})),
            open(json!({ "askAgainHours": 1 })),
        ),
    ];
    for (what, before, after) in changes {
        let mut s = scene(json!({})).await;
        let pool = s.env.state.pool.clone();
        s.connect_owner().await;
        assert_eq!(s.sign_in(person("boss", MAIL)).await.1, IN);
        // Without the secret, so that this stays the provider somebody
        // signed in with.
        let mut body = s.settings(before);
        body.as_object_mut().unwrap().remove("clientSecret");
        let saved = s.owner.put("/api/auth/sso", body.clone()).await;
        assert_eq!(saved.status, StatusCode::OK, "{what}: {:?}", saved.body);

        let mut who = person("ann", "ann@example.test");
        who["groups"] = json!(["bosses"]);
        let mut ann = s.browser();
        let url = s.leave(&mut ann, json!({})).await;
        let back = s.idp.authorize(&url, who.clone());
        s.idp.world().slow = std::time::Duration::from_millis(600);
        let meanwhile = async {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            body["rules"] = after;
            let saved = s.owner.put("/api/auth/sso", body.clone()).await;
            assert_eq!(saved.status, StatusCode::OK, "{what}: {:?}", saved.body);
        };
        let (reply, ()) = tokio::join!(ann.get(&back), meanwhile);
        assert_eq!(went_to(&reply), "/editor/?sso=again", "{what}");
        assert!(!ann.is_in().await, "{what}");
        assert_eq!(s.role("ann").await, None, "{what}");
        let provider = gesso_db::sso::get(&pool).await.unwrap().unwrap();
        assert!(provider.proven_at.is_some(), "{what}");

        // Saving the same once more is no change, and holds nobody up.
        let known = person("boss", MAIL);
        let url = s.leave(&mut ann, json!({})).await;
        let back = s.idp.authorize(&url, known);
        let meanwhile = async {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            let saved = s.owner.put("/api/auth/sso", body.clone()).await;
            assert_eq!(saved.status, StatusCode::OK, "{what}");
        };
        let (reply, ()) = tokio::join!(ann.get(&back), meanwhile);
        assert_eq!(went_to(&reply), IN, "{what}");
    }
}
