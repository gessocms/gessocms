//! What the header, footer and theme were before, and the way back. Every save
//! goes online at once, so every save is a published version. The menu is saved
//! often and on a screen of its own, so it has no part in this.

use super::{load_in, load_site, stale, write_in, Appearance, Shown};
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use crate::publish::owe;
use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::content::VersionKind;
use gesso_core::roles::Permission;
use gesso_db::{appearances, approvals, DbError};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqliteConnection;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site_id}/appearance/versions", get(list))
        .route("/sites/{site_id}/appearance/versions/{id}", get(one))
        .route(
            "/sites/{site_id}/appearance/versions/{id}/restore",
            post(restore),
        )
}

/// Whether this part of the document comes back with an earlier look. A change
/// of the others alone is no new look.
pub(super) fn is_look(part: &str) -> bool {
    !matches!(
        part,
        "links" | "languages" | "head_html" | "analytics" | "code"
    )
}

/// Keep a document that just went online. A site from before this gets the one
/// it had until now as its first.
pub(super) async fn keep_in(
    conn: &mut SqliteConnection,
    site: &str,
    was: &Appearance,
    now: &Appearance,
    by: &str,
) -> Result<(), DbError> {
    let kind = VersionKind::Published;
    if was.revision > 0 && !appearances::any_in(conn, site).await? {
        appearances::keep_in(conn, site, kind, &serde_json::to_string(was)?, None).await?;
    }
    appearances::keep_in(conn, site, kind, &serde_json::to_string(now)?, Some(by)).await
}

async fn list(State(s): State<AppState>, Path(site): Path<String>) -> Res<Json<Value>> {
    let versions = appearances::list(&s.pool, &site).await?;
    Ok(Json(json!({ "versions": versions })))
}

#[derive(Deserialize)]
struct In {
    site_id: String,
    id: String,
}

async fn stored(s: &AppState, at: &In) -> Res<Appearance> {
    let mut conn = s.pool.acquire().await.map_err(DbError::from)?;
    let document = appearances::document(&mut conn, &at.site_id, &at.id).await?;
    let document = document.ok_or_else(ApiError::not_found)?;
    Ok(serde_json::from_str(&document).map_err(DbError::from)?)
}

async fn one(State(s): State<AppState>, Path(at): Path<In>) -> Res<Json<Shown>> {
    Ok(Json(stored(&s, &at).await?.into()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Seen {
    /// Revision of the document on the screen.
    revision: u32,
}

impl WireBody for Seen {
    const MAX_BYTES: usize = 256;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// Put an earlier look online again. The menu stays as it is. So do custom head
/// tags, analytics and code from other services: only owners decide about those, on screens of their own.
async fn restore(
    State(s): State<AppState>,
    Path(at): Path<In>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Wire(seen): Wire<Seen>,
) -> Res<Json<Shown>> {
    user.require(Permission::ManageAppearance)?;
    let was = stored(&s, &at).await?;
    load_site(&s, &at.site_id).await?;
    let mut tx = user.begin(&s.pool).await?;
    let now = load_in(&mut tx, &at.site_id).await?;
    if now.revision != seen.revision {
        return Err(stale());
    }
    let mut next = now.back_to(&mut tx, &at.site_id, was).await?;
    next.links = now.links;
    next.languages = now.languages;
    next.head_html = now.head_html;
    next.analytics = now.analytics;
    next.code = now.code;
    if approvals::required(&mut tx, &at.site_id).await? {
        let admitted = bypass.admit(&mut tx, &user, &at.site_id, "appearance.update");
        admitted.await.map_err(Fail::from)?;
    }
    let ip = ip.to_string();
    let doc = write_in(&mut tx, Actor::of(&user, &ip), &at.site_id, next).await?;
    let owed = owe(&s);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&s);
    owed.pay().await;
    Ok(Json(doc.into()))
}
