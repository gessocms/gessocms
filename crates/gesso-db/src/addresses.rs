//! One check for every new address of a site: pages, item pages, the old paths
//! a page lists, and the names the site keeps for itself.
//!
//! A redirect that Gesso recorded for a renamed page or item is not in the way.
//! It yields to whatever is put at its address ([`crate::redirects::claim_in`]).

use crate::targets::item_title;
use crate::{redirects, DbError};
use gesso_core::content::address::{self, Numbers, Source};
use gesso_core::content::{validate_path, Target};
use gesso_core::languages;
use serde::Serialize;
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::HashMap;

/// What already uses an address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InTheWay {
    /// `page`, `item`, `redirect`, `collection` or `reserved`.
    pub kind: &'static str,
    /// The page, item or collection, if it is one.
    pub id: Option<String>,
    pub title: String,
    /// The address both want, as visitors see it. Empty for an item of a
    /// collection without addresses.
    pub path: String,
    pub trashed: bool,
}

impl InTheWay {
    /// A sentence for the person who chose the address.
    pub fn message(&self) -> String {
        let Self { path, title, .. } = self;
        if self.trashed {
            let what = match self.kind {
                "redirect" => "page",
                kind => kind,
            };
            let name = match title.trim() {
                "" => String::new(),
                title => format!(" (\"{title}\")"),
            };
            let use_it = match self.kind {
                "redirect" => "has this old address",
                _ => "uses this address",
            };
            return format!(
                "A{} {what} in the trash{name} {use_it}. Restore it or delete it forever.",
                if what == "item" { "n" } else { "" }
            );
        }
        match self.kind {
            "reserved" => format!("{path} cannot be used: \"{title}\" is reserved."),
            "page" if path == "/" => format!(
                "\"{title}\" is the home page. Give this page an address, then choose Make home page."
            ),
            "redirect" => format!("{path} is already an old address of \"{title}\"."),
            // An item without an address of its own.
            "item" if path.is_empty() => "Something else has this address already.".to_owned(),
            "collection" => format!("{path} is already the address of the collection \"{title}\"."),
            kind => format!("{path} is already the address of the {kind} \"{title}\"."),
        }
    }
}

#[derive(sqlx::FromRow)]
struct Holder {
    id: String,
    title: String,
    trashed: bool,
}

/// Which versions an address is compared with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// Drafts, what is live, and the trash: for an address somebody chooses.
    Everywhere,
    /// Only what visitors can reach: for a draft that goes live now.
    Live,
    /// Drafts and what is live. What is in the trash gives way.
    Open,
}

/// What keeps `path` from being used by something new. `but` is the page or
/// item that asks: it is never in its own way.
pub async fn in_the_way(
    conn: &mut SqliteConnection,
    site_id: &str,
    path: &str,
    but: Option<&Target>,
) -> Result<Option<InTheWay>, DbError> {
    look(conn, site_id, path, but, Look::Everywhere).await
}

pub(crate) async fn look(
    conn: &mut SqliteConnection,
    site_id: &str,
    path: &str,
    but: Option<&Target>,
    look: Look,
) -> Result<Option<InTheWay>, DbError> {
    let but = but.map_or(Vec::new(), |target| vec![target.id.as_str()]);
    look_past(conn, site_id, path, &but, look).await
}

/// [`look`] for an address that several pages and items may give up.
async fn look_past(
    conn: &mut SqliteConnection,
    site_id: &str,
    path: &str,
    but: &[&str],
    look: Look,
) -> Result<Option<InTheWay>, DbError> {
    let drafts = look != Look::Live;
    let trash = look == Look::Everywhere;
    let url = address::url_path(path);
    if let Some(name) = address::reserved_name(path) {
        return Ok(Some(InTheWay {
            kind: "reserved",
            id: None,
            title: name.to_owned(),
            path: url,
            trashed: false,
        }));
    }
    let past = serde_json::to_string(but)?;
    let found = |kind| {
        let path = url.clone();
        move |h: Holder| InTheWay {
            kind,
            id: Some(h.id),
            title: h.title,
            path,
            trashed: h.trashed,
        }
    };
    let page: Option<Holder> = sqlx::query_as(
        "SELECT id, title, deleted_at IS NOT NULL AS trashed FROM pages
         WHERE ?4 AND site_id = ?1 AND id NOT IN (SELECT value FROM json_each(?3))
           AND page_kind = 'page' AND slug = ?2 AND (?5 OR deleted_at IS NULL)
         UNION ALL
         SELECT id, title, 0 FROM pages
         WHERE site_id = ?1 AND id NOT IN (SELECT value FROM json_each(?3)) AND published_at IS NOT NULL AND page_kind = 'page'
           AND published_slug = ?2
         LIMIT 1",
    )
    .bind(site_id)
    .bind(path)
    .bind(&past)
    .bind(drafts)
    .bind(trash)
    .fetch_optional(&mut *conn)
    .await?;
    if page.is_some() {
        return Ok(page.map(found("page")));
    }
    for (route, slug) in languages::places(path) {
        let item: Option<Holder> = sqlx::query_as(concat!(
            "SELECT i.id, ",
            item_title!(),
            " AS title, i.deleted_at IS NOT NULL AS trashed
             FROM items i JOIN collections c ON c.id = i.collection_id
             WHERE c.site_id = ?1 AND c.route = ?2
               AND i.id NOT IN (SELECT value FROM json_each(?4))
               AND ((?5 AND i.slug = ?3 AND (?6 OR i.deleted_at IS NULL)) OR (i.published_at IS NOT NULL AND i.published_slug = ?3))
             LIMIT 1"
        ))
        .bind(site_id)
        .bind(route)
        .bind(slug)
        .bind(&past)
        .bind(drafts)
        .bind(trash)
        .fetch_optional(&mut *conn)
        .await?;
        if item.is_some() {
            return Ok(item.map(found("item")));
        }
    }
    Ok(alias(conn, site_id, path, &past, look)
        .await?
        .map(found("redirect")))
}

/// The page or item that answers at `path`: for visitors, or else as a draft.
/// A further page of a list, such as `blog/page/2`, is the page of the list.
pub async fn at(
    conn: &mut SqliteConnection,
    site_id: &str,
    path: &str,
) -> Result<Option<Target>, DbError> {
    let numbered = path.rsplit_once('/').and_then(|(before, number)| {
        let list = before.strip_suffix(address::PAGINATION)?;
        let list = list.strip_suffix('/').or(list.is_empty().then_some(""))?;
        number.bytes().all(|b| b.is_ascii_digit()).then_some(list)
    });
    let path = numbered.unwrap_or(path);
    if validate_path(path, true).is_err() {
        return Ok(None);
    }
    for at in [Look::Live, Look::Everywhere] {
        let found = look(conn, site_id, path, None, at).await?;
        if let Some((kind, id)) = found
            .filter(|found| !found.trashed)
            .and_then(|found| Some((found.kind, found.id?)))
        {
            return Ok(Some(match kind {
                "item" => Target::item(&id),
                _ => Target::page(&id),
            }));
        }
    }
    Ok(None)
}

/// The page that lists `path` among its old addresses.
async fn alias(
    conn: &mut SqliteConnection,
    site_id: &str,
    path: &str,
    past: &str,
    look: Look,
) -> Result<Option<Holder>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, title, deleted_at IS NOT NULL AS trashed FROM pages
         WHERE site_id = ?1 AND id NOT IN (SELECT value FROM json_each(?3))
           AND (?5 OR deleted_at IS NULL)
           AND (instr(seo_json, '\"gesso_redirects\"') > 0
                OR instr(published_seo_json, '\"gesso_redirects\"') > 0)
           AND (
             (?4 AND EXISTS (SELECT 1 FROM json_each(seo_json, '$.gesso_redirects')
                             WHERE value = ?2))
             OR EXISTS (SELECT 1 FROM json_each(published_seo_json, '$.gesso_redirects')
                        WHERE value = ?2))
         LIMIT 1",
    )
    .bind(site_id)
    .bind(path)
    .bind(past)
    .bind(look != Look::Live)
    .bind(look == Look::Everywhere)
    .fetch_optional(conn)
    .await?)
}

/// Turn what is in the way into an error.
pub(crate) fn free(found: Option<InTheWay>) -> Result<(), DbError> {
    match found {
        Some(found) => Err(DbError::Address(Box::new(found))),
        None => Ok(()),
    }
}

/// [`DbError::Address`] when something is in the way of `path`.
pub async fn check_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    path: &str,
    but: Option<&Target>,
) -> Result<(), DbError> {
    free(in_the_way(conn, site_id, path, but).await?)
}

/// What keeps `source` from leading visitors to `owner`: anything that answers
/// there itself, or a redirect to somewhere else.
pub async fn source_in_the_way(
    conn: &mut SqliteConnection,
    site_id: &str,
    source: &Source,
    owner: &Target,
) -> Result<Option<InTheWay>, DbError> {
    look_source(conn, site_id, source, owner, Look::Everywhere).await
}

/// The same once the pages and items `going` are in the trash. What is there
/// already gives way too: its draft keeps the address, and gets it back when
/// it is published again.
pub async fn source_in_the_way_past(
    conn: &mut SqliteConnection,
    site_id: &str,
    source: &Source,
    owner: &Target,
    going: &[&str],
) -> Result<Option<InTheWay>, DbError> {
    look_source_past(conn, site_id, source, owner, going, Look::Open).await
}

pub(crate) async fn look_source(
    conn: &mut SqliteConnection,
    site_id: &str,
    source: &Source,
    owner: &Target,
    at: Look,
) -> Result<Option<InTheWay>, DbError> {
    look_source_past(conn, site_id, source, owner, &[], at).await
}

/// The page or item that `source` leads to because it was there before, or
/// because somebody said so. An address that a page lists itself is none: that
/// list says where it leads.
pub async fn led_from(
    conn: &mut SqliteConnection,
    site_id: &str,
    source: &Source,
    going: &[&str],
) -> Result<Option<Target>, DbError> {
    let text = source.text();
    let past = serde_json::to_string(going)?;
    if alias(conn, site_id, &text, &past, Look::Open)
        .await?
        .is_some()
    {
        return Ok(None);
    }
    let asked = serde_json::to_string(&[&text])?;
    let found = redirects::from_in(conn, site_id, &asked).await?;
    Ok(found.into_iter().find_map(|redirect| redirect.target))
}

async fn look_source_past(
    conn: &mut SqliteConnection,
    site_id: &str,
    source: &Source,
    owner: &Target,
    going: &[&str],
    at: Look,
) -> Result<Option<InTheWay>, DbError> {
    let text = source.text();
    let mut with_owner = going.to_vec();
    with_owner.push(&owner.id);
    if let Some(path) = source.hides().filter(|p| validate_path(p, true).is_ok()) {
        // The other address of the owner too: it cannot lead to itself.
        for but in [&with_owner[..], going] {
            if let Some(found) = look_past(conn, site_id, path, but, at).await? {
                let own = found.id.as_ref() == Some(&owner.id);
                if !(own && found.kind == "redirect") {
                    return Ok(Some(found));
                }
            }
        }
    }
    let past = serde_json::to_string(&with_owner)?;
    let holder = match alias(conn, site_id, &text, &past, at).await? {
        Some(holder) => Some(holder),
        None if at == Look::Live => None,
        None => {
            sqlx::query_as(concat!(
                "SELECT coalesce(r.target_id, '') AS id, coalesce(p.title, ",
                item_title!(),
                ", f.name, r.to_path) AS title, 0 AS trashed
                 FROM redirects r
                 LEFT JOIN pages p ON p.id = r.target_id
                 LEFT JOIN items i ON i.id = r.target_id
                 LEFT JOIN collections c ON c.id = i.collection_id
                 LEFT JOIN collections f ON f.id = r.collection_id
                 WHERE r.site_id = ? AND r.source = ? AND coalesce(r.target_id, '') NOT IN
                       (SELECT value FROM json_each(?))
                   AND p.deleted_at IS NULL AND i.deleted_at IS NULL"
            ))
            .bind(site_id)
            .bind(&text)
            .bind(&past)
            .fetch_optional(&mut *conn)
            .await?
        }
    };
    Ok(holder.map(|h| InTheWay {
        kind: "redirect",
        id: Some(h.id).filter(|id| !id.is_empty()),
        title: h.title,
        path: format!("/{text}"),
        trashed: h.trashed,
    }))
}

/// Path of the page of every item on the site, and whether visitors can open
/// it now. A live item with a new address has two.
pub async fn item_paths(pool: &SqlitePool, site_id: &str) -> Result<Vec<(String, bool)>, DbError> {
    // Read once for both: all items of the site are looked at.
    let found: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT c.route, i.slug, iif(i.published_at IS NULL, NULL, i.published_slug)
         FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE c.site_id = ? AND c.route IS NOT NULL AND i.deleted_at IS NULL",
    )
    .bind(site_id)
    .fetch_all(pool)
    .await?;
    let mut out = Vec::with_capacity(found.len() * 2);
    for (route, slug, live) in found {
        out.push((languages::item_path(&route, &slug), false));
        out.extend(live.map(|live| (languages::item_path(&route, &live), true)));
    }
    Ok(out)
}

/// Every old address that somebody wrote down, in a draft too, whether or not
/// it leads anywhere.
pub async fn old(pool: &SqlitePool, site_id: &str) -> Result<Vec<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT source FROM redirects WHERE site_id = ?1
         UNION
         SELECT a.value FROM pages p INDEXED BY pages_old_addresses_idx
         CROSS JOIN json_each(json_array(p.seo_json, p.published_seo_json)) side
         CROSS JOIN json_each(side.value, '$.gesso_redirects') a
         WHERE p.site_id = ?1 AND p.page_kind = 'page' AND p.deleted_at IS NULL
           AND (instr(p.seo_json, '\"gesso_redirects\"') > 0
                OR instr(p.published_seo_json, '\"gesso_redirects\"') > 0)
           AND a.type = 'text'",
    )
    .bind(site_id)
    .fetch_all(pool)
    .await?)
}

/// A page at an address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageThere {
    pub id: String,
    pub title: String,
}

/// Everything that a site has at one address, or that leads on from there.
#[derive(Debug, Clone, Default)]
pub struct There {
    pub live_page: Option<PageThere>,
    pub draft_page: Option<PageThere>,
    /// The draft of a page is there, or that of a design or of something in the
    /// trash.
    pub taken: bool,
    /// Visitors find an item there.
    pub live_item: bool,
    pub draft_item: bool,
    pub redirect: Option<redirects::Redirect>,
    /// Ids of the public pages that list it as an old address.
    pub live_alias: Vec<String>,
    /// Ids of the pages whose drafts do.
    pub draft_alias: Vec<String>,
}

/// What is at each of these addresses. It looks up only those, however many
/// pages and items the site has.
pub async fn there(
    conn: &mut SqliteConnection,
    site_id: &str,
    paths: &[String],
) -> Result<HashMap<String, There>, DbError> {
    let mut out: HashMap<String, There> = HashMap::new();
    out.extend(paths.iter().map(|path| (path.clone(), There::default())));
    if out.is_empty() {
        return Ok(out);
    }
    let asked = serde_json::to_string(paths)?;

    #[derive(sqlx::FromRow)]
    struct PageRow {
        path: String,
        id: String,
        title: String,
        live: bool,
        is_page: bool,
    }
    let pages: Vec<PageRow> = sqlx::query_as(
        "SELECT v.value AS path, p.id, p.title, 0 AS live,
                p.page_kind = 'page' AND p.deleted_at IS NULL AS is_page
         FROM json_each(?2) v CROSS JOIN pages p ON p.site_id = ?1 AND p.slug = v.value
         UNION ALL
         SELECT v.value, p.id, p.published_title, 1,
                p.page_kind = 'page' AND p.deleted_at IS NULL
         FROM json_each(?2) v CROSS JOIN pages p INDEXED BY pages_published_slug_idx
           ON p.site_id = ?1 AND p.published_slug = v.value AND p.published_at IS NOT NULL",
    )
    .bind(site_id)
    .bind(&asked)
    .fetch_all(&mut *conn)
    .await?;
    for row in pages {
        let there = out.entry(row.path).or_default();
        there.taken |= !row.live;
        if row.is_page {
            let place = match row.live {
                true => &mut there.live_page,
                false => &mut there.draft_page,
            };
            *place = Some(PageThere {
                id: row.id,
                title: row.title,
            });
        }
    }

    let below = paths.iter().flat_map(|path| languages::places(path));
    let below: Vec<(String, String)> = below.collect();
    let items: Vec<(String, bool)> = sqlx::query_as(concat!(
        "SELECT ",
        crate::item_path!("c.route", "i.slug"),
        ", 0
         FROM json_each(?2) v CROSS JOIN collections c
           ON c.site_id = ?1 AND c.route = v.value ->> 0
         CROSS JOIN items i ON i.collection_id = c.id AND i.slug = v.value ->> 1
         WHERE i.deleted_at IS NULL
         UNION ALL
         SELECT ",
        crate::item_path!("c.route", "i.published_slug"),
        ", 1
         FROM json_each(?2) v CROSS JOIN collections c
           ON c.site_id = ?1 AND c.route = v.value ->> 0
         CROSS JOIN items i INDEXED BY items_published_slug_idx
           ON i.collection_id = c.id AND i.published_slug = v.value ->> 1
              AND i.published_at IS NOT NULL
         WHERE i.deleted_at IS NULL",
    ))
    .bind(site_id)
    .bind(serde_json::to_string(&below)?)
    .fetch_all(&mut *conn)
    .await?;
    for (path, live) in items {
        let there = out.entry(path).or_default();
        match live {
            true => there.live_item = true,
            false => there.draft_item = true,
        }
    }

    for redirect in redirects::from_in(conn, site_id, &asked).await? {
        let there = out.entry(redirect.source.clone()).or_default();
        there.redirect = Some(redirect);
    }

    // Few pages list an old address, and an index knows which.
    let aliases: Vec<(String, bool, String)> = sqlx::query_as(
        "SELECT p.id, 0, a.value FROM pages p INDEXED BY pages_old_addresses_idx
         CROSS JOIN json_each(p.seo_json, '$.gesso_redirects') a
         WHERE p.site_id = ?1 AND p.page_kind = 'page' AND p.deleted_at IS NULL
           AND (instr(p.seo_json, '\"gesso_redirects\"') > 0
                OR instr(p.published_seo_json, '\"gesso_redirects\"') > 0)
           AND a.type = 'text'
         UNION ALL
         SELECT p.id, 1, a.value
         FROM pages p INDEXED BY pages_old_addresses_idx
         CROSS JOIN json_each(p.published_seo_json, '$.gesso_redirects') a
         WHERE p.site_id = ?1 AND p.page_kind = 'page' AND p.deleted_at IS NULL
           AND p.published_at IS NOT NULL
           AND (instr(p.seo_json, '\"gesso_redirects\"') > 0
                OR instr(p.published_seo_json, '\"gesso_redirects\"') > 0)
           AND a.type = 'text'",
    )
    .bind(site_id)
    .fetch_all(conn)
    .await?;
    for (id, live, alias) in aliases {
        let Ok(source) = Source::parse(&alias) else {
            continue;
        };
        if let Some(there) = out.get_mut(&source.text()) {
            match live {
                true => there.live_alias.push(id),
                false => there.draft_alias.push(id),
            }
        }
    }
    Ok(out)
}

/// `base`, or `base-2` and so on: a path that nothing on the site uses, not
/// even as an old address. Below a folder that is reserved nothing is ever
/// free, so there the folder gets another name.
pub async fn free_path_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    base: &str,
) -> Result<String, DbError> {
    let base = &address::beside_reserved(base, address::reserved_name);
    let mut numbers = Numbers::default();
    while let Some(path) = numbers.next(base) {
        let old: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM redirects WHERE site_id = ? AND source = ?)",
        )
        .bind(site_id)
        .bind(&path)
        .fetch_one(&mut *conn)
        .await?;
        numbers.tried(!old && in_the_way(conn, site_id, &path, None).await?.is_none());
    }
    numbers.found(base).ok_or_else(|| none_free(base))
}

/// Every number behind `base` is in use.
pub(crate) fn none_free(base: &str) -> DbError {
    DbError::Refused {
        field: "slug",
        message: format!(
            "No free address was found beside {}.",
            address::url_path(base)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::tests::{field, posts, Posts};
    use crate::{collections, items, pages, published};
    use gesso_core::content::{new_id, FieldType, ItemStatus, Page};
    use serde_json::{json, Map};

    async fn page(posts: &Posts, slug: &str, old: &[&str]) -> Result<Page, DbError> {
        let mut seo = Map::new();
        if !old.is_empty() {
            seo.insert("gesso_redirects".into(), json!(old));
        }
        let page = Page {
            id: new_id(),
            site_id: posts.collection.site_id.clone(),
            slug: slug.into(),
            title: format!("Page {slug}"),
            tree: pages::sample_tree(),
            seo,
            updated_at: 0,
        };
        pages::create(&posts.pool, page).await
    }

    /// Items under `/blog/`, one of them `/blog/hello/`.
    async fn blog() -> Posts {
        let mut posts = posts(vec![field("title", FieldType::Text, json!({}))]).await;
        posts.collection.route = Some("blog".into());
        collections::update(&posts.pool, &posts.collection)
            .await
            .unwrap();
        posts
            .add("hello", ItemStatus::Published, json!({ "title": "Hello" }))
            .await;
        posts
    }

    #[tokio::test]
    async fn items_have_pages_as_soon_as_their_collection_has_a_route() {
        let posts = blog().await;
        let (pool, site) = (&posts.pool, posts.collection.site_id.as_str());
        let draft = posts.add("next", ItemStatus::Draft, json!({ "title": "Next" }));
        let draft = draft.await;
        let paths = || async {
            let mut paths = item_paths(pool, site).await.unwrap();
            paths.sort();
            paths
        };
        let all = [
            ("blog/hello".to_owned(), false),
            ("blog/hello".into(), true),
            ("blog/next".into(), false),
        ];
        assert_eq!(paths().await, all);
        let mut conn = pool.acquire().await.unwrap();
        // One that is online is the better example.
        let sample = items::sample_in(&mut conn, &posts.collection.id, "").await;
        assert_ne!(sample.unwrap().unwrap(), draft.id);
        drop(conn);

        let shapes = published::public_schema(pool, site).await.unwrap();
        assert_eq!(shapes.len(), 1);
        let mut hidden = shapes[0].collection.clone();
        hidden.settings.public_api = false;
        collections::update(pool, &hidden).await.unwrap();
        assert!(published::public_schema(pool, site)
            .await
            .unwrap()
            .is_empty());
        assert_eq!(published::site_schema(pool, site).await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn one_check_covers_pages_items_redirects_and_reserved_names() {
        let posts = blog().await;
        let about = page(&posts, "about/team", &["old-team"]).await.unwrap();
        let site = posts.collection.site_id.as_str();
        let mut conn = posts.pool.acquire().await.unwrap();
        for (path, message) in [
            (
                "about/team",
                "/about/team/ is already the address of the page \"Page about/team\".",
            ),
            (
                "blog/hello",
                "/blog/hello/ is already the address of the item \"Hello\".",
            ),
            (
                "old-team",
                "/old-team/ is already an old address of \"Page about/team\".",
            ),
            (
                "media/x",
                "/media/x/ cannot be used: \"media\" is reserved.",
            ),
        ] {
            let found = in_the_way(&mut conn, site, path, None).await.unwrap();
            assert_eq!(found.unwrap().message(), message);
        }
        for path in ["blog", "blog/other", "about", "hello"] {
            let found = in_the_way(&mut conn, site, path, None).await.unwrap();
            assert_eq!(found, None, "{path}");
        }
        let own = Target::page(&about.id);
        check_in(&mut conn, site, "about/team", Some(&own))
            .await
            .unwrap();
        assert_eq!(
            free_path_in(&mut conn, site, "about/team").await.unwrap(),
            "about/team-2"
        );
        for (base, free) in [("media/x", "media-2/x"), ("a/page", "a/page-2")] {
            assert_eq!(free_path_in(&mut conn, site, base).await.unwrap(), free);
        }
        drop(conn);
        // What is in the trash keeps its address, and says what to do about it.
        pages::trash(&posts.pool, &about.id).await.unwrap();
        sqlx::query("UPDATE items SET deleted_at = 1, published_at = NULL")
            .execute(&posts.pool)
            .await
            .unwrap();
        let mut conn = posts.pool.acquire().await.unwrap();
        for (path, message) in [
            (
                "about/team",
                "A page in the trash (\"Page about/team\") uses this address. Restore it or delete it forever.",
            ),
            (
                "blog/hello",
                "An item in the trash (\"Hello\") uses this address. Restore it or delete it forever.",
            ),
            (
                "old-team",
                "A page in the trash (\"Page about/team\") has this old address. Restore it or delete it forever.",
            ),
        ] {
            let found = in_the_way(&mut conn, site, path, None).await.unwrap();
            assert_eq!(found.unwrap().message(), message);
        }
        drop(conn);
        // And from the side of an item.
        page(&posts, "blog/taken", &[]).await.unwrap();
        let err = posts.try_add("taken", ItemStatus::Draft, json!({})).await;
        assert!(matches!(err, Err(DbError::Address(way)) if way.kind == "page"));
    }

    #[tokio::test]
    async fn an_old_address_never_hides_what_is_live() {
        let posts = blog().await;
        let about = page(&posts, "about", &["2024/03/My_Post.html"]).await;
        let about = Target::page(&about.unwrap().id);
        let other = page(&posts, "other", &[]).await.unwrap();
        let site = posts.collection.site_id.as_str();
        let mut conn = posts.pool.acquire().await.unwrap();
        redirects::add_in(&mut conn, site, "gone", &Target::page(&other.id))
            .await
            .unwrap();
        for (source, kind) in [
            ("/blog/hello/", Some("item")),
            ("/blog/hello/index.html", Some("item")),
            ("/other/", Some("page")),
            ("/about/", Some("page")),
            ("/gone", Some("redirect")),
            ("/2024/03/My_Post.html", None),
            ("/?p=12", None),
            ("/about/?old=1", None),
        ] {
            let source = Source::parse(source).unwrap();
            let found = source_in_the_way(&mut conn, site, &source, &about).await;
            assert_eq!(found.unwrap().map(|f| f.kind), kind, "{source:?}");
        }
        // What is in the trash keeps its old addresses only until they are
        // wanted elsewhere.
        pages::trash_in(&mut conn, &other.id).await.unwrap();
        let gone = Source::parse("/gone").unwrap();
        let found = source_in_the_way(&mut conn, site, &gone, &about).await;
        assert_eq!(found.unwrap(), None);
    }

    #[tokio::test]
    async fn a_renamed_item_leaves_a_redirect_that_yields_to_a_new_one() {
        let posts = blog().await;
        let site = posts.collection.site_id.clone();
        let mut item = posts.get("hello").await;
        item.slug = "hello-world".into();
        posts.save(&item).await;
        // Until the rename is live, visitors still find it at the old address.
        let taken = posts.try_add("hello", ItemStatus::Draft, json!({})).await;
        assert!(matches!(taken, Err(DbError::Address(_))));
        published::publish_item(&posts.pool, &item.id)
            .await
            .unwrap();
        let to = redirects::resolve(&posts.pool, &site, "blog/hello").await;
        assert_eq!(to.unwrap().as_deref(), Some("blog/hello-world"));
        posts.add("hello", ItemStatus::Published, json!({})).await;
        let to = redirects::resolve(&posts.pool, &site, "blog/hello").await;
        assert_eq!(to.unwrap(), None);
        let mut conn = posts.pool.acquire().await.unwrap();
        items::delete_in(&mut conn, &item.id).await.unwrap();
        drop(conn);
        assert!(redirects::list_for_site(&posts.pool, &site)
            .await
            .unwrap()
            .is_empty());
    }
}
