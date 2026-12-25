//! A telephone number or a mail address that visitors can press now, that this
//! draft no longer has, and that other places still do: whoever changed it here
//! meant all of them. It is looked for only when a draft gives one up.

use super::{Finding, Level};
use crate::appearance;
use crate::subject::Facts;
use gesso_core::content::Target;
use gesso_core::reach::Reach;
use gesso_db::own_roles;
use gesso_db::targets::Doc;
use gesso_db::DbError;
use serde::Serialize;
use sqlx::SqliteConnection;
use std::collections::BTreeSet;

/// Places that are named. The next ones follow when these are done.
const NAMED: usize = 5;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Place {
    /// `None` for the header and the footer.
    id: Option<String>,
    kind: String,
    title: String,
}

/// Every `tel:` and `mailto:` address in the JSON of a document.
fn pressed(json: &str) -> BTreeSet<&str> {
    let end = |c: char| c.is_whitespace() || matches!(c, '"' | '\\' | '\'' | '<' | '>' | '?' | '&');
    ["tel:", "mailto:"]
        .into_iter()
        .flat_map(|scheme| json.match_indices(scheme))
        .filter(|(at, _)| !json[..*at].ends_with(|c: char| c.is_alphanumeric()))
        .map(|(at, scheme)| {
            let rest = &json[at + scheme.len()..];
            &json[at..at + scheme.len() + rest.find(end).unwrap_or(rest.len())]
        })
        .filter(|found| !found.ends_with(':'))
        .collect()
}

fn json_of(doc: &Doc) -> Result<String, DbError> {
    Ok(match doc {
        Doc::Page(page) => serde_json::to_string(&(&page.tree, &page.seo))?,
        Doc::Item { item, .. } => serde_json::to_string(&(&item.data, &item.seo))?,
    })
}

pub(super) async fn still_there(
    conn: &mut SqliteConnection,
    target: &Target,
    draft: &Doc,
    reach: &Reach,
) -> Result<Vec<Finding>, DbError> {
    let (_, facts) = Facts::draft(conn, target).await?;
    let Some(live) = draft.live_in(conn).await? else {
        return Ok(Vec::new());
    };
    let (now, before) = (json_of(draft)?, json_of(&live)?);
    let (now, before) = (pressed(&now), pressed(&before));
    let mut out = Vec::new();
    for old in before.difference(&now) {
        let places = having(conn, &facts.site, target, old, reach).await?;
        if places.is_empty() {
            continue;
        }
        let shown = old.split_once(':').map_or(*old, |(_, shown)| shown);
        let of: Vec<String> = (places.iter().take(NAMED))
            .map(|place| match place.id {
                Some(_) => format!("on “{}”", place.title),
                None => "above or below every page".to_owned(),
            })
            .collect();
        let message = format!("You changed {shown} here. It is still {}.", of.join(", "));
        let title = "The same elsewhere";
        let mut found = Finding::new(Level::Warn, "same_elsewhere", title, message);
        found.places = places;
        out.push(found);
    }
    Ok(out)
}

/// Where visitors find `old`, and will after everything that waits is online.
async fn having(
    conn: &mut SqliteConnection,
    site: &str,
    but: &Target,
    old: &str,
    reach: &Reach,
) -> Result<Vec<Place>, DbError> {
    // A number can be the beginning of a longer one, so the text is read below.
    let near: Vec<(String, String, String, String)> = sqlx::query_as(
        "SELECT id, iif(page_kind = 'part', 'part', 'page'), title, tree_json || seo_json
         FROM pages WHERE site_id = ?1 AND id <> ?2 AND published_at IS NOT NULL
           AND deleted_at IS NULL AND (instr(tree_json, ?3) OR instr(seo_json, ?3))
         UNION ALL
         SELECT i.id, 'item', coalesce(i.data_json ->> ('$.' || c.title_field), i.slug), i.data_json
         FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE c.site_id = ?1 AND i.id <> ?2 AND i.published_at IS NOT NULL
           AND i.deleted_at IS NULL AND instr(i.data_json, ?3)
         LIMIT ?4",
    )
    .bind(site)
    .bind(&but.id)
    .bind(old)
    .bind(4 * NAMED as i64)
    .fetch_all(&mut *conn)
    .await?;
    let ids: Vec<String> = near.iter().map(|(id, ..)| id.clone()).collect();
    let own = own_roles::within_in(conn, reach, &ids).await?;
    let mut out: Vec<Place> = (near.into_iter())
        .filter(|(id, ..)| own.contains(id))
        .filter(|(.., json)| pressed(json).contains(old))
        .map(|(id, kind, title, _)| Place {
            id: Some(id),
            kind,
            title,
        })
        .take(NAMED)
        .collect();
    let frame = appearance::load_in(conn, site).await?;
    let around = serde_json::to_string(&frame)?;
    if pressed(&around).contains(old) {
        out.push(Place {
            id: None,
            kind: "frame".to_owned(),
            title: String::new(),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::pressed;

    #[test]
    fn finds_what_can_be_pressed() {
        let json = r#"{"href":"tel:+49221555","text":"<a href=\"mailto:a@b.test?subject=x\">a</a> hotel:7 tel: x"}"#;
        assert_eq!(
            Vec::from_iter(pressed(json)),
            ["mailto:a@b.test", "tel:+49221555"]
        );
    }
}
