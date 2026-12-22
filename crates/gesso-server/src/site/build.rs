//! What a publish adds to the rendered pages so they can be served anywhere:
//! fonts, the page-view script, and the security policy.

use super::fonts;
use super::info::{Export, Info, FILE};
use crate::appearance::Appearance;
use crate::publish::out_dir::write_new;
use crate::publish::PublishError;
use gesso_render::{ExtensionRuntime, FontCss, HeadAssets, MetricsTag, RenderSite, SitePolicy};
use sha2::{Digest, Sha256};
use std::fmt::Write;
use std::fs;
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

/// Write everything [`head`] refers to, plus `_headers`. Returns the new
/// files that belong to the site.
pub(crate) fn write(
    dir: &Path,
    site: &RenderSite,
    extensions: &ExtensionRuntime,
    media_dir: Option<&Path>,
) -> Result<Vec<String>, PublishError> {
    let mut files = Vec::new();
    let mut put = |rel: String, bytes: &[u8]| -> Result<(), PublishError> {
        let path = dir.join(&rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        write_new(&path, bytes)?;
        files.push(rel);
        Ok(())
    };
    if let Some((font, media)) = site.head.font.as_ref().zip(media_dir) {
        let css = match &font.css {
            FontCss::Inline(css) => css.clone(),
            FontCss::File(href) => {
                let rel = href.trim_start_matches('/');
                let css = fonts::read(media, href)?;
                put(rel.to_owned(), &css)?;
                String::from_utf8_lossy(&css).into_owned()
            }
        };
        for href in fonts::files_in(&css) {
            put(
                href.trim_start_matches('/').to_owned(),
                &fonts::read(media, href)?,
            )?;
        }
    }
    let policy = SitePolicy::for_site(site, extensions);
    let mut export = None;
    if let Some(tag) = &site.head.metrics {
        if let Some(script) = crate::editor_assets::metrics_script() {
            put(tag.src.trim_start_matches('/').to_owned(), &script)?;
        }
        export = Some(Export {
            tag: tag.html(),
            headers: headers_file(&policy.exported()),
        });
    }
    put(HEADERS.into(), headers_file(&policy.hosted()).as_bytes())?;
    let info = serde_json::to_vec_pretty(&Info::new(policy.served(), export))
        .map_err(|e| PublishError::OutDir(format!("site info: {e}")))?;
    write_new(&dir.join(FILE), &info)?;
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
