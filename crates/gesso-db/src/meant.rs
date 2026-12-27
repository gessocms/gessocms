//! What the links in texts and blocks mean.
//!
//! A link is stored as an address and means the page or item that was there
//! when it was written. While the redirect from that address stands, publishing
//! finds where it is now. Only when something else gets the address is the link
//! itself changed, in drafts and in what is online: visitors keep the page that
//! the link was made for.
//!
//! When that page goes offline, whoever has one of its former addresses took
//! its place: its old addresses lead there until it is back.

use crate::addresses::{self, Look};
use crate::pending::Text;
use crate::revisions::{self, Author};
use crate::{approvals, collections, items, menus, pages, redirects, DbError};
use gesso_core::content::address::url_path;
use gesso_core::content::{Target, TargetKind};
use sqlx::SqliteConnection;

/// `path` goes to `new`, or to something that is not stored yet. Links that led
/// from there to another public page or item get its address of today.
pub(crate) async fn given_away_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    path: &str,
    new: Option<&Target>,
) -> Result<(), DbError> {
    if path.is_empty() {
        return Ok(());
    }
    let asked = serde_json::to_string(&[path])?;
    let old = redirects::from_in(conn, site_id, &asked).await?;
    let Some(old) = old.into_iter().next().filter(|r| r.target.as_ref() != new) else {
        return Ok(());
    };
    let Some(to) = old.to.filter(|to| to != path) else {
        return Ok(());
    };
    menus::follow_in(conn, site_id, path, Some(&to)).await?;
    lead_in(conn, site_id, "pages", path, &to).await?;
    lead_in(conn, site_id, "items", path, &to).await
}

/// `target` is about to go offline. Something public may have an address that it
/// had before: what leads to `target` leads there meanwhile.
pub(crate) async fn leaves_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
) -> Result<(), DbError> {
    for path in had_in(conn, target).await? {
        let there = addresses::look(conn, site_id, &path, Some(target), Look::Live).await?;
        let Some((kind, id)) = there.and_then(|there| Some((there.kind, there.id?))) else {
            continue;
        };
        // Only a page can say itself that an old address leads to it.
        let there = match kind {
            "item" => Target::item(id),
            _ => Target::page(id),
        };
        return hand_over_in(conn, site_id, target, &there).await;
    }
    Ok(())
}

/// Visitors find `target` at `path` now, and nothing leads away from there.
/// What had the address before and is offline is followed by `target`. With
/// `is_back` it was offline itself, and gets back what led to it.
pub(crate) async fn arrives_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
    path: &str,
    is_back: bool,
) -> Result<(), DbError> {
    let asked = serde_json::to_string(&[path])?;
    let led = redirects::from_in(conn, site_id, &asked).await?;
    let before = led.into_iter().find_map(|led| led.target);
    if let Some(before) = before.filter(|before| before != target && !path.is_empty()) {
        if items::live_path_in(conn, &before).await?.is_none() {
            hand_over_in(conn, site_id, &before, target).await?;
        }
    }
    redirects::claim_in(conn, site_id, path).await?;
    if !is_back {
        return Ok(());
    }
    let had = had_in(conn, target).await?;
    if had.is_empty() {
        return Ok(());
    }
    let led = redirects::from_in(conn, site_id, &serde_json::to_string(&had)?).await?;
    for led in led {
        let Some(other) = led.target.filter(|other| other != target) else {
            continue;
        };
        if !had_in(conn, &other).await?.contains(&led.source) {
            redirects::add_in(conn, site_id, &led.source, target).await?;
        }
    }
    Ok(())
}

/// What leads to `from` leads to `to`. The addresses that `to` had itself were
/// given to it already.
async fn hand_over_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    from: &Target,
    to: &Target,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE redirects SET target_kind = ?, target_id = ? WHERE site_id = ? AND target_id = ?",
    )
    .bind(to.kind.as_str())
    .bind(&to.id)
    .bind(site_id)
    .bind(&from.id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Addresses where visitors found this page or item, latest first. Never the
/// front page: whatever is there took no page's place.
async fn had_in(conn: &mut SqliteConnection, target: &Target) -> Result<Vec<String>, DbError> {
    let slugs: Vec<String> = sqlx::query_scalar(
        "SELECT snapshot_json ->> '$.slug' AS slug FROM versions
         WHERE target_id = ? AND kind = 'published' AND snapshot_json ->> '$.slug' <> ''
         GROUP BY slug ORDER BY max(created_at) DESC",
    )
    .bind(&target.id)
    .fetch_all(&mut *conn)
    .await?;
    if slugs.is_empty() || target.kind == TargetKind::Page {
        return Ok(slugs);
    }
    let Some(item) = items::get_in(conn, &target.id).await? else {
        return Ok(Vec::new());
    };
    let Some(collection) = collections::get_in(conn, &item.collection_id).await? else {
        return Ok(Vec::new());
    };
    let paths = slugs.iter().filter_map(|slug| collection.path_of(slug));
    Ok(paths.collect())
}

#[derive(sqlx::FromRow)]
struct Stored {
    id: String,
    draft: String,
    seo: String,
    live: Option<String>,
    live_seo: Option<String>,
}

async fn lead_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    table: &'static str,
    from: &str,
    to: &str,
) -> Result<(), DbError> {
    let is_page = table == "pages";
    let (find, write) = match is_page {
        true => (
            "SELECT id, tree_json AS draft, seo_json AS seo, published_tree_json AS live,
                    published_seo_json AS live_seo
             FROM pages WHERE site_id = ?1 AND (instr(tree_json, ?2) > 0 OR instr(seo_json, ?2) > 0
                OR instr(published_tree_json, ?2) > 0 OR instr(published_seo_json, ?2) > 0)",
            "UPDATE pages SET tree_json = ?, seo_json = ?, published_tree_json = ?,
                 published_seo_json = ? WHERE id = ?",
        ),
        false => (
            "SELECT i.id, i.data_json AS draft, i.seo_json AS seo, i.published_data_json AS live,
                    i.published_seo_json AS live_seo
             FROM items i JOIN collections c ON c.id = i.collection_id
             WHERE c.site_id = ?1 AND (instr(i.data_json, ?2) > 0
                OR instr(i.published_data_json, ?2) > 0)",
            "UPDATE items SET data_json = ?, seo_json = ?, published_data_json = ?,
                 published_seo_json = ? WHERE id = ?",
        ),
    };
    let to = url_path(to);
    let encoded = url_path(from);
    let encoded = encoded.trim_end_matches('/');
    let plain = format!("/{from}");
    for from in [plain.as_str(), encoded] {
        let rows: Vec<Stored> = sqlx::query_as(find)
            .bind(site_id)
            .bind(from)
            .fetch_all(&mut *conn)
            .await?;
        for row in rows {
            let led = [
                led(&row.draft, from, &to),
                led(&row.seo, from, &to),
                row.live.as_deref().and_then(|text| led(text, from, &to)),
                row.live_seo
                    .as_deref()
                    .and_then(|text| led(text, from, &to)),
            ];
            if led.iter().all(Option::is_none) {
                continue;
            }
            let target = match is_page {
                true => Target::page(&row.id),
                false => Target::item(&row.id),
            };
            let review = approvals::hold_in(conn, &target).await?;
            let before = text_of(conn, &target).await?;
            let [draft, seo, live, live_seo] = led;
            sqlx::query(write)
                .bind(draft.unwrap_or(row.draft))
                .bind(seo.unwrap_or(row.seo))
                .bind(live.or(row.live))
                .bind(live_seo.or(row.live_seo))
                .bind(&row.id)
                .execute(&mut *conn)
                .await?;
            let after = text_of(conn, &target).await?;
            if let (Some((from, before)), Some((_, after))) = (before, after) {
                let by = Author::default();
                revisions::sign_in(conn, &target, (from, before), &after, &by).await?;
            }
            approvals::keep_in(conn, &target, review).await?;
        }
        if encoded == plain {
            break;
        }
    }
    Ok(())
}

/// The draft and its revision. Nothing for what is in the trash.
async fn text_of(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<(i64, Text)>, DbError> {
    let text = match target.kind {
        TargetKind::Page => {
            (pages::get_in(conn, &target.id).await?).map(|page| Text::of_page(&page))
        }
        TargetKind::Item => {
            (items::get_in(conn, &target.id).await?).map(|item| Text::of_item(&item))
        }
    };
    Ok(match text {
        Some(text) => Some((revisions::current_in(conn, target).await?, text)),
        None => None,
    })
}

/// `json` with its links to `from` leading to `to`. It is changed as text, so
/// that everything else stays letter by letter as it was.
fn led(json: &str, from: &str, to: &str) -> Option<String> {
    let mut out = String::new();
    let mut done = 0;
    for (at, _) in json.match_indices(from) {
        let Some(before) = json.get(done..at) else {
            continue;
        };
        let is_link = before.ends_with("\"href\":\"") || before.ends_with("href=\\\"");
        let end = at + from.len();
        let rest = &json[end..];
        let rest = rest.strip_prefix('/').unwrap_or(rest);
        if !is_link || !rest.starts_with(['"', '\\', '#', '?']) {
            continue;
        }
        out.push_str(before);
        out.push_str(to);
        done = json.len() - rest.len();
    }
    (done > 0).then(|| out + &json[done..])
}

#[cfg(test)]
mod tests {
    use super::led;

    #[test]
    fn only_links_to_exactly_this_address_change() {
        let json = concat!(
            r#"[{"href":"/prices"},{"href":"/prices/#top"},{"href":"/prices/old"},"#,
            r#"{"href":"/pricesx"},{"text":"/prices"},{"href":"https://a.test/prices"},"#,
            r#"{"text":"<a href=\"/prices/\">a</a> <a href=\"/prices?x=1\">b</a> /prices"}]"#
        );
        let new = led(json, "/prices", "/our-prices/").unwrap();
        assert_eq!(
            new,
            concat!(
                r#"[{"href":"/our-prices/"},{"href":"/our-prices/#top"},{"href":"/prices/old"},"#,
                r#"{"href":"/pricesx"},{"text":"/prices"},{"href":"https://a.test/prices"},"#,
                r#"{"text":"<a href=\"/our-prices/\">a</a> <a href=\"/our-prices/?x=1\">b</a> /prices"}]"#
            )
        );
        assert_eq!(led(&new, "/prices", "/x/"), None);
    }
}
