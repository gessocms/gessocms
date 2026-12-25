//! Map an opened archive onto pages, media and collections, then write once.

use super::collections::{self, MappedCollection};
use super::css::{self, RuleIndex, MAX_RULES};
use super::html::{self, Element, MappedPage};
use super::report::{ImportedCollection, ImportedMedia, ImportedPage, Report, Warning, Warnings};
use super::zip::{self, Archive, Limits, ZipError};
use crate::http::{ApiError, AppState};
use axum::body::Bytes;
use gesso_core::content::{
    new_id, validate_id, validate_slug, ItemStatus, Page, Site, Target, MAX_NAME_LEN,
};
use gesso_db::audit;
use gesso_db::collections::MAX_PER_SITE;
use gesso_db::sessions::{Asked, SessionUser};
use gesso_db::Right;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    Zip(ZipError),
    Empty,
    /// There are pages, but a script writes them in the browser.
    Blank,
    Conflict,
    Duplicate(String),
    Invalid,
    NotFound,
    /// Others wrote for too long.
    Busy,
    /// Whoever sent it may not any more.
    Session(ApiError),
}

/// What to do about a project that is no page yet.
pub const BLANK: &str = "These pages are empty until a program writes them in the browser. \
Ask your builder for finished HTML pages, or open the site, save the page with your browser \
and import that file.";

impl From<collections::CollectionError> for ImportError {
    fn from(e: collections::CollectionError) -> Self {
        ImportError::Duplicate(e.message())
    }
}

impl From<ImportError> for ApiError {
    fn from(e: ImportError) -> Self {
        match e {
            ImportError::Zip(ZipError::TooLarge | ZipError::Bomb | ZipError::TooManyEntries) => {
                ApiError::payload_too_large()
            }
            ImportError::Zip(_) => ApiError::bad_request("invalid zip archive"),
            ImportError::Empty => ApiError::unprocessable("no html pages in the archive"),
            ImportError::Blank => ApiError::unprocessable(BLANK),
            ImportError::Session(e) => e,
            ImportError::Conflict => ApiError::conflict("slug already exists"),
            ImportError::Duplicate(_) => ApiError::conflict("duplicate slug"),
            ImportError::Invalid => ApiError::unprocessable("import could not be applied"),
            ImportError::NotFound => ApiError::not_found(),
            ImportError::Busy => ApiError::database_busy(),
        }
    }
}

struct Prepared {
    archive: Archive,
    html: Vec<(String, Element)>,
}

struct ParsedImport {
    archive: Archive,
    html: Vec<(String, Element)>,
    css_files: HashMap<String, RuleIndex>,
    collections: Vec<MappedCollection>,
    warnings: Warnings,
}

struct MappedImport {
    pages: Vec<Page>,
    /// Pages that only a script would have written.
    blank: usize,
    collections: Vec<MappedCollection>,
    warnings: Warnings,
}

pub async fn run(
    state: &AppState,
    zip_bytes: Bytes,
    site_id: Option<&str>,
    user: &SessionUser,
    ip: IpAddr,
) -> Result<Report, ImportError> {
    let prepared = tokio::task::spawn_blocking(move || prepare(zip_bytes))
        .await
        .map_err(|_| ImportError::Invalid)??;
    apply_prepared(state, prepared, site_id, user, ip).await
}

fn prepare(zip_bytes: Bytes) -> Result<Prepared, ImportError> {
    let mut archive = zip::open(&zip_bytes, Limits::default()).map_err(ImportError::Zip)?;
    archive.leave_top_folder();
    let html_paths: Vec<String> = archive
        .paths()
        .filter(|p| p.ends_with(".html") || p.ends_with(".htm"))
        .map(str::to_owned)
        .collect();
    if html_paths.is_empty() {
        return Err(ImportError::Empty);
    }
    let mut html = Vec::new();
    for path in html_paths {
        let Some(bytes) = archive.get(&path) else {
            continue;
        };
        let Ok(text) = std::str::from_utf8(bytes) else {
            continue;
        };
        html.push((path, html::parse_document(text)));
    }
    if html.is_empty() {
        return Err(ImportError::Empty);
    }
    Ok(Prepared { archive, html })
}

fn parse_styles_and_collections(
    prepared: Prepared,
    site_id: String,
) -> Result<ParsedImport, ImportError> {
    let mut warnings = Warnings::default();
    let mut budget = MAX_RULES;
    let mut css_files: HashMap<String, RuleIndex> = HashMap::new();
    for (path, bytes) in prepared.archive.iter() {
        if !path.ends_with(".css") {
            continue;
        }
        let Ok(text) = std::str::from_utf8(bytes) else {
            warnings.push(Warning::css(path, "not utf-8"));
            continue;
        };
        css_files.insert(
            path.to_owned(),
            css::parse_sheet(text, path, &mut warnings, &mut budget),
        );
    }
    let collections = collections::from_archive(&prepared.archive, &site_id, &mut warnings)?;
    Ok(ParsedImport {
        archive: prepared.archive,
        html: prepared.html,
        css_files,
        collections,
        warnings,
    })
}

fn map_pages(
    mut parsed: ParsedImport,
    media_urls: BTreeMap<String, String>,
    site_id: String,
) -> MappedImport {
    let slug_by_path: BTreeMap<String, String> = parsed
        .html
        .iter()
        .map(|(path, _)| (path.clone(), page_slug(path)))
        .collect();
    let mut pages = Vec::new();
    let mut blank = 0;
    let mut slugs = HashSet::new();
    for (path, root) in &parsed.html {
        let mut page_budget = MAX_RULES;
        let mut sheets = RuleIndex::default();
        for href in html::stylesheet_hrefs_from(root) {
            if html::is_remote(&href) {
                parsed
                    .warnings
                    .push(Warning::remote(path, format!("{href} (not fetched)")));
                continue;
            }
            if let Some(local) = html::resolve_local(path, &href) {
                if let Some(idx) = parsed.css_files.get(&local) {
                    sheets.extend_from(idx, &mut page_budget);
                }
            }
        }
        for sheet in html::inline_stylesheets_from(root) {
            let idx = css::parse_sheet(&sheet, path, &mut parsed.warnings, &mut page_budget);
            sheets.extend_from(&idx, &mut page_budget);
        }
        let mapped = html::map_parsed(
            path,
            root,
            &sheets,
            &media_urls,
            &slug_by_path,
            &mut parsed.warnings,
        );
        let MappedPage {
            title,
            tree,
            extras,
            is_blank,
        } = mapped;
        if is_blank {
            parsed
                .warnings
                .push(Warning::script(path, "the whole page"));
            blank += 1;
            continue;
        }
        let slug = page_slug(path);
        if !slugs.insert(slug.clone()) {
            parsed.warnings.push(Warning::asset(path, "duplicate slug"));
            continue;
        }
        if validate_slug(&slug, true).is_err() {
            parsed.warnings.push(Warning::asset(path, "invalid slug"));
            continue;
        }
        let page = Page {
            id: new_id(),
            site_id: site_id.clone(),
            slug,
            title: clip_title(&title),
            tree,
            seo: attach_extras(extras),
            updated_at: 0,
        };
        if page.validate().is_err() {
            parsed
                .warnings
                .push(Warning::asset(path, "page failed validation"));
            continue;
        }
        pages.push(page);
    }
    MappedImport {
        pages,
        blank,
        collections: parsed.collections,
        warnings: parsed.warnings,
    }
}

async fn apply_prepared(
    state: &AppState,
    prepared: Prepared,
    site_id: Option<&str>,
    user: &SessionUser,
    ip: IpAddr,
) -> Result<Report, ImportError> {
    let (site_id, create_site) = resolve_site_plan(&state.pool, site_id).await?;
    let site_for_cpu = site_id.clone();
    let parsed =
        tokio::task::spawn_blocking(move || parse_styles_and_collections(prepared, site_for_cpu))
            .await
            .map_err(|_| ImportError::Invalid)??;

    let planned_page_slugs: HashSet<String> =
        parsed.html.iter().map(|(p, _)| page_slug(p)).collect();
    if !create_site {
        let mut conn = state.pool.acquire().await.map_err(map_db)?;
        let page_slugs = gesso_db::pages::slugs_in(&mut conn, &site_id)
            .await
            .map_err(map_db)?;
        let collection_slugs = gesso_db::collections::slugs_in(&mut conn, &site_id)
            .await
            .map_err(map_db)?;
        if planned_page_slugs
            .iter()
            .any(|s| page_slugs.iter().any(|e| e == s))
            || parsed
                .collections
                .iter()
                .any(|c| collection_slugs.iter().any(|e| e == &c.collection.slug))
        {
            return Err(ImportError::Conflict);
        }
    }

    let ParsedImport {
        archive,
        html,
        css_files,
        collections,
        mut warnings,
    } = parsed;
    let media_map = ingest_images(state, &archive, &html, &user.user_id, &mut warnings).await;
    let parsed = ParsedImport {
        archive,
        html,
        css_files,
        collections,
        warnings,
    };
    let urls = media_map.urls.clone();
    let site_for_pages = site_id.clone();
    let mapped = tokio::task::spawn_blocking(move || map_pages(parsed, urls, site_for_pages))
        .await
        .map_err(|_| ImportError::Invalid)?;
    let mut collections = mapped.collections;
    let mut warnings = mapped.warnings;
    let pages = mapped.pages;
    if pages.is_empty() {
        crate::media::rollback_ingested(state, media_map.pending).await;
        return Err(match mapped.blank {
            0 => ImportError::Empty,
            _ => ImportError::Blank,
        });
    }
    match persist(
        &state.pool,
        &site_id,
        (user, &ip.to_string()),
        create_site,
        &pages,
        &mut collections,
        &media_map.pending,
        &mut warnings,
    )
    .await
    {
        Ok(()) => {}
        Err(e) => {
            crate::media::rollback_ingested(state, media_map.pending).await;
            return Err(e);
        }
    }
    let new = media_map.pending.iter().filter(|f| f.new_row().is_some());
    let new: Vec<String> = new.map(|f| f.row.id.clone()).collect();
    // Frees the locks of the files.
    crate::media::end_ingested(state, media_map.pending, true).await;
    let new: Vec<&str> = new.iter().map(String::as_str).collect();
    // The rest are drafts, and items of collections without pages.
    if crate::media::is_awaited(state, &new).await {
        crate::publish::owe(state).pay().await;
    }

    let warnings = warnings.finish();
    let report = Report {
        site_id: site_id.clone(),
        pages: pages
            .iter()
            .map(|p| ImportedPage {
                id: p.id.clone(),
                slug: p.slug.clone(),
                title: p.title.clone(),
            })
            .collect(),
        collections: collections
            .iter()
            .map(|c| ImportedCollection {
                id: c.collection.id.clone(),
                slug: c.collection.slug.clone(),
                name: c.collection.name.clone(),
                items: c.items.len(),
            })
            .collect(),
        media: media_map.imported,
        warnings,
    };
    audit_import(state, &user.user_id, ip, &report).await;
    Ok(report)
}

async fn audit_import(state: &AppState, user_id: &str, ip: IpAddr, report: &Report) {
    let detail = [
        audit::counted(report.pages.len(), "page"),
        audit::counted(report.collections.len(), "collection"),
        audit::counted(report.media.len(), "file"),
        audit::counted(report.warnings.len(), "warning"),
    ]
    .join(", ");
    let done = async {
        audit::record(
            &mut *gesso_db::turn(&state.pool).await?,
            "site.import",
            Some(user_id),
            Some(&report.site_id),
            Some(&ip.to_string()),
            Some(&detail),
        )
        .await
    };
    if let Err(e) = done.await {
        tracing::error!(error = %e, "audit write failed");
    }
}

struct MediaMap<'a> {
    urls: BTreeMap<String, String>,
    imported: Vec<ImportedMedia>,
    pending: Vec<crate::media::Ingested<'a>>,
}

async fn ingest_images<'a>(
    state: &'a AppState,
    archive: &Archive,
    html: &[(String, Element)],
    user_id: &str,
    warnings: &mut Warnings,
) -> MediaMap<'a> {
    let mut needed = HashSet::new();
    for (path, root) in html {
        for asset in html::local_assets_from(root, path) {
            needed.insert(asset);
        }
        for sheet in html::stylesheet_hrefs_from(root) {
            let local = html::resolve_local(path, &sheet);
            let css = local.and_then(|local| Some((archive.get(&local)?, local)));
            if let Some((css, local)) = css {
                // One that nobody drew with is not worth a warning.
                let known = css::pictures(&String::from_utf8_lossy(css), &local);
                needed.extend(known.into_iter().filter(|p| archive.get(p).is_some()));
            }
        }
    }
    let mut urls = BTreeMap::new();
    let mut imported = Vec::new();
    let mut pending = Vec::new();
    // Group by content hash, then ingest unique hashes in sorted order so
    // this task never re-locks a hash it already holds, and concurrent
    // imports acquire overlapping hashes in the same order.
    let mut by_hash: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in needed {
        let Some(bytes) = archive.get(&path) else {
            warnings.push(Warning::asset(&path, "missing file"));
            continue;
        };
        if bytes.is_empty() {
            warnings.push(Warning::asset(&path, "rejected by media pipeline"));
            continue;
        }
        let hash = crate::media::content_hash(bytes);
        by_hash.entry(hash).or_default().push(path);
    }
    for mut paths in by_hash.into_values() {
        paths.sort();
        let Some(name) = paths.first().cloned() else {
            continue;
        };
        let Some(bytes) = archive.get(&name) else {
            continue;
        };
        match crate::media::ingest_bytes(state, bytes, &name, "", user_id).await {
            Ok(ingested) => {
                let src = media_src(&ingested.row.id, &ingested.row.ext);
                for path in &paths {
                    urls.insert(path.clone(), src.clone());
                }
                imported.push(ImportedMedia {
                    id: ingested.row.id.clone(),
                    name: ingested.row.original_name.clone(),
                    src,
                });
                pending.push(ingested);
            }
            Err(_) => {
                for path in &paths {
                    warnings.push(Warning::asset(path, "rejected by media pipeline"));
                }
            }
        }
    }
    MediaMap {
        urls,
        imported,
        pending,
    }
}

fn media_src(id: &str, ext: &str) -> String {
    format!("/media/{id}.{ext}")
}

async fn resolve_site_plan(
    pool: &sqlx::SqlitePool,
    site_id: Option<&str>,
) -> Result<(String, bool), ImportError> {
    if let Some(id) = site_id {
        validate_id(id).map_err(|_| ImportError::Invalid)?;
        match gesso_db::sites::get(pool, id).await.map_err(map_db)? {
            Some(_) => Ok((id.to_owned(), false)),
            None => Err(ImportError::NotFound),
        }
    } else {
        let mut conn = pool.acquire().await.map_err(map_db)?;
        if let Some(id) = gesso_db::sites::first_id_in(&mut conn)
            .await
            .map_err(map_db)?
        {
            Ok((id, false))
        } else {
            Ok((new_id(), true))
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn persist(
    pool: &sqlx::SqlitePool,
    site_id: &str,
    (user, ip): (&SessionUser, &str),
    create_site: bool,
    pages: &[Page],
    collections: &mut Vec<MappedCollection>,
    pending_media: &[crate::media::Ingested<'_>],
    warnings: &mut Warnings,
) -> Result<(), ImportError> {
    let (user_id, right) = (user.user_id.as_str(), Right::of(user.access()));
    let mut tx = Asked::By(user).begin(pool).await.map_err(map_db)?;
    if create_site {
        gesso_db::sites::create_in(
            &mut tx,
            Site {
                id: site_id.to_owned(),
                name: "Site".into(),
                domain: "localhost".into(),
                settings: Map::new(),
                created_at: 0,
            },
        )
        .await
        .map_err(map_db)?;
    } else if gesso_db::sites::get_in(&mut tx, site_id)
        .await
        .map_err(map_db)?
        .is_none()
    {
        return Err(ImportError::NotFound);
    }
    let page_slugs = gesso_db::pages::slugs_in(&mut tx, site_id)
        .await
        .map_err(map_db)?;
    let collection_slugs = gesso_db::collections::slugs_in(&mut tx, site_id)
        .await
        .map_err(map_db)?;
    if pages
        .iter()
        .any(|p| page_slugs.iter().any(|s| s == &p.slug))
        || collections
            .iter()
            .any(|c| collection_slugs.iter().any(|s| s == &c.collection.slug))
    {
        return Err(ImportError::Conflict);
    }
    let existing = gesso_db::collections::count_in(&mut tx, site_id)
        .await
        .map_err(map_db)?;
    let room = (MAX_PER_SITE - existing).max(0) as usize;
    if collections.len() > room {
        warnings.push(Warning::collection(
            "",
            format!(
                "skipped {} collections over the per-site cap",
                collections.len() - room
            ),
        ));
        collections.truncate(room);
    }
    for item in pending_media {
        if let Some(new) = item.new_row() {
            gesso_db::media::insert_in(&mut tx, &new)
                .await
                .map_err(map_db)?;
        }
    }
    // An import cannot put items on a site that wants them approved first.
    let needs_approval = gesso_db::approvals::required(&mut tx, site_id)
        .await
        .map_err(map_db)?;
    if needs_approval && collections.iter().any(|c| !c.items.is_empty()) {
        warnings.push(Warning::collection(
            "",
            "items were imported as drafts because this site requires approval",
        ));
    }
    for mapped in collections.iter() {
        gesso_db::collections::create_in(&mut tx, mapped.collection.clone())
            .await
            .map_err(map_db)?;
        for field in &mapped.fields {
            gesso_db::collections::create_field_in(&mut tx, field.clone())
                .await
                .map_err(map_db)?;
        }
        for item in &mapped.items {
            let mut item = item.clone();
            if needs_approval {
                item.status = ItemStatus::Draft;
            }
            gesso_db::items::create_in(&mut tx, item)
                .await
                .map_err(map_db)?;
        }
    }
    for page in pages {
        gesso_db::pages::create_in(&mut tx, page.clone(), right)
            .await
            .map_err(map_db)?;
        gesso_db::approvals::note_editor(&mut tx, &Target::page(&page.id), user_id)
            .await
            .map_err(map_db)?;
        gesso_db::audit::record(
            &mut *tx,
            "page.create",
            Some(user_id),
            Some(&page.id),
            Some(ip),
            Some("import"),
        )
        .await
        .map_err(map_db)?;
    }
    tx.commit().await.map_err(map_db)?;
    Ok(())
}

fn map_db(err: impl Into<gesso_db::DbError>) -> ImportError {
    match err.into() {
        gesso_db::DbError::Conflict | gesso_db::DbError::Address(_) => ImportError::Conflict,
        gesso_db::DbError::NotFound => ImportError::NotFound,
        gesso_db::DbError::Busy => ImportError::Busy,
        e @ (gesso_db::DbError::SessionEnded
        | gesso_db::DbError::SessionWeak
        | gesso_db::DbError::SessionChanged) => ImportError::Session(e.into()),
        _ => ImportError::Invalid,
    }
}

fn attach_extras(extras: BTreeMap<String, Map<String, Value>>) -> Map<String, Value> {
    if extras.is_empty() {
        return Map::new();
    }
    let mut nodes = Map::new();
    for (id, props) in extras {
        nodes.insert(id, Value::Object(props));
    }
    let mut import = Map::new();
    import.insert("nodes".into(), Value::Object(nodes));
    let mut seo = Map::new();
    seo.insert("import".into(), Value::Object(import));
    seo
}

fn page_slug(path: &str) -> String {
    let mut p = path.to_owned();
    if let Some(stripped) = p.strip_suffix("/index.html") {
        p = stripped.to_owned();
    } else if let Some(stripped) = p.strip_suffix("/index.htm") {
        p = stripped.to_owned();
    } else if let Some(stripped) = p.strip_suffix(".html") {
        p = stripped.to_owned();
    } else if let Some(stripped) = p.strip_suffix(".htm") {
        p = stripped.to_owned();
    }
    if p.is_empty() || p == "index" {
        return String::new();
    }
    gesso_core::content::address::slugify(&p.replace('/', "-"))
}

fn clip_title(title: &str) -> String {
    let t = title.trim();
    if t.is_empty() {
        "Page".into()
    } else {
        t.chars().take(MAX_NAME_LEN).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_is_home_slug() {
        assert_eq!(page_slug("index.html"), "");
        assert_eq!(page_slug("about.html"), "about");
        assert_eq!(page_slug("blog/post.html"), "blog-post");
    }
}
