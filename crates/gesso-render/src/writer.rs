//! Write rendered pages, sitemap and robots.txt into a folder.

use crate::error::RenderError;
use crate::ext::ExtensionRuntime;
use crate::html::{fallback_home, render_page_with, RenderOptions};
use crate::model::{PageMeta, RenderSite};
use crate::paths::{normalize_slug, rel_file, safe_join, validate_base_url, validate_slug};
use crate::redirects::render_robots;
use crate::shell::{not_found, not_found_site};
use crate::{search, sitemap};
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::Path;

/// Files written relative to the output directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteReport {
    pub files: Vec<String>,
}

/// The files that describe the site as a whole: `robots.txt`, `sitemap.xml`
/// (once the site has a public address), `search.json` when the site wants it,
/// and extension files such as `llms.txt`.
/// `pages` stands in for `site.pages`, which is not read.
pub fn site_files(
    site: &RenderSite,
    pages: &[PageMeta],
    ext: &ExtensionRuntime,
) -> Result<Vec<(String, String)>, RenderError> {
    validate_base_url(&site.base_url)?;
    let mut files = vec![("robots.txt".to_owned(), render_robots(site))];
    if !site.base_url.is_empty() {
        files.extend(sitemap::files(site, pages));
    }
    files.extend(list_files(site, pages, ext));
    Ok(files)
}

/// Those of [`site_files`] that list the pages, besides the sitemap: `search.json`
/// and the files of extensions. Of `pages` the later ones of a list do not count.
#[must_use]
pub fn list_files(
    site: &RenderSite,
    pages: &[PageMeta],
    ext: &ExtensionRuntime,
) -> Vec<(String, String)> {
    let mut files = Vec::new();
    if site.search {
        files.extend(search::files(site, pages));
    }
    files.extend(crate::ext::extra_files_for(site, pages, ext));
    files
}

/// The names of [`list_files`]. They do not depend on the pages.
#[must_use]
pub fn list_names(site: &RenderSite, ext: &ExtensionRuntime) -> Vec<String> {
    let mut names = Vec::new();
    if site.search {
        names.extend(search::names(site));
    }
    names.extend(crate::ext::extra_names(ext).map(str::to_owned));
    names
}

/// Render every page and write `index.html` files, `404.html` and [`site_files`].
///
/// Does not delete existing files in `out_dir` (safer if `--out` is pointed at
/// the wrong folder). Does not emit JavaScript. Pages are rendered first so a
/// validation error does not leave a half-written site.
pub fn write_site(
    site: &RenderSite,
    out_dir: impl AsRef<Path>,
    opts: &RenderOptions,
) -> Result<WriteReport, RenderError> {
    write_site_with(site, out_dir, opts, &ExtensionRuntime::empty())
}

/// Same as [`write_site`], applying enabled first-party extensions.
pub fn write_site_with(
    site: &RenderSite,
    out_dir: impl AsRef<Path>,
    opts: &RenderOptions,
    ext: &ExtensionRuntime,
) -> Result<WriteReport, RenderError> {
    validate_base_url(&site.base_url)?;

    let mut slugs = BTreeSet::new();
    for page in &site.pages {
        validate_slug(&page.slug)?;
        let key = normalize_slug(&page.slug);
        if !slugs.insert(key) {
            return Err(RenderError::DuplicateSlug(page.slug.clone()));
        }
    }

    let mut rendered_pages = Vec::with_capacity(site.pages.len());
    for page in &site.pages {
        rendered_pages.push((
            rel_file(&page.slug),
            render_page_with(site, page, opts, ext)?.html,
        ));
    }
    let meta: Vec<PageMeta> = site.pages.iter().map(|p| PageMeta::of(site, p)).collect();
    if let Some(home) = fallback_home(site, &meta) {
        let html = render_page_with(site, &home, opts, &ExtensionRuntime::empty())?.html;
        rendered_pages.push((rel_file(&home.slug), html));
    }
    let missing = not_found(site);
    let site_404 = not_found_site(site);
    let html = render_page_with(&site_404, &missing, opts, &ExtensionRuntime::empty())?.html;
    rendered_pages.push(("404.html".to_owned(), html));
    rendered_pages.extend(site_files(site, &meta, ext)?);

    let out_dir = out_dir.as_ref();
    fs::create_dir_all(out_dir)?;
    let root = out_dir.canonicalize()?;

    let mut files = Vec::new();
    for (rel, body) in rendered_pages {
        let dest = safe_join(&root, &rel)?;
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
            if !parent.canonicalize()?.starts_with(&root) || dest.is_symlink() {
                return Err(RenderError::PathEscape(dest.clone()));
            }
        }
        write_atomic(&dest, body.as_bytes())?;
        files.push(rel);
    }

    files.sort();
    Ok(WriteReport { files })
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), RenderError> {
    let tmp_name = format!(
        "{}.tmp",
        path.file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default()
    );
    let tmp = path.with_file_name(tmp_name);
    // Unlink a leftover regular file or planted symlink (does not follow).
    let _ = fs::remove_file(&tmp);
    let mut f = open_exclusive_nofollow(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, path)?;
    Ok(())
}

/// `O_CREAT|O_EXCL` plus `O_NOFOLLOW` so a symlink planted after the unlink
/// cannot be opened and written through.
fn open_exclusive_nofollow(path: &Path) -> Result<fs::File, RenderError> {
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    match opts.open(path) {
        Ok(f) => Ok(f),
        #[cfg(unix)]
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => {
            Err(RenderError::PathEscape(path.to_path_buf()))
        }
        Err(e) => Err(e.into()),
    }
}
