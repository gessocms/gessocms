//! A small identity provider on this computer. It can also misbehave.

use super::*;
use crate::auth::webauthn::sha256;
use axum::extract::{Form, State};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::Json;
use ring::rand::SystemRandom;
use ring::signature::{EcdsaKeyPair, Ed25519KeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

pub(super) const CLIENT: &str = "gesso-client";

enum Pair {
    Es(EcdsaKeyPair),
    Ed(Ed25519KeyPair),
}

/// A signing key and the name it goes by.
pub(super) struct Key {
    pub(super) kid: &'static str,
    pair: Pair,
}

impl Key {
    pub(super) fn es(kid: &'static str) -> Self {
        let (alg, rng) = (&ECDSA_P256_SHA256_FIXED_SIGNING, SystemRandom::new());
        let raw = EcdsaKeyPair::generate_pkcs8(alg, &rng).unwrap();
        let pair = Pair::Es(EcdsaKeyPair::from_pkcs8(alg, raw.as_ref(), &rng).unwrap());
        Self { kid, pair }
    }

    pub(super) fn ed(kid: &'static str) -> Self {
        let raw = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let pair = Pair::Ed(Ed25519KeyPair::from_pkcs8(raw.as_ref()).unwrap());
        Self { kid, pair }
    }

    fn alg(&self) -> &'static str {
        match self.pair {
            Pair::Es(_) => "ES256",
            Pair::Ed(_) => "EdDSA",
        }
    }

    fn jwk(&self) -> Value {
        match &self.pair {
            Pair::Es(pair) => {
                let point = pair.public_key().as_ref();
                json!({ "kty": "EC", "crv": "P-256", "kid": self.kid, "use": "sig", "alg": "ES256",
                    "x": b64url(&point[1..33]), "y": b64url(&point[33..]) })
            }
            Pair::Ed(pair) => json!({ "kty": "OKP", "crv": "Ed25519", "kid": self.kid,
                "x": b64url(pair.public_key().as_ref()) }),
        }
    }

    pub(super) fn sign(&self, message: &[u8]) -> Vec<u8> {
        match &self.pair {
            Pair::Es(pair) => {
                let signed = pair.sign(&SystemRandom::new(), message).unwrap();
                signed.as_ref().to_vec()
            }
            Pair::Ed(pair) => pair.sign(message).as_ref().to_vec(),
        }
    }
}

pub(super) struct Token {
    pub(super) header: Value,
    pub(super) claims: Value,
}

type Twist = Box<dyn Fn(&mut Token) + Send>;
/// Takes the text before the signature and returns the signature.
type Forge = Box<dyn Fn(&str) -> Vec<u8> + Send>;

pub(super) struct World {
    pub(super) origin: String,
    pub(super) secret: Option<String>,
    /// Signs with the first. Publishes all of them.
    pub(super) keys: Vec<Key>,
    /// Changes a token before it is signed.
    pub(super) twist: Option<Twist>,
    /// Signs in place of the key.
    pub(super) forge: Option<Forge>,
    /// Changes the finished token.
    pub(super) spoil: Option<fn(String) -> String>,
    /// Added to the description.
    pub(super) about: Value,
    /// What only the profile address tells.
    pub(super) profile: Value,
    pub(super) down: bool,
    /// How long the answer for a code takes.
    pub(super) slow: std::time::Duration,
    codes: HashMap<String, Asked>,
    /// Every code somebody tried to redeem.
    pub(super) redeemed: Vec<String>,
}

struct Asked {
    challenge: String,
    redirect: String,
    claims: Value,
}

#[derive(Clone)]
pub(super) struct Idp(Arc<Mutex<World>>);

impl Idp {
    pub(super) async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let idp = Self(Arc::new(Mutex::new(World {
            origin,
            secret: Some(test_secret()),
            keys: vec![Key::es("one")],
            twist: None,
            forge: None,
            spoil: None,
            about: json!({}),
            profile: json!({}),
            down: false,
            slow: std::time::Duration::ZERO,
            codes: HashMap::new(),
            redeemed: vec![],
        })));
        let app = Router::new()
            .route("/.well-known/openid-configuration", get(describe))
            .route("/jwks", get(jwks))
            .route("/token", post(token))
            .route("/userinfo", get(userinfo))
            .with_state(idp.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        idp
    }

    pub(super) fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap()
    }

    pub(super) fn issuer(&self) -> String {
        self.world().origin.clone()
    }

    /// The person signs in at the provider. Returns where the browser goes
    /// next: back to Gesso with a code.
    pub(super) fn authorize(&self, url: &str, who: Value) -> String {
        let url = url::Url::parse(url).unwrap();
        let asked: HashMap<String, String> = url.query_pairs().into_owned().collect();
        let mut world = self.world();
        assert!(url
            .as_str()
            .starts_with(&format!("{}/authorize?", world.origin)));
        assert_eq!(asked["response_type"], "code");
        assert_eq!(asked["client_id"], CLIENT);
        assert_eq!(asked["code_challenge_method"], "S256");
        assert!(asked["scope"].starts_with("openid email profile"));
        assert_eq!(
            asked["redirect_uri"],
            format!("{ORIGIN}/api/auth/sso/callback")
        );
        let mut claims = json!({ "nonce": asked["nonce"] });
        for (name, value) in who.as_object().unwrap() {
            claims[name] = value.clone();
        }
        let code = format!("code-{}-{}", world.redeemed.len(), world.codes.len());
        let ask = Asked {
            challenge: asked["code_challenge"].clone(),
            redirect: asked["redirect_uri"].clone(),
            claims,
        };
        world.codes.insert(code.clone(), ask);
        let iss: String = url::form_urlencoded::byte_serialize(world.origin.as_bytes()).collect();
        format!(
            "/api/auth/sso/callback?code={code}&state={}&iss={iss}&session_state=x",
            asked["state"]
        )
    }
}

async fn describe(State(idp): State<Idp>) -> Response {
    let world = idp.world();
    if world.down {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    let at = |path: &str| format!("{}/{path}", world.origin);
    let mut about = json!({
        "issuer": world.origin,
        "authorization_endpoint": at("authorize"),
        "token_endpoint": at("token"),
        "jwks_uri": at("jwks"),
        "userinfo_endpoint": at("userinfo"),
        "response_types_supported": ["code"],
        "id_token_signing_alg_values_supported": ["ES256"],
        "code_challenge_methods_supported": ["S256"],
        "authorization_response_iss_parameter_supported": true,
    });
    for (name, value) in world.about.as_object().unwrap() {
        about[name] = value.clone();
    }
    Json(about).into_response()
}

async fn jwks(State(idp): State<Idp>) -> Json<Value> {
    let keys: Vec<Value> = idp.world().keys.iter().map(Key::jwk).collect();
    Json(json!({ "keys": keys }))
}

async fn userinfo(State(idp): State<Idp>, headers: HeaderMap) -> Response {
    let subject = headers[header::AUTHORIZATION]
        .to_str()
        .unwrap()
        .strip_prefix("Bearer access-");
    let mut body = json!({ "sub": subject.unwrap() });
    for (name, value) in idp.world().profile.as_object().unwrap() {
        body[name] = value.clone();
    }
    Json(body).into_response()
}

async fn token(
    State(idp): State<Idp>,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> Response {
    let slow = idp.world().slow;
    tokio::time::sleep(slow).await;
    let mut world = idp.world();
    let refuse =
        |status: StatusCode, error: &str| (status, Json(json!({ "error": error }))).into_response();
    if world.down {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    let in_header = headers.get(header::AUTHORIZATION).map(|v| {
        use base64::Engine;
        let basic = v.to_str().unwrap().strip_prefix("Basic ").unwrap();
        let raw = base64::engine::general_purpose::STANDARD.decode(basic);
        String::from_utf8(raw.unwrap()).unwrap()
    });
    let known = match &world.secret {
        Some(secret) => in_header == Some(format!("{CLIENT}:{secret}")),
        None => in_header.is_none() && form["client_id"] == CLIENT,
    };
    if !known {
        return refuse(StatusCode::UNAUTHORIZED, "invalid_client");
    }
    world.redeemed.push(form["code"].clone());
    // Taken away with the first try, right or wrong.
    let Some(asked) = world.codes.remove(&form["code"]) else {
        return refuse(StatusCode::BAD_REQUEST, "invalid_grant");
    };
    if b64url(&sha256(form["code_verifier"].as_bytes())) != asked.challenge
        || form["redirect_uri"] != asked.redirect
        || form["grant_type"] != "authorization_code"
    {
        return refuse(StatusCode::BAD_REQUEST, "invalid_grant");
    }
    let now = gesso_db::now_ms() / 1000;
    let mut claims = json!({ "iss": world.origin, "aud": CLIENT, "iat": now, "exp": now + 300 });
    for (name, value) in asked.claims.as_object().unwrap() {
        claims[name] = value.clone();
    }
    let key = &world.keys[0];
    let mut token = Token {
        header: json!({ "alg": key.alg(), "kid": key.kid, "typ": "JWT" }),
        claims,
    };
    let access = format!("access-{}", token.claims["sub"].as_str().unwrap_or("x"));
    if let Some(twist) = &world.twist {
        twist(&mut token);
    }
    let part = |v: &Value| b64url(v.to_string().as_bytes());
    let text = format!("{}.{}", part(&token.header), part(&token.claims));
    let signature = match &world.forge {
        Some(forge) => forge(&text),
        None => key.sign(text.as_bytes()),
    };
    let mut done = format!("{text}.{}", b64url(&signature));
    if let Some(spoil) = world.spoil {
        done = spoil(done);
    }
    Json(json!({ "id_token": done, "access_token": access, "token_type": "Bearer" }))
        .into_response()
}
