//! Map an opened archive onto pages, media and collections, then write once.

use super::collections::{self, MappedCollection};
use super::css::{self, Rule};
use super::html::{self, MappedPage};
use super::report::{ImportedCollection, ImportedMedia, ImportedPage, Report, Warning};
use super::zip::{self, Archive, Limits, ZipError};
use crate::http::{ApiError, AppState};
use gesso_core::content::{new_id, validate_id, validate_slug, Page, Site, MAX_NAME_LEN};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::net::IpAddr;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportError {
    Zip(ZipError),
    Empty,
    Conflict,
    Invalid,
    NotFound,
}

impl From<ImportError> for ApiError {
    fn from(e: ImportError) -> Self {
        match e {
            ImportError::Zip(ZipError::TooLarge | ZipError::Bomb | ZipError::TooManyEntries) => {
                ApiError::payload_too_large()
            }
            ImportError::Zip(_) => ApiError::bad_request("invalid zip archive"),
            ImportError::Empty => ApiError::unprocessable("no html pages in the archive"),
            ImportError::Conflict => ApiError::conflict("slug already exists"),
            ImportError::Invalid => ApiError::unprocessable("import could not be applied"),
            ImportError::NotFound => ApiError::not_found(),
        }
    }
}

pub async fn run(
    state: &AppState,
    zip_bytes: &[u8],
    site_id: Option<&str>,
    user_id: &str,
    _ip: IpAddr,
) -> Result<Report, ImportError> {
    let archive = zip::open(zip_bytes, Limits::default()).map_err(ImportError::Zip)?;
    let html_paths: Vec<String> = archive
        .paths()
        .filter(|p| p.ends_with(".html") || p.ends_with(".htm"))
        .map(str::to_owned)
        .collect();
    if html_paths.is_empty() {
        return Err(ImportError::Empty);
    }

    let site_id = resolve_site(&state.pool, site_id).await?;
    let mut warnings = Vec::new();
    let sheets = load_sheets(&archive, &html_paths, &mut warnings);
    let media_map = ingest_images(state, &archive, &html_paths, user_id, &mut warnings).await;
    let mut pages = Vec::new();
    let mut slugs = HashSet::new();
    for path in &html_paths {
        let Some(bytes) = archive.get(path) else {
            continue;
        };
        let Ok(html) = std::str::from_utf8(bytes) else {
            warnings.push(Warning::asset(path, "not utf-8"));
            continue;
        };
        let mapped = html::map_page(path, html, &sheets, &media_map.urls, &mut warnings);
        let MappedPage {
            title,
            tree,
            extras,
        } = mapped;
        let slug = page_slug(path);
        if !slugs.insert(slug.clone()) {
            warnings.push(Warning::asset(path, "duplicate slug"));
            continue;
        }
        if validate_slug(&slug, true).is_err() {
            warnings.push(Warning::asset(path, "invalid slug"));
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
            warnings.push(Warning::asset(path, "page failed validation"));
            continue;
        }
        pages.push(page);
    }
    if pages.is_empty() {
        return Err(ImportError::Empty);
    }
    let collections = collections::from_archive(&archive, &site_id, &mut warnings);
    persist(&state.pool, &site_id, &pages, &collections).await?;
    Ok(Report {
        site_id,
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
    })
}

struct MediaMap {
    urls: BTreeMap<String, String>,
    imported: Vec<ImportedMedia>,
}

async fn ingest_images(
    state: &AppState,
    archive: &Archive,
    html_paths: &[String],
    user_id: &str,
    warnings: &mut Vec<Warning>,
) -> MediaMap {
    let mut needed = HashSet::new();
    for path in html_paths {
        let Some(bytes) = archive.get(path) else {
            continue;
        };
        let Ok(html) = std::str::from_utf8(bytes) else {
            continue;
        };
        for asset in html::local_assets(path, html) {
            needed.insert(asset);
        }
    }
    let mut urls = BTreeMap::new();
    let mut imported = Vec::new();
    for path in needed {
        let Some(bytes) = archive.get(&path) else {
            warnings.push(Warning::asset(&path, "missing file"));
            continue;
        };
        match crate::media::ingest_bytes(state, bytes, &path, "", user_id).await {
            Ok(row) => {
                let src = media_src(&row.id, &row.ext);
                urls.insert(path.clone(), src.clone());
                imported.push(ImportedMedia {
                    id: row.id,
                    name: row.original_name,
                    src,
                });
            }
            Err(_) => warnings.push(Warning::asset(&path, "rejected by media pipeline")),
        }
    }
    MediaMap { urls, imported }
}

fn media_src(id: &str, ext: &str) -> String {
    format!("/media/{id}.{ext}")
}

fn load_sheets(archive: &Archive, html_paths: &[String], warnings: &mut Vec<Warning>) -> Vec<Rule> {
    let mut rules = Vec::new();
    for (path, bytes) in archive.iter() {
        if !path.ends_with(".css") {
            continue;
        }
        let Ok(text) = std::str::from_utf8(bytes) else {
            warnings.push(Warning::css(path, "not utf-8"));
            continue;
        };
        rules.extend(css::parse_sheet(text, path, warnings));
    }
    for path in html_paths {
        let Some(bytes) = archive.get(path) else {
            continue;
        };
        let Ok(html) = std::str::from_utf8(bytes) else {
            continue;
        };
        for href in html::stylesheet_hrefs(html) {
            if html::is_remote(&href) {
                warnings.push(Warning::remote(
                    path,
                    super::egress::remote_skip_detail(&href),
                ));
                continue;
            }
            if let Some(local) = html::resolve_local(path, &href) {
                if let Some(bytes) = archive.get(&local) {
                    if let Ok(text) = std::str::from_utf8(bytes) {
                        rules.extend(css::parse_sheet(text, &local, warnings));
                    }
                }
            }
        }
        for sheet in html::inline_stylesheets(html) {
            rules.extend(css::parse_sheet(&sheet, path, warnings));
        }
    }
    rules
}

async fn resolve_site(
    pool: &sqlx::SqlitePool,
    site_id: Option<&str>,
) -> Result<String, ImportError> {
    if let Some(id) = site_id {
        validate_id(id).map_err(|_| ImportError::Invalid)?;
        match gesso_db::sites::get(pool, id)
            .await
            .map_err(|_| ImportError::Invalid)?
        {
            Some(_) => Ok(id.to_owned()),
            None => Err(ImportError::NotFound),
        }
    } else {
        let listed = gesso_db::sites::list(pool)
            .await
            .map_err(|_| ImportError::Invalid)?;
        if let Some(site) = listed.into_iter().next() {
            Ok(site.id)
        } else {
            let site = gesso_db::sites::create(
                pool,
                Site {
                    id: new_id(),
                    name: "Site".into(),
                    domain: "localhost".into(),
                    settings: Map::new(),
                    created_at: 0,
                },
            )
            .await
            .map_err(|_| ImportError::Invalid)?;
            Ok(site.id)
        }
    }
}

async fn persist(
    pool: &sqlx::SqlitePool,
    site_id: &str,
    pages: &[Page],
    collections: &[MappedCollection],
) -> Result<(), ImportError> {
    let mut tx = gesso_db::begin_immediate(pool)
        .await
        .map_err(|_| ImportError::Invalid)?;
    let page_slugs = gesso_db::pages::slugs_in(&mut tx, site_id)
        .await
        .map_err(|_| ImportError::Invalid)?;
    let collection_slugs = gesso_db::collections::slugs_in(&mut tx, site_id)
        .await
        .map_err(|_| ImportError::Invalid)?;
    if pages
        .iter()
        .any(|p| page_slugs.iter().any(|s| s == &p.slug))
        || collections
            .iter()
            .any(|c| collection_slugs.iter().any(|s| s == &c.collection.slug))
    {
        return Err(ImportError::Conflict);
    }
    for mapped in collections {
        gesso_db::collections::create_in(&mut tx, mapped.collection.clone())
            .await
            .map_err(map_db)?;
        for field in &mapped.fields {
            gesso_db::collections::create_field_in(&mut tx, field.clone())
                .await
                .map_err(map_db)?;
        }
        for item in &mapped.items {
            gesso_db::items::create_in(&mut tx, item.clone())
                .await
                .map_err(map_db)?;
        }
    }
    for page in pages {
        gesso_db::pages::create_in(&mut tx, page.clone())
            .await
            .map_err(map_db)?;
    }
    tx.commit().await.map_err(|_| ImportError::Invalid)?;
    Ok(())
}

fn map_db(err: gesso_db::DbError) -> ImportError {
    match err {
        gesso_db::DbError::Conflict => ImportError::Conflict,
        gesso_db::DbError::NotFound => ImportError::NotFound,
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
    collections::slugify(&p.replace('/', "-"))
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
