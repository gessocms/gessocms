//! `/api/v1/preview`: a draft in the shape of what is published, for a front
//! end of the site's own and whoever holds a link to that draft.
//!
//! The secret of the link is in a header, so it stands in no log of addresses.
//! It is looked up for each request, like the page behind the link: a link that
//! was withdrawn, has ended, or whose maker may not share any more shows
//! nothing. Nothing of an answer is kept, here or on the way.

use super::{items_json, open, page_json, query, query_pairs, resolve_site, AsOf, PublicState};
use crate::http::ApiError;
use crate::share::{self, Behind};
use axum::extract::State;
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::Uri;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use gesso_core::content::address::url_path;
use gesso_core::content::TargetKind;
use gesso_db::{drafts, DbError};
use serde_json::{json, Value};

pub(crate) const HEADER: &str = "x-gesso-preview";

/// The same for a secret that is wrong and for one that has ended.
const ENDED: ApiError = ApiError::forbidden(
    "This preview has ended, or never was there. Make a new link in the editor.",
);
const LOCKED: ApiError = ApiError::forbidden(
    "This link has a password, which only the pages of Gesso ask for. Make one without.",
);

pub(super) async fn preview(
    State(state): State<PublicState>,
    Extension(now): Extension<AsOf>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Response, ApiError> {
    let (mut path, mut expand) = (None, "");
    let pairs = query_pairs(&uri)?;
    for (key, value) in &pairs {
        match key.as_str() {
            "path" => path = Some(value.trim_matches('/')),
            "expand" => expand = value,
            _ => return Err(ApiError::bad_request("unknown parameter")),
        }
    }
    let token = headers.get(HEADER).and_then(|value| value.to_str().ok());
    let token = token.ok_or(ApiError::bad_request(
        "send the token of the link in the header X-Gesso-Preview",
    ))?;
    let site = resolve_site(&state, now, &headers).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let link = match share::behind(&mut conn, token).await? {
        Behind::Shown(link) if link.site_id == site.id => link,
        Behind::Locked => return Err(LOCKED),
        _ => return Err(ENDED),
    };
    let target = match (&link.target, path) {
        (Some(target), None) => target.clone(),
        (Some(target), Some(path)) => {
            let at = drafts::path_of(&mut conn, target).await?;
            let fits = at.is_none_or(|at| at == path);
            fits.then(|| target.clone())
                .ok_or_else(ApiError::not_found)?
        }
        (None, path) => drafts::at(&mut conn, &site.id, path.unwrap_or_default())
            .await?
            .ok_or_else(ApiError::not_found)?,
    };
    let path = drafts::path_of(&mut conn, &target).await?;
    let mut data = json!({
        "type": target.kind.as_str(),
        "path": path.map(|path| url_path(&path)),
        "expiresAt": link.expires_at,
    });
    match target.kind {
        TargetKind::Page => {
            let page = drafts::page_in(&mut conn, &target.id).await?;
            let page = page.ok_or_else(ApiError::not_found)?;
            drop(conn);
            let home = super::Home::of(&state, &site);
            let mut pages = [page_json(page, &home.base)];
            home.tongues
                .pages(&state.pool, &home.base, &mut pages)
                .await?;
            let [page] = pages;
            data["page"] = page;
        }
        TargetKind::Item => {
            let found = drafts::item_in(&mut conn, &target.id).await?;
            let (of, item) = found.ok_or_else(ApiError::not_found)?;
            // The rest reads with connections of its own.
            drop(conn);
            let (schema, home) = open(&state, now, &headers).await?;
            let shape = schema.iter().find(|shape| shape.collection.id == of);
            let shape = shape.ok_or_else(ApiError::not_found)?;
            let expand = query::parse_expand(expand, &shape.fields)?;
            let items = items_json(&state, &schema, shape, &home, &expand, &[item]).await?;
            data["collection"] = json!(shape.collection.slug);
            data["item"] = items.into_iter().next().unwrap_or(Value::Null);
        }
    }
    let mut res = Json(json!({ "data": data })).into_response();
    let never = HeaderValue::from_static("private, no-store");
    res.headers_mut().insert(header::CACHE_CONTROL, never);
    Ok(res)
}
