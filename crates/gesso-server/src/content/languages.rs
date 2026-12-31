//! What a page, an item, a shared part or a design says in the other languages
//! of its site: a copy with an address of its own, made by hand or by an app,
//! and the texts of both side by side. A copy keeps the ids of the blocks, so
//! every text of the original has its place in it.

use super::live::{self, Actor};
use super::presence::save_fail;
use crate::appearance::{page_slug, Same};
use crate::auth::{AuthUser, Part};
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp, Turn};
use crate::subject::Subject;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::addons;
use gesso_core::changes::{patch_to, ChangeSource, Node, Op, Patch};
use gesso_core::content::{
    address, is_address, new_id, part_slug, Collection, Field, FieldType, Item, Page, Target,
};
use gesso_core::languages::{
    self, differs, field_in, field_units, follow, has_words, is_rtl, print, state, text_in, units,
    validate_item_slug, Languages, Seen, State as Worth, Unit,
};
use gesso_core::reach::Reach;
use gesso_core::roles::Permission;
use gesso_db::changes::{NewChange, SaveError};
use gesso_db::revisions::{self, Author, Base};
use gesso_db::rights::{Because, Right};
use gesso_db::targets::Doc;
use gesso_db::translations::{self, Translation};
use gesso_db::{
    addresses, approvals, audit, collections, items, own_roles, pages, parts, pending, standing,
    DbError,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

/// Rows of the overview that are compared at once.
const ROWS: i64 = 25;
/// Most texts one save has. A patch holds as many steps.
const MAX_TEXTS: usize = 200;
const MAX_KEY: usize = 200;
/// Settings with words for search results and shared links.
const SEO: [&str; 4] = ["title", "description", "social_title", "social_description"];
pub(crate) const TITLE: &str = "$title";

pub(super) fn router() -> Router<AppState> {
    let pair = || get(pair).post(start).put(save);
    Router::new()
        .route("/sites/{site_id}/languages/{lang}", get(overview))
        .route("/sites/{site_id}/languages/{lang}/drafts", get(drafts))
        .route("/pages/{id}/languages", get(group))
        .route("/items/{id}/languages", get(group))
        .route("/pages/{id}/languages/{lang}", pair())
        .route("/items/{id}/languages/{lang}", pair())
}

/// A draft with what is needed to find its texts.
pub(crate) struct Text {
    pub doc: Doc,
    pub fields: Vec<Field>,
    pub collection: Option<Collection>,
}

impl Text {
    pub(crate) async fn read(
        conn: &mut SqliteConnection,
        target: &Target,
    ) -> Result<Option<Self>, DbError> {
        let Some(doc) = Doc::get_in(conn, target).await? else {
            return Ok(None);
        };
        let (mut collection, mut fields) = (None, Vec::new());
        if let Doc::Item { item, .. } = &doc {
            collection = collections::get_in(conn, &item.collection_id).await?;
            fields = collections::list_fields_on(conn, &item.collection_id).await?;
        }
        Ok(Some(Self {
            doc,
            fields,
            collection,
        }))
    }

    fn seo(&self) -> &Map<String, Value> {
        match &self.doc {
            Doc::Page(page) => &page.seo,
            Doc::Item { item, .. } => &item.seo,
        }
    }

    pub(crate) fn slug(&self) -> &str {
        match &self.doc {
            Doc::Page(page) => &page.slug,
            Doc::Item { item, .. } => &item.slug,
        }
    }

    pub(crate) fn title(&self) -> String {
        match &self.doc {
            Doc::Page(page) => page.title.clone(),
            Doc::Item { item, .. } => match &self.collection {
                Some(collection) => item.title(collection),
                None => item.slug.clone(),
            },
        }
    }

    /// Where visitors find it once it is published.
    fn path(&self) -> Option<String> {
        match (&self.doc, &self.collection) {
            (Doc::Page(page), _) => page.has_address().then(|| page.slug.clone()),
            (_, Some(collection)) => collection.path_of(self.slug()),
            _ => None,
        }
    }

    /// Every text that a translation needs, from the top.
    pub(crate) fn units(&self) -> Vec<Unit> {
        let words = |key: String, text: &str| {
            has_words(text, false).then(|| Unit {
                key,
                text: text.to_owned(),
                rich: false,
                kind: "setting".into(),
            })
        };
        let mut out = Vec::new();
        match &self.doc {
            Doc::Page(page) => {
                if page.has_address() {
                    out.extend(words(TITLE.into(), &page.title));
                }
                out.extend(units(&self.doc.node()));
            }
            Doc::Item { item, .. } => out.extend(field_units(&self.fields, &item.data)),
        }
        out.extend(SEO.iter().filter_map(|name| {
            let text = self.seo().get(*name)?.as_str()?;
            words(format!("$seo.{name}"), text)
        }));
        out
    }

    /// Name and type of the field of an item that has the text at `key`.
    fn field(&self, key: &str) -> Option<(&str, FieldType)> {
        let mut parts = key.split('.');
        let field = parts.next()?;
        let field = self.fields.iter().find(|one| one.key == field)?;
        match parts.nth(1) {
            Some(sub) => {
                let sub = field.options.fields.iter().find(|one| one.key == sub)?;
                Some((&sub.name, sub.field_type))
            }
            None => Some((&field.name, field.field_type)),
        }
    }

    /// What it says at `key`. `None` when there is no such place in it.
    pub(crate) fn say<'a>(&'a self, node: &'a Node, key: &str) -> Option<&'a str> {
        if key == TITLE {
            return match &self.doc {
                Doc::Page(page) => Some(&page.title),
                Doc::Item { .. } => None,
            };
        }
        if let Some(name) = key.strip_prefix("$seo.") {
            return Some(self.seo().get(name).and_then(Value::as_str).unwrap_or(""));
        }
        match &self.doc {
            Doc::Page(_) => text_in(node, key),
            Doc::Item { item, .. } => Some(field_in(&item.data, key).unwrap_or("")),
        }
    }
}

/// How much of it is translated.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub(crate) struct Count {
    pub texts: usize,
    pub missing: usize,
    pub outdated: usize,
    /// The original has other sections, or looks different.
    pub layout: bool,
    /// Pictures, buttons and other blocks in the texts of the original that
    /// are not in the translation.
    pub lacking: usize,
}

impl Count {
    /// Everything that `original` says, with none of it translated.
    fn nothing_of(original: &Text) -> Self {
        let texts = original.units().len();
        Self {
            texts,
            missing: texts,
            ..Self::default()
        }
    }

    pub(crate) fn of(original: &Text, own: &Text, seen: &Seen) -> Self {
        let node = own.doc.node();
        let mut out = Self::default();
        for unit in original.units() {
            out.texts += 1;
            let said = own.say(&node, &unit.key);
            match state(&unit, said, seen.get(&unit.key)) {
                Worth::Missing => out.missing += 1,
                Worth::Outdated => out.outdated += 1,
                Worth::Done => {}
            }
            if let Some(said) = said.filter(|_| unit.rich) {
                let gone = languages::lacking(&unit.text, said);
                out.lacking += gone.map(|(_, count)| count).sum::<usize>();
            }
        }
        let blocks = matches!(original.doc, Doc::Page(_));
        out.layout = blocks && other_layout(&original.doc.node(), &node, seen);
        out
    }

    /// `missing`, `outdated` or `done`.
    pub(crate) fn state(self) -> Worth {
        match self {
            Self { missing: 1.., .. } => Worth::Missing,
            Self { outdated: 1.., .. } | Self { layout: true, .. } | Self { lacking: 1.., .. } => {
                Worth::Outdated
            }
            _ => Worth::Done,
        }
    }
}

/// The root of a page has its own id, which is not that of the other.
fn other_layout(original: &Node, own: &Node, seen: &Seen) -> bool {
    let mut original = original.clone();
    original.id.clone_from(&own.id);
    differs(&original, own, seen)
}

/// What a translation does not have of its original: how many blocks of each
/// kind, and how many sections and blocks of a page (`block`).
pub(crate) struct Lacks {
    pub original: Target,
    pub lang: String,
    pub blocks: BTreeMap<&'static str, usize>,
}

/// `None` for what is no translation, and for one that has everything.
pub(crate) async fn lacks(conn: &mut SqliteConnection, own: Doc) -> Result<Option<Lacks>, DbError> {
    let target = own.target();
    let Some(link) = translations::get_in(conn, &target.id).await? else {
        return Ok(None);
    };
    let Some(id) = &link.original else {
        return Ok(None);
    };
    let original = Target {
        id: id.clone(),
        kind: target.kind,
    };
    // It is in the trash, or was never there.
    let Some(first) = Text::read(conn, &original).await? else {
        return Ok(None);
    };
    let own = Text {
        doc: own,
        fields: Vec::new(),
        collection: None,
    };
    let node = own.doc.node();
    let mut blocks = BTreeMap::new();
    for unit in first.units().iter().filter(|unit| unit.rich) {
        // A block that is not there counts as one, below.
        let Some(said) = own.say(&node, &unit.key) else {
            continue;
        };
        for (kind, count) in languages::lacking(&unit.text, said) {
            *blocks.entry(kind).or_default() += count;
        }
    }
    if matches!(first.doc, Doc::Page(_)) {
        let gone = languages::blocks_gone(&first.doc.node(), &node);
        if gone > 0 {
            blocks.insert("block", gone);
        }
    }
    Ok((!blocks.is_empty()).then_some(Lacks {
        original,
        lang: link.lang,
        blocks,
    }))
}

/// The language of a site that somebody names. The main one is refused where
/// only another one makes sense.
pub(crate) fn other(all: &Languages, lang: &str) -> Res<String> {
    let found = all.find(lang).filter(|lang| *lang != all.main());
    Ok(found.ok_or_else(ApiError::not_found)?.to_owned())
}

/// What a site is asked for in one of its languages.
#[derive(Deserialize)]
struct Look {
    /// `pages`, `parts`, `templates` or the id of a collection.
    of: Option<String>,
    after: Option<String>,
}

#[derive(Serialize)]
struct Row {
    kind: &'static str,
    id: String,
    title: String,
    path: Option<String>,
    /// The one in the language, if there is one.
    own: Option<Own>,
    state: Worth,
    #[serde(flatten)]
    count: Count,
}

#[derive(Serialize)]
struct Own {
    id: String,
    title: String,
    path: Option<String>,
    live: bool,
}

impl Own {
    async fn of(conn: &mut SqliteConnection, own: &Text) -> Result<Self, DbError> {
        let target = own.doc.target();
        let standing = standing::of(conn, &target).await?.unwrap_or_default();
        Ok(Self {
            id: target.id,
            title: own.title(),
            path: own.path().map(|path| address::url_path(&path)),
            live: standing.public,
        })
    }
}

/// Whether somebody who works on `reach` works on this in `lang`: on the
/// translation that there is, or on the place where a new one goes. They see
/// the original beside it then, wherever that is. Shared parts and designs are
/// for the whole site, in every language.
async fn works_on(
    conn: &mut SqliteConnection,
    reach: &Reach,
    (all, lang): (&Languages, &str),
    original: &Text,
    own: Option<&Target>,
) -> Res<bool> {
    if !reach.is_limited() {
        return Ok(true);
    }
    if let Some(own) = own {
        return Ok(own_roles::has_in(conn, reach, own).await?);
    }
    Ok(match &original.doc {
        Doc::Item { item, .. } => reach.has_collection(&item.collection_id),
        Doc::Page(page) if page.has_address() => {
            let to = address_of(conn, (all, lang), original, None, None).await?;
            reach.has_address(&to)
        }
        Doc::Page(_) => false,
    })
}

/// [`works_on`] for one that somebody names: 403 when it is outside.
async fn check_reach(
    conn: &mut SqliteConnection,
    reach: &Reach,
    target: &Target,
    lang: &str,
) -> Res<()> {
    if !reach.is_limited() {
        return Ok(());
    }
    let (all, lang, original, own) = both(conn, target, lang).await?;
    let own = own.map(|(link, _)| link.target);
    let is = works_on(conn, reach, (&all, &lang), &original, own.as_ref()).await?;
    is.then_some(()).ok_or_else(|| ApiError::outside().into())
}

/// `GET /sites/{site}/languages/{lang}`: the content of the main language, and
/// what there is of it in this one.
async fn overview(
    State(app): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Path((site, lang)): Path<(String, String)>,
    Query(look): Query<Look>,
) -> Res<Json<Value>> {
    super::editor_routes::check_id(&site)?;
    let mut conn = app.pool.acquire().await.map_err(DbError::from)?;
    let all = translations::languages_in(&mut conn, &site).await?;
    let lang = other(&all, &lang)?;
    let of = look.of.as_deref().unwrap_or("pages");
    let mut after = look.after.unwrap_or_default();
    let mut rows = Vec::new();
    // Whoever works on a part of the site may have nothing among the first.
    let next = loop {
        let next = some(
            &mut conn,
            &reach,
            (&all, &lang),
            (&site, of, &after),
            &mut rows,
        )
        .await?;
        match next {
            Some(next) if rows.is_empty() => after = next,
            next => break next,
        }
    };
    let collections = collections::list_in(&mut conn, &site).await?;
    let collections = collections
        .iter()
        .filter(|c| reach.touches_collection(&c.id))
        .map(|c| json!({ "id": c.id, "name": c.name }));
    Ok(Json(json!({
        "lang": lang,
        "rows": rows,
        "next": next,
        "collections": collections.collect::<Vec<_>>(),
    })))
}

/// The next rows of the overview, and after which others follow.
async fn some(
    conn: &mut SqliteConnection,
    reach: &Reach,
    (all, lang): (&Languages, &str),
    (site, of, after): (&str, &str, &str),
    rows: &mut Vec<Row>,
) -> Res<Option<String>> {
    let mut found = translations::originals_in(conn, site, of, after, ROWS + 1).await?;
    let more = found.len() as i64 > ROWS;
    found.truncate(ROWS as usize);
    let next = found.last().filter(|_| more).map(|(_, key)| key.clone());
    for (target, _) in found {
        let Some(original) = Text::read(conn, &target).await? else {
            continue;
        };
        let group = translations::group_in(conn, &target.id).await?;
        let link = group.into_iter().find(|other| other.lang == lang);
        let own = match &link {
            Some(link) => Text::read(conn, &link.target).await?,
            None => None,
        };
        let there = link.as_ref().filter(|_| own.is_some());
        let there = there.map(|link| &link.target);
        if !works_on(conn, reach, (all, lang), &original, there).await? {
            continue;
        }
        let count = match (&own, &link) {
            (Some(own), Some(link)) => Count::of(&original, own, &link.seen),
            _ => Count::nothing_of(&original),
        };
        rows.push(Row {
            kind: target.kind.as_str(),
            id: target.id,
            title: original.title(),
            path: original.path().map(|path| address::url_path(&path)),
            state: match own.is_some() {
                true => count.state(),
                false => Worth::Missing,
            },
            own: match &own {
                Some(own) => Some(Own::of(conn, own).await?),
                None => None,
            },
            count,
        });
    }
    Ok(next)
}

/// `GET /sites/{site}/languages/{lang}/drafts`: the translated pages with
/// something that visitors do not see yet, and how far each is translated.
async fn drafts(
    State(app): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Path((site, lang)): Path<(String, String)>,
) -> Res<Json<Value>> {
    super::editor_routes::check_id(&site)?;
    let mut conn = app.pool.acquire().await.map_err(DbError::from)?;
    let all = translations::languages_in(&mut conn, &site).await?;
    let lang = other(&all, &lang)?;
    let mut waiting = translations::unseen_in(&mut conn, &site, &lang).await?;
    let ids: Vec<String> = waiting.iter().map(|one| one.target.id.clone()).collect();
    let own = own_roles::within_in(&mut conn, &reach, &ids).await?;
    waiting.retain(|one| own.contains(&one.target.id));
    let more = waiting.len() > crate::publish::MAX_WITH;
    waiting.truncate(crate::publish::MAX_WITH);
    let mut pages = Vec::with_capacity(waiting.len());
    for one in waiting {
        let Some(text) = Text::read(&mut conn, &one.target).await? else {
            continue;
        };
        // What was written in this language first lacks nothing.
        let original = match &one.original {
            Some(id) => Text::read(&mut conn, &Target::page(id)).await?,
            None => None,
        };
        let link = translations::get_in(&mut conn, &one.target.id).await?;
        let state = match (original, link) {
            (Some(original), Some(link)) => Count::of(&original, &text, &link.seen).state(),
            _ => Worth::Done,
        };
        pages.push(json!({ "id": one.target.id, "title": text.title(), "state": state }));
    }
    Ok(Json(json!({ "pages": pages, "more": more })))
}

/// `GET /pages/{id}/languages`: the same page or item in every language of the
/// site, as far as whoever asks works on it.
async fn group(
    State(app): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Subject(target): Subject,
) -> Res<Json<Value>> {
    let mut conn = app.pool.acquire().await.map_err(DbError::from)?;
    let this = Text::read(&mut conn, &target).await?;
    let this = this.ok_or_else(ApiError::not_found)?;
    let all = translations::languages_in(&mut conn, this.doc.site_id()).await?;
    let group = translations::group_in(&mut conn, &target.id).await?;
    let own = group.iter().find(|other| other.target.id == target.id);
    let speaks = match own {
        Some(own) => own.lang.clone(),
        None => all.at(this.slug()).to_owned(),
    };
    // What the others are compared with: the oldest in the group.
    let original = match group.iter().find(|other| other.original.is_none()) {
        Some(first) if first.target.id != target.id => {
            Text::read(&mut conn, &first.target).await?.map(Box::new)
        }
        _ => None,
    };
    let first = original.as_deref().unwrap_or(&this);
    let mut out = Vec::new();
    for lang in all.all() {
        let link = group.iter().find(|other| other.lang == lang);
        let text = match link {
            Some(link) if link.target.id == target.id => None,
            Some(link) => Text::read(&mut conn, &link.target).await?,
            None => None,
        };
        let text = if lang == speaks {
            Some(&this)
        } else {
            text.as_ref()
        };
        if lang != speaks {
            let there = text.map(|text| text.doc.target());
            if !works_on(&mut conn, &reach, (&all, lang), first, there.as_ref()).await? {
                continue;
            }
        }
        let count = match (text, link) {
            (Some(text), _) if text.doc.id() == first.doc.id() => Count::default(),
            (Some(text), Some(link)) => Count::of(first, text, &link.seen),
            _ => Count::nothing_of(first),
        };
        out.push(json!({
            "lang": lang,
            "name": all.name(lang),
            "current": lang == speaks,
            "original": text.is_some_and(|text| text.doc.id() == first.doc.id()),
            "own": match text {
                Some(text) => Some(Own::of(&mut conn, text).await?),
                None => None,
            },
            "state": if text.is_some() { count.state() } else { Worth::Missing },
            "texts": count.texts,
            "missing": count.missing,
            "outdated": count.outdated,
            "lacking": count.lacking,
        }));
    }
    Ok(Json(json!({
        "original": first.doc.id(),
        "languages": out,
    })))
}

/// Both sides, as they are now.
async fn both(
    conn: &mut SqliteConnection,
    target: &Target,
    lang: &str,
) -> Res<(Languages, String, Text, Option<(Translation, Text)>)> {
    let original = Text::read(conn, target).await?;
    let original = original.ok_or_else(ApiError::not_found)?;
    let all = translations::languages_in(conn, original.doc.site_id()).await?;
    let lang = all.find(lang).ok_or_else(ApiError::not_found)?.to_owned();
    let group = translations::group_in(conn, &target.id).await?;
    let link = group.into_iter().find(|other| other.lang == lang);
    let own = match link {
        Some(link) if link.target.id == target.id => {
            return Err(ApiError::bad_request("This is the language it is in.").into())
        }
        Some(link) => {
            let text = Text::read(conn, &link.target).await?;
            text.map(|text| (link, text))
        }
        None => None,
    };
    Ok((all, lang, original, own))
}

/// What each text in the blocks of add-ons is called, such as `Opening hours:
/// Days 1, Note`, by its key. The texts of a block then stand in the order that
/// the block has them in.
async fn in_their_order(
    conn: &mut SqliteConnection,
    original: &Text,
    units: &mut [Unit],
) -> Result<BTreeMap<String, String>, DbError> {
    let mut names = BTreeMap::new();
    let brought = |unit: &Unit| unit.kind == addons::KIND;
    if !units.iter().any(brought) {
        return Ok(names);
    }
    let blocks = gesso_db::addons::blocks_in(conn, original.doc.site_id()).await?;
    let node = original.doc.node();
    for some in units.chunk_by_mut(|one, next| {
        brought(one) && brought(next) && one.key.split('.').next() == next.key.split('.').next()
    }) {
        let id = some[0].key.split('.').next().unwrap_or_default();
        let block = find(&node, id).and_then(|node| node.props.get(addons::BLOCK)?.as_str());
        let Some(block) = block.filter(|_| brought(&some[0])) else {
            continue;
        };
        let Some(block) = blocks.get(block) else {
            continue;
        };
        some.sort_by_cached_key(|unit| {
            let found = in_block(&block.spec.fields, &unit.key);
            found.map_or_else(|| vec![usize::MAX], |(place, _)| place)
        });
        for unit in some {
            if let Some((_, name)) = in_block(&block.spec.fields, &unit.key) {
                names.insert(unit.key.clone(), format!("{}: {name}", block.spec.name));
            }
        }
    }
    Ok(names)
}

/// Place and name of the field with the text at `key`, `block.fields.days.0.day.text`.
fn in_block(mut fields: &[gesso_render::addon::Field], key: &str) -> Option<(Vec<usize>, String)> {
    let (mut place, mut names) = (Vec::new(), Vec::new());
    let mut parts = key.split('.').skip(2);
    loop {
        let id = parts.next()?;
        let at = fields.iter().position(|field| field.id == id)?;
        let (field, name) = (&fields[at], &fields[at].name);
        place.push(at);
        match parts.next()?.parse::<usize>() {
            Ok(nr) => {
                place.push(nr);
                names.push(format!("{name} {}", nr + 1));
                fields = &field.fields;
            }
            Err(_) => {
                names.push(name.clone());
                return Some((place, names.join(", ")));
            }
        }
    }
}

async fn shown(
    conn: &mut SqliteConnection,
    reach: &Reach,
    target: &Target,
    lang: &str,
) -> Res<Json<Value>> {
    let (all, lang, original, own) = both(conn, target, lang).await?;
    let node = own.as_ref().map(|(_, text)| text.doc.node());
    let mut units = original.units();
    let of_addons = in_their_order(conn, &original, &mut units).await?;
    let texts = units.into_iter().map(|unit| {
        let there = own.as_ref().zip(node.as_ref());
        let now = there.and_then(|((_, text), node)| text.say(node, &unit.key));
        let seen = own.as_ref().and_then(|(link, _)| link.seen.get(&unit.key));
        let worth = state(&unit, now, seen);
        let now = now.filter(|_| worth != Worth::Missing);
        let field = original.field(&unit.key);
        json!({
            "key": unit.key, "kind": unit.kind, "rich": unit.rich, "text": unit.text,
            "name": field.map_or(of_addons.get(&unit.key).map(String::as_str), |(name, _)| Some(name)),
            "lines": unit.kind == "text"
                || field.is_some_and(|(_, kind)| kind == FieldType::LongText),
            "seen": print(&unit.text), "now": now, "state": worth,
        })
    });
    let texts: Vec<Value> = texts.collect();
    let mut shared = Vec::new();
    // Who translates shared parts works on the whole site.
    let page = match &original.doc {
        Doc::Page(page) if !reach.is_limited() => Some(page),
        _ => None,
    };
    if let Some(page) = page {
        for part in gesso_core::parts::used(&page.tree, &page.seo) {
            let Some(text) = Text::read(conn, &Target::page(&part)).await? else {
                continue;
            };
            let group = translations::group_in(conn, &part).await?;
            let link = group.iter().find(|other| other.lang == lang);
            let own = match link {
                Some(link) => Text::read(conn, &link.target).await?,
                None => None,
            };
            let count = match own.as_ref().zip(link) {
                Some((own, link)) => Count::of(&text, own, &link.seen),
                None => Count::nothing_of(&text),
            };
            shared.push(json!({ "id": part, "title": text.title(), "state": count.state() }));
        }
    }
    let count = own
        .as_ref()
        .map(|(link, text)| Count::of(&original, text, &link.seen));
    let folder = all.folder(&lang).unwrap_or_default();
    let from = all.at(original.slug()).to_owned();
    let place = |slug: &str| is_address(slug).then(|| all.bare(slug).to_owned());
    let revision = match &own {
        Some((link, _)) => Some(revisions::current_in(conn, &link.target).await?),
        None => None,
    };
    let own = match &own {
        Some((_, text)) => {
            let mut out = json!(Own::of(conn, text).await?);
            out["slug"] = json!(place(text.slug()));
            out["revision"] = json!(revision);
            out["layout"] = json!(count.is_some_and(|count| count.layout));
            Some(out)
        }
        None => None,
    };
    let route = original.collection.as_ref().and_then(|c| c.route.clone());
    Ok(Json(json!({
        "lang": lang,
        "name": all.name(&lang),
        "rtl": is_rtl(&lang),
        "original": {
            "kind": target.kind.as_str(), "id": target.id, "title": original.title(),
            "path": original.path().map(|path| address::url_path(&path)),
            "slug": place(original.slug()), "name": all.name(&from), "rtl": is_rtl(&from),
            "collection": original.collection.as_ref().map(|c| &c.id),
            "outside": !own_roles::has_in(conn, reach, target).await?,
        },
        "before": match route {
            Some(route) => format!("/{folder}/{route}/"),
            None => format!("/{folder}/"),
        },
        "own": own,
        "texts": texts,
        "shared": shared,
    })))
}

async fn pair(
    State(app): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Subject(target): Subject,
    Path((_, lang)): Path<(String, String)>,
) -> Res<Json<Value>> {
    let mut conn = app.pool.acquire().await.map_err(DbError::from)?;
    check_reach(&mut conn, &reach, &target, &lang).await?;
    shown(&mut conn, &reach, &target, &lang).await
}

/// One text that somebody translated.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Said {
    /// Empty takes the translation back.
    pub text: String,
    /// The print of the original that it was written for.
    #[serde(default)]
    pub seen: Option<String>,
}

pub(crate) type Texts = BTreeMap<String, Said>;

/// What a translation starts with.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Start {
    /// The address without the folder of the language. Made from the title when
    /// it is absent.
    pub slug: Option<String>,
    pub texts: Texts,
}

fn check_texts(texts: &Texts) -> Res<()> {
    if texts.len() > MAX_TEXTS {
        return Err(Fail::field("texts", "Save at most 200 texts at once."));
    }
    match texts.keys().find(|key| key.len() > MAX_KEY) {
        Some(_) => Err(Fail::field("texts", "There is no such text.")),
        None => Ok(()),
    }
}

impl WireBody for Start {
    const MAX_BYTES: usize = super::items::ITEM_LIMIT;
    fn validate(&self) -> Res<()> {
        check_texts(&self.texts)
    }
}

/// Paths of this site that the links lead to which `walk` comes by.
fn linked(walk: impl FnOnce(&dyn Fn(&str) -> Option<String>)) -> BTreeSet<String> {
    let found = RefCell::new(BTreeSet::new());
    walk(&|href| {
        let slug = page_slug(href)?;
        found.borrow_mut().insert(slug.to_owned());
        None
    });
    found.into_inner()
}

/// Leads a link to the page in the other language, if there is one.
fn relinked(same: &Same) -> impl Fn(&str) -> Option<String> + '_ {
    |href: &str| {
        let slug = page_slug(href)?;
        let (path, _) = same.find(slug)?;
        let behind = href.find(['#', '?']).map_or("", |at| &href[at..]);
        Some(format!("{}{behind}", address::url_path(path)))
    }
}

/// `texts` as they are put into `text`, and what was seen of the original then.
/// A text that is the same as in the original stays that way on purpose.
fn put(
    original: &Text,
    next: &mut Text,
    node: &mut Node,
    texts: &Texts,
    seen: &mut Seen,
) -> Res<()> {
    let units = original.units();
    let gone = |key: &str| {
        Fail::field(
            format!("texts.{key}"),
            "This text is not in the original any more.",
        )
    };
    for (key, said) in texts {
        let unit = units.iter().find(|unit| unit.key == *key);
        let unit = unit.ok_or_else(|| gone(key))?;
        let own = said.text.trim();
        let text = if own.is_empty() {
            &unit.text
        } else {
            &said.text
        };
        let there = match (key.as_str(), key.strip_prefix("$seo.")) {
            (TITLE, _) => match &mut next.doc {
                Doc::Page(page) => {
                    super::pages::check_title(text.trim())
                        .map_err(|_| Fail::field(format!("texts.{key}"), "invalid title"))?;
                    page.title = text.trim().to_owned();
                    true
                }
                Doc::Item { .. } => false,
            },
            (_, Some(name)) => {
                let seo = match &mut next.doc {
                    Doc::Page(page) => &mut page.seo,
                    Doc::Item { item, .. } => &mut item.seo,
                };
                seo.insert(name.to_owned(), text.trim().into());
                true
            }
            _ => match &mut next.doc {
                Doc::Page(_) => languages::set_text(node, key, text),
                Doc::Item { item, .. } => languages::set_field(&mut item.data, key, text),
            },
        };
        if !there {
            return Err(Fail::field(
                format!("texts.{key}"),
                "The original has a new section here. Take over its layout first.",
            ));
        }
        let now = print(&unit.text);
        let read = said.seen.clone().unwrap_or_else(|| now.clone());
        match own {
            "" => seen.insert(key.clone(), now),
            own if own == unit.text.trim() => seen.insert(key.clone(), format!("={read}")),
            _ => seen.insert(key.clone(), read),
        };
    }
    Ok(())
}

/// The address of a translation, without the folder: what somebody chose, or
/// one from the title, below the translation of the page above it.
async fn address_of(
    conn: &mut SqliteConnection,
    (all, lang): (&Languages, &str),
    original: &Text,
    chosen: Option<&str>,
    title: Option<&str>,
) -> Res<String> {
    let site = original.doc.site_id();
    let bare = all.bare(original.slug());
    let (above, last) = match (&original.doc, bare.rsplit_once('/')) {
        (Doc::Page(_), Some((above, last))) => (Some(above), last),
        _ => (None, bare),
    };
    if let Some(chosen) = chosen {
        let path = all.put(lang, chosen.trim().trim_matches('/'));
        match &original.doc {
            Doc::Page(_) => crate::publish::check_page_path(&path)?,
            Doc::Item { .. } => {
                validate_item_slug(&path).map_err(|_| Fail::field("slug", "invalid slug"))?;
            }
        }
        return Ok(path);
    }
    let last = match title.filter(|_| !bare.is_empty()) {
        Some(title) => address::slug_or(title, last),
        None => last.to_owned(),
    };
    Ok(match (&original.doc, &original.collection) {
        (Doc::Item { .. }, Some(collection)) => {
            items::free_slug_in(conn, collection, &all.put(lang, &last)).await?
        }
        _ if bare.is_empty() => all.put(lang, ""),
        _ => {
            let path = match above {
                Some(above) => {
                    let one = BTreeSet::from([above.to_owned()]);
                    let same = Same::at(conn, (all, lang), site, &one).await?;
                    match same.find(above) {
                        Some((above, _)) => format!("{above}/{last}"),
                        None => format!("{}/{last}", all.put(lang, above)),
                    }
                }
                None => all.put(lang, &last),
            };
            addresses::free_path_in(conn, site, &path).await?
        }
    })
}

/// Make the translation of a page, an item, a shared part or a template, as a
/// draft. What nobody has translated yet says what the original says. Nobody
/// has to be allowed to design: it looks like what is there.
pub(crate) async fn start_in(
    conn: &mut SqliteConnection,
    app: &AppState,
    actor: Actor<'_>,
    target: &Target,
    lang: &str,
    start: &Start,
) -> Res<Target> {
    let (all, lang, original, own) = both(conn, target, lang).await?;
    if own.is_some() {
        return Err(Fail::field(
            "language",
            "There is a translation in this language already.",
        ));
    }
    let site = original.doc.site_id().to_owned();
    // One that is in the trash makes room for the new one.
    translations::leave_in(conn, &target.id, &lang).await?;
    let from = match translations::get_in(conn, &target.id).await? {
        Some(own) => own.lang,
        None => all.at(original.slug()).to_owned(),
    };
    // Nothing is translated yet: each text still says what was seen here.
    let mut seen: Seen = (original.units().iter())
        .map(|unit| (unit.key.clone(), print(&unit.text)))
        .collect();
    let mut next = Text {
        doc: original.doc.clone(),
        fields: Vec::new(),
        collection: original.collection.clone(),
    };
    let mut node = next.doc.node();
    let links = linked(|to| languages::relink(&mut node, to));
    let same = Same::at(conn, (&all, &lang), &site, &links).await?;
    languages::relink(&mut node, &relinked(&same));
    put(&original, &mut next, &mut node, &start.texts, &mut seen)?;
    let title = match (&next.doc, &original.collection) {
        (Doc::Page(page), _) if start.texts.contains_key(TITLE) => Some(page.title.clone()),
        (Doc::Item { item, .. }, Some(c)) => {
            let said = c.title_field.as_ref();
            let said = said.filter(|key| start.texts.contains_key(*key));
            said.map(|_| item.title(c))
        }
        _ => None,
    };
    let chosen = start.slug.as_deref();
    let slug = match is_address(original.slug()) {
        true => {
            let to = (&all, lang.as_str());
            address_of(conn, to, &original, chosen, title.as_deref()).await?
        }
        false => String::new(),
    };
    let right = Right::Allowed(Because::ServerMade);
    let made = match next.doc {
        Doc::Page(page) => {
            let before = Page {
                id: new_id(),
                ..*page
            };
            let patch = {
                let mut from = original.doc.node();
                from.id.clone_from(&before.id);
                node.id.clone_from(&before.id);
                patch_to(&from, &node)
            };
            let mut doc = Doc::Page(Box::new(Page {
                slug,
                updated_at: 0,
                ..before
            }));
            doc.apply(&patch)?;
            let Doc::Page(mut page) = doc else {
                return Err(ApiError::internal().into());
            };
            // They lead to the original.
            for own in ["canonical", "gesso_redirects"] {
                page.seo.remove(own);
            }
            let (kind, collection) = pages::kind_in(conn, &target.id).await?;
            let made = match kind.as_str() {
                "part" => {
                    page.slug = part_slug(&page.id);
                    parts::store_in(conn, *page, right).await?
                }
                "item_template" => {
                    let collection = collection.ok_or_else(ApiError::not_found)?;
                    pages::copy_template_in(conn, &collection, *page, right).await?
                }
                _ => pages::create_in(conn, *page, right).await?,
            };
            let made = Target::page(&made.id);
            let ids = match &original.doc {
                Doc::Page(page) => pending::ids_of_copy(&page.tree, &page.tree),
                Doc::Item { .. } => return Err(ApiError::internal().into()),
            };
            pending::made_from_in(conn, &made, actor.user, Some(target), &ids).await?;
            approvals::note_editor(conn, &made, actor.user).await?;
            let event = match kind.as_str() {
                "part" => "part.create",
                "item_template" => "template.create",
                _ => "page.create",
            };
            audit::record(
                &mut *conn,
                event,
                Some(actor.user),
                Some(&made.id),
                actor.ip,
                Some(&lang),
            )
            .await?;
            made
        }
        Doc::Item { item, .. } => {
            let theirs = pending::authors_in(conn, target).await?;
            let mut data = Value::Object(item.data);
            // With what somebody wrote just now.
            let links = linked(|to| languages::relink_text(&mut data, to));
            let same = Same::at(conn, (&all, &lang), &site, &links).await?;
            languages::relink_text(&mut data, &relinked(&same));
            let Value::Object(data) = data else {
                return Err(ApiError::internal().into());
            };
            let mut seo = item.seo;
            seo.remove("canonical");
            let copy = Item {
                id: new_id(),
                collection_id: item.collection_id,
                slug,
                data,
                seo,
                position: item.position,
                ..Item::default()
            };
            let made = live::create_item(conn, app, actor, copy).await?;
            let made = Target::item(&made.id);
            pending::made_with_in(conn, &made, actor.user, theirs).await?;
            made
        }
    };
    let (of, to) = ((target, from.as_str()), (&made, lang.as_str()));
    translations::link_in(conn, &site, of, to, &seen).await?;
    Ok(made)
}

/// Somebody wrote in a translation who had the original in view, as it is now:
/// every text that says something else than in `before` is translated. With
/// `since`, only when the original has not changed after that moment.
pub(crate) async fn heard_in(
    conn: &mut SqliteConnection,
    before: &Doc,
    target: &Target,
    since: Option<i64>,
) -> Result<(), DbError> {
    let Some(link) = translations::get_in(conn, &target.id).await? else {
        return Ok(());
    };
    let Some(id) = link.original else {
        return Ok(());
    };
    let kind = target.kind;
    let original = Text::read(conn, &Target { kind, id }).await?;
    let (Some(original), Some(now)) = (original, Text::read(conn, target).await?) else {
        return Ok(());
    };
    let changed = match &original.doc {
        Doc::Page(page) => page.updated_at,
        Doc::Item { item, .. } => item.updated_at,
    };
    if since.is_some_and(|since| changed > since) {
        return Ok(());
    }
    let was = Text {
        doc: before.clone(),
        fields: now.fields.clone(),
        collection: None,
    };
    let (was_node, now_node) = (was.doc.node(), now.doc.node());
    let mut seen = link.seen.clone();
    for unit in original.units() {
        let said = now.say(&now_node, &unit.key);
        if let Some(said) = said.filter(|said| was.say(&was_node, &unit.key) != Some(said)) {
            let same = said.trim() == unit.text.trim();
            let text = if same { languages::keep } else { print }(&unit.text);
            seen.insert(unit.key, text);
        }
    }
    if seen != link.seen {
        translations::saw_in(conn, &target.id, &seen).await?;
    }
    Ok(())
}

/// The address that somebody chose has to be in their part of the site too.
async fn still_inside(conn: &mut SqliteConnection, reach: &Reach, made: &Target) -> Res<()> {
    let has = own_roles::has_in(conn, reach, made).await?;
    has.then_some(()).ok_or_else(|| ApiError::outside().into())
}

async fn start(
    State(app): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    Path((_, lang)): Path<(String, String)>,
    Wire(body): Wire<Start>,
) -> Res<(StatusCode, Json<Value>)> {
    user.require(Permission::Edit)?;
    let ip = ip.to_string();
    let mut tx = user.begin(&app.pool).await?;
    let actor = Actor::of(&user, &ip);
    let reach = user.0.reach();
    check_reach(&mut tx, &reach, &target, &lang).await?;
    let made = start_in(&mut tx, &app, actor, &target, &lang, &body).await?;
    still_inside(&mut tx, &reach, &made).await?;
    let waits = match Doc::get_in(&mut tx, &made).await? {
        Some(Doc::Page(page)) if page.has_address() => {
            crate::appearance::waits_in(&mut tx, &page.site_id, &page.slug).await?
        }
        _ => false,
    };
    let shown = shown(&mut tx, &reach, &target, &lang).await?;
    let owed = crate::publish::owe_if(&app, waits);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&app);
    owed.pay().await;
    Ok((StatusCode::CREATED, shown))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Save {
    /// Newest one of the translation that was on the screen.
    revision: i64,
    #[serde(default)]
    texts: Texts,
    /// Without the folder of the language.
    #[serde(default)]
    slug: Option<String>,
    /// Arrange it like the original first.
    #[serde(default)]
    layout: bool,
    /// Overwrite what somebody else wrote up to this revision.
    #[serde(default)]
    accept: Option<i64>,
}

impl WireBody for Save {
    const MAX_BYTES: usize = super::items::ITEM_LIMIT;
    fn validate(&self) -> Res<()> {
        if self.texts.is_empty() && self.slug.is_none() && !self.layout {
            return Err(crate::http::wire::parse_fail());
        }
        check_texts(&self.texts)
    }
}

/// The steps that put these texts in, one for each, so that what somebody else
/// changes meanwhile stays.
fn steps(texts: &Texts, before: &Node, after: &Node) -> Patch {
    let mut out: Patch = Vec::new();
    for key in texts.keys().filter(|key| !key.starts_with('$')) {
        let Some((id, name)) = key.split_once('.') else {
            continue;
        };
        let (Some(was), Some(is)) = (find(before, id), find(after, id)) else {
            continue;
        };
        // What stands deeper, such as `own.title.text`, is part of one property.
        let prop = name.split('.').next().unwrap_or_default();
        let id = id.to_owned();
        let step = if was.props.get(prop) != is.props.get(prop) {
            Op::Set {
                id,
                prop: prop.to_owned(),
                value: is.props.get(prop).cloned().unwrap_or_default(),
            }
        } else if was.binding != is.binding {
            Op::SetBinding {
                id,
                binding: is.binding.clone(),
            }
        } else {
            continue;
        };
        if !out.contains(&step) {
            out.push(step);
        }
    }
    out
}

fn find<'a>(node: &'a Node, id: &str) -> Option<&'a Node> {
    match node.id == id {
        true => Some(node),
        false => node.children.iter().find_map(|child| find(child, id)),
    }
}

async fn save(
    State(app): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    Path((_, lang)): Path<(String, String)>,
    Wire(body): Wire<Save>,
) -> Res<Json<Value>> {
    user.require(Permission::Edit)?;
    let me = user.0.user_id.as_str();
    let ip = ip.to_string();
    let actor = Actor::of(&user, &ip);
    let mut tx = user.begin(&app.pool).await?;
    let reach = user.0.reach();
    check_reach(&mut tx, &reach, &target, &lang).await?;
    let (all, lang, original, own) = both(&mut tx, &target, &lang).await?;
    let (link, before) = own.ok_or_else(ApiError::not_found)?;
    let made = link.target.clone();
    let mut seen = link.seen.clone();
    let mut next = Text {
        doc: before.doc.clone(),
        fields: Vec::new(),
        collection: before.collection.clone(),
    };
    let was = before.doc.node();
    let mut node = was.clone();
    if body.layout {
        let mut there = original.doc.node();
        there.id.clone_from(&was.id);
        let links = linked(|to| languages::relink(&mut there, to));
        let same = Same::at(&mut tx, (&all, &lang), before.doc.site_id(), &links).await?;
        languages::relink(&mut there, &relinked(&same));
        node = follow(&there, &was, &seen);
    }
    put(&original, &mut next, &mut node, &body.texts, &mut seen)?;
    if body.layout {
        // What the original does not say any more is gone, and what is new in
        // it is not translated yet.
        let units = original.units();
        seen.retain(|key, _| units.iter().any(|unit| unit.key == *key));
        for unit in units {
            seen.entry(unit.key).or_insert_with(|| print(&unit.text));
        }
    }
    let slug = body.slug.as_deref().map(str::trim);
    let slug = slug.map(|slug| all.put(&lang, slug.trim_matches('/')));
    let base = Base {
        revision: Some(body.revision),
        accept: body.accept,
        ..Base::default()
    };
    let saved = match (&before.doc, next.doc) {
        (Doc::Page(was_page), Doc::Page(page)) => {
            let patch = match body.layout {
                true => patch_to(&was, &node),
                false => steps(&body.texts, &was, &node),
            };
            let new = NewChange {
                site_id: &page.site_id,
                target: &made,
                source: ChangeSource::User,
                patch,
                built: &[],
                created_by: Some(me),
                ip: Some(&ip),
                keep: true,
                right: match body.layout {
                    true => Right::Allowed(Because::ServerMade),
                    false => Right::of(user.0.access()),
                },
            };
            // Nothing but a title, or only that an old text still fits.
            let saved = match new.patch.is_empty() {
                true => Ok(()),
                false => gesso_db::changes::save_in(&mut tx, new, base)
                    .await
                    .map(drop),
            };
            match saved {
                Ok(()) => beside(&mut tx, me, (was_page, &page), slug.as_deref()).await,
                Err(error) => Err(error),
            }
        }
        (Doc::Item { item: was, .. }, Doc::Item { mut item, .. }) => {
            if let Some(slug) = slug {
                validate_item_slug(&slug).map_err(|_| Fail::field("slug", "invalid slug"))?;
                item.slug = slug;
            }
            let patch = was.patch_to(&item);
            match patch.is_empty() {
                true => Ok(()),
                false => live::save_item(&mut tx, actor, was, patch, base)
                    .await
                    .map(drop),
            }
        }
        _ => return Err(ApiError::internal().into()),
    };
    if let Err(error) = saved {
        drop(tx);
        return Err(save_fail(&app.pool, &made, me, error).await);
    }
    still_inside(&mut tx, &reach, &made).await?;
    translations::saw_in(&mut tx, &made.id, &seen).await?;
    let shown = shown(&mut tx, &reach, &target, &lang).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&app);
    Ok(shown)
}

/// Title, address and settings of a page, which no patch reaches.
async fn beside(
    conn: &mut SqliteConnection,
    me: &str,
    (was, next): (&Page, &Page),
    slug: Option<&str>,
) -> Result<(), SaveError> {
    let (by, right) = (Author::user(me), Right::Allowed(Because::NoLook));
    let title = Some(next.title.as_str()).filter(|title| *title != was.title);
    if title.is_some() || slug.is_some() {
        pages::rename_in(conn, &was.id, title, slug, &by, right).await?;
    }
    let changed = |name: &&str| next.seo.get(*name) != was.seo.get(*name);
    let changed: Vec<&str> = SEO.into_iter().filter(|name| changed(name)).collect();
    if !changed.is_empty() {
        let mut page = pages::get_in(conn, &was.id).await?;
        let page = page.as_mut().ok_or(DbError::NotFound)?;
        for name in changed {
            let text = next.seo.get(name).cloned().unwrap_or_default();
            page.seo.insert(name.to_owned(), text);
        }
        pages::update_by(conn, page, &by, right).await?;
    }
    Ok(())
}
