//! What a publish adds to the rendered pages so they can be served anywhere:
//! fonts, the page-view script, and the security policy.

use super::fonts;
use super::info::{Export, Info, FILE, GESSO};
use crate::appearance::Appearance;
use gesso_render::{
    modes_script, ExtensionRuntime, HeadAssets, MetricsTag, PageMeta, RenderSite, SitePolicy,
    MODES_SCRIPT,
};
use sha2::{Digest, Sha256};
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
    let metrics = if measured { script_name() } else { None };
    Ok(HeadAssets {
        font: media_dir
            .zip(appearance.hosted_font())
            .and_then(|(dir, css)| fonts::asset(dir, css)),
        analytics: appearance.analytics(),
        metrics: metrics.map(|name| MetricsTag {
            src: format!("/{SCRIPT_DIR}/{name}"),
            site: site_id.to_owned(),
        }),
    })
}

/// Name of the page-view script this build ships, by content hash.
fn script_name() -> Option<String> {
    let script = crate::editor_assets::metrics_script()?;
    let mut name = String::from("metrics-");
    for b in &Sha256::digest(&script)[..16] {
        let _ = write!(name, "{b:02x}");
    }
    Some(name + ".js")
}

/// The page-view script, `_headers`, and what this server has to know about
/// the site. The fonts [`head`] refers to are copied like other media.
pub(crate) fn files(
    site: &RenderSite,
    pages: &[PageMeta],
    extensions: &ExtensionRuntime,
) -> Result<Vec<(String, Vec<u8>)>, serde_json::Error> {
    let mut files = Vec::new();
    let policy = SitePolicy::for_site(site, pages, extensions);
    if let Some(tag) = &site.head.metrics {
        if let Some(script) = crate::editor_assets::metrics_script() {
            files.push((tag.src.trim_start_matches('/').to_owned(), script));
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
            tag: tag.unwrap_or_default(),
            headers: headers_file(&policy.exported()),
            forms,
        }
    });
    files.push((HEADERS.into(), headers_file(&policy.hosted()).into_bytes()));
    let info = serde_json::to_vec_pretty(&Info::new(policy.served(), export))?;
    files.push((FILE.into(), info));
    Ok(files)
}

/// Netlify and Cloudflare Pages read this file; the nginx and Caddy recipes in
/// the docs take the policy from it.
fn headers_file(csp: &str) -> String {
    format!(
        "/*\n  Content-Security-Policy: {csp}\n  X-Content-Type-Options: nosniff\n  Referrer-Policy: strict-origin-when-cross-origin\n  X-Frame-Options: DENY\n  Permissions-Policy: {}\n/media/*\n  Cache-Control: public, max-age=31536000, immutable\n",
        crate::http::PERMISSIONS,
    )
}
