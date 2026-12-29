//! An agency and a client, each a server of its own on this machine.

use crate::testkit::{App, Person};
use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use base64::Engine;
use serde_json::{json, Value};

struct Web {
    app: App,
    owner: Person,
    origin: String,
    work: tokio::task::JoinHandle<()>,
}

impl Drop for Web {
    fn drop(&mut self) {
        self.work.abort();
    }
}

impl Web {
    async fn new(owner: &str) -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let app = App::with(|config| {
            config.origin = origin.clone();
            config.allow_local_sso = true;
            config.rate_limit_burst = 100_000;
        })
        .await;
        let owner = app.person(owner, "owner").await;
        let work = app.serve(listener);
        Self {
            app,
            owner,
            origin,
            work,
        }
    }

    async fn key(&self, scopes: Value) -> String {
        let body = json!({ "name": "Agency", "scopes": scopes, "collections": null, "days": null });
        let made = self.owner.post("/api-keys", body).await.expect(201).json();
        made["key"].as_str().unwrap().to_owned()
    }

    /// What a browser gets that nobody is signed in with.
    async fn open(&self, to: &str, cookie: &str) -> crate::testkit::Reply {
        let path = to.strip_prefix(&self.origin).unwrap_or(to);
        let host = self.origin.trim_start_matches("http://");
        let request = Request::get(path)
            .header(header::HOST, host)
            .header(header::COOKIE, cookie);
        self.app.send(request.body(Body::empty()).unwrap()).await
    }
}

/// An agency that knows a client, by the key of the client.
async fn pair() -> (Web, Web, String) {
    let (agency, client) = (Web::new("olga").await, Web::new("carl").await);
    let key = client.key(json!(["site:read"])).await;
    let body = json!({ "name": "Bakery", "url": format!("{}/editor/", client.origin), "key": key });
    let made = agency.owner.post("/installations", body).await;
    let id = made.expect(201).json()["id"].as_str().unwrap().to_owned();
    (agency, client, id)
}

/// The client asks the agency who people are, as its owner sets it up.
async fn connected() -> (Web, Web, String) {
    let (agency, client, id) = pair().await;
    let on = format!("/installations/{id}/sign-in");
    let on = agency.owner.post(&on, json!({})).await.expect(200).json();
    let body = json!({ "label": "Agency", "issuer": on["issuer"], "clientId": on["clientId"],
                       "clientSecret": on["secret"], "rules": {} });
    client.owner.put("/api/auth/sso", body).await.expect(200);
    (agency, client, id)
}

/// Leave the client, with an invitation or without one. The question for the
/// agency, and the cookie that the browser got.
async fn leave(client: &Web, invite: Option<&str>) -> (String, String) {
    let body = match invite {
        Some(token) => json!({ "invite": token }),
        None => json!({}),
    };
    let begun = client.owner.post("/api/auth/sso/begin", body).await;
    let begun = begun.expect(200);
    let cookie = begun.headers[header::SET_COOKIE].to_str().unwrap();
    let cookie = cookie.split(';').next().unwrap().to_owned();
    let url = begun.json()["url"].as_str().unwrap().to_owned();
    (url, cookie)
}

/// What the editor of the agency is opened with for a question.
async fn asked(agency: &Web, url: &str) -> String {
    let to = agency.open(url, "").await.expect(303);
    let to = to.headers[header::LOCATION].to_str().unwrap().to_owned();
    let to = url::Url::parse("http://x").unwrap().join(&to).unwrap();
    assert_eq!(to.path(), "/editor/");
    let (name, query) = to.query_pairs().next().unwrap();
    assert_eq!(name, "connect");
    query.into_owned()
}

async fn visit(person: &Person, query: &str) -> crate::testkit::Reply {
    person
        .post("/connect/visit", json!({ "query": query }))
        .await
}

async fn invited(client: &Web) -> String {
    let body = json!({ "role": "editor" });
    let made = client.owner.post("/api/auth/invites", body).await;
    assert!(made.status.is_success(), "{}", made.text);
    made.json()["token"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn an_agency_sees_how_a_client_is() {
    let (agency, client, id) = pair().await;
    let path = format!("/installations/{id}/state");
    let now = agency.owner.get(&path).await.expect(200).json();
    assert_eq!(now["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(now["publishedAt"], Value::Null);
    assert_eq!(now["backupAt"], Value::Null);
    assert_eq!(now["waiting"], 0);

    let page = client.app.page("news").await;
    client.owner.publish(&format!("/pages/{page}")).await;
    sqlx::query("INSERT INTO meta (key, value) VALUES ('last_backup', '1700000000000')")
        .execute(&client.app.pool)
        .await
        .unwrap();
    let now = agency.owner.get(&path).await.expect(200).json();
    assert!(now["publishedAt"].as_i64().unwrap() > 1_700_000_000_000);
    assert_eq!(now["backupAt"], 1_700_000_000_000_i64);

    // The key is ended there: it says so, and nothing else breaks.
    sqlx::query("DELETE FROM ai_connections")
        .execute(&client.app.pool)
        .await
        .unwrap();
    let now = agency.owner.get(&path).await.expect(200).json();
    assert_eq!(now["problem"], super::words::KEY_REFUSED);

    // The key is stored sealed, and is in no answer and no log.
    let list = agency.owner.get("/installations").await.expect(200);
    assert!(!list.text.contains("gso_"), "{}", list.text);
    let log = agency.app.audit("installation.%").await;
    assert_eq!(log[0].0, "installation.add");
    assert!(!format!("{log:?}").contains("gso_"));
}

#[tokio::test]
async fn an_address_nearby_names_the_setting_that_allows_it() {
    let app = App::new().await;
    let olga = app.person("olga", "owner").await;
    let at = async |url: &str| {
        let body = json!({ "name": "Bakery", "url": url, "key": "" });
        let said = olga.post("/installations", body).await.expect(422).json();
        said["message"].as_str().unwrap().to_owned()
    };
    for near in [
        "http://localhost:4850",
        "http://192.168.1.20",
        "http://[::1]:80/editor/",
    ] {
        assert_eq!(at(near).await, super::words::LOCAL, "{near}");
    }
    let far = at("http://cms.example.com").await;
    assert_eq!(far, super::words::ADDRESS);
}

#[tokio::test]
async fn a_key_that_can_do_more_is_not_taken() {
    let (agency, client) = (Web::new("olga").await, Web::new("carl").await);
    let refused = async |body: Value| {
        let said = agency.owner.post("/installations", body).await;
        said.expect(422).json()["message"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let with = |url: &str, key: &str| json!({ "name": "Bakery", "url": url, "key": key });
    let more = client.key(json!(["site:read", "content:read"])).await;
    let said = refused(with(&client.origin, &more)).await;
    assert_eq!(said, super::words::KEY_MORE);
    let said = refused(with(&client.origin, "gso_nothing")).await;
    assert_eq!(said, super::words::KEY_REFUSED);
    let said = refused(with(&agency.origin, "")).await;
    assert_eq!(said, super::words::OWN);
    for wrong in ["ftp://x.example", "cms.example.com", "file:///etc/passwd"] {
        assert_eq!(refused(with(wrong, "")).await, super::words::ADDRESS);
    }
    assert!(agency.app.events("installation.%").await.is_empty());
    let desk = agency.owner.get("/sites/s/desk").await.expect(200).json();
    assert_eq!(desk["installations"], Value::Null);
}

#[tokio::test]
async fn only_people_on_the_list_see_it_and_only_owners_change_it() {
    let (agency, _client, id) = pair().await;
    let eva = agency.app.person("eva", "editor").await;
    let max = agency.app.person("max", "reviewer").await;
    let state = format!("/installations/{id}/state");
    let one = format!("/installations/{id}");
    for person in [&eva, &max] {
        let list = person.get("/installations").await.expect(200).json();
        assert_eq!(list["installations"], json!([]));
        assert_eq!(list["team"], Value::Null);
        person.get(&state).await.expect(404);
        person
            .patch(&one, json!({ "people": [person.id] }))
            .await
            .expect(403);
        person.delete(&one).await.expect(403);
        let on = format!("{one}/sign-in");
        person.post(&on, json!({})).await.expect(403);
    }
    let people = json!({ "people": [agency.owner.id, eva.id] });
    agency.owner.patch(&one, people).await.expect(204);
    let list = eva.get("/installations").await.expect(200).json();
    assert_eq!(list["installations"][0]["name"], "Bakery");
    assert_eq!(list["installations"][0]["people"], Value::Null);
    eva.get(&state).await.expect(200);
    let desk = eva.get("/sites/s/desk").await.expect(200).json();
    assert_eq!(desk["installations"], true);
    agency.owner.delete(&one).await.expect(204);
    eva.get(&state).await.expect(404);
    let desk = eva.get("/sites/s/desk").await.expect(200).json();
    assert_eq!(desk["installations"], Value::Null);
}

#[tokio::test]
async fn one_sign_in_opens_the_client() {
    let (agency, client, id) = connected().await;
    let eva = agency.app.person("eva", "editor").await;
    let one = format!("/installations/{id}");
    let people = json!({ "people": [agency.owner.id, eva.id] });
    agency.owner.patch(&one, people).await.expect(204);

    // An account there comes from an invitation of the client, as ever.
    let invite = invited(&client).await;
    let (url, cookie) = leave(&client, Some(&invite)).await;
    let query = asked(&agency, &url).await;
    let to = visit(&eva, &query).await.expect(200).json();
    let back = to["to"].as_str().unwrap().to_owned();
    assert!(back.starts_with(&format!("{}/api/auth/sso/callback?", client.origin)));
    let inside = client.open(&back, &cookie).await.expect(303);
    assert_eq!(inside.headers[header::LOCATION], "/editor/");
    let role: String = sqlx::query_scalar(
        "SELECT role FROM users JOIN sso_identities ON user_id = id WHERE subject = ?",
    )
    .bind(&eva.id)
    .fetch_one(&client.app.pool)
    .await
    .unwrap();
    assert_eq!(role, "editor");
    let log = agency.app.audit("installation.open").await;
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].1.as_deref(), Some("eva"));

    // From then on it is one step, and it opens nothing twice.
    let (url, cookie) = leave(&client, None).await;
    let query = asked(&agency, &url).await;
    let to = visit(&eva, &query).await.expect(200).json();
    let back = to["to"].as_str().unwrap();
    let place = async |cookie: &str| {
        let went = client.open(back, cookie).await.expect(303);
        went.headers[header::LOCATION].to_str().unwrap().to_owned()
    };
    assert_eq!(place("").await, "/editor/?sso=again");
    assert_eq!(place(&cookie).await, "/editor/");
    assert_ne!(place(&cookie).await, "/editor/");

    // Whoever is not known to the client does not come in, also as the owner of
    // the agency.
    let (url, cookie) = leave(&client, None).await;
    let query = asked(&agency, &url).await;
    let to = visit(&agency.owner, &query).await.expect(200).json();
    let went = client.open(to["to"].as_str().unwrap(), &cookie).await;
    let went = went.expect(303);
    assert_eq!(went.headers[header::LOCATION], "/editor/?sso=no-account");
}

#[tokio::test]
async fn taking_somebody_off_the_list_ends_it_also_on_the_way() {
    let (agency, client, id) = connected().await;
    let one = format!("/installations/{id}");
    let me = &agency.owner;
    let to_client = async || {
        let (url, cookie) = leave(&client, None).await;
        let query = asked(&agency, &url).await;
        (query, cookie)
    };
    let failed = async |back: &Value, cookie: &str| {
        let went = client.open(back["to"].as_str().unwrap(), cookie).await;
        let went = went.expect(303);
        assert_eq!(went.headers[header::LOCATION], "/editor/?sso=failed");
    };

    let (query, cookie) = to_client().await;
    let back = visit(me, &query).await.expect(200).json();
    me.patch(&one, json!({ "people": [] })).await.expect(204);
    failed(&back, &cookie).await;
    let said = visit(me, &query).await.expect(422).json();
    assert_eq!(said["message"], super::words::NOT_LISTED);
    me.patch(&one, json!({ "people": [me.id] }))
        .await
        .expect(204);

    // The same when it is turned off, and then there is nothing to ask either.
    let (query, cookie) = to_client().await;
    let back = visit(me, &query).await.expect(200).json();
    me.delete(&format!("{one}/sign-in")).await.expect(204);
    failed(&back, &cookie).await;
    let said = visit(me, &query).await.expect(422).json();
    assert_eq!(said["message"], super::words::UNKNOWN);
    for gone in ["keys", ".well-known/openid-configuration"] {
        let path = format!("/api/auth/oidc/{gone}");
        agency.open(&path, "").await.expect(404);
    }
    let events = agency.app.events("installation.sign%").await;
    assert_eq!(
        events,
        ["installation.sign_in_on", "installation.sign_in_off"]
    );
    assert!(agency.app.events("installation.open").await.is_empty());
}

#[tokio::test]
async fn an_answer_goes_to_the_address_in_the_list_only() {
    let (agency, client, _) = connected().await;
    let (url, _) = leave(&client, None).await;
    let query = asked(&agency, &url).await;
    let me = &agency.owner;
    let with = |name: &str, value: &str| {
        let pairs = url::form_urlencoded::parse(query.trim_start_matches("visit&").as_bytes());
        let mut out = url::form_urlencoded::Serializer::new("visit&".to_owned());
        for (known, was) in pairs {
            let now = if known == name { value } else { &was };
            if now != "-" {
                out.append_pair(&known, now);
            }
        }
        out.finish()
    };
    let other = format!("{}/api/auth/sso/callback/x", client.origin);
    for (name, value) in [
        (
            "redirect_uri",
            "https://elsewhere.example/api/auth/sso/callback",
        ),
        ("redirect_uri", &*other),
        ("code_challenge_method", "plain"),
        ("code_challenge", "-"),
        ("nonce", "-"),
        ("state", "-"),
        ("response_type", "token"),
        ("scope", "profile"),
        ("client_id", "-"),
    ] {
        let said = visit(me, &with(name, value)).await.expect(422).json();
        assert_eq!(said["message"], super::words::NOT_ASKED, "{name}");
    }
    // Asked to look anew, an old session is not enough.
    let again = format!("{query}&max_age=0");
    visit(me, &again).await.expect(200);
    sqlx::query("UPDATE sessions SET created_at = created_at - 3600000")
        .execute(&agency.app.pool)
        .await
        .unwrap();
    let said = visit(me, &again).await.expect(422).json();
    assert_eq!(said["message"], super::words::AGAIN);
    // Whoever came to help is not one of the team.
    sqlx::query("UPDATE users SET visits_until = 9000000000000")
        .execute(&agency.app.pool)
        .await
        .unwrap();
    let said = visit(me, &query).await;
    assert!(said.status.is_client_error(), "{}", said.text);
}

#[tokio::test]
async fn a_code_is_worth_nothing_without_the_secret_and_the_verifier() {
    let (agency, _client, id) = connected().await;
    let on = format!("/installations/{id}/sign-in");
    let on = agency.owner.post(&on, json!({})).await.expect(200).json();
    let secret = on["secret"].as_str().unwrap().to_owned();
    let one = agency.owner.get("/installations").await.json()["installations"][0].clone();
    let back = format!("{}/api/auth/sso/callback", one["url"].as_str().unwrap());
    let verifier = "v".repeat(43);
    let challenge = URL_SAFE_NO_PAD.encode(crate::auth::hash_secret(&verifier));
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    for (name, value) in [
        ("client_id", &*id),
        ("redirect_uri", &back),
        ("response_type", "code"),
        ("scope", "openid"),
        ("state", "s"),
        ("nonce", "n"),
        ("code_challenge", &challenge),
        ("code_challenge_method", "S256"),
    ] {
        form.append_pair(name, value);
    }
    let query = form.finish();
    let code = async || {
        let to = visit(&agency.owner, &query).await.expect(200).json();
        let to = url::Url::parse(to["to"].as_str().unwrap()).unwrap();
        let code = to.query_pairs().find(|(name, _)| name == "code").unwrap();
        code.1.into_owned()
    };
    let redeem = async |code: &str, secret: &str, verifier: &str| {
        let mut form = url::form_urlencoded::Serializer::new(String::new());
        form.append_pair("grant_type", "authorization_code")
            .append_pair("code", code)
            .append_pair("redirect_uri", &back)
            .append_pair("code_verifier", verifier);
        let request = Request::builder()
            .method(Method::POST)
            .uri("/api/auth/oidc/token")
            .header(header::HOST, agency.origin.trim_start_matches("http://"))
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(
                header::AUTHORIZATION,
                format!("Basic {}", STANDARD.encode(format!("{id}:{secret}"))),
            );
        let request = request.body(Body::from(form.finish())).unwrap();
        agency.app.send(request).await
    };

    let first = code().await;
    let said = redeem(&first, "wrong", &verifier).await;
    assert_eq!(said.status, StatusCode::UNAUTHORIZED);
    // A wrong verifier uses the code up.
    redeem(&first, &secret, &"w".repeat(43)).await.expect(400);
    redeem(&first, &secret, &verifier).await.expect(400);

    let next = code().await;
    let said = redeem(&next, &secret, &verifier).await.expect(200);
    assert_eq!(said.headers[header::CACHE_CONTROL], "no-store");
    let said = said.json();
    let token = said["id_token"].as_str().unwrap();
    let claims = URL_SAFE_NO_PAD.decode(token.split('.').nth(1).unwrap());
    let claims: Value = serde_json::from_slice(&claims.unwrap()).unwrap();
    assert_eq!(claims["aud"], id);
    assert_eq!(claims["nonce"], "n");
    assert_eq!(claims["sub"], agency.owner.id);
    // Nothing about what somebody may do here.
    for private in ["role", "groups", "email"] {
        assert_eq!(claims[private], Value::Null);
    }
    redeem(&next, &secret, &verifier).await.expect(400);

    // One that waited too long.
    let late = code().await;
    sqlx::query("UPDATE installation_codes SET expires_at = 1")
        .execute(&agency.app.pool)
        .await
        .unwrap();
    redeem(&late, &secret, &verifier).await.expect(400);
}
