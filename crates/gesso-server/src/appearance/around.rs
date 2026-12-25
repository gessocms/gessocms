//! The shared parts above and below every page.

use super::Appearance;
use crate::http::wire::{Fail, Res};
use gesso_core::changes::to_stored;
use gesso_core::content::{new_id, part_slug, Page};
use gesso_core::parts::{self, KIND};
use gesso_db::parts::Version;
use gesso_db::published::{self, Approval};
use gesso_db::rights::{Because, Right};
use gesso_db::DbError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::collections::BTreeSet;

/// Parts in one place.
const MAX: usize = 10;

/// Ids of the parts, from top to bottom.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(crate) struct Around {
    pub header: Vec<String>,
    pub footer: Vec<String>,
}

impl Around {
    /// Leave out the parts that are not there any more.
    pub(super) async fn keep_existing(
        &mut self,
        conn: &mut SqliteConnection,
        site: &str,
    ) -> Result<(), DbError> {
        let there = gesso_db::parts::list_in(conn, site).await?;
        for place in [&mut self.header, &mut self.footer] {
            place.retain(|id| there.iter().any(|part| part.id == *id));
        }
        Ok(())
    }

    fn all(&self) -> impl Iterator<Item = &String> {
        self.header.iter().chain(&self.footer)
    }
}

/// The blocks of the parts. Visitors get [`Version::Live`].
pub(super) async fn blocks(
    conn: &mut SqliteConnection,
    site: &str,
    lang: Option<&str>,
    around: &Around,
    version: Version,
) -> Result<(Vec<Value>, Vec<Value>), DbError> {
    let ids: BTreeSet<String> = around.all().cloned().collect();
    let parts = gesso_db::parts::load_for(conn, site, lang, ids, version).await?;
    let place = |ids: &[String]| -> Vec<Value> {
        let uses = ids
            .iter()
            .map(|id| json!({ "id": id, "kind": KIND, "props": { "part": id } }));
        let page = json!({ "id": "around", "kind": "page", "children": uses.collect::<Vec<_>>() });
        parts::blocks_of(parts::expand(&page, &Map::new(), &parts))
    };
    Ok((place(&around.header), place(&around.footer)))
}

/// Make parts of the components that sites had before. Those in the header and
/// the footer are live at once, because visitors see them already.
pub(super) async fn from_components(
    conn: &mut SqliteConnection,
    site: &str,
    doc: &mut Appearance,
) -> Result<(), DbError> {
    let right = Right::Allowed(Because::Appearance);
    if doc.components.is_empty() {
        return Ok(());
    }
    let mut around = doc.around.take().unwrap_or_default();
    for component in std::mem::take(&mut doc.components) {
        let (tree, seo) = to_stored(&component.node);
        let id = new_id();
        let page = Page {
            slug: part_slug(&id),
            id,
            site_id: site.to_owned(),
            title: component.name,
            tree,
            seo,
            updated_at: 0,
        };
        let page = page.with_new_ids();
        let Page {
            title, tree, seo, ..
        } = page;
        let part = gesso_db::parts::create_in(conn, site, &title, tree, seo, right).await?;
        let place = match component.placement.as_str() {
            "header" => &mut around.header,
            "footer" => &mut around.footer,
            _ => continue,
        };
        published::publish_page_in(conn, &part.id, Approval::Bypassed).await?;
        place.push(part.id);
    }
    doc.around = Some(around);
    Ok(())
}

/// Check the parts of a document that is about to be written.
pub(super) async fn settle(
    conn: &mut SqliteConnection,
    site: &str,
    previous: &Appearance,
    doc: &mut Appearance,
) -> Res<()> {
    from_components(conn, site, doc).await?;
    let Some(around) = &doc.around else {
        return Ok(());
    };
    if around.header.len() > MAX || around.footer.len() > MAX {
        let message = format!("At most {MAX} shared parts can stand in one place.");
        return Err(Fail::field("around", message));
    }
    let old = previous.around.clone().unwrap_or_default();
    let known: BTreeSet<&String> = old.all().collect();
    let added: Vec<&String> = around.all().filter(|id| !known.contains(id)).collect();
    if added.is_empty() {
        return Ok(());
    }
    let there = gesso_db::parts::list_in(conn, site).await?;
    if added
        .iter()
        .any(|id| !there.iter().any(|part| part.id == **id))
    {
        return Err(Fail::field(
            "around",
            "This shared part does not exist any more.",
        ));
    }
    Ok(())
}
