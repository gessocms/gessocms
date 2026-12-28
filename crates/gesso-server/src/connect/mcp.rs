//! `POST /mcp`, in both generations of the protocol.
//!
//! A request of revision 2026-07-28 says so in its `_meta` and stands alone.
//! Clients of the generation before open with `initialize`. Neither gets a
//! session: every request carries its token, and what a connection may do is
//! read again each time.

use super::tools::{self, Caller, Code, Problem, Refusal, Tool};
use super::words::{self, protocol as say, refused};
use crate::auth::AuthUser;
use crate::http::{AppState, ClientIp};
use axum::body::Body;
use axum::extract::State;
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use base64::Engine;
use gesso_db::connections;
use gesso_db::sessions::SessionUser;
use serde_json::{json, Map, Value};

pub(super) const MODERN: &str = "2026-07-28";
/// Newest first.
const LEGACY: [&str; 3] = ["2025-11-25", "2025-06-18", BATCHES];
/// The one revision in which a request can hold several messages. A server
/// that names it has to take them. Clients of it send no version header.
const BATCHES: &str = "2025-03-26";
/// Most messages in one request. Apps send a handful.
const MAX_BATCH: usize = 50;
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const CAPABILITIES_KEY: &str = "io.modelcontextprotocol/clientCapabilities";
const SERVER_KEY: &str = "io.modelcontextprotocol/serverInfo";
/// How long an app may keep what it learned about this server. The rights are
/// checked on every call whatever it kept.
const TTL_MS: u32 = 300_000;

mod code {
    pub(super) const PARSE: i32 = -32700;
    pub(super) const REQUEST: i32 = -32600;
    pub(super) const METHOD: i32 = -32601;
    pub(super) const PARAMS: i32 = -32602;
    pub(super) const INTERNAL: i32 = -32603;
    pub(super) const HEADER: i32 = -32020;
    pub(super) const VERSION: i32 = -32022;
}

/// An answer that is an error of the protocol, not of a tool.
struct Wrong {
    status: StatusCode,
    code: i32,
    message: String,
    data: Option<Value>,
}

impl Wrong {
    fn new(status: StatusCode, code: i32, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            data: None,
        }
    }

    fn message(self, id: Value) -> (StatusCode, Value) {
        let mut error = json!({ "code": self.code, "message": self.message });
        if let Some(data) = self.data {
            error["data"] = data;
        }
        let body = json!({ "jsonrpc": "2.0", "id": id, "error": error });
        (self.status, body)
    }

    fn reply(self, id: Value) -> Response {
        let (status, body) = self.message(id);
        (status, Json(body)).into_response()
    }
}

pub(super) async fn call(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let mut response = answer(&state, ip.to_string(), &headers, body).await;
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn answer(state: &AppState, ip: String, headers: &HeaderMap, body: Body) -> Response {
    if headers
        .get(header::ORIGIN)
        .is_some_and(|origin| origin.as_bytes() != state.origin.as_bytes())
    {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(token) = bearer(headers) else {
        return unauthorized(state, false);
    };
    let hash = crate::auth::hash_secret(token);
    let kilobytes = match caller(state, &hash, &ip).await {
        Ok(Some(caller)) => caller.limits.kilobytes,
        Ok(None) => return unauthorized(state, true),
        Err(error) => return broken(&error, Value::Null),
    };
    let bad =
        |code, message: &str| Wrong::new(StatusCode::BAD_REQUEST, code, message).reply(Value::Null);
    let size = usize::try_from(kilobytes).unwrap_or_default() * 1024;
    let Ok(body) = axum::body::to_bytes(body, size).await else {
        let message = say::too_large(kilobytes);
        return Wrong::new(StatusCode::PAYLOAD_TOO_LARGE, code::REQUEST, message)
            .reply(Value::Null);
    };
    let Ok(message) = serde_json::from_slice::<Value>(&body) else {
        return bad(code::PARSE, say::NOT_JSON);
    };
    drop(body);
    // A body takes as long as its sender likes. Meanwhile somebody may have
    // ended the connection, or given its person another role.
    let caller = match caller(state, &hash, &ip).await {
        Ok(Some(caller)) => caller,
        Ok(None) => return unauthorized(state, true),
        Err(error) => return broken(&error, Value::Null),
    };
    let Value::Array(messages) = message else {
        let Some(message) = Message::read(message) else {
            return bad(code::REQUEST, say::NOT_A_MESSAGE);
        };
        return match one(state, &caller, headers, message).await {
            Some((status, answer)) => (status, Json(answer)).into_response(),
            None => StatusCode::ACCEPTED.into_response(),
        };
    };
    if text(headers, "mcp-protocol-version").is_some_and(|version| version != BATCHES) {
        return bad(code::REQUEST, say::NO_BATCH);
    }
    if messages.is_empty() || messages.len() > MAX_BATCH {
        return bad(code::REQUEST, &say::batch(MAX_BATCH));
    }
    batch(state, &hash, &ip, headers, messages).await
}

/// Messages one after the other, each as if it had come alone.
async fn batch(
    state: &AppState,
    hash: &[u8],
    ip: &str,
    headers: &HeaderMap,
    messages: Vec<Value>,
) -> Response {
    let mut answers = Vec::new();
    for message in messages {
        let refuse = |message: &str| {
            let wrong = Wrong::new(StatusCode::BAD_REQUEST, code::REQUEST, message);
            wrong.message(Value::Null).1
        };
        let Some(message) = Message::read(message) else {
            answers.push(refuse(say::NOT_A_MESSAGE));
            continue;
        };
        if message.method == "initialize" {
            let mut answer = refuse(say::GREETING_ALONE);
            answer["id"] = message.id.unwrap_or_default();
            answers.push(answer);
            continue;
        }
        // Somebody may have ended the connection since the message before.
        let caller = match caller(state, hash, ip).await {
            Ok(Some(caller)) => caller,
            Ok(None) => return unauthorized(state, true),
            Err(error) => return broken(&error, Value::Null),
        };
        if let Some((_, answer)) = one(state, &caller, headers, message).await {
            answers.push(answer);
        }
    }
    match answers.is_empty() {
        true => StatusCode::ACCEPTED.into_response(),
        false => Json(answers).into_response(),
    }
}

/// Who a token belongs to and what they may do, as it is now.
async fn caller(
    state: &AppState,
    hash: &[u8],
    ip: &str,
) -> Result<Option<Caller>, gesso_db::DbError> {
    let seen = connections::lookup(&state.pool, hash, gesso_db::now_ms()).await?;
    // An app reads and writes the whole site, so there is none for people who
    // work on a part of it.
    let whole = |seen: &connections::Connected| !seen.rights.reach().is_limited();
    let Some(seen) = seen.filter(|seen| !seen.needs_two_factor && whole(seen)) else {
        return Ok(None);
    };
    let limits = connections::limits(&state.pool).await?;
    Ok(Some(Caller {
        app: seen.name,
        site: seen.site_id,
        level: seen.level.within(seen.rights.access()),
        user: AuthUser(SessionUser {
            session: None,
            user_id: seen.user_id,
            name: seen.user_name,
            role: seen.rights.role,
            design: seen.rights.design,
            messages: false,
            own: seen.rights.own,
            strong: seen.strong,
            needs_two_factor: false,
            visits_until: None,
        }),
        ip: Some(ip.to_owned()),
        limits,
        connection: seen.id,
        last_used_at: seen.last_used_at,
    }))
}

/// The answer to one message, or nothing for a notification.
async fn one(
    state: &AppState,
    caller: &Caller,
    headers: &HeaderMap,
    message: Message,
) -> Option<(StatusCode, Value)> {
    let now = gesso_db::now_ms();
    // Counting a call notes the time as well.
    if message.method != "tools/call" {
        let used = connections::touch(&state.pool, &caller.connection, caller.last_used_at, now);
        if let Err(error) = used.await {
            // Reading works while somebody else writes for long.
            tracing::debug!(%error, "could not note the use of a connection");
        }
    }
    // Nothing here waits for a notification.
    let id = message.id.clone()?;
    let modern = match message.generation(headers) {
        Ok(modern) => modern,
        Err(wrong) => return Some(wrong.message(id)),
    };
    Some(match dispatch(state, caller, &message, modern, now).await {
        Ok(mut result) => {
            if modern {
                result["resultType"] = json!("complete");
                result["_meta"][SERVER_KEY] = server_info();
            }
            let answer = json!({ "jsonrpc": "2.0", "id": id, "result": result });
            (StatusCode::OK, answer)
        }
        // The older generation reports these with a plain 200.
        Err(wrong) if !modern => Wrong {
            status: StatusCode::OK,
            ..wrong
        }
        .message(id),
        Err(wrong) => wrong.message(id),
    })
}

async fn dispatch(
    state: &AppState,
    caller: &Caller,
    message: &Message,
    modern: bool,
    now: i64,
) -> Result<Value, Wrong> {
    match (message.method.as_str(), modern) {
        ("initialize", false) => {
            let asked = message.params["protocolVersion"].as_str().unwrap_or("");
            let version = LEGACY.into_iter().find(|known| *known == asked);
            Ok(json!({
                "protocolVersion": version.unwrap_or(LEGACY[0]),
                "capabilities": { "tools": {} },
                "serverInfo": server_info(),
                "instructions": words::INSTRUCTIONS,
            }))
        }
        ("ping", false) => Ok(json!({})),
        ("server/discover", true) => Ok(json!({
            "supportedVersions": supported(),
            "capabilities": { "tools": {} },
            "instructions": words::INSTRUCTIONS,
            "ttlMs": TTL_MS,
            "cacheScope": "private",
        })),
        ("tools/list", _) => {
            if !message.params["cursor"].is_null() {
                return Err(params(say::NO_CURSOR));
            }
            let tools = state.connect.tools.iter();
            let open: Vec<Value> = tools
                .filter(|tool| caller.has(tool))
                .map(|tool| tool.listed().clone())
                .collect();
            let mut result = json!({ "tools": open });
            if modern {
                result["ttlMs"] = json!(TTL_MS);
                result["cacheScope"] = json!("private");
            }
            Ok(result)
        }
        ("tools/call", _) => call_tool(state, caller, &message.params, now).await,
        (method, _) => {
            let method: String = method.chars().take(100).collect();
            let message = say::no_method(&method);
            Err(Wrong::new(StatusCode::NOT_FOUND, code::METHOD, message))
        }
    }
}

async fn call_tool(
    state: &AppState,
    caller: &Caller,
    params_sent: &Value,
    now: i64,
) -> Result<Value, Wrong> {
    let name = params_sent["name"].as_str();
    let args = match &params_sent["arguments"] {
        Value::Null => Some(Map::new()),
        Value::Object(args) => Some(args.clone()),
        _ => None,
    };
    let (Some(name), Some(args)) = (name, args) else {
        return Err(params(say::NO_NAME));
    };
    let known = state.connect.tools.iter().find(|tool| tool.name == name);
    let Some(tool) = known else {
        let name: String = name.chars().take(100).collect();
        return Err(Wrong::new(
            StatusCode::OK,
            code::PARAMS,
            say::no_tool(&name),
        ));
    };
    match run_counted(state, caller, tool, args, now).await {
        Ok(answer) => {
            let mut content = vec![json!({ "type": "text", "text": answer.text })];
            for picture in answer.pictures {
                let data = base64::engine::general_purpose::STANDARD.encode(picture.bytes);
                content.push(json!({ "type": "image", "data": data, "mimeType": picture.mime }));
            }
            let mut result = json!({ "content": content, "isError": false });
            if let Some(data) = answer.data {
                result["structuredContent"] = Value::Object(data);
            }
            Ok(result)
        }
        Err(Problem::Refused(refusal)) => Ok(json!({
            "content": [{ "type": "text", "text": refusal.text() }],
            "structuredContent": { "error": refusal.code.as_str() },
            "isError": true,
        })),
        Err(Problem::Broken(error)) => {
            tracing::error!(tool = tool.name, error = ?error, "a tool failed");
            Err(Wrong::new(
                StatusCode::INTERNAL_SERVER_ERROR,
                code::INTERNAL,
                say::FAILED,
            ))
        }
    }
}

async fn run_counted(
    state: &AppState,
    caller: &Caller,
    tool: &Tool,
    args: Map<String, Value>,
    now: i64,
) -> Result<tools::Answer, Problem> {
    let limits = &caller.limits;
    let counted = connections::count_call(&state.pool, &caller.connection, now, limits).await?;
    if let Err(limit) = counted {
        let calls = match limit {
            connections::Spent::Minute => limits.per_minute,
            connections::Spent::Day => limits.per_day,
        };
        return Err(Refusal::new(Code::SlowDown, refused::spent(limit, calls))
            .allowed(refused::SPENT_ALLOWED)
            .next(refused::spent_next(limit))
            .into());
    }
    if let Some(refusal) = caller.refuses(tool) {
        return Err(refusal.into());
    }
    if let Some(refusal) = caller.waits(state, tool) {
        return Err(refusal.into());
    }
    tools::run(tool, state, caller, args).await
}

struct Message {
    /// `None` for a notification.
    id: Option<Value>,
    method: String,
    params: Value,
}

impl Message {
    fn read(message: Value) -> Option<Self> {
        let Value::Object(mut message) = message else {
            return None;
        };
        if message.get("jsonrpc") != Some(&json!("2.0")) {
            return None;
        }
        let id = message.remove("id");
        if !matches!(id, None | Some(Value::String(_) | Value::Number(_))) {
            return None;
        }
        let method = message.get("method")?.as_str()?.to_owned();
        let params = message.remove("params").unwrap_or_else(|| json!({}));
        params.is_object().then_some(Self { id, method, params })
    }

    /// Whether this is a request of the current revision, checked as that asks.
    fn generation(&self, headers: &HeaderMap) -> Result<bool, Wrong> {
        let meta = &self.params["_meta"];
        let version = &meta[VERSION_KEY];
        let header = text(headers, "mcp-protocol-version");
        let modern =
            !version.is_null() || header == Some(MODERN) || self.method == "server/discover";
        if !modern {
            return match header {
                Some(header) if self.method != "initialize" && !LEGACY.contains(&header) => {
                    Err(unsupported(header))
                }
                _ => Ok(false),
            };
        }
        let Some(version) = version.as_str() else {
            return Err(params(say::NEED_VERSION));
        };
        if header != Some(version) {
            return Err(mismatch("MCP-Protocol-Version", VERSION_KEY));
        }
        if version != MODERN {
            return Err(unsupported(version));
        }
        if !meta[CAPABILITIES_KEY].is_object() {
            return Err(params(say::NEED_VERSION));
        }
        if text(headers, "mcp-method") != Some(&self.method) {
            return Err(mismatch("Mcp-Method", "method"));
        }
        if self.method == "tools/call" {
            let sent = text(headers, "mcp-name").and_then(decoded);
            if sent.is_none() || sent.as_deref() != self.params["name"].as_str() {
                return Err(mismatch("Mcp-Name", "params.name"));
            }
        }
        Ok(true)
    }
}

fn text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut all = headers.get_all(name).iter();
    let one = all.next()?.to_str().ok()?.trim();
    all.next().is_none().then_some(one)
}

/// A name that does not fit into a header comes as `=?base64?...?=`.
fn decoded(value: &str) -> Option<String> {
    match value
        .strip_prefix("=?base64?")
        .and_then(|rest| rest.strip_suffix("?="))
    {
        Some(encoded) => {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(encoded)
                .ok()?;
            String::from_utf8(bytes).ok()
        }
        None => Some(value.to_owned()),
    }
}

fn supported() -> Vec<&'static str> {
    std::iter::once(MODERN).chain(LEGACY).collect()
}

fn unsupported(requested: &str) -> Wrong {
    let requested: String = requested.chars().take(40).collect();
    Wrong {
        data: Some(json!({ "supported": supported(), "requested": requested })),
        ..Wrong::new(StatusCode::BAD_REQUEST, code::VERSION, say::VERSION)
    }
}

fn mismatch(name: &str, wants: &str) -> Wrong {
    Wrong::new(
        StatusCode::BAD_REQUEST,
        code::HEADER,
        say::header(name, wants),
    )
}

fn params(message: &str) -> Wrong {
    Wrong::new(StatusCode::BAD_REQUEST, code::PARAMS, message)
}

fn server_info() -> Value {
    json!({ "name": "gesso", "title": "Gesso", "version": env!("CARGO_PKG_VERSION") })
}

/// The token of the `Authorization` header. It is never taken from the
/// address or from a cookie.
fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = text(headers, "authorization")?;
    let (scheme, token) = value.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| token.trim())
        .filter(|token| (20..=200).contains(&token.len()))
}

/// Tells an app where to sign in.
fn unauthorized(state: &AppState, sent: bool) -> Response {
    let error = if sent {
        "error=\"invalid_token\", "
    } else {
        ""
    };
    let value = format!(
        "Bearer {error}resource_metadata=\"{}/.well-known/oauth-protected-resource/mcp\"",
        state.origin
    );
    let body = json!({ "error": if sent { "invalid_token" } else { "unauthorized" } });
    let mut response = (StatusCode::UNAUTHORIZED, Json(body)).into_response();
    if let Ok(value) = HeaderValue::from_str(&value) {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, value);
    }
    response
}

fn broken(error: &gesso_db::DbError, id: Value) -> Response {
    tracing::error!(error = ?error, "could not answer an AI app");
    Wrong::new(StatusCode::SERVICE_UNAVAILABLE, code::INTERNAL, say::FAILED).reply(id)
}
