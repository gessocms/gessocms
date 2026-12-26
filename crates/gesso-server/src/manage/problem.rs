//! What went wrong, as RFC 9457 says it: `application/problem+json`.

use super::{camel, camel_word};
use axum::body::to_bytes;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::{json, Map, Value};

const KIND: &str = "application/problem+json";

/// 429 for an address that asks too much, before anybody looks at its key.
pub(crate) fn busy() -> Response {
    let body = json!({
        "error": "rate_limited",
        "message": "Too many requests from this address. Go on after the seconds in Retry-After.",
    });
    let mut response = say(StatusCode::TOO_MANY_REQUESTS, body);
    let wait = HeaderValue::from_static("5");
    response.headers_mut().insert(header::RETRY_AFTER, wait);
    response
}

/// The words of the editor are for somebody with a screen. These are the same
/// for a program.
fn told(status: StatusCode, code: &str) -> Option<&'static str> {
    Some(match (status, code) {
        (StatusCode::NOT_FOUND, "not_found") => "There is nothing here, or this key is not for it.",
        (StatusCode::UNAUTHORIZED, "unauthorized") => "This key does not work any more.",
        (StatusCode::REQUEST_TIMEOUT, _) => {
            "This took too long. Read what is there now before you try again."
        }
        (StatusCode::PAYLOAD_TOO_LARGE, _) => "The body is too large.",
        (StatusCode::UNPROCESSABLE_ENTITY, "validation_shape") => {
            "The body does not have the form that this address takes."
        }
        _ => return None,
    })
}

/// Where a body differs from what an address takes, and why, with the names of
/// the API. `None` when nobody knows.
fn differs(shape: &Value) -> Option<(String, String)> {
    let (at, why) = (shape["at"].as_str()?, shape["why"].as_str()?);
    // Names that the editor has for a part of the body.
    let at = match at.split_at(at.find(['.', '[']).unwrap_or(at.len())) {
        ("patch", rest) => format!("changes{rest}"),
        ("metadata", rest) => format!("seo{rest}"),
        ("set", rest) => format!("data{rest}"),
        ("publish_at", "") => "at".to_owned(),
        _ => camel_word(at),
    };
    // Between backticks is a name, or a value that has no underscore.
    let named: Vec<String> = why.split('`').map(str::to_owned).collect();
    let named = named.iter().enumerate();
    let why: String = named
        .map(|(n, part)| match n % 2 {
            0 => part.clone(),
            _ => format!("`{}`", camel_word(part)),
        })
        .collect();
    let place = match at.is_empty() {
        true => String::new(),
        false => format!(" in {at}"),
    };
    let detail = format!("The body does not have the form that this address takes{place}: {why}.");
    Some((at, detail))
}

/// `body` in the form of the editor, `{ error, message, … }`, as a problem.
fn say(status: StatusCode, body: Value) -> Response {
    let Value::Object(mut body) = body else {
        return say(status, json!({}));
    };
    let mut code = match body.remove("error") {
        Some(Value::String(code)) => code,
        _ => code_of(status).to_owned(),
    };
    let detail = body.remove("message");
    let differs = body.remove("shape").as_ref().and_then(differs);
    if code == "validation" && detail.as_ref().is_some_and(|d| d == "invalid request") {
        code = "validation_shape".to_owned();
    }
    let detail = match (&differs, told(status, &code)) {
        (Some((_, words)), _) => json!(words),
        (None, Some(words)) => json!(words),
        (None, None) => detail.unwrap_or_else(|| json!(status.canonical_reason())),
    };
    if code == "validation_shape" {
        code = "validation".to_owned();
    }
    let mut out = Map::new();
    out.insert("type".to_owned(), json!("about:blank"));
    out.insert("title".to_owned(), json!(status.canonical_reason()));
    out.insert("status".to_owned(), json!(status.as_u16()));
    out.insert("code".to_owned(), json!(code));
    out.insert("detail".to_owned(), detail);
    if let Some((at, _)) = differs.filter(|(at, _)| !at.is_empty()) {
        out.insert("field".to_owned(), json!(at));
    }
    // What helps to put it right: the field, other problems, who points here.
    out.extend(match camel(Value::Object(body)) {
        Value::Object(more) => more,
        _ => Map::new(),
    });
    let text = Value::Object(out).to_string();
    (status, [(header::CONTENT_TYPE, KIND)], text).into_response()
}

fn code_of(status: StatusCode) -> &'static str {
    match status {
        StatusCode::REQUEST_TIMEOUT => "timeout",
        StatusCode::PAYLOAD_TOO_LARGE => "payload_too_large",
        StatusCode::NOT_FOUND => "not_found",
        status if status.is_client_error() => "bad_request",
        _ => "internal",
    }
}

/// Every refusal, whoever made it, in one form.
pub(crate) async fn shape(response: Response) -> Response {
    let status = response.status();
    if !(status.is_client_error() || status.is_server_error()) {
        return response;
    }
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, 1024 * 1024).await.unwrap_or_default();
    let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    let mut out = say(status, body);
    for (name, value) in &parts.headers {
        if name != header::CONTENT_TYPE && name != header::CONTENT_LENGTH {
            out.headers_mut().append(name, value.clone());
        }
    }
    let wait = status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE;
    if wait && !out.headers().contains_key(header::RETRY_AFTER) {
        let wait = HeaderValue::from_static("1");
        out.headers_mut().insert(header::RETRY_AFTER, wait);
    }
    out.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    out
}
