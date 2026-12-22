//! Authenticated editor REST for sites, pages, collections and items.
//!
//! Public read APIs live elsewhere (#12). These routes sit behind the editor
//! session guard: 401 when signed out, 403 when a viewer writes.

mod editor_routes;
mod items;
pub(crate) mod live;
pub(crate) mod pages;
pub(crate) mod presence;
mod schema;
pub(crate) mod trash;

#[cfg(test)]
mod tests;

pub(crate) use items::{CreateItem, PatchItem};
pub(crate) use schema::pages_using;

use crate::http::wire::Res;
use gesso_core::content::{Target, TargetKind};
use serde_json::{json, Value};

pub fn router() -> axum::Router<crate::http::AppState> {
    editor_routes::router()
        .merge(items::router())
        .merge(schema::router())
        .merge(presence::router())
}

/// The draft of a page or an item as the editor opens it.
pub(crate) async fn draft_body(pool: &sqlx::SqlitePool, target: &Target) -> Res<Value> {
    match target.kind {
        TargetKind::Page => {
            let page = crate::import::load_editor_by_id(pool, &target.id).await?;
            Ok(json!(page))
        }
        TargetKind::Item => {
            let mut conn = pool.acquire().await.map_err(gesso_db::DbError::from)?;
            Ok(json!(items::body_of(&mut conn, &target.id).await?))
        }
    }
}
