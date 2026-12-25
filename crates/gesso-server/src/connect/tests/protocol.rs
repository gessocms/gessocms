//! Every line of the contract of `/mcp`, in both generations.

use super::*;
use axum::http::{HeaderName, HeaderValue};

const SERVER: &str = "io.modelcontextprotocol/serverInfo";

fn with(mut request: Request<Body>, name: &'static str, value: Option<&str>) -> Request<Body> {
    let headers = request.headers_mut();
    let name = HeaderName::from_static(name);
    match value {
        Some(value) => headers.insert(name, HeaderValue::from_str(value).unwrap()),
        None => headers.remove(name),
    };
    request
}

#[tokio::test]
async fn an_app_without_a_connection_is_told_where_to_sign_in() {
    let app = app().await;
    let asked = modern("x", "tools/list", json!({}));
    let reply = app.send(with(asked, "authorization", None)).await;
    let reply = reply.expect(401);
    assert_eq!(
        reply.headers[header::WWW_AUTHENTICATE],
        "Bearer resource_metadata=\"http://localhost:4848/.well-known/oauth-protected-resource/mcp\""
    );
    let wrong = format!("gso_{}", "a".repeat(43));
    let reply = app.send(modern(&wrong, "tools/list", json!({}))).await;
    let sent = reply.expect(401).headers[header::WWW_AUTHENTICATE].clone();
    assert!(sent
        .to_str()
        .unwrap()
        .starts_with("Bearer error=\"invalid_token\", "));
    // A token in the address or a session of the editor is none.
    let owner = app.person("Olga", "owner").await;
    let key = key_of(&app, &owner.id, Level::Look).await;
    let path = format!("/api/../mcp?access_token={key}");
    let reply = app.send(
        Request::post(path.trim_start_matches("/api/.."))
            .header(header::HOST, "localhost:4848")
            .body(Body::from("{}"))
            .unwrap(),
    );
    reply.await.expect(401);
}

#[tokio::test]
async fn only_post_from_this_address_gets_an_answer() {
    let app = app().await;
    let key = key(&app, "owner", Level::Look).await;
    for method in [Method::GET, Method::DELETE, Method::PUT] {
        let request = Request::builder()
            .method(method.clone())
            .uri("/mcp")
            .header(header::HOST, "localhost:4848")
            .header(header::AUTHORIZATION, format!("Bearer {key}"))
            .body(Body::empty())
            .unwrap();
        let reply = app.send(request).await;
        // Only POST is open to requests without the editor's own token.
        assert!(matches!(reply.status.as_u16(), 405), "{method}");
    }
    let ask = || modern(&key, "tools/list", json!({}));
    let foreign = with(ask(), "origin", Some("https://evil.test"));
    app.send(foreign).await.expect(403);
    let own = with(ask(), "origin", Some("http://localhost:4848"));
    app.send(own).await.expect(200);
    let elsewhere = with(ask(), "host", Some("www.studio.test"));
    app.send(elsewhere).await.expect(421);
}

#[tokio::test]
async fn the_current_revision_is_answered_as_it_asks() {
    let app = app().await;
    let key = key(&app, "owner", Level::Look).await;
    let reply = app.send(modern(&key, "server/discover", json!({}))).await;
    let reply = reply.expect(200);
    assert_eq!(reply.headers[header::CONTENT_TYPE], "application/json");
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-store");
    assert!(!reply.headers.contains_key("mcp-session-id"));
    let body = reply.json();
    assert_eq!((&body["jsonrpc"], &body["id"]), (&json!("2.0"), &json!(7)));
    let result = &body["result"];
    assert_eq!(
        result["supportedVersions"],
        json!(["2026-07-28", "2025-11-25", "2025-06-18", "2025-03-26"])
    );
    assert_eq!(result["capabilities"], json!({ "tools": {} }));
    assert!(result["instructions"]
        .as_str()
        .unwrap()
        .contains("get_site"));
    let list = app.send(modern(&key, "tools/list", json!({}))).await;
    let list = list.expect(200).json()["result"].clone();
    for result in [result, &list] {
        assert_eq!(result["resultType"], "complete");
        assert_eq!(result["cacheScope"], "private");
        assert!(result["ttlMs"].as_i64().unwrap() > 0);
        assert_eq!(result["_meta"][SERVER]["name"], "gesso");
    }
    let tool = &list["tools"][0];
    assert_eq!(tool["name"], "get_site");
    assert_eq!(tool["title"], "Site overview");
    assert_eq!(tool["annotations"]["readOnlyHint"], true);
    // Only of a tool that writes does it say whether that replaces something.
    assert!(tool["annotations"].get("destructiveHint").is_none());
    assert_eq!(tool["annotations"]["openWorldHint"], false);
    assert_eq!(tool["inputSchema"]["type"], "object");
    let called = use_tool(&app, &key, "get_site", json!({})).await;
    let result = called.expect(200).json()["result"].clone();
    assert_eq!(result["resultType"], "complete");
    assert_eq!(result["isError"], false);
    assert_eq!(result["content"][0]["type"], "text");
}

#[tokio::test]
async fn headers_have_to_say_what_the_request_says() {
    let app = app().await;
    let key = key(&app, "owner", Level::Look).await;
    let call = || modern(&key, "tools/call", json!({ "name": "get_site" }));
    for (name, value) in [
        ("mcp-protocol-version", None),
        ("mcp-protocol-version", Some("2025-11-25")),
        ("mcp-method", None),
        ("mcp-method", Some("tools/list")),
        ("mcp-name", None),
        ("mcp-name", Some("edit_content")),
        ("mcp-name", Some("=?base64?!!?=")),
    ] {
        let reply = app.send(with(call(), name, value)).await.expect(400);
        assert_eq!(reply.json()["error"]["code"], -32020, "{name} {value:?}");
        assert_eq!(reply.json()["id"], 7);
    }
    // "get_site", as a name that does not fit into a header is sent.
    let encoded = with(call(), "mcp-name", Some("=?base64?Z2V0X3NpdGU=?="));
    app.send(encoded).await.expect(200);
}

#[tokio::test]
async fn other_versions_and_methods_are_refused_with_what_there_is() {
    let app = app().await;
    let key = key(&app, "owner", Level::Look).await;
    let body = |params: Value| {
        let message =
            json!({ "jsonrpc": "2.0", "id": "a", "method": "tools/list", "params": params });
        let request = legacy(&key, message);
        with(request, "mcp-method", Some("tools/list"))
    };
    let meta = |version: &str| {
        json!({ "_meta": {
            "io.modelcontextprotocol/protocolVersion": version,
            "io.modelcontextprotocol/clientCapabilities": {},
        } })
    };
    let late = with(
        body(meta("2027-01-01")),
        "mcp-protocol-version",
        Some("2027-01-01"),
    );
    // Of either generation: this one has no `_meta`.
    let early = with(body(json!({})), "mcp-protocol-version", Some("2024-11-05"));
    for (request, version) in [(late, "2027-01-01"), (early, "2024-11-05")] {
        let error = app.send(request).await.expect(400).json()["error"].clone();
        assert_eq!(error["code"], -32022);
        assert_eq!(error["data"]["requested"], version);
        assert_eq!(error["data"]["supported"][0], VERSION);
    }
    for params in [
        json!({}),
        json!({ "_meta": { "io.modelcontextprotocol/clientCapabilities": {} } }),
        json!({ "_meta": { "io.modelcontextprotocol/protocolVersion": VERSION } }),
        json!({ "_meta": { "io.modelcontextprotocol/protocolVersion": 7 } }),
    ] {
        let request = with(body(params), "mcp-protocol-version", Some(VERSION));
        let reply = app.send(request).await.expect(400);
        assert_eq!(reply.json()["error"]["code"], -32602);
        assert_eq!(reply.json()["id"], "a");
    }
    for method in ["resources/list", "prompts/list", "ping", "initialize"] {
        let reply = app.send(modern(&key, method, json!({}))).await.expect(404);
        assert_eq!(reply.json()["error"]["code"], -32601, "{method}");
    }
    let reply = use_tool(&app, &key, "delete_site", json!({})).await;
    assert_eq!(reply.expect(200).json()["error"]["code"], -32602);
    for params in [
        json!({ "name": "get_site", "arguments": ["overview"] }),
        json!({ "name": "get_site", "arguments": "overview" }),
    ] {
        let reply = app.send(modern(&key, "tools/call", params)).await;
        assert_eq!(reply.expect(400).json()["error"]["code"], -32602);
    }
    let paged = modern(&key, "tools/list", json!({ "cursor": "2" }));
    let reply = app.send(paged).await.expect(400);
    assert_eq!(reply.json()["error"]["code"], -32602);
}

#[tokio::test]
async fn the_generation_before_works_on_the_same_route() {
    let app = app().await;
    let key = key(&app, "owner", Level::Look).await;
    let ask = |method: &str, params: Value| {
        legacy(
            &key,
            json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }),
        )
    };
    for (asked, given) in [
        ("2025-11-25", "2025-11-25"),
        ("2025-06-18", "2025-06-18"),
        ("2025-03-26", "2025-03-26"),
        ("2024-11-05", "2025-11-25"),
        ("2026-07-28", "2025-11-25"),
    ] {
        let hello = ask(
            "initialize",
            json!({
                "protocolVersion": asked, "capabilities": {},
                "clientInfo": { "name": "recorded", "version": "1" },
            }),
        );
        let reply = app.send(hello).await.expect(200);
        assert!(!reply.headers.contains_key("mcp-session-id"));
        let result = reply.json()["result"].clone();
        assert_eq!(result["protocolVersion"], given);
        assert_eq!(result["serverInfo"]["name"], "gesso");
        assert_eq!(result["capabilities"], json!({ "tools": {} }));
    }
    let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
    let reply = app.send(legacy(&key, ready)).await.expect(202);
    assert_eq!(reply.text, "");
    // Later requests name the version, and some clients send a session anyway.
    let next = |request| {
        let request = with(request, "mcp-protocol-version", Some("2025-11-25"));
        with(request, "mcp-session-id", Some("made-up"))
    };
    let reply = app.send(next(ask("ping", json!({})))).await;
    assert_eq!(reply.expect(200).json()["result"], json!({}));
    let reply = app.send(next(ask("tools/list", json!({})))).await;
    let result = reply.expect(200).json()["result"].clone();
    assert_eq!(result["tools"][0]["name"], "get_site");
    assert!(result.get("resultType").is_none());
    let call = ask("tools/call", json!({ "name": "get_site", "arguments": {} }));
    let result = app.send(next(call)).await.expect(200).json()["result"].clone();
    assert_eq!(result["isError"], false);
    for (method, params, code) in [
        ("server/discover", json!({}), -32602),
        ("resources/list", json!({}), -32601),
        ("tools/call", json!({ "name": "nope" }), -32602),
        ("tools/call", json!({}), -32602),
    ] {
        let reply = app.send(ask(method, params)).await;
        assert_eq!(reply.json()["error"]["code"], code, "{method}");
    }
}

#[tokio::test]
async fn what_is_no_request_is_refused() {
    let app = app().await;
    let key = key(&app, "owner", Level::Look).await;
    let raw = |body: &str| {
        let mut request = legacy(&key, json!({}));
        *request.body_mut() = Body::from(body.to_owned());
        request
    };
    for (body, code) in [
        ("{", -32700),
        ("", -32700),
        ("[]", -32600),
        ("{\"id\":1,\"method\":\"ping\"}", -32600),
        (
            "{\"jsonrpc\":\"2.0\",\"id\":null,\"method\":\"ping\"}",
            -32600,
        ),
        ("{\"jsonrpc\":\"2.0\",\"id\":1}", -32600),
        (
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\",\"params\":[]}",
            -32600,
        ),
    ] {
        let reply = app.send(raw(body)).await.expect(400);
        assert_eq!(reply.json()["error"]["code"], code, "{body}");
        assert_eq!(reply.json()["id"], Value::Null);
    }
    let large = format!("{{\"a\":\"{}\"}}", "a".repeat(256 * 1024));
    app.send(raw(&large)).await.expect(413);
}

/// Several messages in one request, as revision 2025-03-26 has them.
#[tokio::test]
async fn the_first_revision_may_send_several_messages_at_once() {
    let app = app().await;
    let owner = app.person("Olga", "owner").await;
    let key = key_of(&app, &owner.id, Level::Suggest).await;
    let message = |id: Value, method: &str, params: Value| {
        let mut message = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        if !id.is_null() {
            message["id"] = id;
        }
        message
    };
    let call = |id: i64| message(json!(id), "tools/call", json!({ "name": "test_suggest" }));
    let batch = json!([
        message(json!("a"), "ping", json!({})),
        message(Value::Null, "notifications/initialized", json!({})),
        call(2),
        { "id": 3 },
        message(json!(4), "nope", json!({})),
        message(json!(5), "initialize", json!({ "protocolVersion": "2025-03-26" })),
    ]);
    let reply = app.send(legacy(&key, batch.clone())).await.expect(200);
    let answers = reply.json();
    let answers = answers.as_array().unwrap();
    let ids: Vec<&Value> = answers.iter().map(|one| &one["id"]).collect();
    assert_eq!(
        ids,
        [&json!("a"), &json!(2), &Value::Null, &json!(4), &json!(5)]
    );
    assert_eq!(answers[0]["result"], json!({}));
    assert_eq!(answers[1]["result"]["isError"], false);
    assert_eq!(answers[2]["error"]["code"], -32600);
    assert_eq!(answers[3]["error"]["code"], -32601);
    // The standard keeps the greeting out of a batch.
    assert_eq!(answers[4]["error"]["code"], -32600);

    // Nothing to answer.
    let quiet = json!([message(Value::Null, "notifications/initialized", json!({}))]);
    let reply = app.send(legacy(&key, quiet)).await.expect(202);
    assert_eq!(reply.text, "");

    // Every call in it counts.
    let limits = json!({ "perMinute": 600, "perDay": 5, "edits": 100, "kilobytes": 256 });
    owner.put("/connect/limits", limits).await.expect(200);
    let calls: Vec<Value> = (0..8).map(call).collect();
    let answers = app.send(legacy(&key, json!(calls))).await.expect(200);
    let answers = answers.json();
    let done = answers.as_array().unwrap().iter();
    let done = done.filter(|one| one["result"]["isError"] == false).count();
    assert_eq!(done, 4, "one was used before");

    // Not in the revisions after it, and not without an end.
    let later = with(
        legacy(&key, batch.clone()),
        "mcp-protocol-version",
        Some("2025-06-18"),
    );
    let reply = app.send(later).await.expect(400).json();
    assert_eq!(reply["error"]["code"], -32600);
    let first = with(
        legacy(&key, batch),
        "mcp-protocol-version",
        Some("2025-03-26"),
    );
    app.send(first).await.expect(200);
    for many in [vec![], vec![message(json!(1), "ping", json!({})); 51]] {
        let reply = app.send(legacy(&key, json!(many))).await.expect(400).json();
        assert_eq!(reply["error"]["code"], -32600);
    }
}

#[tokio::test]
async fn each_role_gets_the_tools_of_the_level_and_no_more() {
    let app = app().await;
    let (look, suggest, design, publish) =
        ("get_site", "test_suggest", "test_design", "test_publish");
    let all = [look, suggest, design, publish];
    for (role, level, open) in [
        ("owner", Level::Look, &all[..1]),
        ("owner", Level::Suggest, &all[..3]),
        ("owner", Level::Publish, &all[..]),
        ("editor", Level::Look, &all[..1]),
        ("editor", Level::Suggest, &all[..3]),
        ("editor", Level::Publish, &all[..]),
        ("contributor", Level::Look, &all[..1]),
        ("contributor", Level::Suggest, &all[..2]),
        ("contributor", Level::Publish, &all[..2]),
        ("reviewer", Level::Look, &all[..1]),
        ("reviewer", Level::Publish, &all[..1]),
        ("viewer", Level::Look, &all[..1]),
        ("viewer", Level::Publish, &all[..1]),
    ] {
        let key = key(&app, role, level).await;
        assert_eq!(tool_names(&app, &key).await, open, "{role} {level:?}");
        for tool in all {
            let (refused, text) = said(use_tool(&app, &key, tool, json!({})).await);
            assert_eq!(refused, !open.contains(&tool), "{role} {level:?} {tool}");
            if refused {
                let code = match role {
                    "contributor" if tool == design && level > Level::Look => "needs_design: ",
                    _ => "needs_person: ",
                };
                assert!(text.starts_with(code), "{role} {level:?}: {text}");
                assert!(text.ends_with("Nothing was changed."), "{text}");
            }
        }
    }
}

#[tokio::test]
async fn a_change_of_role_counts_from_the_next_call_on() {
    let app = app().await;
    let ed = app.person("Ed", "editor").await;
    let key = key_of(&app, &ed.id, Level::Publish).await;
    assert_eq!(tool_names(&app, &key).await.len(), 4);
    let role = |role: &'static str| {
        sqlx::query("UPDATE users SET role = ? WHERE id = ?")
            .bind(role)
            .bind(&ed.id)
            .execute(&app.pool)
    };
    role("viewer").await.unwrap();
    assert_eq!(tool_names(&app, &key).await, ["get_site"]);
    let (refused, text) = said(use_tool(&app, &key, "test_publish", json!({})).await);
    assert!(refused && text.contains("The person this connection belongs to"));
    role("editor").await.unwrap();
    assert_eq!(tool_names(&app, &key).await.len(), 4);
    // The role now asks for a second step, and this person agreed without one.
    let roles = [gesso_core::roles::Role::Editor];
    gesso_db::two_factor::set_required_roles(&app.pool, gesso_db::sessions::Asked::Here, &roles)
        .await
        .unwrap();
    app.send(modern(&key, "tools/list", json!({})))
        .await
        .expect(401);
    gesso_db::two_factor::set_required_roles(&app.pool, gesso_db::sessions::Asked::Here, &[])
        .await
        .unwrap();
    app.send(modern(&key, "tools/list", json!({})))
        .await
        .expect(200);
    sqlx::query("DELETE FROM users WHERE id = ?")
        .bind(&ed.id)
        .execute(&app.pool)
        .await
        .unwrap();
    app.send(modern(&key, "tools/list", json!({})))
        .await
        .expect(401);
}

#[tokio::test]
async fn wrong_arguments_are_explained() {
    let app = app().await;
    let key = key(&app, "owner", Level::Look).await;
    for (arguments, code, names) in [
        (
            json!({ "section": "all" }),
            "unknown_field",
            "Arguments: part.",
        ),
        (json!({ "part": "everything" }), "value_refused", "overview"),
        (json!({ "part": 3 }), "value_refused", "wrong value"),
    ] {
        let reply = use_tool(&app, &key, "get_site", arguments).await;
        let result = reply.expect(200).json()["result"].clone();
        assert_eq!(result["structuredContent"]["error"], code);
        let (refused, text) = (
            result["isError"] == true,
            result["content"][0]["text"].as_str().unwrap(),
        );
        assert!(
            refused && text.starts_with(code) && text.contains(names),
            "{text}"
        );
        assert!(text.ends_with("Nothing was changed."));
    }
}

#[tokio::test]
async fn a_long_wrong_value_does_not_come_back_whole() {
    let app = app().await;
    let key = key(&app, "owner", Level::Look).await;
    for arguments in [
        json!({ "part": "A".repeat(200_000) }),
        json!({ "part": "ü".repeat(100_000) }),
        json!({ "A".repeat(200_000): 1 }),
    ] {
        let (refused, text) = said(use_tool(&app, &key, "get_site", arguments).await);
        assert!(refused && text.len() < 1_000, "{} bytes", text.len());
        // Both ends of the reason count: what was sent, and what is allowed.
        assert!(text.contains("overview") || text.contains("Arguments: part."));
        assert!(text.ends_with("Nothing was changed."), "{text}");
    }
}

#[tokio::test]
async fn an_answer_never_exceeds_what_apps_take() {
    let app = app().await;
    let key = key(&app, "owner", Level::Suggest).await;
    let reply = use_tool(&app, &key, "test_design", json!({})).await;
    let result = reply.expect(200).json()["result"].clone();
    let text = result["content"][0]["text"].as_str().unwrap();
    assert!(text.len() <= 48_000 && text.chars().count() <= 40_000);
    assert!(text.ends_with("Ask for a smaller part.]"));
    assert!(result.get("structuredContent").is_none());
}

#[tokio::test]
async fn an_app_that_asks_too_much_has_to_wait() {
    let app = app().await;
    let owner = app.person("Olga", "owner").await;
    let key = key_of(&app, &owner.id, Level::Suggest).await;
    let limits = json!({ "perMinute": 3, "perDay": 5, "edits": 100, "kilobytes": 1 });
    owner.put("/connect/limits", limits).await.expect(200);
    let at = |minute: i64| {
        sqlx::query("UPDATE ai_connections SET minute = minute + ?")
            .bind(minute)
            .execute(&app.pool)
    };
    // A minute can end between two calls, so ask until it says no.
    let mut calls = 0;
    let text = loop {
        let (refused, text) = said(use_tool(&app, &key, "test_suggest", json!({})).await);
        if refused {
            break text;
        }
        calls += 1;
        assert!(calls <= 5);
    };
    assert!(text.starts_with("slow_down: "), "{text}");
    // Looking at the list costs nothing.
    assert_eq!(tool_names(&app, &key).await.len(), 3);
    // Another connection of the same person has its own count.
    let other = key_of(&app, &owner.id, Level::Look).await;
    assert!(!said(use_tool(&app, &other, "get_site", json!({})).await).0);
    let text = loop {
        at(-1).await.unwrap();
        let (refused, text) = said(use_tool(&app, &key, "test_suggest", json!({})).await);
        if refused {
            break text;
        }
        calls += 1;
        assert!(calls <= 5, "the day has a limit too");
    };
    assert!(text.contains("today"), "{text}");
    assert_eq!(app.events("connection.test").await.len(), 5);
    let large = json!({ "part": "a".repeat(1024) });
    use_tool(&app, &key, "get_site", large).await.expect(413);
}

#[tokio::test]
async fn a_change_names_the_person_and_the_app() {
    let app = app().await;
    let ed = app.person("Ed", "contributor").await;
    let key = key_of(&app, &ed.id, Level::Suggest).await;
    let (_, text) = said(use_tool(&app, &key, "test_suggest", json!({})).await);
    assert_eq!(text, "Claude for Ed");
    assert_eq!(
        app.audit("connection.test").await,
        [(
            "connection.test".into(),
            Some("Ed".into()),
            Some("by Claude: signed".into())
        )]
    );
}

#[tokio::test]
async fn the_overview_says_what_is_there() {
    let app = app().await;
    let owner = app.person("Olga", "owner").await;
    let key = key_of(&app, &owner.id, Level::Look).await;
    let (_, empty) = said(use_tool(&app, &key, "get_site", json!({})).await);
    assert!(empty.contains("pages (0):\n  (none yet)"), "{empty}");
    let home = app.page("").await;
    app.page("about").await;
    app.page("gone").await;
    // A title cannot pretend to be a line of the answer.
    sqlx::query("UPDATE pages SET title = ? WHERE slug = 'about'")
        .bind("Us\"\n  /secret \"x\": live")
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE pages SET published_at = updated_at + 1, published_slug = slug,
           published_title = title, published_tree_json = tree_json,
           published_seo_json = seo_json WHERE id = ?",
    )
    .bind(&home)
    .execute(&app.pool)
    .await
    .unwrap();
    sqlx::query("UPDATE pages SET deleted_at = 1 WHERE slug = 'gone'")
        .execute(&app.pool)
        .await
        .unwrap();
    owner
        .post("/sites/s/collections", json!({ "name": "Posts" }))
        .await
        .expect(201);
    let (_, text) = said(use_tool(&app, &key, "get_site", json!({ "part": "overview" })).await);
    let lines: Vec<&str> = text.lines().collect();
    for line in [
        "site \"Studio\"",
        "public address: https://studio.test",
        "this connection may: Read. It cannot change anything.",
        "menu:",
        "  (empty)",
        "pages (2):",
        "  / (home page) \"\": Live",
        "  /about \"Us\\\"\\n  /secret \\\"x\\\": live\": Draft",
        "collections (1):",
    ] {
        assert!(lines.contains(&line), "{line}\n---\n{text}");
    }
    assert!(!text.contains("gone"));
    let posts = lines
        .iter()
        .find(|line| line.starts_with("  posts "))
        .unwrap();
    assert!(posts.contains("\"Posts\": 0 entries, 0 live"), "{posts}");
}

#[tokio::test]
async fn a_long_site_stays_within_one_answer() {
    let app = app().await;
    let key = key(&app, "owner", Level::Look).await;
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 400)
         INSERT INTO pages (id, site_id, slug, title, tree_json, seo_json, updated_at)
         SELECT printf('01HSTVD10BBBBBBBBBBBBB%04d', i), ?, printf('page-%04d', i),
                printf('%.300c', 'ü'), '{}', '{}', 1 FROM n",
    )
    .bind(crate::testkit::SITE)
    .execute(&app.pool)
    .await
    .unwrap();
    let (_, text) = said(use_tool(&app, &key, "get_site", json!({})).await);
    assert!(text.contains("pages (400):") && text.contains("... and 300 more"));
    assert!(text.len() < 40_000, "{}", text.len());
}
