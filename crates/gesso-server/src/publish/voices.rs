//! What a site has once for each of its languages: the menu, the header and the
//! footer around the pages, the words of forms, and what lists and references
//! show. The main language has its own in [`super::site::Site`]; everything here
//! is empty on a site with one language.

use super::media::MediaFiles;
use crate::appearance::{Appearance, Same};
use crate::forms;
use crate::render::MediaSource;
use gesso_core::languages::{folder, is_rtl, Languages};
use gesso_db::parts::Version;
use gesso_db::translations::{self, Place, Tied, Twins};
use gesso_db::DbError;
use gesso_render::{
    Alternate, FeedLink, FileAsset, ImageAsset, RenderSite, Resolver, SiteLanguage, Tongue,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// One language besides the main one.
pub(crate) struct Voice {
    pub lang: String,
    pub folder: String,
    pub globals: (Vec<Value>, Vec<Value>),
    /// The fields of the forms, by id.
    pub forms: HashMap<String, String>,
    /// Without pages and items.
    pub render: RenderSite,
    /// Hash of what every page in it shares.
    pub shared: String,
    /// Where the pages of the main language are in this one.
    pub same: Same,
}

/// What pages can show of a group that is the same in several languages. While this
/// is as it was, no page leads to another one of them than before.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Tie {
    /// Language and id of each, also of drafts.
    pub ids: Vec<(String, String)>,
    /// Language and path of those with a page that visitors can open.
    pub places: Vec<(String, String)>,
    /// Where the original is, when visitors cannot open it yet.
    pub waits: Option<String>,
}

#[derive(Default)]
pub(crate) struct Voices {
    languages: Languages,
    /// Every page, item, shared part and design with a group, group by group.
    tied: Vec<Tied>,
    twins: HashMap<String, Arc<HashMap<String, String>>>,
    pub all: Vec<Voice>,
    /// What visitors can open, by group.
    places: Vec<Place>,
    /// Where the originals are that visitors cannot open yet, by group.
    waiting: HashMap<String, String>,
    /// Places in `places` of a group, by the id of each in it.
    groups: HashMap<String, (usize, usize)>,
    /// Set while only some groups are here.
    partly: Option<Partly>,
}

#[cfg(test)]
thread_local! {
    /// Tests compare pages that ask for some groups with those that have all.
    pub(crate) static KNOWS_ALL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// For a single page the groups are read that it asks about, see
/// [`Voices::learn`]. A site can have thousands.
struct Partly {
    site: String,
    drafts: bool,
    ids: BTreeSet<String>,
    paths: BTreeSet<String>,
}

impl Voices {
    /// `only` is the path of a single page, whose language is enough.
    pub(crate) async fn load(
        conn: &mut SqliteConnection,
        site: &gesso_core::content::Site,
        appearance: &Appearance,
        version: Version,
        only: Option<&str>,
    ) -> Result<Self, DbError> {
        let languages = Languages::of(&site.settings);
        if !languages.several() {
            return Ok(Self::default());
        }
        let mut voices = Self::near(conn, site, appearance, version, only).await?;
        voices.learn_all(conn).await?;
        Ok(voices)
    }

    /// The same for a single page, without any group so far.
    pub(crate) async fn near(
        conn: &mut SqliteConnection,
        site: &gesso_core::content::Site,
        appearance: &Appearance,
        version: Version,
        only: Option<&str>,
    ) -> Result<Self, DbError> {
        let languages = Languages::of(&site.settings);
        if !languages.several() {
            return Ok(Self::default());
        }
        let mut all = Vec::new();
        for lang in languages.more() {
            if only.is_some_and(|path| languages.at(path) != lang) {
                continue;
            }
            all.push(Voice {
                lang: lang.clone(),
                folder: folder(lang),
                globals: appearance.globals_in(conn, &site.id, lang, version).await?,
                forms: HashMap::new(),
                render: RenderSite::default(),
                shared: String::new(),
                same: Same::default(),
            });
        }
        let near = Self {
            all,
            languages,
            partly: Some(Partly {
                site: site.id.clone(),
                drafts: version == Version::Draft,
                ids: BTreeSet::new(),
                paths: BTreeSet::new(),
            }),
            ..Self::default()
        };
        #[cfg(test)]
        if KNOWS_ALL.get() {
            let mut whole = near;
            whole.learn_all(conn).await?;
            return Ok(whole);
        }
        Ok(near)
    }

    /// Read all groups that are not here yet.
    pub(crate) async fn learn_all(&mut self, conn: &mut SqliteConnection) -> Result<(), DbError> {
        let Some(Partly { site, drafts, .. }) = self.partly.take() else {
            return Ok(());
        };
        let (twins, tied) = Twins::load_in(conn, &site).await?.into_parts();
        let twins = twins.into_iter().map(|(lang, all)| (lang, Arc::new(all)));
        self.twins = twins.collect();
        self.tied = tied;
        self.places = translations::places_in(conn, &site, drafts, None).await?;
        self.waiting = match drafts {
            true => HashMap::new(),
            false => translations::waiting_in(conn, &site, self.languages.main(), None).await?,
        };
        self.sort_out();
        Ok(())
    }

    /// Read the groups of these pages and items, and those that have or had one of
    /// their pages at `paths`. What is asked about somewhere else has to be learned
    /// before, or it looks as if nobody had translated it. Nothing is read twice.
    pub(crate) async fn learn(
        &mut self,
        conn: &mut SqliteConnection,
        paths: impl IntoIterator<Item = String>,
        ids: impl IntoIterator<Item = &str>,
    ) -> Result<(), DbError> {
        let Some(partly) = &mut self.partly else {
            return Ok(());
        };
        let mut paths: BTreeSet<String> = paths.into_iter().collect();
        paths.retain(|path| partly.paths.insert(path.clone()));
        let mut ids: BTreeSet<&str> = ids.into_iter().collect();
        ids.retain(|id| partly.ids.insert((*id).to_owned()));
        if paths.is_empty() && ids.is_empty() {
            return Ok(());
        }
        let (site, drafts) = (&*partly.site, partly.drafts);
        let twins = Twins::some_in(conn, site, &ids).await?.into_maps();
        for (lang, same) in twins {
            Arc::make_mut(self.twins.entry(lang).or_default()).extend(same);
        }
        let ids: Vec<&str> = ids.into_iter().collect();
        let mut found = translations::places_at_in(conn, site, drafts, &paths, &ids).await?;
        found.retain(|place| !self.groups.contains_key(&place.id));
        if found.is_empty() {
            return Ok(());
        }
        if !drafts {
            let groups: BTreeSet<&str> = found.iter().map(|place| &*place.group_id).collect();
            let main = self.languages.main();
            let waiting = translations::waiting_in(conn, site, main, Some(&groups)).await?;
            self.waiting.extend(waiting);
        }
        self.places.extend(found);
        // As they come from the database.
        self.places
            .sort_by(|a, b| (&a.group_id, &a.lang).cmp(&(&b.group_id, &b.lang)));
        self.sort_out();
        Ok(())
    }

    /// Find the way around in `places` again.
    fn sort_out(&mut self) {
        self.groups.clear();
        let mut at = 0;
        for group in self.places.chunk_by(|a, b| a.group_id == b.group_id) {
            let to = at + group.len();
            let ids = group.iter().map(|place| (place.id.clone(), (at, to)));
            self.groups.extend(ids);
            at = to;
        }
        for voice in &mut self.all {
            voice.same = Same::of(&self.languages, &voice.lang, &self.places, &self.waiting);
        }
    }

    pub(crate) fn several(&self) -> bool {
        self.languages.several()
    }

    /// What there is to say of every group, as text by its id.
    pub(crate) fn ties(&self) -> BTreeMap<String, String> {
        let mut places: HashMap<&str, Vec<&Place>> = HashMap::new();
        for place in &self.places {
            places.entry(&place.group_id).or_default().push(place);
        }
        let groups = self.tied.chunk_by(|a, b| a.0 == b.0);
        let ties = groups.filter_map(|group| {
            let id = &group.first()?.0;
            let own = places.get(id.as_str()).into_iter().flatten();
            let tie = Tie {
                ids: (group.iter())
                    .map(|(_, lang, id)| (lang.clone(), id.clone()))
                    .collect(),
                places: own
                    .map(|place| (place.lang.clone(), place.path.clone()))
                    .collect(),
                waits: self.waiting.get(id).cloned(),
            };
            // Plain data, which can always be written.
            Some((id.clone(), serde_json::to_string(&tie).unwrap_or_default()))
        });
        ties.collect()
    }

    /// Where the pages of a group send links on to: the folder of the language of the
    /// page, the address that the link says, and the one it leads to. See [`Same::of`].
    pub(crate) fn leads(&self, tie: &Tie) -> BTreeSet<(String, String, String)> {
        let main = tie.places.iter();
        let mut main = main.filter(|(lang, _)| lang == self.languages.main());
        let from = main.next().map(|(_, path)| path).or(tie.waits.as_ref());
        let each = from.into_iter().flat_map(|from| {
            let there = tie.places.iter().filter_map(move |(lang, path)| {
                let folder = self.languages.folder(lang)?;
                Some((folder, from.clone(), path.clone()))
            });
            there.collect::<Vec<_>>()
        });
        each.collect()
    }

    /// The folder of `lang`, empty for the main language.
    pub(crate) fn folder_of(&self, lang: &str) -> String {
        self.languages.folder(lang).unwrap_or_default()
    }

    /// The groups of these ids: language and id of each in them.
    pub(crate) fn groups_of(&self, ids: &BTreeSet<String>) -> Vec<&[Tied]> {
        let groups = self.tied.chunk_by(|a, b| a.0 == b.0);
        let own = |group: &&[Tied]| group.iter().any(|(_, _, id)| ids.contains(id));
        groups.filter(own).collect()
    }

    /// Id of the same page or item in the main language, or this one.
    pub(crate) fn main_id<'i>(&'i self, id: &'i str) -> &'i str {
        let twins = self.twins.get(self.languages.main());
        twins.and_then(|all| all.get(id)).map_or(id, String::as_str)
    }

    /// The language of a page at `path`. `None` for
    /// the main one.
    pub(crate) fn at(&self, path: &str) -> Option<&Voice> {
        let first = path.split('/').next()?;
        self.all.iter().find(|voice| voice.folder == first)
    }

    /// The language of an item with this slug, as [`Self::at`].
    pub(crate) fn of_item(&self, slug: &str) -> Option<&Voice> {
        self.at(gesso_core::languages::split(slug).0?)
    }

    pub(crate) fn render<'s>(&'s self, path: &str, main: &'s RenderSite) -> &'s RenderSite {
        self.at(path).map_or(main, |voice| &voice.render)
    }

    /// The same items for every language.
    pub(crate) fn tongue(&self, folder: &str) -> Option<Tongue> {
        if !self.several() {
            return None;
        }
        let lang = self.languages.at(folder);
        Some(Tongue {
            lang: lang.to_owned(),
            folder: folder.to_owned(),
            twins: self.twins.get(lang).cloned().unwrap_or_default(),
        })
    }

    /// Where this page or item is in every language that has it. `own` is where
    /// the one that somebody looks at would be.
    pub(crate) fn alternates(&self, id: &str, own: &str) -> Vec<Alternate> {
        let Some(&(from, to)) = self.groups.get(id) else {
            return Vec::new();
        };
        let group = &self.places[from..to];
        let spelled = self.languages.all().filter_map(|lang| {
            let place = group.iter().find(|place| place.lang == lang)?;
            let slug = if place.id == id { own } else { &place.path };
            Some(Alternate {
                lang: lang.to_owned(),
                slug: slug.to_owned(),
            })
        });
        spelled.collect()
    }

    /// What `home` says of the front pages of the folders decides which ones a
    /// switch can always lead to.
    pub(crate) fn listed(&self, home: &dyn Fn(&str) -> bool) -> Vec<SiteLanguage> {
        if !self.several() {
            return Vec::new();
        }
        let each = self.languages.all().map(|lang| {
            let folder = self.languages.folder(lang).unwrap_or_default();
            SiteLanguage {
                lang: lang.to_owned(),
                name: self.languages.name(lang),
                home: folder.is_empty() || home(&folder),
                folder,
            }
        });
        each.collect()
    }

    /// Paths of the menus in these languages.
    pub(crate) fn lead_to(&self, appearance: &Appearance) -> BTreeSet<String> {
        let own = appearance.others_lead_to().map(str::to_owned);
        let own = own.filter(|path| self.at(path).is_some() || !self.all.is_empty());
        own.chain(self.all.iter().map(|voice| voice.folder.clone()))
            .collect()
    }

    /// Finish each language, now that the main one is there. `offline` and `led`
    /// are addresses of the menus: what visitors cannot open, and where they are
    /// sent on to.
    pub(crate) fn dress(
        &mut self,
        main: &RenderSite,
        appearance: &Appearance,
        (offline, led): (&HashSet<String>, &HashMap<String, String>),
        feeds: &dyn Fn(&str) -> Vec<FeedLink>,
    ) {
        let turned = is_rtl(self.languages.main());
        for voice in &mut self.all {
            let same = &voice.same;
            let mut render = main.emptied();
            let shown = appearance.follow(led, |path| same.find(path).is_some());
            render.shell = shown.shell_in(&voice.lang, same, offline);
            let logo = render.shell.header.as_mut().map(|header| &mut header.logo);
            let found = main.shell.header.as_ref().and_then(|h| h.logo.as_ref());
            if let Some(logo) = logo {
                *logo = found.cloned();
            }
            render.lang.clone_from(&voice.lang);
            render.folder.clone_from(&voice.folder);
            render.mirrored = is_rtl(&voice.lang) != turned;
            render.feeds = feeds(&voice.folder);
            let search = &mut render.head.search;
            *search = search.take().and(crate::site::search_src(&voice.folder));
            voice.render = render;
        }
    }

    /// The words of these forms in each language.
    pub(crate) async fn read_forms(
        &mut self,
        pool: &sqlx::SqlitePool,
        site: &str,
        ids: &BTreeSet<String>,
    ) -> Result<(), DbError> {
        for voice in &mut self.all {
            voice.forms =
                forms::embedded(pool, site, (&voice.lang, &voice.folder), ids.clone()).await?;
        }
        Ok(())
    }
}

/// The library, with the forms in the language of a page.
pub(crate) struct In<'a> {
    pub files: &'a MediaFiles,
    pub voice: Option<&'a Voice>,
}

impl MediaSource for In<'_> {
    fn resolve(&self, src: &str) -> Option<ImageAsset> {
        self.files.resolve(src)
    }

    fn file(&self, id: &str) -> Option<FileAsset> {
        self.files.file(id)
    }

    fn deleted(&self, src: &str) -> bool {
        self.files.deleted(src)
    }

    fn form(&self, id: &str) -> Option<String> {
        match self.voice {
            Some(voice) => voice.forms.get(id).cloned(),
            None => self.files.form(id),
        }
    }
}

/// One way to look items up for each language.
pub(crate) struct Resolvers<'a> {
    pub main: Resolver<'a>,
    more: Vec<(&'a str, Resolver<'a>)>,
}

impl<'a> Resolvers<'a> {
    pub(crate) fn new(main: Resolver<'a>, voices: &'a Voices) -> Self {
        let speaking = |folder: &str| {
            let tongue = voices.tongue(folder);
            tongue.map(|tongue| main.speaking(tongue))
        };
        let more = voices.all.iter();
        let more: Vec<_> = more
            .filter_map(|voice| Some((voice.folder.as_str(), speaking(&voice.folder)?)))
            .collect();
        Self {
            more,
            main: speaking("").unwrap_or(main),
        }
    }

    /// For the page at `path`.
    pub(crate) fn at(&self, path: &str) -> &Resolver<'a> {
        let first = path.split('/').next().unwrap_or_default();
        let own = self.more.iter().find(|(folder, _)| *folder == first);
        own.map_or(&self.main, |(_, resolver)| resolver)
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = &Resolver<'a>> {
        std::iter::once(&self.main).chain(self.more.iter().map(|(_, resolver)| resolver))
    }
}
