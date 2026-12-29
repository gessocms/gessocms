//! A whole application over an in-memory database, for tests that act as
//! several people.

use crate::http::AppState;
use axum::body::Body;
use axum::http::{header, HeaderMap, Method, Request, StatusCode};
use axum::Router;
use gesso_core::content::new_id;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;
use tower::ServiceExt;

/// Id of the one site every [`App`] starts with.
pub const SITE: &str = "01HSTVD10AAAAAAAAAAAAAAAAA";

pub struct App {
    pub pool: sqlx::SqlitePool,
    pub state: AppState,
    router: Router,
    csrf: String,
}

/// Steps of SQLite on all connections of an application, in units of [`EVERY`].
/// They are the same on every machine, unlike time.
#[derive(Clone, Default)]
pub struct Steps(Arc<AtomicUsize>, Arc<AtomicUsize>);

const EVERY: i32 = 5;

impl Steps {
    async fn count(self, conn: &mut sqlx::SqliteConnection) -> Result<(), sqlx::Error> {
        let mut handle = conn.lock_handle().await?;
        handle.set_progress_handler(EVERY, move || {
            self.0.fetch_add(1, Ordering::Relaxed);
            true
        });
        Ok(())
    }

    /// Those since the last call.
    pub fn take(&self) -> usize {
        self.0.swap(0, Ordering::Relaxed)
    }

    /// How often somebody took a connection since the last call. Each time wakes
    /// threads up several times.
    pub fn visits(&self) -> usize {
        self.1.swap(0, Ordering::Relaxed)
    }
}

/// One signed-in person.
pub struct Person {
    pub id: String,
    cookie: String,
    csrf: String,
    router: Router,
    origin: String,
}

pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub text: String,
}

impl Reply {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap_or(Value::Null)
    }

    /// Fail with the response body when the status is not the expected one.
    #[track_caller]
    pub fn expect(self, status: u16) -> Self {
        assert_eq!(self.status.as_u16(), status, "{}", self.text);
        self
    }
}

impl App {
    /// One site, [`SITE`], and nobody signed in.
    pub async fn new() -> Self {
        Self::with(|_| {}).await
    }

    pub async fn with(change: impl FnOnce(&mut crate::config::Config)) -> Self {
        Self::over(crate::http::test_pool().await, change).await
    }

    /// Over a database in a file, with as many connections as a server has.
    pub async fn on_disk(
        dir: &std::path::Path,
        change: impl FnOnce(&mut crate::config::Config),
    ) -> Self {
        let url = format!("sqlite://{}?mode=rwc", dir.join("gesso.db").display());
        Self::over(gesso_db::connect(&url).await.unwrap(), change).await
    }

    /// Over a database in a file, with the work that SQLite does for it.
    pub async fn counted(dir: &std::path::Path) -> (Self, Steps) {
        let url = format!("sqlite://{}?mode=rwc", dir.join("gesso.db").display());
        gesso_db::connect(&url).await.unwrap().close().await;
        let steps = Steps::default();
        let [first, again] = [steps.clone(), steps.clone()];
        let pool = sqlx::sqlite::SqlitePoolOptions::new()
            .max_connections(5)
            .after_connect(move |conn, _| Box::pin(first.clone().count(conn)))
            // A query that can be stopped takes the handler for itself.
            .before_acquire(move |conn, _| {
                let steps = again.clone();
                steps.1.fetch_add(1, Ordering::Relaxed);
                Box::pin(async move { steps.count(conn).await.map(|()| true) })
            })
            .connect(&url)
            .await
            .unwrap();
        // A connection reads the schema once. When it opens is chance, so all
        // of them do it before anything is counted.
        let mut all = Vec::new();
        for _ in 0..5 {
            let mut conn = pool.acquire().await.unwrap();
            sqlx::query("SELECT 1 FROM sites")
                .fetch_all(&mut *conn)
                .await
                .unwrap();
            all.push(conn);
        }
        drop(all);
        (Self::over(pool, |_| {}).await, steps)
    }

    async fn over(pool: sqlx::SqlitePool, change: impl FnOnce(&mut crate::config::Config)) -> Self {
        sqlx::query(
            "INSERT INTO sites (id, name, domain, created_at) VALUES (?, 'Studio', 'studio.test', 0)",
        )
        .bind(SITE)
        .execute(&pool)
        .await
        .unwrap();
        let mut config = crate::config::test_config();
        // Exports write here. Tests must not share the folder.
        config.data_dir = std::env::temp_dir().join(format!("gesso-app-{}", new_id()));
        config.public_dir = None;
        change(&mut config);
        let state = AppState::new(&config, pool.clone());
        let router = crate::http::app_for_test(state.clone());
        let page = router
            .clone()
            .oneshot(Request::get("/editor/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let csrf = page
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .find_map(|value| value.strip_prefix("gesso_csrf="))
            .and_then(|value| value.split(';').next())
            .unwrap()
            .to_owned();
        Self {
            pool,
            state,
            router,
            csrf,
        }
    }

    /// The same application with something else in its shared state.
    pub fn changed(mut self, change: impl FnOnce(&mut AppState)) -> Self {
        change(&mut self.state);
        self.router = crate::http::app_for_test(self.state.clone());
        self
    }

    /// Send a request as it is, from somebody who is not signed in.
    pub async fn send(&self, request: Request<Body>) -> Reply {
        reply(&self.router, request).await
    }

    /// Answer over the network, as `config.origin` says.
    pub fn serve(&self, listener: tokio::net::TcpListener) -> tokio::task::JoinHandle<()> {
        let router = self.router.clone();
        let service = router.into_make_service_with_connect_info::<std::net::SocketAddr>();
        tokio::spawn(async move { axum::serve(listener, service).await.unwrap() })
    }

    /// A second server over the same database, as after a restart.
    pub fn restart(&self) -> AppState {
        AppState::new(&self.state.config, self.pool.clone())
    }

    /// Wait for a rebuild after the first `before`, and until none runs.
    pub async fn rebuilt(&self, before: u64) {
        let rebuild = &self.state.rebuild;
        let waited = async {
            while rebuild.asked() <= before || rebuild.is_running() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let waited = tokio::time::timeout(Duration::from_secs(20), waited).await;
        waited.expect("nobody asked for a rebuild");
    }

    /// What visitors get is what building the whole site again would give. A
    /// large publish is answered before its last files and the record of them
    /// are there, so this looks at what is there at its end.
    pub async fn same_as_a_full_build(&self) {
        self.state.rebuild.idle().await;
        nothing_astray(&self.pool).await;
        let out = tempfile::tempdir().unwrap();
        let to = out.path().join("site");
        let request = crate::publish::PublishRequest {
            out: &to,
            site: None,
            base_url: None,
            default_url: None,
            pretty: false,
            protected: vec![],
            media_dir: Some(self.state.media.dir.clone()),
            incremental: false,
            max_bytes: None,
        };
        crate::publish::publish_site(&self.pool, request)
            .await
            .unwrap();
        let (live, full) = (all_files(&self.state.public_dir), all_files(&to));
        let names =
            |files: &BTreeMap<String, Vec<u8>>| -> Vec<String> { files.keys().cloned().collect() };
        assert_eq!(names(&live), names(&full));
        for (name, bytes) in &full {
            assert!(live[name] == *bytes, "{name} differs from a full build");
        }
    }

    /// A visitor's POST of a form body.
    pub async fn submit(&self, path: &str, body: &str) -> StatusCode {
        let origin = "http://localhost:4848";
        self.visit(Method::POST, path, body, origin).await.status
    }

    /// What a visitor gets who comes from `origin`.
    pub async fn visit(&self, method: Method, path: &str, body: &str, origin: &str) -> Reply {
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, origin)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(Body::from(body.to_owned()))
            .unwrap();
        reply(&self.router, request).await
    }

    /// A visitor who typed the address `https://{name}{path}`.
    pub async fn come_by(&self, name: &str, path: &str) -> Reply {
        let request = Request::builder()
            .uri(path)
            .header(header::HOST, name)
            .body(Body::empty())
            .unwrap();
        reply(&self.router, request).await
    }

    /// Add someone named `name` and sign them in.
    pub async fn person(&self, name: &str, role: &str) -> Person {
        let session = crate::auth::test_session(&self.pool, name, role).await;
        let id = sqlx::query_scalar("SELECT id FROM users WHERE name = ?")
            .bind(name)
            .fetch_one(&self.pool)
            .await
            .unwrap();
        Person {
            id,
            cookie: format!("{session}; gesso_csrf={}", self.csrf),
            csrf: self.csrf.clone(),
            router: self.router.clone(),
            origin: self.state.config.origin.clone(),
        }
    }

    /// Like [`App::person`], with a role of the site's own that holds this and
    /// counts in these places, or everywhere.
    pub async fn with_role(&self, name: &str, holds: Value, places: Option<Value>) -> Person {
        let person = self.person(name, "viewer").await;
        let role = json!({ "name": format!("{name}'s"), "holds": holds,
                           "reach": if places.is_some() { "person" } else { "everywhere" } });
        let boss = format!("the boss of {name}");
        let boss = self.person(&boss, "owner").await;
        let made = boss.post("/api/auth/roles", role).await.expect(200).json();
        let given = json!({ "role": "custom", "roleId": made["id"], "places": places });
        let path = format!("/api/auth/users/{}", person.id);
        boss.patch(&path, given).await.expect(200);
        boss.delete(&format!("/api/auth/users/{}", boss.id)).await;
        person
    }

    /// A draft page nobody has edited yet.
    pub async fn page(&self, slug: &str) -> String {
        let id = new_id();
        let tree = json!({"id": new_id(), "kind": "root", "children": []});
        sqlx::query(
            "INSERT INTO pages (id, site_id, slug, title, tree_json, seo_json, updated_at)
             VALUES (?, ?, ?, ?, ?, '{}', 1)",
        )
        .bind(&id)
        .bind(SITE)
        .bind(slug)
        .bind(slug)
        .bind(tree.to_string())
        .execute(&self.pool)
        .await
        .unwrap();
        id
    }

    /// Audit rows whose event matches a `LIKE` pattern, oldest first, as
    /// `event`, actor name and detail.
    pub async fn audit(&self, like: &str) -> Vec<(String, Option<String>, Option<String>)> {
        sqlx::query_as(
            "SELECT a.event, u.name, a.detail FROM audit_log a
             LEFT JOIN users u ON u.id = a.actor WHERE a.event LIKE ? ORDER BY a.id",
        )
        .bind(like)
        .fetch_all(&self.pool)
        .await
        .unwrap()
    }

    pub async fn events(&self, like: &str) -> Vec<String> {
        self.audit(like)
            .await
            .into_iter()
            .map(|row| row.0)
            .collect()
    }
}

/// The short values of all items are those of the items, and so is what they
/// point at.
pub async fn nothing_astray(pool: &sqlx::SqlitePool) {
    let astray: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM (SELECT * FROM live_items EXCEPT SELECT * FROM live_items_now))
              + (SELECT count(*) FROM (SELECT * FROM live_items_now EXCEPT SELECT * FROM live_items))
              + (SELECT count(*) FROM (SELECT * FROM live_links EXCEPT SELECT * FROM live_links_now))
              + (SELECT count(*) FROM (SELECT * FROM live_links_now EXCEPT SELECT * FROM live_links))
              + (SELECT count(*) FROM (SELECT * FROM draft_items EXCEPT SELECT * FROM draft_items_now))
              + (SELECT count(*) FROM (SELECT * FROM draft_items_now EXCEPT SELECT * FROM draft_items))",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(astray, 0, "a list would show what an item no longer says");
}

/// Wait for all of these, which run at the same time.
pub async fn at_once<F: Future>(calls: impl IntoIterator<Item = F>) -> Vec<F::Output> {
    let mut calls: Vec<_> = calls
        .into_iter()
        .map(|call| (Box::pin(call), None))
        .collect();
    std::future::poll_fn(|cx| {
        for (call, done) in &mut calls {
            if done.is_none() {
                if let Poll::Ready(found) = call.as_mut().poll(cx) {
                    *done = Some(found);
                }
            }
        }
        match calls.iter().all(|(_, done)| done.is_some()) {
            true => Poll::Ready(()),
            false => Poll::Pending,
        }
    })
    .await;
    calls.into_iter().filter_map(|(_, done)| done).collect()
}

async fn reply(router: &Router, request: Request<Body>) -> Reply {
    let response = router.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, 8 << 20).await.unwrap();
    Reply {
        status: parts.status,
        headers: parts.headers,
        text: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.state.config.data_dir);
    }
}

impl Person {
    /// `path` is below `/api/editor` unless it names another API. In it,
    /// `/sites/s` stands for the test site.
    pub async fn call(&self, method: Method, path: &str, body: Value) -> Reply {
        self.call_with(method, path, body, &[]).await
    }

    pub async fn call_with(
        &self,
        method: Method,
        path: &str,
        body: Value,
        extra: &[(&'static str, &str)],
    ) -> Reply {
        let uri = if path.starts_with("/api/") || path == "/graphql" {
            path.to_owned()
        } else {
            match path.strip_prefix("/sites/s") {
                Some(rest) if rest.is_empty() || rest.starts_with('/') => {
                    format!("/api/editor/sites/{SITE}{rest}")
                }
                _ => format!("/api/editor{path}"),
            }
        };
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, self.origin.trim_start_matches("http://"))
            .header(header::ORIGIN, &self.origin)
            .header(header::COOKIE, &self.cookie)
            .header("x-csrf-token", &self.csrf);
        for (name, value) in extra {
            request = request.header(*name, *value);
        }
        let body = if body.is_null() {
            Body::empty()
        } else {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(body.to_string())
        };
        self.send(request.body(body).unwrap()).await
    }

    async fn send(&self, request: Request<Body>) -> Reply {
        reply(&self.router, request).await
    }

    /// What is at an address outside of any API.
    pub async fn whole(&self, uri: &str) -> Reply {
        let nothing = Body::empty();
        self.send_body(Method::GET, uri, "text/plain", nothing)
            .await
    }

    /// An answer that goes on for as long as somebody listens.
    pub async fn listen(&self, path: &str) -> (StatusCode, axum::body::BodyDataStream) {
        let request = Request::builder()
            .uri(format!("/api/editor{path}"))
            .header(header::HOST, "localhost:4848")
            .header(header::COOKIE, &self.cookie);
        let request = request.body(Body::empty()).unwrap();
        let answer = self.router.clone().oneshot(request).await.unwrap();
        (answer.status(), answer.into_body().into_data_stream())
    }

    /// What the door says to this person, without what is behind it.
    pub async fn knock(&self, method: Method, uri: &str) -> Reply {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, "http://localhost:4848")
            .header(header::COOKIE, &self.cookie)
            .header("x-csrf-token", &self.csrf)
            .extension(crate::auth::JustKnocks);
        self.send(request.body(Body::empty()).unwrap()).await
    }

    /// The bytes that `path` answers with, such as a download.
    pub async fn bytes(&self, path: &str) -> Vec<u8> {
        let request = Request::get(format!("/api/editor{path}"))
            .header(header::HOST, "localhost:4848")
            .header(header::COOKIE, &self.cookie)
            .body(Body::empty())
            .unwrap();
        let reply = self.router.clone().oneshot(request).await.unwrap();
        assert_eq!(reply.status(), StatusCode::OK);
        let all = axum::body::to_bytes(reply.into_body(), usize::MAX).await;
        all.unwrap().to_vec()
    }

    /// Every address of the application with the methods it takes.
    pub async fn addresses(&self) -> BTreeMap<String, String> {
        crate::demo::addresses(self.router.clone(), &self.cookie).await
    }

    /// Any body, to the whole address `uri`.
    pub async fn send_body(&self, method: Method, uri: &str, kind: &str, body: Body) -> Reply {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, "http://localhost:4848")
            .header(header::COOKIE, &self.cookie)
            .header("x-csrf-token", &self.csrf)
            .header(header::CONTENT_TYPE, kind)
            .body(body);
        self.send(request.unwrap()).await
    }

    /// Upload a small image of this shade and return its library entry.
    pub async fn upload(&self, shade: u8) -> Value {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(40, 40, image::Rgb([shade; 3]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let png = png.into_inner();
        let sent = self.send_file("/media", "a.png", &png, &[]).await;
        sent.expect(201).json()
    }

    /// Send a form with a file and more fields to an upload route.
    pub async fn send_file(
        &self,
        path: &str,
        name: &str,
        bytes: &[u8],
        fields: &[(&str, &str)],
    ) -> Reply {
        let mut body = Vec::new();
        for (key, value) in fields {
            let part = format!(
                "--cut\r\nContent-Disposition: form-data; name=\"{key}\"\r\n\r\n{value}\r\n"
            );
            body.extend(part.into_bytes());
        }
        let head = format!(
            "--cut\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\n\
             Content-Type: application/octet-stream\r\n\r\n"
        );
        body.extend(head.into_bytes());
        body.extend(bytes);
        body.extend(b"\r\n--cut--\r\n");
        let path = match path.strip_prefix("/sites/s/") {
            Some(rest) => format!("/sites/{SITE}/{rest}"),
            None => path.to_owned(),
        };
        let request = Request::post(format!("/api/editor{path}"))
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, "http://localhost:4848")
            .header(header::COOKIE, &self.cookie)
            .header("x-csrf-token", &self.csrf)
            .header(header::CONTENT_TYPE, "multipart/form-data; boundary=cut")
            .body(Body::from(body));
        self.send(request.unwrap()).await
    }

    pub async fn get(&self, path: &str) -> Reply {
        self.call(Method::GET, path, Value::Null).await
    }

    pub async fn post(&self, path: &str, body: Value) -> Reply {
        self.call(Method::POST, path, body).await
    }

    /// The token that the checks of a page or an item answer with.
    pub async fn seen(&self, of: &str) -> Value {
        let checks = self.get(&format!("{of}/checks")).await.expect(200);
        checks.json()["seen"].clone()
    }

    /// Publish a page or an item as the panel does, after a look at the checks.
    pub async fn publish(&self, of: &str) -> Reply {
        let seen = json!({ "seen": self.seen(of).await });
        self.post(&format!("{of}/publish"), seen).await
    }

    pub async fn patch(&self, path: &str, body: Value) -> Reply {
        self.call(Method::PATCH, path, body).await
    }

    pub async fn put(&self, path: &str, body: Value) -> Reply {
        self.call(Method::PUT, path, body).await
    }

    pub async fn delete(&self, path: &str) -> Reply {
        self.call(Method::DELETE, path, Value::Null).await
    }
}

fn all_files(dir: &std::path::Path) -> BTreeMap<String, Vec<u8>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(dir).unwrap().display().to_string();
                found.insert(name, std::fs::read(&path).unwrap());
            }
        }
    }
    found
}

/// A mail server on this machine that takes everything, and what it got.
pub async fn letter_box() -> (u16, tokio::sync::mpsc::UnboundedReceiver<String>) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tell, told) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let tell = tell.clone();
            tokio::spawn(async move {
                let mut io = BufReader::new(stream);
                let mut answer = "220 hi";
                let mut letter = None::<String>;
                loop {
                    if !answer.is_empty() {
                        let line = format!("{answer}\r\n");
                        io.get_mut().write_all(line.as_bytes()).await.unwrap();
                    }
                    let mut line = String::new();
                    if io.read_line(&mut line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    answer = match (&mut letter, line.trim_end()) {
                        (Some(_), ".") => {
                            let _ = tell.send(letter.take().unwrap_or_default());
                            "250 queued"
                        }
                        (Some(text), more) => {
                            text.push_str(more);
                            text.push('\n');
                            ""
                        }
                        (None, "DATA") => {
                            letter = Some(String::new());
                            "354 go"
                        }
                        _ => "250 ok",
                    };
                }
            });
        }
    });
    (port, told)
}

/// Settings of a server that sends its mail to such a letter box.
pub fn mail_to(port: u16) -> crate::host::HostConfig {
    crate::host::HostConfig {
        mail_from: Some("post@host.test".into()),
        smtp_host: Some("127.0.0.1".into()),
        smtp_port: port,
        smtp_plain: true,
        ..Default::default()
    }
}
