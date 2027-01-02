//! `srcset` from media variants (#35) and copying media into the output.
//!
//! Resolved: page-tree `src` and `href` values of the exact form `/media/<sha256>[-<width>].<ext>`,
//! and image-field values of published, listed items (a media id: the bare
//! SHA-256). Names go through the media store's strict parser, the row must
//! exist, and every file (original and variants) must be a regular file on
//! disk; anything missing is left out of `srcset`. Resolved files are copied
//! to `<out>/media/<name>` so the static site works on any host.

use super::out_dir::{self, Stamp};
use super::steps::Staging;
use super::PublishError;
use crate::http::AppState;
use crate::media::marks;
use crate::media::serve::disposition;
use crate::media::sniff::{Group, Kind};
use crate::media::store::{file_name, parse_name, FileName};
use crate::render::MediaSource;
use gesso_core::content::FieldType;
use gesso_db::targets::Doc;
use gesso_db::DbError;
use gesso_render::{CaptionAsset, FileAsset, ImageAsset, ImageVariant};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

const PREFIX: &str = "/media/";
/// Cloudflare Pages reads 100 rules at most and Gesso writes a few.
const MOST_RULES: usize = if cfg!(test) { 3 } else { 90 };
/// So many are remembered, for a publish that does not look at the whole site.
const MOST_KEPT: usize = if cfg!(test) { 5 } else { 360 };

/// The documents that visitors download, by their name in the site, with the one to
/// save them under. Not all when there are many: then the first ones by name, and more
/// of those than have a rule, so that others can take the place of some that go.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Downloads {
    first: BTreeMap<String, String>,
    is_all: bool,
}

impl Downloads {
    /// Rules for `_headers` that give them their real name. Without them a file is
    /// saved under the hash it is stored with.
    pub(super) fn rules(&self) -> String {
        let all = self.first.iter().take(MOST_RULES);
        all.map(|(file, called)| format!("{PREFIX}{file}\n  Content-Disposition: {called}\n"))
            .collect()
    }

    /// The same after a publish that looked at some pages: `here` has the files of
    /// those, and the site does not have `lost` any more. `None` when too few are left
    /// and nobody wrote down which comes next.
    pub(super) fn after(&self, here: &MediaFiles, lost: &[String]) -> Option<Self> {
        // Of those behind the last one it may be that others come before them.
        let last = self.first.keys().next_back();
        let is_known = |file: &String| self.is_all || last.is_some_and(|last| file <= last);
        let mut first = self.first.clone();
        first.retain(|file, _| !lost.contains(file));
        let here = here.downloads.iter().filter(|(file, _)| is_known(file));
        first.extend(here.map(|(file, called)| (file.clone(), called.clone())));
        let is_all = self.is_all && first.len() <= MOST_KEPT;
        while first.len() > MOST_KEPT {
            first.pop_last();
        }
        (is_all || first.len() >= MOST_RULES).then_some(Self { first, is_all })
    }
}

/// Images and linked files found in the media library, and the files to copy.
#[derive(Default)]
pub(crate) struct MediaFiles {
    assets: HashMap<String, ImageAsset>,
    /// What each media id was called when it was uploaded.
    names: HashMap<String, String>,
    /// Addresses of files that are neither in the library nor on disk to stay, and ids
    /// that the library does not have.
    deleted: BTreeSet<String>,
    /// Ids that somebody asked for and the library does not have.
    pub(super) absent: BTreeSet<String>,
    /// Files visitors download: their name in the site and the one to save
    /// them under.
    downloads: BTreeMap<String, String>,
    files: Vec<Source>,
    variant_dimensions: HashMap<String, (u32, u32)>,
    /// Fields of the forms on the pages, by id.
    pub(crate) forms: HashMap<String, String>,
}

impl MediaSource for MediaFiles {
    fn resolve(&self, src: &str) -> Option<ImageAsset> {
        self.assets.get(src).cloned()
    }

    fn file(&self, id: &str) -> Option<FileAsset> {
        let name = self.names.get(id)?.clone();
        let src = self.assets.get(id)?.src.clone();
        Some(FileAsset { src, name })
    }

    fn deleted(&self, src: &str) -> bool {
        self.deleted.contains(src)
    }

    fn form(&self, id: &str) -> Option<String> {
        self.forms.get(id).cloned()
    }
}

/// A library file, and its path under `media/` in the site.
struct Source {
    name: String,
    path: PathBuf,
}

impl Source {
    fn of(media_dir: &Path, file: &FileName) -> Self {
        Self {
            name: file_name(&file.hash, file.width, file.kind),
            path: file.path(media_dir),
        }
    }
}

/// A copied media file, as recorded for the next publish: the library file it
/// came from and the copy in the output.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Copied {
    from: Stamp,
    to: Stamp,
}

pub(crate) type Copies = BTreeMap<String, Copied>;

impl Copied {
    pub(super) fn stamp(&self) -> Stamp {
        self.to
    }

    /// Size of the copy.
    pub(crate) fn len(&self) -> u64 {
        self.to.len()
    }
}

impl MediaFiles {
    /// Look up each `/media/` src and each media id (two queries in all).
    /// Each resolved image is reachable under both keys: what rich text gets for the
    /// address of a small copy must not depend on who else asks for that image.
    pub(crate) async fn load<'a>(
        pool: &sqlx::SqlitePool,
        media_dir: &Path,
        srcs: impl IntoIterator<Item = &'a String>,
        ids: &[String],
    ) -> Result<Self, DbError> {
        let srcs: Vec<(&String, FileName)> = srcs
            .into_iter()
            .filter_map(|src| Some((src, src.strip_prefix(PREFIX).and_then(parse_name)?)))
            .collect();
        let ids = ids.iter().map(String::as_str);
        let ids = ids.filter(|id| gesso_core::content::validate_media_id(id).is_ok());
        let mut hashes: Vec<&str> = srcs
            .iter()
            .map(|(_, name)| name.hash.as_str())
            .chain(ids)
            .collect();
        hashes.sort_unstable();
        hashes.dedup();
        let rows = gesso_db::media::get_many(pool, &hashes).await?;
        let mut out = Self::default();
        let absent = hashes.iter().filter(|hash| !rows.contains_key(**hash));
        out.absent = absent.map(|hash| (*hash).to_owned()).collect();
        let mut by_hash: HashMap<&str, ImageAsset> = HashMap::new();
        for hash in hashes.iter().copied() {
            if let Some(asset) = rows.get(hash).and_then(|row| out.asset(media_dir, row)) {
                by_hash.insert(hash, asset);
            }
        }
        for (src, name) in &srcs {
            let Some(mut asset) = by_hash.get(name.hash.as_str()).cloned() else {
                // The row of a deleted file goes first. Whoever publishes before the
                // files follow must not take them for some that somebody put there:
                // nothing changes in the database after that, so nobody would look again.
                let is_there = || {
                    is_file(&name.path(media_dir)) && !marks::is_unsettled(media_dir, &name.hash)
                };
                if !rows.contains_key(&name.hash) && !is_there() {
                    out.deleted.insert((*src).clone());
                }
                continue;
            };
            if let Some(&(width, height)) = out.variant_dimensions.get(*src) {
                asset.src.clone_from(src);
                asset.width = Some(width);
                asset.height = Some(height);
                asset.variants.clear();
            }
            if asset.src == **src {
                out.assets.insert((*src).clone(), asset);
            }
        }
        for id in hashes {
            if let Some(asset) = by_hash.remove(id) {
                out.assets.insert(id.to_owned(), asset);
                let name = rows.get(id).map(|row| row.original_name.clone());
                out.names.insert(id.to_owned(), name.unwrap_or_default());
            } else if !rows.contains_key(id) {
                out.deleted.insert(id.to_owned());
            }
        }
        Ok(out)
    }

    /// Know which of these pictures are there, and nothing else about them.
    pub(crate) async fn find(
        &mut self,
        pool: &sqlx::SqlitePool,
        media_dir: &Path,
        ids: &[String],
    ) -> Result<(), DbError> {
        if ids.is_empty() {
            return Ok(());
        }
        for (id, ext) in gesso_db::media::endings(pool, ids).await? {
            let name = parse_name(&format!("{id}.{ext}")).filter(|name| name.width.is_none());
            if let Some(name) = name.filter(|name| is_file(&name.path(media_dir))) {
                let src = format!("{PREFIX}{}", file_name(&name.hash, None, name.kind));
                self.assets.insert(id, ImageAsset::new(src, ""));
            }
        }
        Ok(())
    }

    /// Know what `more` knows too.
    pub(crate) fn extend(&mut self, more: Self) {
        self.assets.extend(more.assets);
        self.names.extend(more.names);
        self.deleted.extend(more.deleted);
        self.absent.extend(more.absent);
        self.downloads.extend(more.downloads);
        self.files.extend(more.files);
        self.variant_dimensions.extend(more.variant_dimensions);
        self.forms.extend(more.forms);
    }

    /// Copy files of the library that no page tree refers to, such as fonts.
    /// `names` are paths inside it.
    pub(crate) fn add(&mut self, media_dir: &Path, names: Vec<String>) {
        self.files.extend(names.into_iter().map(|name| Source {
            path: media_dir.join(&name),
            name,
        }));
    }

    /// The asset for one library row, queuing its files for copying.
    fn asset(&mut self, media_dir: &Path, row: &gesso_db::media::Media) -> Option<ImageAsset> {
        // Rebuild the name from the row and re-parse it: only names the
        // public media route would serve are used.
        let name = parse_name(&format!("{}.{}", row.id, row.ext))?;
        if name.width.is_some() || !is_file(&name.path(media_dir)) {
            return None;
        }
        let src = format!("{PREFIX}{}", file_name(&name.hash, None, name.kind));
        let mut asset = ImageAsset::new(src, row.alt.clone());
        let mut webp = Vec::new();
        if row.width > 0 && row.height > 0 {
            asset.width = u32::try_from(row.width).ok();
            asset.height = u32::try_from(row.height).ok();
        }
        for caption in &row.captions {
            let file = FileName {
                hash: caption.media_id.clone(),
                width: None,
                kind: Kind::Vtt,
            };
            let name = file_name(&file.hash, None, file.kind);
            if parse_name(&name).is_none() || !is_file(&file.path(media_dir)) {
                continue;
            }
            asset.captions.push(CaptionAsset {
                src: format!("{PREFIX}{name}"),
                language: caption.language.clone(),
                label: caption.label.clone(),
                default: caption.is_default,
            });
            self.files.push(Source::of(media_dir, &file));
        }
        for v in &row.variants {
            let Ok(w) = u32::try_from(v.width) else {
                continue;
            };
            let variant = FileName {
                hash: name.hash.clone(),
                width: Some(w),
                kind: name.kind,
            };
            let file = file_name(&variant.hash, variant.width, variant.kind);
            if parse_name(&file).is_none() || !is_file(&variant.path(media_dir)) {
                continue;
            }
            let src = format!("{PREFIX}{file}");
            if let Ok(h) = u32::try_from(v.height) {
                self.variant_dimensions.insert(src.clone(), (w, h));
            }
            let copy = ImageVariant::raster(src, w).heavier(v.bytes > row.bytes);
            asset.variants.push(copy);
            self.files.push(Source::of(media_dir, &variant));
            webp.extend(webp_twin(media_dir, &variant, w));
        }
        // Browsers that take WebP look at nothing else. If the largest size
        // is missing there, they would show a small one enlarged.
        if let Some(full) = webp_twin(media_dir, &name, asset.width.unwrap_or(0)) {
            webp.push(full);
            for (file, width, bytes) in webp {
                let src = file_name(&file.hash, file.width, file.kind);
                let copy = ImageVariant::webp(format!("{PREFIX}{src}"), width);
                let heavier = i64::try_from(bytes).is_ok_and(|bytes| bytes > row.bytes);
                asset.variants.push(copy.heavier(heavier));
                self.files.push(Source::of(media_dir, &file));
            }
        }
        if name.kind.group() == Group::Document {
            let file = file_name(&name.hash, None, name.kind);
            let called = disposition(name.kind, &row.original_name);
            self.downloads.insert(file, called);
        }
        self.files.push(Source::of(media_dir, &name));
        Some(asset)
    }

    /// What visitors download from the site, when this has all its files.
    pub(super) fn downloads(&self) -> Downloads {
        let first = self.downloads.iter().take(MOST_KEPT);
        Downloads {
            first: first.map(|(k, v)| (k.clone(), v.clone())).collect(),
            is_all: self.downloads.len() <= MOST_KEPT,
        }
    }

    /// Names of the files, as the site has them below `media/`.
    pub(super) fn names(&self) -> BTreeSet<&str> {
        self.files.iter().map(|file| file.name.as_str()).collect()
    }

    /// Everything a page shows of the image at `src`. In rich text that is all
    /// sizes of it, also when `src` is one of the small ones.
    pub(crate) fn describe(&self, src: &str) -> String {
        let of = |key: &str| match self.assets.get(key) {
            Some(asset) => format!("{asset:?}"),
            None if self.deleted.contains(key) => "deleted".into(),
            None => String::new(),
        };
        let own = of(src);
        match src.strip_prefix(PREFIX).and_then(parse_name) {
            Some(name) if self.assets.get(src) != self.assets.get(&name.hash) => {
                own + &of(&name.hash)
            }
            Some(name) if own.is_empty() => of(&name.hash),
            _ => own,
        }
    }

    /// Every file once: two films can have the same captions.
    fn each(&self) -> Vec<&Source> {
        let mut seen = BTreeSet::new();
        let files = self.files.iter();
        files.filter(|file| seen.insert(&file.name)).collect()
    }

    /// Whether the site has a copy of each of these files, and nothing else.
    pub(super) fn same(&self, before: &Copies) -> bool {
        let files = self.each();
        let same = |f: &&Source| {
            let copied = before.get(&f.name);
            copied.is_some_and(|b| Stamp::of(&f.path) == Some(b.from))
        };
        files.len() == before.len() && super::parallel(&files, same).into_iter().all(|same| same)
    }

    /// Copy every resolved file into `media/` of the staging folder, unless
    /// `there` says that the site has it already. Returns what the site has
    /// then, and the names of the new ones. Library files are never linked, so
    /// nothing done to the published folder can damage an original.
    pub(super) fn place(
        &self,
        before: &Copies,
        there: impl Fn(&str) -> bool + Sync,
        staging: &Staging,
    ) -> Result<(Copies, Vec<String>), PublishError> {
        type Place = (String, Copied, bool);
        let files = self.each();
        let placed = super::parallel(&files, |f| -> Result<Place, PublishError> {
            let Source { name, path } = f;
            let gone =
                || std::io::Error::other(format!("media file {name} disappeared while publishing"));
            let from = Stamp::of(path).ok_or_else(gone)?;
            let same = before.get(name).filter(|b| b.from == from);
            if let Some(b) = same.filter(|_| there(name)) {
                return Ok((name.clone(), b.clone(), false));
            }
            staging.room.take(from.len())?;
            let rel = format!("media/{name}");
            let folder = rel.rsplit_once('/').map_or("", |(folder, _)| folder);
            out_dir::make_dirs(&staging.dir, folder)?;
            let dest = staging.dir.join(&rel);
            fs::copy(path, &dest)?;
            let to = Stamp::of(&dest).ok_or_else(gone)?;
            Ok((name.clone(), Copied { from, to }, true))
        });
        let mut copies = Copies::new();
        let mut written = Vec::new();
        for file in placed {
            let (name, copied, new) = file?;
            if new {
                written.push(name.clone());
            }
            copies.insert(name, copied);
        }
        Ok((copies, written))
    }
}

/// [`count_deleted`] for a page or an item.
pub(super) async fn missing_images(state: &AppState, draft: &Doc) -> Result<usize, DbError> {
    let (pool, dir) = (&state.pool, &state.media.dir);
    let item = match draft {
        Doc::Page(page) => return count_deleted(pool, dir, &page.id).await,
        Doc::Item { item, .. } => item,
    };
    let fields = gesso_db::collections::list_fields(pool, &item.collection_id).await?;
    let shown = |ty| {
        matches!(
            ty,
            FieldType::Image | FieldType::Gallery | FieldType::File | FieldType::RichText
        )
    };
    let mut ids = Vec::new();
    crate::render::media_values(&fields, std::iter::once(&item.data), shown, &mut ids);
    let media = MediaFiles::load(pool, dir, &[], &ids).await?;
    Ok(ids.iter().filter(|id| media.resolve(id).is_none()).count())
}

/// How many images of the draft of a page visitors do not get, because the
/// file was deleted.
pub(crate) async fn count_deleted(
    pool: &sqlx::SqlitePool,
    media_dir: &Path,
    page_id: &str,
) -> Result<usize, DbError> {
    // As stored: a `Page` leaves out what only the editor and the renderer know.
    let draft = sqlx::query_as("SELECT tree_json, seo_json FROM pages WHERE id = ?");
    let draft: Option<(String, String)> = draft.bind(page_id).fetch_optional(pool).await?;
    let (tree, seo) = draft.ok_or(DbError::NotFound)?;
    let tree: Value = serde_json::from_str(&tree)?;
    let seo: Map<String, Value> = serde_json::from_str(&seo)?;
    let tree = gesso_core::changes::merge_extras_into_tree(&tree, &seo);
    let mut srcs = Vec::new();
    crate::render::image_srcs(&tree, &mut srcs);
    let media = MediaFiles::load(pool, media_dir, &srcs, &[]).await?;
    Ok(srcs.iter().filter(|src| media.deleted(src)).count())
}

/// `path` and size of each file, for the build id. Names already pin the
/// content of an upload; the size tells a re-encoded copy apart.
pub(crate) fn listing(copies: &Copies) -> impl Iterator<Item = (String, u64)> + '_ {
    copies
        .iter()
        .map(|(name, c)| (format!("media/{name}"), c.to.len()))
}

/// The WebP version of a JPEG or PNG in the library, with its width and bytes.
fn webp_twin(media_dir: &Path, file: &FileName, width: u32) -> Option<(FileName, u32, u64)> {
    let twin = FileName {
        kind: Kind::Webp,
        ..file.clone()
    };
    let name = file_name(&twin.hash, twin.width, twin.kind);
    if file.kind == Kind::Webp || width == 0 {
        return None;
    }
    parse_name(&name)?;
    let bytes = file_len(&twin.path(media_dir))?;
    Some((twin, width, bytes))
}

/// A regular file, not followed through a symlink.
fn is_file(p: &Path) -> bool {
    file_len(p).is_some()
}

/// Bytes of a regular file.
fn file_len(p: &Path) -> Option<u64> {
    let found = fs::symlink_metadata(p).ok().filter(fs::Metadata::is_file)?;
    Some(found.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Small publishes one after the other say what a look at everything says, or
    /// that they do not know.
    #[test]
    fn what_is_remembered_of_documents_is_enough_or_nothing() {
        let (mut dice, mut known, mut all) = (7_u64, 0, MediaFiles::default());
        let mut downloads = all.downloads();
        let mut roll = |sides: u64| {
            dice ^= dice << 13;
            dice ^= dice >> 7;
            dice ^= dice << 17;
            (dice >> 20) % sides
        };
        for n in 0..3000 {
            let mut here = MediaFiles::default();
            let file = format!("{:02}.pdf", roll(12));
            let mut lost = Vec::new();
            if roll(2) == 0 && all.downloads.remove(&file).is_some() {
                lost.push(file);
            } else {
                here.downloads.insert(file.clone(), format!("Name {n}"));
                all.downloads.extend(here.downloads.clone());
            }
            // Now and then something else is why the whole site is looked at.
            let after = downloads.after(&here, &lost).filter(|_| roll(20) > 0);
            known += usize::from(after.is_some());
            downloads = after.unwrap_or_else(|| all.downloads());
            assert_eq!(downloads.rules(), all.downloads().rules(), "{n}");
        }
        assert!((2000..3000).contains(&known), "{known}");
    }
}
