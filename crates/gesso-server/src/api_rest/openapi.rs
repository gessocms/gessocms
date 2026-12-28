//! `/api/v1/openapi.json`: the REST API in the words of OpenAPI 3.1.
//!
//! The file is written by hand. The tests below hold it to the router, to the
//! parser of the parameters and to real answers, and write the reference page
//! of the documentation from it. Refresh that page with
//! `UPDATE_SNAPSHOTS=1 cargo test -p gesso-server openapi`.

use super::{cached, query_pairs};
use crate::http::ApiError;
use axum::body::Bytes;
use axum::http::Uri;
use axum::response::Response;

const DOCUMENT: &str = include_str!("openapi.json");

pub(super) async fn describe(uri: Uri) -> Result<Response, ApiError> {
    if !query_pairs(&uri)?.is_empty() {
        return Err(ApiError::bad_request("unknown parameter"));
    }
    Ok(cached(Bytes::from_static(DOCUMENT.as_bytes())))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::fixture::{self, SECRET};
    use super::super::query::{parse_list_params, OPS};
    use super::super::tests::{get, Reply};
    use super::*;
    use gesso_core::content::FieldType;
    use gesso_db::published::MAX_PAGE_SIZE;
    use serde_json::{json, Value};
    use std::collections::BTreeSet;
    use std::fmt::Write as _;

    fn document() -> Value {
        serde_json::from_str(DOCUMENT).unwrap()
    }

    /// The part that a `$ref` names, or `part` itself.
    pub(crate) fn real<'a>(doc: &'a Value, part: &'a Value) -> &'a Value {
        let Some(name) = part["$ref"].as_str() else {
            return part;
        };
        let found = doc.pointer(name.strip_prefix('#').unwrap());
        found.unwrap_or_else(|| panic!("{name} is not in the document"))
    }

    /// Everything about `value` that `schema` does not allow. Knows the words
    /// that the document uses, and refuses any other.
    pub(crate) fn check(
        doc: &Value,
        schema: &Value,
        value: &Value,
        at: &str,
        wrong: &mut Vec<String>,
    ) {
        let schema = real(doc, schema);
        let words = schema.as_object().unwrap();
        for word in words.keys() {
            let known = [
                "type",
                "description",
                "required",
                "properties",
                "additionalProperties",
                "items",
                "enum",
                "minimum",
                "maximum",
                "default",
                "format",
            ];
            assert!(
                known.contains(&word.as_str()),
                "{at}: {word} is not checked"
            );
        }
        let is = |name: &str| match name {
            "object" => value.is_object(),
            "array" => value.is_array(),
            "string" => value.is_string(),
            "boolean" => value.is_boolean(),
            "integer" => value.is_i64() || value.is_u64(),
            "number" => value.is_number(),
            "null" => value.is_null(),
            other => panic!("{at}: type {other} is not checked"),
        };
        let fits = match &schema["type"] {
            Value::String(name) => is(name),
            Value::Array(names) => names.iter().any(|name| is(name.as_str().unwrap())),
            _ => panic!("{at} has no type"),
        };
        if !fits {
            wrong.push(format!("{at} is {value}"));
            return;
        }
        let choices = schema["enum"].as_array();
        if choices.is_some_and(|choices| !choices.contains(value)) {
            wrong.push(format!("{at} is {value}"));
        }
        for item in value.as_array().into_iter().flatten() {
            check(doc, &schema["items"], item, &format!("{at}[]"), wrong);
        }
        let Some(object) = value.as_object() else {
            return;
        };
        for name in schema["required"].as_array().into_iter().flatten() {
            if !object.contains_key(name.as_str().unwrap()) {
                wrong.push(format!("{at} has no {name}"));
            }
        }
        for (name, value) in object {
            match schema["properties"].get(name) {
                Some(schema) => check(doc, schema, value, &format!("{at}.{name}"), wrong),
                None if schema["additionalProperties"] == false => {
                    wrong.push(format!("{at}.{name} is not described"));
                }
                None => {}
            }
        }
    }

    fn problems(doc: &Value, schema: &str, value: &Value) -> Vec<String> {
        let schema = json!({ "$ref": format!("#/components/schemas/{schema}") });
        let mut wrong = Vec::new();
        check(doc, &schema, value, "answer", &mut wrong);
        wrong
    }

    /// The answer is one that the document promises for `path`.
    #[track_caller]
    fn is_described(doc: &Value, path: &str, reply: &Reply) {
        let status = reply.status.as_u16().to_string();
        let answers = &doc["paths"][path]["get"]["responses"];
        let answer = answers.get(&status);
        let answer = real(
            doc,
            answer.unwrap_or_else(|| panic!("{path} never says {status}")),
        );
        for name in answer["headers"].as_object().into_iter().flatten() {
            assert!(reply.headers.contains_key(name.0), "{path}: {}", name.0);
        }
        match answer.pointer("/content/application~1json/schema") {
            Some(schema) => {
                let mut wrong = Vec::new();
                check(doc, schema, &reply.body, "answer", &mut wrong);
                assert!(wrong.is_empty(), "{path}: {wrong:?}");
            }
            None => assert!(reply.text.is_empty(), "{path}: {}", reply.text),
        }
    }

    #[test]
    fn the_document_and_the_router_have_the_same_paths() {
        let doc = document();
        // OpenAPI has no name for a parameter with slashes in it.
        let plain = |path: &str| {
            let parts = path.split('/').map(|part| match part.starts_with('{') {
                true => "{}",
                false => part,
            });
            parts.collect::<Vec<_>>().join("/")
        };
        let described = doc["paths"].as_object().unwrap();
        let paths: BTreeSet<String> = described.keys().map(|path| plain(path)).collect();
        let served = super::super::rest();
        let served: BTreeSet<String> = served.iter().map(|(path, _)| plain(path)).collect();
        assert_eq!(paths, served);
        for (path, methods) in described {
            let methods: Vec<&String> = methods.as_object().unwrap().keys().collect();
            assert_eq!(methods, ["get"], "{path}");
            let names = path
                .split('/')
                .filter_map(|p| p.strip_prefix('{')?.strip_suffix('}'));
            let parameters = doc["paths"][path]["get"]["parameters"].as_array();
            let parameters = parameters.into_iter().flatten().map(|p| real(&doc, p));
            let in_path = parameters.filter(|p| p["in"] == "path" && p["required"] == true);
            let described: Vec<&str> = in_path.map(|p| p["name"].as_str().unwrap()).collect();
            assert_eq!(described, names.collect::<Vec<_>>(), "{path}");
        }
    }

    #[test]
    fn every_reference_leads_somewhere_and_nothing_is_left_over() {
        // What `expand` puts into `data`, which has no fixed keys.
        let expanded = ["#/components/schemas/Image", "#/components/schemas/File"];
        let mut expanded = expanded.to_vec();
        expanded.sort_unstable();
        assert_eq!(left_over(&document()), expanded);
    }

    /// The parts that nothing refers to.
    pub(crate) fn left_over(doc: &Value) -> Vec<String> {
        fn walk<'a>(value: &'a Value, found: &mut BTreeSet<&'a str>) {
            match value {
                Value::Object(all) => {
                    found.extend(all.get("$ref").and_then(Value::as_str));
                    all.values().for_each(|value| walk(value, found));
                }
                Value::Array(all) => all.iter().for_each(|value| walk(value, found)),
                _ => {}
            }
        }
        let mut used = BTreeSet::new();
        walk(doc, &mut used);
        let mut unused = Vec::new();
        for (kind, parts) in doc["components"].as_object().unwrap() {
            for name in parts.as_object().unwrap().keys() {
                let name = format!("#/components/{kind}/{name}");
                if !used.remove(name.as_str()) {
                    unused.push(name);
                }
            }
        }
        assert!(used.is_empty(), "{used:?}");
        unused.sort();
        unused
    }

    #[test]
    fn the_parameters_are_those_that_are_read() {
        let doc = document();
        let of = |path: &str| {
            let all = doc["paths"][path]["get"]["parameters"].as_array().cloned();
            let all = all.unwrap_or_default().into_iter();
            let all = all
                .map(|p| real(&doc, &p).clone())
                .filter(|p| p["in"] == "query");
            all.collect::<Vec<Value>>()
        };
        let fields: Vec<gesso_core::content::Field> = Vec::new();
        for (path, fields) in [
            ("/api/v1/pages", None),
            ("/api/v1/collections/{collection}/items", Some(&*fields)),
        ] {
            let described = of(path);
            let described: BTreeSet<&str> = described
                .iter()
                .map(|p| p["name"].as_str().unwrap())
                .collect();
            for (name, value) in [
                ("limit", "5"),
                ("cursor", "x"),
                ("sort", "slug"),
                ("filter", "1767225600000"),
                ("anyOf", "1767225600000"),
                ("expand", ""),
                ("language", "pt-BR"),
                ("offset", "1"),
                ("page", "1"),
            ] {
                let key = match name {
                    "filter" => "filter[updatedAt][lt]",
                    "anyOf" => "anyOf[1][updatedAt][lt]",
                    name => name,
                };
                let pairs = [(key.to_owned(), value.to_owned())];
                let read = parse_list_params(&pairs, fields, &[]).is_ok();
                assert_eq!(described.contains(name), read, "{path} {name}");
            }
        }
        let limit = &doc["components"]["parameters"]["limit"]["schema"];
        assert_eq!(limit["maximum"], MAX_PAGE_SIZE);
        assert_eq!(limit["default"], super::super::DEFAULT_PAGE_SIZE);
        let schemas = &doc["components"]["schemas"]["Field"]["properties"];
        let ops: Vec<&str> = OPS.iter().map(|(name, _)| *name).collect();
        assert_eq!(schemas["filters"]["items"]["enum"], json!(ops));
        let types: Vec<&str> = FieldType::ALL.iter().map(|ty| ty.as_str()).collect();
        assert_eq!(schemas["type"]["enum"], json!(types));
        let filter = doc["components"]["parameters"]["filter"]["description"].as_str();
        for op in ops {
            assert!(filter.unwrap().contains(&format!("`{op}`")), "{op}");
        }
        let most = format!("At most {} filters", gesso_db::published::MAX_FILTERS);
        assert!(filter.unwrap().contains(&most));
        let most = format!("At most {}", gesso_db::published::MAX_RELATED);
        assert!(filter.unwrap().contains(&most));
    }

    #[tokio::test]
    async fn real_answers_are_as_described() {
        let pool = crate::http::test_pool().await;
        let site = fixture::seed(&pool).await.site_id;
        fixture::seed_blog(&pool, &site).await;
        sqlx::query("INSERT INTO redirects (id, site_id, source, target_kind, target_id, created_at) SELECT 'r', site_id, 'old', 'page', id, 1 FROM pages WHERE slug = 'about'")
            .execute(&pool)
            .await
            .unwrap();
        let app = crate::http::app(&crate::config::test_config(), pool);
        let doc = document();

        let own = get(&app, "/api/v1/openapi.json").await;
        assert_eq!(own.body, doc);
        let items = "/api/v1/collections/{collection}/items";
        let item = "/api/v1/collections/{collection}/items/{item}";
        for (path, uri, status) in [
            ("/api/v1/openapi.json", "/api/v1/openapi.json", 200),
            ("/api/v1/pages", "/api/v1/pages?limit=1", 200),
            ("/api/v1/pages", "/api/v1/pages?sort=slug", 400),
            ("/api/v1/pages/{path}", "/api/v1/pages/index", 200),
            ("/api/v1/pages/{path}", "/api/v1/pages/old", 301),
            ("/api/v1/pages/{path}", "/api/v1/pages/index?a=1", 400),
            ("/api/v1/pages/{path}", "/api/v1/pages/unreleased", 404),
            ("/api/v1/collections", "/api/v1/collections", 200),
            ("/api/v1/collections", "/api/v1/collections?limit=1", 400),
            (items, "/api/v1/collections/posts/items?limit=2", 200),
            (
                items,
                "/api/v1/collections/articles/items?sort=-title&expand=author.photo,cover,tags&filter[title][contains]=e",
                200,
            ),
            (items, "/api/v1/collections/articles/items?sort=cover", 400),
            (items, "/api/v1/collections/staff/items", 404),
            (item, "/api/v1/collections/articles/items/bread", 200),
            (item, "/api/v1/collections/articles/items/bread?expand=title", 400),
            (item, "/api/v1/collections/articles/items/none", 404),
        ] {
            let reply = get(&app, &uri.replace('[', "%5B").replace(']', "%5D")).await;
            assert_eq!(reply.status.as_u16(), status, "{uri}: {}", reply.text);
            is_described(&doc, path, &reply);
            assert!(!reply.text.contains(SECRET), "{uri}");
        }

        let bread = "/api/v1/collections/articles/items/bread?expand=author.photo,cover,tags";
        let bread = get(&app, bread).await;
        let data = &bread.body["data"]["data"];
        assert_eq!(problems(&doc, "Item", &data["author"]), [""; 0]);
        assert_eq!(problems(&doc, "Item", &data["tags"][0]), [""; 0]);
        assert_eq!(problems(&doc, "Image", &data["cover"]), [""; 0]);
        let photo = &data["author"]["data"]["photo"];
        assert_eq!(problems(&doc, "Image", photo), [""; 0]);

        // A client that writes slashes as `%2F`, which most made ones do.
        let nested = fixture::page;
        let tree = json!({ "id": "root", "kind": "page", "children": [] });
        let pool = crate::http::test_pool().await;
        let site = fixture::site(&pool, "acme.test").await;
        let page = nested(&pool, &site, "docs/setup", "Setup", tree).await;
        gesso_db::published::publish_page(&pool, &page)
            .await
            .unwrap();
        let app = crate::http::app(&crate::config::test_config(), pool);
        for uri in ["/api/v1/pages/docs/setup", "/api/v1/pages/docs%2Fsetup"] {
            let reply = get(&app, uri).await;
            is_described(&doc, "/api/v1/pages/{path}", &reply);
            assert_eq!(reply.body["data"]["title"], "Setup", "{uri}");
        }
    }

    #[tokio::test]
    async fn a_file_is_as_described() {
        let app = crate::testkit::App::new().await;
        let owner = app.person("olga", "owner").await;
        let made = owner.post("/sites/s/collections", json!({ "name": "Papers" }));
        let id = made.await.expect(201).json()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        for field in [
            json!({ "name": "Paper", "key": "paper", "type": "file" }),
            json!({ "name": "Kind", "key": "kind", "type": "select", "options": { "options": [{ "value": "a" }] } }),
        ] {
            let path = format!("/collections/{id}/fields");
            owner.post(&path, field).await.expect(201);
        }
        let file = owner.upload(7).await;
        let item = json!({ "data": { "title": "One", "paper": file["id"], "kind": "a" } });
        let made = owner.post(&format!("/collections/{id}/items"), item).await;
        let item = made.expect(201).json()["id"].as_str().unwrap().to_owned();
        let publish = format!("/items/{item}/publish");
        owner.post(&publish, json!({})).await.expect(200);
        let doc = document();
        let schema = owner.get("/api/v1/collections").await.expect(200).json();
        assert_eq!(problems(&doc, "CollectionList", &schema), [""; 0]);
        let read = owner.get("/api/v1/collections/papers/items/one?expand=paper");
        let read = read.await.expect(200).json();
        assert_eq!(
            problems(&doc, "File", &read["data"]["data"]["paper"]),
            [""; 0]
        );
    }

    /// What a type is called in the reference.
    fn type_name(schema: &Value) -> String {
        if let Some(name) = schema["$ref"].as_str() {
            let name = name.rsplit('/').next().unwrap();
            return format!("[{name}](#{})", name.to_lowercase());
        }
        let name = match &schema["type"] {
            Value::Array(names) => {
                let names: Vec<&str> = names.iter().filter_map(Value::as_str).collect();
                names.join(" or ")
            }
            name => name.as_str().unwrap().to_owned(),
        };
        match name.as_str() {
            "array" => format!("list of {}", type_name(&schema["items"])),
            _ => name,
        }
    }

    fn properties(out: &mut String, schema: &Value) {
        let Some(all) = schema["properties"].as_object() else {
            return;
        };
        out.push_str("| Key | Type | What it is |\n| --- | --- | --- |\n");
        let required = schema["required"].as_array().cloned().unwrap_or_default();
        for (name, schema) in all {
            let optional = match required.contains(&json!(name)) {
                true => "",
                false => " (optional)",
            };
            let mut text = schema["description"].as_str().unwrap_or("").to_owned();
            if let Some(choices) = schema["enum"].as_array() {
                let choices: Vec<_> = choices.iter().filter_map(Value::as_str).collect();
                let gap = if text.is_empty() { "" } else { " " };
                let _ = write!(text, "{gap}One of `{}`.", choices.join("`, `"));
            }
            let kind = type_name(schema);
            let _ = writeln!(out, "| `{name}`{optional} | {kind} | {text} |");
            // A list of small objects that have no name of their own.
            if let Some(inner) = schema["items"]["properties"].as_object() {
                for (key, schema) in inner {
                    let kind = type_name(schema);
                    let _ = writeln!(out, "| `{name}[].{key}` | {kind} | |");
                }
            }
        }
        out.push('\n');
    }

    const HEAD: &str = "+++\ntitle = \"API reference\"\ndescription = \"Every path, parameter and answer of the public REST API, made from its OpenAPI 3.1 document.\"\nweight = 80\n[extra]\ngroup = \"Programs\"\n+++\n\n";
    const ABOUT: &str = "This page is made from the OpenAPI 3.1 document that every Gesso serves at `/api/v1/openapi.json`. Most tools for APIs can read it, for example to make a client in your language. How to sort, filter and page is explained with examples in [Read content through the API](@/build/content-api.md).";

    /// A small answer without a name is told by what it holds.
    fn said(schema: &Value) -> String {
        match &schema["properties"]["data"] {
            Value::Null => type_name(schema),
            data => format!("`data`: {}", type_name(data)),
        }
    }

    fn scope(get: &Value) -> String {
        let scope = get["x-scope"].as_str();
        scope.map_or_else(String::new, |scope| format!(" Needs `{scope}`."))
    }

    pub(crate) fn reference(doc: &Value, head: &str, about: &str) -> String {
        let info = doc["info"]["description"].as_str().unwrap();
        let mut out = format!("{head}{info}\n\n{about}\n\n## Paths\n\n");
        let paths = doc["paths"].as_object().unwrap().iter();
        let each = paths.flat_map(|(path, methods)| {
            let methods = methods.as_object().unwrap().iter();
            methods.map(move |(method, get)| (path, method.to_uppercase(), get))
        });
        for (path, method, get) in each {
            let text = |key: &str| get[key].as_str().unwrap();
            let (title, about) = (text("summary"), text("description"));
            let _ = write!(
                out,
                "### {title}\n\n`{method} {path}`\n\n{about}{}\n\n",
                scope(get)
            );
            let parameters = get["parameters"].as_array().into_iter().flatten();
            let mut parameters = parameters.map(|p| real(doc, p)).peekable();
            if parameters.peek().is_some() {
                out.push_str("| Parameter | In | What it does |\n| --- | --- | --- |\n");
            }
            while let Some(p) = parameters.next() {
                let schema = &p["schema"];
                let mut more = String::new();
                if let Some(most) = schema["maximum"].as_i64() {
                    let least = schema["minimum"].as_i64().unwrap();
                    let _ = write!(more, " {least} to {most}, otherwise {}.", schema["default"]);
                }
                let name = p["name"].as_str().unwrap();
                let place = p["in"].as_str().unwrap();
                let about = p["description"].as_str().unwrap();
                let _ = writeln!(out, "| `{name}` | {place} | {about}{more} |");
                if parameters.peek().is_none() {
                    out.push('\n');
                }
            }
            for (kind, body) in get["requestBody"]["content"]
                .as_object()
                .into_iter()
                .flatten()
            {
                let _ = write!(out, "Send `{kind}` with:\n\n");
                properties(&mut out, &body["schema"]);
            }
            out.push_str("| Status | Answer |\n| --- | --- |\n");
            for (status, answer) in get["responses"].as_object().unwrap() {
                let answer = real(doc, answer);
                let about = answer["description"].as_str().unwrap();
                let schema = answer.pointer("/content/application~1json/schema");
                let body = schema.map(|s| format!(" {}", said(s))).unwrap_or_default();
                let _ = writeln!(out, "| {status} | {about}{body} |");
            }
            out.push('\n');
        }
        out.push_str("## Objects\n\n");
        for (name, schema) in doc["components"]["schemas"].as_object().unwrap() {
            let _ = write!(out, "### {name}\n\n");
            if let Some(about) = schema["description"].as_str() {
                let _ = write!(out, "{about}\n\n");
            }
            properties(&mut out, schema);
        }
        out.truncate(out.trim_end().len());
        out.push('\n');
        out
    }

    #[test]
    fn the_reference_page_is_made_from_the_document() {
        let page = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../docs-site/content/build/api-reference.md"
        );
        let made = reference(&document(), HEAD, ABOUT);
        if std::env::var("UPDATE_SNAPSHOTS").ok().as_deref() == Some("1") {
            std::fs::write(page, &made).unwrap();
        }
        let written = std::fs::read_to_string(page).unwrap_or_default();
        assert!(
            written.replace("\r\n", "\n") == made,
            "docs-site/content/build/api-reference.md is out of date; UPDATE_SNAPSHOTS=1 cargo test -p gesso-server openapi"
        );
    }
}
