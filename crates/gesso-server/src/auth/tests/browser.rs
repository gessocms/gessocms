//! A client that keeps every cookie, as a browser does.

use super::*;
use std::collections::BTreeMap;

const CSRF: &str = "gesso_csrf";

#[derive(Clone)]
pub(super) struct Browser {
    app: Router,
    pub(super) cookies: BTreeMap<String, String>,
    ip: IpAddr,
    /// A tab that nobody touches.
    pub(super) alone: bool,
    pub(super) setup_token: Option<String>,
}

impl Browser {
    pub(super) fn new(env: &Env, ip: &str) -> Self {
        Self {
            app: env.app.clone(),
            cookies: BTreeMap::new(),
            ip: ip.parse().unwrap(),
            alone: false,
            setup_token: None,
        }
    }

    pub(super) async fn call(&mut self, method: Method, uri: &str, body: Option<Value>) -> Reply {
        let body = body.map(|b| ("application/json", b.to_string().into_bytes()));
        let (status, headers, bytes) = self.send(method, uri, body).await;
        Reply {
            status,
            headers,
            body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        }
    }

    pub(super) async fn send(
        &mut self,
        method: Method,
        uri: &str,
        body: Option<(&str, Vec<u8>)>,
    ) -> (StatusCode, HeaderMap, Vec<u8>) {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, ORIGIN)
            .header(header::USER_AGENT, "Macintosh Chrome/1");
        let jar: Vec<String> = self
            .cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        if !jar.is_empty() {
            req = req.header(header::COOKIE, jar.join("; "));
        }
        if let Some(token) = self.cookies.get(CSRF) {
            req = req.header("x-csrf-token", token);
        }
        if let Some(token) = &self.setup_token {
            req = req.header("x-gesso-setup-token", token);
        }
        if !self.alone {
            req = req.header("x-gesso-in-use", "1");
        }
        let body = match body {
            Some((kind, bytes)) => {
                req = req.header(header::CONTENT_TYPE, kind);
                Body::from(bytes)
            }
            None => Body::empty(),
        };
        let mut req = req.body(body).unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::new(self.ip, 50_000)));
        let res = self.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let headers = res.headers().clone();
        for set in headers.get_all(header::SET_COOKIE) {
            let set = set.to_str().unwrap();
            let (name, value) = set.split(';').next().unwrap().split_once('=').unwrap();
            for must in ["Secure", "HttpOnly", "SameSite=Lax", "Path=/"] {
                // The page itself reads the other one.
                assert!(name == CSRF || set.contains(must), "{set}");
            }
            assert!((name == CSRF || name.starts_with("__Host-")) && !set.contains("Domain"));
            if set.contains("Max-Age=0") {
                self.cookies.remove(name);
            } else {
                self.cookies.insert(name.to_owned(), value.to_owned());
            }
        }
        let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        (status, headers, bytes.to_vec())
    }

    pub(super) async fn get(&mut self, uri: &str) -> Reply {
        self.call(Method::GET, uri, None).await
    }

    pub(super) async fn post(&mut self, uri: &str, body: Value) -> Reply {
        self.call(Method::POST, uri, Some(body)).await
    }

    pub(super) async fn put(&mut self, uri: &str, body: Value) -> Reply {
        self.call(Method::PUT, uri, Some(body)).await
    }

    pub(super) async fn set_up(&mut self, email: &str, password: &str) {
        let body = json!({ "name": "Owner", "email": email, "password": password });
        // Only this computer creates an owner without the setup token.
        let ip = std::mem::replace(&mut self.ip, "127.0.0.1".parse().unwrap());
        let done = self.post("/api/auth/setup", body).await;
        self.ip = ip;
        assert_eq!(done.status, StatusCode::OK, "{:?}", done.body);
    }

    pub(super) async fn sign_in(&mut self, email: &str, password: &str) -> Reply {
        let body = json!({ "email": email, "password": password });
        self.post("/api/auth/password/login", body).await
    }

    pub(super) async fn is_in(&mut self) -> bool {
        self.get("/api/auth/me").await.status == StatusCode::OK
    }
}

/// Somebody who joins with an invitation and a password.
pub(super) async fn member(
    env: &Env,
    owner: &mut Browser,
    role: &str,
    name: &str,
    password: &str,
) -> (Browser, String) {
    let made = owner
        .post("/api/auth/invites", json!({ "role": role }))
        .await;
    assert_eq!(made.status, StatusCode::OK, "{:?}", made.body);
    let mut guest = Browser::new(env, "10.0.0.9");
    guest.get("/editor/").await;
    let joined = guest
        .post(
            "/api/auth/invite/accept",
            json!({
                "token": made.body["token"], "name": name,
                "email": format!("{}@example.test", name.to_lowercase()), "password": password,
            }),
        )
        .await;
    assert_eq!(joined.status, StatusCode::OK, "{:?}", joined.body);
    let id = joined.body["user"]["id"].as_str().unwrap().to_owned();
    (guest, id)
}
