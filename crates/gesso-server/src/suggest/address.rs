//! Addresses: what an app calls a page, an item, a file, and one block or
//! field in it. `/pricing#0aww`, `posts/my-post#body`, `media/4k2p6x#alt`.

use super::names::{self, Names, SHORT};
use super::refusal::{Code, Problem, Refusal};
use super::say;
use gesso_core::content::{address, is_address, is_part_slug, Target, TargetKind};
use gesso_core::languages::item_path;
use gesso_db::targets::{info_in, Doc, Info};
use gesso_db::DbError;
use sqlx::SqliteConnection;

/// What an address leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Thing {
    /// A page, a design of a collection, a shared part or an item.
    Doc(Target),
    /// A file, by its id.
    File(String),
}

/// An address in its two halves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Parsed<'a> {
    pub thing: &'a str,
    /// A block or a field, without the `#`.
    pub part: Option<&'a str>,
}

pub(crate) fn parse(raw: &str) -> Parsed<'_> {
    let raw = raw.trim();
    match raw.split_once('#') {
        Some((thing, part)) => Parsed {
            thing: thing.trim(),
            part: Some(part.trim()).filter(|part| !part.is_empty()),
        },
        None => Parsed {
            thing: raw,
            part: None,
        },
    }
}

/// The page, item or file at an address. Drafts are found as well.
pub(crate) async fn find(
    conn: &mut SqliteConnection,
    names: &mut Names,
    thing: &str,
) -> Result<Thing, Problem> {
    let site = names.site.clone();
    let path = own_path(conn, &site, thing).await?;
    let thing = path.as_deref().unwrap_or(thing);
    if let Some(path) = thing.strip_prefix('/') {
        // A page with a part of itself, or a design, is not at a path.
        if let Some(target) = page_at(conn, &site, path).await? {
            return Ok(Thing::Doc(target));
        }
        if !path.starts_with("media/") {
            return Err(nothing(conn, &site, thing).await?.into());
        }
    }
    let short = thing.trim_matches('/');
    if short.starts_with("media/") {
        names.learn(conn, short).await?;
        return match names.named(short) {
            Some(file) => Ok(Thing::File(file.id.clone())),
            None => Err(Refusal::new(Code::RefNotFound, say::no_file(short))
                .next(say::FIND_FILE)
                .into()),
        };
    }
    if let Some((collection, slug)) = short.split_once('/') {
        let found: Option<(String, Option<String>)> =
            match slug {
                "*" => sqlx::query_as(
                    "SELECT p.id, p.id FROM collections c JOIN pages p ON p.id = c.template_page_id
                     WHERE c.site_id = ? AND c.slug = ? AND p.deleted_at IS NULL",
                )
                .bind(&site)
                .bind(collection)
                .fetch_optional(&mut *conn)
                .await?,
                slug if slug.ends_with("/*") => {
                    sqlx::query_as(
                        "SELECT p.id, p.id FROM collections c
                     JOIN translations t ON t.original_id = c.template_page_id
                     JOIN pages p ON p.id = t.target_id
                     WHERE c.site_id = ? AND c.slug = ? AND lower(t.lang) || '/*' = ?
                       AND p.deleted_at IS NULL",
                    )
                    .bind(&site)
                    .bind(collection)
                    .bind(slug)
                    .fetch_optional(&mut *conn)
                    .await?
                }
                // "Is online" lets SQLite use the index on live addresses. Without it, every
                // item of the collection is read.
                slug => sqlx::query_as(
                    "SELECT i.id, NULL FROM collections c JOIN items i ON i.collection_id = c.id
                     WHERE c.site_id = ?1 AND c.slug = ?2 AND i.deleted_at IS NULL
                       AND (i.slug = ?3 OR (i.published_at IS NOT NULL AND i.published_slug = ?3))
                     ORDER BY i.slug = ?3 DESC LIMIT 1",
                )
                .bind(&site)
                .bind(collection)
                .bind(slug)
                .fetch_optional(&mut *conn)
                .await?,
            };
        if let Some((id, page)) = found {
            return Ok(Thing::Doc(match page {
                Some(_) => Target::page(&id),
                None => Target::item(&id),
            }));
        }
        if collection == "part" {
            let ids = names::with_tail(conn, &site, "part", slug).await?;
            if let [id] = &ids[..] {
                return Ok(Thing::Doc(Target::page(id)));
            }
        }
    }
    // `pricing` is clear enough.
    match page_at(conn, &site, short).await? {
        Some(target) if !short.is_empty() => Ok(Thing::Doc(target)),
        _ => Err(nothing(conn, &site, thing).await?.into()),
    }
}

/// The path in a full address of this site.
async fn own_path(
    conn: &mut SqliteConnection,
    site: &str,
    raw: &str,
) -> Result<Option<String>, DbError> {
    let Ok(url) = url::Url::parse(raw) else {
        return Ok(None);
    };
    if !matches!(url.scheme(), "http" | "https") {
        return Ok(None);
    }
    let domain: Option<String> = sqlx::query_scalar("SELECT domain FROM sites WHERE id = ?")
        .bind(site)
        .fetch_optional(conn)
        .await?;
    let bare = |host: &str| host.strip_prefix("www.").unwrap_or(host).to_owned();
    let own = domain.as_deref().map(bare) == url.host_str().map(bare);
    Ok(own.then(|| url.path().to_owned()))
}

async fn page_at(
    conn: &mut SqliteConnection,
    site: &str,
    path: &str,
) -> Result<Option<Target>, DbError> {
    gesso_db::addresses::at(conn, site, path.trim_matches('/')).await
}

/// Nothing is there, and what is there under a similar name.
async fn nothing(conn: &mut SqliteConnection, site: &str, thing: &str) -> Result<Refusal, DbError> {
    // Enough for a small site. A large one has find_content.
    let known: Vec<String> = sqlx::query_scalar(
        "SELECT * FROM (SELECT '/' || slug FROM pages
            WHERE site_id = ?1 AND page_kind = 'page' AND deleted_at IS NULL LIMIT 1000)
         UNION ALL
         SELECT * FROM (SELECT c.slug || '/' || i.slug FROM items i
            JOIN collections c ON c.id = i.collection_id
            WHERE c.site_id = ?1 AND i.deleted_at IS NULL ORDER BY i.updated_at DESC LIMIT 1000)",
    )
    .bind(site)
    .fetch_all(conn)
    .await?;
    let close = closest(thing, known.iter().map(String::as_str), 5);
    Ok(Refusal::new(Code::RefNotFound, say::nothing_at(thing))
        .allowed(say::closest(&close))
        .next(say::FIND))
}

/// What the page or item is called in addresses: the way back from [`find`].
pub(crate) async fn of(conn: &mut SqliteConnection, doc: &Doc) -> Result<String, DbError> {
    let info = info_in(conn, &doc.target()).await?;
    of_info(conn, &doc.target(), &info.ok_or(DbError::NotFound)?).await
}

/// The same for whatever is known about it, also in the trash.
pub(crate) async fn of_info(
    conn: &mut SqliteConnection,
    target: &Target,
    info: &Info,
) -> Result<String, DbError> {
    if is_part_slug(&info.slug) {
        let all: Vec<String> =
            sqlx::query_scalar("SELECT id FROM pages WHERE site_id = ? AND page_kind = 'part'")
                .bind(&info.site_id)
                .fetch_all(conn)
                .await?;
        let all = all.iter().map(String::as_str);
        return Ok(format!("part/{}", names::tail(&target.id, all)));
    }
    let slug = match target.kind {
        TargetKind::Page if is_address(&info.slug) => return Ok(format!("/{}", info.slug)),
        TargetKind::Page => sqlx::query_scalar(
            "SELECT slug FROM collections WHERE template_page_id = ?1
                 UNION ALL
                 SELECT c.slug || '/' || lower(t.lang) FROM translations t
                 JOIN collections c ON c.template_page_id = t.original_id
                 WHERE t.target_id = ?1",
        )
        .bind(&target.id),
        TargetKind::Item => sqlx::query_scalar("SELECT slug FROM collections WHERE id = ?")
            .bind(&info.collection_id),
    };
    let slug: Option<String> = slug.fetch_optional(conn).await?;
    let slug = slug.unwrap_or_default();
    Ok(match target.kind {
        TargetKind::Page => format!("{slug}/*"),
        TargetKind::Item => format!("{slug}/{}", info.slug),
    })
}

/// Where a link to this page or item leads: the address visitors would use.
/// `None` when it has no page of its own.
pub(crate) async fn link_to(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<String>, DbError> {
    let Some(doc) = Doc::get_in(conn, target).await? else {
        return Ok(None);
    };
    match &doc {
        Doc::Page(page) => Ok(page.has_address().then(|| format!("/{}", page.slug))),
        Doc::Item { item, .. } => {
            let route: Option<Option<String>> =
                sqlx::query_scalar("SELECT route FROM collections WHERE id = ?")
                    .bind(&item.collection_id)
                    .fetch_optional(conn)
                    .await?;
            let path = route
                .flatten()
                .map(|route| address::url_path(&item_path(&route, &item.slug)));
            Ok(path.map(|path| match path.strip_suffix('/') {
                Some(bare) if !bare.is_empty() => bare.to_owned(),
                _ => path,
            }))
        }
    }
}

/// Up to `most` of `known` that look like `want`, the closest first.
pub(crate) fn closest<'a>(
    want: &str,
    known: impl Iterator<Item = &'a str>,
    most: usize,
) -> Vec<&'a str> {
    let want: Vec<char> = want.to_lowercase().chars().take(80).collect();
    let mut found: Vec<(usize, &str)> = known
        .filter_map(|name| {
            let other: Vec<char> = name.to_lowercase().chars().take(80).collect();
            let steps = distance(&want, &other);
            let whole: String = other.iter().collect();
            let bare: String = want.iter().filter(|c| **c != '/').collect();
            let inside = bare.len() >= SHORT && whole.contains(&bare);
            let near = steps * 5 <= want.len().max(other.len()) * 2;
            (near || inside).then_some((steps, name))
        })
        .collect();
    found.sort();
    found.dedup();
    found.truncate(most);
    found.into_iter().map(|(_, name)| name).collect()
}

/// How many letters have to change to get from one word to the other.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut before = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let next = (before + usize::from(x != y))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            before = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn similar_names_are_offered() {
        let known = ["/pricing", "/about", "/", "posts/pricing-news"];
        assert_eq!(closest("/pricng", known.into_iter(), 5), ["/pricing"]);
        assert_eq!(
            closest("pricing", known.into_iter(), 5),
            ["/pricing", "posts/pricing-news"]
        );
        assert!(closest("/imprint-xyz", known.into_iter(), 5).is_empty());
    }

    #[test]
    fn an_address_has_two_halves() {
        assert_eq!(parse(" /pricing#0aww ").part, Some("0aww"));
        assert_eq!(parse("/pricing#").part, None);
        assert_eq!(parse("#0aww").thing, "");
    }
}
