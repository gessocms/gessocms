//! What the search boxes of a site look in, kept in step with its pages.
//!
//! `gesso_render::lookup` says what the files are. The words of all pages would
//! be the largest thing in memory, so a build holds those of one room at a time:
//! what it renders waits in a [`Texts`], and the pages that did not change are
//! read back from the files of the last publish. The cache keeps only a hash of
//! the words of a page. Words that are neither here nor there, because a build
//! was cut off or somebody changed a file, are worked out from the page again.

use super::build::{Cache, Other};
use super::site::hash;
use super::steps::{Build, Fresh, Now};
use super::texts::Texts;
use super::{parallel, PublishError};
use gesso_render::{lookup_list, room, room_of, rooms, Before, Html, PageMeta, Room, LOOKUP_FILE};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

/// The rooms of the last publish, by the folder of the language.
pub(super) type Rooms = BTreeMap<String, Vec<Kept>>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Kept {
    /// Hash of everything its files are made of.
    key: String,
    /// Address of each page, and the hash of its words.
    pub pages: Vec<(String, String)>,
    pub files: Room,
}

/// The words of the pages that this build rendered.
pub(super) struct Said {
    texts: Mutex<Texts>,
    pages: Mutex<HashMap<String, Html>>,
}

fn hold<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

impl Said {
    pub(super) fn new(root: &Path) -> Self {
        Self {
            texts: Mutex::new(Texts::new(Some(root))),
            pages: Mutex::default(),
        }
    }

    pub(super) fn keep(&self, path: &str, words: String) -> Result<(), PublishError> {
        let words = hold(&self.texts).keep(words.into())?;
        hold(&self.pages).insert(path.to_owned(), words);
        Ok(())
    }

    fn of(&self, path: &str) -> Option<String> {
        let words = hold(&self.pages).get(path).cloned();
        words.map(|words| words.get().into_owned())
    }
}

/// A room as it has to be.
struct Plan {
    key: String,
    paths: Vec<String>,
}

/// Name and hash of a file.
pub(super) type Named = (String, String);

/// A room that was made again: its number, what is kept of it, and its files.
pub(super) type Changed = (usize, Kept, Vec<Other>);

impl Build<'_> {
    /// The rooms of every language. Empty when no page has a search box.
    fn plans(&self, cache: &Cache) -> Vec<(String, Vec<Plan>)> {
        let site = &self.site.render;
        if !site.lookup {
            return Vec::new();
        }
        let folders = site.languages.iter().map(|own| own.folder.clone());
        let mut folders: BTreeMap<String, Vec<&PageMeta>> =
            folders.map(|folder| (folder, Vec::new())).collect();
        if folders.is_empty() {
            folders.insert(String::new(), Vec::new());
        }
        for page in self.in_order(cache).map(|page| &page.meta) {
            let folder = site.language_at(&page.slug);
            let folder = folder.map_or("", |own| &*own.folder);
            if page.said.is_some() {
                if let Some(pages) = folders.get_mut(folder) {
                    pages.push(page);
                }
            }
        }
        let plans = folders.into_iter().map(|(folder, pages)| {
            let many = rooms(pages.len());
            let mut all: Vec<Vec<&PageMeta>> = vec![Vec::new(); many];
            for page in pages {
                all[room_of(&page.slug, many)].push(page);
            }
            let all = all.into_iter().map(|pages| Plan {
                key: key_of(&pages),
                paths: pages.iter().map(|page| page.slug.clone()).collect(),
            });
            (folder, all.collect())
        });
        plans.collect()
    }

    /// The files in the folder, when they are what this site needs.
    pub(super) fn lookup_as_it_is(&self, cache: &Cache) -> Option<Vec<Named>> {
        let plans = self.plans(cache);
        if plans.len() != cache.lookup.len() {
            return None;
        }
        let mut named = Vec::new();
        for (folder, plans) in &plans {
            let kept = cache.lookup.get(folder)?;
            if kept.len() != plans.len() {
                return None;
            }
            for (plan, kept) in plans.iter().zip(kept) {
                if plan.key != kept.key {
                    return None;
                }
                named.extend(known(cache, kept.files.files())?);
            }
            named.extend(known(cache, std::iter::once(list_of(folder)))?);
        }
        Some(named)
    }

    /// Write what differs from the last publish, and name every file.
    pub(super) fn write_lookup(
        &self,
        now: &mut Now,
    ) -> Result<(Vec<Fresh>, Vec<Named>), PublishError> {
        let mut fresh = Vec::new();
        let mut named = Vec::new();
        let mut before = std::mem::take(&mut now.cache.lookup);
        let plans = self.plans(&now.cache);
        let sources = self.sources.iter().enumerate();
        let sources: HashMap<&str, usize> = match plans.is_empty() {
            true => HashMap::new(),
            false => sources.map(|(at, own)| (&*own.path, at)).collect(),
        };
        for (folder, plans) in plans {
            let old = before.remove(&folder).unwrap_or_default();
            let mut old = Some(old).filter(|old| old.len() == plans.len());
            let mut all = Vec::with_capacity(plans.len());
            for (nth, plan) in plans.into_iter().enumerate() {
                let old = old.as_mut().map(|old| std::mem::take(&mut old[nth]));
                let old = old.unwrap_or_default();
                let bad = |rel: &String| now.survey.bad.contains(rel);
                if old.key == plan.key && !old.files.files().any(|rel| bad(&rel)) {
                    if let Some(files) = known(&now.cache, old.files.files()) {
                        named.extend(files);
                        all.push(old);
                        continue;
                    }
                }
                let metas = plan.paths.iter();
                let metas: Vec<&PageMeta> = metas.map(|path| &now.cache.pages[path].meta).collect();
                let made = match self.change_room(now, &metas, &old, Some(&sources))? {
                    Some(made) => made,
                    None => self.make_room(now, &metas, &sources)?,
                };
                let (kept, files) = kept(&metas, made);
                named.extend(
                    files
                        .iter()
                        .map(|file| (file.rel.clone(), file.hash.clone())),
                );
                fresh.extend(self.write_others(now, files.iter())?);
                all.push(kept);
            }
            let list: Vec<&Room> = all.iter().map(|kept| &kept.files).collect();
            let list = Other::new(list_of(&folder), lookup_list(&list).into_bytes());
            named.push((list.rel.clone(), list.hash.clone()));
            fresh.extend(self.write_others(now, std::iter::once(&list))?);
            now.cache.lookup.insert(folder, all);
        }
        hold(&now.said.texts).check()?;
        Ok((fresh, named))
    }

    fn make_room(
        &self,
        now: &Now,
        metas: &[&PageMeta],
        sources: &HashMap<&str, usize>,
    ) -> Result<Made, PublishError> {
        let said = self.words_of(now, metas, (0..metas.len()).collect(), Some(sources))?;
        let nothing = Before {
            files: &[],
            to: &[],
        };
        Ok(room(metas, &nothing, &said.unwrap_or_default()).unwrap_or_default())
    }

    /// Make a room out of the one before, whose words are in the folder. `None` when
    /// they are not, or when the words of another page are needed and nobody has
    /// `sources`.
    fn change_room(
        &self,
        now: &Now,
        metas: &[&PageMeta],
        old: &Kept,
        sources: Option<&HashMap<&str, usize>>,
    ) -> Result<Option<Made>, PublishError> {
        let numbers = metas.iter().enumerate();
        let numbers: HashMap<&str, usize> = numbers.map(|(at, meta)| (&*meta.slug, at)).collect();
        let to = old.pages.iter().map(|(path, words)| {
            let at = numbers.get(path.as_str()).copied()?;
            let same = metas[at].said.as_ref() == Some(words);
            same.then_some(at as u32)
        });
        let to: Vec<Option<u32>> = to.collect();
        let files = self.words_before(now, old).unwrap_or_default();
        if files.is_empty() {
            return Ok(None);
        }
        let mut missing = vec![true; metas.len()];
        for at in to.iter().flatten() {
            missing[*at as usize] = false;
        }
        let missing = (0..metas.len()).filter(|at| missing[*at]).collect();
        let Some(said) = self.words_of(now, metas, missing, sources)? else {
            return Ok(None);
        };
        let before = Before {
            files: &files,
            to: &to,
        };
        Ok(room(metas, &before, &said))
    }

    /// The rooms that these pages are in now, or were, made again. `all` are the
    /// rooms of the site without their pages, `pages` those of these rooms as they
    /// are now, in the order of the site. `None` when that is not certain.
    pub(super) fn change_rooms(
        &self,
        now: &Now,
        old: &BTreeMap<usize, Kept>,
        pages: &BTreeMap<usize, Vec<&PageMeta>>,
    ) -> Result<Option<Vec<Changed>>, PublishError> {
        let mut out = Vec::new();
        for (nr, metas) in pages {
            let Some(made) = self.change_room(now, metas, &old[nr], None)? else {
                return Ok(None);
            };
            let (kept, files) = kept(metas, made);
            out.push((*nr, kept, files));
        }
        Ok(Some(out))
    }

    /// What these pages say, with their numbers. `None` when one was not made now
    /// and there are no `sources` to work it out from.
    fn words_of(
        &self,
        now: &Now,
        metas: &[&PageMeta],
        missing: Vec<usize>,
        sources: Option<&HashMap<&str, usize>>,
    ) -> Result<Option<Vec<(u32, String)>>, PublishError> {
        let said = parallel(&missing, |at| {
            let path = &*metas[*at].slug;
            let words = match (now.said.of(path), sources) {
                (Some(words), _) => words,
                (None, Some(sources)) => self.words_from(sources, path)?,
                (None, None) => return Ok(None),
            };
            Ok(Some((*at as u32, words)))
        });
        said.into_iter().collect()
    }

    /// The files of words of the last publish, if all are as they were written.
    fn words_before(&self, now: &Now, old: &Kept) -> Option<Vec<String>> {
        let files = old.files.word_files().map(|rel| {
            let (hashed, _) = now.cache.others.get(&rel)?;
            let body = fs::read(self.root.join(&rel)).ok()?;
            let same = hash([body.as_slice()]) == *hashed;
            same.then(|| String::from_utf8(body).ok()).flatten()
        });
        files.collect()
    }

    /// Work out the words of a page that this build did not render.
    fn words_from(
        &self,
        sources: &HashMap<&str, usize>,
        path: &str,
    ) -> Result<String, PublishError> {
        let Some(at) = sources.get(path) else {
            return Ok(String::new());
        };
        let source = &self.sources[*at];
        let resolver = self.resolvers.at(path);
        let mut filled = self.site.page(&source.what, path, 1, resolver)?;
        self.site.lead(&mut filled, path);
        let (_, words) = PageMeta::with_words(&self.site.render, &filled.page);
        Ok(words.unwrap_or_default())
    }
}

/// A room, and its files.
type Made = (Room, Vec<(String, String)>);

fn kept(pages: &[&PageMeta], (files, bodies): Made) -> (Kept, Vec<Other>) {
    let said = |meta: &PageMeta| meta.said.clone().unwrap_or_default();
    let bodies = bodies.into_iter();
    let bodies = bodies.map(|(rel, body)| Other::new(rel, body.into_bytes()));
    let kept = Kept {
        key: key_of(pages),
        pages: pages.iter().map(|m| (m.slug.clone(), said(m))).collect(),
        files,
    };
    (kept, bodies.collect())
}

/// Changes with everything that the search files say of a page. `None` for one that
/// nobody finds there.
pub(super) fn key(page: &PageMeta) -> Option<String> {
    page.said.is_some().then(|| key_of(&[page]))
}

fn key_of(pages: &[&PageMeta]) -> String {
    // With their number, so that a room without pages has a key too.
    let many = pages.len().to_string();
    let parts = pages.iter().flat_map(|page| {
        let own = [&page.section, &page.description, &page.line, &page.said];
        let own = own.map(|text| text.as_deref().unwrap_or_default());
        [&*page.slug, &*page.title].into_iter().chain(own)
    });
    hash(std::iter::once(&*many).chain(parts).map(str::as_bytes))
}

pub(super) fn list_of(folder: &str) -> String {
    match folder {
        "" => LOOKUP_FILE.to_owned(),
        folder => format!("{folder}/{LOOKUP_FILE}"),
    }
}

fn known(cache: &Cache, files: impl Iterator<Item = String>) -> Option<Vec<Named>> {
    files
        .map(|rel| {
            let (hash, _) = cache.others.get(&rel)?;
            Some((rel, hash.clone()))
        })
        .collect()
}
