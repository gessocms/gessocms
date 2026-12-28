//! From the files of a folder to the bundle.

use super::site::{File, Generator, Site};
use super::text::{to_html, without_templates, Names};
use crate::import::migrate::assets::Assets;
use crate::import::migrate::build::{some, Budget, Parts};
use crate::import::migrate::bundle::*;
use crate::import::migrate::notes::{NoteKind, Origin};
use crate::import::migrate::slug::{is_path, slugify, Taken};
use crate::import::migrate::table::{self, columns, path_of, Keyed, Row, Table};
use crate::import::migrate::{infer, markup, richtext, Limits, ParseError};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use url::Url;

pub fn convert(
    site: Site,
    files: Vec<File>,
    limits: &Limits,
    budget: &mut Budget,
    mut assets: Assets,
) -> Result<ImportBundle, ParseError> {
    let mut parts = Parts::new(Format::Markdown);
    let address = site
        .text(&["baseurl", "url", "site"])
        .filter(|u| infer::is_url(u));
    if assets.site().is_none() {
        let url = address.and_then(|a| Url::parse(&a).ok());
        assets.set_site(url);
    }
    let params = |key: &str| site.config.get("params")?.get(key)?.as_str().and_then(some);
    parts.site = SiteInfo {
        title: site.text(&["title", "name"]).unwrap_or_default(),
        description: site
            .text(&["description", "tagline"])
            .or_else(|| params("description"))
            .unwrap_or_default(),
        url: assets
            .site()
            .map(|u| u.as_str().trim_end_matches('/').to_owned()),
        language: site.text(&["languagecode", "locale", "lang", "defaultcontentlanguage"]),
    };

    // Addresses first: files link to each other.
    let mut names = Names::default();
    let mut addresses = Vec::with_capacity(files.len());
    for file in &files {
        let address = site.address(file);
        if let Some(address) = &address {
            let path = file.path.to_lowercase();
            if file.is_index {
                // A link may name the folder instead of the file in it.
                let dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
                assets.files().pages.insert(dir.to_owned(), address.clone());
            }
            assets.files().pages.insert(path, address.clone());
            let name = file.path.rsplit('/').next().unwrap_or("");
            let full = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
            for name in [full, file.name()] {
                names
                    .by_name
                    .entry(name.to_lowercase())
                    .or_insert_with(|| address.clone());
            }
        }
        addresses.push(address);
    }

    // The first folder decides whether files are entries or pages.
    let mut folders: BTreeMap<&str, Vec<&File>> = BTreeMap::new();
    for file in files
        .iter()
        .filter(|f| !f.dirs.is_empty() && !f.is_section && !f.is_page)
    {
        folders.entry(&file.dirs[0]).or_default().push(file);
    }
    let collections: Vec<String> = folders
        .into_iter()
        .filter(|(folder, files)| site.is_collection(folder, files))
        .map(|(folder, _)| folder.to_owned())
        .collect();

    let mut tables: BTreeMap<String, Vec<Keyed>> = BTreeMap::new();
    let mut pages = Vec::new();
    for (mut file, address) in files.into_iter().zip(addresses) {
        let folder = file
            .dirs
            .first()
            .filter(|d| collections.contains(d) && !file.is_page)
            .cloned();
        let is_entry =
            folder.is_some() && !(file.is_section || (file.is_index && file.dirs.len() == 1));
        assets.begin(
            Origin {
                collection: folder
                    .as_deref()
                    .filter(|_| is_entry)
                    .map(slugify)
                    .unwrap_or_default(),
                id: file.path.clone(),
                title: file.text(&["title"]).unwrap_or_else(|| file.path.clone()),
            },
            address.as_deref(),
        );
        let text = without_templates(&file.body, &names, &mut assets);
        let html = to_html(&text);
        let dir = file
            .path
            .rsplit_once('/')
            .map_or("", |(dir, _)| dir)
            .to_owned();
        match folder.filter(|_| is_entry) {
            Some(folder) => {
                let title = file.text(&["title"]).or_else(|| first_heading(&html));
                let row = Row {
                    title: title
                        .or_else(|| Some(crate::import::migrate::build::label(file.name()))),
                    slug: file
                        .text(&["slug"])
                        .or_else(|| Some(file.name().to_owned())),
                    published: file.date(),
                    is_draft: file.draft_folder,
                    id: std::mem::take(&mut file.path),
                    body: Some(html),
                    address,
                    dir,
                    cells: Vec::new(),
                };
                let front = settings(std::mem::take(&mut file.front));
                tables.entry(folder).or_default().push((row, front));
            }
            None => pages.push((file, html, address, dir)),
        }
    }

    let tables = tables
        .into_iter()
        .map(|(folder, rows)| {
            let (names, rows) = columns(rows, 1000);
            Table {
                kind: match Site::is_articles(&folder) {
                    true => CollectionKind::Posts,
                    false => CollectionKind::Other,
                },
                name: crate::import::migrate::build::label(&folder),
                names,
                rows,
                status: Status::Published,
                folder: None,
            }
        })
        .collect();
    table::convert(tables, &mut parts, limits, budget, &mut assets)?;
    if site.generator == Generator::Hugo {
        for collection in &mut parts.collections {
            if collection.kind == CollectionKind::Terms {
                for item in &mut collection.items {
                    item.old_address = Some(format!("/{}/{}/", collection.key, item.slug));
                }
            }
        }
    }
    make_pages(pages, &mut parts, &mut assets);
    parts.menus = menus(&site, &parts, &mut assets);
    parts.finish(assets)
}

/// Settings without those that only steer the old theme.
fn settings(front: Map<String, Value>) -> Map<String, Value> {
    let unused = [
        "layout",
        "type",
        "url",
        "permalink",
        "weight",
        "menu",
        "menus",
        "outputs",
        "sitemap",
        "toc",
        "showtoc",
        "comments",
        "math",
        "eleventynavigation",
        "eleventyexcludefromcollections",
        "templateenginoverride",
        "pagination",
        "resources",
        "cascade",
        "build",
        "_build",
        "markup",
        "published",
        "parent",
        "nav_order",
        "sidebar",
        "classes",
    ];
    front
        .into_iter()
        .filter(|(k, v)| {
            let key = k.to_lowercase();
            // `published: false` hides a post; every other use is a date.
            !unused.contains(&key.as_str()) || (key == "published" && !v.is_null())
        })
        .collect()
}

fn first_heading(html: &str) -> Option<String> {
    let rest = html.trim_start().strip_prefix("<h1")?;
    let (_, rest) = rest.split_once('>')?;
    some(&markup::plain(rest.split_once("</h1>")?.0))
}

fn make_pages(
    files: Vec<(File, String, Option<String>, String)>,
    parts: &mut Parts,
    assets: &mut Assets,
) {
    let mut taken = Taken::default();
    for (file, html, address, dir) in files {
        let title = file
            .text(&["title"])
            .or_else(|| first_heading(&html))
            .unwrap_or_else(|| crate::import::migrate::build::label(file.name()));
        let title = match title.is_empty() {
            true => "Home".to_owned(),
            false => title,
        };
        assets.begin(
            Origin {
                collection: String::new(),
                id: file.path.clone(),
                title: title.clone(),
            },
            address.as_deref(),
        );
        assets.files().dir = dir;
        // The address already is the tree; only its spelling may change.
        let wanted: Vec<String> = address
            .as_deref()
            .unwrap_or(file.name())
            .trim_matches('/')
            .split('/')
            .map(|s| slugify(s.trim_end_matches(".html")))
            .filter(|s| !s.is_empty())
            .collect();
        let wanted = wanted.join("/");
        let path = match wanted.is_empty() || is_path(&wanted) {
            true => taken.unique(&wanted),
            false => {
                assets.note(
                    NoteKind::Address,
                    "depth",
                    "The page was nested too deep. It moves to the top level.",
                );
                let last = wanted.rsplit('/').next().unwrap_or("page");
                taken.unique(last)
            }
        };
        let is_draft = file.draft_folder
            || file.get(&["draft"]).and_then(Value::as_bool) == Some(true)
            || file.get(&["published"]).and_then(Value::as_bool) == Some(false);
        let status = match is_draft {
            true => Status::Draft,
            false => Status::Published,
        };
        let body = richtext::clean(
            &html,
            richtext::Options {
                titles: true,
                autop: false,
            },
            assets,
        );
        let body = table::without_title(body, &title);
        let alias = file.get(&["aliases", "redirect_from"]).cloned();
        for from in table::list(&alias.unwrap_or_default())
            .iter()
            .filter_map(|a| path_of(a))
        {
            parts.redirects.push(Redirect {
                from,
                to: Target::Page(path.clone()),
            });
        }
        for key in file.front.keys().filter(|k| !table::is_known(k)) {
            let left = settings([(key.clone(), Value::Bool(true))].into_iter().collect());
            if !left.is_empty() {
                assets.note(
                    NoteKind::Field,
                    key,
                    "Pages have no custom fields. The value stays in the file.",
                );
            }
        }
        let image = file
            .text(&["image", "featured_image", "cover", "heroImage", "thumbnail"])
            .and_then(|i| assets.media_ref(&i, ""));
        parts.pages.push(BundlePage {
            layout: None,
            path,
            title,
            status,
            dates: Dates {
                created: file.date(),
                updated: file.moment(&["lastmod", "updated", "last_modified_at", "updatedDate"]),
                published: file.date(),
                scheduled: None,
            },
            author: None,
            seo: SeoFields {
                title: file.text(&["seo_title", "meta_title", "seoTitle", "metaTitle"]),
                description: file.text(&["description", "meta_description", "summary"]),
                ..SeoFields::default()
            },
            body,
            image,
            old_address: address.filter(|_| status == Status::Published),
            position: file
                .get(&["weight", "nav_order", "order"])
                .and_then(Value::as_i64)
                .unwrap_or(0),
            comments: 0,
            id: file.path,
        });
    }
}

/// Hugo names its menus in the site's settings.
fn menus(site: &Site, parts: &Parts, assets: &mut Assets) -> Vec<Menu> {
    let config = site.config.get("menu").or_else(|| site.config.get("menus"));
    let Some(Value::Object(menus)) = config else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, entries) in menus {
        let mut entries: Vec<&Value> = entries.as_array().into_iter().flatten().take(200).collect();
        entries.sort_by_key(|e| e.get("weight").and_then(Value::as_i64).unwrap_or(0));
        let items: Vec<MenuItem> = entries
            .into_iter()
            .filter_map(|e| {
                let text = |k: &str| e.get(k).and_then(Value::as_str);
                let href = assets.link(text("url").or_else(|| text("pageRef"))?)?;
                let path = href.trim_matches('/');
                let page = parts
                    .pages
                    .iter()
                    .find(|p| href.starts_with('/') && p.path == path);
                Some(MenuItem {
                    label: text("name").unwrap_or(&href).to_owned(),
                    target: match page {
                        Some(page) => Target::Page(page.path.clone()),
                        None => Target::Url(href.clone()),
                    },
                    children: Vec::new(),
                })
            })
            .collect();
        if !items.is_empty() {
            out.push(Menu {
                name: crate::import::migrate::build::label(name),
                items,
            });
        }
    }
    out
}
