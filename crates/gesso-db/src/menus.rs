//! The menu and the button of the header may lead to a draft: visitors do not
//! see such an entry until the draft is public. So it has to go along with it,
//! and with a page that gets another address later.

use crate::{addresses, redirects, DbError};
use gesso_core::content::address;
use serde_json::Value;
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::BTreeSet;

/// Entries lead to the page or item they were made for, wherever it is now: one
/// that says an address it had before gets the address of today. True when
/// there was one.
pub async fn refresh_in(conn: &mut SqliteConnection, site_id: &str) -> Result<bool, DbError> {
    let stored: Option<String> =
        sqlx::query_scalar("SELECT document FROM site_appearance WHERE site_id = ?")
            .bind(site_id)
            .fetch_optional(&mut *conn)
            .await?;
    let Some(stored) = stored else {
        return Ok(false);
    };
    let paths = paths(&serde_json::from_str(&stored)?);
    if paths.is_empty() {
        return Ok(false);
    }
    let old = redirects::from_in(conn, site_id, &serde_json::to_string(&paths)?).await?;
    let mut any = false;
    for hop in old {
        if let Some(to) = hop.to.filter(|to| *to != hop.source) {
            any |= follow_in(conn, site_id, &hop.source, Some(&to)).await?;
        }
    }
    Ok(any)
}

/// [`refresh_in`] for every site, for menus from before they followed.
pub async fn refresh_all(pool: &SqlitePool) -> Result<bool, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let sites: Vec<String> = sqlx::query_scalar("SELECT site_id FROM site_appearance")
        .fetch_all(&mut *tx)
        .await?;
    let mut any = false;
    for site in sites {
        any |= refresh_in(&mut tx, &site).await?;
    }
    tx.commit().await?;
    Ok(any)
}

/// Where the menus and the buttons lead on this site.
fn paths(doc: &Value) -> BTreeSet<String> {
    let others = doc.get("languages").and_then(Value::as_object);
    let others = others.into_iter().flat_map(|all| all.values());
    let buttons = [doc.pointer("/header/button")].into_iter();
    let buttons = buttons.chain(others.clone().map(|own| own.get("button")));
    let links = [doc].into_iter().chain(others);
    let links = links
        .filter_map(|own| own.get("links")?.as_array())
        .flatten();
    let all = links.chain(buttons.flatten());
    all.filter_map(|one| {
        let path = one.get("href")?.as_str()?.strip_prefix('/')?;
        let path = path.split(['#', '?']).next()?.trim_end_matches('/');
        (!path.is_empty()).then(|| path.to_owned())
    })
    .collect()
}

/// What was a draft at `from` is at `to` now, or gone. What leads there leads to
/// `to` from now on, or is taken out. What visitors are sent to from there goes
/// before both. An address that somebody else has, or that visitors still find,
/// keeps its entries. True when one changed.
pub(crate) async fn follow_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    from: &str,
    to: Option<&str>,
) -> Result<bool, DbError> {
    // `/` always answers.
    if from.is_empty() || to == Some(from) {
        return Ok(false);
    }
    let stored: Option<String> =
        sqlx::query_scalar("SELECT document FROM site_appearance WHERE site_id = ?")
            .bind(site_id)
            .fetch_optional(&mut *conn)
            .await?;
    let Some(stored) = stored.filter(|doc| doc.contains(from)) else {
        return Ok(false);
    };
    let mut doc: Value = serde_json::from_str(&stored)?;
    let asked = serde_json::to_string(&[from])?;
    let led = redirects::from_in(conn, site_id, &asked).await?;
    let led = led.into_iter().find_map(|led| led.to);
    let to = led.as_deref().filter(|led| *led != from).or(to);
    if !rewrite(&mut doc, from, to) {
        return Ok(false);
    }
    let taken = addresses::in_the_way(conn, site_id, from, None).await?;
    if taken.is_some() {
        return Ok(false);
    }
    // A screen with the menu from before has to load it again.
    let revision = doc["revision"].as_i64().unwrap_or_default() + 1;
    doc["revision"] = revision.into();
    sqlx::query("UPDATE site_appearance SET document = ?, revision = ? WHERE site_id = ?")
        .bind(doc.to_string())
        .bind(revision)
        .bind(site_id)
        .execute(conn)
        .await?;
    Ok(true)
}

/// True when something led to `from`.
fn rewrite(doc: &mut Value, from: &str, to: Option<&str>) -> bool {
    let mut hit = rewrite_one(doc, "/header/button", from, to);
    // The menus that the other languages have themselves.
    let others = doc.get_mut("languages").and_then(Value::as_object_mut);
    for own in others.into_iter().flat_map(|all| all.values_mut()) {
        hit |= rewrite_one(own, "/button", from, to);
    }
    hit
}

fn rewrite_one(doc: &mut Value, button: &str, from: &str, to: Option<&str>) -> bool {
    // The part of an address behind the path of `from`.
    let rest = |href: &Value| -> Option<String> {
        let href = href.as_str()?.strip_prefix('/')?;
        let end = href.find(['#', '?']).unwrap_or(href.len());
        (href[..end].trim_end_matches('/') == from).then(|| href[end..].to_owned())
    };
    let new = |rest: String| to.map(|to| Value::from(address::url_path(to) + &rest));
    let mut hit = false;
    if let Some(links) = doc.get_mut("links").and_then(Value::as_array_mut) {
        let mut lift = false;
        links.retain_mut(|link| {
            let is_first = link["depth"].as_u64().unwrap_or_default() == 0;
            // What stood under an entry that is gone moves up.
            match (is_first, lift) {
                (true, _) => lift = false,
                (false, true) => link["depth"] = 0.into(),
                (false, false) => {}
            }
            let Some(rest) = rest(&link["href"]) else {
                return true;
            };
            hit = true;
            match new(rest) {
                Some(href) => link["href"] = href,
                None => {
                    lift |= is_first;
                    return false;
                }
            }
            true
        });
    }
    if let Some(button) = doc.pointer_mut(button).filter(|button| button.is_object()) {
        if let Some(rest) = rest(&button["href"]) {
            hit = true;
            match new(rest) {
                Some(href) => button["href"] = href,
                None => *button = Value::Null,
            }
        }
    }
    hit
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn entries_go_along_or_leave_and_what_was_under_them_moves_up() {
        let link = |href: &str, depth: u8| json!({ "label": "x", "href": href, "depth": depth });
        let doc = json!({
            "links": [link("/a", 0), link("/zz/#top", 0), link("/zz/more/", 1), link("/b/", 1),
                link("/c/", 0), link("/zz", 1)],
            "header": { "show": true, "button": { "label": "Go", "href": "/zz/" } },
        });
        let mut next = doc.clone();
        assert!(rewrite(&mut next, "zz", Some("yy")));
        assert_eq!(next["links"][1], link("/yy/#top", 0));
        assert_eq!(next["links"][2], link("/zz/more/", 1));
        assert_eq!(next["links"][5], link("/yy/", 1));
        assert_eq!(next["header"]["button"]["href"], "/yy/");
        let mut next = doc.clone();
        assert!(rewrite(&mut next, "zz", None));
        let left = [
            link("/a", 0),
            link("/zz/more/", 0),
            link("/b/", 0),
            link("/c/", 0),
        ];
        assert_eq!(next["links"], json!(left));
        assert_eq!(next["header"]["button"], Value::Null);
        let mut next = doc.clone();
        assert!(!rewrite(&mut next, "z", None));
        assert_eq!(next, doc);
    }
}
