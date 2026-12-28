//! What a publish adds to the rendered pages so they can be served anywhere:
//! fonts, the page-view script, and the security policy.

use super::fonts;
use super::info::{Export, Info, FILE, GESSO};
use crate::appearance::Appearance;
use crate::editor_assets::{finder_script, metrics_script, search_script};
use gesso_render::{
    embeds_on, modes_script, ExtensionRuntime, HeadAssets, MetricsTag, PageMeta, RenderSite,
    SitePolicy, MODES_SCRIPT,
};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::Path;

pub(crate) const HEADERS: &str = "_headers";
const SCRIPT_DIR: &str = "media/gesso";

/// Fonts and scripts for the site's `<head>`.
pub(crate) async fn head(
    pool: &sqlx::SqlitePool,
    site_id: &str,
    appearance: &Appearance,
    media_dir: Option<&Path>,
) -> Result<HeadAssets, gesso_db::DbError> {
    let measured: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM metric_sites WHERE site_id=?)")
            .bind(site_id)
            .fetch_one(pool)
            .await?;
    let metrics = if measured {
        metrics_script().map(|script| script_name("metrics", &script))
    } else {
        None
    };
    Ok(HeadAssets {
        font: media_dir
            .zip(appearance.hosted_font())
            .and_then(|(dir, css)| fonts::asset(dir, css)),
        analytics: appearance.analytics(),
        metrics: metrics.map(|name| MetricsTag {
            src: name,
            site: site_id.to_owned(),
        }),
        search: search_src(""),
        finder: None,
    })
}

/// Address of the script behind the search boxes of one language.
pub(crate) fn search_src(folder: &str) -> Option<String> {
    search_script(folder).map(|script| script_name("search", &script))
}

/// Address of the script that finds a location.
pub(crate) fn finder_src() -> Option<String> {
    finder_script().map(|script| script_name("finder", &script))
}

/// Address of a script this build ships, by content hash.
fn script_name(what: &str, script: &[u8]) -> String {
    let mut name = format!("/{SCRIPT_DIR}/{what}-");
    for b in &Sha256::digest(script)[..16] {
        let _ = write!(name, "{b:02x}");
    }
    name + ".js"
}

/// The scripts for page views and for searching, `_headers`, and what this server has to know about
/// the site. The fonts [`head`] refers to are copied like other media.
pub(crate) fn files(
    site: &RenderSite,
    pages: &[PageMeta],
    extensions: &ExtensionRuntime,
) -> Result<Vec<(String, Vec<u8>)>, serde_json::Error> {
    let mut files = Vec::new();
    let policy = SitePolicy::for_site(site, pages, extensions);
    let asks = policy.asks_position();
    if let Some(tag) = &site.head.metrics {
        if let Some(script) = metrics_script() {
            files.push((tag.src.trim_start_matches('/').to_owned(), script));
        }
    }
    let searched = pages.iter().filter(|page| page.outside.search);
    let searched = searched.filter(|_| site.head.search.is_some());
    let folders: BTreeSet<&str> = searched
        .map(|page| site.language_at(&page.slug).map_or("", |own| &*own.folder))
        .collect();
    for script in folders.into_iter().filter_map(search_script) {
        let name = script_name("search", &script);
        files.push((name.trim_start_matches('/').to_owned(), script));
    }
    let finds = pages.iter().any(|page| page.outside.finds.is_some());
    if let Some(name) = site.head.finder.as_ref().filter(|_| finds) {
        if let Some(script) = finder_script() {
            files.push((name.trim_start_matches('/').to_owned(), script));
        }
    }
    if let Some(path) = modes_script(&site.shell) {
        let script = MODES_SCRIPT.as_bytes().to_vec();
        files.push((path.trim_start_matches('/').to_owned(), script));
    }
    let tag = site.head.metrics.as_ref().map(MetricsTag::html);
    let forms = pages.iter().any(|page| page.outside.form);
    let export = (tag.is_some() || forms).then(|| {
        let policy = match forms {
            true => policy.clone().with_form_host(GESSO),
            false => policy.clone(),
        };
        Export {
            headers: headers_file(&policy.exported(), asks),
            forms,
            counted: (tag.is_some()).then(|| headers_file(&policy.counted_at(GESSO), asks)),
            tag: tag.unwrap_or_default(),
        }
    });
    files.push((
        HEADERS.into(),
        headers_file(&policy.hosted(), asks).into_bytes(),
    ));
    let mut info = Info::new(policy.served(), export, asks);
    if policy.runs_outside_code() {
        let mut closed = site.emptied();
        closed.code.hosts.clear();
        info.beside_editor = Some(SitePolicy::for_site(&closed, pages, extensions).served());
    }
    for embed in embeds_on(site, pages) {
        if embed.is_file() {
            files.push((embed.file(), embed.document(&site.lang).into_bytes()));
            info.framed.insert(embed.file(), embed.policy());
        }
    }
    let info = serde_json::to_vec_pretty(&info)?;
    files.push((FILE.into(), info));
    Ok(files)
}

/// Netlify and Cloudflare Pages read this file; the nginx and Caddy recipes in
/// the docs take the policy from it.
fn headers_file(csp: &str, asks: bool) -> String {
    format!(
        "/*\n  Content-Security-Policy: {csp}\n  X-Content-Type-Options: nosniff\n  Referrer-Policy: strict-origin-when-cross-origin\n  X-Frame-Options: DENY\n  Permissions-Policy: {}\n/media/*\n  Cache-Control: public, max-age=31536000, immutable\n",
        crate::http::permissions(asks),
    )
}
