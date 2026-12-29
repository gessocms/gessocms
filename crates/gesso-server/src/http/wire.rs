//! JSON request extractor shared by editor feature routes.
//!
//! Requires `application/json`, caps the body, rejects unknown fields via
//! `#[serde(deny_unknown_fields)]` on each type, and returns field errors
//! as `{ error, message, field }`.

use super::{ApiError, AppState};
use axum::body::to_bytes;
use axum::extract::{FromRequest, Request};
use axum::http::header;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use gesso_core::changes::ChangeError;
use gesso_core::content::value::Problem;
use gesso_core::content::{FieldType, ValidationError};
use gesso_db::usage::{Place, Usage};
use gesso_db::DbError;
use serde::de::DeserializeOwned;
use serde_json::json;
use std::borrow::Cow;
use std::future::Future;
use std::pin::Pin;

pub(crate) type Res<T> = Result<T, Fail>;

pub(crate) enum Fail {
    Api(ApiError),
    Field {
        field: String,
        message: Cow<'static, str>,
    },
    /// A failure the client needs more than a message to resolve.
    Body(StatusCode, Box<serde_json::Value>),
}

impl Fail {
    pub(crate) fn field(field: impl Into<String>, message: impl Into<Cow<'static, str>>) -> Self {
        Self::Field {
            field: field.into(),
            message: message.into(),
        }
    }

    /// Everything that is wrong with an item, at once. The first problem also
    /// stands where every other refused field does.
    pub(crate) fn problems(problems: &[Problem]) -> Self {
        let Some(first) = problems.first() else {
            return ApiError::unprocessable("validation").into();
        };
        Self::Body(
            StatusCode::UNPROCESSABLE_ENTITY,
            Box::new(json!({
                "error": "validation",
                "field": first.field,
                "message": first.message,
                "problems": problems,
            })),
        )
    }

    /// Something still uses what should be deleted.
    pub(crate) fn in_use(message: String, used: &Usage) -> Self {
        let pages: Vec<_> = used
            .pages()
            .map(|p| json!({ "id": p.id, "title": p.title, "slug": p.slug }))
            .collect();
        let items = used.places.iter().filter(|p| p.kind == "item");
        let items: Vec<&str> = items.map(|p| p.id.as_str()).collect();
        let fields = used.places.iter().filter(|p| p.kind == "field");
        let fields: Vec<_> = fields
            .map(|p| {
                let of = p.collection.as_ref();
                json!({
                    "id": p.id, "name": p.title,
                    "collection_id": of.map(|c| &c.id), "collection": of.map(|c| &c.name),
                })
            })
            .collect();
        let places: Vec<String> = used.places.iter().map(Place::name).collect();
        let body = json!({
            "error": "in_use", "message": message,
            "pages": pages, "items": items, "fields": fields, "places": places,
        });
        Self::Body(StatusCode::CONFLICT, Box::new(body))
    }
}

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Self {
        Self::Api(e)
    }
}

impl From<DbError> for Fail {
    fn from(err: DbError) -> Self {
        let conflict = |body| Self::Body(StatusCode::CONFLICT, Box::new(body));
        match err {
            DbError::Validation(v) => validation(v),
            DbError::ProtectedField => Fail::field(
                "key",
                "This field names the items. It cannot be deleted and has to stay a required text.",
            ),
            DbError::SchemaInUse => conflict(json!({
                "error": "conflict",
                "field": "type",
                "message": "The values of this field cannot be converted to that type.",
            })),
            DbError::Refused { field, message } => Fail::field(field, message),
            DbError::Address(found) => conflict(json!({
                "error": "conflict",
                "field": "slug",
                "message": found.message(),
                "inTheWay": found,
            })),
            DbError::Referenced(by) => conflict(json!({
                "error": "referenced",
                "message": match by.len() {
                    1 => "Another item points at this one.".to_owned(),
                    n => format!("{n} other items point at this one."),
                },
                "referrers": by,
            })),
            DbError::Loss(change) => conflict(json!({
                "error": "would_lose",
                "message": match change.lost {
                    1 => "One value would be lost.".to_owned(),
                    n => format!("{n} values would be lost."),
                },
                "conversion": change,
            })),
            DbError::NeedsDesign(why) => Self::Body(
                StatusCode::FORBIDDEN,
                Box::new(json!({
                    "error": "needs_design",
                    "message": why.message(),
                    "block": { "id": why.block, "kind": why.kind, "name": why.name() },
                })),
            ),
            other => Self::Api(other.into()),
        }
    }
}

impl Fail {
    /// Whether something went wrong here, and not with what was asked for.
    pub(crate) fn is_ours(&self) -> bool {
        matches!(self, Self::Api(e) if e.is_ours())
    }

    /// The status and body of the answer.
    pub(crate) fn body(self) -> (StatusCode, serde_json::Value) {
        match self {
            Self::Api(e) => e.body(),
            Self::Body(status, body) => (status, *body),
            Self::Field { field, message } => (
                StatusCode::UNPROCESSABLE_ENTITY,
                json!({ "error": "validation", "message": message, "field": field }),
            ),
        }
    }
}

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        match self {
            // Adds the headers its status asks for.
            Self::Api(e) => e.into_response(),
            fail => {
                let (status, body) = fail.body();
                (status, Json(body)).into_response()
            }
        }
    }
}

/// For a field type that does not exist. Programs write most of them, so this
/// has the names that they use.
pub(crate) fn no_such_type() -> String {
    let all = FieldType::ALL.map(FieldType::as_str).join(", ");
    format!("invalid type. The types are {all}.")
}

/// What does not fit on a page, for whoever wrote it.
pub(crate) fn too_much(err: &ValidationError) -> Option<&'static str> {
    let why = |error: ChangeError| *err == ValidationError::InvalidPatch(error.reason());
    if *err == ValidationError::TreeTooLarge || why(ChangeError::TreeTooLarge) {
        return Some("That is more than one page can hold. Take something out first, or put some of it on another page.");
    }
    if *err == ValidationError::TreeTooDeep || why(ChangeError::TreeTooDeep) {
        return Some("These boxes would stand too deep in each other. Take some of the boxes around them away.");
    }
    if why(ChangeError::TooManyChildren) {
        return Some("That is more than one box can hold. Put some of it into another box.");
    }
    if why(ChangeError::TooManyOps) || why(ChangeError::PatchTooLarge) {
        return Some("That is too much at once. Do it in several steps.");
    }
    None
}

fn validation(err: ValidationError) -> Fail {
    if let Some(message) = too_much(&err) {
        return Fail::field("patch", message);
    }
    match err {
        ValidationError::InvalidSlug(_) => Fail::field("slug", "invalid slug"),
        ValidationError::Empty(name) => Fail::field(name, "required"),
        ValidationError::TooLong("collections") => Fail::field("name", "too many"),
        ValidationError::TooLong("fields") => Fail::field("name", "too many"),
        ValidationError::TooLong("versions") => Fail::field("name", "too many"),
        ValidationError::TooLong("changes") => Fail::field("changes", "too many"),
        ValidationError::TooLong(name) => Fail::field(name, "too long"),
        ValidationError::InvalidPatch(reason) => Fail::field("patch", reason),
        ValidationError::Item(problems) => Fail::problems(&problems),
        ValidationError::FieldOption { option, reason } => {
            Fail::field(format!("options.{option}"), reason)
        }
        ValidationError::Binding(reason) => Fail::field("binding", reason),
        ValidationError::InvalidItemStatus(_) => Fail::field("status", "invalid status"),
        ValidationError::InvalidFieldKey(_) => Fail::field("key", "invalid key"),
        ValidationError::InvalidFieldType(_) => Fail::field("type", no_such_type()),
        other => Fail::Body(
            StatusCode::UNPROCESSABLE_ENTITY,
            Box::new(json!({ "error": "validation", "message": other.to_string() })),
        ),
    }
}

/// A body that is JSON and has another form, with the place where it differs
/// and why. The editor shows only that it was refused; a program is told more.
fn misshapen(bytes: &[u8], err: &serde_json::Error) -> Fail {
    if !err.is_data() {
        return parse_fail();
    }
    let why = err.to_string();
    let why = why.rsplit_once(" at line ").map_or(&*why, |(why, _)| why);
    misshapen_at(&place(bytes, err.line(), err.column()), why)
}

/// The same for a place that is known.
pub(crate) fn misshapen_at(at: &str, why: &str) -> Fail {
    Fail::Body(
        StatusCode::UNPROCESSABLE_ENTITY,
        Box::new(json!({
            "error": "validation",
            "message": INVALID,
            "shape": { "at": at, "why": why },
        })),
    )
}

/// The keys and positions that lead to a place in JSON: `options.fields[2].key`.
fn place(json: &[u8], line: usize, column: usize) -> String {
    let above: usize = json
        .split_inclusive(|b| *b == b'\n')
        .take(line - 1)
        .map(<[u8]>::len)
        .sum();
    let mut rest = json[..json.len().min(above + column)].iter().copied();
    // What is open there, each with the key or the position it is at.
    let mut open: Vec<(Option<String>, usize)> = Vec::new();
    let mut word: Option<String> = None;
    while let Some(byte) = rest.next() {
        match byte {
            b'{' => open.push((Some(String::new()), 0)),
            b'[' => open.push((None, 0)),
            b'}' | b']' => drop(open.pop()),
            b',' => {
                if let Some((key, n)) = open.last_mut() {
                    *n += 1;
                    key.iter_mut().for_each(String::clear);
                }
            }
            b':' => {
                if let (Some((Some(key), _)), Some(word)) = (open.last_mut(), word.take()) {
                    *key = word;
                }
            }
            b'"' => {
                let mut text = Vec::new();
                while let Some(byte) = rest.next().filter(|b| *b != b'"') {
                    text.push(byte);
                    if byte == b'\\' {
                        text.extend(rest.next());
                    }
                }
                word = Some(String::from_utf8_lossy(&text).into_owned());
            }
            _ => {}
        }
    }
    let mut out = String::new();
    for (key, n) in open {
        match key {
            Some(key) if out.is_empty() => out = key,
            Some(key) if key.is_empty() => {}
            Some(key) => out.push_str(&format!(".{key}")),
            None => out.push_str(&format!("[{n}]")),
        }
    }
    out
}

const INVALID: &str = "invalid request";

pub(crate) fn parse_fail() -> Fail {
    ApiError::unprocessable(INVALID).into()
}

fn is_json(headers: &axum::http::HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json"))
}

pub(crate) struct Wire<T>(pub T);

pub(crate) trait WireBody: DeserializeOwned {
    const MAX_BYTES: usize;
    fn validate(&self) -> Res<()>;
}

impl<T: WireBody> FromRequest<AppState> for Wire<T> {
    type Rejection = Fail;

    async fn from_request(req: Request, _: &AppState) -> Res<Self> {
        let text = json_text(req, T::MAX_BYTES).await?;
        let value: T =
            serde_json::from_str(&text).map_err(|err| misshapen(text.as_bytes(), &err))?;
        value.validate()?;
        Ok(Wire(value))
    }
}

/// The text of a JSON request of at most `most` bytes. It knows nothing of the
/// type that is read from it, so the program holds this once and not for each of
/// some hundred types.
pub(crate) fn json_text(
    req: Request,
    most: usize,
) -> Pin<Box<dyn Future<Output = Result<String, ApiError>> + Send>> {
    Box::pin(async move {
        if !is_json(req.headers()) {
            return Err(ApiError::unsupported_media_type());
        }
        // Reject on the declared length before reading anything.
        let declared = req
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<usize>().ok());
        if declared.is_some_and(|n| n > most) {
            return Err(ApiError::payload_too_large());
        }
        // Chunked bodies carry no length: the read itself is capped.
        let bytes = to_bytes(req.into_body(), most)
            .await
            .map_err(|_| ApiError::payload_too_large())?;
        if bytes.len() > most {
            return Err(ApiError::payload_too_large());
        }
        String::from_utf8(bytes.into()).map_err(|_| ApiError::unprocessable(INVALID))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gesso_core::content::FieldOptions;

    #[test]
    fn a_wrong_form_says_where_and_why() {
        #[derive(Debug, serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Body {
            #[allow(dead_code)]
            name: String,
            #[allow(dead_code)]
            options: FieldOptions,
        }
        let told = |raw: &str| {
            let err = serde_json::from_str::<Body>(raw).unwrap_err();
            let (_, body) = misshapen(raw.as_bytes(), &err).body();
            let part = |name: &str| body["shape"][name].as_str().unwrap_or("-").to_owned();
            (part("at"), part("why"))
        };
        for (raw, at, why) in [
            (
                r#"{"name":"a","options":{"min":1,"choices":["b"]}}"#,
                "options",
                "unknown field `choices`, expected one of `default`",
            ),
            (
                r#"{"name":"a\\\",\"","options":{"unique":"yes"}}"#,
                "options.unique",
                "invalid type: string \"yes\", expected a boolean",
            ),
            (
                "{\"name\":\"é\",\n\"options\":{\"fields\":[{\"key\":\"a\",\"name\":\"A\",\"type\":\"text\"},\n{\"key\":\"b\"}]}}",
                "options.fields[1]",
                "missing field `name`",
            ),
            (r#"{"nam":"a"}"#, "", "unknown field `nam`"),
            ("{", "-", "-"),
        ] {
            let (where_, said) = told(raw);
            assert_eq!(where_, at, "{raw}");
            assert!(said.starts_with(why), "{said}");
        }
    }
}
