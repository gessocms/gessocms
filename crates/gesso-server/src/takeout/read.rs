//! Reads a site and hands it on, a few hundred rows at a time.

use super::words::{Front, Writer};
use super::{Counts, Done, Everything, Texts};
use gesso_core::changes::{editor_page_tree, extras_into_seo, NodeExtras};
use gesso_core::content::address::slugify;
use gesso_core::content::value::{self, utc_from_ms, Data};
use gesso_core::content::{Collection, Field, Node, Site};
use gesso_core::languages::{item_path, Languages};
use gesso_db::{collections, DbError};
use serde::de::DeserializeOwned;
use serde_json::{json, Map, Value};
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use tokio::io::AsyncWriteExt;

/// Pages in memory at once. One can be a few hundred kilobytes.
const PAGES: i64 = 50;
const ITEMS: usize = 200;
const FILES: i64 = 500;

pub(crate) const README: &str = include_str!("README.txt");

/// What the files and items that a text names are called in the ZIP.
#[derive(Default)]
pub(super) struct Names {
    /// By the id of a file of the library.
    pub files: HashMap<String, String>,
    /// `type/address` by the id of an item.
    pub items: HashMap<String, String>,
    /// File of a shared part by its id.
    pub parts: HashMap<String, String>,
    /// Title of a form by its id.
    pub forms: HashMap<String, String>,
}

/// Everything, in the order it stands in the ZIP.
pub(super) async fn all(
    pool: &SqlitePool,
    site: &Site,
    media: &Path,
    everything: Everything,
    texts: Texts,
    files: &Path,
) -> Done<Counts> {
    // One moment for all of it, whatever people write meanwhile.
    let mut tx = pool.begin().await?;
    let mut counts = Counts::default();
    let conn = &mut *tx;
    texts.whole("README.txt", README.into()).await?;
    let mut names = Names::default();
    texts
        .whole(
            "site.json",
            pretty(&about(conn, site, everything, &mut names).await?)?,
        )
        .await?;
    library(conn, media, &texts, files, &mut counts).await?;
    pages(conn, site, &texts, &mut names, &mut counts).await?;
    let fields = collections::list_site_fields_in(conn, &site.id).await?;
    for collection in collections::list_in(conn, &site.id).await? {
        let fields: Vec<Field> = fields
            .iter()
            .filter(|field| field.collection_id == collection.id)
            .cloned()
            .collect();
        items(conn, &collection, &fields, &texts, &mut names, &mut counts).await?;
    }
    Ok(counts)
}

fn pretty(value: &Value) -> Done<Vec<u8>> {
    let mut out = serde_json::to_vec_pretty(value)?;
    out.push(b'\n');
    Ok(out)
}

fn decode<T: DeserializeOwned>(text: &str) -> Result<T, DbError> {
    Ok(serde_json::from_str(text)?)
}

fn moment(ms: Option<i64>) -> Value {
    ms.map_or(Value::Null, |ms| utc_from_ms(ms).into())
}

/// An array that is written entry by entry.
struct List<'a> {
    texts: &'a Texts,
    begun: bool,
}

impl<'a> List<'a> {
    async fn begin(texts: &'a Texts, name: String) -> Done<Self> {
        texts.begin(name).await?;
        Ok(Self {
            texts,
            begun: false,
        })
    }

    async fn add(&mut self, entries: &[Value]) -> Done<()> {
        let mut out = Vec::new();
        for entry in entries {
            out.extend_from_slice(if self.begun { b",\n" } else { b"[\n" });
            self.begun = true;
            serde_json::to_writer(&mut out, entry)?;
        }
        self.texts.bytes(out).await
    }

    async fn end(self) -> Done<()> {
        let end = if self.begun { "\n]\n" } else { "[]\n" };
        self.texts.bytes(end.into()).await
    }
}

// --------------------------------------------------------------- the site

/// What the site is, how it looks and what its content is made of. Neither
/// passwords nor people are in it.
async fn about(
    conn: &mut SqliteConnection,
    site: &Site,
    Everything(owner): Everything,
    names: &mut Names,
) -> Done<Value> {
    let fields = collections::list_site_fields_in(conn, &site.id).await?;
    let types: Vec<Value> = collections::list_in(conn, &site.id)
        .await?
        .iter()
        .map(|one| {
            let fields = fields.iter().filter(|field| field.collection_id == one.id);
            let fields = fields.map(|field| {
                json!({
                    "id": field.id,
                    "key": field.key,
                    "name": field.name,
                    "type": field.field_type,
                    "required": field.required,
                    "help": field.help,
                    "options": field.options,
                })
            });
            json!({
                "id": one.id,
                "slug": one.slug,
                "name": one.name,
                "singularName": one.singular_name,
                "description": one.description,
                "route": one.route,
                "titleField": one.title_field,
                "layoutPage": one.template_page_id,
                "settings": one.settings,
                "fields": fields.collect::<Vec<_>>(),
            })
        })
        .collect();
    let look: Option<String> =
        sqlx::query_scalar("SELECT document FROM site_appearance WHERE site_id = ?")
            .bind(&site.id)
            .fetch_optional(&mut *conn)
            .await?;
    let mut look: Value = look.map_or(Ok(Value::Null), |look| decode(&look))?;
    if let Some(look) = look.as_object_mut().filter(|_| !owner) {
        look.remove("code");
    }
    let rows: Vec<(String, String, String, String, bool)> = sqlx::query_as(
        "SELECT id, title, fields, words, active FROM forms WHERE site_id = ? ORDER BY title, id",
    )
    .bind(&site.id)
    .fetch_all(&mut *conn)
    .await?;
    let mut forms = Vec::with_capacity(rows.len());
    for (id, title, fields, words, active) in rows {
        forms.push(json!({
            "id": id,
            "title": title,
            "open": active,
            "fields": decode::<Value>(&fields)?,
            "translations": decode::<Value>(&words)?,
        }));
        names.forms.insert(id, title);
    }
    let redirects = gesso_db::redirects::list_for_site_in(conn, &site.id).await?;
    let redirects: Vec<Value> = redirects
        .into_iter()
        .map(|one| {
            json!({
                "from": format!("/{}", one.source.trim_start_matches('/')),
                "to": one.to.map(|to| format!("/{to}")),
                "target": one.target.map(|target| target.id),
            })
        })
        .collect();
    let languages = Languages::of(&site.settings);
    Ok(json!({
        "format": 1,
        "madeBy": concat!("Gesso ", env!("CARGO_PKG_VERSION")),
        "madeAt": moment(Some(gesso_db::now_ms())),
        "id": site.id,
        "name": site.name,
        "address": crate::publish::public_url(site, None, None),
        "language": crate::publish::language(site),
        "languages": languages.all().collect::<Vec<_>>(),
        "timeZone": site.chosen_zone(),
        "types": types,
        "look": look,
        "forms": forms,
        "redirects": redirects,
    }))
}

// ------------------------------------------------------------ the library

#[derive(sqlx::FromRow)]
struct FileRow {
    id: String,
    kind: String,
    mime: String,
    ext: String,
    bytes: i64,
    width: i64,
    height: i64,
    duration_ms: Option<i64>,
    original_name: String,
    alt: String,
    created_at: i64,
}

/// `media/a-cat-3f09ab12cd34.jpg`: the name people gave it, and enough of its id
/// to tell it from others of that name.
fn file_name(id: &str, original: &str, ext: &str) -> String {
    let stem = original.rsplit_once('.').map_or(original, |(stem, _)| stem);
    let stem: String = slugify(stem).chars().take(60).collect();
    let id = &id[..id.len().min(12)];
    match stem.trim_matches('-') {
        "" => format!("media/{id}.{ext}"),
        stem => format!("media/{stem}-{id}.{ext}"),
    }
}

async fn library(
    conn: &mut SqliteConnection,
    media: &Path,
    texts: &Texts,
    files: &Path,
    counts: &mut Counts,
) -> Done<()> {
    let mut places = tokio::io::BufWriter::new(tokio::fs::File::create(files).await?);
    let mut list = List::begin(texts, "media.json".into()).await?;
    let mut last = String::new();
    loop {
        let rows: Vec<FileRow> = sqlx::query_as(
            "SELECT id, kind, mime, ext, bytes, width, height, duration_ms, original_name, alt,
                    created_at
             FROM media WHERE id > ? ORDER BY id LIMIT ?",
        )
        .bind(&last)
        .bind(FILES)
        .fetch_all(&mut *conn)
        .await?;
        let Some(end) = rows.last() else { break };
        let from = std::mem::replace(&mut last, end.id.clone());
        let captions: Vec<(String, String, String, String, bool)> = sqlx::query_as(
            "SELECT video_id, media_id, language, label, is_default FROM media_captions
             WHERE video_id > ? AND video_id <= ? ORDER BY video_id, position",
        )
        .bind(&from)
        .bind(&last)
        .fetch_all(&mut *conn)
        .await?;
        let mut entries = Vec::with_capacity(rows.len());
        for row in rows {
            let path = crate::media::original_of(media, &row.id, &row.ext);
            let path = path.filter(|path| path.is_file());
            let name = file_name(&row.id, &row.original_name, &row.ext);
            match path.as_deref().and_then(Path::to_str) {
                Some(path) => {
                    counts.files += 1;
                    let line = format!("{name}\t{path}\n");
                    places.write_all(line.as_bytes()).await?;
                }
                None => counts.missing += 1,
            }
            let captions = captions.iter().filter(|(video, ..)| *video == row.id);
            let captions = captions.map(|(_, file, language, label, first)| {
                json!({ "file": file, "language": language, "label": label, "shown": first })
            });
            entries.push(json!({
                "id": row.id,
                "file": name,
                "missing": path.is_none(),
                "address": format!("/media/{}.{}", row.id, row.ext),
                "name": row.original_name,
                "alt": row.alt,
                "kind": row.kind,
                "type": row.mime,
                "bytes": row.bytes,
                "width": row.width,
                "height": row.height,
                "durationMs": row.duration_ms,
                "captions": captions.collect::<Vec<_>>(),
                "addedAt": moment(Some(row.created_at)),
            }));
        }
        list.add(&entries).await?;
    }
    places.flush().await?;
    list.end().await
}

/// Learn how the files are called whose ids stand in these texts.
async fn learn_files<'a>(
    conn: &mut SqliteConnection,
    texts: impl Iterator<Item = &'a str>,
    names: &mut Names,
) -> Done<()> {
    names.files.clear();
    let mut ids = BTreeSet::new();
    for text in texts {
        // An id is 64 hex digits, wherever it stands.
        let hex = |b: &u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
        let mut at = 0;
        for run in text.as_bytes().split(|b| !hex(b)) {
            if run.len() == 64 {
                ids.insert(&text[at..at + 64]);
            }
            at += run.len() + 1;
        }
    }
    if ids.is_empty() {
        return Ok(());
    }
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT id, original_name, ext FROM media WHERE id IN (SELECT value FROM json_each(?))",
    )
    .bind(json!(ids).to_string())
    .fetch_all(conn)
    .await?;
    let named = rows.into_iter().map(|(id, name, ext)| {
        let file = file_name(&id, &name, &ext);
        (id, file)
    });
    names.files.extend(named);
    Ok(())
}

// -------------------------------------------------------------- the pages

#[derive(sqlx::FromRow)]
struct PageRow {
    id: String,
    slug: String,
    title: String,
    page_kind: String,
    collection_id: Option<String>,
    tree_json: String,
    seo_json: String,
    updated_at: i64,
    published_at: Option<i64>,
    published_slug: Option<String>,
    published_title: Option<String>,
    published_tree_json: Option<String>,
    published_seo_json: Option<String>,
    lang: Option<String>,
    group_id: Option<String>,
    goes_online_at: Option<i64>,
    ends_at: Option<i64>,
}

/// One version of a page.
struct PageText {
    slug: String,
    title: String,
    seo: Map<String, Value>,
    root: gesso_core::changes::Node,
}

impl PageText {
    fn of(id: &str, slug: &str, title: &str, tree: &str, seo: &str) -> Result<Self, DbError> {
        let tree: Node = decode(tree)?;
        let mut seo: Map<String, Value> = decode(seo)?;
        let root = editor_page_tree(id, &tree, &seo);
        // They are on the blocks now.
        extras_into_seo(&mut seo, &NodeExtras::new());
        Ok(Self {
            slug: slug.to_owned(),
            title: title.to_owned(),
            seo,
            root,
        })
    }

    fn json(&self, address: bool) -> Map<String, Value> {
        let mut out = Map::new();
        if address {
            out.insert("address".into(), format!("/{}", self.slug).into());
        }
        out.insert("title".into(), self.title.clone().into());
        out.insert("seo".into(), self.seo.clone().into());
        out.insert("content".into(), json!(self.root));
        out
    }
}

/// `draft`, `online`, or `changed` for one that is online and has a newer draft.
fn state(online: bool, changed: bool) -> &'static str {
    match (online, changed) {
        (false, _) => "draft",
        (true, false) => "online",
        (true, true) => "changed",
    }
}

impl PageRow {
    fn versions(&self) -> Result<(PageText, Option<PageText>), DbError> {
        let draft = PageText::of(
            &self.id,
            &self.slug,
            &self.title,
            &self.tree_json,
            &self.seo_json,
        )?;
        let live = match (
            &self.published_slug,
            &self.published_title,
            &self.published_tree_json,
            &self.published_seo_json,
        ) {
            (Some(slug), Some(title), Some(tree), Some(seo)) if self.published_at.is_some() => {
                Some(PageText::of(&self.id, slug, title, tree, seo)?)
            }
            _ => None,
        };
        Ok((draft, live))
    }

    fn changed(&self) -> bool {
        self.published_at.is_some()
            && (Some(&self.slug) != self.published_slug.as_ref()
                || Some(&self.title) != self.published_title.as_ref()
                || Some(&self.tree_json) != self.published_tree_json.as_ref()
                || Some(&self.seo_json) != self.published_seo_json.as_ref())
    }

    fn kind(&self) -> &'static str {
        match self.page_kind.as_str() {
            "part" => "shared part",
            "item_template" => "layout",
            _ => "page",
        }
    }

    /// What is known beside the texts.
    fn facts(&self) -> Map<String, Value> {
        let mut out = Map::new();
        out.insert("id".into(), self.id.clone().into());
        out.insert("kind".into(), self.kind().into());
        let state = state(self.published_at.is_some(), self.changed());
        out.insert("state".into(), state.into());
        out.insert("publishedAt".into(), moment(self.published_at));
        out.insert("updatedAt".into(), moment(Some(self.updated_at)));
        put(&mut out, "goesOnlineAt", moment(self.goes_online_at));
        put(&mut out, "endsAt", moment(self.ends_at));
        put(&mut out, "language", json!(self.lang));
        put(&mut out, "translationGroup", json!(self.group_id));
        put(&mut out, "layoutOf", json!(self.collection_id));
        out
    }

    /// Its name as Markdown. A layout shows items and has no words of its own.
    fn file(&self) -> Option<String> {
        match self.page_kind.as_str() {
            "page" if self.slug.is_empty() => Some("pages/index.md".into()),
            "page" => Some(format!("pages/{}.md", self.slug)),
            "part" => Some(part_file(&self.id, &self.title)),
            _ => None,
        }
    }
}

fn put(out: &mut Map<String, Value>, key: &str, value: Value) {
    if !value.is_null() {
        out.insert(key.into(), value);
    }
}

fn part_file(id: &str, title: &str) -> String {
    let name: String = slugify(title).chars().take(60).collect();
    match name.trim_matches('-') {
        "" => format!("shared/{id}.md"),
        name => format!("shared/{name}-{id}.md"),
    }
}

const PAGE_ROWS: &str = "SELECT p.id, p.slug, p.title, p.page_kind, p.collection_id, p.tree_json,
            p.seo_json, p.updated_at, p.published_at, p.published_slug, p.published_title,
            p.published_tree_json, p.published_seo_json, t.lang, t.group_id,
            s.due_at AS goes_online_at, e.due_at AS ends_at
     FROM pages p
     LEFT JOIN translations t ON t.target_id = p.id
     LEFT JOIN schedules s ON s.target_id = p.id AND s.status = 'pending'
     LEFT JOIN end_dates e ON e.target_id = p.id AND e.status = 'pending'
     WHERE p.site_id = ? AND p.deleted_at IS NULL AND p.id > ? ORDER BY p.id LIMIT ?";

async fn pages(
    conn: &mut SqliteConnection,
    site: &Site,
    texts: &Texts,
    names: &mut Names,
    counts: &mut Counts,
) -> Done<()> {
    let parts: Vec<(String, String)> = sqlx::query_as(
        "SELECT id, title FROM pages
         WHERE site_id = ? AND page_kind = 'part' AND deleted_at IS NULL",
    )
    .bind(&site.id)
    .fetch_all(&mut *conn)
    .await?;
    let parts = parts.into_iter().map(|(id, title)| {
        let file = part_file(&id, &title);
        (id, file)
    });
    names.parts.extend(parts);

    let mut list = List::begin(texts, "pages.json".into()).await?;
    let mut last = String::new();
    while let Some(rows) = page_rows(conn, &site.id, &mut last).await? {
        let mut entries = Vec::with_capacity(rows.len());
        for row in &rows {
            let (draft, live) = row.versions()?;
            let address = row.page_kind == "page";
            let mut entry = row.facts();
            entry.extend(draft.json(address));
            if let Some(live) = live.filter(|_| row.changed()) {
                entry.insert("online".into(), live.json(address).into());
            }
            entries.push(entry.into());
            counts.pages += u64::from(address);
        }
        list.add(&entries).await?;
    }
    list.end().await?;

    let mut last = String::new();
    while let Some(rows) = page_rows(conn, &site.id, &mut last).await? {
        let said = rows.iter().flat_map(|row| {
            let live = row.published_tree_json.as_deref().unwrap_or_default();
            let live_seo = row.published_seo_json.as_deref().unwrap_or_default();
            [row.tree_json.as_str(), &row.seo_json, live, live_seo]
        });
        learn_files(conn, said, names).await?;
        for row in &rows {
            let Some(name) = row.file() else { continue };
            let (draft, live) = row.versions()?;
            let shown = live.as_ref().unwrap_or(&draft);
            let mut front = Front::default();
            front.put("title", shown.title.as_str());
            if row.page_kind == "page" {
                front.put("slug", shown.slug.as_str());
            }
            let about = shown.seo.get("description").cloned();
            front.offer("description", about.unwrap_or_default());
            front.offer("date", moment(row.published_at));
            front.put("draft", live.is_none());
            front.offer("lang", json!(row.lang));
            let mut own = row.facts();
            own.insert("seo".into(), shown.seo.clone().into());
            front.own(own);
            let body = Writer::at(&name, names).page(&shown.root);
            texts.whole(name, front.before(&body)).await?;
        }
    }
    Ok(())
}

async fn page_rows(
    conn: &mut SqliteConnection,
    site_id: &str,
    last: &mut String,
) -> Result<Option<Vec<PageRow>>, sqlx::Error> {
    let rows: Vec<PageRow> = sqlx::query_as(PAGE_ROWS)
        .bind(site_id)
        .bind(&*last)
        .bind(PAGES)
        .fetch_all(conn)
        .await?;
    let Some(end) = rows.last() else {
        return Ok(None);
    };
    last.clone_from(&end.id);
    Ok(Some(rows))
}

// -------------------------------------------------------------- the items

#[derive(sqlx::FromRow)]
struct ItemRow {
    id: String,
    slug: String,
    data_json: String,
    seo_json: String,
    position: i64,
    created_at: i64,
    updated_at: i64,
    published_at: Option<i64>,
    first_published_at: Option<i64>,
    published_slug: Option<String>,
    published_data_json: Option<String>,
    published_seo_json: Option<String>,
    sample: bool,
    lang: Option<String>,
    group_id: Option<String>,
    goes_online_at: Option<i64>,
    ends_at: Option<i64>,
}

/// One version of an item.
struct ItemText {
    slug: String,
    data: Data,
    seo: Map<String, Value>,
}

impl ItemText {
    fn json(&self, collection: &Collection) -> Map<String, Value> {
        let mut out = Map::new();
        out.insert("slug".into(), self.slug.clone().into());
        out.insert("address".into(), address(collection, &self.slug));
        out.insert(
            "title".into(),
            value::item_title(collection.title_field.as_deref(), &self.data, &self.slug).into(),
        );
        out.insert("data".into(), self.data.clone().into());
        out.insert("seo".into(), self.seo.clone().into());
        out
    }
}

fn address(collection: &Collection, slug: &str) -> Value {
    let route = collection.route.as_deref();
    json!(route.map(|route| format!("/{}", item_path(route, slug))))
}

impl ItemRow {
    fn versions(&self) -> Result<(ItemText, Option<ItemText>), DbError> {
        let of = |slug: &str, data: &str, seo: &str| {
            Ok::<_, DbError>(ItemText {
                slug: slug.to_owned(),
                data: decode(data)?,
                seo: decode(seo)?,
            })
        };
        let draft = of(&self.slug, &self.data_json, &self.seo_json)?;
        let live = match (
            &self.published_slug,
            &self.published_data_json,
            &self.published_seo_json,
        ) {
            (Some(slug), Some(data), Some(seo)) if self.published_at.is_some() => {
                Some(of(slug, data, seo)?)
            }
            _ => None,
        };
        Ok((draft, live))
    }

    fn changed(&self) -> bool {
        self.published_at.is_some()
            && (Some(&self.slug) != self.published_slug.as_ref()
                || Some(&self.data_json) != self.published_data_json.as_ref()
                || Some(&self.seo_json) != self.published_seo_json.as_ref())
    }

    fn facts(&self) -> Map<String, Value> {
        let mut out = Map::new();
        out.insert("id".into(), self.id.clone().into());
        let state = state(self.published_at.is_some(), self.changed());
        out.insert("state".into(), state.into());
        out.insert("createdAt".into(), moment(Some(self.created_at)));
        out.insert("updatedAt".into(), moment(Some(self.updated_at)));
        out.insert("publishedAt".into(), moment(self.published_at));
        out.insert("firstPublishedAt".into(), moment(self.first_published_at));
        out.insert("position".into(), self.position.into());
        put(&mut out, "goesOnlineAt", moment(self.goes_online_at));
        put(&mut out, "endsAt", moment(self.ends_at));
        put(&mut out, "language", json!(self.lang));
        put(&mut out, "translationGroup", json!(self.group_id));
        if self.sample {
            out.insert("example".into(), true.into());
        }
        out
    }
}

async fn items(
    conn: &mut SqliteConnection,
    collection: &Collection,
    fields: &[Field],
    texts: &Texts,
    names: &mut Names,
    counts: &mut Counts,
) -> Done<()> {
    let folder = format!("content/{}", collection.slug);
    let mut list = List::begin(texts, format!("{folder}.json")).await?;
    // All ids in order once. Asking for "the next 200" would sort the whole
    // collection for each of them.
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM items WHERE collection_id = ? AND deleted_at IS NULL ORDER BY id",
    )
    .bind(&collection.id)
    .fetch_all(&mut *conn)
    .await?;
    for ids in ids.chunks(ITEMS) {
        let rows = item_rows(conn, ids).await?;
        let mut entries = Vec::with_capacity(rows.len());
        for row in &rows {
            let (draft, live) = row.versions()?;
            let mut entry = row.facts();
            entry.extend(draft.json(collection));
            if let Some(live) = live.filter(|_| row.changed()) {
                entry.insert("online".into(), live.json(collection).into());
            }
            entries.push(entry.into());
        }
        counts.items += rows.len() as u64;
        list.add(&entries).await?;
    }
    list.end().await?;

    for ids in ids.chunks(ITEMS) {
        let rows = item_rows(conn, ids).await?;
        let mut shown = Vec::with_capacity(rows.len());
        for row in &rows {
            let (draft, live) = row.versions()?;
            shown.push((live.is_none(), live.unwrap_or(draft)));
        }
        let said = rows.iter().flat_map(|row| {
            let live = row.published_data_json.as_deref().unwrap_or_default();
            let live_seo = row.published_seo_json.as_deref().unwrap_or_default();
            [row.data_json.as_str(), &row.seo_json, live, live_seo]
        });
        learn_files(conn, said, names).await?;
        learn_items(
            conn,
            fields,
            shown.iter().map(|(_, text)| &text.data),
            names,
        )
        .await?;
        for (row, (draft, text)) in rows.iter().zip(&shown) {
            // The address of the draft: no two items of a type share one.
            let name = format!("{folder}/{}.md", row.slug);
            let mut front = Front::default();
            let writer = Writer::at(&name, names);
            let (field, body) = writer.item(fields, &text.data, &mut front);
            let title =
                value::item_title(collection.title_field.as_deref(), &text.data, &text.slug);
            front.offer("title", title);
            front.offer("slug", text.slug.as_str());
            front.offer("date", moment(row.first_published_at));
            front.offer("draft", *draft);
            front.offer("lang", json!(row.lang));
            let mut own = row.facts();
            own.insert("type".into(), collection.slug.clone().into());
            own.insert("slug".into(), text.slug.clone().into());
            put(&mut own, "address", address(collection, &text.slug));
            put(&mut own, "body", json!(field));
            own.insert("seo".into(), text.seo.clone().into());
            front.own(own);
            texts.whole(name, front.before(&body)).await?;
        }
    }
    Ok(())
}

async fn item_rows(
    conn: &mut SqliteConnection,
    ids: &[String],
) -> Result<Vec<ItemRow>, sqlx::Error> {
    sqlx::query_as(
        "SELECT i.id, i.slug, i.data_json, i.seo_json, i.position, i.created_at, i.updated_at,
                i.published_at, i.first_published_at, i.published_slug, i.published_data_json,
                i.published_seo_json, i.sample, t.lang, t.group_id,
                s.due_at AS goes_online_at, e.due_at AS ends_at
         FROM items i
         LEFT JOIN translations t ON t.target_id = i.id
         LEFT JOIN schedules s ON s.target_id = i.id AND s.status = 'pending'
         LEFT JOIN end_dates e ON e.target_id = i.id AND e.status = 'pending'
         WHERE i.id IN (SELECT value FROM json_each(?)) ORDER BY i.id",
    )
    .bind(json!(ids).to_string())
    .fetch_all(conn)
    .await
}

/// Learn what the items are called that these ones name.
async fn learn_items<'a>(
    conn: &mut SqliteConnection,
    fields: &[Field],
    all: impl Iterator<Item = &'a Data>,
    names: &mut Names,
) -> Done<()> {
    names.items.clear();
    let mut ids = BTreeSet::new();
    for data in all {
        ids.extend(value::references(fields, data).iter().map(|link| link.id));
    }
    if ids.is_empty() {
        return Ok(());
    }
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT i.id, c.slug, i.slug FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE i.deleted_at IS NULL AND i.id IN (SELECT value FROM json_each(?))",
    )
    .bind(json!(ids).to_string())
    .fetch_all(conn)
    .await?;
    let named = rows
        .into_iter()
        .map(|(id, of, slug)| (id, format!("{of}/{slug}")));
    names.items.extend(named);
    Ok(())
}
