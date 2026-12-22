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
use gesso_core::content::ValidationError;
use gesso_db::usage::{Place, Usage};
use serde::de::DeserializeOwned;
use serde_json::json;

pub(crate) type Res<T> = Result<T, Fail>;

pub(crate) enum Fail {
    Api(ApiError),
    Field {
        field: String,
        message: &'static str,
    },
    /// A failure the client needs more than a message to resolve.
    Body(StatusCode, Box<serde_json::Value>),
}

impl Fail {
    pub(crate) fn field(field: impl Into<String>, message: &'static str) -> Self {
        Self::Field {
            field: field.into(),
            message,
        }
    }

    /// Something still uses what should be deleted.
    pub(crate) fn in_use(message: String, used: &Usage) -> Self {
        let pages: Vec<_> = used
            .pages()
            .map(|p| json!({ "id": p.id, "title": p.title, "slug": p.slug }))
            .collect();
        let items = used.places.iter().filter(|p| p.kind == "item");
        let items: Vec<&str> = items.map(|p| p.id.as_str()).collect();
        let places: Vec<String> = used.places.iter().map(Place::name).collect();
        let body = json!({
            "error": "in_use", "message": message,
            "pages": pages, "items": items, "places": places,
        });
        Self::Body(StatusCode::CONFLICT, Box::new(body))
    }
}

impl From<ApiError> for Fail {
    fn from(e: ApiError) -> Self {
        Self::Api(e)
    }
}

impl From<gesso_db::DbError> for Fail {
    fn from(err: gesso_db::DbError) -> Self {
        match err {
            gesso_db::DbError::Validation(v) => validation(v),
            gesso_db::DbError::ProtectedField => {
                Fail::field("key", "cannot delete or rename the title field")
            }
            gesso_db::DbError::RequiredField => {
                Fail::field("required", "cannot add a required field while items exist")
            }
            other => Self::Api(other.into()),
        }
    }
}

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        match self {
            Self::Api(e) => e.into_response(),
            Self::Body(status, body) => (status, Json(body)).into_response(),
            Self::Field { field, message } => {
                let mut res = Json(json!({
                    "error": "validation",
                    "message": message,
                    "field": field,
                }))
                .into_response();
                *res.status_mut() = StatusCode::UNPROCESSABLE_ENTITY;
                res
            }
        }
    }
}

fn validation(err: ValidationError) -> Fail {
    match err {
        ValidationError::InvalidSlug(_) => Fail::field("slug", "invalid slug"),
        ValidationError::Empty(name) => Fail::field(name, "required"),
        ValidationError::TooLong("collections") => Fail::field("name", "too many"),
        ValidationError::TooLong("fields") => Fail::field("name", "too many"),
        ValidationError::TooLong("versions") => Fail::field("name", "too many"),
        ValidationError::TooLong("changes") => Fail::field("changes", "too many"),
        ValidationError::TooLong(name) => Fail::field(name, "too long"),
        ValidationError::InvalidPatch(reason) => Fail::field("patch", reason),
        ValidationError::ItemDataField { field, reason } => Fail::field(field, reason),
        ValidationError::InvalidItemStatus(_) => Fail::field("status", "invalid status"),
        ValidationError::InvalidFieldKey(_) => Fail::field("key", "invalid key"),
        ValidationError::InvalidFieldType(_) => Fail::field("type", "invalid type"),
        _ => Fail::Api(ApiError::unprocessable("validation")),
    }
}

pub(crate) fn parse_fail() -> Fail {
    ApiError::unprocessable("invalid request").into()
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
        if !is_json(req.headers()) {
            return Err(ApiError::unsupported_media_type().into());
        }
        let declared = req
            .headers()
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<usize>().ok());
        if declared.is_some_and(|n| n > T::MAX_BYTES) {
            return Err(ApiError::payload_too_large().into());
        }
        let bytes = to_bytes(req.into_body(), T::MAX_BYTES)
            .await
            .map_err(|_| Fail::from(ApiError::payload_too_large()))?;
        if bytes.len() > T::MAX_BYTES {
            return Err(ApiError::payload_too_large().into());
        }
        let value: T = serde_json::from_slice(&bytes).map_err(|_| parse_fail())?;
        value.validate()?;
        Ok(Wire(value))
    }
}
