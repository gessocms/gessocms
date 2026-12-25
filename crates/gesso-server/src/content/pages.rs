//! Renaming a page and moving it to another address.

use super::trash::allowed;
use crate::auth::AuthUser;
use crate::http::wire::{parse_fail, Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::import::{load_editor, EditorPage};
use crate::publish::check_page_path;
use axum::extract::{Path, State};
use axum::{Extension, Json};
use gesso_core::content::{validate_id, Target, MAX_NAME_LEN};
use gesso_core::roles::Permission;
use gesso_db::rights::{Because, Right};
use gesso_db::{audit, pages, revisions::Author, DbError};
use serde::Deserialize;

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

pub(super) fn check_title(title: &str) -> Res<()> {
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
    /// Revision of the draft the writer has seen. Without it nothing is
    /// compared.
    base: Option<i64>,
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
            check_page_path(slug.trim())?;
        }
        Ok(())
    }
}

/// 409 when the draft is not what the writer has seen.
pub(super) async fn unmoved(
    conn: &mut sqlx::SqliteConnection,
    target: &Target,
    base: Option<i64>,
) -> Res<()> {
    let Some(base) = base else {
        return Ok(());
    };
    let now = gesso_db::targets::info_in(conn, target).await?;
    match now.is_some_and(|now| now.revision != base) {
        true => Err(ApiError::changed().into()),
        false => Ok(()),
    }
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
    let mut tx = user.begin(&state.pool).await?;
    let actor = user.0.user_id.as_str();
    let title = body.title.as_deref().map(str::trim);
    let slug = body.slug.as_deref().map(str::trim);
    let (by, right) = (Author::user(actor), Right::Allowed(Because::NoLook));
    unmoved(&mut tx, &Target::page(&id), body.base).await?;
    let (before, saved) = pages::rename_in(&mut tx, &id, title, slug, &by, right).await?;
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
    let moved = before.slug != saved.slug;
    let waits = moved && crate::appearance::waits_in(&mut tx, &saved.site_id, &saved.slug).await?;
    let owed = crate::publish::owe_if(&state, waits);
    tx.commit().await.map_err(DbError::from)?;
    owed.pay().await;
    Ok(Json(load_editor(&state.pool, &saved).await?))
}
