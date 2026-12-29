//! What the header, footer and theme were before, and the way back. Every save
//! goes online at once, so every save is a published version. The menu is saved
//! often and on a screen of its own, so it has no part in this.

use super::{front_frame, load_in, load_site, stale, write_in, Appearance, Shown};
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use crate::publish::owe;
use crate::reviews::{AtOnce, By, Face, On};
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
    let look = stored_in(&mut conn, &at.site_id, &at.id).await?;
    Ok(look.ok_or_else(ApiError::not_found)?)
}

async fn stored_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<Option<Appearance>, DbError> {
    let document = appearances::document(conn, site, id).await?;
    Ok(document
        .map(|text| serde_json::from_str(&text))
        .transpose()?)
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
    let next = earlier(&mut tx, &at.site_id, now, was).await?;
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

/// `now` with what counts as the look from `was`.
async fn earlier(
    conn: &mut SqliteConnection,
    site: &str,
    now: Appearance,
    was: Appearance,
) -> Res<Appearance> {
    let mut next = now.back_to(conn, site, was).await?;
    next.links = now.links;
    next.languages = now.languages;
    next.head_html = now.head_html;
    next.analytics = now.analytics;
    next.code = now.code;
    Ok(next)
}

/// An earlier look, for a request.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Restore {
    version: String,
}

impl WireBody for Restore {
    const MAX_BYTES: usize = 256;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

impl AtOnce for Restore {
    const NEEDS: Permission = Permission::ManageAppearance;

    fn target(&self, site: &str, _: Option<&str>) -> Option<String> {
        Some(site.to_owned())
    }

    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let was = stored_in(conn, on.site, &self.version).await?;
        if was.is_none() {
            return Ok(None);
        }
        let mut now = serde_json::to_value(load_in(conn, on.site).await?).map_err(DbError::from)?;
        if let Some(parts) = now.as_object_mut() {
            parts.retain(|part, _| part != "revision" && is_look(part));
        }
        // It takes the place of all of it, also of what is the same today.
        let title = "Bring back an earlier look".to_owned();
        Ok(Some(Face::new(title, now.clone()).on(now)))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        let was = stored_in(conn, on.site, &self.version).await?;
        let was = was.ok_or_else(ApiError::not_found)?;
        let now = load_in(conn, on.site).await?;
        let next = earlier(conn, on.site, now, was).await?;
        write_in(conn, by.actor, on.site, next).await.map(drop)
    }

    async fn look(&self, conn: &mut SqliteConnection, on: On<'_>, id: &str) -> Res<Value> {
        Ok(front_frame(conn, on.site, "", id).await?)
    }
}
