//! The look that a head office shares with its locations: what of the document
//! goes along, and how a location takes it over.

use super::{fetch_webfont, load_in, Appearance, MenuEntry, CURRENT_LOOK};
use crate::http::AppState;
use crate::webhooks::Event;
use gesso_core::design::Design;
use gesso_db::DbError;
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;

/// The parts of the document that are shared. Head tags and analytics are not
/// among them: they can carry scripts.
pub(crate) const SHARED: &[&str] = &[
    "theme",
    "design",
    "look",
    "header",
    "footer",
    "around",
    "links",
    "languages",
    "favicon",
    "webfont_url",
    "webfont_family",
];

impl Appearance {
    pub(crate) fn shared(&self) -> Map<String, Value> {
        let mut all = json!(self).as_object().cloned().unwrap_or_default();
        all.retain(|key, _| SHARED.contains(&key.as_str()));
        all
    }

    /// This document with what head office shares. The parts in `free` stay as
    /// they are here, and so do entries of the menu that are not in `theirs`.
    fn with(
        &self,
        shared: &Map<String, Value>,
        free: &[String],
        theirs: &[String],
    ) -> Result<Self, String> {
        let bad = |_| "the look is not valid".to_owned();
        let mut all = json!(self).as_object().cloned().unwrap_or_default();
        for key in SHARED {
            if free.iter().any(|free| free == key) {
                continue;
            }
            match shared.get(*key) {
                Some(value) => all.insert((*key).to_owned(), value.clone()),
                None => all.remove(*key),
            };
        }
        all.entry("links").or_insert_with(|| json!([]));
        all.entry("theme").or_insert(Value::Null);
        let mut next: Self = serde_json::from_value(Value::Object(all)).map_err(bad)?;
        next.look = next.look.or(Some(CURRENT_LOOK));
        if !free.iter().any(|free| free == "links") {
            let own = own_links(&self.links, theirs);
            let own = own.into_iter().filter(|link| {
                let known = next.links.iter().any(|one| one.href == link.href);
                !known
            });
            let own: Vec<MenuEntry> = own.collect();
            next.links.extend(own);
        }
        let design: &Design = &next.design;
        design.check(&self.design)?;
        next.revision = self.revision + 1;
        if next.webfont_url != self.webfont_url {
            next.webfont = None;
        }
        match next.valid() {
            true => Ok(next),
            false => Err("the look is not valid".to_owned()),
        }
    }
}

/// Parts of the look of this site that say something else than the shared one,
/// and that are not as every new site has them.
pub(crate) async fn own_parts_in(
    conn: &mut SqliteConnection,
    site: &str,
    shared: &Map<String, Value>,
) -> Result<Vec<String>, DbError> {
    let here = load_in(conn, site).await?;
    // With no entry of the menu added to those of head office.
    let all: Vec<String> = here.links.iter().map(|link| link.href.clone()).collect();
    let Ok(theirs) = here.with(shared, &[], &all) else {
        return Ok(Vec::new());
    };
    let (new, theirs, here) = (
        Appearance::default().shared(),
        theirs.shared(),
        here.shared(),
    );
    let own =
        |key: &&&str| here.get(**key) != theirs.get(**key) && here.get(**key) != new.get(**key);
    Ok(SHARED
        .iter()
        .filter(own)
        .map(|key| (*key).to_owned())
        .collect())
}

/// Entries that this site has added itself. One that stood below an entry of
/// head office stands alone when that one is gone.
fn own_links(links: &[MenuEntry], theirs: &[String]) -> Vec<MenuEntry> {
    let mut out: Vec<MenuEntry> = Vec::new();
    for link in links {
        if theirs.contains(&link.href) {
            continue;
        }
        let mut link = link.clone();
        if out.is_empty() {
            link.depth = 0;
        }
        out.push(link);
    }
    out
}

/// Load the web font of a shared look before the transaction that puts it on.
pub(crate) async fn fetch_font(state: &AppState, shared: &Map<String, Value>) -> Option<Value> {
    let url = shared.get("webfont_url").and_then(Value::as_str)?;
    let mut doc = Appearance {
        webfont_url: Some(url.to_owned()),
        ..Appearance::default()
    };
    fetch_webfont(state, &mut doc).await;
    serde_json::to_value(doc.webfont).ok()
}

/// Put the shared look on. Returns the entries of the menu that came with it.
pub(crate) async fn take_over_in(
    conn: &mut SqliteConnection,
    site: &str,
    shared: &Map<String, Value>,
    (free, theirs): (&[String], &[String]),
    font: Option<&Value>,
) -> Result<Vec<String>, crate::brand::Trouble> {
    let previous = load_in(conn, site).await?;
    let mut next = previous
        .with(shared, free, theirs)
        .map_err(crate::brand::Trouble::Said)?;
    if next.webfont.is_none() {
        next.webfont = font.and_then(|font| serde_json::from_value(font.clone()).ok());
    }
    sqlx::query(
        "INSERT INTO site_appearance (site_id, revision, document) VALUES (?, ?, ?)
         ON CONFLICT(site_id) DO UPDATE SET revision = excluded.revision,
            document = excluded.document",
    )
    .bind(site)
    .bind(next.revision)
    .bind(serde_json::to_string(&next).map_err(DbError::from)?)
    .execute(&mut *conn)
    .await
    .map_err(DbError::from)?;
    let changed = previous.changed(&next);
    let data = json!({ "siteId": site, "revision": next.revision, "changed": changed });
    let name = "appearance.updated";
    crate::webhooks::queue_in(conn, &Event::Named { name, data }).await?;
    let links = shared.get("links").and_then(Value::as_array);
    let hrefs = links.into_iter().flatten();
    Ok(hrefs
        .filter_map(|link| link["href"].as_str().map(str::to_owned))
        .collect())
}
