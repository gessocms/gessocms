//! `srcset` from media variants (#35) and copying media into the output.
//!
//! Resolved: page-tree `src` values of the exact form `/media/<sha256>[-<width>].<ext>`,
//! and image-field values of published, listed items (a media id: the bare
//! SHA-256). Names go through the media store's strict parser, the row must
//! exist, and every file (original and variants) must be a regular file on
//! disk; anything missing is left out of `srcset`. Resolved files are copied
//! to `<out>/media/<name>` so the static site works on any host.

use crate::media::sniff::Kind;
use crate::media::store::{file_name, parse_name, FileName};
use crate::render::MediaSource;
use gesso_db::DbError;
use gesso_render::{ImageAsset, ImageVariant};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

const PREFIX: &str = "/media/";

/// Images found in the media library, and the files to copy.
#[derive(Default)]
pub(crate) struct MediaFiles {
    assets: HashMap<String, ImageAsset>,
    files: Vec<FileName>,
    variant_dimensions: HashMap<String, (u32, u32)>,
}

impl MediaSource for MediaFiles {
    fn resolve(&self, src: &str) -> Option<ImageAsset> {
        self.assets.get(src).cloned()
    }
}

impl MediaFiles {
    /// Look up each `/media/` src and each media id (one row lookup per
    /// distinct image). Each resolved image is reachable under both keys.
    pub(crate) async fn load(
        pool: &sqlx::SqlitePool,
        media_dir: &Path,
        srcs: &[String],
        ids: &[String],
    ) -> Result<Self, DbError> {
        let mut out = Self::default();
        let mut by_hash: HashMap<String, Option<ImageAsset>> = HashMap::new();
        for src in srcs {
            let Some(name) = src.strip_prefix(PREFIX).and_then(parse_name) else {
                continue;
            };
            let asset = out
                .resolve_hash(pool, media_dir, &name.hash, &mut by_hash)
                .await?;
            if let Some(mut asset) = asset {
                if let Some(&(width, height)) = out.variant_dimensions.get(src) {
                    asset.src.clone_from(src);
                    asset.width = Some(width);
                    asset.height = Some(height);
                    asset.variants.clear();
                }
                if asset.src == *src {
                    out.assets.insert(src.clone(), asset);
                }
            }
        }
        for id in ids {
            if gesso_core::content::validate_media_id(id).is_err() {
                continue;
            }
            if let Some(asset) = out.resolve_hash(pool, media_dir, id, &mut by_hash).await? {
                out.assets.insert(id.clone(), asset);
            }
        }
        Ok(out)
    }

    /// The asset for media `hash`, queuing its files for copying once.
    async fn resolve_hash(
        &mut self,
        pool: &sqlx::SqlitePool,
        media_dir: &Path,
        hash: &str,
        seen: &mut HashMap<String, Option<ImageAsset>>,
    ) -> Result<Option<ImageAsset>, DbError> {
        if let Some(done) = seen.get(hash) {
            return Ok(done.clone());
        }
        let asset = self.load_one(pool, media_dir, hash).await?;
        seen.insert(hash.to_owned(), asset.clone());
        Ok(asset)
    }

    async fn load_one(
        &mut self,
        pool: &sqlx::SqlitePool,
        media_dir: &Path,
        hash: &str,
    ) -> Result<Option<ImageAsset>, DbError> {
        let Some(row) = gesso_db::media::get(pool, hash).await? else {
            return Ok(None);
        };
        // Rebuild the name from the row and re-parse it: only names the
        // public media route would serve are used.
        let Some(name) = parse_name(&format!("{}.{}", row.id, row.ext)) else {
            return Ok(None);
        };
        if name.width.is_some() || !is_file(&name.path(media_dir)) {
            return Ok(None);
        }
        let src = format!("{PREFIX}{}", file_name(&name.hash, None, name.kind));
        let mut asset = ImageAsset::new(src, row.alt.clone());
        if row.width > 0 && row.height > 0 {
            asset.width = u32::try_from(row.width).ok();
            asset.height = u32::try_from(row.height).ok();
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
            asset.variants.push(ImageVariant::raster(src, w));
            self.files.push(variant);
            let webp = FileName {
                hash: name.hash.clone(),
                width: Some(w),
                kind: Kind::Webp,
            };
            if is_file(&webp.path(media_dir)) {
                let webp_name = file_name(&webp.hash, webp.width, webp.kind);
                if parse_name(&webp_name).is_some() {
                    asset
                        .variants
                        .push(ImageVariant::webp(format!("{PREFIX}{webp_name}"), w));
                    self.files.push(webp);
                }
            }
        }
        if row.ext != "webp" {
            let original_webp = FileName {
                hash: name.hash.clone(),
                width: None,
                kind: Kind::Webp,
            };
            if is_file(&original_webp.path(media_dir)) {
                let webp_name = file_name(&original_webp.hash, None, original_webp.kind);
                if parse_name(&webp_name).is_some() {
                    let w = asset.width.unwrap_or(0);
                    if w > 0 {
                        asset
                            .variants
                            .push(ImageVariant::webp(format!("{PREFIX}{webp_name}"), w));
                    }
                    self.files.push(original_webp);
                }
            }
        }
        self.files.push(name);
        Ok(Some(asset))
    }

    /// Copy every resolved file into `<dir>/media/`. Returns relative paths.
    pub(crate) fn copy_into(
        &self,
        media_dir: &Path,
        dir: &Path,
    ) -> Result<Vec<String>, super::PublishError> {
        if self.files.is_empty() {
            return Ok(Vec::new());
        }
        let dest_dir = dir.join("media");
        fs::create_dir(&dest_dir)?;
        let mut written = Vec::with_capacity(self.files.len());
        for f in &self.files {
            let name = file_name(&f.hash, f.width, f.kind);
            let src: PathBuf = f.path(media_dir);
            if !is_file(&src) {
                return Err(super::PublishError::OutDir(format!(
                    "media file {name} disappeared while publishing"
                )));
            }
            let bytes = fs::read(&src)?;
            super::out_dir::write_new(&dest_dir.join(&name), &bytes)?;
            written.push(format!("media/{name}"));
        }
        Ok(written)
    }
}

/// A regular file, not followed through a symlink.
fn is_file(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_file())
}
