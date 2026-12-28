//! Holds `openapi.json` to the router and to every answer the tests get, and
//! writes the reference page of the documentation from it. Refresh that page
//! with `UPDATE_SNAPSHOTS=1 cargo test -p gesso-server openapi`.

use super::{Keys, Route, Takes, BASE, ROUTES};
use crate::api_rest::openapi::tests::{check, left_over, real, reference};
use crate::testkit::Reply;
use axum::http::{header, Method};
use gesso_core::content::FieldType;
use gesso_core::scopes::Scope;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::LazyLock;

static DOCUMENT: LazyLock<Value> =
    LazyLock::new(|| serde_json::from_str(include_str!("openapi.json")).unwrap());

fn full(path: &str) -> String {
    format!("{BASE}{}", path.trim_end_matches('/'))
}

fn operation(route: &Route) -> &'static Value {
    let method = route.method.as_str().to_lowercase();
    &DOCUMENT["paths"][full(route.path)][method]
}

/// The path of the table that an address belongs to.
pub(super) fn template(path: &str) -> Option<&'static str> {
    let path = path.split('?').next().unwrap_or_default();
    let parts = |path: &'static str| path.split('/').filter(|part| !part.is_empty());
    let own: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    ROUTES.iter().map(|route| route.path).find(|known| {
        let known: Vec<&str> = parts(known).collect();
        let same = |(a, b): (&&str, &&str)| a.starts_with('{') || a == b;
        known.len() == own.len() && known.iter().zip(&own).all(same)
    })
}

/// The answer is one that the document promises.
#[track_caller]
pub(super) fn is_described(method: &Method, path: Option<&'static str>, reply: &Reply) {
    let routes = ROUTES.iter().filter(|route| Some(route.path) == path);
    let Some(route) = routes.into_iter().find(|route| route.method == method) else {
        return;
    };
    let (doc, at) = (&*DOCUMENT, format!("{method} {}", route.path));
    let status = reply.status.as_u16().to_string();
    let answer = operation(route)["responses"].get(&status);
    let answer = answer.unwrap_or_else(|| panic!("{at} never says {status}: {}", reply.text));
    let answer = real(doc, answer);
    for name in answer["headers"].as_object().into_iter().flatten() {
        assert!(reply.headers.contains_key(name.0), "{at}: {}", name.0);
    }
    let Some(content) = answer["content"].as_object() else {
        assert!(reply.text.is_empty(), "{at}: {}", reply.text);
        return;
    };
    let (kind, body) = content.iter().next().unwrap();
    assert_eq!(reply.headers[header::CONTENT_TYPE], kind.as_str(), "{at}");
    let mut wrong = Vec::new();
    check(doc, &body["schema"], &reply.json(), "answer", &mut wrong);
    assert!(wrong.is_empty(), "{at} {status}: {wrong:?}");
}

#[test]
fn the_document_and_the_router_are_the_same() {
    let methods = |path: &Value| path.as_object().unwrap().keys().cloned().collect();
    let all = DOCUMENT["paths"].as_object().unwrap().iter();
    let described: BTreeSet<(String, String)> = all
        .flat_map(|(path, one)| {
            let methods: Vec<String> = methods(one);
            methods
                .into_iter()
                .map(move |m| (m.to_uppercase(), path.clone()))
        })
        .collect();
    let served = super::listed().filter(|(_, path)| !path.ends_with("{*rest}"));
    let served: BTreeSet<(String, String)> = served.map(|(m, path)| (m.to_owned(), path)).collect();
    assert_eq!(described, served);

    let mut names = BTreeSet::new();
    for route in ROUTES {
        let (op, at) = (operation(route), format!("{} {}", route.method, route.path));
        assert!(
            names.insert(op["operationId"].as_str().unwrap()),
            "{at}: its name is taken"
        );
        assert_eq!(op["x-scope"].as_str(), route.scope.map(Scope::as_str));
        let parameters = op["parameters"].as_array().into_iter().flatten();
        let parameters: Vec<&Value> = parameters.map(|p| real(&DOCUMENT, p)).collect();
        let of = |place: &str| -> Vec<&str> {
            let here = parameters.iter().filter(|p| p["in"] == place);
            here.map(|p| p["name"].as_str().unwrap()).collect()
        };
        assert_eq!(of("query"), route.query, "{at}");
        let in_path = route.path.split('/');
        let in_path = in_path.filter_map(|p| p.strip_prefix('{')?.strip_suffix('}'));
        assert_eq!(of("path"), in_path.collect::<Vec<_>>(), "{at}");
        let named = !route.method.is_safe() && route.takes != Takes::File;
        assert_eq!(of("header").contains(&"Idempotency-Key"), named, "{at}");
        let tagged = op["responses"].get("412").is_some();
        assert_eq!(of("header").contains(&"If-Match"), tagged, "{at}");

        let body = &op["requestBody"]["content"];
        match route.takes {
            Takes::Nothing => assert!(body.is_null(), "{at}"),
            Takes::File => assert!(body["multipart/form-data"].is_object(), "{at}"),
            Keys(known) | Takes::Long(known) => {
                let described = body["application/json"]["schema"]["properties"].as_object();
                let described: BTreeSet<&str> =
                    described.unwrap().keys().map(String::as_str).collect();
                assert_eq!(described, known.iter().copied().collect(), "{at}");
            }
        }
    }
}

#[test]
fn every_part_of_the_document_is_used() {
    assert_eq!(left_over(&DOCUMENT), ["#/components/securitySchemes/key"]);
}

#[test]
fn the_lists_of_words_are_those_of_the_code() {
    let schemas = &DOCUMENT["components"]["schemas"];
    let types: Vec<&str> = FieldType::ALL.iter().map(|ty| ty.as_str()).collect();
    assert_eq!(schemas["Field"]["properties"]["type"]["enum"], json!(types));
    let scopes: Vec<&str> = Scope::ALL.iter().map(|scope| scope.as_str()).collect();
    let described = &schemas["Me"]["properties"]["scopes"]["items"]["enum"];
    assert_eq!(*described, json!(scopes));
}

const HEAD: &str = "+++\ntitle = \"Management API reference\"\ndescription = \"Every path, parameter, body and answer of the API that writes, made from its OpenAPI 3.1 document.\"\nweight = 81\n[extra]\ngroup = \"Programs\"\n+++\n\n";
const ABOUT: &str = "This page is made from the OpenAPI 3.1 document that every Gesso serves at `/api/v1/manage/openapi.json`. Keys, revisions and errors are explained with examples in [Write through the API](@/build/write-api.md).";

#[test]
fn the_reference_page_is_made_from_the_document() {
    let page = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs-site/content/build/write-api-reference.md"
    );
    let made = reference(&DOCUMENT, HEAD, ABOUT);
    if std::env::var("UPDATE_SNAPSHOTS").ok().as_deref() == Some("1") {
        std::fs::write(page, &made).unwrap();
    }
    let written = std::fs::read_to_string(page).unwrap_or_default();
    assert!(
        written.replace("\r\n", "\n") == made,
        "docs-site/content/build/write-api-reference.md is out of date; UPDATE_SNAPSHOTS=1 cargo test -p gesso-server openapi"
    );
}
