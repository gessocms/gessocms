//! Search in a site: titles of items for a picker, and the texts of everything
//! for people who look for a word or a number.

use super::editor_routes::require_site;
use crate::appearance;
use crate::auth::Part;
use crate::http::wire::{Fail, Res};
use crate::http::{AppState, Turn};
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use gesso_db::listing::{self, Found};
use gesso_db::search::{self, Answer, Ask, Kind, Status};
use gesso_db::DbError;
use serde::{Deserialize, Serialize};

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/sites/{site_id}/find", get(find))
}

#[derive(Deserialize)]
struct FindQuery {
    #[serde(default)]
    q: String,
    /// What to look in, separated by commas, or `all`. Without it: titles of
    /// items.
    r#in: Option<String>,
    status: Option<String>,
    limit: Option<i64>,
    after: Option<String>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum FoundBody {
    /// Items by title. Without a text, the last edited ones.
    Titles {
        items: Vec<Found>,
    },
    Texts(Answer),
}

async fn find(
    State(state): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Path(site_id): Path<String>,
    Query(q): Query<FindQuery>,
) -> Res<Json<FoundBody>> {
    require_site(&state.pool, &site_id).await?;
    let kinds = q.r#in.as_deref().map(kinds).transpose()?;
    let status = match q.status.as_deref().filter(|raw| !raw.is_empty()) {
        Some(raw) => Some(
            Status::read(raw)
                .ok_or_else(|| Fail::field("status", "Use live, changed, scheduled or draft."))?,
        ),
        None => None,
    };
    let limit = q.limit.unwrap_or(20).clamp(1, 50);
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let Some(kinds) = kinds else {
        let items = listing::find_in(&mut conn, &site_id, &q.q, limit, &reach).await?;
        return Ok(Json(FoundBody::Titles { items }));
    };
    let menu = match kinds.contains(&Kind::Menu) {
        true => appearance::load_in(&mut conn, &site_id).await?.texts(),
        false => Vec::new(),
    };
    let ask = Ask {
        site_id: &site_id,
        text: &q.q,
        kinds: &kinds,
        status,
        limit: usize::try_from(limit).unwrap_or(1),
        after: q.after.as_deref().filter(|after| !after.is_empty()),
        menu: &menu,
        read: search::MAX_READ,
        reach: &reach,
    };
    Ok(Json(FoundBody::Texts(
        search::search_in(&mut conn, &ask).await?,
    )))
}

fn kinds(raw: &str) -> Res<Vec<Kind>> {
    if raw == "all" {
        return Ok(Kind::ALL.to_vec());
    }
    raw.split(',')
        .map(|name| match name.trim() {
            "pages" => Ok(Kind::Page),
            "layouts" => Ok(Kind::Layout),
            "sections" => Ok(Kind::Section),
            "items" => Ok(Kind::Item),
            "media" => Ok(Kind::Media),
            "menu" => Ok(Kind::Menu),
            _ => Err(Fail::field(
                "in",
                "Use pages, layouts, sections, items, media, menu or all.",
            )),
        })
        .collect()
}
