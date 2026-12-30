//! Search in the texts of a site: drafts of pages, layouts, shared sections and
//! items, and the names and descriptions of files.
//!
//! There is no index to keep. The rows are read one after the other and thrown
//! away, so a search costs no memory and saving costs nothing more. One answer
//! reads a fixed amount of text and says when it did not get to the end.

use crate::own_roles::Within;
use crate::standing::{self, item_changed, page_changed, Standing};
use crate::stop::Watch;
use crate::{collections, translations, DbError};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use futures_util::TryStreamExt;
use gesso_core::changes::{self, Node};
use gesso_core::content::{self, Field, FieldType, Target};
use gesso_core::find::{contact, Place, Query, Rank, Room, Text};
use gesso_core::reach::Reach;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection};
use std::borrow::Cow;
use std::cmp::Reverse;
use std::collections::HashMap;

/// Most places in one answer.
pub const MAX_LIMIT: usize = 50;
/// How much text one answer reads: some 14,000 posts of a common length.
pub const MAX_READ: usize = 96 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// What the caller knows: the menu, the header and the footer.
    Menu,
    Page,
    Layout,
    /// A shared section.
    Section,
    Media,
    Item,
}

impl Kind {
    /// In the order they are read. The one that can be long is the last.
    pub const ALL: [Self; 6] = [
        Self::Menu,
        Self::Page,
        Self::Layout,
        Self::Section,
        Self::Media,
        Self::Item,
    ];

    pub(crate) fn page_kind(self) -> &'static str {
        match self {
            Self::Layout => "item_template",
            Self::Section => "part",
            _ => "page",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Visitors see it, in whatever version.
    Live,
    /// The draft differs from what visitors see.
    Changed,
    /// It goes live at a time that somebody chose.
    Scheduled,
    /// Not on the site and not planned.
    Draft,
}

impl Status {
    pub fn read(raw: &str) -> Option<Self> {
        Some(match raw {
            "live" => Self::Live,
            "changed" => Self::Changed,
            "scheduled" => Self::Scheduled,
            "draft" => Self::Draft,
            _ => return None,
        })
    }

    pub(crate) fn sql(self, kind: Kind) -> &'static str {
        macro_rules! planned {
            ($t:literal) => {
                concat!(
                    $t,
                    ".id IN (SELECT target_id FROM schedules WHERE status = 'pending')"
                )
            };
        }
        match (self, kind) {
            (Self::Live, Kind::Item) => " AND i.published_at IS NOT NULL",
            (Self::Live, _) => " AND p.published_at IS NOT NULL",
            (Self::Changed, Kind::Item) => concat!(" AND ", item_changed!()),
            (Self::Changed, _) => concat!(" AND ", page_changed!()),
            (Self::Scheduled, Kind::Item) => concat!(" AND ", planned!("i")),
            (Self::Scheduled, _) => concat!(" AND ", planned!("p")),
            (Self::Draft, Kind::Item) => {
                concat!(" AND i.published_at IS NULL AND NOT ", planned!("i"))
            }
            (Self::Draft, _) => concat!(" AND p.published_at IS NULL AND NOT ", planned!("p")),
        }
    }
}

/// A text that is not stored here.
#[derive(Debug, Clone)]
pub struct Entry {
    pub id: String,
    pub text: String,
    /// Where it leads. Read when it is a number or a mailbox.
    pub href: String,
}

pub struct Ask<'a> {
    pub site_id: &'a str,
    pub text: &'a str,
    pub kinds: &'a [Kind],
    /// Files and the menu have none, so they are left out with one.
    pub status: Option<Status>,
    pub limit: usize,
    /// [`Answer::next`] of the answer before.
    pub after: Option<&'a str>,
    pub menu: &'a [Entry],
    /// Bytes of drafts to read before this answer ends: [`MAX_READ`].
    pub read: usize,
    /// Whose pages and items are looked at. Files and the menu are for all.
    pub reach: &'a Reach,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub kind: Kind,
    pub id: String,
    pub title: String,
    /// Of an item.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection_id: Option<String>,
    /// The field of an item, or the block of a page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    /// The words around it.
    pub before: String,
    pub found: String,
    pub after: String,
    /// The title has it, so the words above only repeat the title.
    pub in_title: bool,
    /// Where visitors find it, or will.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// What visitors see, and what waits. Only pages and items have it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standing: Option<Standing>,
    /// What its language is called, on a site with several.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    #[serde(skip)]
    order: Order,
}

/// The best first, and of two that are as good the last edited.
type Order = (Rank, Reverse<i64>, String);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Answer {
    pub hits: Vec<Hit>,
    pub searched: Searched,
    /// There is more to show, or more to read.
    pub next: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Searched {
    /// Pages, items and files that were read, with those of the answers before.
    pub read: i64,
    pub all: i64,
}

/// Where an answer ended.
#[derive(Clone, Serialize, Deserialize)]
struct Cursor {
    /// How many of [`Kind::ALL`] are done, and the last row of the next.
    kind: usize,
    row: i64,
    read: i64,
    /// The last place that was shown of what was read from here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last: Option<(Rank, i64, String)>,
}

fn refused(field: &'static str, message: &str) -> DbError {
    DbError::Refused {
        field,
        message: message.into(),
    }
}

struct Search<'q> {
    query: &'q Query,
    room: Room,
    hits: Vec<Hit>,
    limit: usize,
    last: Option<Order>,
    /// Something good enough was left out for lack of room.
    more: bool,
    read: i64,
    left: usize,
}

/// A row that may have what is searched for.
struct Candidate<'a> {
    kind: Kind,
    id: &'a str,
    updated_at: i64,
}

impl Search<'_> {
    /// Whether a match that is at best `rank` would be shown.
    fn is_open(&mut self, rank: Rank, row: &Candidate) -> bool {
        let full = self.hits.len() == self.limit;
        let worst = self.hits.last().filter(|_| full);
        let open = worst.is_none_or(|worst| {
            let (worst, Reverse(at), id) = &worst.order;
            (rank, Reverse(row.updated_at), row.id) < (*worst, Reverse(*at), id.as_str())
        });
        self.more |= !open;
        open
    }

    fn keep(&mut self, hit: Hit) {
        if self.last.as_ref().is_some_and(|last| hit.order <= *last) {
            return;
        }
        let at = self.hits.partition_point(|kept| kept.order < hit.order);
        self.hits.insert(at, hit);
        if self.hits.len() > self.limit {
            self.hits.pop();
            self.more = true;
        }
    }

    /// Count a row, and say whether the next one is still read.
    fn count(&mut self, bytes: usize) -> bool {
        self.read += 1;
        self.left = self.left.saturating_sub(bytes);
        self.left > 0
    }

    fn find<'t>(&self, row: &Candidate, texts: &'t [Part<'t>]) -> Option<Hit> {
        let (nr, place) = self.query.best(texts.iter().map(|part| Text {
            text: &part.text,
            rich: part.rich,
            rank: part.rank,
        }))?;
        let Place {
            rank,
            before,
            found,
            after,
        } = place;
        Some(Hit {
            kind: row.kind,
            id: row.id.to_owned(),
            title: String::new(),
            collection_id: None,
            at: texts[nr].at.clone(),
            before,
            found,
            after,
            in_title: texts[nr].rank == Rank::Title,
            path: None,
            standing: None,
            language: None,
            order: (rank, Reverse(row.updated_at), row.id.to_owned()),
        })
    }
}

/// Places with the words or the number of `ask.text`, the best first.
pub async fn search_in(conn: &mut SqliteConnection, ask: &Ask<'_>) -> Result<Answer, DbError> {
    if ask.text.len() > gesso_core::find::MAX {
        return Err(refused("q", "This search is too long."));
    }
    let Some(query) = Query::read(ask.text) else {
        return Err(refused("q", "Type at least two letters to search."));
    };
    let start = match ask.after {
        Some(raw) => {
            let cursor = URL_SAFE_NO_PAD.decode(raw).ok();
            cursor
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .ok_or_else(|| refused("after", "Search again to see more."))?
        }
        None => Cursor {
            kind: 0,
            row: i64::MAX,
            read: 0,
            last: None,
        },
    };
    let mut search = Search {
        query: &query,
        room: Room::default(),
        hits: Vec::new(),
        limit: ask.limit.clamp(1, MAX_LIMIT),
        last: start
            .last
            .clone()
            .map(|(rank, at, id)| (rank, Reverse(at), id)),
        more: false,
        read: start.read,
        left: ask.read,
    };
    let kinds: Vec<Kind> = (Kind::ALL.into_iter())
        .filter(|kind| ask.kinds.contains(kind))
        .filter(|kind| ask.status.is_none() || !matches!(kind, Kind::Menu | Kind::Media))
        .collect();
    let watch = Watch::over(conn).await?;
    let mut stopped = None;
    for (nr, kind) in kinds.iter().enumerate().skip(start.kind) {
        let below = if nr == start.kind {
            start.row
        } else {
            i64::MAX
        };
        let row = match kind {
            Kind::Menu => {
                menu(&mut search, ask.menu);
                None
            }
            Kind::Media => media(conn, &mut search, below).await?,
            Kind::Item => items(conn, &mut search, ask, below).await?,
            kind => pages(conn, &mut search, ask, *kind, below).await?,
        };
        if let Some(row) = row {
            stopped = Some((nr, row));
            break;
        }
    }
    let mut searched = Searched {
        read: search.read,
        all: search.read,
    };
    if stopped.is_some() {
        searched.all = 0;
        for kind in &kinds {
            searched.all += count(conn, ask, *kind).await?;
        }
    }
    let next = match (search.hits.last(), stopped) {
        (Some(last), _) if search.more => {
            let (rank, Reverse(at), id) = last.order.clone();
            Some(Cursor {
                last: Some((rank, at, id)),
                ..start
            })
        }
        (_, Some((kind, row))) => Some(Cursor {
            kind,
            row,
            read: search.read,
            last: None,
        }),
        _ => None,
    };
    let mut hits = search.hits;
    let ids = hits.iter().map(|hit| &*hit.id);
    let mut languages = translations::names_of(conn, ask.site_id, ids).await?;
    for hit in &mut hits {
        hit.language = languages.remove(&hit.id);
        let target = match hit.kind {
            Kind::Item => Target::item(&hit.id),
            Kind::Page | Kind::Layout | Kind::Section => Target::page(&hit.id),
            Kind::Menu | Kind::Media => continue,
        };
        hit.standing = standing::of(conn, &target).await?;
    }
    watch.done(conn).await?;
    Ok(Answer {
        hits,
        searched,
        next: next
            .map(|next| serde_json::to_vec(&next).map(|bytes| URL_SAFE_NO_PAD.encode(bytes)))
            .transpose()?,
    })
}

fn menu(search: &mut Search, entries: &[Entry]) {
    for entry in entries {
        let row = Candidate {
            kind: Kind::Menu,
            id: &entry.id,
            updated_at: 0,
        };
        let mut texts = vec![plain(None, &entry.text, Rank::Title)];
        texts.extend(contact(&entry.href).map(|href| plain(None, href, Rank::Text)));
        if let Some(mut hit) = search.find(&row, &texts) {
            hit.title.clone_from(&entry.text);
            search.keep(hit);
        }
    }
}

/// The part of a query that both reading and counting need.
fn from(qb: &mut QueryBuilder<Sqlite>, ask: &Ask, kind: Kind) {
    match kind {
        // By row, which is how they lie on the disk.
        Kind::Item => qb
            .push(" FROM items i NOT INDEXED WHERE i.collection_id IN (SELECT id FROM collections WHERE site_id = ")
            .push_bind(ask.site_id)
            .push(") AND i.deleted_at IS NULL"),
        Kind::Media => qb.push(" FROM media m WHERE true"),
        kind => qb
            .push(" FROM pages p WHERE p.site_id = ")
            .push_bind(ask.site_id)
            .push(" AND p.deleted_at IS NULL AND p.page_kind = ")
            .push_bind(kind.page_kind()),
    };
    match kind {
        _ if !ask.reach.is_limited() => {}
        Kind::Menu | Kind::Media => {}
        Kind::Item => {
            qb.push(" AND ").push(ask.reach.items("i"));
        }
        _ => {
            qb.push(" AND ").push(ask.reach.pages("p"));
        }
    }
    if let Some(status) = ask.status {
        qb.push(status.sql(kind));
    }
}

async fn count(conn: &mut SqliteConnection, ask: &Ask<'_>, kind: Kind) -> Result<i64, DbError> {
    if kind == Kind::Menu {
        return Ok(0);
    }
    let mut qb = QueryBuilder::new("SELECT count(*)");
    from(&mut qb, ask, kind);
    Ok(qb.build_query_scalar().fetch_one(conn).await?)
}

/// Read pages below a row. Returns the row where it stopped before the end.
async fn pages(
    conn: &mut SqliteConnection,
    search: &mut Search<'_>,
    ask: &Ask<'_>,
    kind: Kind,
    below: i64,
) -> Result<Option<i64>, DbError> {
    let mut qb = QueryBuilder::new(
        "SELECT p.rowid, p.id, p.title, COALESCE(p.published_slug, p.slug) AS slug, p.updated_at,
                p.tree_json, p.seo_json",
    );
    from(&mut qb, ask, kind);
    qb.push(" AND p.rowid < ").push_bind(below);
    qb.push(" ORDER BY p.rowid DESC");
    let mut rows = qb.build().fetch(conn);
    while let Some(stored) = rows.try_next().await? {
        let id: &str = stored.try_get(1)?;
        let title: &str = stored.try_get(2)?;
        // Only a page has an address that people know.
        let slug: &str = match kind {
            Kind::Page => stored.try_get(3)?,
            _ => "",
        };
        let row = Candidate {
            kind,
            id,
            updated_at: stored.try_get(4)?,
        };
        let (tree, seo): (&str, &str) = (stored.try_get(5)?, stored.try_get(6)?);
        search.room.clear();
        search.room.json(tree, None);
        search.room.json(seo, None);
        search.room.title(slug);
        search.room.title(title);
        // The look does not know which blocks are headings.
        let look = search.query.look(&search.room);
        let look = look.map(|rank| rank.min(Rank::Heading));
        if look.is_some_and(|rank| search.is_open(rank, &row)) {
            let tree: content::Node = serde_json::from_str(tree)?;
            let seo: Map<String, Value> = serde_json::from_str(seo)?;
            let mut texts = vec![
                plain(None, title, Rank::Title),
                plain(None, slug, Rank::Text),
            ];
            texts_of_blocks(&changes::editor_tree(&tree, &seo), &mut texts);
            texts_for_google(&seo, &mut texts);
            if let Some(mut hit) = search.find(&row, &texts) {
                title.clone_into(&mut hit.title);
                hit.path = (kind == Kind::Page).then(|| content::address::url_path(slug));
                search.keep(hit);
            }
        }
        if !search.count(tree.len() + seo.len()) {
            return Ok(Some(stored.try_get(0)?));
        }
    }
    Ok(None)
}

/// One text of a page or an item.
struct Part<'a> {
    /// Its block or field.
    at: Option<String>,
    text: Cow<'a, str>,
    rich: bool,
    rank: Rank,
}

type Texts<'a> = Vec<Part<'a>>;

fn plain<'a>(at: Option<String>, text: impl Into<Cow<'a, str>>, rank: Rank) -> Part<'a> {
    Part {
        at,
        text: text.into(),
        rich: false,
        rank,
    }
}

fn texts_of_blocks(node: &Node, out: &mut Texts) {
    let id = || Some(node.id.clone());
    let is_rich = node.props.get("rich") == Some(&Value::Bool(true));
    let rank = match node.kind.as_str() {
        "heading" => Rank::Heading,
        _ => Rank::Text,
    };
    let mut words = |key: &str, value: &str| match key {
        "text" | "label" => out.push(Part {
            rich: is_rich,
            ..plain(id(), value.to_owned(), rank)
        }),
        "alt" => out.push(plain(id(), value.to_owned(), Rank::Text)),
        "href" => {
            let href = match node.kind.as_str() {
                "embed" => gesso_render::map_place(value),
                _ => contact(value).map(str::to_owned),
            };
            out.extend(href.map(|href| plain(id(), href, Rank::Text)));
        }
        _ => {}
    };
    if let Some(text) = &node.content {
        words("text", text);
    }
    for (key, value) in &node.props {
        match value {
            Value::String(value) => words(key, value),
            // What a page says instead of the words of a shared section.
            Value::Object(blocks) if key == "own" => {
                let said = blocks.values().filter_map(Value::as_object).flatten();
                for (key, value) in said {
                    words(key, value.as_str().unwrap_or_default());
                }
            }
            Value::Object(_) if key == gesso_core::addons::FIELDS => {
                gesso_core::addons::each(value, &mut words);
            }
            _ => {}
        }
    }
    for child in &node.children {
        texts_of_blocks(child, out);
    }
}

/// What a result list of a search engine shows.
fn texts_for_google(seo: &Map<String, Value>, out: &mut Texts) {
    for key in ["title", "description"] {
        if let Some(text) = seo.get(key).and_then(Value::as_str) {
            out.push(plain(None, text.to_owned(), Rank::Text));
        }
    }
}

async fn media(
    conn: &mut SqliteConnection,
    search: &mut Search<'_>,
    below: i64,
) -> Result<Option<i64>, DbError> {
    let mut rows = sqlx::query(
        "SELECT rowid, id, original_name, alt, created_at, ext FROM media WHERE rowid < ?
         ORDER BY rowid DESC",
    )
    .bind(below)
    .fetch(conn);
    while let Some(stored) = rows.try_next().await? {
        let (id, name, alt): (&str, &str, &str) =
            (stored.try_get(1)?, stored.try_get(2)?, stored.try_get(3)?);
        let row = Candidate {
            kind: Kind::Media,
            id,
            updated_at: stored.try_get(4)?,
        };
        let texts = [plain(None, name, Rank::Title), plain(None, alt, Rank::Text)];
        if let Some(mut hit) = search.find(&row, &texts) {
            name.clone_into(&mut hit.title);
            hit.path = Some(format!("/media/{id}.{}", stored.try_get::<&str, _>(5)?));
            search.keep(hit);
        }
        if !search.count(name.len() + alt.len()) {
            return Ok(Some(stored.try_get(0)?));
        }
    }
    Ok(None)
}

struct Shape {
    fields: Vec<Field>,
    title_key: Option<String>,
    route: Option<String>,
    /// A choice is shown as a word that is not stored in the item.
    has_label: bool,
}

async fn items(
    conn: &mut SqliteConnection,
    search: &mut Search<'_>,
    ask: &Ask<'_>,
    below: i64,
) -> Result<Option<i64>, DbError> {
    let words = ask.text.split_whitespace().filter_map(Query::read);
    let words: Vec<Query> = words.collect();
    let mut shapes: HashMap<String, Shape> = HashMap::new();
    for collection in collections::list_in(conn, ask.site_id).await? {
        shapes.insert(
            collection.id.clone(),
            Shape {
                fields: Vec::new(),
                title_key: collection.title_field,
                route: collection.route,
                has_label: false,
            },
        );
    }
    for field in collections::list_site_fields_in(conn, ask.site_id).await? {
        if let Some(shape) = shapes.get_mut(&field.collection_id) {
            // One of several words is enough to look closer.
            shape.has_label |= labels(&field).any(|(_, text)| {
                let (rich, rank) = (false, Rank::Text);
                (words.iter()).any(|word| word.best([Text { text, rich, rank }]).is_some())
            });
            shape.fields.push(field);
        }
    }
    let mut qb = QueryBuilder::new(
        "SELECT i.rowid, i.id, i.collection_id, COALESCE(i.published_slug, i.slug) AS slug,
                i.updated_at, i.data_json, i.seo_json",
    );
    from(&mut qb, ask, Kind::Item);
    qb.push(" AND i.rowid < ").push_bind(below);
    qb.push(" ORDER BY i.rowid DESC");
    let mut rows = qb.build().fetch(conn);
    while let Some(stored) = rows.try_next().await? {
        let id: &str = stored.try_get(1)?;
        let collection_id: &str = stored.try_get(2)?;
        let Some(shape) = shapes.get(collection_id) else {
            continue;
        };
        let slug: &str = stored.try_get(3)?;
        let row = Candidate {
            kind: Kind::Item,
            id,
            updated_at: stored.try_get(4)?,
        };
        let (data, seo): (&str, &str) = (stored.try_get(5)?, stored.try_get(6)?);
        let title_key = shape.title_key.as_deref();
        search.room.clear();
        search.room.title(slug);
        search.room.json(seo, None);
        search.room.json(data, title_key);
        let look = search.query.look(&search.room);
        let look = look.or(shape.has_label.then_some(Rank::Text));
        if look.is_some_and(|rank| search.is_open(rank, &row)) {
            let data: Map<String, Value> = serde_json::from_str(data)?;
            let seo: Map<String, Value> = serde_json::from_str(seo)?;
            let title = title_key.and_then(|key| data.get(key)?.as_str());
            let title = title.map(str::trim).filter(|title| !title.is_empty());
            let title = title.unwrap_or(slug);
            let mut texts = vec![
                plain(title_key.map(str::to_owned), title, Rank::Title),
                plain(None, slug, Rank::Text),
            ];
            for field in &shape.fields {
                if title_key != Some(&field.key) {
                    texts_of_field(field, &data, &mut texts);
                }
            }
            texts_for_google(&seo, &mut texts);
            if let Some(mut hit) = search.find(&row, &texts) {
                title.clone_into(&mut hit.title);
                hit.collection_id = Some(collection_id.to_owned());
                hit.path = shape
                    .route
                    .as_ref()
                    .map(|route| format!("/{route}/{slug}/"));
                search.keep(hit);
            }
        }
        if !search.count(data.len() + seo.len()) {
            return Ok(Some(stored.try_get(0)?));
        }
    }
    Ok(None)
}

/// Choices that are shown with another word than the one that is stored.
fn labels(field: &Field) -> impl Iterator<Item = (&str, &str)> {
    let own = field.options.options.iter();
    let rows = (field.options.fields.iter()).flat_map(|field| &field.options.options);
    own.chain(rows)
        .filter(|choice| !choice.label.is_empty() && choice.label != choice.value)
        .map(|choice| (choice.value.as_str(), choice.label.as_str()))
}

fn texts_of_field(field: &Field, data: &Map<String, Value>, out: &mut Texts) {
    let Some(value) = data.get(&field.key) else {
        return;
    };
    let mut push = |kind: FieldType, value: &Value| {
        let text = match value {
            Value::String(text) => text.clone(),
            Value::Number(number) => number.to_string(),
            _ => return,
        };
        let text = match kind {
            FieldType::Text
            | FieldType::LongText
            | FieldType::RichText
            | FieldType::Number
            | FieldType::Email => text,
            FieldType::Url => match contact(&text) {
                Some(text) => text.to_owned(),
                None => return,
            },
            FieldType::Select => match labels(field).find(|(value, _)| *value == text) {
                Some((_, label)) => label.to_owned(),
                None => text,
            },
            _ => return,
        };
        out.push(Part {
            rich: kind == FieldType::RichText,
            ..plain(Some(field.key.clone()), text, Rank::Text)
        });
    };
    match value {
        Value::Array(rows) if field.field_type == FieldType::Repeater => {
            for row in rows.iter().filter_map(Value::as_object) {
                for sub in &field.options.fields {
                    if let Some(value) = row.get(&sub.key) {
                        push(sub.field_type, value);
                    }
                }
            }
        }
        Value::Array(chosen) => chosen
            .iter()
            .for_each(|value| push(field.field_type, value)),
        value => push(field.field_type, value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::tests::{field, posts, Posts};
    use crate::{parts, Right};
    use gesso_core::content::{ItemStatus, Page};
    use serde_json::json;

    async fn world() -> Posts {
        let choice = json!({ "options": [{ "value": "a", "label": "Vegetarian" }] });
        let rows = json!({ "fields": [
            { "key": "who", "name": "Who", "type": "text" },
            { "key": "note", "name": "Note", "type": "richtext" },
        ] });
        posts(vec![
            field("title", FieldType::Text, json!({})),
            field("body", FieldType::RichText, json!({})),
            field("phone", FieldType::Url, json!({})),
            field("diet", FieldType::Select, choice),
            field("rows", FieldType::Repeater, rows),
        ])
        .await
    }

    async fn page(posts: &Posts, slug: &str, tree: Value) -> Page {
        let page = Page {
            id: content::new_id(),
            site_id: posts.collection.site_id.clone(),
            slug: slug.into(),
            title: format!("Page {slug}"),
            tree: serde_json::from_value(tree).unwrap(),
            seo: Map::new(),
            updated_at: 0,
        };
        crate::pages::create(&posts.pool, page).await.unwrap()
    }

    /// An id that says what it is.
    fn id(name: &str) -> String {
        format!("{name:0>26}")
    }

    fn tree(children: Value) -> Value {
        json!({ "id": id("T"), "kind": "container", "children": children })
    }

    impl Posts {
        async fn answer(&self, ask: Ask<'_>) -> Result<Answer, DbError> {
            let mut conn = self.pool.acquire().await.unwrap();
            search_in(&mut conn, &ask).await
        }

        fn ask<'a>(&'a self, text: &'a str) -> Ask<'a> {
            Ask {
                site_id: &self.collection.site_id,
                text,
                kinds: &Kind::ALL,
                status: None,
                limit: 50,
                after: None,
                menu: &[],
                read: MAX_READ,
                reach: &Reach::Everywhere,
            }
        }

        /// What was found, as `kind title at: words`.
        async fn find(&self, text: &str) -> Vec<String> {
            let answer = self.answer(self.ask(text)).await.unwrap();
            assert_eq!(answer.next, None);
            answer.hits.iter().map(line).collect()
        }
    }

    fn line(hit: &Hit) -> String {
        let kind = format!("{:?}", hit.kind).to_lowercase();
        let at = hit.at.as_deref().unwrap_or("-");
        let at = at.trim_start_matches('0');
        format!("{kind} {} {at}: {}", hit.title, hit.found)
    }

    #[tokio::test]
    async fn one_number_is_found_in_every_place_and_spelling() {
        let posts = world().await;
        let text = |id: &str, text: &str| json!({ "id": super::tests::id(id), "kind": "text", "text": text });
        let site = posts.collection.site_id.clone();
        page(
            &posts,
            "contact",
            tree(json!([
                { "id": id("HEAD"), "kind": "heading", "text": "Call (555) 0100" },
                text("TEXT", "Or come by"),
            ])),
        )
        .await;
        // The number is behind a link, and not in its words.
        let mut linked = page(
            &posts,
            "visit",
            tree(json!([
                { "id": id("CA"), "kind": "link", "text": "Call us" },
            ])),
        )
        .await;
        let seo = json!({ "import": { "nodes": { id("CA"): { "href": "tel:+1-212-555-0100" } } } });
        linked.seo = seo.as_object().unwrap().clone();
        crate::pages::update(&posts.pool, &linked).await.unwrap();
        let mut conn = posts.pool.acquire().await.unwrap();
        let block = serde_json::from_value(text("F", "Phone 555 - 0100")).unwrap();
        parts::create_in(
            &mut conn,
            &site,
            "Contact line",
            block,
            Map::new(),
            Right::Design,
        )
        .await
        .unwrap();
        let layout = Page {
            id: content::new_id(),
            site_id: site,
            slug: String::new(),
            title: "Post layout".into(),
            tree: serde_json::from_value(tree(json!([text("Y", "555.0100")]))).unwrap(),
            seo: Map::new(),
            updated_at: 0,
        };
        let collection = &posts.collection.id;
        crate::pages::create_template_in(&mut conn, collection, layout, Right::Design)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO media (id, kind, mime, ext, bytes, width, height, original_name, alt, created_at)
             VALUES (?, 'image', 'image/png', 'png', 1, 1, 1, 'sign.png', 'A sign with 5550100', 1)",
        )
        .bind("a".repeat(64))
        .execute(&mut *conn)
        .await
        .unwrap();
        drop(conn);
        let draft = ItemStatus::Draft;
        let data = json!({ "title": "Plain", "body": "<p>Dial <b>5550100</b>.</p>" });
        posts.add("plain", draft, data).await;
        let data = json!({ "title": "Field", "phone": "tel:5550100" });
        posts.add("field", draft, data).await;
        let data =
            json!({ "title": "Rows", "rows": [{ "who": "Ann", "note": "<p>555 01 00</p>" }] });
        posts.add("rows", draft, data).await;
        let data = json!({ "title": "Other", "body": "<p>5550101</p>" });
        posts.add("other", draft, data).await;
        let menu = [
            Entry {
                id: "0".into(),
                text: "Home".into(),
                href: "/5550100/".into(),
            },
            Entry {
                id: "1".into(),
                text: "Ring".into(),
                href: "tel:5550100".into(),
            },
        ];
        let mut wanted = vec![
            "page Page contact HEAD: 555) 0100",
            "page Page visit CA: 555-0100",
            "section Contact line F: 555 - 0100",
            "layout Post layout Y: 555.0100",
            "media sign.png -: 5550100",
            "item Plain body: 5550100",
            "item Field phone: 5550100",
            "item Rows rows: 555 01 00",
            "menu Ring -: 5550100",
        ];
        wanted.sort_unstable();
        for text in [
            "5550100",
            "(555) 0100",
            "555 0100",
            "555-0100",
            "５５５ ０１００",
        ] {
            let ask = Ask {
                menu: &menu,
                ..posts.ask(text)
            };
            let answer = posts.answer(ask).await.unwrap();
            assert_eq!(
                answer.hits[0].title, "Page contact",
                "a heading comes first"
            );
            assert_eq!(answer.searched, Searched { read: 9, all: 9 });
            let mut found: Vec<_> = answer.hits.iter().map(line).collect();
            found.sort_unstable();
            assert_eq!(found, wanted, "{text}");
        }
        // With the country in front, the others are other numbers perhaps.
        let found = posts.find("+1 212 555 0100").await;
        assert_eq!(found[0], "page Page visit CA: 1-212-555-0100");
        assert_eq!(found.len(), 8);
    }

    /// Whatever a visitor reads or hears of a block is found, also of blocks to come.
    #[tokio::test]
    async fn the_words_of_every_block_are_found() {
        let posts = world().await;
        let words = gesso_core::blocks::all().flat_map(|(kind, block)| {
            let texts = block.props.iter();
            let texts = texts.filter(|(_, prop)| prop.kind == gesso_core::blocks::PropType::Text);
            texts.map(move |(prop, _)| (kind, prop.clone(), "Zucchini soup".to_owned()))
        });
        let mut words: Vec<_> = words.collect();
        assert!(words.len() > 6, "{words:?}");
        let map = "https://maps.google.com/maps?q=7+Zucchini+Street%2C+Porto&output=embed";
        words.push(("embed", "href".into(), map.into()));
        let blocks = words.iter().enumerate();
        let blocks =
            blocks.map(|(i, (kind, ..))| json!({ "id": id(&format!("B{i}")), "kind": kind }));
        let mut one = page(&posts, "all", tree(blocks.collect())).await;
        for (i, (kind, prop, value)) in words.iter().enumerate() {
            let seo = json!({ "import": { "nodes": { id(&format!("B{i}")): { prop: value } } } });
            one.seo = seo.as_object().unwrap().clone();
            one = crate::pages::update(&posts.pool, &one).await.unwrap();
            let wanted = [format!("page Page all B{i}: Zucchini")];
            assert_eq!(posts.find("zucchini").await, wanted, "{kind} {prop}");
        }
    }

    #[tokio::test]
    async fn words_are_found_in_part_with_accents_and_without_spaces() {
        let posts = world().await;
        let draft = ItemStatus::Draft;
        for (slug, data) in [
            (
                "a",
                json!({ "title": "Desserts", "body": "<h2>Crème brûlée</h2><p>On Mondays</p>" }),
            ),
            (
                "b",
                json!({ "title": "Tokyo", "body": "<p>本日の営業時間は九時から</p>" }),
            ),
            ("creme", json!({ "body": "<p>Nothing to see</p>" })),
            ("d", json!({ "title": "Salad", "diet": "a" })),
        ] {
            posts.add(slug, draft, data).await;
        }
        assert_eq!(posts.find("monday").await, ["item Desserts body: Monday"]);
        assert_eq!(posts.find("営業時間").await, ["item Tokyo body: 営業時間"]);
        assert_eq!(posts.find("vegetar").await, ["item Salad diet: Vegetar"]);
        assert_eq!(
            posts.find("salad vegetarian").await,
            ["item Salad title: Salad"]
        );
        assert_eq!(
            posts.find("creme").await,
            ["item creme title: creme", "item Desserts body: Crème"],
            "one without a title goes by its address"
        );
        for nothing in ["richtext", "body", "title", "zeppelin", "h2"] {
            assert_eq!(posts.find(nothing).await, [""; 0], "{nothing}");
        }
        for (text, field) in [("a", "q"), (" ", "q")] {
            let refused = posts.answer(posts.ask(text)).await.unwrap_err();
            assert!(matches!(refused, DbError::Refused { field: at, .. } if at == field));
        }
        let ask = Ask {
            after: Some("nonsense"),
            ..posts.ask("creme")
        };
        assert!(posts.answer(ask).await.is_err());
        let ask = Ask {
            site_id: "another",
            ..posts.ask("creme")
        };
        assert_eq!(posts.answer(ask).await.unwrap().hits, []);
    }

    /// Whatever fits in one answer, going on names every place once.
    #[tokio::test]
    async fn an_answer_says_what_it_did_not_read_and_goes_on() {
        let posts = world().await;
        for n in 0..30 {
            let words = ["<p>Fresh bread</p>", "<h2>Bread</h2>", "<p>Cake</p>"][n % 3];
            let data = json!({ "title": format!("Post {n}"), "body": words });
            posts
                .add(&format!("post-{n}"), ItemStatus::Draft, data)
                .await;
        }
        let whole = posts.answer(posts.ask("bread")).await.unwrap();
        assert_eq!((whole.hits.len(), &whole.next), (20, &None));
        assert!(whole.hits[..10].iter().all(|hit| hit.found == "Bread"));
        for (limit, read) in [(3, MAX_READ), (50, 300), (3, 300), (1, 1)] {
            let mut found = Vec::new();
            let mut after: Option<String> = None;
            let mut answers = 0;
            loop {
                let after_ = after.as_deref();
                let ask = Ask {
                    limit,
                    read,
                    reach: &Reach::Everywhere,
                    after: after_,
                    ..posts.ask("bread")
                };
                let answer = posts.answer(ask).await.unwrap();
                assert_eq!(answer.searched.all, 30);
                assert_eq!(
                    answer.searched.read < 30,
                    read < MAX_READ && answer.searched.read < 30
                );
                found.extend(answer.hits.iter().map(line));
                answers += 1;
                after = answer.next;
                if after.is_none() {
                    assert_eq!(answer.searched.read, 30, "all of it was read");
                    break;
                }
            }
            assert!(answers > 1);
            found.sort_unstable();
            let mut wanted: Vec<_> = whole.hits.iter().map(line).collect();
            wanted.sort_unstable();
            assert_eq!(found, wanted, "{limit} at a time, {read} bytes");
        }
    }

    #[tokio::test]
    async fn it_can_be_narrowed_to_a_kind_and_to_where_something_stands() {
        let posts = world().await;
        page(&posts, "bread", tree(json!([]))).await;
        let data = |title: &str| json!({ "title": title });
        posts
            .add("one", ItemStatus::Published, data("Bread live"))
            .await;
        posts
            .add("two", ItemStatus::Draft, data("Bread draft"))
            .await;
        let mut edited = posts
            .add("three", ItemStatus::Published, data("Bread edited"))
            .await;
        edited.data.insert("body".into(), json!("<p>More</p>"));
        posts.save(&edited).await;
        for (status, wanted) in [
            (Some("live"), vec!["Bread edited", "Bread live"]),
            (Some("changed"), vec!["Bread edited"]),
            (Some("draft"), vec!["Bread draft"]),
            (Some("scheduled"), vec![]),
            (None, vec!["Bread draft", "Bread edited", "Bread live"]),
        ] {
            let status_ = status.map(|status| Status::read(status).unwrap());
            let ask = Ask {
                status: status_,
                kinds: &[Kind::Item],
                ..posts.ask("bread")
            };
            let answer = posts.answer(ask).await.unwrap();
            let mut found: Vec<_> = answer.hits.iter().map(|hit| hit.title.as_str()).collect();
            found.sort_unstable();
            assert_eq!(found, wanted, "{status:?}");
            assert!(answer.hits.iter().all(|hit| hit.standing.is_some()));
        }
        let ask = Ask {
            kinds: &[Kind::Page],
            ..posts.ask("bread")
        };
        let hits = posts.answer(ask).await.unwrap().hits;
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path.as_deref(), Some("/bread/"));
    }
}
