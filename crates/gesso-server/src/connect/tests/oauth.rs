//! An app connects through the browser, from the first refused call to the end
//! of the connection.

use super::*;
use crate::testkit::{at_once, Person};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use url::Url;

const VERIFIER: &str = "a-verifier-with-enough-characters-for-the-standard";
const BACK: &str = "http://127.0.0.1:53412/callback";

/// Answers every request with one document, and counts them.
struct Documents {
    id: String,
    asked: Arc<AtomicUsize>,
    /// Whoever holds it keeps the answer back.
    gate: Arc<tokio::sync::Mutex<()>>,
}

async fn documents(change: impl FnOnce(&mut Value)) -> Documents {
    documents_raw(200, "", change).await
}

async fn documents_raw(
    status: u16,
    headers: &'static str,
    change: impl FnOnce(&mut Value),
) -> Documents {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let id = format!(
        "http://127.0.0.1:{}/oauth/client.json",
        listener.local_addr().unwrap().port()
    );
    // What Claude Code publishes, with our address.
    let mut document = json!({
        "client_id": id,
        "client_name": "Claude Code",
        "client_uri": "https://claude.ai",
        "redirect_uris": ["http://localhost/callback", "http://127.0.0.1/callback"],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
    });
    change(&mut document);
    let body = document.to_string();
    let asked = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&asked);
    let gate = Arc::new(tokio::sync::Mutex::new(()));
    let wait = Arc::clone(&gate);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            count.fetch_add(1, Ordering::SeqCst);
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request).await;
            drop(wait.lock().await);
            let reply = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(reply.as_bytes()).await;
        }
    });
    Documents { id, asked, gate }
}

/// An address that takes a call and never answers it.
async fn silent() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut open = Vec::new();
        while let Ok((stream, _)) = listener.accept().await {
            open.push(stream);
        }
    });
    format!("http://127.0.0.1:{port}")
}

async fn site() -> App {
    with_tools(App::with(|config| config.connect_test_allow_loopback = true).await)
}

fn query(pairs: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish()
}

/// What an app puts into the link it opens, with some of it changed. An empty
/// value leaves a parameter out.
fn request(id: &str, change: &[(&str, &str)]) -> String {
    let challenge = URL_SAFE_NO_PAD.encode(crate::auth::hash_secret(VERIFIER));
    let mut pairs = vec![
        ("response_type", "code"),
        ("client_id", id),
        ("redirect_uri", BACK),
        ("code_challenge", challenge.as_str()),
        ("code_challenge_method", "S256"),
        ("state", "a state/with+signs"),
        ("resource", "http://localhost:4848/mcp"),
    ];
    for (name, value) in change {
        pairs.retain(|(known, _)| known != name);
        if !value.is_empty() {
            pairs.push((name, value));
        }
    }
    query(&pairs)
}

fn parts(url: &str) -> (String, HashMap<String, String>) {
    let url = Url::parse(url).unwrap();
    let pairs = url.query_pairs().into_owned().collect();
    let mut bare = url;
    bare.set_query(None);
    (bare.into(), pairs)
}

/// The person agrees to a level. Returns the code the app gets.
async fn agree(person: &Person, id: &str, level: &str) -> String {
    let body = json!({ "query": request(id, &[]), "level": level });
    let reply = person.post("/connect/decision", body).await.expect(200);
    let (to, pairs) = parts(reply.json()["redirect"].as_str().unwrap());
    assert_eq!(to, BACK);
    assert_eq!(pairs["state"], "a state/with+signs");
    assert_eq!(pairs["iss"], "http://localhost:4848");
    pairs["code"].clone()
}

async fn form(app: &App, path: &str, pairs: &[(&str, &str)]) -> Reply {
    let request = Request::post(path)
        .header(header::HOST, "localhost:4848")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(query(pairs)))
        .unwrap();
    app.send(request).await
}

async fn exchange(app: &App, id: &str, code: &str) -> Reply {
    let pairs = [
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", BACK),
        ("client_id", id),
        ("code_verifier", VERIFIER),
        ("resource", "http://localhost:4848/mcp"),
    ];
    form(app, "/oauth/token", &pairs).await
}

async fn renew(app: &App, id: &str, refresh: &str) -> Reply {
    let pairs = [
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh),
        ("client_id", id),
    ];
    form(app, "/oauth/token", &pairs).await
}

fn token(reply: &Value, name: &str) -> String {
    reply[name].as_str().unwrap().to_owned()
}

async fn works(app: &App, access: &str) -> bool {
    let reply = app.send(modern(access, "tools/list", json!({}))).await;
    match reply.status.as_u16() {
        200 => true,
        401 => false,
        other => panic!("{other}: {}", reply.text),
    }
}

/// Let time pass for every connection and code.
async fn later(app: &App, ms: i64) {
    for change in [
        "UPDATE ai_connections SET rotated_at = rotated_at - ?1, expires_at = expires_at - ?1,
           created_at = created_at - ?1, last_used_at = last_used_at - ?1",
        "UPDATE ai_codes SET expires_at = expires_at - ?1",
    ] {
        sqlx::query(change)
            .bind(ms)
            .execute(&app.pool)
            .await
            .unwrap();
    }
}

const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;

#[tokio::test]
async fn the_server_describes_itself() {
    let app = site().await;
    for path in [
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-protected-resource/mcp",
    ] {
        let found = get(&app, path).await.expect(200).json();
        assert_eq!(found["resource"], "http://localhost:4848/mcp");
        assert_eq!(
            found["authorization_servers"],
            json!(["http://localhost:4848"])
        );
    }
    let path = "/.well-known/oauth-authorization-server";
    let found = get(&app, path).await.expect(200).json();
    for (name, value) in [
        ("issuer", json!("http://localhost:4848")),
        (
            "authorization_endpoint",
            json!("http://localhost:4848/oauth/authorize"),
        ),
        ("token_endpoint", json!("http://localhost:4848/oauth/token")),
        (
            "revocation_endpoint",
            json!("http://localhost:4848/oauth/revoke"),
        ),
        ("response_types_supported", json!(["code"])),
        (
            "grant_types_supported",
            json!(["authorization_code", "refresh_token"]),
        ),
        ("code_challenge_methods_supported", json!(["S256"])),
        ("token_endpoint_auth_methods_supported", json!(["none"])),
        ("client_id_metadata_document_supported", json!(true)),
        (
            "authorization_response_iss_parameter_supported",
            json!(true),
        ),
    ] {
        assert_eq!(found[name], value, "{name}");
    }
    assert!(found.get("registration_endpoint").is_none());
}

#[tokio::test]
async fn an_app_connects_from_beginning_to_end() {
    let app = site().await;
    let docs = documents(|_| {}).await;
    let ed = app.person("Ed", "editor").await;

    // The link only leads to the editor. Nobody unknown makes this server ask
    // anything of anybody.
    let link = format!("/oauth/authorize?{}", request(&docs.id, &[]));
    let reply = get(&app, &link).await.expect(303);
    let to = reply.headers[header::LOCATION].to_str().unwrap();
    let (path, kept) = to.split_once("?connect=").unwrap();
    assert_eq!(path, "/editor/");
    let kept: String = url::form_urlencoded::parse(format!("q={kept}").as_bytes())
        .map(|(_, value)| value.into_owned())
        .collect();
    assert_eq!(kept, request(&docs.id, &[]));
    assert_eq!(docs.asked.load(Ordering::SeqCst), 0);

    let shown = ed.post("/connect/request", json!({ "query": kept })).await;
    let shown = shown.expect(200).json();
    assert_eq!(shown["app"], "Claude Code");
    assert_eq!(shown["from"], "127.0.0.1");
    assert_eq!(shown["returnTo"], "127.0.0.1");
    assert_eq!(shown["local"], true);
    assert_eq!(shown["site"], "Studio");
    assert_eq!(shown["levels"][1]["level"], "suggest");
    assert_eq!(shown["levels"][1]["allowed"], true);
    assert_eq!(shown["levels"][0]["tools"], json!(["Site overview"]));

    let code = agree(&ed, &docs.id, "suggest").await;
    // The document was read once for both.
    assert_eq!(docs.asked.load(Ordering::SeqCst), 1);
    // Agreeing alone connects nothing.
    assert!(app.events("connection.%").await.is_empty());

    let reply = exchange(&app, &docs.id, &code).await.expect(200);
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");
    let tokens = reply.json();
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(tokens["expires_in"], 3600);
    assert_eq!(tokens["scope"], "suggest");
    let access = token(&tokens, "access_token");
    assert_eq!(
        tool_names(&app, &access).await,
        ["get_site", "test_suggest", "test_design"]
    );
    let (_, text) = said(use_tool(&app, &access, "test_suggest", json!({})).await);
    assert_eq!(text, "Claude Code for Ed");
    assert_eq!(
        app.audit("connection.create").await,
        [(
            "connection.create".into(),
            Some("Ed".into()),
            Some("Claude Code (127.0.0.1), suggest".into())
        )]
    );

    // Nothing an app shows is stored as it is.
    let refresh = token(&tokens, "refresh_token");
    let dump: Vec<(String,)> = sqlx::query_as(
        "SELECT quote(token_hash) || quote(refresh_hash) || family || name FROM ai_connections
         UNION ALL SELECT quote(code_hash) || challenge FROM ai_codes",
    )
    .fetch_all(&app.pool)
    .await
    .unwrap();
    for (row,) in dump {
        for secret in [&access, &refresh, &code] {
            assert!(!row.contains(secret.as_str()));
        }
    }

    let bye = [("token", refresh.as_str()), ("client_id", &docs.id)];
    form(&app, "/oauth/revoke", &bye).await.expect(200);
    assert!(!works(&app, &access).await);
    form(&app, "/oauth/revoke", &bye).await.expect(200);
    assert_eq!(app.events("connection.end").await.len(), 1);
}

#[tokio::test]
async fn a_code_is_good_once_for_the_app_that_asked() {
    let app = site().await;
    let docs = documents(|_| {}).await;
    let ed = app.person("Ed", "editor").await;
    let code = agree(&ed, &docs.id, "look").await;
    let good = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("redirect_uri", BACK),
        ("client_id", docs.id.as_str()),
        ("code_verifier", VERIFIER),
    ];
    let other = "another-verifier-with-enough-characters-in-it";
    for (name, value, error) in [
        ("code_verifier", other, "invalid_grant"),
        ("code_verifier", "short", "invalid_grant"),
        ("code_verifier", "", "invalid_request"),
        (
            "redirect_uri",
            "http://127.0.0.1:1/callback",
            "invalid_grant",
        ),
        (
            "client_id",
            "https://other.test/client.json",
            "invalid_grant",
        ),
        ("client_id", "", "invalid_request"),
        ("code", "unknown", "invalid_grant"),
        ("grant_type", "password", "unsupported_grant_type"),
        ("resource", "https://other.test/mcp", "invalid_target"),
    ] {
        let mut pairs: Vec<_> = good.iter().copied().filter(|(n, _)| *n != name).collect();
        pairs.push((name, value));
        let reply = form(&app, "/oauth/token", &pairs).await.expect(400);
        assert_eq!(reply.json()["error"], error, "{name}={value}");
    }
    let mut twice = good.to_vec();
    twice.push(("code", code.as_str()));
    let reply = form(&app, "/oauth/token", &twice).await.expect(400);
    assert_eq!(reply.json()["error"], "invalid_request");

    let tokens = exchange(&app, &docs.id, &code).await.expect(200).json();
    let access = token(&tokens, "access_token");
    assert!(works(&app, &access).await);
    // Somebody else has the code as well, so nobody keeps the connection.
    let again = exchange(&app, &docs.id, &code).await.expect(400);
    assert_eq!(again.json()["error"], "invalid_grant");
    assert!(!works(&app, &access).await);
    assert_eq!(app.events("connection.end_reuse").await.len(), 1);

    let code = agree(&ed, &docs.id, "look").await;
    later(&app, 5 * MINUTE).await;
    exchange(&app, &docs.id, &code).await.expect(400);
}

#[tokio::test]
async fn tokens_are_renewed_and_an_old_one_ends_the_connection() {
    let app = site().await;
    let docs = documents(|_| {}).await;
    let ed = app.person("Ed", "editor").await;
    let code = agree(&ed, &docs.id, "look").await;
    let first = exchange(&app, &docs.id, &code).await.expect(200).json();
    let (access, refresh) = (
        token(&first, "access_token"),
        token(&first, "refresh_token"),
    );
    later(&app, 62 * MINUTE).await;
    assert!(!works(&app, &access).await, "an hour is over");

    let second = renew(&app, &docs.id, &refresh).await.expect(200).json();
    assert!(works(&app, &token(&second, "access_token")).await);
    assert_ne!(token(&second, "refresh_token"), refresh);
    // The answer got lost: the same question has the same answer.
    let repeated = renew(&app, &docs.id, &refresh).await.expect(200).json();
    assert_eq!(repeated, second);
    // Somebody else's app cannot use it.
    renew(
        &app,
        "https://other.test/a.json",
        &token(&second, "refresh_token"),
    )
    .await
    .expect(400);

    let third = renew(&app, &docs.id, &token(&second, "refresh_token")).await;
    let third = third.expect(200).json();
    // Requests under way when the tokens changed still get their answer.
    assert!(works(&app, &token(&second, "access_token")).await);
    later(&app, 2 * MINUTE).await;
    assert!(!works(&app, &token(&second, "access_token")).await);
    assert!(works(&app, &token(&third, "access_token")).await);

    let stolen = renew(&app, &docs.id, &refresh).await.expect(400);
    assert_eq!(stolen.json()["error"], "invalid_grant");
    assert!(!works(&app, &token(&third, "access_token")).await);
    renew(&app, &docs.id, &token(&third, "refresh_token"))
        .await
        .expect(400);
    assert_eq!(app.events("connection.end_reuse").await.len(), 1);
}

#[tokio::test]
async fn a_connection_stops_until_the_second_step_its_role_needs() {
    use gesso_core::roles::Role;
    let app = site().await;
    let docs = documents(|_| {}).await;
    let ed = app.person("Ed", "editor").await;
    let vi = app.person("Vi", "viewer").await;
    let code = agree(&ed, &docs.id, "look").await;
    let first = exchange(&app, &docs.id, &code).await.expect(200).json();
    let access = token(&first, "access_token");
    let refresh = token(&first, "refresh_token");
    let of_vi = key_of(&app, &vi.id, Level::Look).await;
    let owner = app.person("Olga", "owner").await;
    let stopped = async || {
        let list = owner.get("/connect").await.expect(200).json();
        let list = list["connections"].as_array().unwrap().clone();
        let one = list.into_iter().find(|one| one["person"] == "Ed").unwrap();
        assert!(one.get("strong").is_none() && one.get("policy").is_none());
        one["stopped"].clone()
    };
    assert_eq!(stopped().await, false);

    let rule = |roles: &'static [Role]| {
        gesso_db::two_factor::set_required_roles(&app.pool, gesso_db::sessions::Asked::Here, roles)
    };
    rule(&[Role::Editor]).await.unwrap();
    assert!(!works(&app, &access).await);
    assert!(works(&app, &of_vi).await, "another role");
    // The app hears that it has to ask the person again.
    let refused = renew(&app, &docs.id, &refresh).await.expect(400).json();
    assert_eq!(refused["error"], "invalid_grant");
    assert_eq!(stopped().await, true);

    // It has not ended: it goes on once the person has a second step.
    let (nonce, codes) = ([1u8; 12], [[1u8; 32]]);
    let pool = &app.pool;
    let begun = gesso_db::two_factor::begin(
        pool,
        gesso_db::sessions::Asked::Here,
        &ed.id,
        &nonce,
        &[0; 40],
        1,
    )
    .await;
    assert!(begun.unwrap());
    let stay = connections::Apps::Stay;
    let on = gesso_db::two_factor::enable(
        pool,
        gesso_db::sessions::Asked::Here,
        &ed.id,
        &nonce,
        &[0; 32],
        1,
        &codes,
        stay,
        1,
    );
    assert!(on.await.unwrap());
    assert!(works(&app, &access).await);
    let list = connections::of_person(pool, &ed.id, gesso_db::now_ms()).await;
    assert!(!list.unwrap()[0].is_stopped());
    renew(&app, &docs.id, &refresh).await.expect(200);
}

#[tokio::test]
async fn ninety_days_without_use_end_a_connection() {
    let app = site().await;
    let docs = documents(|_| {}).await;
    let ed = app.person("Ed", "editor").await;
    let code = agree(&ed, &docs.id, "look").await;
    let first = exchange(&app, &docs.id, &code).await.expect(200).json();
    later(&app, 89 * DAY).await;
    let next = renew(&app, &docs.id, &token(&first, "refresh_token")).await;
    let next = next.expect(200).json();
    later(&app, 91 * DAY).await;
    let reply = renew(&app, &docs.id, &token(&next, "refresh_token")).await;
    assert_eq!(reply.expect(400).json()["error"], "invalid_grant");
    let list = ed.get("/connect").await.expect(200).json();
    assert_eq!(list["connections"], json!([]));
}

#[tokio::test]
async fn mistakes_of_an_app_wait_for_the_person_and_dangerous_links_go_nowhere() {
    let app = site().await;
    let docs = documents(|_| {}).await;
    let ed = app.person("Ed", "editor").await;
    let ask = async |query: String| ed.post("/connect/request", json!({ "query": query })).await;
    for (name, value, error) in [
        ("response_type", "token", "unsupported_response_type"),
        ("code_challenge", "", "invalid_request"),
        ("code_challenge", "short", "invalid_request"),
        ("code_challenge_method", "plain", "invalid_request"),
        ("code_challenge_method", "", "invalid_request"),
        ("resource", "https://other.test/mcp", "invalid_target"),
        ("resource", "http://localhost:4848", "invalid_target"),
    ] {
        // Opening the link leads nowhere by itself: anybody can describe an
        // app whose way back is a page that looks like this site.
        let query = request(&docs.id, &[(name, value)]);
        let shown = ask(query.clone()).await.expect(200).json();
        assert!(shown.get("redirect").is_none(), "{shown}");
        assert!(shown.get("levels").is_none(), "nothing to agree to");
        assert_eq!(shown["app"], "Claude Code");
        assert_eq!(shown["returnTo"], "127.0.0.1");
        assert!(shown["problem"].as_str().unwrap().len() > 60);
        // The person sends the answer the standard has for the app.
        let body = json!({ "query": query, "level": "look" });
        let pressed = ed.post("/connect/decision", body).await.expect(200).json();
        for to in [&shown["back"], &pressed["redirect"]] {
            let (to, pairs) = parts(to.as_str().unwrap());
            assert_eq!(to, BACK);
            assert_eq!(pairs["error"], error, "{name}={value}");
            assert_eq!(pairs["state"], "a state/with+signs");
            assert_eq!(pairs["iss"], "http://localhost:4848");
            assert!(!pairs.contains_key("code"));
        }
    }
    // An app that does not name the resource means the only one there is.
    ask(request(
        &docs.id,
        &[("resource", ""), ("state", ""), ("scope", "all")],
    ))
    .await
    .expect(200);
    for change in [
        ("client_id", ""),
        ("client_id", "claude"),
        ("client_id", "http://127.0.0.1:1/oauth/client.json"),
        ("redirect_uri", ""),
        ("redirect_uri", "https://evil.test/callback"),
        ("redirect_uri", "http://127.0.0.1:1/other"),
        ("redirect_uri", "javascript:alert(1)"),
    ] {
        for path in ["/connect/request", "/connect/decision"] {
            let mut body = json!({ "query": request(&docs.id, &[change]) });
            if path.ends_with("decision") {
                body["level"] = json!("look");
            }
            let reply = ed.post(path, body).await.expect(422).json();
            assert_eq!(reply["error"], "not_connectable", "{change:?}");
            assert!(reply["message"].as_str().unwrap().len() > 30);
            assert!(reply.get("redirect").is_none());
        }
    }
    let twice = format!("{}&state=2", request(&docs.id, &[]));
    ask(twice).await.expect(422);
    assert!(sqlx::query("SELECT 1 FROM ai_codes")
        .fetch_optional(&app.pool)
        .await
        .unwrap()
        .is_none());
}

/// Reading what an app says about itself can take seconds.
#[tokio::test]
async fn whoever_is_signed_out_while_an_app_is_looked_up_connects_nothing() {
    for (what, status) in [
        ("DELETE FROM sessions WHERE user_id = ?", 401),
        ("DELETE FROM users WHERE id = ?", 401),
        ("UPDATE users SET role = 'viewer' WHERE id = ?", 409),
    ] {
        let app = site().await;
        let docs = documents(|_| {}).await;
        let ed = app.person("Ed", "editor").await;
        let body = json!({ "query": request(&docs.id, &[]), "level": "suggest" });
        let slow = docs.gate.lock().await;
        let meanwhile = async {
            while docs.asked.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            let done = sqlx::query(what).bind(&ed.id).execute(&app.pool).await;
            assert_eq!(done.unwrap().rows_affected(), 1);
            drop(slow);
        };
        let (reply, ()) = tokio::join!(ed.post("/connect/decision", body), meanwhile);
        assert!(!reply.expect(status).text.contains("code="), "{what}");
        let codes: i64 = sqlx::query_scalar("SELECT count(*) FROM ai_codes")
            .fetch_one(&app.pool)
            .await
            .unwrap();
        assert_eq!(codes, 0, "{what}");
    }
}

#[tokio::test]
async fn a_person_can_say_no() {
    let app = site().await;
    let docs = documents(|_| {}).await;
    let ed = app.person("Ed", "editor").await;
    let body = json!({ "query": request(&docs.id, &[]) });
    let reply = ed.post("/connect/decision", body).await.expect(200).json();
    let (to, pairs) = parts(reply["redirect"].as_str().unwrap());
    assert_eq!(to, BACK);
    assert_eq!(pairs["error"], "access_denied");
    assert_eq!(pairs["iss"], "http://localhost:4848");
    assert_eq!(pairs["state"], "a state/with+signs");
}

#[tokio::test]
async fn nobody_gives_away_more_than_they_have() {
    let app = site().await;
    let docs = documents(|_| {}).await;
    for (role, most) in [
        ("viewer", 1),
        ("reviewer", 1),
        ("contributor", 2),
        ("editor", 3),
    ] {
        let person = app.person(role, role).await;
        for (place, level) in ["look", "suggest", "publish"].into_iter().enumerate() {
            let status = if place < most { 200 } else { 422 };
            let body = json!({ "query": request(&docs.id, &[]), "level": level });
            person.post("/connect/decision", body).await.expect(status);
            let body = json!({ "name": "Key", "level": level, "days": 90 });
            let status = if place < most { 201 } else { 422 };
            person.post("/connect/keys", body).await.expect(status);
        }
    }
    let nobody = Request::post("/api/editor/connect/decision")
        .header(header::HOST, "localhost:4848")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap();
    app.send(nobody).await.expect(403);
}

#[tokio::test]
async fn a_level_without_tools_is_not_offered() {
    // The tools that change something come later. Until then nobody is asked
    // to allow what does not exist.
    let app = App::with(|config| config.connect_test_allow_loopback = true).await;
    let owner = app.person("Olga", "owner").await;
    let levels = owner.get("/connect").await.expect(200).json()["levels"].clone();
    let real = super::super::tools::levels(TOOLS);
    assert_eq!(levels.as_array().unwrap().len(), real.len());
    for level in Level::ALL {
        let body = json!({ "name": "Key", "level": level, "days": 90 });
        let offered = real.iter().any(|(known, _)| *known == level);
        let status = if offered { 201 } else { 422 };
        owner.post("/connect/keys", body).await.expect(status);
    }
}

#[tokio::test]
async fn documents_that_cannot_be_used_are_explained() {
    let app = site().await;
    let ed = app.person("Ed", "editor").await;
    let ask = async |docs: &Documents| {
        let body = json!({ "query": request(&docs.id, &[]) });
        let reply = ed.post("/connect/request", body).await.expect(422);
        token(&reply.json(), "message")
    };
    let secret = documents(|d| d["token_endpoint_auth_method"] = json!("private_key_jwt")).await;
    assert!(ask(&secret).await.contains("Use a key for it instead"));
    let stranger = documents(|d| d["client_id"] = json!("https://claude.ai/client.json")).await;
    assert!(ask(&stranger).await.contains("no description"));
    let missing = documents_raw(404, "", |_| {}).await;
    assert!(ask(&missing).await.contains("no description"));
    // A second address could be one this server must not ask.
    let moved = documents_raw(302, "Location: http://127.0.0.1:1/\r\n", |_| {}).await;
    assert!(ask(&moved).await.contains("no description"));
    assert_eq!(moved.asked.load(Ordering::SeqCst), 1);
    let large = documents(|d| d["policy"] = json!("x".repeat(6_000))).await;
    assert!(ask(&large).await.contains("no description"));
}

#[tokio::test]
async fn nobody_can_keep_others_from_the_consent_page() {
    use std::time::{Duration, Instant};
    let app = site().await;
    let docs = documents(|_| {}).await;
    let slow = silent().await;
    let vi = app.person("Vi", "viewer").await;
    let ed = app.person("Ed", "editor").await;
    let ask = async |person: &Person, id: &str| {
        let body = json!({ "query": request(id, &[]) });
        let reply = person.post("/connect/request", body).await;
        let message = reply.json()["message"].as_str().map(str::to_owned);
        (reply.status.as_u16(), message.unwrap_or_default())
    };
    let ids: Vec<String> = (0..24).map(|n| format!("{slow}/{n}.json")).collect();
    let began = Instant::now();
    let flood = at_once(ids.iter().map(|id| ask(&vi, id)));
    let healthy = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        let began = Instant::now();
        let (status, _) = ask(&ed, &docs.id).await;
        (status, began.elapsed())
    };
    let (flood, (status, waited)) = tokio::join!(flood, healthy);
    assert_eq!(status, 200);
    assert!(waited < Duration::from_secs(1), "{waited:?}");
    // Only the last one of a person is under way. The others hear why.
    let replaced = flood
        .iter()
        .filter(|(_, why)| why.contains("another"))
        .count();
    assert_eq!(replaced, 9, "{flood:?}");
    // Each goes to a host the person chose, so there are only a few.
    let refused = flood.iter().filter(|(_, why)| why.contains("many apps"));
    assert_eq!(refused.count(), 14, "{flood:?}");
    assert!(
        began.elapsed() < Duration::from_secs(8),
        "{:?}",
        began.elapsed()
    );

    // What did not answer is not asked again at once, by nobody.
    let last = flood
        .iter()
        .position(|(_, why)| why.contains("did not answer"));
    let began = Instant::now();
    let (status, why) = ask(&ed, &ids[last.unwrap()]).await;
    assert!(status == 422 && why.contains("did not answer"), "{why}");
    assert!(began.elapsed() < Duration::from_secs(1));
}

#[tokio::test]
async fn replaced_requests_do_not_pile_up_lookups() {
    use crate::ai::names::waits;
    use std::time::{Duration, Instant};
    let app = site().await;
    let docs = documents(|_| {}).await;
    let vi = app.person("Vi", "viewer").await;
    let ed = app.person("Ed", "editor").await;
    let ask = async |person: &Person, id: &str| {
        let body = json!({ "query": request(id, &[]) });
        person.post("/connect/request", body).await.status.as_u16()
    };
    // Each has a host of its own, and the name servers do not answer.
    let ids: Vec<String> = (0..30)
        .map(|n| format!("https://{n}.connect.waits.test/app.json"))
        .collect();
    let flood = at_once(ids.iter().map(|id| ask(&vi, id)));
    let healthy = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let began = Instant::now();
        (ask(&ed, &docs.id).await, began.elapsed())
    };
    let (flood, (status, waited)) = tokio::join!(flood, healthy);
    assert!(flood.iter().all(|status| *status == 422), "{flood:?}");
    assert_eq!(status, 200);
    assert!(waited < Duration::from_secs(1), "{waited:?}");
    // The names of a person who gave up still have the threads they took.
    assert_eq!(waits::most("connect"), 1);
}

#[tokio::test]
async fn an_app_nobody_asked_is_not_blamed_and_stays_open_to_others() {
    use std::time::{Duration, Instant};
    let app = site().await;
    let docs = documents(|_| {}).await;
    let port = docs.id.split([':', '/']).nth(4).unwrap();
    let good = format!("https://here.blame.waits.test:{port}/app.json");
    let vi = app.person("Vi", "viewer").await;
    let ed = app.person("Ed", "editor").await;
    let ask = async |person: &Person, id: &str| {
        let body = json!({ "query": request(id, &[]) });
        let reply = person.post("/connect/request", body).await.expect(422);
        token(&reply.json(), "message")
    };
    let hang = |n| format!("https://long{n}.blame.waits.test/app.json");
    let mine = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        ask(&vi, &good).await
    };
    let (first, second) = (hang(1), hang(2));
    let (_, _, told) = tokio::join!(ask(&vi, &first), ask(&vi, &second), mine);
    assert!(told.contains("still looking up"), "{told}");
    assert_eq!(docs.asked.load(Ordering::SeqCst), 0);
    // It speaks another language than https, but now it was asked.
    let began = Instant::now();
    let told = ask(&ed, &good).await;
    assert!(told.contains("did not answer"), "{told}");
    assert_eq!(docs.asked.load(Ordering::SeqCst), 1);
    assert!(began.elapsed() < Duration::from_secs(1));
}

#[tokio::test]
async fn waiting_for_a_free_place_ends_with_an_explanation() {
    use std::time::{Duration, Instant};
    let app = site().await;
    let slow = silent().await;
    let mut people = Vec::new();
    for n in 0..20 {
        people.push(app.person(&format!("Vi {n}"), "viewer").await);
    }
    let began = Instant::now();
    let all = people.iter().enumerate().map(async |(n, person)| {
        let body = json!({ "query": request(&format!("{slow}/{n}.json"), &[]) });
        let reply = person.post("/connect/request", body).await.expect(422);
        token(&reply.json(), "message")
    });
    let all = at_once(all).await;
    assert!(
        began.elapsed() < Duration::from_secs(9),
        "{:?}",
        began.elapsed()
    );
    assert!(all.iter().any(|why| why.contains("did not answer")));
    assert!(all.iter().any(|why| why.contains("many apps")), "{all:?}");
}

#[tokio::test]
async fn a_person_with_too_many_connections_hears_it_before_leaving() {
    let app = site().await;
    let docs = documents(|_| {}).await;
    let ed = app.person("Ed", "editor").await;
    let query = request(&docs.id, &[]);
    let ask = async || {
        let body = json!({ "query": query });
        ed.post("/connect/request", body).await.expect(200).json()
    };
    assert_eq!(ask().await["full"], false);
    let code = agree(&ed, &docs.id, "look").await;
    for _ in 0..connections::MAX_PER_PERSON {
        key_of(&app, &ed.id, Level::Look).await;
    }
    assert_eq!(ask().await["full"], true);
    let agreed = json!({ "query": query, "level": "look" });
    let reply = ed.post("/connect/decision", agreed.clone()).await;
    let reply = reply.expect(422).json();
    assert!(reply["message"].as_str().unwrap().contains("50"), "{reply}");
    // Saying no works all the same.
    ed.post("/connect/decision", json!({ "query": query }))
        .await
        .expect(200);
    let body = json!({ "name": "One more", "level": "look", "days": 30 });
    let reply = ed.post("/connect/keys", body).await.expect(422);
    assert!(reply.json()["message"].as_str().unwrap().contains("50"));
    // Somebody filled the list between the answer and the app.
    let reply = exchange(&app, &docs.id, &code).await.expect(400);
    assert_eq!(reply.json()["error"], "invalid_grant");
    // A key that ended takes nobody's place.
    sqlx::query("UPDATE ai_connections SET expires_at = 1 WHERE rowid IN (SELECT rowid FROM ai_connections LIMIT 1)")
        .execute(&app.pool)
        .await
        .unwrap();
    assert_eq!(ask().await["full"], false);
    ed.post("/connect/decision", agreed).await.expect(200);
}

#[tokio::test]
async fn connecting_an_app_again_can_replace_what_it_had() {
    let app = site().await;
    let docs = documents(|_| {}).await;
    let other = documents(|d| d["client_name"] = json!("Another")).await;
    let ed = app.person("Ed", "editor").await;
    let vi = app.person("Vi", "viewer").await;
    let connect = async |person: &Person, id: &str, replace: bool| {
        let body = json!({ "query": request(id, &[]), "level": "look", "replace": replace });
        let reply = person.post("/connect/decision", body).await.expect(200);
        let code = parts(reply.json()["redirect"].as_str().unwrap()).1["code"].clone();
        let tokens = exchange(&app, id, &code).await.expect(200).json();
        token(&tokens, "access_token")
    };
    let ask = async || {
        let body = json!({ "query": request(&docs.id, &[]) });
        ed.post("/connect/request", body).await.expect(200).json()
    };
    assert_eq!(ask().await["same"], Value::Null);
    let of_vi = connect(&vi, &docs.id, false).await;
    let of_other = connect(&ed, &other.id, false).await;
    let first = connect(&ed, &docs.id, false).await;
    // It can run on two computers, so both may stay.
    let second = connect(&ed, &docs.id, false).await;
    assert!(works(&app, &first).await && works(&app, &second).await);
    let same = ask().await["same"].clone();
    assert_eq!(same["count"], 2);
    assert!(same["createdAt"].is_i64() && same["lastUsedAt"].is_i64());

    let third = connect(&ed, &docs.id, true).await;
    assert!(!works(&app, &first).await && !works(&app, &second).await);
    for kept in [&third, &of_other, &of_vi] {
        assert!(works(&app, kept).await);
    }
    assert_eq!(app.events("connection.replace").await.len(), 2);

    // Replacing makes the room it needs.
    for _ in 0..connections::MAX_PER_PERSON - 2 {
        key_of(&app, &ed.id, Level::Look).await;
    }
    assert_eq!(ask().await["full"], true);
    let fourth = connect(&ed, &docs.id, true).await;
    assert!(works(&app, &fourth).await && !works(&app, &third).await);
}

#[tokio::test]
async fn the_list_tells_connections_of_one_app_apart() {
    let app = site().await;
    let docs = documents(|_| {}).await;
    let ed = app.person("Ed", "editor").await;
    let code = agree(&ed, &docs.id, "look").await;
    exchange(&app, &docs.id, &code).await.expect(200);
    key_of(&app, &ed.id, Level::Look).await;
    let list = ed.get("/connect").await.expect(200).json();
    let find = |kind: &str| {
        let mut all = list["connections"].as_array().unwrap().iter();
        all.find(|one| one["kind"] == kind).unwrap().clone()
    };
    let line = find("app");
    assert!(line["createdAt"].is_i64());
    // Where it signed in says little for an app on somebody's computer. Where
    // its description came from says more.
    assert_eq!(line["host"], "127.0.0.1");
    assert_eq!(line["source"], "127.0.0.1");
    assert_eq!(find("key")["source"], "");
}
