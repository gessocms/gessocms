//! HTTP routes: `POST /import` and the editor page adapter.

use super::apply::{self, ImportError};
use super::editor_pages;
use crate::auth::AuthUser;
use crate::http::{ApiError, AppState, ClientIp};
use axum::body::Bytes;
use axum::extract::multipart::{Multipart, MultipartError, MultipartRejection};
use axum::extract::{DefaultBodyLimit, State};
use axum::http::header::{self, HeaderMap};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::roles::Permission;
use serde_json::json;
use std::time::Duration;

const BODY_OVERHEAD: usize = 64 * 1024;
pub(super) const MAX_ZIP_BYTES: usize = 20 * 1024 * 1024;

pub fn router(_state: &AppState) -> Router<AppState> {
    let cap = MAX_ZIP_BYTES.saturating_add(BODY_OVERHEAD);
    Router::new()
        .route("/import", post(import).layer(DefaultBodyLimit::max(cap)))
        .route(
            "/pages",
            get(editor_pages::list_pages).post(super::create_page::create_page),
        )
        .route(
            "/pages/{id}",
            get(editor_pages::get_page)
                .patch(crate::content::pages::patch_page)
                .delete(crate::content::trash::trash),
        )
        .route("/pages/{id}/restore", post(crate::content::trash::restore))
        .route(
            "/pages/{id}/permanent",
            axum::routing::delete(crate::content::trash::purge),
        )
}

async fn import(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<Response, ApiError> {
    // An archive also creates collections.
    if !user.access().can(Permission::ManageSchema) {
        return Err(ApiError::not_allowed());
    }
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    if declared.is_some_and(|n| n > MAX_ZIP_BYTES.saturating_add(BODY_OVERHEAD)) {
        return Err(ApiError::payload_too_large());
    }
    let mut mp = multipart.map_err(|_| ApiError::bad_request("expected a multipart upload"))?;
    let mut zip: Option<Bytes> = None;
    let mut site_id: Option<String> = None;
    let mut fields = 0;
    while let Some(field) = mp.next_field().await.map_err(multipart_err)? {
        fields += 1;
        if fields > 8 {
            return Err(ApiError::bad_request("too many form fields"));
        }
        match field.name() {
            Some("file") => {
                if zip.is_some() {
                    return Err(ApiError::bad_request("send exactly one file"));
                }
                let bytes = field.bytes().await.map_err(multipart_err)?;
                if bytes.len() > MAX_ZIP_BYTES {
                    return Err(ApiError::payload_too_large());
                }
                zip = Some(bytes);
            }
            Some("site_id") => {
                // `Field::text` brings the tables of every old encoding along.
                let text = field.bytes().await.map_err(multipart_err)?;
                let text = String::from_utf8_lossy(&text);
                let t = text.trim();
                if !t.is_empty() {
                    site_id = Some(t.to_owned());
                }
            }
            _ => {}
        }
    }
    let zip = zip.ok_or(ApiError::bad_request("a `file` part is required"))?;
    if zip.len() < 4 || &zip[..2] != b"PK" {
        return Err(ApiError::bad_request("expected a zip archive"));
    }
    let slot = tokio::time::timeout(
        Duration::from_secs(1),
        state.import_slots.clone().acquire_owned(),
    )
    .await
    .map_err(|_| ApiError::busy())?
    .map_err(|_| ApiError::internal())?;
    let task = tokio::spawn(async move {
        let _slot = slot;
        apply::run(&state, zip, site_id.as_deref(), &user, ip).await
    });
    match task.await.map_err(|_| ApiError::internal())? {
        Ok(report) => Ok((StatusCode::OK, Json(report)).into_response()),
        Err(ImportError::Duplicate(message)) => Ok((
            StatusCode::CONFLICT,
            Json(json!({ "error": "conflict", "message": message })),
        )
            .into_response()),
        Err(ImportError::Zip(
            super::zip::ZipError::TooLarge
            | super::zip::ZipError::Bomb
            | super::zip::ZipError::TooManyEntries,
        )) => Err(ApiError::payload_too_large()),
        Err(e) => Err(e.into()),
    }
}

fn multipart_err(e: MultipartError) -> ApiError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        ApiError::payload_too_large()
    } else {
        ApiError::bad_request("malformed multipart body")
    }
}
