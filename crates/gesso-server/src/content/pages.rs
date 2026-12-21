//! Page rename, re-slug, trash, restore and permanent delete.

use crate::auth::AuthUser;
use crate::http::wire::{parse_fail, Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState};
use crate::import::{load_editor, EditorPage};
use crate::publish::is_publishable_slug;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use gesso_core::content::{validate_id, MAX_NAME_LEN};
use gesso_db::{pages, redirects};
use serde::Deserialize;

fn writer(user: Option<Extension<AuthUser>>) -> Res<AuthUser> {
    let Some(Extension(user)) = user else {
        return Err(ApiError::unauthorized().into());
    };
    if !user.0.role.can_edit() {
        return Err(ApiError::forbidden("not allowed").into());
    }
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

fn slug_taken(err: gesso_db::DbError) -> Fail {
    match err {
        gesso_db::DbError::Conflict => {
            ApiError::conflict("a page with this slug already exists").into()
        }
        other => other.into(),
    }
}

async fn audit(state: &AppState, event: &str, user: &AuthUser, page_id: &str) {
    if let Err(e) = gesso_db::audit::record(
        &state.pool,
        event,
        Some(&user.0.user_id),
        Some(page_id),
        None,
        None,
    )
    .await
    {
        tracing::error!(error = %e, "audit write failed");
    }
}

pub(crate) async fn patch_page(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Path(id): Path<String>,
    Wire(body): Wire<PatchPage>,
) -> Res<Json<EditorPage>> {
    let user = writer(user)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let mut page = pages::get(&state.pool, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if let Some(title) = body.title {
        page.title = title.trim().to_owned();
    }
    if let Some(slug) = body.slug {
        page.slug = slug.trim().to_owned();
    }
    let saved = match pages::update(&state.pool, &page).await {
        Ok(page) => page,
        Err(err) => return Err(slug_taken(err)),
    };
    audit(&state, "page.update", &user, &saved.id).await;
    Ok(Json(load_editor(&state.pool, &saved).await?))
}

pub(crate) async fn trash_page(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    let user = writer(user)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    pages::trash(&state.pool, &id).await?;
    redirects::delete_for_page(&state.pool, &id).await?;
    audit(&state, "page.trash", &user, &id).await;
    crate::publish::export_and_deploy(&state).await;
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) async fn restore_page(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Path(id): Path<String>,
) -> Res<Json<EditorPage>> {
    let user = writer(user)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let page = pages::restore(&state.pool, &id).await?;
    audit(&state, "page.restore", &user, &id).await;
    Ok(Json(load_editor(&state.pool, &page).await?))
}

pub(crate) async fn purge_page(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    let user = writer(user)?;
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    pages::purge(&state.pool, &id).await?;
    audit(&state, "page.delete", &user, &id).await;
    Ok(StatusCode::NO_CONTENT)
}
