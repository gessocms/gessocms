//! Write rendered pages, sitemap and robots.txt into a folder.

use crate::error::RenderError;
use crate::html::{render_page, RenderOptions};
use crate::model::Site;
use crate::paths::{normalize_slug, rel_file, safe_join, validate_slug};
use crate::sitemap::render_sitemap;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// Files written relative to the output directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WriteReport {
    pub files: Vec<String>,
}

/// Render every page and write `index.html` files, `sitemap.xml` and `robots.txt`.
///
/// Does not delete existing files in `out_dir` (safer if `--out` is pointed at
/// the wrong folder). Does not emit JavaScript.
pub fn write_site(
    site: &Site,
    out_dir: impl AsRef<Path>,
    opts: &RenderOptions,
) -> Result<WriteReport, RenderError> {
    let out_dir = out_dir.as_ref();
    fs::create_dir_all(out_dir)?;
    let root = out_dir.canonicalize()?;

    let mut slugs = BTreeSet::new();
    for page in &site.pages {
        validate_slug(&page.slug)?;
        let key = normalize_slug(&page.slug);
        if !slugs.insert(key) {
            return Err(RenderError::DuplicateSlug(page.slug.clone()));
        }
    }

    let mut files = Vec::new();
    for page in &site.pages {
        let rendered = render_page(site, page, opts);
        let rel = rel_file(&page.slug);
        let dest = safe_join(&root, &rel)?;
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(&dest, rendered.html.as_bytes())?;
        files.push(rel);
    }

    fs::write(root.join("sitemap.xml"), render_sitemap(site).as_bytes())?;
    files.push("sitemap.xml".into());

    let robots = format!(
        "User-agent: *\nAllow: /\nSitemap: {}/sitemap.xml\n",
        site.base_url.trim_end_matches('/')
    );
    fs::write(root.join("robots.txt"), robots.as_bytes())?;
    files.push("robots.txt".into());

    files.sort();
    Ok(WriteReport { files })
}
