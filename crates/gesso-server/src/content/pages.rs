//! Page rename, re-slug, trash, restore and permanent delete.

use crate::auth::AuthUser;
use crate::http::wire::{parse_fail, Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::import::{load_editor, EditorPage};
use crate::policy::Bypass;
use crate::publish::is_publishable_slug;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use gesso_core::content::{validate_id, Page, MAX_NAME_LEN};
use gesso_core::roles::Permission;
use gesso_db::{approvals, audit, pages, redirects, revisions::Author, DbError};
use serde::Deserialize;
use serde_json::json;
use sqlx::SqliteConnection;

/// The signed-in person, if they hold `permission`.
fn allowed(user: Option<Extension<AuthUser>>, permission: Permission) -> Res<AuthUser> {
    let Some(Extension(user)) = user else {
        return Err(ApiError::unauthorized().into());
    };
    user.require(permission)?;
    Ok(user)
}

fn title_banned(title: &str) -> bool {
    title.chars().any(|c| {
        c.is_control()
            || matches!(
                c,
                '\u{061C}'
                    | '\u{200E}'
                    | '\u{200F}'
                    | '\u{2028}'..='\u{202E}'
                    | '\u{2066}'..='\u{2069}'
            )
    })
}

fn check_title(title: &str) -> Res<()> {
    if title.is_empty() {
        return Err(Fail::field("title", "required"));
    }
    if title.len() > MAX_NAME_LEN {
        return Err(Fail::field("title", "too long"));
    }
    if title_banned(title) {
        return Err(Fail::field("title", "invalid title"));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PatchPage {
    title: Option<String>,
    slug: Option<String>,
}

impl WireBody for PatchPage {
    const MAX_BYTES: usize = 4 * 1024;
    fn validate(&self) -> Res<()> {
        if self.title.is_none() && self.slug.is_none() {
            return Err(parse_fail());
        }
        if let Some(title) = &self.title {
            check_title(title.trim())?;
        }
        if let Some(slug) = &self.slug {
            if !is_publishable_slug(slug.trim()) {
                return Err(Fail::field("slug", "invalid slug"));
            }
        }
        Ok(())
    }
}

/// The answer when another page already uses `slug`.
pub(crate) fn address_taken(slug: &str) -> Fail {
    let message = if slug.is_empty() {
        "Another page is the home page. Give this page an address, then choose Make home page."
    } else {
        "Another page already uses this address."
    };
    let body = json!({ "error": "conflict", "message": message, "field": "slug" });
    Fail::Body(StatusCode::CONFLICT, Box::new(body))
}

pub(crate) async fn patch_page(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(body): Wire<PatchPage>,
) -> Res<Json<EditorPage>> {
    let user = allowed(user, Permission::Edit)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let actor = user.0.user_id.as_str();
    let title = body.title.as_deref().map(str::trim);
    let slug = body.slug.as_deref().map(str::trim);
    let (before, saved) = pages::rename_in(&mut tx, &id, title, slug, &Author::user(actor))
        .await
        .map_err(|err| match err {
            DbError::Conflict => address_taken(slug.unwrap_or_default()),
            err => err.into(),
        })?;
    let path = |slug: &str| format!("/{slug}");
    let detail = audit::changes(&[
        ("title", &before.title, &saved.title),
        ("address", &path(&before.slug), &path(&saved.slug)),
    ]);
    if !detail.is_empty() {
        let (ip, detail) = (ip.to_string(), Some(detail.as_str()));
        audit::record(
            &mut *tx,
            "page.update",
            Some(actor),
            Some(&id),
            Some(&ip),
            detail,
        )
        .await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(load_editor(&state.pool, &saved).await?))
}

/// Move a page to the trash, tell whoever had scheduled it, and record it.
pub(crate) async fn move_to_trash(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: &str,
    ip: Option<&str>,
    id: &str,
) -> Result<Page, DbError> {
    let (page, schedule) = pages::trash_in(conn, id).await?;
    redirects::delete_for_page_in(conn, id).await?;
    audit::record(&mut *conn, "page.trash", Some(actor), Some(id), ip, None).await?;
    tell(conn, "page.trashed", &page).await?;
    crate::notify::schedule_cancelled(
        conn,
        state,
        (id, &page.site_id, &page.title),
        schedule,
        (actor, ip),
        "The page was moved to the trash.",
    )
    .await?;
    Ok(page)
}

async fn tell(conn: &mut SqliteConnection, name: &'static str, page: &Page) -> Result<(), DbError> {
    let data = json!({
        "pageId": page.id, "siteId": page.site_id, "slug": page.slug, "title": page.title,
    });
    crate::webhooks::queue_in(conn, &crate::webhooks::Event::Named { name, data }).await
}

pub(crate) async fn trash_page(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    let user = allowed(user, Permission::Delete)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    if approvals::guards_live_page(&mut tx, &id).await? {
        bypass.admit(&mut tx, &user, &id, "page.trash").await?;
    }
    let ip = ip.to_string();
    move_to_trash(&mut tx, &state, &user.0.user_id, Some(&ip), &id).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    crate::publish::export_and_deploy(&state).await;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn restore_page(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<Json<EditorPage>> {
    let user = allowed(user, Permission::Delete)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let page = pages::restore_in(&mut tx, &id).await?;
    let (actor, ip) = (Some(user.0.user_id.as_str()), ip.to_string());
    audit::record(&mut *tx, "page.restore", actor, Some(&id), Some(&ip), None).await?;
    tell(&mut tx, "page.restored", &page).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(Json(load_editor(&state.pool, &page).await?))
}

/// Delete a trashed page for good, with its versions, comments and reviews.
pub(crate) async fn purge_page(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    let user = allowed(user, Permission::Purge)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let site: Option<String> =
        sqlx::query_scalar("SELECT site_id FROM pages WHERE id = ? AND deleted_at IS NOT NULL")
            .bind(&id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(DbError::from)?;
    let site = site.ok_or_else(ApiError::not_found)?;
    // Recorded first, while the page can still be named.
    let (actor, ip) = (Some(user.0.user_id.as_str()), ip.to_string());
    audit::record(&mut *tx, "page.delete", actor, Some(&id), Some(&ip), None).await?;
    pages::purge_in(&mut tx, &id).await?;
    crate::webhooks::queue_in(
        &mut tx,
        &crate::webhooks::Event::Named {
            name: "page.deleted",
            data: json!({ "pageId": id, "siteId": site }),
        },
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(StatusCode::NO_CONTENT)
}
