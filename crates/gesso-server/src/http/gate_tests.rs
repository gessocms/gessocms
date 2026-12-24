//! Other websites must not use up what a visitor needs here, through any
//! address, and must keep what they are allowed to have.

use super::*;
use crate::config::test_config;
use crate::http::{app_for_test, test_pool, AppState};
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use axum::Router;
use std::collections::BTreeSet;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use tower::ServiceExt;

const OWN: &str = "http://localhost:4848";
const EVIL: &str = "https://evil.test";
const METHODS: [Method; 8] = [
    Method::GET,
    Method::HEAD,
    Method::POST,
    Method::PUT,
    Method::PATCH,
    Method::DELETE,
    Method::OPTIONS,
    Method::TRACE,
];

type Head = &'static [(&'static str, &'static str)];

/// What a browser says about a request a page of another website caused, for
/// each way a page has.
const FOREIGN: &[(&str, Head)] = &[
    (
        "picture",
        &[
            ("sec-fetch-site", "cross-site"),
            ("sec-fetch-mode", "no-cors"),
            ("sec-fetch-dest", "image"),
        ],
    ),
    (
        "script",
        &[
            ("sec-fetch-site", "cross-site"),
            ("sec-fetch-mode", "no-cors"),
            ("sec-fetch-dest", "script"),
        ],
    ),
    (
        "frame",
        &[
            ("sec-fetch-site", "cross-site"),
            ("sec-fetch-mode", "navigate"),
            ("sec-fetch-dest", "iframe"),
        ],
    ),
    (
        "form in a frame",
        &[
            ("sec-fetch-site", "cross-site"),
            ("sec-fetch-mode", "navigate"),
            ("sec-fetch-dest", "iframe"),
            ("origin", EVIL),
        ],
    ),
    (
        "fetch without CORS",
        &[
            ("sec-fetch-site", "cross-site"),
            ("sec-fetch-mode", "no-cors"),
            ("sec-fetch-dest", "empty"),
            ("origin", EVIL),
        ],
    ),
    (
        "fetch with CORS",
        &[
            ("sec-fetch-site", "cross-site"),
            ("sec-fetch-mode", "cors"),
            ("sec-fetch-dest", "empty"),
            ("origin", EVIL),
        ],
    ),
    (
        "a sister host",
        &[
            ("sec-fetch-site", "same-site"),
            ("sec-fetch-mode", "cors"),
            ("sec-fetch-dest", "empty"),
            ("origin", EVIL),
        ],
    ),
    (
        "page in a sandbox",
        &[
            ("sec-fetch-site", "cross-site"),
            ("sec-fetch-mode", "cors"),
            ("sec-fetch-dest", "script"),
            ("origin", "null"),
        ],
    ),
    (
        "prefetch",
        &[
            ("sec-fetch-site", "cross-site"),
            ("sec-fetch-mode", "no-cors"),
            ("sec-fetch-dest", "empty"),
            ("sec-purpose", "prefetch"),
        ],
    ),
    (
        "speculation rules",
        &[
            ("sec-fetch-site", "none"),
            ("sec-fetch-mode", "navigate"),
            ("sec-fetch-dest", "document"),
            ("sec-purpose", "prefetch;prerender"),
        ],
    ),
    (
        "older prefetch",
        &[
            ("sec-fetch-site", "cross-site"),
            ("sec-fetch-mode", "navigate"),
            ("sec-fetch-dest", "document"),
            ("purpose", "prefetch"),
        ],
    ),
    (
        "socket",
        &[
            ("origin", EVIL),
            ("upgrade", "websocket"),
            ("connection", "upgrade"),
        ],
    ),
    ("form in an old browser", &[("origin", EVIL)]),
    ("sandbox in an old browser", &[("origin", "null")]),
];

/// A link, a pop-up, and a form that opens a page.
const OPENED: Head = &[
    ("sec-fetch-site", "cross-site"),
    ("sec-fetch-mode", "navigate"),
    ("sec-fetch-dest", "document"),
];
const HERE: Head = &[("sec-fetch-site", "same-origin")];

fn headers(all: &[(&'static str, &'static str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    map.insert(header::HOST, "localhost:4848".parse().unwrap());
    for (name, value) in all {
        map.insert(*name, value.parse().unwrap());
    }
    map
}

fn ask(method: &Method, path: &str, all: Head) -> (Source, Verdict) {
    let headers = headers(all);
    let source = source(&headers, OWN);
    let uri = path.parse().unwrap();
    (source, decide(method, &uri, &headers, source, OWN))
}

fn literals(text: &str, call: &str) -> Vec<String> {
    text.split(call)
        .skip(1)
        .map(|rest| {
            let rest = rest.trim_start();
            let name = rest.strip_prefix('"').and_then(|rest| rest.split_once('"'));
            let (name, _) = name.unwrap_or_else(|| panic!("no address in {call}{rest:.60}"));
            name.to_owned()
        })
        .collect()
}

fn sources(dir: &Path, all: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, all);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            let text = std::fs::read_to_string(&path).unwrap();
            // Not this file, which writes the calls down as text.
            if !path.ends_with("gate_tests.rs") {
                all.push(text);
            }
        }
    }
}

/// Every address any router of this crate names, below every place where one
/// is mounted. So a new route is here without being written down twice.
fn addresses() -> BTreeSet<String> {
    let mut texts = vec![];
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    sources(&src, &mut texts);
    let routes: Vec<_> = texts.iter().flat_map(|t| literals(t, ".route(")).collect();
    let mounts: BTreeSet<_> = texts.iter().flat_map(|t| literals(t, ".nest(")).collect();
    assert!(routes.len() > 200, "{}", routes.len());
    assert!(mounts.contains("/api/auth") && mounts.contains("/api/editor"));
    let mut all = BTreeSet::new();
    let mut add = |path: String| all.insert(path.replace("{*", "{").replace(['{', '}'], ""));
    for route in &routes {
        add(route.clone());
        for mount in &mounts {
            add(format!("{mount}{route}"));
            add(format!("/api/editor{mount}{route}"));
        }
    }
    all
}

/// Addresses nobody serves, or not yet.
const UNKNOWN: &[&str] = &[
    "/",
    "/x",
    "/x/y.png",
    "/api",
    "/api/",
    "/api/x",
    "/api/x/y",
    "/api/v2/pages",
    "/api/v1x",
    "/api/auth",
    "/api/auth/x",
    "/api/auth/sso/callback/x",
    "/api/editor",
    "/api/editor/x",
    "/editor",
    "/editor/",
    "/editor/x",
    "/editor/assets",
    "/editorial/",
    "/apiary/",
    "/forms",
    "/forms/",
    "/forms/a/b",
    "/metrics/",
    "/metrics/a/b",
    "/healthz/x",
    "/graphql/x",
    "//api/x",
    "/API/x",
    "/%61pi/auth/status",
    "/api/auth/../x",
    "/mcp",
    "/oauth/token",
    "/share/x",
    "/.well-known/x",
    "/media",
    "/media/a/b",
    "/robots.txt",
];

#[test]
fn another_website_never_spends_what_its_visitor_needs() {
    let known = addresses();
    let unknown = UNKNOWN.iter().map(|path| (*path).to_owned());
    for path in known.iter().cloned().chain(unknown) {
        for method in &METHODS {
            for (way, head) in FOREIGN {
                let (source, verdict) = ask(method, &path, head);
                let about = format!("{way}: {method} {path} {verdict:?}");
                assert_eq!(source, Source::Elsewhere, "{about}");
                assert!(
                    matches!(
                        verdict,
                        Verdict::Foreign
                            | Verdict::Count(
                                Budget::Site | Budget::Assets | Budget::Forms | Budget::Public
                            )
                    ) || path == "/healthz",
                    "{about}"
                );
            }
            // A link opens pages, and nothing that does or tells something.
            let (source, verdict) = ask(method, &path, OPENED);
            assert_eq!(source, Source::Link);
            if verdict == Verdict::Count(Budget::Editor) {
                let reads = matches!(*method, Method::GET | Method::HEAD);
                assert!(reads && page(&path), "{method} {path}");
            }
            assert_ne!(verdict, Verdict::Count(Budget::Views));
            // Nobody else is ever turned away.
            for head in [HERE, &[("sec-fetch-site", "none")], &[], &[("origin", OWN)]] {
                let (_, verdict) = ask(method, &path, head);
                assert!(
                    matches!(verdict, Verdict::Free | Verdict::Count(_)),
                    "{method} {path}"
                );
            }
        }
    }
}

#[test]
fn an_old_browser_is_known_by_the_cookie_only_our_pages_send() {
    const BEEN_HERE: &str =
        "gesso_csrf=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    assert_eq!(source(&headers(&[]), OWN), Source::Unsaid);
    assert_eq!(
        source(&headers(&[("cookie", BEEN_HERE)]), OWN),
        Source::Here
    );
    assert_eq!(
        source(&headers(&[("cookie", "gesso_csrf=x")]), OWN),
        Source::Unsaid
    );
    assert_eq!(source(&headers(&[("origin", OWN)]), OWN), Source::Here);
    let session = [("cookie", "a=b; __Host-gesso_browser=x")];
    assert_eq!(source(&headers(&session), OWN), Source::Here);
    // What a browser does say counts more.
    let mut foreign = headers(FOREIGN[0].1);
    foreign.insert(header::COOKIE, BEEN_HERE.parse().unwrap());
    assert_eq!(source(&foreign, OWN), Source::Elsewhere);
}

#[test]
fn each_address_has_its_budget() {
    use Budget::*;
    let get = Method::GET;
    let post = Method::POST;
    for (method, path, budget) in [
        (&get, "/", Site),
        (&get, "/about/", Site),
        (&get, "/media/ab.jpg", Site),
        (&get, "/media/fonts/ab.woff2", Site),
        (&get, "/sitemap.xml", Site),
        (&get, "/forms/abc", Site),
        (&get, "/editorial/", Site),
        (&get, "/apiary/", Site),
        (&get, "/editor/assets/a.js", Assets),
        (&post, "/forms/abc", Forms),
        (&post, "/metrics/abc", Views),
        (&get, "/api/v1/pages", Public),
        (&post, "/graphql", Public),
        (&get, "/editor/", Editor),
        (&get, "/api/auth/status", Editor),
        (&post, "/api/auth/password/login", Editor),
        (&Method::PUT, "/api/editor/sites/a/appearance", Editor),
        (&post, "/about/", Editor),
        (&Method::DELETE, "/media/ab.jpg", Editor),
        (&get, "/api/whatever", Editor),
    ] {
        assert_eq!(
            ask(method, path, HERE).1,
            Verdict::Count(budget),
            "{method} {path}"
        );
    }
}

/// The app with an account, and how many requests each budget takes.
async fn scene(burst: u32) -> (AppState, Router) {
    let mut config = test_config();
    config.rate_limit_burst = burst;
    config.rate_limit_refill_per_sec = 0;
    config.site_limits.site_rate_limit_burst = burst;
    config.site_limits.site_rate_limit_refill_per_sec = 0;
    config.public_api.public_rate_limit_burst = burst;
    config.public_api.public_rate_limit_refill_per_sec = 0;
    let state = AppState::new(&config, test_pool().await);
    let app = app_for_test(state.clone());
    (state, app)
}

async fn send(app: &Router, method: &Method, path: &str, all: Head) -> axum::response::Response {
    let mut req = Request::builder().method(method).uri(path);
    *req.headers_mut().unwrap() = headers(all);
    let mut req = req.body(Body::empty()).unwrap();
    let ip: IpAddr = "10.0.0.2".parse().unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::new(ip, 5000)));
    app.clone().oneshot(req).await.unwrap()
}

#[tokio::test]
async fn the_visitor_of_a_hostile_page_still_gets_in() {
    let (state, app) = scene(3).await;
    let unknown = UNKNOWN.iter().map(|path| (*path).to_owned());
    for path in addresses().into_iter().chain(unknown) {
        for (_, head) in [FOREIGN[0], FOREIGN[4], ("link", OPENED)] {
            for method in [Method::GET, Method::POST] {
                send(&app, &method, &path, head).await;
            }
        }
    }
    for limiter in [
        &state.limiter,
        &state.asset_limiter,
        &state.site_limiter,
        &state.answer_limiter,
        &state.view_limiter,
        &state.public.limiter,
    ] {
        let spent = limiter.sources();
        assert!(
            spent
                .iter()
                .all(|s| matches!(s, Source::Link | Source::Elsewhere)),
            "{spent:?}"
        );
    }
    // The page that kept opening links gets no more, and a person who comes
    // by a link at that moment gets on with a click.
    let full = send(&app, &Method::GET, "/editor/", OPENED).await;
    assert_eq!(full.status(), StatusCode::TOO_MANY_REQUESTS);
    let page = axum::body::to_bytes(full.into_body(), 4096).await.unwrap();
    assert!(std::str::from_utf8(&page)
        .unwrap()
        .contains("<a href=\"\">try again</a>"));
    for path in ["/editor/", "/api/auth/status"] {
        let res = send(&app, &Method::GET, path, HERE).await;
        assert_eq!(res.status(), StatusCode::OK, "{path}");
    }
    // And so does a browser that says nothing about its requests.
    let res = send(&app, &Method::GET, "/editor/", &[]).await;
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn another_name_for_this_computer_spends_nothing() {
    let (state, app) = scene(3).await;
    for path in ["/editor/", "/api/auth/status", "/api/x"] {
        let mut req = Request::get(path).body(Body::empty()).unwrap();
        req.headers_mut()
            .insert("host", "evil.test".parse().unwrap());
        req.headers_mut()
            .insert("sec-fetch-site", "same-origin".parse().unwrap());
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::MISDIRECTED_REQUEST, "{path}");
    }
    assert!(state.limiter.sources().is_empty());
}

#[tokio::test]
async fn other_websites_keep_what_is_meant_for_them() {
    let (_, app) = scene(100).await;
    const CORS: Head = FOREIGN[5].1;
    const PREFLIGHT: Head = &[
        ("sec-fetch-site", "cross-site"),
        ("sec-fetch-mode", "cors"),
        ("origin", "https://shop.test"),
        ("access-control-request-method", "POST"),
    ];
    let post = Method::POST;
    let get = Method::GET;
    for (method, path, head) in [
        (&get, "/", OPENED),
        (&get, "/sitemap.xml", FOREIGN[0].1),
        (&get, "/media/0.png", FOREIGN[0].1),
        (&get, "/media/fonts/0.woff2", CORS),
        (&get, "/editor/assets/canvas.js", FOREIGN[7].1),
        (&get, "/forms/x", OPENED),
        (&post, "/forms/x", OPENED),
        (&get, "/api/v1/collections", CORS),
        (&Method::OPTIONS, "/graphql", PREFLIGHT),
        (&post, "/graphql", CORS),
        (&get, "/editor/?invite=x", OPENED),
        (&get, "/api/auth/sso/callback?state=x", OPENED),
        (&get, "/healthz", CORS),
    ] {
        let res = send(&app, method, path, head).await;
        let refused = [StatusCode::FORBIDDEN, StatusCode::TOO_MANY_REQUESTS];
        assert!(
            !refused.contains(&res.status()),
            "{method} {path} {}",
            res.status()
        );
        if path.starts_with("/api/v1") || path == "/graphql" {
            assert_eq!(res.headers()["access-control-allow-origin"], "*", "{path}");
        }
    }
}
