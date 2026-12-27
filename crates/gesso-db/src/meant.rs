//! What the links in texts and blocks mean.
//!
//! A link is stored as an address and means the page or item that was there
//! when it was written. While the redirect from that address stands, publishing
//! finds where it is now. Only when something else gets the address is the link
//! itself changed, in drafts and in what is online: visitors keep the page that
//! the link was made for.

use crate::pending::Text;
use crate::revisions::{self, Author};
use crate::{approvals, items, menus, pages, redirects, DbError};
use gesso_core::content::address::url_path;
use gesso_core::content::Target;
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
        gesso_core::content::TargetKind::Page => {
            (pages::get_in(conn, &target.id).await?).map(|page| Text::of_page(&page))
        }
        gesso_core::content::TargetKind::Item => {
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
