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

async fn blog() -> axum::Router {
    let pool = crate::http::test_pool().await;
    let seeded = fixture::seed(&pool).await;
    fixture::seed_blog(&pool, &seeded.site_id).await;
    crate::http::app(&test_config(), pool)
}

#[tokio::test]
async fn references_and_files_are_nested() {
    let app = blog().await;
    let r = q(
        &app,
        r#"query { list: articles(orderBy: on_DESC, first: 2) {
            totalCount hasNextPage nextCursor
            items { url publishedAt data {
                title
                by: authorItem { slug url data { name photoFile { url alt width sizes { width } } } }
                ...More
            } }
        } }
        fragment More on ArticlesData { tagsItems { data { name } } coverFile { type } }"#,
    )
    .await;
    assert_eq!(r.body["errors"], Value::Null, "{}", r.text);
    let list = &r.body["data"]["list"];
    assert_eq!(list["totalCount"], 3);
    assert_eq!(list["hasNextPage"], true);
    let bread = &list["items"][0];
    assert_eq!(bread["url"], "https://acme.test/blog/bread/");
    let by = &bread["data"]["by"];
    assert_eq!(by["data"]["name"], "Ada");
    assert_eq!(by["data"]["photoFile"]["sizes"][0]["width"], 480);
    assert_eq!(bread["data"]["tagsItems"].as_array().unwrap().len(), 2);
    assert_eq!(bread["data"]["coverFile"]["type"], "image/jpeg");
    assert_eq!(list["items"][1]["data"]["by"], Value::Null, "a draft");
    assert_eq!(list["items"][1]["data"]["coverFile"], Value::Null);
    assert!(!r.text.contains(SECRET), "{}", r.text);

    let next = list["nextCursor"].as_str().unwrap();
    let rest = format!(
        r#"{{ articles(orderBy: on_DESC, first: 2, after: "{next}") {{ items {{ slug }} }} }}"#
    );
    let rest = q(&app, &rest).await;
    assert_eq!(
        rest.body["data"]["articles"]["items"],
        json!([{ "slug": "cheese" }])
    );

    let one = q(
        &app,
        r#"{ articlesItem(slug: "cheese") { data { authorItem { slug } } } }"#,
    )
    .await;
    let author = &one.body["data"]["articlesItem"]["data"]["authorItem"];
    assert_eq!(author["slug"], "ada", "{}", one.text);
}

#[tokio::test]
async fn filters_reach_references_lists_and_times() {
    let app = blog().await;
    for (filter, wanted) in [
        (r#"author: { eq: "ada" }"#, "bread cheese"),
        (r#"editor: { eq: "sam" }"#, ""),
        (r#"tags: { eq: "food" }"#, "apples bread"),
        ("tags: { empty: true }", "cheese"),
        ("cover: { empty: false }", "bread"),
        (
            r#"publishedAt: { gte: "2020-01-01" }"#,
            "apples bread cheese",
        ),
        (r#"title: { contains: "BR" }"#, "bread"),
        (
            r#"whereRelated: { author: { name: { eq: "Ada" } } }"#,
            "bread cheese",
        ),
        (
            r#"whereRelated: { author: { name: { contains: "SECRET" } } }"#,
            "",
        ),
        (
            r#"anyOf: [{ title: { eq: "Cheese" } }, { whereRelated: { tags: { name: { eq: "City" } } } }]"#,
            "bread cheese",
        ),
        (
            r#"title: { eq: "Bread" }, anyOf: [{ title: { eq: "Cheese" } }]"#,
            "",
        ),
    ] {
        let query = format!("{{ articles(filter: {{ {filter} }}) {{ items {{ slug }} }} }}");
        let r = q(&app, &query).await;
        let items = r.body["data"]["articles"]["items"].as_array();
        let items = items.unwrap_or_else(|| panic!("{filter}: {}", r.text));
        let slugs: Vec<_> = items.iter().filter_map(|i| i["slug"].as_str()).collect();
        assert_eq!(slugs.join(" "), wanted, "{filter}");
    }
}

#[tokio::test]
async fn groups_and_related_filters_have_limits() {
    let app = blog().await;
    let related = r#"whereRelated: { author: { name: { eq: "Ada" } } }"#;
    let list = |n: usize, filter: &str| {
        format!("l{n}: articles(filter: {{ {filter} }}) {{ items {{ slug }} }} ")
    };
    let two = format!("{related}, anyOf: [{{ {related} }}]");
    let ok = q(
        &app,
        &format!("{{ {}{} }}", list(1, &two), list(2, related)),
    )
    .await;
    assert_eq!(ok.body["errors"], Value::Null, "{}", ok.text);
    for (query, why) in [
        (list(1, &two) + &list(2, &two), "in one request"),
        (list(1, "anyOf: []"), "needs a filter"),
        (list(1, "anyOf: [{}]"), "is empty"),
        (
            list(1, r#"anyOf: [{ anyOf: [{ title: { eq: "a" } }] }]"#),
            "inside anyOf",
        ),
        (
            list(
                1,
                r#"whereRelated: { author: { anyOf: [{ name: { eq: "a" } }] } }"#,
            ),
            "one step",
        ),
        (
            list(1, r#"whereRelated: { editor: { name: { eq: "a" } } }"#),
            "editor",
        ),
        (
            list(
                1,
                &format!("anyOf: [{}]", r#"{ title: { eq: "a" } }"#.repeat(9)),
            ),
            "too many",
        ),
    ] {
        let r = q(&app, &format!("{{ {query} }}")).await;
        assert!(errors(&r).contains(why), "{query}: {}", r.text);
    }
}

#[tokio::test]
async fn private_collections_have_no_types() {
    let app = blog().await;
    for query in [
        "{ staff { items { slug } } }",
        "{ articles { items { data { editorItem { slug } } } } }",
    ] {
        let r = q(&app, query).await;
        assert!(errors(&r).contains("Unknown field"), "{}", r.text);
    }
    let id = q(&app, "{ articles { items { data { title } } } }").await;
    assert!(!id.text.contains(SECRET));
}

/// Only the fields that a query names are made ready, so each way to name one
/// has to be seen.
#[tokio::test]
async fn a_field_is_there_however_it_is_asked_for() {
    let app = app_with(false).await;
    let all = q(&app, "{ posts { items { data { title rank body } } } }").await;
    let all = &all.body["data"]["posts"]["items"];
    assert!(all[0]["data"]["body"].as_str().unwrap().contains("<p>"));
    for (query, name) in [
        ("{ posts { items { data { it: body } } } }", "it"),
        ("{ posts { items { data { title } data { body } } } }", "body"),
        ("{ posts { items { data { title } } items { data { body } } } }", "body"),
        ("{ posts { items { data { title } } } posts { items { data { body } } } }", "body"),
        ("{ posts { items { data { ... on PostsData { body } } } } }", "body"),
        ("{ posts { ... { items { ...I } } } } fragment I on PostsItem { data { ...D } } fragment D on PostsData { body }", "body"),
        ("{ posts { items { d: data { body } } } }", "body"),
        ("{ posts { items { data { title body @include(if: true) } } } }", "body"),
    ] {
        let r = q(&app, query).await;
        assert_eq!(r.body["errors"], Value::Null, "{query}: {}", r.text);
        let items = r.body["data"]["posts"]["items"].as_array().unwrap();
        assert_eq!(items.len(), 3, "{query}");
        for (item, whole) in items.iter().zip(all.as_array().unwrap()) {
            let data = item.get("data").or(item.get("d")).unwrap();
            assert_eq!(data[name], whole["data"]["body"], "{query}");
        }
    }
    let one = q(
        &app,
        r#"{ postsItem(slug: "beta") { data { rank body } } }"#,
    )
    .await;
    assert_eq!(
        one.body["data"]["postsItem"]["data"]["body"],
        all[1]["data"]["body"]
    );
    assert_eq!(
        one.body["data"]["postsItem"]["data"]["rank"],
        all[1]["data"]["rank"]
    );
}

/// The content is read from the database also when only the addresses are asked
/// for, so it counts.
#[tokio::test]
async fn what_nobody_asked_for_counts_as_read() {
    let pool = crate::http::test_pool().await;
    let seeded = fixture::seed(&pool).await;
    let id = fixture::collection(&pool, &seeded.site_id, "long-ones").await;
    for n in 0..40 {
        let data = json!({ "title": "t", "body": "a".repeat(100_000) });
        let item = gesso_core::content::Item {
            id: gesso_core::content::new_id(),
            collection_id: id.clone(),
            slug: format!("n{n}"),
            data: data.as_object().unwrap().clone(),
            status: gesso_core::content::ItemStatus::Published,
            ..Default::default()
        };
        gesso_db::items::create(&pool, item).await.unwrap();
    }
    let app = crate::http::app(&test_config(), pool);
    let list = "longOnes(first: 40) { items { slug } }";
    let r = q(&app, &format!("{{ {list} }}")).await;
    assert_eq!(r.body["errors"], Value::Null, "{}", r.text);
    let r = q(&app, &format!("{{ a: {list} b: {list} c: {list} }}")).await;
    assert!(errors(&r).contains("too large"), "{}", r.text);
}
