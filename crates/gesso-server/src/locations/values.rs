//! Values of a location that a text names in braces, before the text is at
//! hundreds of them.

use super::Desk;
use crate::http::wire::{Fail, Res};
use crate::suggest::address::closest;
use axum::http::StatusCode;
use gesso_core::content::FieldType;
use gesso_core::local::{is_blank, Act};
use gesso_db::locations::Entry;
use gesso_db::DbError;
use gesso_render::local::{CONTACT, FINDER, HOURS, MAP};
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use std::collections::BTreeSet;

/// Names of locations beside a value.
const NAMED: usize = 20;

/// Everything in braces that could be meant as a name, also with a capital
/// letter or a space in it.
fn in_braces(text: &str) -> impl Iterator<Item = &str> {
    text.split('{').skip(1).filter_map(|rest| {
        let (name, _) = rest.split_once('}')?;
        let fine = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | ' ');
        let is_name = (1..=40).contains(&name.chars().count()) && name.chars().all(fine);
        is_name.then_some(name)
    })
}

/// The names in what a change says.
pub(super) fn named(act: &Act) -> BTreeSet<String> {
    let texts: Vec<&str> = match act {
        Act::Section { section } => vec![
            &section.title,
            &section.text,
            &section.label,
            &section.href,
            &section.alt,
        ],
        Act::Field { value, .. } => value.as_str().into_iter().collect(),
        Act::Price { price, .. } => vec![price],
        Act::Same { .. } => Vec::new(),
    };
    let names = texts.into_iter().flat_map(in_braces);
    names.map(str::to_owned).collect()
}

/// The names that texts can have on this site.
fn known(desk: &Desk) -> BTreeSet<&str> {
    let plain = desk.fields.iter().filter(|field| {
        matches!(
            field.field_type,
            FieldType::Text
                | FieldType::LongText
                | FieldType::Email
                | FieldType::Url
                | FieldType::Number
                | FieldType::Date
                | FieldType::Select
        )
    });
    let all = plain.map(|field| field.key.as_str());
    all.chain(["name"]).collect()
}

/// Names that no location has a value of, and what was probably meant.
pub(super) fn unknown(desk: &Desk, named: &BTreeSet<String>) -> Vec<Value> {
    let known = known(desk);
    let strange = named.iter().filter(|name| !known.contains(name.as_str()));
    let one = |name: &String| {
        let key = name.trim().to_lowercase().replace([' ', '-'], "_");
        let by_name = desk.fields.iter().find(|field| {
            field.name.trim().eq_ignore_ascii_case(name.trim()) && known.contains(&*field.key)
        });
        let near = by_name.map(|field| field.key.clone());
        let same = || known.get(key.as_str()).map(|key| (*key).to_owned());
        let near = near.or_else(same);
        let near = near.or_else(|| {
            closest(&key, known.iter().copied(), 1)
                .pop()
                .map(str::to_owned)
        });
        json!({ "name": name, "near": near })
    };
    strange.map(one).collect()
}

/// Which of `all` have no value for a name in the text, so that they miss it.
pub(super) fn lacks<'e>(
    desk: &Desk,
    named: &BTreeSet<String>,
    all: impl Iterator<Item = &'e Entry> + Clone,
) -> Vec<Value> {
    let known = known(desk);
    let own = named.iter().filter(|name| known.contains(name.as_str()));
    let own = own.filter(|name| *name != "name");
    let one = |name: &String| {
        let without = all.clone();
        let without = without.filter(|entry| is_blank(entry.data.get(name)));
        let names: Vec<String> = without.map(|entry| desk.title(entry)).collect();
        (!names.is_empty()).then(|| {
            json!({ "name": name, "count": names.len(), "names": names[..names.len().min(NAMED)] })
        })
    };
    own.filter_map(one).collect()
}

/// Refuse a text with names that visitors would read as they are, unless
/// somebody wants them there.
pub(super) fn refuse_unknown(desk: &Desk, act: &Act) -> Res<()> {
    let unknown = unknown(desk, &named(act));
    let Some(first) = unknown.first() else {
        return Ok(());
    };
    let name = first["name"].as_str().unwrap_or_default();
    let message =
        format!("No location has a value called {{{name}}}. Visitors would read it like that.");
    let body = json!({ "error": "unknown_values", "unknown": unknown, "message": message });
    Err(Fail::Body(StatusCode::CONFLICT, Box::new(body)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_found_however_somebody_wrote_it() {
        let found: Vec<&str> = in_braces("{phone} {Phone} {opening hours} {} {a:b} {x").collect();
        assert_eq!(found, ["phone", "Phone", "opening hours"]);
    }
}

/// Whether some page or part that is online shows a field of the locations: as
/// a value, as `{field}` in a text, or with a block that reads it.
pub(super) async fn is_shown_in(
    conn: &mut SqliteConnection,
    site: &str,
    field: &str,
) -> Result<bool, DbError> {
    let mut looks = vec![
        format!("\"{field}\""),
        format!("\"{field}."),
        format!("{{{field}}}"),
    ];
    // The finder shows what `locations.json` has.
    let (address, contact) = (
        ["street", "postcode", "town", "region"],
        ["phone", "email", "book"],
    );
    let blocks: &[&str] = match field {
        "hours" => &[HOURS, FINDER],
        "special_hours" => &[HOURS],
        "map" => &[MAP],
        _ if address.contains(&field) => &[CONTACT, FINDER],
        "phone" => &[CONTACT, FINDER],
        "lat" | "lng" => &[CONTACT, MAP, FINDER],
        _ if contact.contains(&field) => &[CONTACT],
        _ => &[],
    };
    looks.extend(blocks.iter().map(|block| format!("\"{block}\"")));
    let looks = serde_json::to_string(&looks)?;
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pages p, json_each(?2) l
             WHERE p.site_id = ?1 AND p.deleted_at IS NULL
               AND p.published_tree_json IS NOT NULL
               AND (instr(p.published_tree_json, l.value) > 0
                    OR instr(coalesce(p.published_seo_json, ''), l.value) > 0))",
    )
    .bind(site)
    .bind(looks)
    .fetch_one(conn)
    .await?)
}
