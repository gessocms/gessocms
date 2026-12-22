//! GraphQL integration tests through the full app router.

use crate::api_rest::fixture::{self, SECRET};
use crate::config::test_config;
use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use serde_json::{json, Value};

struct Reply {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Value,
    text: String,
}

async fn send(app: &axum::Router, req: Request<Body>) -> Reply {
    use tower::ServiceExt;
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let headers = res.headers().clone();
    let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
        .await
        .unwrap();
    Reply {
        status,
        headers,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        text: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

async fn app_with(introspection: bool) -> axum::Router {
    let pool = crate::http::test_pool().await;
    fixture::seed(&pool).await;
    let mut cfg = test_config();
    cfg.public_api.graphql_introspection = introspection;
    crate::http::app(&cfg, pool)
}

async fn post(app: &axum::Router, body: Value) -> Reply {
    send(
        app,
        Request::post("/graphql")
            .header(header::CONTENT_TYPE, "application/json")
            // A cross-site browser POST: CSRF must not block the public API.
            .header(header::ORIGIN, "https://somewhere.example")
            .header(header::HOST, "localhost:4848")
            .body(Body::from(body.to_string()))
            .unwrap(),
    )
    .await
}

async fn q(app: &axum::Router, query: &str) -> Reply {
    post(app, json!({ "query": query })).await
}

fn errors(r: &Reply) -> String {
    r.body["errors"].to_string()
}

#[tokio::test]
async fn lists_published_items_only() {
    let app = app_with(false).await;
    let r = q(
        &app,
        "{ posts(first: 10) { items { slug data { title rank live } } hasNextPage nextCursor } }",
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    let slugs: Vec<_> = r.body["data"]["posts"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs, ["alpha", "beta", "gamma"]);
    assert_eq!(r.body["data"]["posts"]["hasNextPage"], false);
    assert!(!r.text.contains(SECRET));
    assert_eq!(r.headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(r.headers["access-control-allow-origin"], "*");

    let one = q(&app, r#"{ postsItem(slug: "zz-draft") { slug } }"#).await;
    assert_eq!(one.body["data"]["postsItem"], Value::Null);
    let page = q(&app, r#"{ page(slug: "unreleased") { title } }"#).await;
    assert_eq!(page.body["data"]["page"], Value::Null);
    let about = q(&app, r#"{ page(slug: "about") { title tree } }"#).await;
    assert_eq!(about.body["data"]["page"]["title"], "About");
    assert!(!about.text.contains(SECRET));
}

#[tokio::test]
async fn rich_text_is_clean_whatever_was_stored() {
    let pool = crate::http::test_pool().await;
    crate::api_rest::fixture::seed(&pool).await;
    crate::api_rest::tests::store_hostile_body(&pool, "beta").await;
    let app = crate::http::app(&crate::config::test_config(), pool);
    let one = q(&app, r#"{ postsItem(slug: "beta") { data { body } } }"#).await;
    assert_eq!(
        one.body["data"]["postsItem"]["data"]["body"], "<p>a</p><a>b</a>",
        "{}",
        one.text
    );
}

#[tokio::test]
async fn filters_sort_and_cursors_stay_published() {
    let app = app_with(false).await;
    for query in [
        r#"{ posts(filter: { rank: { eq: 2 } }) { items { slug } } }"#,
        r#"{ posts(filter: { title: { contains: "secret" } }) { items { slug } } }"#,
        r#"{ posts(sort: UPDATED_DESC, first: 100) { items { slug data { title } } } }"#,
    ] {
        let r = q(&app, query).await;
        assert!(r.body["errors"].is_null(), "{query}: {}", r.text);
        assert!(!r.text.contains(SECRET), "{query}");
    }
    let r = q(
        &app,
        r#"{ posts(filter: { rank: { gt: 1 } }, sort: SLUG_DESC) { items { slug } } }"#,
    )
    .await;
    assert_eq!(
        r.body["data"]["posts"]["items"],
        json!([{ "slug": "gamma" }, { "slug": "beta" }])
    );

    let mut seen = Vec::new();
    let mut after: Option<String> = None;
    loop {
        let r = post(
            &app,
            json!({
                "query": "query($a: String) { posts(first: 1, after: $a) { items { slug } nextCursor } }",
                "variables": { "a": after },
            }),
        )
        .await;
        let conn = &r.body["data"]["posts"];
        for i in conn["items"].as_array().unwrap() {
            seen.push(i["slug"].as_str().unwrap().to_owned());
        }
        match conn["nextCursor"].as_str() {
            Some(c) => after = Some(c.to_owned()),
            None => break,
        }
    }
    assert_eq!(seen, ["alpha", "beta", "gamma"]);
}

#[tokio::test]
async fn invalid_arguments_are_errors() {
    let app = app_with(false).await;
    for (query, want) in [
        (
            "{ posts(first: 101) { items { slug } } }",
            "between 1 and 100",
        ),
        (
            "{ posts(first: 0) { items { slug } } }",
            "between 1 and 100",
        ),
        (
            r#"{ posts(after: "garbage") { items { slug } } }"#,
            "invalid cursor",
        ),
        (
            r#"{ posts(filter: { live: { lt: true } }) { items { slug } } }"#,
            "",
        ),
        (
            r#"{ posts(filter: { status: { eq: "draft" } }) { items { slug } } }"#,
            "",
        ),
    ] {
        let r = q(&app, query).await;
        let e = errors(&r);
        assert!(!r.body["errors"].is_null(), "{query} should fail");
        assert!(e.contains(want), "{query}: {e}");
        assert!(!r.text.contains(SECRET));
    }
}

#[tokio::test]
async fn many_filtered_lists_are_refused_before_any_scan() {
    let app = app_with(false).await;
    // The review's probe shape: cheap output, one full scan per alias.
    let probe: String = (0..29)
        .map(|i| {
            format!("a{i}: posts(first: 1, filter: {{ body: {{ contains: \"zzzz\" }} }}) {{ hasNextPage }} ")
        })
        .collect();
    let r = q(&app, &format!("{{ {probe} }}")).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST, "{}", r.text);
    assert!(
        errors(&r).contains("filtered or sorted lists"),
        "{}",
        r.text
    );
    let sorted: String = (0..4)
        .map(|i| format!("a{i}: posts(first: 100, sort: UPDATED_DESC) {{ hasNextPage }} "))
        .collect();
    assert_eq!(
        q(&app, &format!("{{ {sorted} }}")).await.status,
        StatusCode::BAD_REQUEST
    );
    // A few are fine.
    let few: String = (0..3)
        .map(|i| format!("a{i}: posts(filter: {{ rank: {{ gt: 1 }} }}) {{ items {{ slug }} }} "))
        .collect();
    let r = q(&app, &format!("{{ {few} }}")).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(
        r.body["data"]["a0"]["items"],
        json!([{ "slug": "beta" }, { "slug": "gamma" }])
    );
}

#[tokio::test]
async fn limits_reject_abusive_documents() {
    let app = app_with(false).await;
    let deep = format!(
        "{{ {} slug {} }}",
        "posts { items { data { ".repeat(5),
        "} } } ".repeat(5)
    );
    let aliases: String = (0..40)
        .map(|i| format!("a{i}: pages {{ items {{ slug }} }} "))
        .collect();
    let costly: String = (0..10)
        .map(|i| format!("p{i}: posts(first: 100) {{ items {{ slug id updatedAt data {{ title rank live body }} }} }} "))
        .collect();
    for (doc, want) in [
        (deep, "deeper"),
        (format!("{{ {aliases} }}"), "aliases"),
        (format!("{{ {costly} }}"), "cost"),
        (
            "mutation { pages { items { slug } } }".to_owned(),
            "only queries",
        ),
        (
            "subscription { pages { items { slug } } }".to_owned(),
            "only queries",
        ),
        (
            "query A { pages { items { slug } } } query B { page(slug: \"about\") { title } }"
                .to_owned(),
            "one operation",
        ),
        ("{ ...A } fragment A on Query { ...A }".to_owned(), "cycle"),
        (
            "{ __schema { types { name } } }".to_owned(),
            "introspection is disabled",
        ),
        (
            "{ __type(name: \"Page\") { name } }".to_owned(),
            "introspection is disabled",
        ),
    ] {
        let r = q(&app, &doc).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{doc}");
        assert!(errors(&r).contains(want), "{doc}: {}", r.text);
    }
    let big = format!("{{ pages {{ items {{ slug }} }} }} #{}", "x".repeat(9000));
    assert_eq!(q(&app, &big).await.status, StatusCode::PAYLOAD_TOO_LARGE);
    let r = post(&app, json!([{ "query": "{ pages { items { slug } } }" }])).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(errors(&r).contains("batched"));
    let r = post(&app, json!({ "query": "{ __typename }", "extra": 1 })).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    // Unknown fields are not echoed with suggestions.
    let r = q(&app, "{ post { items { slug } } }").await;
    assert!(!errors(&r).contains("Did you mean"), "{}", r.text);
}

#[tokio::test]
async fn transport_rules() {
    let app = app_with(false).await;
    let r = send(
        &app,
        Request::post("/graphql")
            .header(header::CONTENT_TYPE, "text/plain")
            .body(Body::from(r#"{"query":"{ __typename }"}"#))
            .unwrap(),
    )
    .await;
    assert_eq!(r.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    let r = send(
        &app,
        Request::post("/graphql")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(vec![b' '; 40 * 1024]))
            .unwrap(),
    )
    .await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    let r = send(&app, Request::put("/graphql").body(Body::empty()).unwrap()).await;
    assert!(r.status == StatusCode::METHOD_NOT_ALLOWED || r.status == StatusCode::FORBIDDEN);
    // GET works and is cacheable; mutations over GET are refused too.
    let r = send(
        &app,
        Request::get("/graphql?query=%7Bpages%7Bitems%7Bslug%7D%7D%7D")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.headers[header::CACHE_CONTROL], "public, max-age=60");
    assert!(r.headers.get(header::ETAG).is_some());
    let r = send(
        &app,
        Request::get("/graphql?query=mutation%7Bx%7D")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    // No playground or GraphiQL page.
    let r = send(
        &app,
        Request::get("/graphql")
            .header(header::ACCEPT, "text/html")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(!r.text.contains("<html"));
}

#[tokio::test]
async fn introspection_can_be_enabled() {
    let app = app_with(true).await;
    let r = q(
        &app,
        "{ __schema { queryType { name } mutationType { name } } }",
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    assert_eq!(r.body["data"]["__schema"]["queryType"]["name"], "Query");
    assert_eq!(r.body["data"]["__schema"]["mutationType"], Value::Null);
    let r = q(&app, r#"{ __type(name: "PostsData") { fields { name } } }"#).await;
    let names = r.body["data"]["__type"]["fields"].to_string();
    assert!(
        names.contains("title") && !names.contains("status"),
        "{names}"
    );
}
