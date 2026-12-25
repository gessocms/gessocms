//! The menu alone: `GET` and `PUT /sites/{site_id}/menu`. Whoever may publish
//! a page may also put it into the menu; the rest of the look is design.

use super::{commit, load_in, load_site, stale, write_in, Appearance, MenuEntry, MAX_LINKS};
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{AppState, ClientIp};
use crate::policy::Bypass;
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::content::address;
use gesso_core::roles::Permission;
use gesso_db::DbError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::SqliteConnection;

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/sites/{site_id}/menu", get(read).put(save))
}

/// What changing the menu needs.
pub(crate) const MENU: Permission = Permission::Publish;

/// Whether a change of the whole look is one of the menu alone.
pub(crate) fn is_menu(before: &Value, after: &Value) -> bool {
    let look = |doc: &Value| serde_json::from_value::<Appearance>(doc.clone());
    matches!((look(before), look(after)), (Ok(old), Ok(new))
        if matches!(&*old.changed(&new), [part] if part == "links" || part == "languages"))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Menu {
    /// Of the whole look: somebody who changes the colours meanwhile is not
    /// overwritten.
    revision: u32,
    links: Vec<MenuEntry>,
}

impl WireBody for Menu {
    const MAX_BYTES: usize = 128 * 1024;
    fn validate(&self) -> Res<()> {
        if self.links.len() > MAX_LINKS {
            return Err(Fail::field("links", "A menu can have at most 40 entries."));
        }
        for (i, link) in self.links.iter().enumerate() {
            if let Some(why) = link.problem(i == 0) {
                return Err(Fail::field(format!("links.{i}"), why));
            }
        }
        Ok(())
    }
}

async fn read(State(s): State<AppState>, Path(id): Path<String>) -> Res<Json<Menu>> {
    let doc = load_site(&s, &id).await?;
    Ok(Json(Menu {
        revision: doc.revision,
        links: doc.links,
    }))
}

async fn save(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Wire(menu): Wire<Menu>,
) -> Res<Json<Menu>> {
    user.require(MENU)?;
    let mut doc = load_site(&s, &id).await?;
    if doc.revision != menu.revision {
        return Err(stale());
    }
    doc.start_current();
    doc.links = menu.links;
    let (doc, owed) = commit(&s, &user, ip, Some(&bypass), &id, doc).await?;
    owed.pay().await;
    Ok(Json(Menu {
        revision: doc.revision,
        links: doc.links,
    }))
}

/// Whether the menu leads to the page at this path. `None` when it has no room
/// for another entry.
pub(crate) async fn in_menu(
    conn: &mut SqliteConnection,
    site: &str,
    slug: &str,
) -> Result<Option<bool>, DbError> {
    let doc = load_in(conn, site).await?;
    let there = (doc.links.iter()).any(|link| super::page_slug(&link.href) == Some(slug));
    Ok((there || doc.links.len() < MAX_LINKS).then_some(there))
}

/// The addresses of pages that the menu leads to, without the front page.
pub(crate) async fn addresses(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<Vec<String>, DbError> {
    let doc = load_in(conn, site).await?;
    let slugs = (doc.links.iter()).filter_map(|link| super::page_slug(&link.href));
    let slugs = slugs.chain(doc.others_lead_to());
    Ok(slugs
        .filter(|slug| !slug.is_empty())
        .map(str::to_owned)
        .collect())
}

/// Whether an entry of the menu waits for the draft at this address, so that
/// what visitors see changes with it.
pub(crate) async fn waits_in(
    conn: &mut SqliteConnection,
    site: &str,
    slug: &str,
) -> Result<bool, DbError> {
    // `/` always answers.
    Ok(!slug.is_empty() && in_menu(conn, site, slug).await? == Some(true))
}

/// Add a page at the end of the menu, unless it is in there. Visitors see the
/// entry once the page is public. `later` when it is not public after this.
pub(crate) async fn add_to_menu_in(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    site: &str,
    (title, slug): (&str, &str),
    later: bool,
) -> Res<()> {
    if in_menu(conn, site, slug).await? == Some(true) {
        return Ok(());
    }
    let mut doc = load_in(conn, site).await?;
    if doc.links.len() >= MAX_LINKS {
        return Err(Fail::field(
            "menu",
            "The menu is full. Remove an entry first.",
        ));
    }
    doc.start_current();
    if later && !doc.is_current() {
        return Err(Fail::field(
            "menu",
            "The menu of this site shows an entry at once. Add this page when it is online.",
        ));
    }
    let href = address::url_path(slug);
    let label = match MenuEntry::label(title) {
        label if label.is_empty() => href.chars().take(60).collect(),
        label => label,
    };
    let depth = 0;
    doc.links.push(MenuEntry { label, href, depth });
    write_in(conn, actor, site, doc).await?;
    Ok(())
}
