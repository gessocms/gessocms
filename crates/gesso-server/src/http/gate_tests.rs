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
            // Not this file, which writes the calls down as text, and not the
            // door of the demo, which stands in front of all this.
            if !path.ends_with("gate_tests.rs") && !path.ends_with("demo/front.rs") {
                // This one adds what `api_rest::listed` names.
                all.push(text.replace("all.route(path, get)", ""));
            }
        }
    }
}

/// Where routers are mounted: below `/`, or below `/api/editor`. One that is
/// mounted deeper than that is not found by [`addresses`], which has to learn
/// it first.
const MOUNTS: &[&str] = &[
    "/_preview",
    "/api/auth",
    "/api/editor",
    "/items",
    "/pages",
    "/sites/{site_id}/items/{target}",
    "/sites/{site_id}/pages/{target}",
];

/// Every address any router of this crate names, below every place where one
/// is mounted. So a new route is here without being written down twice.
pub(crate) fn addresses() -> BTreeSet<String> {
    let mut texts = vec![];
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    sources(&src, &mut texts);
    let mut routes: Vec<_> = texts.iter().flat_map(|t| literals(t, ".route(")).collect();
    routes.extend(crate::api_rest::listed().map(str::to_owned));
    routes.extend(crate::manage::listed().map(|(_, path)| path));
    let mounts: BTreeSet<_> = texts.iter().flat_map(|t| literals(t, ".nest(")).collect();
    assert!(routes.len() > 200, "{}", routes.len());
    assert!(mounts.iter().eq(MOUNTS), "{mounts:?}");
    for call in [".route_service(", ".nest_service(", ".fallback_service("] {
        let hidden = texts.iter().any(|text| text.contains(call));
        assert!(!hidden, "{call} has addresses that no test finds");
    }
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
    "/api/v1/manage",
    "/api/v1/manage/x",
    "/api/v1/managed",
    "/api/auth",
    "/api/auth/x",
    "/api/auth/sso/callback/x",
    "/api/editor",
    "/api/editor/x",
    "/editor",
    "/editor/",
    "/editor/x",
    "/editor/assets",
    "/editor/xx/assets/a.js",
    "/editor/es",
    "/editor/es/",
    "/editor/es/index.html",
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
    "/mcp/",
    "/mcp/x",
    "/oauth",
    "/oauth/x",
    "/oauth/token/",
    "/.well-known/oauth-protected-resource/x",
    "/share/x",
    "/_preview",
    "/_previews/x",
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
                                Budget::Site
                                    | Budget::Assets
                                    | Budget::Forms
                                    | Budget::Views
                                    | Budget::Public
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

/// The addresses AI apps call, and those behind a preview link: who gets
/// through to each. Everybody else is turned away before it costs anything.
#[test]
fn apps_and_previews_are_open_to_whom_they_are_for() {
    use Budget::{Editor, Site};
    let (get, head, post) = (Method::GET, Method::HEAD, Method::POST);
    let put = Method::PUT;
    let known = addresses();
    let mut named = BTreeSet::new();
    // By a link on another website, and by anything else it can do.
    for (method, path, budget, by_link, by_others) in [
        (&post, "/mcp", Editor, false, false),
        (&put, "/mcp/files/token", Editor, false, false),
        (&post, "/oauth/token", Editor, false, false),
        (&post, "/oauth/revoke", Editor, false, false),
        // The way in from an app, for a person who sees where it goes.
        (&get, "/oauth/authorize", Editor, true, false),
        (
            &get,
            "/.well-known/oauth-protected-resource",
            Editor,
            false,
            false,
        ),
        (
            &get,
            "/.well-known/oauth-protected-resource/mcp",
            Editor,
            false,
            false,
        ),
        (
            &get,
            "/.well-known/oauth-authorization-server",
            Editor,
            false,
            false,
        ),
        // Reading these gets the page of the site, like any other page.
        (&get, "/mcp", Site, true, true),
        (&get, "/mcp/files/token", Site, true, true),
        (&get, "/oauth/token", Site, true, true),
        (&get, "/oauth/revoke", Site, true, true),
        // People follow a link from a message or a ticket.
        (&get, "/_preview/token", Site, true, false),
        (&get, "/_preview/token/", Site, true, false),
        (&get, "/_preview/token/path", Site, true, false),
        (&get, "/_preview/token/_page", Site, true, false),
        (&get, "/_preview/token/_page/", Site, true, false),
        (&get, "/_preview/token/_page/path", Site, true, false),
        (&get, "/_preview/token/_open", Site, true, false),
        (&get, "/_preview/token/_comments", Site, true, false),
        (&get, "/_preview/_guest.js", Site, true, false),
        (&get, "/_preview/_guest.css", Site, true, false),
        // Only the pages behind the link send something.
        (&post, "/_preview/token/_open", Editor, false, false),
        (&post, "/_preview/token/_comments", Editor, false, false),
    ] {
        assert!(known.contains(path), "{path} has no route");
        named.insert(path.to_owned());
        let expect = |all: Head, open: bool, way: &str| {
            let right = if open {
                Verdict::Count(budget)
            } else {
                Verdict::Foreign
            };
            assert_eq!(ask(method, path, all).1, right, "{way}: {method} {path}");
            if *method == get {
                assert_eq!(ask(&head, path, all).1, right, "{way}: HEAD {path}");
            }
        };
        expect(HERE, true, "the site itself");
        expect(&[("origin", OWN)], true, "the site in an old browser");
        expect(&[], true, "a program");
        expect(OPENED, by_link, "a link");
        for (way, all) in FOREIGN {
            expect(all, by_others, way);
        }
    }
    // A new address has to be added to the list.
    let mut ours: BTreeSet<_> = known.into_iter().filter(|p| connect::is_path(p)).collect();
    for route in literals(include_str!("../share/guest.rs"), ".route(") {
        let path = format!("/_preview{}", route.replace("{*", "{"));
        assert!(share::is_path(&path));
        ours.insert(path.replace(['{', '}'], ""));
    }
    assert_eq!(ours, named);
}

/// What apps call belongs to the name of the editor. At any other name only
/// the published site answers, if it can have a page there.
#[test]
fn apps_find_the_editor_at_its_own_name_only() {
    let at = |method: &Method, path: &str| {
        let mut headers = headers(HERE);
        headers.insert(header::HOST, "evil.test".parse().unwrap());
        decide(method, &path.parse().unwrap(), &headers, Source::Here, OWN)
    };
    for path in addresses().iter().filter(|path| connect::is_path(path)) {
        assert_eq!(at(&Method::POST, path), Verdict::Misdirected, "{path}");
        let read = match connect::could_be_page(path) {
            true => Verdict::SiteOnly,
            false => Verdict::Misdirected,
        };
        assert_eq!(at(&Method::GET, path), read, "{path}");
    }
    let guest = at(&Method::GET, "/_preview/token/");
    assert_eq!(guest, Verdict::Count(Budget::Site), "a link says where");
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
        (&post, "/mcp", Editor),
        (&post, "/oauth/token", Editor),
        (&get, "/oauth/authorize", Editor),
        // The site can have a page there.
        (&get, "/mcp", Site),
        (&get, "/oauth/token", Site),
        (&get, "/oauth/how-it-works", Site),
        (&get, "/_preview/x/", Site),
        (&post, "/_preview/x/_open", Editor),
        (&post, "/_preview/x/_comments", Editor),
    ] {
        assert_eq!(
            ask(method, path, HERE).1,
            Verdict::Count(budget),
            "{method} {path}"
        );
    }
    // The canvas has the same scripts in another language, and no other folder has any.
    let spanish = if crate::editor_assets::has_languages() {
        Assets
    } else {
        Editor
    };
    let path = "/editor/es/assets/hands.js";
    assert_eq!(
        ask(&get, path, FOREIGN[7].1).1 == Verdict::Count(Assets),
        spanish == Assets
    );
    assert_eq!(ask(&get, path, HERE).1, Verdict::Count(spanish));
    assert_eq!(ask(&post, path, HERE).1, Verdict::Count(Editor));
    let none = "/editor/xx/assets/hands.js";
    assert_eq!(ask(&get, none, HERE).1, Verdict::Count(Editor));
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
    // Neither does what no page of the site answers.
    const REBOUND: [Head; 2] = [
        &[
            ("host", "evil.test"),
            ("origin", "http://evil.test"),
            ("sec-fetch-site", "same-origin"),
        ],
        // A browser that does not say where a request comes from.
        &[("host", "evil.test"), ("origin", "http://evil.test")],
    ];
    for head in REBOUND {
        for (method, path) in [
            (Method::POST, "/"),
            (Method::POST, "/about"),
            (Method::POST, "/metrics/a/b"),
            (Method::POST, "/_preview/x/_open"),
            (Method::DELETE, "/x"),
            (Method::PUT, "/media/0.png"),
            (Method::OPTIONS, "/"),
        ] {
            let res = send(&app, &method, path, head).await;
            let status = res.status();
            assert_eq!(status, StatusCode::MISDIRECTED_REQUEST, "{method} {path}");
        }
    }
    assert!(state.limiter.sources().is_empty());

    // The site has a name of its own, and its visitors use that.
    for (method, path) in [
        (Method::GET, "/"),
        (Method::GET, "/media/0.png"),
        (Method::POST, "/forms/x"),
        (Method::POST, "/metrics/x"),
    ] {
        let status = send(&app, &method, path, REBOUND[0]).await.status();
        assert_ne!(status, StatusCode::MISDIRECTED_REQUEST, "{method} {path}");
        assert_ne!(status, StatusCode::FORBIDDEN, "{method} {path}");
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
