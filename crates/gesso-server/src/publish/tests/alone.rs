//! A page that is put together on its own, against the same page of a whole
//! site.

use super::incremental::Env;
use crate::publish::draft::{as_row, linked_paths};
use crate::publish::nearby::Nearby;
use crate::publish::site::{Ask, Row, Shown, Site, Uses, What, Which};
use crate::publish::steps::page_file;
use crate::render::bound;
use gesso_core::content::Collection;
use gesso_core::reach::Reach;
use gesso_db::published::{self, PublishedItem, PublishedRow};
use gesso_db::{drafts, parts};
use gesso_render::page_path;
use sqlx::SqlitePool;
use std::collections::BTreeSet;
use std::sync::Arc;

/// The live site, or the site with every draft on it.
struct Around<'a> {
    env: &'a Env,
    rows: Vec<Arc<Row>>,
    templates: Vec<(String, Row)>,
    drafts: bool,
    /// An item that goes live, with the id of its collection.
    next: Option<(String, PublishedItem)>,
}

/// Every draft of a page, with the drafts of the shared parts on it.
async fn page_drafts(pool: &SqlitePool, site: &str) -> Vec<PublishedRow> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM pages WHERE site_id = ? AND page_kind = 'page' AND deleted_at IS NULL
         ORDER BY slug, id",
    )
    .bind(site)
    .fetch_all(pool)
    .await
    .unwrap();
    let mut rows = Vec::new();
    for id in ids {
        let page = gesso_db::pages::get(pool, &id).await.unwrap().unwrap();
        rows.push(as_row(&page).unwrap());
    }
    let mut conn = pool.acquire().await.unwrap();
    parts::place_in(&mut conn, site, rows.iter_mut(), parts::Version::Draft)
        .await
        .unwrap();
    rows
}

impl<'a> Around<'a> {
    async fn new(env: &'a Env, drafts: bool) -> Self {
        let (pool, site) = (&env.pool, env.f.site_id.as_str());
        let (rows, templates) = match drafts {
            true => (
                page_drafts(pool, site).await,
                drafts::template_rows(pool, site).await.unwrap(),
            ),
            false => (
                published::list_rows(pool, site).await.unwrap(),
                published::template_rows(pool, site).await.unwrap(),
            ),
        };
        let templates = templates.into_iter();
        Self {
            env,
            rows: (rows.into_iter())
                .map(|row| Arc::new(Row::new(row).unwrap()))
                .collect(),
            templates: templates
                .map(|(id, row)| (id, Row::new(row).unwrap()))
                .collect(),
            drafts,
            next: None,
        }
    }

    /// With the draft of one item in the place of what is live.
    async fn with(mut self, collection: &Collection, item: &str) -> Self {
        let mut conn = self.env.pool.acquire().await.unwrap();
        let all = &Reach::Everywhere;
        let found = bound::sample(&mut conn, all, collection, "", Some(item)).await;
        self.next = Some((collection.id.clone(), found.unwrap().unwrap().0));
        self
    }

    async fn load(&self, only: Option<&[&Uses]>, near: Option<Nearby>) -> Site {
        let pool = &self.env.pool;
        let found = crate::publish::resolve_site(pool, None).await.unwrap();
        let live = self.env.live();
        let ask = Ask {
            base_url: None,
            default_url: None,
            pretty: false,
            media_dir: Some(&self.env.media_dir),
            only,
            drafts: self.next.iter().cloned().collect(),
            stand_ins: false,
            all_drafts: self.drafts,
            out: Some(&live),
            near,
            part: None,
            instead: crate::publish::Instead::default(),
        };
        let rows: Vec<Row> = match ask.near {
            Some(_) => Vec::new(),
            None => (self.rows.iter())
                .map(|row| Row::new(row.row.clone()).unwrap())
                .collect(),
        };
        Site::load(pool, found, &rows, &self.templates, ask)
            .await
            .unwrap()
    }

    /// Page `number`, on its own. `None` when the item is not there.
    async fn alone(&self, what: Which, uses: &[&Uses], path: &str, number: u32) -> (Site, String) {
        let site = &self.env.f.site_id;
        let own = match &what {
            Which::Page(row) => Some(row.clone()),
            Which::Item(_) => None,
        };
        let near = Nearby::new(site, self.drafts, own.as_deref()).from(Some(path));
        let site = self.load(Some(uses), Some(near)).await;
        let path = path.to_owned();
        let shown = Shown { what, path, number };
        let (site, mut filled) = site.fill(vec![shown], Vec::new()).await.unwrap();
        let filled = filled.pop().flatten().expect("the item is there");
        let html = site.html(&filled.page).unwrap();
        (site, html)
    }

    /// How many pages were the same.
    async fn compare(&self, step: &str) -> usize {
        let whole = self.load(None, None).await;
        let resolvers = whole.resolvers();
        let mut pages = Vec::new();
        for row in &self.rows {
            let uses = vec![row.uses.clone()];
            let which = Which::Page(row.clone());
            pages.push((What::Page(row), which, row.row.slug.clone(), uses));
        }
        for (shape, collection) in whole.schema.iter().flat_map(|shape| {
            let all = whole.render.collections.iter();
            all.filter(|c| c.slug == shape.collection.slug)
                .map(move |c| (shape, c))
        }) {
            let own = Uses {
                collections: vec![collection.slug.clone()],
                ..Uses::default()
            };
            let designs = self.templates.iter();
            let designs =
                { designs.filter(|(id, _)| id.split('/').next() == Some(&*shape.collection.id)) };
            let uses: Vec<Uses> = (designs.map(|(_, row)| row.uses.clone()))
                .chain([own])
                .collect();
            for item in &collection.items {
                let Some(path) = shape.collection.path_of(&item.slug) else {
                    continue;
                };
                let what = What::Item(whole.find(&item.id).unwrap());
                pages.push((what, Which::Item(item.id.clone()), path, uses.clone()));
            }
        }
        let mut same = 0;
        for (what, which, path, uses) in &pages {
            let uses: Vec<&Uses> = uses.iter().collect();
            let mut number = 1;
            loop {
                let filled = whole.page(what, path, number, resolvers.at(path));
                let mut filled = filled.unwrap();
                whole.lead(&mut filled, path);
                let html = whole.html(&filled.page).unwrap();
                let (site, alone) = self.alone(which.clone(), &uses, path, number).await;
                let at = page_path(path, number);
                let next = self.next.is_some();
                assert_eq!(
                    alone, html,
                    "{step}: /{at}, drafts: {}, next: {next}",
                    self.drafts
                );
                if !self.drafts && self.next.is_none() {
                    let file = self.env.live().join(page_file(&at));
                    let built = std::fs::read_to_string(&file).unwrap();
                    assert!(built == html, "{step}: /{at} is not what was built");
                }
                if number == 1 {
                    self.links(step, site, &whole, &html, path).await;
                }
                same += 1;
                if number >= filled.pages {
                    break;
                }
                number += 1;
            }
        }
        same
    }

    /// What is behind the links of a page.
    async fn links(&self, step: &str, site: Site, whole: &Site, html: &str, at: &str) {
        let base = &site.render.base_url;
        let mut paths: BTreeSet<String> = linked_paths(html, base, Some(at));
        paths.extend(["nowhere", "old", "page-0"].map(str::to_owned));
        let mut near = site.near.clone().unwrap();
        let mut conn = self.env.pool.acquire().await.unwrap();
        let asked = paths.iter().map(String::as_str);
        near.look(&mut conn, asked).await.unwrap();
        for path in &paths {
            let forwards = gesso_core::content::address::Source::parse(path)
                .is_ok_and(|source| whole.redirects.contains_key(&source));
            let why = format!("{step}, drafts: {}: {path}", self.drafts);
            assert_eq!(near.forwards(path), forwards, "{why}");
        }
        let next = self.next.as_ref().map(|(_, item)| &item.slug);
        let of = format!("{step}, drafts: {}, next: {next:?}", self.drafts);
        assert_eq!(site.menu_drafts, whole.menu_drafts, "{of} {near:#?}");
    }
}

/// Every page of the site that `env` has just built: with what is live, with
/// one draft that goes live, and with all of the drafts.
pub(super) async fn check(env: &Env, collection: &Collection, item: &str, step: &str) -> usize {
    let live = Around::new(env, false).await;
    let next = Around::new(env, false).await.with(collection, item).await;
    let drafts = Around::new(env, true).await;
    let mut same = 0;
    for around in [live, next, drafts] {
        same += around.compare(step).await;
    }
    same
}
