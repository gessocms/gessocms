//! Where `gesso publish` may write, and the stale-file manifest.
//!
//! Rules:
//! - `--out` is resolved to an absolute, symlink-free path *before* anything
//!   is created. It must not be a filesystem root, the data directory, inside
//!   it, or a parent of it (nor of the database file).
//! - After `create_dir_all` the directory is canonicalized again and must be
//!   the same path, so a symlink planted in between is caught.
//! - Page files are written by `gesso_render::write_site` (slug allow-list,
//!   `safe_join`, no symlinked parents, `O_EXCL|O_NOFOLLOW` temp + rename).
//! - `.gesso-publish.json` lists the files the last publish wrote. The next
//!   publish removes only those entries that are no longer produced, so an
//!   unpublished page disappears from the output, and nothing else is touched.

use super::{is_publishable_slug, PublishError};
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

pub(crate) const MANIFEST: &str = ".gesso-publish.json";
const MAX_MANIFEST_BYTES: u64 = 4 * 1024 * 1024;

/// Validate and create the output directory. Returns its canonical path.
pub(crate) fn prepare(out: &Path, protected: &[PathBuf]) -> Result<PathBuf, PublishError> {
    if out.as_os_str().is_empty() {
        return Err(PublishError::OutDir("--out must not be empty".into()));
    }
    let planned = resolve(out)?;
    check(&planned, protected)?;
    if let Ok(meta) = fs::symlink_metadata(&planned) {
        if !meta.is_dir() {
            return Err(PublishError::OutDir(format!(
                "{} exists and is not a directory",
                planned.display()
            )));
        }
    }
    fs::create_dir_all(&planned)?;
    let root = planned.canonicalize()?;
    if root != planned {
        return Err(PublishError::OutDir(format!(
            "{} changed while it was being created",
            planned.display()
        )));
    }
    Ok(root)
}

/// Absolute, symlink-free form of `path`, which may not exist yet: the
/// deepest existing ancestor is canonicalized and the missing tail appended.
/// `..` in the missing tail is rejected (it cannot be resolved safely).
fn resolve(path: &Path) -> Result<PathBuf, PublishError> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()?.join(path)
    };
    let mut existing = abs.as_path();
    let mut tail: Vec<&std::ffi::OsStr> = Vec::new();
    loop {
        if fs::symlink_metadata(existing).is_ok() {
            break;
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                tail.push(name);
                existing = parent;
            }
            _ => {
                // `..` as the last component has no file_name.
                return Err(PublishError::OutDir(format!(
                    "cannot resolve {}",
                    path.display()
                )));
            }
        }
    }
    let mut resolved = existing.canonicalize()?;
    for name in tail.into_iter().rev() {
        match Path::new(name).components().next() {
            Some(Component::Normal(_)) => resolved.push(name),
            _ => {
                return Err(PublishError::OutDir(format!(
                    "cannot resolve {}",
                    path.display()
                )))
            }
        }
    }
    Ok(resolved)
}

fn check(root: &Path, protected: &[PathBuf]) -> Result<(), PublishError> {
    if root.parent().is_none() {
        return Err(PublishError::OutDir(
            "refusing to publish into a filesystem root".into(),
        ));
    }
    for p in protected {
        let Ok(p) = resolve(p) else { continue };
        if root == p || root.starts_with(&p) || p.starts_with(root) {
            return Err(PublishError::OutDir(format!(
                "--out must not be, contain, or be inside {}",
                p.display()
            )));
        }
    }
    Ok(())
}

/// Delete files listed in the previous manifest that this publish did not
/// write. Returns the removed relative paths.
pub(crate) fn sweep(root: &Path, written: &[String]) -> Result<Vec<String>, PublishError> {
    let path = root.join(MANIFEST);
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return Ok(Vec::new());
    };
    if !meta.is_file() || meta.len() > MAX_MANIFEST_BYTES {
        return Err(PublishError::OutDir(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    let previous: Manifest = match serde_json::from_slice(&fs::read(&path)?) {
        Ok(m) => m,
        Err(_) => {
            tracing::warn!("ignoring unreadable {MANIFEST}");
            return Ok(Vec::new());
        }
    };
    let keep: BTreeSet<&str> = written.iter().map(String::as_str).collect();
    let mut removed = Vec::new();
    for rel in &previous.files {
        if keep.contains(rel.as_str()) {
            continue;
        }
        if remove_page_file(root, rel)? {
            removed.push(rel.clone());
        }
    }
    Ok(removed)
}

/// Remove `index.html` or `<slug>/index.html` if it is a regular file
/// directly under `root`. Anything else in the manifest is ignored.
fn remove_page_file(root: &Path, rel: &str) -> Result<bool, PublishError> {
    let (dir, file) = if rel == "index.html" {
        (root.to_path_buf(), root.join("index.html"))
    } else if let Some(slug) = rel.strip_suffix("/index.html") {
        if slug.is_empty() || !is_publishable_slug(slug) {
            return Ok(false);
        }
        let dir = root.join(slug);
        match fs::symlink_metadata(&dir) {
            Ok(m) if m.is_dir() => {}
            _ => return Ok(false),
        }
        let file = dir.join("index.html");
        (dir, file)
    } else {
        return Ok(false);
    };
    match fs::symlink_metadata(&file) {
        Ok(m) if m.is_file() => {}
        _ => return Ok(false),
    }
    fs::remove_file(&file)?;
    if dir != root {
        // Only succeeds when the folder is now empty.
        let _ = fs::remove_dir(&dir);
    }
    Ok(true)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Manifest {
    version: u32,
    files: Vec<String>,
}

/// Record what this publish wrote (temp file + rename, never through a link).
pub(crate) fn write_manifest(root: &Path, files: &[String]) -> Result<(), PublishError> {
    let body = serde_json::to_vec_pretty(&Manifest {
        version: 1,
        files: files.to_vec(),
    })
    .map_err(|e| PublishError::OutDir(format!("manifest: {e}")))?;
    let tmp = root.join(format!("{MANIFEST}.tmp"));
    let _ = fs::remove_file(&tmp);
    // `create_new` is O_CREAT|O_EXCL: it refuses to open an existing path,
    // including a symlink planted after the unlink.
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    f.write_all(&body)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, root.join(MANIFEST))?;
    Ok(())
}
