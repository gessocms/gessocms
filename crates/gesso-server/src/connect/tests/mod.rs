//! Recorded calls of apps, and the people who connect them. No test talks to
//! a real app: the documents apps describe themselves with come from a small
//! server on this computer.

mod addresses;
mod closed;
mod files;
mod fresh;
mod messages;
mod moved;
mod oauth;
mod people;
mod protocol;
mod quiet;
mod recorded;
mod rights;
mod working;

use super::tools::{Answer, Call, Running, Tool, TOOLS};
use super::Connect;
use crate::testkit::{App, Reply};
use axum::body::Body;
use axum::http::{header, Method, Request};
use gesso_core::content::new_id;
use gesso_core::roles::Permission;
use gesso_db::connections::{self, Level, NewKey};
use serde_json::{json, Value};
use std::sync::Arc;

/// What an app would read about a tool of these tests.
fn no_arguments(name: &str) -> &'static Value {
    let title = match name {
        "test_publish" => "Publish something",
        _ => "Suggest something",
    };
    Box::leak(Box::new(json!({
        "name": name,
        "title": title,
        "description": "For tests.",
        "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
        "annotations": { "readOnlyHint": false, "openWorldHint": false },
    })))
}

/// Says who asks, and leaves a line in the activity list.
fn sign<'a>(call: Call<'a>) -> Running<'a> {
    Box::pin(async move {
        let mut tx = gesso_db::begin_immediate(&call.state.pool).await?;
        let caller = call.caller;
        caller
            .audit(&mut tx, "connection.test", None, "signed")
            .await?;
        tx.commit().await?;
        Ok(Answer::text(format!(
            "{} for {}",
            caller.app, caller.user.0.name
        )))
    })
}

fn far_too_long<'a>(_: Call<'a>) -> Running<'a> {
    Box::pin(async {
        let mut answer = Answer::text("a line\n".repeat(20_000));
        let data = json!({ "all": "x".repeat(10_000) });
        answer.data = data.as_object().cloned();
        Ok(answer)
    })
}

const SUGGEST: Tool = Tool {
    name: "test_suggest",
    told: no_arguments,
    level: Level::Suggest,
    needs: &[],
    run: sign,
};
const DESIGN: Tool = Tool {
    name: "test_design",
    needs: &[Permission::ManageAppearance],
    run: far_too_long,
    ..SUGGEST
};
const PUBLISH: Tool = Tool {
    name: "test_publish",
    level: Level::Publish,
    ..SUGGEST
};
const ALL_LEVELS: &[&Tool] = &[TOOLS[0], &SUGGEST, &DESIGN, &PUBLISH];

/// An application with tools of every level.
async fn app() -> App {
    with_tools(App::new().await)
}

fn with_tools(app: App) -> App {
    app.changed(|state| state.connect = Arc::new(Connect::with(ALL_LEVELS)))
}

/// Someone with this role, and a key of this level that is theirs.
pub(super) async fn key(app: &App, role: &str, level: Level) -> String {
    let who = app.person(&format!("{role} {}", new_id()), role).await;
    key_of(app, &who.id, level).await
}

async fn key_of(app: &App, user_id: &str, level: Level) -> String {
    key_on(app, crate::testkit::SITE, user_id, level).await
}

async fn key_on(app: &App, site: &str, user_id: &str, level: Level) -> String {
    let key = format!("gso_{}", new_id());
    let new = NewKey {
        site_id: site,
        user_id,
        name: "Claude",
        level,
        strong: false,
        token_hash: &crate::auth::hash_secret(&key),
        expires_at: None,
    };
    connections::add_key(
        &app.pool,
        gesso_db::sessions::Asked::Here,
        &new,
        None,
        gesso_db::now_ms(),
    )
    .await
    .unwrap();
    key
}

const VERSION: &str = "2026-07-28";

/// A request of the current revision, with its `_meta` and headers.
fn modern(token: &str, method: &str, mut params: Value) -> Request<Body> {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": VERSION,
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": { "name": "recorded", "version": "1" },
    });
    let mut request = Request::post("/mcp")
        .header(header::HOST, "localhost:4848")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header("mcp-protocol-version", VERSION)
        .header("mcp-method", method);
    if let Some(name) = params["name"].as_str() {
        request = request.header("mcp-name", name);
    }
    let message = json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params });
    request.body(Body::from(message.to_string())).unwrap()
}

/// A request of the generation before it, which has no `_meta`.
fn legacy(token: &str, message: Value) -> Request<Body> {
    Request::post("/mcp")
        .header(header::HOST, "localhost:4848")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json, text/event-stream")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::from(message.to_string()))
        .unwrap()
}

async fn use_tool(app: &App, token: &str, name: &str, arguments: Value) -> Reply {
    let params = json!({ "name": name, "arguments": arguments });
    app.send(modern(token, "tools/call", params)).await
}

/// The text of a tool's answer, and whether it is a refusal.
fn said(reply: Reply) -> (bool, String) {
    let result = &reply.expect(200).json()["result"];
    let text = result["content"][0]["text"].as_str().unwrap();
    (result["isError"] == true, text.to_owned())
}

async fn tool_names(app: &App, token: &str) -> Vec<String> {
    let reply = app.send(modern(token, "tools/list", json!({}))).await;
    let tools = reply.expect(200).json()["result"]["tools"].clone();
    let tools = tools.as_array().unwrap().iter();
    tools
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

async fn get(app: &App, path: &str) -> Reply {
    app.visit(Method::GET, path, "", "http://localhost:4848")
        .await
}
