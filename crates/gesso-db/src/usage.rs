//! Where a media file or a collection is used. Every check before a deletion,
//! the "used on" list and the "unused" filter ask here, so they agree.

use crate::targets::item_title;
use crate::DbError;
use futures_util::TryStreamExt;
use gesso_core::content::{is_address, is_part_slug};
use gesso_core::design::variables;
use serde::Serialize;
use serde_json::Value;
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet, HashSet};

mod files;

pub use files::{all_shown, is_live, last_look, next_unread, shown, LastLook, Read};

/// What to look for.
#[derive(Debug, Clone, Copy)]
pub enum Target<'a> {
    /// A media id, in an address or in an image field of an item.
    Media(&'a str),
    Collection {
        site: &'a str,
        slug: &'a str,
    },
    /// A name of the theme, like `--site-c-sand`.
    Variable {
        site: &'a str,
        variable: &'a str,
    },
    /// A shared part, by its id.
    Part {
        site: &'a str,
        id: &'a str,
    },
    /// A text or button style, by its id.
    Look {
        site: &'a str,
        look: &'a str,
    },
    /// A block style, by its id.
    Class {
        site: &'a str,
        class: &'a str,
    },
    /// A block that an add-on brings, as `add-on/block`, or all of them as
    /// `add-on/`.
    Addon {
        site: &'a str,
        block: &'a str,
    },
}

/// One thing that uses the target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// `page`, `part` for a shared part, `item`, `header`, `footer`, `component`, `favicon`, `appearance`,
    /// `form`, `plugin`, `site`, `field`, `captions` for a video of the library
    /// that shows the file, `page_template` for a page saved to start others
    /// from, or `review` for a change that waits for one.
    pub kind: &'static str,
    /// Of the page, item, field, form, plugin, video or review. The site for
    /// the rest.
    pub id: String,
    /// Empty for a video: all sites share the library.
    pub site_id: String,
    pub title: String,
    /// `None` for a template: it has no address.
    pub slug: Option<String>,
    /// Of an item, a field or an item template.
    pub collection: Option<Owner>,
    /// The working copy uses it.
    pub draft: bool,
    /// Visitors get it.
    pub live: bool,
    pub trashed: bool,
}

/// A collection, by its id and name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub id: String,
    pub name: String,
}

impl Place {
    /// For a sentence such as "It is used in …".
    pub fn name(&self) -> String {
        let title = if self.title.trim().is_empty() {
            "Untitled"
        } else {
            &self.title
        };
        match self.kind {
            "field" => {
                let owner = self.collection.as_ref().map_or("", |c| c.name.as_str());
                format!("the field \"{title}\" of \"{owner}\"")
            }
            "part" if self.trashed => format!("the shared part \"{title}\" in the trash"),
            "part" => format!("the shared part \"{title}\""),
            "page" if self.collection.is_some() => format!("the template \"{title}\""),
            "item" if self.trashed => format!("the item \"{title}\" in the trash"),
            "page" if self.trashed => format!("the page \"{title}\" in the trash"),
            "page" => format!("the page \"{title}\""),
            "header" => "the site header".into(),
            "footer" => "the site footer".into(),
            "component" => format!("the saved component \"{title}\""),
            "favicon" => "the site icon".into(),
            "appearance" | "site" => "the site settings".into(),
            "page_template" => format!("the saved template \"{title}\""),
            "review" => format!("a change that waits for review: {title}"),
            "location_change" => format!("the change for many locations \"{title}\""),
            "captions" => format!("the captions of \"{title}\""),
            kind => format!("the {kind} \"{title}\""),
        }
    }
}

#[derive(Debug, Default)]
pub struct Usage {
    pub places: Vec<Place>,
    /// Pages and items of which a saved version uses it. Restoring one would show a gap.
    /// Counted for a file only.
    pub versions: usize,
}

impl Usage {
    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// Sites whose visitors get it.
    pub fn live_sites(&self) -> BTreeSet<&str> {
        let live = self.places.iter().filter(|place| place.live);
        live.map(|place| place.site_id.as_str()).collect()
    }

    /// Pages, templates and shared parts: what is edited like a page.
    pub fn pages(&self) -> impl Iterator<Item = &Place> {
        (self.places.iter()).filter(|place| matches!(place.kind, "page" | "part"))
    }

    /// "the site header, the page "About" and 3 more".
    pub fn summary(&self) -> String {
        const NAMED: usize = 4;
        let mut names: Vec<String> = self.places.iter().map(Place::name).collect();
        names.dedup();
        let more = names.len().saturating_sub(NAMED);
        if more > 0 {
            names.truncate(NAMED);
            names.push(format!("{more} more"));
        }
        match names.split_last() {
            Some((last, [])) => last.clone(),
            Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
            None => String::new(),
        }
    }
}

/// Every stored text that can name a file or a collection. A new column that
/// can belongs in this list. What a plan holds counts as a draft: it goes online
/// whatever the draft says by then.
///
/// `own` is the document that a text belongs to. A change of any of them has to
/// be noted by a trigger, see [`files`].
fn documents(which: Which) -> String {
    let (items, versions) = match which {
        Which::All => ("", VERSIONS),
        Which::Now => ("", ""),
        Which::Keyed => (KEYED, ""),
    };
    format!("{PAGES}{ITEMS}{items}{OTHERS}{versions}")
}

/// Which of the [`documents`] to read.
#[derive(Clone, Copy)]
enum Which {
    All,
    /// Without the saved versions.
    Now,
    /// Without the saved versions and the items that cannot say anything under
    /// the key `?4`.
    Keyed,
}

/// An item has a value for each field of its collection. Only in these two types
/// somebody else chooses the keys. The settings for search engines have keys of
/// their own, and none of them names anything of the site.
const KEYED: &str = "
     WHERE i.collection_id IN
           (SELECT collection_id FROM fields WHERE key = ?4 OR type IN ('json', 'repeater'))";

const PAGES: &str = "
    SELECT 'page' AS kind, id, site_id, title, slug, deleted_at IS NOT NULL AS trashed,
           0 AS live, tree_json AS body, id AS own FROM pages
    UNION ALL SELECT 'page', id, site_id, title, slug, deleted_at IS NOT NULL, 0, seo_json, id
      FROM pages
    UNION ALL SELECT 'page', id, site_id, title, slug, 0, 1, published_tree_json, id
      FROM pages WHERE published_at IS NOT NULL
    UNION ALL SELECT 'page', id, site_id, title, slug, 0, 1, published_seo_json, id
      FROM pages WHERE published_at IS NOT NULL";

const ITEMS: &str = concat!(
    "
    UNION ALL SELECT 'item', i.id, c.site_id, ",
    item_title!(),
    ", i.slug, i.deleted_at IS NOT NULL, b.live, b.body, i.id
      FROM items i JOIN collections c ON c.id = i.collection_id
      JOIN (SELECT id AS item, 0 AS live, data_json AS body FROM items
            UNION ALL SELECT id, 0, seo_json FROM items
            UNION ALL SELECT id, 1, published_data_json FROM items WHERE published_at IS NOT NULL
            UNION ALL SELECT id, 1, published_seo_json FROM items WHERE published_at IS NOT NULL
           ) b ON b.item = i.id"
);

const OTHERS: &str = concat!(
    "
    UNION ALL SELECT 'page', p.id, p.site_id, p.title, p.slug, p.deleted_at IS NOT NULL, 0,
           s.snapshot_json, p.id
      FROM schedules s JOIN pages p ON p.id = s.target_id WHERE s.status = 'pending'
    UNION ALL SELECT 'item', i.id, c.site_id, ",
    item_title!(),
    ", i.slug, i.deleted_at IS NOT NULL, 0, s.snapshot_json, i.id
      FROM schedules s JOIN items i ON i.id = s.target_id
      JOIN collections c ON c.id = i.collection_id WHERE s.status = 'pending'
    UNION ALL SELECT 'location_change', id, site_id, title, NULL, 0, 1, act, id FROM location_changes
      WHERE back_at IS NULL
    UNION ALL SELECT 'page', p.id, p.site_id, t.title, p.slug, p.deleted_at IS NOT NULL, 1, b.body, p.id
      FROM location_trials t JOIN pages p ON p.id = t.page_id
      JOIN (SELECT collection_id AS trial, tree_json AS body FROM location_trials
            UNION ALL SELECT collection_id, seo_json FROM location_trials
           ) b ON b.trial = t.collection_id
    UNION ALL SELECT 'field', f.id, c.site_id, f.name, NULL, 0, 0, f.options_json, f.id
      FROM fields f JOIN collections c ON c.id = f.collection_id
    UNION ALL SELECT 'appearance', site_id, site_id, '', NULL, 0, 1, document, site_id
      FROM site_appearance
    UNION ALL SELECT 'site', id, id, name, NULL, 0, 1, settings_json, id FROM sites
    UNION ALL SELECT 'form', id, site_id, title, NULL, 0, active, fields, id FROM forms
    UNION ALL SELECT 'plugin', extension_id, site_id, extension_id, NULL, 0, enabled, config_json,
           extension_id
      FROM site_extensions
    UNION ALL SELECT 'review', id, site_id, title, NULL, 0, 0, json_extract(payload, '$.after'),
           id
      FROM review_requests WHERE status = 'pending'
    UNION ALL SELECT 'page_template', id, site_id, name, NULL, 0, 0, snapshot_json, id
      FROM page_templates"
);

const VERSIONS: &str = "
    UNION ALL SELECT 'version', target_id, site_id, '', NULL, 0, 0, snapshot_json, id
      FROM versions
    UNION ALL SELECT 'version', target_id, site_id, '', NULL, 0, 0, plan_json, id
      FROM versions WHERE plan_json IS NOT NULL
    UNION ALL SELECT 'version', id, site_id, '', NULL, 0, 0, document, id
      FROM appearance_versions";

/// Only the documents of the list `?3`. SQLite finds them by their keys.
const AMONG: &str = "d.own IN (SELECT value FROM json_each(?3))";

#[derive(sqlx::FromRow)]
struct Document {
    kind: String,
    id: String,
    site_id: String,
    title: Option<String>,
    slug: Option<String>,
    trashed: bool,
    live: bool,
    body: Option<String>,
    collection_id: Option<String>,
    collection_slug: Option<String>,
    collection_name: Option<String>,
}

impl Document {
    fn owner(&self) -> Option<Owner> {
        let (id, name) = self
            .collection_id
            .clone()
            .zip(self.collection_name.clone())?;
        Some(Owner { id, name })
    }
}

/// Reads every document that can name the target. For a file there is [`shown`],
/// and before one is deleted [`last_look`].
pub async fn find(conn: &mut SqliteConnection, target: Target<'_>) -> Result<Usage, DbError> {
    find_in(conn, target, None, target.which()).await
}

/// [`find`] in these documents only.
async fn find_among(
    conn: &mut SqliteConnection,
    target: Target<'_>,
    docs: Option<&BTreeSet<String>>,
) -> Result<Usage, DbError> {
    find_in(conn, target, docs, Which::All).await
}

async fn find_in(
    conn: &mut SqliteConnection,
    target: Target<'_>,
    docs: Option<&BTreeSet<String>>,
    which: Which,
) -> Result<Usage, DbError> {
    let (needle, site) = match target {
        Target::Media(id) => (id, None),
        Target::Collection { site, slug } => (slug, Some(site)),
        Target::Variable { site, variable } => (variable, Some(site)),
        Target::Look { site, look } => (look, Some(site)),
        Target::Class { site, class } => (class, Some(site)),
        Target::Part { site, id } => (id, Some(site)),
        Target::Addon { site, block } => (block, Some(site)),
    };
    let collection = matches!(target, Target::Collection { .. });
    let (among, docs) = match docs {
        Some(docs) => (AMONG, Some(serde_json::to_string(docs)?)),
        None => ("true", None),
    };
    let documents = documents(which);
    // The text search only narrows the rows; `mentions` decides.
    let rows = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT d.*, c.id AS collection_id, c.slug AS collection_slug, c.name AS collection_name
         FROM ({documents}) d
         LEFT JOIN pages p ON d.kind = 'page' AND p.id = d.id
         LEFT JOIN items i ON d.kind = 'item' AND i.id = d.id
         LEFT JOIN fields f ON d.kind = 'field' AND f.id = d.id
         LEFT JOIN collections c ON c.id = coalesce(p.collection_id, i.collection_id, f.collection_id)
         WHERE instr(d.body, ?1) > 0 AND (?2 IS NULL OR d.site_id = ?2)
           AND {among}
         ORDER BY d.kind <> 'page', d.slug, d.id"
    )))
    .bind(needle)
    .bind(site)
    .bind(docs);
    let rows = match which {
        Which::Keyed => rows.bind(target.key()),
        _ => rows,
    };
    let rows: Vec<Document> = rows.fetch_all(&mut *conn).await?;
    let mut found: Vec<Place> = Vec::new();
    let mut versions = BTreeSet::new();
    for row in rows {
        // The templates and fields of a collection go with it.
        if collection && row.collection_slug.as_deref() == Some(needle) {
            continue;
        }
        let body: Value = serde_json::from_str(row.body.as_deref().unwrap_or("null"))?;
        if row.kind == "version" {
            if mentions(&body, target) {
                versions.insert(row.id);
            }
            continue;
        }
        for (kind, title) in places(&row, &body, target) {
            let known = found
                .iter_mut()
                .find(|p| p.kind == kind && p.id == row.id && p.title == title);
            match known {
                Some(place) => {
                    place.live |= row.live;
                    place.draft |= !row.live;
                }
                None => found.push(Place {
                    kind,
                    id: row.id.clone(),
                    site_id: row.site_id.clone(),
                    title,
                    slug: row.slug.clone().filter(|slug| is_address(slug)),
                    collection: row.owner(),
                    draft: !row.live,
                    // A saved component is shown only through the pages that
                    // have a copy of it.
                    live: row.live && kind != "component",
                    trashed: row.trashed,
                }),
            }
        }
    }
    if let Target::Media(id) = target {
        let videos = crate::media::captioned_by(conn, id).await?;
        found.extend(videos.into_iter().map(|(id, title)| Place {
            kind: "captions",
            id,
            site_id: String::new(),
            title,
            slug: None,
            collection: None,
            draft: true,
            live: false,
            trashed: false,
        }));
    }
    Ok(Usage {
        places: found,
        versions: versions.len(),
    })
}

/// How much of a site shows a shared part.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct Spread {
    /// Also through another part.
    pub pages: usize,
    /// Layouts of items: every item of the collection shows it.
    pub templates: usize,
    /// Other shared parts that hold it.
    pub parts: usize,
    pub header: bool,
    pub footer: bool,
}

/// Every shared part that something shows, drafts included and the trash not.
/// One pass over the pages, however many parts there are.
pub async fn parts_shown(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<BTreeMap<String, Spread>, DbError> {
    let mut held: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
    let mut rows = sqlx::query_as::<_, (String, String, String)>(
        "SELECT page_kind, id, seo_json FROM pages
           WHERE site_id = ?1 AND deleted_at IS NULL AND instr(seo_json, '\"part\"') > 0
         UNION ALL SELECT page_kind, id, published_seo_json FROM pages
           WHERE site_id = ?1 AND deleted_at IS NULL AND published_at IS NOT NULL
             AND instr(published_seo_json, '\"part\"') > 0",
    )
    .bind(site)
    .fetch(&mut *conn);
    while let Some((kind, page, body)) = rows.try_next().await? {
        let found = held.entry((kind, page)).or_default();
        walk(&serde_json::from_str(&body)?, &mut |key, text| {
            if key == "part" {
                found.insert(text.to_owned());
            }
            false
        });
    }
    drop(rows);
    let around: Option<String> = sqlx::query_scalar(
        "SELECT json_extract(document, '$.around') FROM site_appearance WHERE site_id = ?",
    )
    .bind(site)
    .fetch_optional(conn)
    .await?
    .flatten();
    let around: Value = serde_json::from_str(around.as_deref().unwrap_or("null"))?;
    for place in ["header", "footer"] {
        let parts = around[place].as_array().into_iter().flatten();
        let parts = parts.filter_map(|part| part.as_str().map(str::to_owned));
        held.insert((place.to_owned(), String::new()), parts.collect());
    }
    let inside: BTreeMap<&str, &BTreeSet<String>> = (held.iter())
        .filter(|((kind, _), _)| kind == "part")
        .map(|((_, id), parts)| (id.as_str(), parts))
        .collect();
    let mut all: BTreeMap<String, Spread> = BTreeMap::new();
    for ((kind, _), parts) in &held {
        let mut seen: BTreeSet<&str> = parts.iter().map(String::as_str).collect();
        if kind != "part" {
            let mut next: Vec<&str> = seen.iter().copied().collect();
            while let Some(part) = next.pop() {
                let inner = inside.get(part).into_iter().copied().flatten();
                next.extend(inner.map(String::as_str).filter(|id| seen.insert(id)));
            }
        }
        for part in seen {
            let spread = all.entry(part.to_owned()).or_default();
            match kind.as_str() {
                "part" => spread.parts += 1,
                "item_template" => spread.templates += 1,
                "header" => spread.header = true,
                "footer" => spread.footer = true,
                _ => spread.pages += 1,
            }
        }
    }
    Ok(all)
}

/// How many pages use each name and style of a design, drafts included and the
/// trash not. Layouts of items, shared parts and saved templates count like pages.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
pub struct DesignUses {
    /// By custom property, like `--site-c-sand`.
    pub names: BTreeMap<String, usize>,
    /// Text and button styles.
    pub looks: BTreeMap<String, usize>,
    pub classes: BTreeMap<String, usize>,
    /// How many blocks have each style, on all of them together.
    pub blocks: BTreeMap<String, usize>,
}

/// One pass over the pages, however many names there are.
pub async fn design_uses(conn: &mut SqliteConnection, site: &str) -> Result<DesignUses, DbError> {
    #[derive(PartialEq, Eq, Hash, Clone)]
    enum Kind {
        Name,
        Look,
        Class,
    }
    let mut uses = DesignUses::default();
    let mut seen: HashSet<(Kind, String)> = HashSet::new();
    type Bodies = (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let mut rows = sqlx::query_as::<_, Bodies>(
        "SELECT tree_json, seo_json,
                CASE WHEN published_at IS NOT NULL THEN published_tree_json END,
                CASE WHEN published_at IS NOT NULL THEN published_seo_json END
           FROM pages WHERE site_id = ?1 AND deleted_at IS NULL
         UNION ALL SELECT snapshot_json, NULL, NULL, NULL FROM page_templates WHERE site_id = ?1",
    )
    .bind(site)
    .fetch(&mut *conn);
    while let Some((a, b, c, d)) = rows.try_next().await? {
        // What is in the draft is mostly online too, and counts once.
        seen.clear();
        for (at, body) in [a, b, c, d].into_iter().enumerate() {
            let Some(body) = body else { continue };
            // The draft and the published page have mostly the same blocks.
            let draft = at < 2;
            walk(&serde_json::from_str(&body)?, &mut |key, text| {
                let mut add = |kind: Kind, id: &str| {
                    if draft && kind != Kind::Name {
                        *uses.blocks.entry(id.to_owned()).or_default() += 1;
                    }
                    let all = match kind {
                        Kind::Name => &mut uses.names,
                        Kind::Look => &mut uses.looks,
                        Kind::Class => &mut uses.classes,
                    };
                    if seen.insert((kind, id.to_owned())) {
                        *all.entry(id.to_owned()).or_default() += 1;
                    }
                };
                match key {
                    "look" => add(Kind::Look, text),
                    "classes" => text.split(' ').for_each(|id| add(Kind::Class, id)),
                    _ => variables(text).for_each(|name| add(Kind::Name, name)),
                }
                false
            });
        }
    }
    Ok(uses)
}

impl Target<'_> {
    /// The only key that such a target is named under, where there is one.
    fn key(self) -> Option<&'static str> {
        match self {
            Self::Media(_) | Self::Variable { .. } => None,
            Self::Collection { .. } => Some("collection"),
            Self::Look { .. } => Some("look"),
            Self::Class { .. } => Some("classes"),
            Self::Part { .. } => Some("part"),
            Self::Addon { .. } => Some("block"),
        }
    }

    /// The [`documents`] that can name it. How many saved versions do is asked
    /// for files only.
    fn which(self) -> Which {
        match self {
            Self::Media(_) => Which::All,
            _ if self.key().is_some() => Which::Keyed,
            _ => Which::Now,
        }
    }
}

/// Name the parts of a document that use the target.
fn places(row: &Document, body: &Value, target: Target<'_>) -> Vec<(&'static str, String)> {
    let title = row.title.clone().unwrap_or_default();
    let kind = match row.kind.as_str() {
        "page" if row.slug.as_deref().is_some_and(is_part_slug) => "part",
        "page" => "page",
        "item" => "item",
        "field" => "field",
        "form" => "form",
        "plugin" => "plugin",
        "review" => "review",
        "location_change" => "location_change",
        "page_template" => "page_template",
        "site" => "site",
        _ => return in_appearance(body, target),
    };
    if mentions(body, target) {
        vec![(kind, title)]
    } else {
        Vec::new()
    }
}

fn in_appearance(document: &Value, target: Target<'_>) -> Vec<(&'static str, String)> {
    let mut found = BTreeMap::new();
    for (key, value) in document.as_object().into_iter().flatten() {
        if key == "around" {
            if let Target::Part { id, .. } = target {
                for (place, kind) in [("header", "header"), ("footer", "footer")] {
                    let parts = value[place].as_array().into_iter().flatten();
                    if parts.into_iter().any(|part| part == id) {
                        found.insert(kind, String::new());
                    }
                }
            }
        } else if key == "components" {
            for part in value.as_array().into_iter().flatten() {
                if mentions(&part["node"], target) {
                    let name = part["name"].as_str().unwrap_or_default().to_owned();
                    match part["placement"].as_str() {
                        Some("header") => found.insert("header", String::new()),
                        Some("footer") => found.insert("footer", String::new()),
                        _ => found.insert("component", name),
                    };
                }
            }
        } else if key != "design" && mentions(value, target) {
            // `design` is where names and styles are made, not used.
            let kind = match key.as_str() {
                "favicon" => "favicon",
                "header" => "header",
                _ => "appearance",
            };
            found.insert(kind, String::new());
        }
    }
    found.into_iter().collect()
}

fn mentions(value: &Value, target: Target<'_>) -> bool {
    let under = target.key();
    walk(value, &mut |key, text| match target {
        _ if under.is_some_and(|under| under != key) => false,
        Target::Collection { slug, .. } => text == slug,
        Target::Look { look, .. } => text == look,
        Target::Class { class, .. } => text.split(' ').any(|c| c == class),
        Target::Part { id, .. } => text == id,
        Target::Addon { block, .. } => {
            text == block || (block.ends_with('/') && text.starts_with(block))
        }
        Target::Variable { variable, .. } => variables(text).any(|name| name == variable),
        Target::Media(wanted) => {
            let mut found = false;
            media_ids(text, &mut |id| found |= id == wanted);
            found
        }
    })
}

/// Pass every string with its key to `visit` until that returns true.
fn walk(value: &Value, visit: &mut dyn FnMut(&str, &str) -> bool) -> bool {
    fn go(key: &str, value: &Value, visit: &mut dyn FnMut(&str, &str) -> bool) -> bool {
        match value {
            Value::String(text) => visit(key, text),
            Value::Array(list) => list.iter().any(|value| go("", value, visit)),
            Value::Object(map) => map.iter().any(|(key, value)| go(key, value, visit)),
            _ => false,
        }
    }
    go("", value, visit)
}

/// The files a text names: a bare id, or addresses such as
/// `/media/<id>-800.webp` anywhere in it.
fn media_ids<'a>(text: &'a str, found: &mut dyn FnMut(&'a str)) {
    let is_id = |id: &str| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit());
    if is_id(text) {
        found(text);
    }
    for (at, prefix) in text.match_indices("/media/") {
        let rest = &text[at + prefix.len()..];
        let end = rest
            .find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '.')
            .unwrap_or(rest.len());
        let Some((stem, ext)) = rest[..end].trim_end_matches('.').split_once('.') else {
            continue;
        };
        let (id, width) = stem.split_once('-').unwrap_or((stem, "0"));
        if is_id(id) && !ext.contains('.') && width.bytes().all(|b| b.is_ascii_digit()) {
            found(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
    const OTHER: &str = "ff112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";

    #[test]
    fn a_file_is_named_by_its_id_or_by_an_address() {
        let named = |text: &str| {
            let mut ids = Vec::new();
            media_ids(text, &mut |id| ids.push(id.to_owned()));
            ids
        };
        for text in [
            ID.to_owned(),
            format!("/media/{ID}.png"),
            format!("/media/{ID}-800.webp"),
            format!("https://a.test/media/{ID}.svg?x=1"),
            format!("<link rel=\"icon\" href=\"/media/{ID}.png\">"),
            format!("See /media/{ID}.png."),
        ] {
            assert_eq!(named(&text), [ID], "{text}");
        }
        for text in [
            format!("about {ID}"),
            format!("/media/{ID}.png.other"),
            format!("/media/{ID}"),
            format!("/media/{ID}0.png"),
            format!("/media/{ID}-big.png"),
            "/media/fonts/a.woff2".to_owned(),
        ] {
            assert!(named(&text).is_empty(), "{text}");
        }
        let both = format!("/media/{ID}.png, /media/{OTHER}-40.webp");
        assert_eq!(named(&both), [ID, OTHER]);
    }

    #[test]
    fn a_summary_names_the_first_places() {
        let place = |kind, title: &str| Place {
            kind,
            id: String::new(),
            site_id: String::new(),
            title: title.into(),
            slug: None,
            collection: None,
            draft: true,
            live: false,
            trashed: false,
        };
        let mut usage = Usage {
            places: vec![place("page", "About")],
            versions: 0,
        };
        assert_eq!(usage.summary(), "the page \"About\"");
        usage.places.push(place("header", ""));
        assert_eq!(usage.summary(), "the page \"About\" and the site header");
        for title in ["A", "B", "C"] {
            usage.places.push(place("item", title));
        }
        assert_eq!(
            usage.summary(),
            "the page \"About\", the site header, the item \"A\", the item \"B\" and 1 more"
        );
    }

    /// One site where every kind of place uses the target.
    pub(super) async fn everywhere(media: &str) -> sqlx::SqlitePool {
        let pool = crate::test_pool().await;
        let image = json!({ "kind": "image", "style": { "src": format!("/media/{media}.png") } });
        let list =
            json!({ "kind": "list", "binding": { "collection": "posts", "field": "title" } });
        let part = json!({ "kind": "root", "children": [image, list] });
        let tree = part.to_string();
        let component = |name: &str, placement: &str| json!({ "name": name, "node": part, "placement": placement });
        let appearance = json!({
            "components": [component("Top", "header"), component("Bottom", "footer"), component("Card", "library")],
            "favicon": format!("/media/{media}.png"),
            "head_html": format!("<link href=\"/media/{media}-32.png\">"),
        });
        sqlx::query("INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', '', 0), ('t', 'T', 'b', 0)")
            .execute(&pool)
            .await
            .unwrap();
        for (id, live, deleted) in [
            ("both", true, false),
            ("draft", false, false),
            ("gone", false, true),
        ] {
            sqlx::query(
                "INSERT INTO pages (id, site_id, slug, title, tree_json, seo_json, updated_at, deleted_at,
                    published_slug, published_title, published_tree_json, published_seo_json, published_at)
                 VALUES (?1, 's', ?1, ?1, ?2, '{}', 0, ?3, ?4, ?4, ?5, ?6, ?7)",
            )
            .bind(id)
            .bind(&tree)
            .bind(deleted.then_some(1))
            .bind(live.then_some(id))
            .bind(live.then_some(&tree))
            .bind(live.then_some("{}"))
            .bind(live.then_some(1))
            .execute(&pool)
            .await
            .unwrap();
        }
        for (sql, body) in [
            ("INSERT INTO site_appearance (site_id, document, revision) VALUES ('s', ?, 1)", appearance.to_string()),
            ("INSERT INTO collections (id, site_id, name, slug) VALUES ('c', 's', 'Posts', 'posts')", String::new()),
            ("INSERT INTO items (id, collection_id, slug, data_json, created_at, updated_at, published_slug,
                published_data_json, published_seo_json, published_at, first_published_at)
              VALUES ('i', 'c', 'one', ?1, 0, 0, 'one', ?1, '{}', 1, 1)", json!({ "title": "One", "cover": media }).to_string()),
            ("INSERT INTO forms (id, site_id, title, fields, created_at) VALUES ('f', 's', 'Ask', ?, 0)",
              json!([{ "label": format!("/media/{media}.png") }]).to_string()),
            ("INSERT INTO site_extensions (site_id, extension_id, enabled, config_json, updated_at)
              VALUES ('s', 'home-link', 0, ?, 0)", json!({ "href": format!("/media/{media}.png") }).to_string()),
            ("INSERT INTO review_requests (id, site_id, kind, target_id, title, payload, base, digest, requested_at)
              VALUES ('r', 's', 'appearance.update', 's', 'Change the design', ?, '', '', 0)",
              json!({ "before": null, "after": part }).to_string()),
            ("INSERT INTO versions (id, site_id, target_kind, target_id, snapshot_json, created_at)
              VALUES ('v1', 's', 'page', 'both', ?1, 0), ('v2', 's', 'page', 'both', ?1, 0)", tree.clone()),
        ] {
            let query = sqlx::query(sql);
            let query = if body.is_empty() { query } else { query.bind(body) };
            query.execute(&pool).await.unwrap();
        }
        pool
    }

    fn seen(usage: &Usage) -> Vec<(&str, &str, bool, bool, bool)> {
        let row = |p: &Place| (p.kind, p.draft, p.live, p.trashed);
        let mut seen: Vec<_> = usage
            .places
            .iter()
            .map(|p| {
                let (kind, draft, live, trashed) = row(p);
                (kind, p.id.as_str(), draft, live, trashed)
            })
            .collect();
        seen.sort_unstable();
        seen
    }

    #[tokio::test]
    async fn every_place_that_uses_a_file_is_found() {
        let pool = everywhere(ID).await;
        let mut conn = pool.acquire().await.unwrap();
        let usage = find(&mut conn, Target::Media(ID)).await.unwrap();
        assert_eq!(
            seen(&usage),
            [
                ("appearance", "s", false, true, false),
                ("component", "s", false, false, false),
                ("favicon", "s", false, true, false),
                ("footer", "s", false, true, false),
                ("form", "f", false, true, false),
                ("header", "s", false, true, false),
                ("item", "i", true, true, false),
                ("page", "both", true, true, false),
                ("page", "draft", true, false, false),
                ("page", "gone", true, false, true),
                ("plugin", "home-link", true, false, false),
                ("review", "r", true, false, false),
            ]
        );
        assert_eq!(usage.versions, 1);
        assert_eq!(usage.live_sites().into_iter().collect::<Vec<_>>(), ["s"]);
        assert_eq!(usage.places[0].kind, "page", "pages come first");
        assert_eq!(
            all_shown(&mut conn).await.unwrap(),
            HashSet::from([ID.to_owned()])
        );
        assert!(find(&mut conn, Target::Media(OTHER))
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn a_change_for_many_locations_uses_its_picture_until_it_is_taken_back() {
        let pool = everywhere(ID).await;
        let mut conn = pool.acquire().await.unwrap();
        let act = json!({ "does": "field", "field": "photo", "value": OTHER });
        sqlx::query(
            "INSERT INTO location_changes (id, site_id, title, act, at, created_at)
             VALUES ('n', 's', 'Summer', ?, '{}', 0)",
        )
        .bind(act.to_string())
        .execute(&mut *conn)
        .await
        .unwrap();
        let usage = find(&mut conn, Target::Media(OTHER)).await.unwrap();
        assert_eq!(seen(&usage), [("location_change", "n", false, true, false)]);
        sqlx::query("UPDATE location_changes SET back_at = 1")
            .execute(&mut *conn)
            .await
            .unwrap();
        let usage = find(&mut conn, Target::Media(OTHER)).await.unwrap();
        assert!(usage.is_empty());
    }

    /// The draft has moved on, and the plan still puts the old picture online.
    #[tokio::test]
    async fn what_only_a_plan_shows_is_used() {
        let pool = everywhere(ID).await;
        let mut conn = pool.acquire().await.unwrap();
        let planned = "c".repeat(64);
        let plan = json!({ "title": "Draft", "slug": "draft", "seo": {},
            "tree": { "id": "draft", "kind": "page", "props": {}, "children": [
                { "id": "a", "kind": "image", "props": { "src": format!("/media/{planned}.webp") } },
                { "id": "b", "kind": "text", "props": { "look": "soft" },
                  "style": { "color": "var(--site-c-sand)" } } ] } });
        for (kind, id) in [("page", "draft"), ("item", "i")] {
            let mut plan = plan.clone();
            if kind == "item" {
                plan = json!({ "slug": "i", "seo": {}, "data": { "picture": planned } });
            }
            sqlx::query(
                "INSERT INTO schedules (target_kind, target_id, publish_at, due_at, status, snapshot_json)
                 VALUES (?, ?, '2099-01-01T00:00:00.000Z', 1, 'pending', ?)",
            )
            .bind(kind)
            .bind(id)
            .bind(plan.to_string())
            .execute(&mut *conn)
            .await
            .unwrap();
        }
        let usage = find(&mut conn, Target::Media(&planned)).await.unwrap();
        assert_eq!(
            seen(&usage),
            [
                ("item", "i", true, false, false),
                ("page", "draft", true, false, false),
            ]
        );
        assert!(all_shown(&mut conn).await.unwrap().contains(&planned));
        let site = "s";
        for target in [
            Target::Look { site, look: "soft" },
            Target::Variable {
                site,
                variable: "--site-c-sand",
            },
        ] {
            assert_eq!(find(&mut conn, target).await.unwrap().places.len(), 1);
        }
        // Over: it shows nothing any more.
        sqlx::query("UPDATE schedules SET status = 'failed'")
            .execute(&mut *conn)
            .await
            .unwrap();
        let usage = find(&mut conn, Target::Media(&planned)).await.unwrap();
        assert!(usage.is_empty());
    }

    #[tokio::test]
    async fn every_place_that_lists_a_collection_is_found() {
        let pool = everywhere(ID).await;
        let mut conn = pool.acquire().await.unwrap();
        let posts = |site| Target::Collection {
            site,
            slug: "posts",
        };
        let usage = find(&mut conn, posts("s")).await.unwrap();
        let kinds: Vec<&str> = usage.places.iter().map(|p| p.kind).collect();
        assert_eq!(kinds.iter().filter(|kind| **kind == "page").count(), 3);
        for kind in ["header", "footer", "component", "review"] {
            assert!(kinds.contains(&kind), "{kind}");
        }
        assert_eq!(kinds.len(), 7);
        assert!(find(&mut conn, posts("t")).await.unwrap().is_empty());
        // The slug as an ordinary text is not a use.
        sqlx::query("DELETE FROM site_appearance")
            .execute(&mut *conn)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE pages SET tree_json = '{\"text\":\"posts\"}', published_tree_json = '{}'",
        )
        .execute(&mut *conn)
        .await
        .unwrap();
        sqlx::query("DELETE FROM review_requests")
            .execute(&mut *conn)
            .await
            .unwrap();
        assert!(find(&mut conn, posts("s")).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn templates_and_fields_count_for_other_collections_only() {
        let pool = everywhere(ID).await;
        let mut conn = pool.acquire().await.unwrap();
        for sql in [
            "DELETE FROM site_appearance",
            "DELETE FROM review_requests",
            "DELETE FROM pages WHERE id <> 'draft'",
            "INSERT INTO collections (id, site_id, name, slug) VALUES ('w', 's', 'Work', 'work')",
            "UPDATE pages SET slug = 'template:draft', page_kind = 'item_template', collection_id = 'c'",
            "INSERT INTO fields (id, collection_id, name, key, type, position, options_json)
             VALUES ('own', 'c', 'Next', 'next', 'ref', 1, '{\"collection\":\"posts\"}'),
                    ('other', 'w', 'Story', 'story', 'ref', 1, '{\"collection\":\"posts\"}')",
        ] {
            sqlx::query(sql).execute(&mut *conn).await.unwrap();
        }
        let posts = Target::Collection {
            site: "s",
            slug: "posts",
        };
        let usage = find(&mut conn, posts).await.unwrap();
        assert_eq!(usage.summary(), "the field \"Story\" of \"Work\"");
        sqlx::query("UPDATE pages SET collection_id = 'w'")
            .execute(&mut *conn)
            .await
            .unwrap();
        let usage = find(&mut conn, posts).await.unwrap();
        assert_eq!(
            usage.summary(),
            "the template \"draft\" and the field \"Story\" of \"Work\""
        );
        assert_eq!(usage.places[0].slug, None);
    }

    /// Items and saved versions are left out where they cannot name the target.
    #[tokio::test]
    async fn what_is_left_out_would_not_have_been_found() {
        let pool = everywhere(ID).await;
        let mut conn = pool.acquire().await.unwrap();
        let site = "s";
        let targets = [
            Target::Part { site, id: "one" },
            Target::Look { site, look: "one" },
            Target::Class { site, class: "one" },
            Target::Addon { site, block: "one" },
            Target::Collection { site, slug: "one" },
            Target::Variable {
                site,
                variable: "--site-c-one",
            },
        ];
        let names = json!({ "part": "one", "look": "one", "classes": "a one", "block": "one",
            "collection": "one", "color": "var(--site-c-one)" });
        let tree = json!({ "id": "p", "kind": "page", "props": names }).to_string();
        for sql in [
            "UPDATE pages SET tree_json = ?1 WHERE id = 'draft'",
            "UPDATE versions SET snapshot_json = ?1",
        ] {
            let query = sqlx::query(sql).bind(&tree);
            query.execute(&mut *conn).await.unwrap();
        }
        // The key of the field, its type, what an item says there, and how many
        // of the targets with a key of their own the item names.
        let list = json!([{ "deep": names }]);
        for (key, kind, value, named) in [
            ("cover", "text", json!("one"), 0),
            ("body", "richtext", json!("<p>\"part\":\"one\"</p>"), 0),
            ("extra", "json", names.clone(), 5),
            ("rows", "repeater", list, 5),
            ("part", "text", json!("one"), 1),
            ("look", "select", json!("one"), 1),
            ("classes", "text", json!("one two"), 1),
            ("block", "ref", json!("one"), 1),
            ("collection", "text", json!("one"), 1),
        ] {
            let data = json!({ (key): value }).to_string();
            for sql in [
                "DELETE FROM fields",
                "INSERT INTO fields (id, collection_id, name, key, type) VALUES ('f', 'c', 'F', ?1, ?2)",
                "UPDATE items SET data_json = ?3, published_data_json = ?3",
            ] {
                let query = sqlx::query(sql);
                let query = match sql.starts_with("INSERT") {
                    true => query.bind(key).bind(kind),
                    false if sql.contains("?3") => query.bind("").bind("").bind(&data),
                    false => query,
                };
                query.execute(&mut *conn).await.unwrap();
            }
            let mut items = 0;
            for target in targets {
                let some = find(&mut conn, target).await.unwrap();
                let all = find_among(&mut conn, target, None).await.unwrap();
                assert_eq!(some.places, all.places, "{key} {target:?}");
                assert_eq!((some.versions, all.versions), (0, 1), "{target:?}");
                assert!(some.places.iter().any(|p| p.id == "draft"), "{target:?}");
                let item = some.places.iter().any(|p| p.kind == "item");
                items += usize::from(item && target.key().is_some());
            }
            assert_eq!(items, named, "{key}");
        }
    }

    /// One file is looked for in another way than many. Drafts do not count.
    #[tokio::test]
    async fn a_look_for_many_files_finds_what_one_for_each_finds() {
        let pool = crate::test_pool().await;
        let id = |n: u8| format!("{n:02x}").repeat(32);
        let text = |n: u8| json!({ "text": format!("<img src=\"/media/{}-480.webp\">", id(n)) });
        sqlx::query("INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', 's', 0)")
            .execute(&pool)
            .await
            .unwrap();
        let page =
            "INSERT INTO pages (id, site_id, slug, title, tree_json, updated_at, published_at,
                 published_slug, published_title, published_tree_json, published_seo_json)
             VALUES ('p', 's', 'p', 'P', ?, 1, 2, 'p', 'P', ?, ?)";
        sqlx::query(page)
            .bind(text(1).to_string())
            .bind(text(2).to_string())
            .bind(json!({ "image": id(3) }).to_string())
            .execute(&pool)
            .await
            .unwrap();
        let mut conn = pool.acquire().await.unwrap();
        for (n, live) in [(1, false), (2, true), (3, true), (4, false)] {
            let (it, other) = (id(n), id(9));
            for ids in [&[&*it][..], &[&it, &other], &[&other, &it]] {
                assert_eq!(is_live(&mut conn, ids).await.unwrap(), live, "{n} {ids:?}");
            }
        }
        assert!(!is_live(&mut conn, &[]).await.unwrap());
    }
}
