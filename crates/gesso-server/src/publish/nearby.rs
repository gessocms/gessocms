//! The addresses around a single page: what its links and the menu lead to.
//! They are looked up as they are met, so that a page of a large site does not
//! wait for a list of everything else.

use super::site::Row;
use gesso_core::content::address::Source;
use gesso_core::content::is_address;
use gesso_db::addresses::{self, PageThere, There};
use gesso_db::DbError;
use sqlx::SqliteConnection;
use std::collections::{BTreeSet, HashMap, HashSet};

/// A page that goes live in the place of what is stored.
#[derive(Debug, Clone)]
struct Own {
    id: String,
    slug: String,
    title: String,
    aliases: Vec<Source>,
}

/// The addresses of a site, as far as somebody asked for them.
#[derive(Debug, Clone)]
pub(super) struct Nearby {
    site: String,
    /// Every draft counts as live.
    drafts: bool,
    own: Option<Own>,
    /// Where the page is that somebody looks at.
    here: Option<String>,
    /// Paths that are live too: of items that go live, and files.
    more: HashSet<String>,
    found: HashMap<String, There>,
}

impl Nearby {
    /// `own` is the page that goes live now, if it is one.
    pub(super) fn new(site: &str, drafts: bool, own: Option<&Row>) -> Self {
        Self {
            site: site.to_owned(),
            drafts,
            own: own.map(|own| Own {
                id: own.row.id.clone(),
                slug: own.row.slug.clone(),
                title: own.row.title.clone(),
                aliases: (own.uses.aliases.iter())
                    .filter_map(|alias| Source::parse(alias).ok())
                    .collect(),
            }),
            here: None,
            more: HashSet::new(),
            found: HashMap::new(),
        }
    }

    /// `path` is where the page is that somebody looks at.
    pub(super) fn from(mut self, path: Option<&str>) -> Self {
        self.here = path.map(str::to_owned);
        self
    }

    pub(super) fn here(&self) -> Option<&str> {
        self.here.as_deref()
    }

    pub(super) fn add(&mut self, paths: impl IntoIterator<Item = String>) {
        self.more.extend(paths);
    }

    /// Look up what is at `paths`, and where the redirects among them lead.
    pub(super) async fn look<'p>(
        &mut self,
        conn: &mut SqliteConnection,
        paths: impl IntoIterator<Item = &'p str>,
    ) -> Result<(), DbError> {
        let mut open: BTreeSet<String> = BTreeSet::new();
        for path in paths {
            open.insert(path.to_owned());
            // Written another way, or as the file of a page.
            if let Ok(source) = Source::parse(path) {
                open.extend(source.hides().map(str::to_owned));
                open.insert(source.text());
            }
        }
        loop {
            open.retain(|path| !self.found.contains_key(path));
            if open.is_empty() {
                return Ok(());
            }
            let asked: Vec<String> = std::mem::take(&mut open).into_iter().collect();
            let found = addresses::there(conn, &self.site, &asked).await?;
            let hops = found.values().filter_map(|there| there.redirect.as_ref());
            open.extend(hops.filter_map(|hop| hop.to.clone()));
            self.found.extend(found);
        }
    }

    /// The page that visitors find at `path`.
    fn page(&self, path: &str) -> Option<&str> {
        if let Some(own) = self.own.as_ref().filter(|own| own.slug == path) {
            return Some(&own.title);
        }
        let there = self.found.get(path)?;
        let page = match self.drafts {
            true => &there.draft_page,
            false => &there.live_page,
        };
        page.as_ref()
            .filter(|page| !self.is_own(&page.id))
            .map(|PageThere { title, .. }| title.as_str())
    }

    fn is_own(&self, id: &str) -> bool {
        self.own.as_ref().is_some_and(|own| own.id == id)
    }

    /// The title of the page at `path`, for the way back to it.
    pub(super) fn title(&self, path: &str) -> Option<String> {
        self.page(path).map(str::to_owned)
    }

    fn live(&self, path: &str) -> bool {
        self.page(path).is_some()
            || self.more.contains(path)
            || (self.found.get(path))
                .is_some_and(|there| there.live_item || (self.drafts && there.draft_item))
    }

    /// Whether an old address leads from here to something live.
    pub(super) fn forwards(&self, path: &str) -> bool {
        let Ok(source) = Source::parse(path) else {
            return false;
        };
        if source.hides().is_some_and(|path| self.live(path)) {
            return false;
        }
        if self
            .own
            .as_ref()
            .is_some_and(|own| own.aliases.contains(&source))
        {
            return true;
        }
        let Some(there) = self.found.get(&source.text()) else {
            return false;
        };
        let pages = match self.drafts {
            true => &there.draft_alias,
            false => &there.live_alias,
        };
        let to = there.redirect.as_ref().and_then(|hop| hop.to.as_deref());
        pages.iter().any(|id| !self.is_own(id)) || to.is_some_and(|to| self.live(to))
    }

    /// Where the page or item is now that was at `path` before.
    pub(super) fn led(&self, path: &str) -> Option<&str> {
        let source = Source::parse(path).ok()?;
        if source.hides().is_some_and(|path| self.live(path)) {
            return None;
        }
        let hop = self.found.get(&source.text())?.redirect.as_ref()?;
        hop.to.as_deref().filter(|to| self.live(to))
    }

    /// Whether something is here that visitors cannot open, so that the menu
    /// leaves it out. `/` always answers, with a list of the pages when there is
    /// no home page.
    pub(super) fn offline(&self, path: &str) -> bool {
        let Some(there) = self.found.get(path).filter(|_| !path.is_empty()) else {
            return false;
        };
        let known = (there.taken && is_address(path))
            || there.draft_item
            // So does an old address of something that is not public any more.
            || there.redirect.is_some();
        known && !self.live(path) && !self.forwards(path)
    }

    /// Whether visitors can open what is at `path`. `None` when nothing is.
    pub(super) fn opens(&self, path: &str) -> Option<bool> {
        let there = self.found.get(path);
        let live = path.is_empty()
            || self.here.as_deref() == Some(path)
            || self.page(path).is_some()
            || self.more.contains(path)
            || there.is_some_and(|there| there.live_item);
        let draft = there.is_some_and(|there| there.draft_item || there.draft_page.is_some());
        (live || draft).then_some(live)
    }
}

/// Whether visitors can open what is at each of these paths of the live site,
/// or an old address leads on from there. Without those where nothing is.
pub(crate) async fn lead_where<'p>(
    conn: &mut SqliteConnection,
    site: &str,
    paths: &BTreeSet<&'p str>,
) -> Result<Vec<(&'p str, bool)>, DbError> {
    let mut nearby = Nearby::new(site, false, None);
    nearby.look(conn, paths.iter().copied()).await?;
    let is_live = |path: &str| match nearby.forwards(path) {
        true => Some(true),
        false => nearby.opens(path),
    };
    let found = paths.iter().map(|path| (*path, is_live(path)));
    Ok(found
        .filter_map(|(path, live)| Some((path, live?)))
        .collect())
}
