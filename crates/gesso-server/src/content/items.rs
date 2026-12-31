//! Collection items in the editor: the table, one item, and everything that is
//! done to one or many of them.
//!
//! An item has a draft beside its live version. `PATCH` changes single fields
//! of the draft and says what the writer had on screen; publishing is a step of
//! its own. Clients from before that send a whole item with a status, which
//! still puts it live at once.

use super::editor_routes::{check_id, require_collection, require_site};
use super::live::{self, Actor};
use super::presence::{save_fail, valid_token, written};
use super::trash;
use crate::auth::{AuthUser, Part};
use crate::http::wire::{parse_fail, Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp, Turn};
use crate::media::handlers;
use crate::policy::Bypass;
use crate::publish::seen::plan_known;
use crate::publish::{go_live, owe_if, publish_with, take_down, Along, Shown};
use crate::reviews::{AtOnce, By, Face, On};
use crate::subject::{Facts, Subject};
use crate::versions::check_user;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use gesso_core::changes::{apply_mut, Op, MAX_OPS};
use gesso_core::content::value::{self, Problem};
use gesso_core::content::{
    address, new_id, validate_id, Collection, Dir, Field, FieldType, Filter, Item, ItemStatus,
    SortKey, Target, MAX_SLUG_LEN, PUBLISHED_AT, SEO_KEYS,
};
use gesso_core::languages::validate_item_slug;
use gesso_core::paragraphs::Was;
use gesso_core::reach::Reach;
use gesso_core::roles::Permission;
use gesso_db::changes::SaveError;
use gesso_db::listing::{self, Choice, Counts, Listed, Want};
use gesso_db::published::Approval;
use gesso_db::revisions::Base;
use gesso_db::standing::{self, Standing};
use gesso_db::together::Written;
use gesso_db::{approvals, audit, collections, items, own_roles, pending, translations, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use sqlx::{Connection, SqliteConnection};
use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;
use std::time::Instant;

/// An item can hold more than one long article.
pub(super) const ITEM_LIMIT: usize = 1024 * 1024;
/// A text of this many bytes is not repeated to an editor that has it.
const LONG_TEXT: usize = 200;
/// Stands for the content of the live version in `same` of an answer.
const LIVE: &str = "$live";
/// Most items one bulk action takes, which is a full page of the table.
const MAX_BULK: usize = 200;
/// Most items that can be put in order by hand.
const MAX_ORDER: usize = 10_000;
const PAGE_DEFAULT: i64 = 50;
const PAGE_MAX: i64 = 200;

pub(super) fn router() -> Router<AppState> {
    let trashed = post(trash::restore);
    Router::new()
        .route("/collections/{id}/items", get(list_items).post(create_item))
        .route("/collections/{id}/items/order", put(order_items))
        .route("/collections/{id}/items/bulk", post(bulk))
        .route("/collections/{id}/items/drafts", post(drafts))
        .route("/collections/{id}/rows", get(rows))
        .route("/sites/{site_id}/items", get(pick))
        .route(
            "/items/{id}",
            get(get_item).patch(patch_item).delete(trash::trash),
        )
        .route("/items/{id}/restore", trashed)
        .route("/items/{id}/permanent", axum::routing::delete(trash::purge))
        .route("/items/{id}/duplicate", post(duplicate_item))
        .route("/items/{id}/references", get(references))
}

/// An item as the editor opens it.
#[derive(Serialize)]
pub(crate) struct ItemOut {
    #[serde(flatten)]
    item: Item,
    site_id: String,
    /// Stands for all that `data` says, here and in `live`. See [`Held`].
    texts: String,
    /// What lists and messages call it.
    title: String,
    /// `draft`, `published`, `changed` or `trashed`.
    state: &'static str,
    /// What visitors see, and what waits.
    standing: Standing,
    /// Where the draft will be, when its collection has pages for its items.
    path: Option<String>,
    /// Everything that keeps the draft from being published.
    problems: Vec<Problem>,
    /// The items its references point at.
    refs: Vec<Choice>,
    /// The files its fields hold, as the media library shows them.
    media: Vec<handlers::Item>,
    /// The language it is in. Absent on a site with one.
    #[serde(skip_serializing_if = "Option::is_none")]
    lang: Option<String>,
    /// The fields that head office keeps the same at all locations.
    #[serde(skip_serializing_if = "Option::is_none")]
    fixed: Option<Vec<String>>,
}

/// The same for two versions of an item only when they say the same, letter by letter.
fn texts_of(item: &Item) -> Result<String, DbError> {
    let live = item.live.as_ref().map(|live| &live.data);
    let sum = Sha256::digest(serde_json::to_vec(&(&item.data, live))?);
    Ok(sum[..12].iter().map(|byte| format!("{byte:02x}")).collect())
}

impl ItemOut {
    /// Take out the long texts that the writer has: those just `sent` and stored as they are,
    /// and those that nobody touched, when the writer `has` the item as it was `before`.
    /// Says which, for the writer to put them back.
    fn leave_out(
        &mut self,
        has: bool,
        before: &Item,
        sent: Option<&Map<String, Value>>,
    ) -> Vec<String> {
        let long = |value: &Value| value.as_str().is_some_and(|text| text.len() > LONG_TEXT);
        let known = |key: &String, value: &Value| match sent.and_then(|sent| sent.get(key)) {
            Some(sent) => sent == value,
            None => has && before.data.get(key) == Some(value),
        };
        let data = &mut self.item.data;
        let mut same: Vec<String> = (data.iter())
            .filter(|(key, value)| long(value) && known(key, value))
            .map(|(key, _)| key.clone())
            .collect();
        same.iter().for_each(|key| drop(data.remove(key)));
        if let (true, Some(live), Some(was)) = (has, &mut self.item.live, &before.live) {
            if live.data == was.data && live.data.values().any(long) {
                live.data.clear();
                same.push(LIVE.to_owned());
            }
        }
        same
    }
}

/// Ids named in some fields, each once.
fn ids_of<'a>(links: impl Iterator<Item = value::Link<'a>>) -> Vec<String> {
    let ids: BTreeSet<&str> = links.map(|link| link.id).collect();
    ids.into_iter().map(str::to_owned).collect()
}

/// Names for what references point at. Of a draft outside the part of the site
/// that somebody works on they read that it is there, and nothing about it: a
/// reference to it is not a broken one.
async fn refs_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    ids: &[String],
    reach: &Reach,
) -> Result<Vec<Choice>, DbError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut found = listing::choices_in(conn, site_id, ids, reach).await?;
    if reach.is_limited() && found.len() < ids.len() {
        let all = listing::choices_in(conn, site_id, ids, &Reach::Everywhere).await?;
        let hidden = all.into_iter().filter(|choice| choice.state != "trashed");
        let hidden: Vec<Choice> = hidden
            .filter(|choice| !found.iter().any(|known| known.id == choice.id))
            .map(|choice| Choice {
                title: String::new(),
                slug: String::new(),
                state: "outside".into(),
                ..choice
            })
            .collect();
        found.extend(hidden);
    }
    Ok(found)
}

/// Names for what these versions of one item point at.
pub(crate) async fn named_by(
    conn: &mut SqliteConnection,
    site_id: &str,
    versions: &[&Item],
    reach: &Reach,
) -> Result<(Vec<Choice>, Vec<handlers::Item>), DbError> {
    let Some(first) = versions.first() else {
        return Ok((Vec::new(), Vec::new()));
    };
    let fields = collections::list_fields_on(conn, &first.collection_id).await?;
    let data = || versions.iter().map(|item| &item.data);
    let ids = ids_of(data().flat_map(|data| value::references(&fields, data)));
    let files = ids_of(data().flat_map(|data| value::files(&fields, data)));
    let refs = refs_in(conn, site_id, &ids, reach).await?;
    Ok((refs, handlers::named_in(conn, &files).await?))
}

pub(crate) async fn body_of(
    conn: &mut SqliteConnection,
    id: &str,
    reach: &Reach,
) -> Result<ItemOut, DbError> {
    let item = items::get_any_in(conn, id)
        .await?
        .ok_or(DbError::NotFound)?;
    let collection = collections::get_in(conn, &item.collection_id)
        .await?
        .ok_or(DbError::NotFound)?;
    let fields = collections::list_fields_on(conn, &collection.id).await?;
    let ids = ids_of(value::references(&fields, &item.data).into_iter());
    let files = ids_of(value::files(&fields, &item.data).into_iter());
    Ok(ItemOut {
        texts: texts_of(&item)?,
        title: item.title(&collection),
        state: listing::State::of(&item).as_str(),
        standing: standing::of(conn, &Target::item(id))
            .await?
            .unwrap_or_default(),
        path: collection
            .path_of(&item.slug)
            .map(|path| address::url_path(&path)),
        problems: items::problems_in(conn, &item).await?,
        refs: refs_in(conn, &collection.site_id, &ids, reach).await?,
        media: handlers::named_in(conn, &files).await?,
        lang: translations::language_of_item(conn, &collection.site_id, &item.slug).await?,
        fixed: gesso_db::brand::home::fixed_fields_in(conn, id).await?,
        site_id: collection.site_id,
        item,
    })
}

fn parse_status(raw: &str) -> Res<ItemStatus> {
    ItemStatus::from_str(raw).map_err(|_| Fail::field("status", "invalid status"))
}

fn check_slug(slug: &str) -> Res<()> {
    validate_item_slug(slug).map_err(|_| Fail::field("slug", "invalid slug"))
}

fn check_seo_keys(seo: &Map<String, Value>) -> Res<()> {
    match seo.keys().find(|key| !SEO_KEYS.contains(&key.as_str())) {
        Some(key) => Err(Fail::field(
            format!("$seo.{key}"),
            "There is no such setting.",
        )),
        None => Ok(()),
    }
}

/// Dates put posts in order for visitors, so choosing one is part of publishing.
fn check_date(user: &AuthUser, before: Option<&Value>, after: Option<&Value>) -> Res<()> {
    if before == after || user.can(Permission::Publish) {
        return Ok(());
    }
    Err(Fail::field(
        format!("$seo.{PUBLISHED_AT}"),
        "Only people who may publish can choose the publication date.",
    ))
}

fn page_limit(raw: Option<i64>) -> i64 {
    match raw {
        Some(n) if n > 0 => n.min(PAGE_MAX),
        _ => PAGE_DEFAULT,
    }
}

#[derive(Serialize)]
struct ItemsBody {
    items: Vec<Item>,
    next_after: Option<String>,
}

#[derive(Deserialize)]
struct ListQuery {
    status: Option<String>,
    after: Option<String>,
    limit: Option<i64>,
}

/// Every item with all of its content, by slug. For API clients. A page of
/// very long items ends before its limit.
async fn list_items(
    State(state): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Path(id): Path<String>,
    Query(q): Query<ListQuery>,
) -> Res<Json<ItemsBody>> {
    require_collection(&state.pool, &id).await?;
    let status = q.status.as_deref().map(parse_status).transpose()?;
    if let Some(after) = &q.after {
        validate_item_slug(after).map_err(|_| Fail::from(ApiError::bad_request("invalid id")))?;
    }
    let limit = page_limit(q.limit);
    let list = items::list(&state.pool, &id, status, q.after.as_deref(), limit);
    let (mut items, more) = list.await?;
    let next_after = items.last().filter(|_| more).map(|item| item.slug.clone());
    items.retain(|item| reach.has_item(&item.id, &id));
    Ok(Json(ItemsBody { items, next_after }))
}

#[derive(Deserialize)]
pub(super) struct RowsQuery {
    #[serde(default)]
    pub q: String,
    state: Option<String>,
    /// A field, or `$title`, `$slug`, … with `-` in front for the other way.
    sort: Option<String>,
    /// JSON: `[{ "field", "op", "value" }]`, as in a list on a page.
    filter: Option<String>,
    after: Option<String>,
    /// Rows to skip instead of `after`, for a table scrolled to its middle.
    offset: Option<i64>,
    limit: Option<i64>,
    /// Keys of the fields to return, separated by commas.
    fields: Option<String>,
    /// `false` leaves out the counts, which a table needs only once.
    counts: Option<bool>,
    /// For the place of one item in this list.
    pub item: Option<String>,
}

impl RowsQuery {
    pub(super) fn state(&self) -> Res<Option<listing::State>> {
        match self.state.as_deref() {
            None | Some("" | "all") => Ok(None),
            Some(name) => listing::State::parse(name)
                .map(Some)
                .ok_or_else(|| Fail::field("state", "There is no such state.")),
        }
    }

    pub(super) fn filters(&self) -> Res<Vec<Filter>> {
        match self.filter.as_deref() {
            None | Some("") => Ok(Vec::new()),
            Some(raw) => serde_json::from_str(raw)
                .map_err(|_| Fail::field("filter", "This filter is not valid.")),
        }
    }

    pub(super) fn sort(&self) -> Option<SortKey> {
        let raw = self.sort.as_deref().filter(|s| !s.is_empty())?;
        Some(match raw.strip_prefix('-') {
            Some(field) => SortKey::desc(field),
            None => SortKey::asc(raw),
        })
    }
}

/// One line of the table.
#[derive(Serialize)]
struct Row {
    id: String,
    slug: String,
    title: String,
    state: String,
    status: ItemStatus,
    revision: i64,
    position: i64,
    created_at: i64,
    /// Name of the person who made it.
    author: Option<String>,
    updated_at: i64,
    published_at: Option<i64>,
    first_published_at: Option<i64>,
    /// When a waiting schedule publishes it.
    scheduled_for: Option<String>,
    /// `in_review`, `changes_requested` or `approved`.
    review: Option<String>,
    standing: Standing,
    /// What its language is called, on a site with several.
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    data: Map<String, Value>,
}

#[derive(Serialize)]
struct RowsBody {
    rows: Vec<Row>,
    /// Items that match, on all pages.
    total: i64,
    /// `after` of the next page.
    next: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    counts: Option<Counts>,
    /// The items that references in these rows point at.
    refs: Vec<Choice>,
    /// The files in these rows.
    media: Vec<handlers::Item>,
}

async fn rows(
    State(state): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Path(id): Path<String>,
    Query(q): Query<RowsQuery>,
) -> Res<Json<RowsBody>> {
    let collection = require_collection(&state.pool, &id).await?;
    let filters = q.filters()?;
    let state_of = q.state()?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let fields = collections::list_fields_on(&mut tx, &id).await?;
    let shown: Vec<_> = match q.fields.as_deref() {
        Some(keys) => fields
            .iter()
            .filter(|f| keys.split(',').any(|key| key.trim() == f.key))
            .cloned()
            .collect(),
        // Long texts are not for a table.
        None => fields
            .iter()
            .filter(|f| {
                !matches!(
                    f.field_type,
                    FieldType::RichText
                        | FieldType::LongText
                        | FieldType::Repeater
                        | FieldType::Json
                )
            })
            .cloned()
            .collect(),
    };
    let keys: Vec<&str> = shown.iter().map(|f| f.key.as_str()).collect();
    let query = listing::Query {
        collection_id: &id,
        state: state_of,
        text: &q.q,
        filters: &filters,
        sort: q.sort(),
        after: q.after.as_deref(),
        offset: q.offset.unwrap_or_default().max(0),
        limit: page_limit(q.limit),
        want: Want::Cells(&keys),
        reach: reach.clone(),
        among: None,
    };
    let page = listing::list_in(&mut tx, &query, &fields).await?;
    let mut rows: Vec<Row> = page.items.into_iter().map(row).collect();
    let all = rows.iter().map(|row| (&*row.id, &*row.slug)).collect();
    if let Some(names) = translations::names_in(&mut tx, &collection.site_id, all).await? {
        for (row, name) in rows.iter_mut().zip(names) {
            row.language = Some(name);
        }
    }
    let data = || rows.iter().map(|row| &row.data);
    let ids = ids_of(data().flat_map(|data| value::references(&shown, data)));
    let refs = refs_in(&mut tx, &collection.site_id, &ids, &reach).await?;
    // The first of a gallery stands for all of them in a table.
    let files = ids_of(data().flat_map(|data| {
        let mut files = value::files(&shown, data);
        files.dedup_by(|a, b| a.field.split('[').next() == b.field.split('[').next());
        files
    }));
    let media = handlers::named_in(&mut tx, &files).await?;
    let counts = match q.counts {
        Some(false) => None,
        _ => Some(listing::counts_in(&mut tx, &id, &reach).await?),
    };
    Ok(Json(RowsBody {
        rows,
        total: page.total,
        next: page.next,
        counts,
        refs,
        media,
    }))
}

fn row(listed: Listed) -> Row {
    let item = listed.item;
    Row {
        title: listed.title,
        state: listed.state,
        status: item.status,
        revision: item.revision,
        position: item.position,
        created_at: item.created_at,
        author: listed.author,
        updated_at: item.updated_at,
        published_at: item.live.as_ref().map(|live| live.published_at),
        first_published_at: item.live.as_ref().map(|live| live.first_published_at),
        scheduled_for: listed.standing.goes_live_at.clone(),
        review: listed.standing.review.clone(),
        standing: listed.standing,
        language: None,
        id: item.id,
        slug: item.slug,
        data: item.data,
    }
}

#[derive(Deserialize)]
struct PickQuery {
    /// Slug of the collection a reference points into.
    collection: Option<String>,
    #[serde(default)]
    q: String,
    after: Option<String>,
    limit: Option<i64>,
    /// Name these items instead of searching, separated by commas.
    ids: Option<String>,
}

#[derive(Serialize)]
struct Choices {
    items: Vec<Choice>,
    next: Option<String>,
}

/// Items to choose from for a reference, or the names of those already chosen.
async fn pick(
    State(state): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Path(site_id): Path<String>,
    Query(q): Query<PickQuery>,
) -> Res<Json<Choices>> {
    require_site(&state.pool, &site_id).await?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    if let Some(ids) = &q.ids {
        let ids: Vec<String> = ids
            .split(',')
            .filter(|id| validate_id(id).is_ok())
            .take(PAGE_MAX as usize)
            .map(str::to_owned)
            .collect();
        let items = listing::choices_in(&mut tx, &site_id, &ids, &reach).await?;
        return Ok(Json(Choices { items, next: None }));
    }
    let slug = q.collection.as_deref().unwrap_or_default();
    let collection = collections::by_slug_in(&mut tx, &site_id, slug)
        .await?
        .ok_or_else(|| Fail::field("collection", "There is no such collection."))?;
    if reach.is_limited() {
        let (id, after, limit) = (&collection.id, q.after.as_deref(), page_limit(q.limit));
        let (items, next) = listing::pick_in(&mut tx, id, &q.q, after, limit, &reach).await?;
        return Ok(Json(Choices { items, next }));
    }
    let fields = collections::list_fields_on(&mut tx, &collection.id).await?;
    let query = listing::Query {
        collection_id: &collection.id,
        text: &q.q,
        sort: Some(SortKey {
            field: "$title".into(),
            dir: Dir::Asc,
        }),
        after: q.after.as_deref(),
        limit: page_limit(q.limit),
        want: Want::Cells(&[]),
        ..listing::Query::default()
    };
    let page = listing::list_in(&mut tx, &query, &fields).await?;
    let items = page
        .items
        .into_iter()
        .map(|listed| Choice {
            id: listed.item.id,
            collection_id: listed.item.collection_id,
            title: listed.title,
            slug: listed.item.slug,
            state: listed.state,
        })
        .collect();
    Ok(Json(Choices {
        items,
        next: page.next,
    }))
}

async fn get_item(
    State(state): State<AppState>,
    Part(reach): Part,
    Subject(target): Subject,
) -> Res<Json<ItemOut>> {
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    if items::get_in(&mut tx, &target.id).await?.is_none() {
        return Err(ApiError::not_found().into());
    }
    Ok(Json(body_of(&mut tx, &target.id, &reach).await?))
}

/// Items that point at this one. From outside the part of the site that
/// somebody works on, those that visitors see.
async fn references(
    State(state): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Subject(target): Subject,
) -> Res<Json<Value>> {
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let item = items::get_any_in(&mut tx, &target.id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if !own_roles::has_in(&mut tx, &reach, &target).await? {
        return Err(ApiError::outside().into());
    }
    let mut referrers = items::referrers_in(&mut tx, &target.id).await?;
    if reach.is_limited() {
        let ids: Vec<String> = referrers.iter().map(|from| from.id.clone()).collect();
        let own = own_roles::within_in(&mut tx, &reach, &ids).await?;
        referrers.retain(|from| from.live || own.contains(&from.id));
        let site = live::site_of(&mut tx, &item.collection_id).await?;
        for named in listing::choices_in(&mut tx, &site, &ids, &reach).await? {
            for from in referrers.iter_mut().filter(|from| from.id == named.id) {
                from.title.clone_from(&named.title);
            }
        }
    }
    Ok(Json(json!({ "referrers": referrers })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateItem {
    /// Made up by an editor that lets people write before the server knows of
    /// the item. It can then send the item twice without making two.
    id: Option<String>,
    /// Account that wrote it, as in [`PatchItem`].
    user: Option<String>,
    /// Made from the title when left out.
    slug: Option<String>,
    status: Option<String>,
    #[serde(default)]
    data: Map<String, Value>,
    #[serde(default)]
    seo: Map<String, Value>,
}

impl CreateItem {
    /// The new item, with the defaults of its fields and an address that is
    /// free when the client did not choose one.
    pub(crate) async fn into_item(
        self,
        conn: &mut SqliteConnection,
        collection_id: &str,
    ) -> Res<Item> {
        let collection = collections::get_in(conn, collection_id)
            .await?
            .ok_or_else(ApiError::not_found)?;
        let fields = collections::list_fields_on(conn, collection_id).await?;
        let mut data = self.data;
        let zone = gesso_db::sites::zone_in(conn, &collection.site_id).await?;
        value::defaults(&fields, &mut data, gesso_db::now_ms(), &zone);
        let slug = match self.slug.filter(|slug| !slug.is_empty()) {
            Some(slug) => slug,
            None => {
                let name = value::item_title(collection.title_field.as_deref(), &data, "");
                let fallback = match collection.singular_name.as_str() {
                    "" => "item",
                    name => name,
                };
                let base = address::slug_or(&name, fallback);
                items::free_slug_in(conn, &collection, &base).await?
            }
        };
        Ok(Item {
            id: self.id.unwrap_or_else(new_id),
            collection_id: collection_id.to_owned(),
            slug,
            data,
            seo: self.seo,
            status: match self.status.as_deref() {
                Some(status) => parse_status(status)?,
                None => ItemStatus::Draft,
            },
            ..Item::default()
        })
    }
}

impl WireBody for CreateItem {
    const MAX_BYTES: usize = ITEM_LIMIT;
    fn validate(&self) -> Res<()> {
        if self
            .id
            .as_deref()
            .is_some_and(|id| validate_id(id).is_err())
        {
            return Err(Fail::field("id", "invalid id"));
        }
        if let Some(slug) = self.slug.as_deref().filter(|slug| !slug.is_empty()) {
            check_slug(slug)?;
        }
        if let Some(status) = &self.status {
            parse_status(status)?;
        }
        check_seo_keys(&self.seo)
    }
}

async fn create_item(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
    Wire(body): Wire<CreateItem>,
) -> Res<(StatusCode, Json<Patched>)> {
    check_user(body.user.as_deref(), &user.0)?;
    let collection = require_collection(&state.pool, &id).await?;
    let ip = ip.to_string();
    let mut tx = user.begin(&state.pool).await?;
    if let Some(chosen) = &body.id {
        if items::id_taken_in(&mut tx, chosen).await? {
            return made_before(&mut tx, chosen, &id, &user).await;
        }
    }
    let item = body.into_item(&mut tx, &id).await?;
    check_date(&user, None, item.seo.get(PUBLISHED_AT))?;
    let live = item.status == ItemStatus::Published;
    if live {
        let (site, subject) = (&collection.site_id, &item.id);
        bypass
            .live(&mut tx, &user, site, subject, "item.create")
            .await?;
    }
    let actor = Actor::of(&user, &ip);
    let item = live::create_item(&mut tx, &state, actor, item).await?;
    let body = body_of(&mut tx, &item.id, &user.0.reach()).await?;
    let owed = owe_if(&state, live);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    owed.pay().await;
    Ok((StatusCode::CREATED, Json(Patched::unseen(body, false))))
}

/// The answer to a request whose first answer got lost: the item it made. An
/// id that belongs to anything else is refused.
async fn made_before(
    conn: &mut SqliteConnection,
    id: &str,
    collection_id: &str,
    user: &AuthUser,
) -> Res<(StatusCode, Json<Patched>)> {
    let made = items::get_in(conn, id).await?.filter(|item| {
        item.collection_id == collection_id
            && item.created_by.as_deref() == Some(user.0.user_id.as_str())
    });
    if made.is_none() {
        return Err(Fail::Body(
            StatusCode::CONFLICT,
            Box::new(json!({
                "error": "exists",
                "message": "There is already something with this id.",
            })),
        ));
    }
    let body = body_of(conn, id, &user.0.reach()).await?;
    Ok((StatusCode::OK, Json(Patched::unseen(body, true))))
}

/// Single fields to set and clear in the draft, or the whole item as older
/// clients send it. The two forms do not mix.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PatchItem {
    /// New values by field key.
    set: Option<Map<String, Value>>,
    /// Keys of the fields to empty.
    unset: Option<Vec<String>>,
    /// Search settings to change. `null` removes one.
    seo: Option<Map<String, Value>>,
    /// Draft revision the writer had on screen. Without it nothing is compared.
    base: Option<i64>,
    /// Refuse it when anybody has written since `base`, also when it would fit.
    #[serde(default)]
    exact: bool,
    /// The tab. Its own earlier writes count as seen.
    client: Option<String>,
    /// Names this write, so sending it twice applies it once.
    batch: Option<String>,
    /// Revision up to which the writer chose to overwrite what others changed.
    accept: Option<i64>,
    /// Revision up to which the writer chose to leave what others changed. The
    /// own version of it goes into the history.
    yields: Option<i64>,
    /// What texts of several paragraphs said before, by field key. With it, two
    /// people can write in one text.
    #[serde(default)]
    was: BTreeMap<String, Was>,
    /// Account that made the edit.
    user: Option<String>,

    slug: Option<String>,

    /// Whole-item form.
    status: Option<String>,
    data: Option<Map<String, Value>>,
    patch: Option<Vec<Op>>,
    /// What the checks of this item said, for a write that goes live at once.
    seen: Option<String>,
}

impl PatchItem {
    /// Whether this is the form older clients send.
    fn whole(&self) -> bool {
        self.status.is_some()
            || self.data.is_some()
            || self.patch.is_some()
            || (self.base.is_none()
                && self.client.is_none()
                && self.set.is_none()
                && self.unset.is_none()
                && self.seo.is_none())
    }

    fn is_empty(&self) -> bool {
        self.slug.is_none()
            && self.status.is_none()
            && self.data.is_none()
            && self.patch.as_ref().is_none_or(Vec::is_empty)
            && self.set.as_ref().is_none_or(Map::is_empty)
            && self.unset.as_ref().is_none_or(Vec::is_empty)
            && self.seo.as_ref().is_none_or(Map::is_empty)
    }

    fn base<'a>(&'a self, was: &'a [Written]) -> Base<'a> {
        Base {
            revision: self.base,
            client: self.client.as_deref(),
            batch: self.batch.as_deref(),
            accept: self.accept,
            yields: self.yields,
            was,
            exact: self.exact,
        }
    }

    /// The change to single fields, as a patch of the item.
    fn ops(&self, id: &str) -> Vec<Op> {
        let set = |prop: String, value: &Value| Op::Set {
            id: id.to_owned(),
            prop,
            value: value.clone(),
        };
        let unset = |prop: String| Op::Unset {
            id: id.to_owned(),
            prop,
        };
        let mut ops = Vec::new();
        if let Some(slug) = &self.slug {
            ops.push(set("$slug".into(), &json!(slug)));
        }
        for (key, value) in self.set.iter().flatten() {
            ops.push(match value {
                Value::Null => unset(key.clone()),
                value => set(key.clone(), value),
            });
        }
        for key in self.unset.iter().flatten() {
            ops.push(unset(key.clone()));
        }
        for (key, value) in self.seo.iter().flatten() {
            let prop = format!("$seo.{key}");
            ops.push(match value {
                Value::Null => unset(prop),
                value => set(prop, value),
            });
        }
        ops
    }

    /// The same change with `data` as a request for a review means it: what it
    /// does not name stays as it is in `item`, and `null` empties a field.
    pub(crate) fn beside(mut self, item: &Item) -> Self {
        self.data = self.data.map(|named| {
            let mut all = item.data.clone();
            for (key, value) in named {
                match value {
                    Value::Null => drop(all.remove(&key)),
                    value => drop(all.insert(key, value)),
                }
            }
            all
        });
        self
    }

    /// What `item` says and the whole-item form leaves out or says differently.
    fn replaced<'a>(&self, item: &'a Item) -> Vec<&'a str> {
        let slug = self.slug.as_ref().filter(|slug| **slug != item.slug);
        let mut out: Vec<&str> = slug.map(|_| "$slug").into_iter().collect();
        if let Some(data) = &self.data {
            let gone = |(key, value): &(&String, &Value)| data.get(*key) != Some(*value);
            out.extend(item.data.iter().filter(gone).map(|(key, _)| key.as_str()));
        }
        out
    }

    /// Change `item` to what this asks for.
    pub(crate) fn apply(self, item: &mut Item) -> Res<()> {
        if self.is_empty() {
            return Err(parse_fail());
        }
        let ops = match self.whole() {
            true => self.patch.unwrap_or_default(),
            false => self.ops(&item.id),
        };
        if let Some(slug) = self.slug {
            item.slug = slug;
        }
        if let Some(status) = self.status.as_deref() {
            item.status = parse_status(status)?;
        }
        if let Some(data) = self.data {
            item.data = data;
        }
        if !ops.is_empty() {
            let mut node = item.node();
            apply_mut(&mut node, &ops).map_err(|_| ApiError::unprocessable("invalid patch"))?;
            item.set_node(&node);
        }
        Ok(())
    }
}

impl WireBody for PatchItem {
    const MAX_BYTES: usize = ITEM_LIMIT;
    fn validate(&self) -> Res<()> {
        let fields = self.set.is_some() || self.unset.is_some() || self.seo.is_some();
        if (self.data.is_some() && self.patch.is_some())
            || (self.whole() && (fields || self.base.is_some() || !self.was.is_empty()))
        {
            return Err(parse_fail());
        }
        if let Some(slug) = &self.slug {
            check_slug(slug)?;
        }
        if let Some(status) = &self.status {
            parse_status(status)?;
        }
        if let Some(seo) = &self.seo {
            check_seo_keys(seo)?;
        }
        if self.patch.as_ref().is_some_and(|p| p.len() > MAX_OPS) {
            return Err(ApiError::unprocessable("invalid patch").into());
        }
        for key in self
            .set
            .iter()
            .flat_map(Map::keys)
            .chain(self.unset.iter().flatten())
        {
            if key.starts_with('$') {
                return Err(Fail::field(key.clone(), "There is no such field."));
            }
        }
        for (field, value) in [("client", &self.client), ("batch", &self.batch)] {
            if value.as_ref().is_some_and(|v| !valid_token(v)) {
                return Err(Fail::field(field, "invalid id"));
            }
        }
        Ok(())
    }
}

/// What the writer has on screen, so that the answer need not repeat a long article. In the address
/// and not in the body: a server from before this ignores it there, and answers with everything.
#[derive(Deserialize)]
struct Held {
    /// `texts` of the item as the writer got it last.
    have: Option<String>,
}

/// An item after a write to its draft.
#[derive(Serialize)]
struct Patched {
    #[serde(flatten)]
    item: ItemOut,
    /// Fields that are left out of `data`: they say what the writer sent, or what they said before.
    /// `$live` for `live.data`. Only for a writer that said what it has.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    same: Vec<String>,
    /// The change in the history, for undo. Absent when nothing was left to do.
    #[serde(skip_serializing_if = "Option::is_none")]
    change_id: Option<String>,
    /// The draft also holds edits by others that the writer has not loaded.
    behind: bool,
    /// This batch was already saved by an earlier request.
    repeated: bool,
}

impl Patched {
    /// An item that was just made, or `repeated` when that was some time ago.
    fn unseen(item: ItemOut, repeated: bool) -> Self {
        Self {
            behind: repeated,
            repeated,
            change_id: None,
            same: Vec::new(),
            item,
        }
    }
}

async fn patch_item(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Subject(target): Subject,
    Query(held): Query<Held>,
    Wire(body): Wire<PatchItem>,
) -> Res<Json<Patched>> {
    if body.is_empty() {
        return Err(parse_fail());
    }
    check_user(body.user.as_deref(), &user.0)?;
    let ip = ip.to_string();
    let me = user.0.user_id.as_str();
    let actor = Actor::of(&user, &ip);
    let mut tx = user.begin(&state.pool).await?;
    let item = items::get_in(&mut tx, &target.id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if body.whole() {
        return put_whole(&state, tx, &user, &bypass, actor, item, body).await;
    }
    if let Some(date) = body.seo.as_ref().and_then(|seo| seo.get(PUBLISHED_AT)) {
        let date = Some(date).filter(|date| !date.is_null());
        check_date(&user, item.seo.get(PUBLISHED_AT), date)?;
    }
    let ops = body.ops(&item.id);
    let was = written(&body.was, |key| (item.id.clone(), key.to_owned()));
    let saved = match live::save_item(&mut tx, actor, &item, ops, body.base(&was)).await {
        Ok((_, saved)) => saved,
        Err(err) => {
            drop(tx);
            return Err(save_fail(&state.pool, &target, me, err).await);
        }
    };
    let mut out = body_of(&mut tx, &target.id, &user.0.reach()).await?;
    let same = match held.have {
        Some(have) => out.leave_out(have == texts_of(&item)?, &item, body.set.as_ref()),
        None => Vec::new(),
    };
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(Json(Patched {
        item: out,
        same,
        change_id: saved.change.map(|change| change.id),
        behind: saved.behind,
        repeated: saved.repeated,
    }))
}

/// The form older clients send: what it says is live at once when the item is,
/// or becomes, published.
async fn put_whole(
    state: &AppState,
    mut tx: gesso_db::Tx,
    user: &AuthUser,
    bypass: &Bypass,
    actor: Actor<'_>,
    mut item: Item,
    body: PatchItem,
) -> Res<Json<Patched>> {
    let was_live = item.live.is_some();
    // It would put edits online that this client knows nothing about.
    if was_live && item.has_unpublished_edits() && body.data.is_none() && body.status.is_none() {
        return Err(ApiError::conflict(
            "This item has edits that are not published. Publish them, or change single fields with \"set\".",
        )
        .into());
    }
    let date = item.seo.get(PUBLISHED_AT).cloned();
    let seen = body.seen.clone();
    let target = Target::item(&item.id);
    let about = Facts::of(&mut tx, &target).await?;
    let told = Shown {
        user,
        about: &about,
        seen: seen.as_deref(),
    };
    told.drops(&mut tx, &body.replaced(&item)).await?;
    body.apply(&mut item)?;
    check_date(user, date.as_ref(), item.seo.get(PUBLISHED_AT))?;
    let live = was_live || item.status == ItemStatus::Published;
    let mut approval = Approval::Required;
    told.not_moved(&mut tx).await?;
    if was_live && item.status == ItemStatus::Draft && seen.is_none() {
        plan_known(&mut tx, &about, None).await?;
    }
    if live {
        user.require(Permission::Publish)?;
        let site = live::site_of(&mut tx, &item.collection_id).await?;
        // Also when only this item was sent for review.
        if approvals::binds(&mut tx, &target, &site).await? {
            let action = "item.update";
            bypass.admit(&mut tx, user, &item.id, action).await?;
        }
        approval = Approval::Bypassed;
    }
    let item = live::put_item(
        &mut tx,
        state,
        actor,
        actor.user,
        &item,
        approval,
        Some(&told),
    )
    .await?;
    let item = body_of(&mut tx, &item.id, &user.0.reach()).await?;
    let owed = owe_if(state, live);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(state);
    owed.pay().await;
    Ok(Json(Patched {
        item,
        same: Vec::new(),
        change_id: None,
        behind: false,
        repeated: false,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

impl WireBody for Empty {
    const MAX_BYTES: usize = 64;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// `about` gives `about-copy`, `about-copy-2` and so on, within the length of
/// a slug.
pub(super) fn copy_slug(base: &str, n: u32) -> String {
    let suffix = match n {
        0 | 1 => "-copy".to_owned(),
        n => format!("-copy-{n}"),
    };
    let max = MAX_SLUG_LEN - suffix.len();
    let head: String = base.chars().take(max).collect();
    format!("{}{suffix}", head.trim_end_matches('-'))
}

async fn duplicate_item(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    Wire(_): Wire<Empty>,
) -> Res<(StatusCode, Json<ItemOut>)> {
    let ip = ip.to_string();
    let mut tx = user.begin(&state.pool).await?;
    let src = items::get_in(&mut tx, &target.id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let collection = collections::get_in(&mut tx, &src.collection_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut n = 1;
    let slug = loop {
        let slug = copy_slug(&src.slug, n);
        if items::slug_in_the_way(&mut tx, &collection, &slug, None)
            .await?
            .is_none()
        {
            break slug;
        }
        n += 1;
    };
    let mut seo = src.seo;
    seo.remove(PUBLISHED_AT);
    let copy = Item {
        id: new_id(),
        collection_id: src.collection_id,
        slug,
        data: src.data,
        seo,
        ..Item::default()
    };
    let actor = Actor::of(&user, &ip);
    // Whose text it holds that nobody has published: theirs in the copy too.
    let theirs = pending::authors_in(&mut tx, &target).await?;
    let item = live::create_item(&mut tx, &state, actor, copy).await?;
    pending::made_with_in(&mut tx, &Target::item(&item.id), actor.user, theirs).await?;
    let body = body_of(&mut tx, &item.id, &user.0.reach()).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok((StatusCode::CREATED, Json(body)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Order {
    ids: Vec<String>,
    /// Put them right behind this item. Without it they come first.
    after: Option<String>,
}

impl WireBody for Order {
    const MAX_BYTES: usize = 512 * 1024;
    fn validate(&self) -> Res<()> {
        if self.ids.is_empty() || self.ids.len() > MAX_ORDER {
            return Err(Fail::field("ids", "Name 1 to 10000 items."));
        }
        Ok(())
    }
}

/// Put items in order by hand. The order is not part of a draft: lists that
/// use it show it at once.
async fn order_items(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
    Wire(body): Wire<Order>,
) -> Res<StatusCode> {
    user.require(Permission::Edit)?;
    let collection = require_collection(&state.pool, &id).await?;
    let ip = ip.to_string();
    let mut tx = user.begin(&state.pool).await?;
    let live = live::has_live_items(&mut tx, &id).await?;
    if live {
        bypass
            .live_or_ask(&mut tx, &user, &collection.site_id, &id, "item.order")
            .await?;
    }
    order_in(&mut tx, Actor::of(&user, &ip), &id, &body).await?;
    let owed = owe_if(&state, live);
    tx.commit().await.map_err(DbError::from)?;
    owed.pay().await;
    Ok(StatusCode::NO_CONTENT)
}

async fn order_in(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    collection: &str,
    body: &Order,
) -> Result<(), DbError> {
    items::order_in(conn, collection, &body.ids, body.after.as_deref()).await?;
    let moved = format!("{} moved", body.ids.len());
    let (by, about) = (Some(actor.user), Some(collection));
    audit::record(&mut *conn, "item.order", by, about, actor.ip, Some(&moved)).await
}

impl AtOnce for Order {
    const NEEDS: Permission = Permission::Publish;

    /// The lines leave some out when there are many.
    fn replaces(&self, other: &Self) -> bool {
        other.ids.iter().all(|id| self.ids.contains(id))
    }

    /// Only what moves is named: a list can have thousands. It is about the
    /// places these items have now, and what stands before each.
    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        /// Most moved items that are named one by one.
        const NAMED: usize = 50;
        let collection = collections::get_in(conn, on.target).await?;
        let Some(collection) = collection.filter(|found| found.site_id == on.site) else {
            return Ok(None);
        };
        let order: Vec<String> = sqlx::query_scalar(
            "SELECT id FROM items WHERE collection_id = ? AND deleted_at IS NULL
             ORDER BY position, slug",
        )
        .bind(on.target)
        .fetch_all(&mut *conn)
        .await
        .map_err(DbError::from)?;
        let mut places = Vec::with_capacity(self.ids.len());
        for id in &self.ids {
            let Some(at) = order.iter().position(|one| one == id) else {
                return Ok(None);
            };
            places.push((
                at,
                id.as_str(),
                at.checked_sub(1).map(|at| order[at].as_str()),
            ));
        }
        places.sort_unstable();
        let mut shown = Map::new();
        for (at, id, _) in places.iter().take(NAMED) {
            let item = items::get_in(conn, id).await?;
            let name = item.map(|item| item.title(&collection)).unwrap_or_default();
            let mut key = name.clone();
            for n in 2.. {
                if !shown.contains_key(&key) {
                    break;
                }
                key = format!("{name} ({n})");
            }
            shown.insert(key, json!(at + 1));
        }
        let title = format!("Change the order of {}", collection.name);
        Ok(Some(
            Face::new(title, json!({ "order": shown })).on(json!(places)),
        ))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        Ok(order_in(conn, by.actor, on.target, &self).await?)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum BulkAction {
    /// Set and clear fields of the drafts.
    Set,
    Publish,
    Unpublish,
    Trash,
    Restore,
    /// For good. Only from the trash.
    Delete,
}

impl BulkAction {
    fn permission(self) -> Permission {
        match self {
            Self::Set => Permission::Edit,
            Self::Publish | Self::Unpublish => Permission::Publish,
            Self::Trash | Self::Restore => Permission::Delete,
            Self::Delete => Permission::Purge,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bulk {
    action: BulkAction,
    ids: Vec<String>,
    /// For `set`.
    #[serde(default)]
    set: Map<String, Value>,
    #[serde(default)]
    unset: Vec<String>,
    /// For `set`, on fields that hold several values: what to put after the
    /// ones an item has, and what to take out of them.
    #[serde(default)]
    add: BTreeMap<String, Vec<Value>>,
    #[serde(default)]
    remove: BTreeMap<String, Vec<Value>>,
    /// For `trash`: take the items out of those that point at them.
    #[serde(default)]
    detach: bool,
    /// For `publish`: other drafts of the site to publish first.
    #[serde(default)]
    with: Vec<Along>,
    /// For `publish`, by item: what the answer about these items said of it, as
    /// that names it.
    #[serde(default)]
    seen: BTreeMap<String, String>,
    /// For `unpublish` and `trash`, by item: the date it was planned for. An
    /// item with another plan stays.
    #[serde(default)]
    plans: BTreeMap<String, String>,
}

/// Items somebody is about to publish.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Chosen {
    ids: Vec<String>,
    /// Drafts that an earlier answer had.
    #[serde(default)]
    known: Vec<String>,
}

impl WireBody for Chosen {
    const MAX_BYTES: usize = 16 * 1024;
    fn validate(&self) -> Res<()> {
        match self.ids.len() > MAX_BULK {
            true => Err(Fail::field("ids", "Choose 1 to 200 items.")),
            false => Ok(()),
        }
    }
}

/// The drafts that visitors would miss when these items go live.
async fn drafts(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    _turn: Turn,
    Path(id): Path<String>,
    Wire(body): Wire<Chosen>,
) -> Res<Json<Value>> {
    let collection = require_collection(&state.pool, &id).await?;
    let found = crate::publish::offers(&state, &user, &collection, &body.ids, &body.known).await?;
    Ok(Json(found))
}

impl WireBody for Bulk {
    const MAX_BYTES: usize = 128 * 1024;
    fn validate(&self) -> Res<()> {
        if self.ids.is_empty() || self.ids.len() > MAX_BULK {
            return Err(Fail::field("ids", "Choose 1 to 200 items."));
        }
        if self.with.len() > crate::publish::MAX_WITH {
            return Err(crate::publish::too_many());
        }
        if !self.with.is_empty() && self.action != BulkAction::Publish {
            return Err(parse_fail());
        }
        let keys = || {
            let whole = self.set.keys().chain(&self.unset);
            whole.chain(self.add.keys()).chain(self.remove.keys())
        };
        if (keys().next().is_some()) != (self.action == BulkAction::Set) {
            return Err(parse_fail());
        }
        if let Some(key) = keys().find(|key| key.starts_with('$')) {
            return Err(Fail::field(key.clone(), "There is no such field."));
        }
        let mut seen = BTreeSet::new();
        match keys().find(|key| !seen.insert(*key)) {
            Some(key) => Err(Fail::field(key.clone(), "Say one thing about each field.")),
            None => Ok(()),
        }
    }
}

impl Bulk {
    /// `data` with what `set` asks for.
    fn apply(&self, fields: &[Field], data: &mut Map<String, Value>) -> Res<()> {
        data.extend(self.set.clone());
        data.retain(|key, value| !value.is_null() && !self.unset.contains(key));
        for key in self.add.keys().chain(self.remove.keys()) {
            let field = fields.iter().find(|field| field.key == *key);
            let several = field.is_some_and(|field| match field.field_type {
                FieldType::MultiRef | FieldType::Gallery => true,
                FieldType::Select => field.options.multiple,
                _ => false,
            });
            if !several {
                return Err(Fail::field(
                    key.clone(),
                    "Only a field that holds several values can get more or lose some.",
                ));
            }
        }
        for (key, more) in &self.add {
            let slot = data.entry(key.clone()).or_insert_with(|| json!([]));
            if let Value::Array(values) = slot {
                for value in more {
                    if !values.contains(value) {
                        values.push(value.clone());
                    }
                }
            }
        }
        for (key, gone) in &self.remove {
            if let Some(Value::Array(values)) = data.get_mut(key) {
                values.retain(|value| !gone.contains(value));
            }
        }
        // An empty list is no value.
        data.retain(|key, value| {
            let touched = self.add.contains_key(key) || self.remove.contains_key(key);
            !touched || value.as_array().is_none_or(|values| !values.is_empty())
        });
        Ok(())
    }
}

/// Do one thing to many items. Each stands or falls alone: the answer lists
/// what happened to every one of them. Others get their turn in between.
async fn bulk(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
    Wire(body): Wire<Bulk>,
) -> Res<Json<Value>> {
    user.require(body.action.permission())?;
    let collection = require_collection(&state.pool, &id).await?;
    let ip = ip.to_string();
    let actor = Actor::of(&user, &ip);
    let mut tx = user.begin(&state.pool).await?;
    let fields = match body.action {
        BulkAction::Set => collections::list_fields_on(&mut tx, &collection.id).await?,
        _ => Vec::new(),
    };
    // Every piece is stored on its own, and all of them share one rebuild.
    let owed = owe_if(&state, false);
    // On a slow disk the answer comes before all of it is done. Cut off by the
    // time limit instead, nobody would hear which of them are.
    let started = Instant::now();
    let is_late = |told: usize| told > 0 && started.elapsed() >= state.answer_after;
    let mut more = false;
    let is_seen = !matches!(body.action, BulkAction::Set | BulkAction::Restore);
    let mut results = Vec::with_capacity(body.ids.len());
    let mut done = 0;
    let mut with = Vec::with_capacity(body.with.len());
    let site = &collection.site_id;
    for other in &body.with {
        more = is_late(with.len());
        if more {
            break;
        }
        tx = user.pass(tx, &state.pool).await?;
        let mut step = tx.begin().await.map_err(DbError::from)?;
        match publish_with(&mut step, &state, &user, &bypass, actor, site, other).await {
            Ok(()) => {
                step.commit().await.map_err(DbError::from)?;
                owed.note();
                with.push(json!({ "id": other.id(), "ok": true }));
            }
            Err(fail) => {
                step.rollback().await.map_err(DbError::from)?;
                let (_, error) = fail.body();
                with.push(json!({ "id": other.id(), "ok": false, "error": error }));
            }
        }
    }
    for item in &body.ids {
        more = more || is_late(with.len() + results.len());
        if more {
            break;
        }
        tx = user.pass(tx, &state.pool).await?;
        let mut step = tx.begin().await.map_err(DbError::from)?;
        match one(
            &mut step,
            &state,
            &user,
            &bypass,
            actor,
            &collection,
            &fields,
            item,
            &body,
        )
        .await
        {
            Ok(more) => {
                step.commit().await.map_err(DbError::from)?;
                done += 1;
                if is_seen || more {
                    owed.note();
                }
                results.push(json!({ "id": item, "ok": true }));
            }
            Err(fail) => {
                step.rollback().await.map_err(DbError::from)?;
                let (_, error) = fail.body();
                results.push(json!({ "id": item, "ok": false, "error": error }));
            }
        }
    }
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    owed.pay().await;
    let failed = results.len() - done;
    Ok(Json(
        json!({ "done": done, "failed": failed, "results": results, "with": with, "more": more }),
    ))
}

/// One of them. Returns whether visitors lose something that hung on it.
#[allow(clippy::too_many_arguments)]
async fn one(
    conn: &mut SqliteConnection,
    state: &AppState,
    user: &AuthUser,
    bypass: &Bypass,
    actor: Actor<'_>,
    collection: &Collection,
    fields: &[Field],
    id: &str,
    body: &Bulk,
) -> Res<bool> {
    check_id(id)?;
    let item = items::get_any_in(conn, id)
        .await?
        .filter(|item| item.collection_id == collection.id)
        .ok_or_else(ApiError::not_found)?;
    if !user.0.reach().has_item(id, &collection.id) {
        return Err(ApiError::outside().into());
    }
    let target = Target::item(id);
    match body.action {
        BulkAction::Set => {
            let mut next = item.clone();
            body.apply(fields, &mut next.data)?;
            let patch = item.patch_to(&next);
            if patch.is_empty() {
                return Ok(false);
            }
            let (site, before) = (&collection.site_id, gesso_db::versions::BEFORE_BULK);
            gesso_db::versions::safety_in(conn, site, &target, Some(actor.user), before).await?;
            match live::save_item(conn, actor, &item, patch, Base::default()).await {
                Ok(_) => {}
                Err(SaveError::Db(err)) => return Err(err.into()),
                Err(SaveError::Clash(_)) => return Err(DbError::Conflict.into()),
            }
        }
        BulkAction::Publish => {
            let (_, about) = Facts::draft(conn, &target).await?;
            let shown = Shown {
                user,
                about: &about,
                seen: body.seen.get(id).map(String::as_str),
            };
            let admitted = shown.admit(conn, bypass, "publish").await?;
            go_live(conn, state, actor, &target, admitted).await?;
        }
        BulkAction::Unpublish => {
            let about = Facts::of(conn, &target).await?;
            plan_known(conn, &about, body.plans.get(id).map(String::as_str)).await?;
            if approvals::guards_live(conn, &target).await? {
                bypass.admit(conn, user, id, "item.unpublish").await?;
            }
            take_down(conn, state, actor, &target).await?;
        }
        BulkAction::Trash => {
            let about = Facts::of(conn, &target).await?;
            plan_known(conn, &about, body.plans.get(id).map(String::as_str)).await?;
            if approvals::guards_live(conn, &target).await? {
                bypass.admit(conn, user, id, "item.trash").await?;
            }
            trash::move_to_trash(conn, state, actor, &target, body.detach).await?;
        }
        BulkAction::Restore => trash::take_out(conn, actor, &target).await?,
        BulkAction::Delete => {
            return Ok(trash::delete_for_good(conn, state, actor, &target).await?);
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_named_after_the_original_within_the_length_of_a_slug() {
        assert_eq!(copy_slug("about", 1), "about-copy");
        assert_eq!(copy_slug("about", 12), "about-copy-12");
        let long = "a".repeat(MAX_SLUG_LEN);
        for n in [1, 2, 10_000] {
            let slug = copy_slug(&long, n);
            assert!(slug.len() <= MAX_SLUG_LEN, "{slug}");
            assert!(
                gesso_core::content::validate_slug(&slug, false).is_ok(),
                "{slug}"
            );
        }
    }

    #[test]
    fn a_bare_slug_is_the_older_form() {
        let parse = |body: Value| serde_json::from_value::<PatchItem>(body).unwrap();
        assert!(parse(json!({ "slug": "x" })).whole());
        assert!(parse(json!({ "status": "draft" })).whole());
        assert!(!parse(json!({ "slug": "x", "base": 3 })).whole());
        assert!(!parse(json!({ "set": { "a": 1 } })).whole());
        assert!(parse(json!({ "set": { "a": 1 }, "data": {} }))
            .validate()
            .is_err());
        assert!(parse(json!({ "set": { "$slug": "x" } }))
            .validate()
            .is_err());
    }
}
