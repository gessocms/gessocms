//! `srcset` from media variants (#35) and copying media into the output.
//!
//! Only `src` values of the exact form `/media/<sha256>.<ext>` are resolved.
//! The name is parsed by the media store's strict parser, the row must exist,
//! and every file (original and variants) must be a regular file on disk;
//! anything missing is left out of `srcset`. Resolved files are copied to
//! `<out>/media/<name>` so the static site works on any host.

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
}

impl MediaSource for MediaFiles {
    fn resolve(&self, src: &str) -> Option<ImageAsset> {
        self.assets.get(src).cloned()
    }
}

impl MediaFiles {
    /// Look up each `/media/` src (one row lookup per distinct image).
    pub(crate) async fn load(
        pool: &sqlx::SqlitePool,
        media_dir: &Path,
        srcs: &[String],
    ) -> Result<Self, DbError> {
        let mut out = Self::default();
        for src in srcs {
            let Some(name) = src.strip_prefix(PREFIX).and_then(parse_name) else {
                continue;
            };
            if name.width.is_some() || out.assets.contains_key(src) {
                continue;
            }
            let Some(row) = gesso_db::media::get(pool, &name.hash).await? else {
                continue;
            };
            if row.ext != name.kind.ext() || !is_file(&name.path(media_dir)) {
                continue;
            }
            let mut asset = ImageAsset::new(src.clone(), row.alt.clone());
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
                // Re-parse so only names the public route would serve are used.
                let file = file_name(&variant.hash, variant.width, variant.kind);
                if parse_name(&file).is_none() || !is_file(&variant.path(media_dir)) {
                    continue;
                }
                asset.variants.push(ImageVariant {
                    src: format!("{PREFIX}{file}"),
                    width: w,
                });
                out.files.push(variant);
            }
            out.files.push(name);
            out.assets.insert(src.clone(), asset);
        }
        Ok(out)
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
