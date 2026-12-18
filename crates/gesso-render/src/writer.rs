//! Write rendered pages, sitemap and robots.txt into a folder.

use crate::error::RenderError;
use crate::ext::ExtensionRuntime;
use crate::html::{render_not_found, render_page_with, RenderOptions};
use crate::model::RenderSite;
use crate::paths::{normalize_slug, rel_file, safe_join, validate_base_url, validate_slug};
use crate::sitemap::render_sitemap;
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::Path;

/// Files written relative to the output directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteReport {
    pub files: Vec<String>,
}

/// Render every page and write `index.html` files, `404.html`, `sitemap.xml` and `robots.txt`.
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
            render_page_with(site, page, opts, ext)?,
        ));
    }

    let out_dir = out_dir.as_ref();
    fs::create_dir_all(out_dir)?;
    let root = out_dir.canonicalize()?;

    let mut files = Vec::new();
    for (rel, rendered) in rendered_pages {
        let dest = safe_join(&root, &rel)?;
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
            if !parent.canonicalize()?.starts_with(&root) || dest.is_symlink() {
                return Err(RenderError::PathEscape(dest.clone()));
            }
        }
        write_atomic(&dest, rendered.html.as_bytes())?;
        files.push(rel);
    }

    write_atomic(
        &root.join("404.html"),
        render_not_found(site, opts)?.as_bytes(),
    )?;
    files.push("404.html".into());

    write_atomic(&root.join("sitemap.xml"), render_sitemap(site).as_bytes())?;
    files.push("sitemap.xml".into());

    let robots = format!(
        "User-agent: *\nAllow: /\nSitemap: {}/sitemap.xml\n",
        site.base_url.trim_end_matches('/')
    );
    write_atomic(&root.join("robots.txt"), robots.as_bytes())?;
    files.push("robots.txt".into());

    for (rel, body) in crate::ext::extra_files(site, ext) {
        let dest = safe_join(&root, &rel)?;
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
