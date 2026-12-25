//! The menu and the button of the header may lead to a draft: visitors do not
//! see such an entry until the draft is public. So it has to go along with it.

use crate::{addresses, DbError};
use gesso_core::content::address;
use serde_json::Value;
use sqlx::SqliteConnection;

/// What was a draft at `from` is at `to` now, or gone. What leads there leads to
/// `to` from now on, or is taken out. An address that somebody else has, or
/// that visitors still find, keeps its entries.
pub(crate) async fn follow_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    from: &str,
    to: Option<&str>,
) -> Result<(), DbError> {
    // `/` always answers.
    if from.is_empty() || to == Some(from) {
        return Ok(());
    }
    let stored: Option<String> =
        sqlx::query_scalar("SELECT document FROM site_appearance WHERE site_id = ?")
            .bind(site_id)
            .fetch_optional(&mut *conn)
            .await?;
    let Some(stored) = stored.filter(|doc| doc.contains(from)) else {
        return Ok(());
    };
    let mut doc: Value = serde_json::from_str(&stored)?;
    if !rewrite(&mut doc, from, to) {
        return Ok(());
    }
    let taken = addresses::in_the_way(conn, site_id, from, None).await?;
    if taken.is_some() {
        return Ok(());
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
    Ok(())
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
