//! What is still open on a site that visitors see. Home says it until it is
//! done: nothing of it is changed on the pages by itself.

use super::{publisher, trade};
use crate::appearance;
use crate::auth::AuthUser;
use crate::http::wire::Res;
use crate::http::AppState;
use crate::publish::{self, page_path};
use crate::render;
use crate::samples::{self, Left};
use axum::extract::{Path, State};
use axum::{Extension, Json};
use gesso_core::content::Target;
use gesso_core::sections::Fact;
use gesso_db::targets::Doc;
use gesso_db::DbError;
use serde::Serialize;
use sqlx::SqliteConnection;

/// Home names a few. The next ones follow when these are done.
const DRAFTS: i64 = 10;
const PAGES: i64 = 100;
const LINKS: usize = 5;
/// Pages that are searched for words of the starter.
const READ: i64 = 20;

#[derive(Serialize)]
struct Named {
    id: String,
    title: String,
    /// `None` for a shared part.
    slug: Option<String>,
    /// What its language is called, on a site with several.
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,
}

impl Named {
    fn new(id: String, title: String, slug: Option<String>) -> Self {
        Self {
            id,
            title,
            slug,
            language: None,
        }
    }
}

/// Something visitors can press that leads to a page they cannot open.
#[derive(Serialize)]
struct Waiting {
    /// The page that is not online.
    page: Named,
    /// Where the link is.
    on: Named,
    /// What the button or link says. Empty when nobody can tell.
    says: String,
    /// The page still has prices of the example.
    prices: bool,
}

/// A page of the menu that is not online. Visitors do not see its entry.
#[derive(Serialize)]
struct Unseen {
    page: Named,
    prices: bool,
}

#[derive(Serialize)]
struct Ours {
    page: Named,
    /// Numbers, hours, addresses and prices that somebody made up. Words can be
    /// right as they are, and these cannot.
    facts: Vec<Left>,
    texts: usize,
    pictures: usize,
}

#[derive(Serialize)]
pub(super) struct Reminders {
    links: Vec<Waiting>,
    /// Without those that `links` names.
    menu: Vec<Unseen>,
    /// Words and pictures of the starter that visitors read.
    ours: Vec<Ours>,
    /// The same above and below every page.
    around: Vec<Left>,
    /// Lists that visitors do not find, because the menu does not lead there.
    lists: Vec<Named>,
    /// What visitors find an empty list of, although there is something.
    empty: Vec<Empty>,
    /// Nobody has said in which language the site is, so it says English.
    #[serde(rename = "noLanguage")]
    no_language: bool,
}

/// Entries that a page lists, all of them still drafts.
#[derive(Serialize, sqlx::FromRow)]
struct Empty {
    /// Of the content type.
    id: String,
    name: String,
    count: i64,
}

/// Content types of which a page online has a list, and nothing is online.
async fn empty(conn: &mut SqliteConnection, site: &str) -> Res<Vec<Empty>> {
    let home = gesso_db::locations::site_in(conn, site).await?;
    let home = home.map(|(id, _)| id).unwrap_or_default();
    let rows = sqlx::query_as(
        r#"SELECT c.id, c.name,
                (SELECT count(*) FROM items i
                 WHERE i.collection_id = c.id AND i.deleted_at IS NULL) AS count
         FROM collections c
         WHERE c.site_id = ?1
           AND EXISTS (SELECT 1 FROM items i
                       WHERE i.collection_id = c.id AND i.deleted_at IS NULL)
           AND NOT EXISTS (SELECT 1 FROM items i
                           WHERE i.collection_id = c.id AND i.deleted_at IS NULL
                             AND i.published_at IS NOT NULL)
           AND EXISTS (
             SELECT 1 FROM pages p
             WHERE p.site_id = ?1 AND p.published_at IS NOT NULL AND p.deleted_at IS NULL
               AND p.page_kind IN ('page', 'part')
               AND ((c.id = ?2 AND instr(p.published_seo_json, '"gesso-locations/finder"') > 0)
                    OR EXISTS (
                        SELECT 1 FROM json_tree(p.published_tree_json) t
                        WHERE t.key = 'kind' AND t.atom = 'collection-list'
                          AND json_extract(p.published_tree_json, t.path || '.binding.collection')
                              = c.slug)))
         ORDER BY c.position, c.id LIMIT 5"#,
    )
    .bind(site)
    .bind(home)
    .fetch_all(&mut *conn)
    .await
    .map_err(DbError::from)?;
    Ok(rows)
}

const fn is_fact(what: Fact) -> bool {
    what.is_one() || matches!(what, Fact::Price | Fact::Link)
}

async fn links(conn: &mut SqliteConnection, site: &str) -> Res<Vec<Waiting>> {
    // The address in quotes is only a first look. The tree is read below.
    let near: Vec<(String, String, String, String)> = sqlx::query_as(
        "WITH d AS (SELECT id, title, slug FROM pages
                    WHERE site_id = ?1 AND page_kind = 'page' AND slug <> ''
                      AND published_at IS NULL AND deleted_at IS NULL
                      AND NOT EXISTS (SELECT 1 FROM redirects r
                                      WHERE r.site_id = ?1 AND r.source = pages.slug)
                    ORDER BY updated_at DESC, id LIMIT ?2),
              p AS (SELECT id, slug, page_kind, published_tree_json AS tree, published_seo_json AS seo
                    FROM pages WHERE site_id = ?1 AND page_kind IN ('page', 'part')
                      AND published_at IS NOT NULL AND deleted_at IS NULL
                    ORDER BY page_kind DESC, slug <> '', published_at DESC, id LIMIT ?3)
         SELECT d.id, d.title, d.slug, p.id FROM d JOIN p
           ON instr(p.tree, '\"/' || d.slug) > 0 OR instr(p.seo, '\"/' || d.slug) > 0
         LIMIT 50",
    )
    .bind(site)
    .bind(DRAFTS)
    .bind(PAGES)
    .fetch_all(&mut *conn)
    .await
    .map_err(DbError::from)?;
    let mut out: Vec<Waiting> = Vec::new();
    for (id, title, slug, on) in near {
        // One link to each page is enough to act on.
        if out.len() == LINKS || out.iter().any(|done| done.page.id == id) {
            continue;
        }
        let Some(live) = gesso_db::published::page_in(conn, &on).await? else {
            continue;
        };
        let tree = render::tree_with_props(&live);
        let named = render::link_names(&tree).into_iter();
        let Some((_, says)) =
            (named.into_iter()).find(|(href, _)| page_path(href).as_deref() == Some(slug.as_str()))
        else {
            continue;
        };
        let part = gesso_core::content::is_part_slug(&live.slug);
        out.push(Waiting {
            page: Named::new(id, title, Some(slug)),
            on: Named::new(on, live.title, (!part).then_some(live.slug)),
            says,
            prices: false,
        });
    }
    Ok(out)
}

async fn menu(conn: &mut SqliteConnection, site: &str, links: &[Waiting]) -> Res<Vec<Unseen>> {
    let mut out = Vec::new();
    for slug in appearance::addresses(conn, site).await? {
        // "Put your site online" stays until the home page is.
        if slug.is_empty() {
            continue;
        }
        let found: Option<(String, String)> = sqlx::query_as(
            "SELECT id, title FROM pages WHERE site_id = ?1 AND slug = ?2 AND page_kind = 'page'
               AND published_at IS NULL AND deleted_at IS NULL
               AND EXISTS (SELECT 1 FROM pages o WHERE o.site_id = ?1 AND o.page_kind = 'page'
                             AND o.published_at IS NOT NULL AND o.deleted_at IS NULL)",
        )
        .bind(site)
        .bind(&slug)
        .fetch_optional(&mut *conn)
        .await
        .map_err(DbError::from)?;
        let Some((id, title)) = found else { continue };
        let named = links.iter().map(|link| &link.page.id);
        let twice = (out.iter()).map(|one: &Unseen| &one.page.id);
        if out.len() < LINKS && !named.chain(twice).any(|there| *there == id) {
            out.push(Unseen {
                page: Named::new(id, title, Some(slug)),
                prices: false,
            });
        }
    }
    Ok(out)
}

/// The pages that list something visitors can read, and that no entry of the
/// menu leads to.
async fn lists(conn: &mut SqliteConnection, site: &str) -> Res<Vec<Named>> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT p.id, coalesce(p.published_title, p.title), p.slug FROM collections c
         JOIN pages p ON p.site_id = c.site_id AND p.slug = c.route AND p.page_kind = 'page'
         WHERE c.site_id = ? AND c.route <> ''
           AND p.published_at IS NOT NULL AND p.deleted_at IS NULL
           AND EXISTS (SELECT 1 FROM items i WHERE i.collection_id = c.id
                       AND i.published_at IS NOT NULL AND i.deleted_at IS NULL)
         ORDER BY c.position, c.id LIMIT 20",
    )
    .bind(site)
    .fetch_all(&mut *conn)
    .await
    .map_err(DbError::from)?;
    let mut out = Vec::new();
    for (id, title, slug) in rows {
        if appearance::in_menu(conn, site, &slug).await? == Some(false) {
            out.push(Named::new(id, title, Some(slug)));
        }
    }
    Ok(out)
}

pub(super) async fn look(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Reminders>> {
    publisher(&user, &site)?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let trade = trade(&mut tx, &site).await?;
    let mut links = links(&mut tx, &site).await?;
    let mut menu = menu(&mut tx, &site, &links).await?;
    let waiting = links.iter_mut().map(|one| (&one.page.id, &mut one.prices));
    for (id, prices) in waiting.chain(menu.iter_mut().map(|one| (&one.page.id, &mut one.prices))) {
        if let Some(Doc::Page(page)) = Doc::get_in(&mut tx, &Target::page(id)).await? {
            let left = samples::in_page(&page, trade);
            *prices = left.iter().any(|one| one.sample.what == Fact::Price);
        }
    }
    let (mut ours, mut around) = (Vec::new(), Vec::new());
    if trade.has_example() {
        let ids: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM pages WHERE site_id = ? AND page_kind IN ('page', 'part')
               AND published_at IS NOT NULL AND deleted_at IS NULL
             ORDER BY slug <> '', page_kind, id LIMIT ?",
        )
        .bind(&site)
        .bind(READ)
        .fetch_all(&mut *tx)
        .await
        .map_err(DbError::from)?;
        for id in ids {
            let Some(draft) = Doc::get_in(&mut tx, &Target::page(&id)).await? else {
                continue;
            };
            let Some(Doc::Page(live)) = draft.live_in(&mut tx).await? else {
                continue;
            };
            let left = samples::in_page(&live, trade).into_iter();
            let (facts, mut words): (Vec<_>, Vec<_>) =
                left.partition(|one| is_fact(one.sample.what));
            // Only the words for the chosen trade are suggestions of ours.
            words.retain(|_| trade.is_chosen());
            let pictures = words.iter().filter(|one| one.sample.what == Fact::Picture);
            let pictures = pictures.count();
            if !facts.is_empty() || !words.is_empty() {
                let part = gesso_core::content::is_part_slug(&live.slug);
                ours.push(Ours {
                    facts,
                    texts: words.len() - pictures,
                    pictures,
                    page: Named::new(id, live.title.clone(), (!part).then(|| live.slug.clone())),
                });
            }
        }
        let words = trade.is_chosen() && !ours.is_empty();
        around = samples::on_every_page(&mut tx, &site, trade).await?;
        around.retain(|left| left.page_id.is_none() && (words || is_fact(left.sample.what)));
    }
    let mut lists = lists(&mut tx, &site).await?;
    let mut named: Vec<&mut Named> = lists.iter_mut().collect();
    named.extend((links.iter_mut()).flat_map(|one| [&mut one.page, &mut one.on]));
    named.extend(menu.iter_mut().map(|one| &mut one.page));
    named.extend(ours.iter_mut().map(|one| &mut one.page));
    let ids = named.iter().map(|one| &*one.id);
    let languages = gesso_db::translations::names_of(&mut tx, &site, ids).await?;
    for one in named {
        one.language = languages.get(&one.id).cloned();
    }
    let empty = empty(&mut tx, &site).await?;
    let row = gesso_db::sites::get_in(&mut tx, &site).await?;
    let no_language = row.is_some_and(|row| !row.settings.contains_key(publish::LANG_KEY));
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(Reminders {
        links,
        menu,
        ours,
        around,
        lists,
        empty,
        no_language,
    }))
}
