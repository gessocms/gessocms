//! Authenticated editor REST for sites, pages, collections and items.
//!
//! Public read APIs live elsewhere (#12). These routes sit behind the editor
//! session guard: 401 when signed out, 403 when a viewer writes.

mod editor_routes;
mod find;
mod first_pages;
mod items;
pub(crate) mod kits;
pub(crate) mod languages;
pub(crate) mod live;
mod many;
pub(crate) mod own;
mod page_templates;
pub(crate) mod pages;
pub(crate) mod parts;
pub(crate) mod presence;
pub(crate) mod schema;
pub(crate) mod trash;
mod workspace;

#[cfg(test)]
mod tests;

pub(crate) use items::{named_by, CreateItem, Order, PatchItem};
pub(crate) use schema::{Order as FieldOrder, PatchCollection, PatchField};

use crate::http::wire::Res;
use gesso_core::content::{Target, TargetKind};
use gesso_core::reach::Reach;
use serde_json::{json, Value};

pub fn router() -> axum::Router<crate::http::AppState> {
    editor_routes::router()
        .merge(items::router())
        .merge(many::router())
        .merge(schema::router())
        .merge(parts::router())
        .merge(page_templates::router())
        .merge(presence::router())
        .merge(find::router())
        .merge(languages::router())
        .merge(workspace::router())
        .merge(own::router())
}

/// Saved views, which people who only read may keep as well.
pub(crate) fn view_routes() -> axum::Router<crate::http::AppState> {
    workspace::view_routes()
}

/// The draft of a page or an item as the editor opens it.
pub(crate) async fn draft_body(
    pool: &sqlx::SqlitePool,
    target: &Target,
    reach: &Reach,
) -> Res<Value> {
    match target.kind {
        TargetKind::Page => {
            let page = crate::import::load_editor_by_id(pool, &target.id).await?;
            Ok(json!(page))
        }
        TargetKind::Item => {
            let mut conn = pool.acquire().await.map_err(gesso_db::DbError::from)?;
            Ok(json!(items::body_of(&mut conn, &target.id, reach).await?))
        }
    }
}
