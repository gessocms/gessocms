//! Signing in with Safari to a Gesso on the same computer.
//!
//! The cookies of a session are named `__Host-…` and marked `Secure`. Chrome
//! and Firefox keep such a cookie from `http://localhost`, Safari drops it, so
//! nobody could sign in there. For Safari, and only while Gesso itself is at a
//! plain http address of this computer, they go out under their plain names
//! and come back under the real ones. Everywhere else nothing changes, and a
//! cookie with a plain name counts for nothing.

use super::security::{is_loopback_host, origin_host, without_port};
use axum::extract::Request;
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;

const PREFIX: &str = "__Host-";
const NAMES: [&str; 3] = ["gesso_session", "gesso_browser", "gesso_sso"];

/// Whether people reach this Gesso over plain http, on this computer only.
pub(super) fn needed(origin: &str) -> bool {
    origin.starts_with("http://") && origin_host(origin).is_some_and(is_loopback_host)
}

pub(super) async fn cookies(mut req: Request, next: Next) -> Response {
    if !is_safari_here(req.headers()) {
        return next.run(req).await;
    }
    let sent: Vec<_> = req.headers().get_all(header::COOKIE).iter().collect();
    let real: Vec<_> = sent.into_iter().map(|value| rewrite(value, real)).collect();
    put(req.headers_mut(), header::COOKIE, real);
    let mut res = next.run(req).await;
    let set: Vec<_> = res.headers().get_all(header::SET_COOKIE).iter().collect();
    let plain: Vec<_> = set.into_iter().map(|value| rewrite(value, plain)).collect();
    put(res.headers_mut(), header::SET_COOKIE, plain);
    res
}

/// Every browser on WebKit; Chrome and Edge name WebKit too, and themselves.
fn is_safari_here(headers: &HeaderMap) -> bool {
    let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
    let agent = text(header::USER_AGENT).unwrap_or_default();
    agent.contains("AppleWebKit/")
        && !agent.contains("Chrome/")
        && text(header::HOST).is_some_and(|host| is_loopback_host(without_port(host)))
}

fn put(headers: &mut HeaderMap, name: header::HeaderName, values: Vec<HeaderValue>) {
    headers.remove(&name);
    for value in values {
        headers.append(&name, value);
    }
}

fn rewrite(value: &HeaderValue, change: fn(&str) -> Option<String>) -> HeaderValue {
    let changed = value.to_str().ok().and_then(change);
    changed
        .and_then(|text| text.parse().ok())
        .unwrap_or_else(|| value.clone())
}

fn is_ours(cookie: &str) -> bool {
    cookie
        .split_once('=')
        .is_some_and(|(name, _)| NAMES.contains(&name))
}

/// What the browser sends, with the names the rest of Gesso reads.
fn real(sent: &str) -> Option<String> {
    let all = sent.split(';').map(str::trim);
    let named = all.map(|one| match is_ours(one) {
        true => format!("{PREFIX}{one}"),
        false => one.to_owned(),
    });
    Some(named.collect::<Vec<_>>().join("; "))
}

/// What Gesso sets, as Safari keeps it.
fn plain(set: &str) -> Option<String> {
    let set = set.strip_prefix(PREFIX).filter(|set| is_ours(set))?;
    Some(set.replace("; Secure", ""))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;
    use axum::Router;
    use tower::ServiceExt;

    const SAFARI: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15";
    const CHROME: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";

    /// The cookie the server read, and the two it set.
    async fn visit(agent: &str, host: &str, cookie: &str) -> (String, Vec<String>) {
        let app = Router::new()
            .route(
                "/",
                get(|headers: HeaderMap| async move {
                    let read = headers[header::COOKIE].to_str().unwrap().to_owned();
                    let mut res = Response::new(axum::body::Body::from(read));
                    for set in [
                        "__Host-gesso_session=t; Path=/; Max-Age=9; Secure; HttpOnly; SameSite=Lax",
                        "gesso_csrf=c; Path=/; SameSite=Lax",
                    ] {
                        let set = HeaderValue::from_static(set);
                        res.headers_mut().append(header::SET_COOKIE, set);
                    }
                    res
                }),
            )
            .layer(axum::middleware::from_fn(cookies));
        let req = Request::builder()
            .uri("/")
            .header(header::USER_AGENT, agent)
            .header(header::HOST, host)
            .header(header::COOKIE, cookie);
        let res = app
            .oneshot(req.body(axum::body::Body::empty()).unwrap())
            .await
            .unwrap();
        let all = res.headers().get_all(header::SET_COOKIE).iter();
        let set = all.map(|v| v.to_str().unwrap().to_owned()).collect();
        let body = axum::body::to_bytes(res.into_body(), 9999).await.unwrap();
        (String::from_utf8(body.to_vec()).unwrap(), set)
    }

    #[tokio::test]
    async fn safari_on_this_computer_keeps_its_session() {
        let sent = "gesso_csrf=c; gesso_session=t; gesso_browser=b";
        let (read, set) = visit(SAFARI, "localhost:4848", sent).await;
        assert_eq!(
            read,
            "gesso_csrf=c; __Host-gesso_session=t; __Host-gesso_browser=b"
        );
        assert_eq!(
            set,
            [
                "gesso_session=t; Path=/; Max-Age=9; HttpOnly; SameSite=Lax",
                "gesso_csrf=c; Path=/; SameSite=Lax"
            ]
        );
    }

    #[tokio::test]
    async fn nobody_else_gets_or_uses_a_plain_name() {
        for (agent, host) in [(CHROME, "localhost:4848"), (SAFARI, "example.com")] {
            let (read, set) = visit(agent, host, "gesso_session=t").await;
            assert_eq!(read, "gesso_session=t");
            assert!(set[0].starts_with("__Host-gesso_session=t;") && set[0].contains("; Secure"));
        }
    }

    #[test]
    fn only_a_plain_address_of_this_computer_needs_it() {
        assert!(needed("http://localhost:4848") && needed("http://127.0.0.1"));
        assert!(needed("http://[::1]:4848"));
        assert!(!needed("https://localhost:4848") && !needed("https://cms.example.com"));
        assert!(!needed("http://192.168.0.7:4848"));
    }
}
