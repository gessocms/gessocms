//! Editor CRUD for collections, items and page listings.

use super::live::{self, Actor};
use crate::auth::AuthUser;
use crate::http::wire::{parse_fail, Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use crate::publish;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::changes::{apply_mut, Op, MAX_OPS, MAX_STRING_LEN};
use gesso_core::content::{
    new_id, validate_field_key, validate_id, validate_slug, Collection, Field, FieldType, Item,
    ItemStatus, Site, MAX_NAME_LEN, MAX_SLUG_LEN,
};
use gesso_core::roles::Permission;
use gesso_db::{audit, collections, items, pages, sites, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::str::FromStr;

const BODY_LIMIT: usize = 64 * 1024;
const MAX_DATA_KEYS: usize = 64;
const MAX_FIELD_KEY_LEN: usize = 64;
const MAX_COPY_TRIES: u32 = 10_000;
const COPY_RACE_TRIES: u32 = 20;
const PAGE_DEFAULT: i64 = 50;
const PAGE_MAX: i64 = 200;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/sites", get(list_sites))
        .route("/sites/{site_id}", axum::routing::patch(patch_site))
        .route("/sites/{site_id}/pages", get(list_pages))
        .route("/sites/{site_id}/pages/trashed", get(list_trashed_pages))
        .route(
            "/sites/{site_id}/collections",
            get(list_collections).post(create_collection),
        )
        .route(
            "/collections/{id}",
            get(get_collection)
                .patch(patch_collection)
                .delete(delete_collection),
        )
        .route("/collections/{id}/fields", post(create_field))
        .route(
            "/fields/{id}",
            axum::routing::patch(patch_field).delete(delete_field),
        )
        .route("/collections/{id}/items", get(list_items).post(create_item))
        .route(
            "/items/{id}",
            get(get_item).patch(patch_item).delete(delete_item),
        )
        .route("/items/{id}/duplicate", post(duplicate_item))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
}

fn check_id(id: &str) -> Res<()> {
    validate_id(id).map_err(|_| Fail::from(ApiError::bad_request("invalid id")))
}

fn slug_taken(err: gesso_db::DbError, message: &'static str) -> Fail {
    match err {
        gesso_db::DbError::Conflict => ApiError::conflict(message).into(),
        other => other.into(),
    }
}

fn parse_status(raw: &str) -> Res<ItemStatus> {
    ItemStatus::from_str(raw).map_err(|_| Fail::field("status", "invalid status"))
}

fn check_data(data: &Map<String, Value>) -> Res<()> {
    if data.len() > MAX_DATA_KEYS {
        return Err(ApiError::unprocessable("too many fields").into());
    }
    for (key, value) in data {
        if key.len() > MAX_FIELD_KEY_LEN {
            return Err(Fail::field(key.clone(), "invalid key"));
        }
        match value {
            Value::String(s) if s.len() > MAX_STRING_LEN => {
                return Err(Fail::field(key.clone(), "too long"));
            }
            Value::Object(_) | Value::Array(_) => {
                return Err(Fail::field(key.clone(), "invalid value"));
            }
            _ => {}
        }
    }
    Ok(())
}

fn slugify(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if matches!(c, ' ' | '-' | '_') && !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= MAX_SLUG_LEN {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    out
}

fn field_keyify(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() {
            out.push(c);
        } else if c.is_ascii_digit() {
            if !out.is_empty() {
                out.push(c);
            }
        } else if matches!(c, ' ' | '-' | '_') && !out.is_empty() && !out.ends_with('_') {
            out.push('_');
        }
        if out.len() >= MAX_FIELD_KEY_LEN {
            break;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}

fn copy_slug(base: &str, n: u32) -> String {
    let suffix = if n <= 1 {
        "-copy".to_string()
    } else {
        format!("-copy-{n}")
    };
    // Always trim for the longest suffix (`-copy-10000`) so every copy shares a
    // prefix and sorts inside `copy_slug_range`. Trimming by the current suffix
    // lets later copies sort before the range start on a max-length slug.
    let max = MAX_SLUG_LEN.saturating_sub("-copy-10000".len());
    let prefix: String = base.chars().take(max).collect();
    format!("{prefix}{suffix}")
}

/// Inclusive start and exclusive end for copy slugs: `{base}-copy` .. `{base}-copz`.
fn copy_slug_range(base: &str) -> (String, String) {
    let start = copy_slug(base, 1);
    let end = match start.strip_suffix("copy") {
        Some(prefix) => format!("{prefix}copz"),
        None => format!("{start}z"),
    };
    (start, end)
}

fn first_free_copy_n(base: &str, taken: &[String]) -> Option<u32> {
    let occupied: HashSet<&str> = taken.iter().map(String::as_str).collect();
    (1..=MAX_COPY_TRIES).find(|&n| {
        let slug = copy_slug(base, n);
        !occupied.contains(slug.as_str()) && validate_slug(&slug, false).is_ok()
    })
}

fn page_limit(raw: Option<i64>) -> i64 {
    match raw {
        Some(n) if n > 0 => n.min(PAGE_MAX),
        _ => PAGE_DEFAULT,
    }
}

fn next_after(last: Option<&str>, got: usize, limit: i64) -> Option<String> {
    if got as i64 >= limit {
        last.map(str::to_owned)
    } else {
        None
    }
}

async fn require_site(pool: &sqlx::SqlitePool, site_id: &str) -> Res<()> {
    check_id(site_id)?;
    match sites::get(pool, site_id).await? {
        Some(_) => Ok(()),
        None => Err(ApiError::not_found().into()),
    }
}

async fn require_collection(pool: &sqlx::SqlitePool, id: &str) -> Res<Collection> {
    check_id(id)?;
    collections::get(pool, id)
        .await?
        .ok_or_else(|| ApiError::not_found().into())
}

async fn require_field(pool: &sqlx::SqlitePool, id: &str) -> Res<Field> {
    check_id(id)?;
    collections::get_field(pool, id)
        .await?
        .ok_or_else(|| ApiError::not_found().into())
}

fn field_out(field: &Field) -> FieldOut {
    FieldOut {
        id: field.id.clone(),
        name: field.name.clone(),
        key: field.key.clone(),
        ty: field.field_type.as_str(),
        required: field.required,
        position: field.position,
    }
}

fn collection_out(collection: Collection, fields: &[Field]) -> CollectionOut {
    CollectionOut {
        id: collection.id,
        site_id: collection.site_id,
        name: collection.name,
        slug: collection.slug,
        fields: fields.iter().map(field_out).collect(),
    }
}

#[derive(Serialize)]
struct SiteOut {
    id: String,
    name: String,
    domain: String,
    created_at: i64,
    /// What the owner entered.
    #[serde(rename = "publicUrl")]
    public_url: Option<String>,
    /// The address in use: the setting, the server default, or a real domain.
    #[serde(rename = "effectiveUrl")]
    effective_url: Option<String>,
    lang: String,
}

impl SiteOut {
    fn new(state: &AppState, site: Site) -> Self {
        let effective = publish::public_url(&site, None, state.config.site_url.as_deref());
        Self {
            public_url: publish::configured(&site),
            effective_url: Some(effective).filter(|url| !url.is_empty()),
            lang: publish::language(&site),
            id: site.id,
            name: site.name,
            domain: site.domain,
            created_at: site.created_at,
        }
    }
}

#[derive(Serialize)]
struct FieldOut {
    id: String,
    name: String,
    key: String,
    #[serde(rename = "type")]
    ty: &'static str,
    required: bool,
    position: i64,
}

#[derive(Serialize)]
struct CollectionOut {
    id: String,
    site_id: String,
    name: String,
    slug: String,
    fields: Vec<FieldOut>,
}

#[derive(Serialize)]
struct SitesBody {
    sites: Vec<SiteOut>,
}

#[derive(Serialize)]
struct PagesBody {
    pages: Vec<gesso_core::content::PageSummary>,
    next_after: Option<String>,
}

#[derive(Serialize)]
struct CollectionsBody {
    collections: Vec<CollectionOut>,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateCollection {
    kit: Option<String>,
    name: String,
    slug: Option<String>,
}

impl WireBody for CreateCollection {
    const MAX_BYTES: usize = 4 * 1024;
    fn validate(&self) -> Res<()> {
        check_collection_name(&self.name)?;
        if let Some(slug) = &self.slug {
            validate_slug(slug, false).map_err(|_| Fail::field("slug", "invalid slug"))?;
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchCollection {
    name: Option<String>,
    slug: Option<String>,
}

impl WireBody for PatchCollection {
    const MAX_BYTES: usize = 4 * 1024;
    fn validate(&self) -> Res<()> {
        if self.slug.is_some() {
            return Err(Fail::field("slug", "cannot be changed"));
        }
        if self.name.is_none() {
            return Err(parse_fail());
        }
        if let Some(name) = &self.name {
            check_collection_name(name)?;
        }
        Ok(())
    }
}

fn check_collection_name(name: &str) -> Res<()> {
    if name.trim().is_empty() {
        return Err(Fail::field("name", "required"));
    }
    if name.len() > MAX_NAME_LEN {
        return Err(Fail::field("name", "too long"));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateField {
    name: String,
    key: Option<String>,
    #[serde(rename = "type")]
    ty: Option<String>,
    required: Option<bool>,
    position: Option<i64>,
}

impl WireBody for CreateField {
    const MAX_BYTES: usize = 4 * 1024;
    fn validate(&self) -> Res<()> {
        if self.name.trim().is_empty() {
            return Err(Fail::field("name", "required"));
        }
        if self.name.len() > MAX_NAME_LEN {
            return Err(Fail::field("name", "too long"));
        }
        if let Some(key) = &self.key {
            validate_field_key(key).map_err(|_| Fail::field("key", "invalid key"))?;
        }
        if let Some(ty) = &self.ty {
            FieldType::from_str(ty).map_err(|_| Fail::field("type", "invalid type"))?;
        }
        if self.position.is_some_and(|p| p < 0) {
            return Err(Fail::field("position", "invalid position"));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchField {
    name: Option<String>,
    key: Option<String>,
    #[serde(rename = "type")]
    ty: Option<String>,
    required: Option<bool>,
    position: Option<i64>,
}

impl WireBody for PatchField {
    const MAX_BYTES: usize = 4 * 1024;
    fn validate(&self) -> Res<()> {
        if self.name.is_none()
            && self.key.is_none()
            && self.ty.is_none()
            && self.required.is_none()
            && self.position.is_none()
        {
            return Err(parse_fail());
        }
        if let Some(name) = &self.name {
            if name.trim().is_empty() {
                return Err(Fail::field("name", "required"));
            }
            if name.len() > MAX_NAME_LEN {
                return Err(Fail::field("name", "too long"));
            }
        }
        if let Some(key) = &self.key {
            validate_field_key(key).map_err(|_| Fail::field("key", "invalid key"))?;
        }
        if let Some(ty) = &self.ty {
            FieldType::from_str(ty).map_err(|_| Fail::field("type", "invalid type"))?;
        }
        if self.position.is_some_and(|p| p < 0) {
            return Err(Fail::field("position", "invalid position"));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CreateItem {
    slug: String,
    status: Option<String>,
    #[serde(default)]
    data: Map<String, Value>,
}

impl CreateItem {
    pub(crate) fn into_item(self, collection_id: String) -> Res<Item> {
        let status = match self.status.as_deref() {
            Some(status) => parse_status(status)?,
            None => ItemStatus::Draft,
        };
        Ok(Item {
            id: new_id(),
            collection_id,
            slug: self.slug,
            data: self.data,
            status,
            updated_at: 0,
        })
    }
}

impl WireBody for CreateItem {
    const MAX_BYTES: usize = BODY_LIMIT;
    fn validate(&self) -> Res<()> {
        validate_slug(&self.slug, false).map_err(|_| Fail::field("slug", "invalid slug"))?;
        if let Some(status) = &self.status {
            parse_status(status)?;
        }
        check_data(&self.data)
    }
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PatchItem {
    slug: Option<String>,
    status: Option<String>,
    data: Option<Map<String, Value>>,
    patch: Option<Vec<Op>>,
}

impl PatchItem {
    pub(crate) fn apply(self, item: &mut Item) -> Res<()> {
        if self.slug.is_none()
            && self.status.is_none()
            && self.data.is_none()
            && self.patch.as_ref().is_none_or(|p| p.is_empty())
        {
            return Err(parse_fail());
        }
        if let Some(slug) = self.slug {
            item.slug = slug;
        }
        if let Some(status) = self.status.as_deref() {
            item.status = parse_status(status)?;
        }
        if let Some(data) = self.data {
            item.data = data;
        }
        if let Some(patch) = self.patch {
            apply_item_patch(item, &patch)?;
        }
        Ok(())
    }
}

impl WireBody for PatchItem {
    const MAX_BYTES: usize = BODY_LIMIT;
    fn validate(&self) -> Res<()> {
        if self.data.is_some() && self.patch.is_some() {
            return Err(parse_fail());
        }
        if let Some(slug) = &self.slug {
            validate_slug(slug, false).map_err(|_| Fail::field("slug", "invalid slug"))?;
        }
        if let Some(status) = &self.status {
            parse_status(status)?;
        }
        if let Some(data) = &self.data {
            check_data(data)?;
        }
        if let Some(patch) = &self.patch {
            if patch.len() > MAX_OPS {
                return Err(ApiError::unprocessable("invalid patch").into());
            }
        }
        Ok(())
    }
}

fn item_node(item: &Item) -> gesso_core::changes::Node {
    gesso_core::changes::Node {
        id: item.id.clone(),
        kind: "item".into(),
        props: item
            .data
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        style: std::collections::BTreeMap::new(),
        content: None,
        binding: None,
        children: vec![],
    }
}

fn apply_item_patch(item: &mut Item, patch: &[Op]) -> Res<()> {
    let mut node = item_node(item);
    apply_mut(&mut node, patch).map_err(|_| ApiError::unprocessable("invalid patch"))?;
    if node.id != item.id
        || node.kind != "item"
        || !node.children.is_empty()
        || !node.style.is_empty()
    {
        return Err(ApiError::unprocessable("invalid patch").into());
    }
    item.data = node.props.into_iter().collect();
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchSite {
    name: Option<String>,
    /// Empty removes the setting.
    #[serde(rename = "publicUrl")]
    public_url: Option<String>,
    lang: Option<String>,
}

impl WireBody for PatchSite {
    const MAX_BYTES: usize = 1024;
    fn validate(&self) -> Res<()> {
        if self.name.is_none() && self.public_url.is_none() && self.lang.is_none() {
            return Err(parse_fail());
        }
        if self.name.as_ref().is_some_and(|name| {
            name.trim().is_empty()
                || name.len() > MAX_NAME_LEN
                || name.chars().any(char::is_control)
        }) {
            return Err(Fail::field("name", "invalid site name"));
        }
        if let Some(url) = self.public_url.as_deref().filter(|u| !u.trim().is_empty()) {
            publish::parse_public_url(url).map_err(|e| Fail::field("publicUrl", e))?;
        }
        if self
            .lang
            .as_deref()
            .is_some_and(|l| publish::parse_language(l).is_none())
        {
            return Err(Fail::field(
                "lang",
                "Enter a language code such as en or pt-BR.",
            ));
        }
        Ok(())
    }
}

async fn patch_site(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
    Wire(body): Wire<PatchSite>,
) -> Res<Json<SiteOut>> {
    user.require(Permission::ManageSettings)?;
    check_id(&id)?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let before = sites::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut site = before.clone();
    if let Some(name) = body.name {
        site.name = name.trim().to_owned();
    }
    if let Some(raw) = body.public_url {
        match publish::parse_public_url(&raw) {
            Ok(url) => site.settings.insert(publish::URL_KEY.into(), url.into()),
            Err(_) => site.settings.remove(publish::URL_KEY),
        };
    }
    if let Some(lang) = body.lang.as_deref().and_then(publish::parse_language) {
        site.settings.insert(publish::LANG_KEY.into(), lang.into());
    }
    let address = |site: &Site| publish::configured(site).unwrap_or_default();
    let changes = [
        (
            "site.rename",
            audit::changes(&[("name", &before.name, &site.name)]),
        ),
        (
            "site.settings",
            audit::changes(&[
                (
                    "language",
                    &publish::language(&before),
                    &publish::language(&site),
                ),
                ("public address", &address(&before), &address(&site)),
            ]),
        ),
    ];
    if changes.iter().all(|(_, detail)| detail.is_empty()) {
        return Ok(Json(SiteOut::new(&state, before)));
    }
    bypass
        .live(&mut tx, &user, &id, &id, "site.settings")
        .await?;
    sites::save_in(&mut tx, &site).await?;
    let (actor, ip) = (Some(user.0.user_id.as_str()), ip.to_string());
    for (event, detail) in &changes {
        if !detail.is_empty() {
            let detail = Some(detail.as_str());
            audit::record(&mut *tx, event, actor, Some(&id), Some(&ip), detail).await?;
        }
    }
    tx.commit().await.map_err(DbError::from)?;
    // The name, address and language are part of every page.
    publish::export_and_deploy(&state).await;
    Ok(Json(SiteOut::new(&state, site)))
}

/// Record a change that is already committed.
async fn record(
    state: &AppState,
    event: &str,
    user: &AuthUser,
    ip: std::net::IpAddr,
    subject: &str,
    detail: &str,
) {
    let ip = ip.to_string();
    let detail = (!detail.is_empty()).then_some(detail);
    let actor = Some(user.0.user_id.as_str());
    if let Err(error) =
        audit::record(&state.pool, event, actor, Some(subject), Some(&ip), detail).await
    {
        tracing::error!(%error, "audit write failed");
    }
}

async fn list_sites(State(state): State<AppState>) -> Res<Json<SitesBody>> {
    let sites = sites::list(&state.pool)
        .await?
        .into_iter()
        .map(|s| SiteOut::new(&state, s))
        .collect();
    Ok(Json(SitesBody { sites }))
}

async fn list_pages(
    State(state): State<AppState>,
    Path(site_id): Path<String>,
    Query(q): Query<ListQuery>,
) -> Res<Json<PagesBody>> {
    require_site(&state.pool, &site_id).await?;
    if let Some(after) = &q.after {
        validate_slug(after, true).map_err(|_| Fail::from(ApiError::bad_request("invalid id")))?;
    }
    let limit = page_limit(q.limit);
    let pages = pages::list_summaries(&state.pool, &site_id, q.after.as_deref(), limit).await?;
    let next_after = next_after(pages.last().map(|p| p.slug.as_str()), pages.len(), limit);
    Ok(Json(PagesBody { pages, next_after }))
}

async fn list_trashed_pages(
    State(state): State<AppState>,
    Path(site_id): Path<String>,
) -> Res<Json<PagesBody>> {
    require_site(&state.pool, &site_id).await?;
    let pages = pages::list_trashed(&state.pool, &site_id).await?;
    Ok(Json(PagesBody {
        pages,
        next_after: None,
    }))
}

async fn list_collections(
    State(state): State<AppState>,
    Path(site_id): Path<String>,
) -> Res<Json<CollectionsBody>> {
    require_site(&state.pool, &site_id).await?;
    let listed = collections::list(&state.pool, &site_id).await?;
    let fields = collections::list_fields_for_site(&state.pool, &site_id).await?;
    let mut by_id: HashMap<String, Vec<Field>> = HashMap::new();
    for field in fields {
        by_id
            .entry(field.collection_id.clone())
            .or_default()
            .push(field);
    }
    let collections = listed
        .into_iter()
        .map(|c| {
            let fields = by_id.remove(&c.id).unwrap_or_default();
            collection_out(c, &fields)
        })
        .collect();
    Ok(Json(CollectionsBody { collections }))
}

async fn create_collection(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site_id): Path<String>,
    Wire(body): Wire<CreateCollection>,
) -> Res<(StatusCode, Json<CollectionOut>)> {
    user.require(Permission::ManageSchema)?;
    require_site(&state.pool, &site_id).await?;
    let slug = match body.slug {
        Some(s) => s,
        None => {
            let s = slugify(&body.name);
            if s.is_empty() {
                return Err(Fail::field("slug", "invalid slug"));
            }
            s
        }
    };
    let id = new_id();
    let title = Field {
        id: new_id(),
        collection_id: id.clone(),
        name: "Title".into(),
        key: "title".into(),
        field_type: FieldType::Text,
        required: true,
        position: 0,
    };
    let extras: &[(&str, FieldType)] = match body.kit.as_deref() {
        None => &[],
        Some("journal") => &[
            ("Author", FieldType::Text),
            ("Excerpt", FieldType::Text),
            ("Body", FieldType::Text),
        ],
        Some("portfolio") => &[
            ("Client", FieldType::Text),
            ("Year", FieldType::Number),
            ("Description", FieldType::Text),
            ("Website", FieldType::Text),
        ],
        Some("directory") => &[
            ("Role", FieldType::Text),
            ("Location", FieldType::Text),
            ("Biography", FieldType::Text),
        ],
        _ => return Err(Fail::field("kit", "unknown collection kit")),
    };
    let mut fields = vec![title];
    for (name, ty) in extras {
        fields.push(Field {
            id: new_id(),
            collection_id: id.clone(),
            name: (*name).into(),
            key: name.to_ascii_lowercase(),
            field_type: *ty,
            required: false,
            position: fields.len() as i64,
        });
    }
    let collection = Collection {
        id,
        site_id,
        name: body.name,
        slug,
    };
    collections::create_with_fields(&state.pool, &collection, &fields)
        .await
        .map_err(|err| slug_taken(err, "A collection with this slug already exists."))?;
    record(&state, "collection.create", &user, ip, &collection.id, "").await;
    Ok((
        StatusCode::CREATED,
        Json(collection_out(collection, &fields)),
    ))
}

async fn get_collection(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Res<Json<CollectionOut>> {
    let collection = require_collection(&state.pool, &id).await?;
    let fields = collections::list_fields(&state.pool, &id).await?;
    Ok(Json(collection_out(collection, &fields)))
}

async fn patch_collection(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(body): Wire<PatchCollection>,
) -> Res<Json<CollectionOut>> {
    user.require(Permission::ManageSchema)?;
    let collection = require_collection(&state.pool, &id).await?;
    let previous = collection.name.clone();
    let saved = match body.name {
        Some(name) => collections::rename(&state.pool, &id, name.trim()).await?,
        None => collection,
    };
    let detail = audit::changes(&[("name", &previous, &saved.name)]);
    if !detail.is_empty() {
        record(&state, "collection.update", &user, ip, &saved.id, &detail).await;
    }
    let fields = collections::list_fields(&state.pool, &saved.id).await?;
    Ok(Json(collection_out(saved, &fields)))
}

async fn delete_collection(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    user.require(Permission::ManageSchema)?;
    let ip = ip.to_string();
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let collection = collections::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    live::check_unused(&mut tx, &collection).await?;
    if live::has_live_items(&mut tx, &id).await? {
        bypass
            .live(
                &mut tx,
                &user,
                &collection.site_id,
                &id,
                "collection.delete",
            )
            .await?;
    }
    live::delete_collection(&mut tx, Actor::of(&user, &ip), &id).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn create_field(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(body): Wire<CreateField>,
) -> Res<(StatusCode, Json<FieldOut>)> {
    user.require(Permission::ManageSchema)?;
    require_collection(&state.pool, &id).await?;
    let listed = collections::list_fields(&state.pool, &id).await?;
    let key = match body.key {
        Some(k) => k,
        None => {
            let k = field_keyify(&body.name);
            if k.is_empty() {
                return Err(Fail::field("key", "invalid key"));
            }
            k
        }
    };
    let field_type = match body.ty.as_deref() {
        None => FieldType::Text,
        Some(s) => FieldType::from_str(s).map_err(|_| Fail::field("type", "invalid type"))?,
    };
    let position = body.position.unwrap_or_else(|| {
        listed
            .last()
            .map(|f| f.position.saturating_add(1))
            .unwrap_or(0)
    });
    let field = collections::create_field(
        &state.pool,
        Field {
            id: new_id(),
            collection_id: id,
            name: body.name,
            key,
            field_type,
            required: body.required.unwrap_or(false),
            position,
        },
    )
    .await?;
    let collection = field.collection_id.as_str();
    record(&state, "field.create", &user, ip, collection, &field.key).await;
    Ok((StatusCode::CREATED, Json(field_out(&field))))
}

async fn patch_field(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(body): Wire<PatchField>,
) -> Res<Json<FieldOut>> {
    user.require(Permission::ManageSchema)?;
    check_id(&id)?;
    let mut before = None;
    let saved = collections::modify_field(&state.pool, &id, |field| -> Res<()> {
        before = Some(field.clone());
        if field.key == "title" && body.required == Some(false) {
            return Err(ApiError::bad_request("the title field must stay required").into());
        }
        if let Some(name) = body.name {
            field.name = name;
        }
        if let Some(key) = body.key {
            field.key = key;
        }
        if let Some(ty) = body.ty {
            field.field_type =
                FieldType::from_str(&ty).map_err(|_| Fail::field("type", "invalid type"))?;
        }
        if let Some(required) = body.required {
            field.required = required;
        }
        if let Some(position) = body.position {
            field.position = position;
        }
        Ok(())
    })
    .await??;
    let before = before.as_ref().unwrap_or(&saved);
    let required = |field: &Field| if field.required { "yes" } else { "no" };
    let detail = audit::changes(&[
        ("name", &before.name, &saved.name),
        ("key", &before.key, &saved.key),
        (
            "type",
            before.field_type.as_str(),
            saved.field_type.as_str(),
        ),
        ("required", required(before), required(&saved)),
        (
            "position",
            &before.position.to_string(),
            &saved.position.to_string(),
        ),
    ]);
    if !detail.is_empty() {
        let detail = format!("{}: {detail}", before.name);
        let collection = saved.collection_id.as_str();
        record(&state, "field.update", &user, ip, collection, &detail).await;
    }
    Ok(Json(field_out(&saved)))
}

async fn delete_field(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    user.require(Permission::ManageSchema)?;
    let field = require_field(&state.pool, &id).await?;
    let collection = require_collection(&state.pool, &field.collection_id).await?;
    let ip = ip.to_string();
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let live = live::has_live_items(&mut tx, &collection.id).await?;
    if live {
        let (site, subject) = (&collection.site_id, &collection.id);
        bypass
            .live(&mut tx, &user, site, subject, "field.delete")
            .await?;
    }
    live::delete_field(&mut tx, Actor::of(&user, &ip), &id).await?;
    tx.commit().await.map_err(DbError::from)?;
    if live {
        crate::publish::export_and_deploy(&state).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn list_items(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<ListQuery>,
) -> Res<Json<ItemsBody>> {
    require_collection(&state.pool, &id).await?;
    let status = match q.status.as_deref() {
        Some(s) => Some(parse_status(s)?),
        None => None,
    };
    if let Some(after) = &q.after {
        validate_slug(after, false).map_err(|_| Fail::from(ApiError::bad_request("invalid id")))?;
    }
    let limit = page_limit(q.limit);
    let items = items::list(&state.pool, &id, status, q.after.as_deref(), limit).await?;
    let next_after = next_after(items.last().map(|i| i.slug.as_str()), items.len(), limit);
    Ok(Json(ItemsBody { items, next_after }))
}

async fn create_item(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
    Wire(body): Wire<CreateItem>,
) -> Res<(StatusCode, Json<Item>)> {
    let collection = require_collection(&state.pool, &id).await?;
    let item = body.into_item(id)?;
    let ip = ip.to_string();
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    if item.status == ItemStatus::Published {
        let (site, subject) = (&collection.site_id, &item.id);
        bypass
            .live(&mut tx, &user, site, subject, "item.create")
            .await?;
    }
    let item = live::create_item(&mut tx, Actor::of(&user, &ip), item)
        .await
        .map_err(|err| slug_taken(err, "An item with this slug already exists."))?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    if item.status == ItemStatus::Published {
        crate::publish::export_and_deploy(&state).await;
    }
    Ok((StatusCode::CREATED, Json(item)))
}

async fn get_item(State(state): State<AppState>, Path(id): Path<String>) -> Res<Json<Item>> {
    check_id(&id)?;
    items::get(&state.pool, &id)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::not_found().into())
}

async fn site_of(conn: &mut sqlx::SqliteConnection, item: &Item) -> Res<String> {
    collections::get_in(conn, &item.collection_id)
        .await?
        .map(|collection| collection.site_id)
        .ok_or_else(|| ApiError::not_found().into())
}

async fn patch_item(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
    Wire(body): Wire<PatchItem>,
) -> Res<Json<Item>> {
    check_id(&id)?;
    let ip = ip.to_string();
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let mut item = items::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let was_live = item.status == ItemStatus::Published;
    body.apply(&mut item)?;
    // An item has no separate draft: an edit to a published one is live at once.
    let live = was_live || item.status == ItemStatus::Published;
    if live {
        let site = site_of(&mut tx, &item).await?;
        bypass
            .live(&mut tx, &user, &site, &id, "item.update")
            .await?;
    }
    let item = live::update_item(&mut tx, Actor::of(&user, &ip), item)
        .await
        .map_err(|err| slug_taken(err, "An item with this slug already exists."))?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    if live {
        crate::publish::export_and_deploy(&state).await;
    }
    Ok(Json(item))
}

async fn delete_item(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    user.require(Permission::Delete)?;
    check_id(&id)?;
    let ip = ip.to_string();
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let item = items::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let live = item.status == ItemStatus::Published;
    if live {
        let site = site_of(&mut tx, &item).await?;
        bypass
            .live(&mut tx, &user, &site, &id, "item.delete")
            .await?;
    }
    live::delete_item(&mut tx, Actor::of(&user, &ip), &item).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    if live {
        crate::publish::export_and_deploy(&state).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn duplicate_item(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(_): Wire<Empty>,
) -> Res<(StatusCode, Json<Item>)> {
    check_id(&id)?;
    let src = items::get(&state.pool, &id)
        .await?
        .ok_or(ApiError::not_found())?;
    let (lo, hi) = copy_slug_range(&src.slug);
    let mut taken = items::list_slugs_in_range(
        &state.pool,
        &src.collection_id,
        &lo,
        &hi,
        i64::from(MAX_COPY_TRIES),
    )
    .await?;
    for _ in 0..COPY_RACE_TRIES {
        let Some(n) = first_free_copy_n(&src.slug, &taken) else {
            break;
        };
        let slug = copy_slug(&src.slug, n);
        let copy = Item {
            id: new_id(),
            collection_id: src.collection_id.clone(),
            slug: slug.clone(),
            data: src.data.clone(),
            status: ItemStatus::Draft,
            updated_at: 0,
        };
        let ip = ip.to_string();
        let mut tx = gesso_db::begin_immediate(&state.pool).await?;
        match live::create_item(&mut tx, Actor::of(&user, &ip), copy).await {
            Ok(item) => {
                tx.commit().await.map_err(DbError::from)?;
                crate::webhooks::wake(&state);
                return Ok((StatusCode::CREATED, Json(item)));
            }
            Err(gesso_db::DbError::Conflict) => {
                taken.push(slug);
                continue;
            }
            Err(err) => return Err(err.into()),
        }
    }
    Err(ApiError::conflict("conflict").into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_config;
    use crate::http::app;
    use axum::body::Body;
    use axum::http::{header, Method, Request};
    use gesso_core::content::{new_id, Node, Page, Site};
    use gesso_core::roles::Role;
    use gesso_db::users::role_str;
    use serde_json::{json, Value};
    use sha2::{Digest, Sha256};
    use sqlx::SqlitePool;
    use tower::ServiceExt;

    struct Env {
        app: axum::Router,
        pool: SqlitePool,
        site_id: String,
        collection_id: String,
        csrf: String,
        csrf_cookie: String,
    }

    struct Reply {
        status: StatusCode,
        body: Value,
    }

    fn hash_token(token: &str) -> [u8; 32] {
        Sha256::digest(token.as_bytes()).into()
    }

    fn session_token() -> String {
        let mut raw = [0u8; 32];
        getrandom::fill(&mut raw).unwrap();
        base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, raw)
    }

    async fn insert_user(pool: &SqlitePool, role: Role) -> String {
        let id = new_id();
        let name = format!("{}-{id}", role_str(role));
        let role = role_str(role);
        sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES (?, ?, ?, 1)")
            .bind(&id)
            .bind(&name)
            .bind(role)
            .execute(pool)
            .await
            .unwrap();
        id
    }

    async fn session_cookie(pool: &SqlitePool, user_id: &str) -> String {
        let token = session_token();
        let hash = hash_token(&token);
        let now = gesso_db::now_ms();
        gesso_db::sessions::create(pool, &hash, user_id, now, now + 60_000)
            .await
            .unwrap();
        format!("__Host-gesso_session={token}")
    }

    fn tree() -> Node {
        Node {
            id: new_id(),
            kind: "root".into(),
            style: Map::new(),
            text: None,
            binding: None,
            children: vec![],
        }
    }

    async fn seed_site(pool: &SqlitePool) -> (String, String) {
        let site = sites::create(
            pool,
            Site {
                id: new_id(),
                name: "Acme".into(),
                domain: "acme.test".into(),
                settings: Map::new(),
                created_at: 0,
            },
        )
        .await
        .unwrap();
        pages::create(
            pool,
            Page {
                id: new_id(),
                site_id: site.id.clone(),
                slug: String::new(),
                title: "Home".into(),
                tree: tree(),
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        let collection = collections::create(
            pool,
            Collection {
                id: new_id(),
                site_id: site.id.clone(),
                name: "Posts".into(),
                slug: "posts".into(),
            },
        )
        .await
        .unwrap();
        collections::create_field(
            pool,
            Field {
                id: new_id(),
                collection_id: collection.id.clone(),
                name: "Title".into(),
                key: "title".into(),
                field_type: FieldType::Text,
                required: true,
                position: 0,
            },
        )
        .await
        .unwrap();
        (site.id, collection.id)
    }

    async fn csrf_from(app: &axum::Router) -> (String, String) {
        let res = app
            .clone()
            .oneshot(Request::get("/editor/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        let header = res
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|v| v.starts_with("gesso_csrf="))
            .unwrap();
        let pair = header.split(';').next().unwrap();
        let token = pair.strip_prefix("gesso_csrf=").unwrap().to_owned();
        (token, pair.to_owned())
    }

    async fn env() -> Env {
        let pool = crate::http::test_pool().await;
        let (site_id, collection_id) = seed_site(&pool).await;
        let app = app(&test_config(), pool.clone());
        let (csrf, csrf_cookie) = csrf_from(&app).await;
        Env {
            app,
            pool,
            site_id,
            collection_id,
            csrf,
            csrf_cookie,
        }
    }

    impl Env {
        async fn authed(&self, role: Role) -> Client {
            let user = insert_user(&self.pool, role).await;
            let session = session_cookie(&self.pool, &user).await;
            Client {
                app: self.app.clone(),
                cookie: format!("{}; {session}", self.csrf_cookie),
                csrf: self.csrf.clone(),
            }
        }
    }

    struct Client {
        app: axum::Router,
        cookie: String,
        csrf: String,
    }

    impl Client {
        async fn call(&self, method: Method, uri: &str, body: Option<Value>) -> Reply {
            self.call_ct(method, uri, body, Some("application/json"))
                .await
        }

        async fn call_ct(
            &self,
            method: Method,
            uri: &str,
            body: Option<Value>,
            content_type: Option<&str>,
        ) -> Reply {
            let mut req = Request::builder()
                .method(method)
                .uri(uri)
                .header(header::HOST, "localhost:4848")
                .header(header::ORIGIN, "http://localhost:4848")
                .header(header::COOKIE, &self.cookie)
                .header("x-csrf-token", &self.csrf);
            let body = match body {
                Some(b) => {
                    if let Some(ct) = content_type {
                        req = req.header(header::CONTENT_TYPE, ct);
                    }
                    Body::from(b.to_string())
                }
                None => Body::empty(),
            };
            let res = self
                .app
                .clone()
                .oneshot(req.body(body).unwrap())
                .await
                .unwrap();
            let status = res.status();
            let bytes = axum::body::to_bytes(res.into_body(), 1 << 20)
                .await
                .unwrap();
            let body = if bytes.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(&bytes).unwrap_or(Value::Null)
            };
            Reply { status, body }
        }

        async fn get(&self, uri: &str) -> Reply {
            self.call(Method::GET, uri, None).await
        }

        async fn post(&self, uri: &str, body: Value) -> Reply {
            self.call(Method::POST, uri, Some(body)).await
        }

        async fn patch(&self, uri: &str, body: Value) -> Reply {
            self.call(Method::PATCH, uri, Some(body)).await
        }

        async fn delete(&self, uri: &str) -> Reply {
            self.call(Method::DELETE, uri, None).await
        }
    }

    #[tokio::test]
    async fn link_targets_use_current_draft_but_other_live_snapshots() {
        let env = env().await;
        let editor = env.authed(Role::Editor).await;
        let home: String = sqlx::query_scalar("SELECT id FROM pages WHERE site_id=? AND slug=''")
            .bind(&env.site_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
        let other = pages::create(
            &env.pool,
            Page {
                id: new_id(),
                site_id: env.site_id.clone(),
                slug: "live".into(),
                title: "Other".into(),
                tree: tree(),
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        sqlx::query("UPDATE pages SET seo_json=json_object('gesso_redirects',json_array('former')) WHERE id=?")
            .bind(&other.id).execute(&env.pool).await.unwrap();
        gesso_db::published::publish_page(&env.pool, &other.id)
            .await
            .unwrap();
        sqlx::query("UPDATE pages SET slug='new',seo_json='{}' WHERE id=?")
            .bind(&other.id)
            .execute(&env.pool)
            .await
            .unwrap();
        sqlx::query("UPDATE pages SET seo_json=json_object('gesso_redirects',json_array('welcome')) WHERE id=?")
            .bind(&home).execute(&env.pool).await.unwrap();
        let result = editor
            .get(&format!("/api/editor/pages/{home}/link-targets"))
            .await;
        assert_eq!(
            result.body,
            json!({"current":"","published":["live"],"drafts":["new"],"redirects":["former","welcome"],"missingImages":0})
        );
        let result = editor
            .get(&format!("/api/editor/pages/{}/link-targets", other.id))
            .await;
        assert_eq!(
            result.body,
            json!({"current":"new","published":[],"drafts":[""],"redirects":[],"missingImages":0})
        );

        let both = editor
            .get(&format!("/api/editor/pages/{}/comparison", other.id))
            .await
            .body;
        let slugs = [&both["live"]["slug"], &both["draft"]["slug"]];
        assert_eq!(slugs, ["live", "new"]);
        let redirects = |side: &str| both[side]["metadata"]["redirects"].clone();
        assert_eq!(redirects("live"), json!(["former"]));
        assert_eq!(redirects("draft"), json!([]));
        assert_eq!(both["live"]["root"], both["draft"]["root"]);
        assert_eq!(both["live"]["root"]["id"], other.id.as_str());
        let approval = editor
            .get(&format!("/api/editor/pages/{}/approval", other.id))
            .await
            .body;
        assert_eq!(both["revision"], approval["revision"]);
        let draft = editor
            .get(&format!("/api/editor/pages/{home}/comparison"))
            .await;
        assert_eq!(draft.status, StatusCode::OK);
        assert_eq!(draft.body["live"], Value::Null);
        let nothing = editor.get("/api/editor/pages/nope/comparison").await;
        assert_eq!(nothing.status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn seo_preserves_import_data_and_rejects_stale_or_unsafe_edits() {
        let env = env().await;
        let editor = env.authed(Role::Editor).await;
        let viewer = env.authed(Role::Viewer).await;
        let id: String = sqlx::query_scalar("SELECT id FROM pages WHERE site_id=? AND slug=''")
            .bind(&env.site_id)
            .fetch_one(&env.pool)
            .await
            .unwrap();
        sqlx::query(
            "UPDATE pages SET seo_json=json_object('import',json_object('preserve',1)) WHERE id=?",
        )
        .bind(&id)
        .execute(&env.pool)
        .await
        .unwrap();
        let path = format!("/api/editor/pages/{id}/seo");
        let doc = editor.get(&path).await.body;
        assert_eq!(doc["url"], "https://acme.test/");
        let mut edit = json!({"revision":doc["revision"],"metadata":doc["metadata"]});
        edit["metadata"]["title"] = json!("Search title");
        assert_eq!(
            viewer
                .call(Method::PUT, &path, Some(edit.clone()))
                .await
                .status,
            StatusCode::FORBIDDEN
        );
        for (field, value) in [
            ("canonical", json!("javascript:bad")),
            ("social_image", json!("https://user@host.test/image")),
            ("redirects", json!(["../escape"])),
            ("redirects", json!(["media"])),
            ("redirects", json!(["old", "old"])),
        ] {
            let mut bad = edit.clone();
            bad["metadata"][field] = value;
            let refused = editor.call(Method::PUT, &path, Some(bad)).await;
            assert_eq!(refused.status, StatusCode::UNPROCESSABLE_ENTITY);
            assert_eq!(refused.body["field"], field);
        }
        edit["metadata"]["redirects"] = json!(["old"]);
        let saved = editor.call(Method::PUT, &path, Some(edit.clone())).await;
        assert_eq!(saved.status, StatusCode::OK);
        assert_eq!(saved.body["metadata"]["title"], "Search title");
        assert_eq!(
            editor.call(Method::PUT, &path, Some(edit)).await.status,
            StatusCode::CONFLICT
        );
        let page = pages::get(&env.pool, &id).await.unwrap().unwrap();
        assert_eq!(page.seo["import"]["preserve"], 1);
        assert_eq!(page.title, "Home");
        let titles = editor
            .get(&format!("/api/editor/sites/{}/seo", env.site_id))
            .await
            .body;
        assert_eq!(titles["pages"][0]["title"], "Search title");
    }

    #[tokio::test]
    async fn appearance_guards_and_revisions() {
        let env = env().await;
        let path = format!("/api/editor/sites/{}/appearance", env.site_id);
        let viewer = env.authed(Role::Viewer).await;
        let editor = env.authed(Role::Editor).await;
        let mut doc = editor.get(&path).await.body;
        assert_eq!(doc["revision"], 0);
        assert_eq!(
            viewer
                .call(Method::PUT, &path, Some(doc.clone()))
                .await
                .status,
            StatusCode::FORBIDDEN
        );
        doc["links"] = json!([{"label":"Home","href":"//example.com","depth":0}]);
        assert_eq!(
            editor
                .call(Method::PUT, &path, Some(doc.clone()))
                .await
                .status,
            StatusCode::BAD_REQUEST
        );
        doc["links"][0]["href"] = json!("/");
        assert_eq!(
            editor
                .call(Method::PUT, &path, Some(doc.clone()))
                .await
                .body["revision"],
            1
        );
        assert_eq!(
            editor.call(Method::PUT, &path, Some(doc)).await.status,
            StatusCode::CONFLICT
        );
    }

    #[tokio::test]
    async fn unsigned_get_is_401() {
        let env = env().await;
        let res = env
            .app
            .clone()
            .oneshot(
                Request::get("/api/editor/sites")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn viewer_can_read_but_not_write() {
        let env = env().await;
        let viewer = env.authed(Role::Viewer).await;
        let list = viewer
            .get(&format!("/api/editor/sites/{}/collections", env.site_id))
            .await;
        assert_eq!(list.status, StatusCode::OK);
        assert_eq!(list.body["collections"].as_array().unwrap().len(), 1);

        let write = viewer
            .post(
                &format!("/api/editor/collections/{}/items", env.collection_id),
                json!({ "slug": "hello", "data": { "title": "Hi" } }),
            )
            .await;
        assert_eq!(write.status, StatusCode::FORBIDDEN);
        assert_eq!(write.body["error"], "forbidden");
    }

    #[tokio::test]
    async fn editor_item_crud_duplicate_and_pages() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;

        let pages = ed
            .get(&format!("/api/editor/sites/{}/pages", env.site_id))
            .await;
        assert_eq!(pages.status, StatusCode::OK);
        assert_eq!(pages.body["pages"][0]["title"], "Home");

        let created = ed
            .post(
                &format!("/api/editor/collections/{}/items", env.collection_id),
                json!({ "slug": "hello", "data": { "title": "Hello" } }),
            )
            .await;
        assert_eq!(created.status, StatusCode::CREATED);
        assert_eq!(created.body["status"], "draft");
        let id = created.body["id"].as_str().unwrap().to_owned();

        let listed = ed
            .get(&format!(
                "/api/editor/collections/{}/items",
                env.collection_id
            ))
            .await;
        assert_eq!(listed.body["items"].as_array().unwrap().len(), 1);

        let patched = ed
            .patch(
                &format!("/api/editor/items/{id}"),
                json!({
                    "status": "published",
                    "patch": [{ "op": "set", "id": id, "prop": "title", "value": "Hello world" }]
                }),
            )
            .await;
        assert_eq!(patched.status, StatusCode::OK);
        assert_eq!(patched.body["status"], "published");
        assert_eq!(patched.body["data"]["title"], "Hello world");

        let dup = ed
            .post(&format!("/api/editor/items/{id}/duplicate"), json!({}))
            .await;
        assert_eq!(dup.status, StatusCode::CREATED);
        assert_eq!(dup.body["slug"], "hello-copy");
        assert_eq!(dup.body["status"], "draft");
        assert_eq!(dup.body["data"]["title"], "Hello world");

        let gone = ed.delete(&format!("/api/editor/items/{id}")).await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT);
        assert_eq!(
            ed.get(&format!("/api/editor/items/{id}")).await.status,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn creating_a_published_item_rebuilds_the_public_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let public = tmp.path().join("public");
        let pool = crate::http::test_pool().await;
        let (site_id, collection_id) = seed_site(&pool).await;
        let mut cfg = test_config();
        cfg.public_dir = Some(public.clone());
        cfg.data_dir = tmp.path().join("data");
        std::fs::create_dir_all(&cfg.data_dir).unwrap();
        let app = app(&cfg, pool.clone());
        let (csrf, csrf_cookie) = csrf_from(&app).await;
        let env = Env {
            app,
            pool,
            site_id,
            collection_id,
            csrf,
            csrf_cookie,
        };
        let ed = env.authed(Role::Editor).await;

        let draft = ed
            .post(
                &format!("/api/editor/collections/{}/items", env.collection_id),
                json!({ "slug": "hello", "data": { "title": "Hello" } }),
            )
            .await;
        assert_eq!(draft.status, StatusCode::CREATED);
        assert_eq!(draft.body["status"], "draft");
        assert!(
            !public.join("404.html").is_file(),
            "draft create must not rebuild the public dir"
        );

        let published = ed
            .post(
                &format!("/api/editor/collections/{}/items", env.collection_id),
                json!({
                    "slug": "world",
                    "data": { "title": "World" },
                    "status": "published"
                }),
            )
            .await;
        assert_eq!(published.status, StatusCode::CREATED);
        assert_eq!(published.body["status"], "published");
        assert!(
            public.join("404.html").is_file(),
            "creating a published item should export the managed site"
        );
    }

    #[tokio::test]
    async fn item_patch_body_html_field_is_ok() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        gesso_db::collections::create_field(
            &env.pool,
            Field {
                id: new_id(),
                collection_id: env.collection_id.clone(),
                name: "Body".into(),
                key: "body_html".into(),
                field_type: FieldType::RichText,
                required: false,
                position: 1,
            },
        )
        .await
        .unwrap();
        let created = ed
            .post(
                &format!("/api/editor/collections/{}/items", env.collection_id),
                json!({ "slug": "hello", "data": { "title": "Hello", "body_html": "" } }),
            )
            .await;
        assert_eq!(created.status, StatusCode::CREATED);
        let id = created.body["id"].as_str().unwrap().to_owned();
        let patched = ed
            .patch(
                &format!("/api/editor/items/{id}"),
                json!({
                    "patch": [{ "op": "set", "id": id, "prop": "body_html", "value": "<p>Hi</p>" }]
                }),
            )
            .await;
        assert_eq!(patched.status, StatusCode::OK);
        assert_eq!(patched.body["data"]["body_html"], "<p>Hi</p>");
    }

    #[tokio::test]
    async fn validation_unknown_fields_and_json_rules() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let url = format!("/api/editor/collections/{}/items", env.collection_id);

        let bad_slug = ed
            .post(&url, json!({ "slug": "Hello", "data": { "title": "x" } }))
            .await;
        assert_eq!(bad_slug.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(bad_slug.body["field"], "slug");

        let missing = ed.post(&url, json!({ "slug": "hello", "data": {} })).await;
        assert_eq!(missing.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(missing.body["field"], "title");
        assert_eq!(missing.body["message"], "required");

        let extra = ed
            .post(
                &url,
                json!({ "slug": "hello", "data": { "title": "x" }, "nope": 1 }),
            )
            .await;
        assert_eq!(extra.status, StatusCode::UNPROCESSABLE_ENTITY);

        let not_json = ed
            .call_ct(
                Method::POST,
                &url,
                Some(json!({ "slug": "hello" })),
                Some("text/plain"),
            )
            .await;
        assert_eq!(not_json.status, StatusCode::UNSUPPORTED_MEDIA_TYPE);

        let huge = "x".repeat(BODY_LIMIT + 8);
        let too_big = ed
            .post(&url, json!({ "slug": "hello", "data": { "title": huge } }))
            .await;
        assert_eq!(too_big.status, StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[tokio::test]
    async fn workspace_settings_and_kits_respect_roles() {
        let env = env().await;
        let site = format!("/api/editor/sites/{}", env.site_id);
        let url = format!("{site}/collections");
        let ed = env.authed(Role::Editor).await;
        let owner = env.authed(Role::Owner).await;
        let viewer = env.authed(Role::Viewer).await;
        let name = json!({"name":"Studio"});
        assert_eq!(
            ed.patch(&site, name.clone()).await.status,
            StatusCode::FORBIDDEN
        );
        assert_eq!(owner.patch(&site, name).await.body["name"], "Studio");
        let kit = json!({"name":"Projects","kit":"portfolio"});
        assert_eq!(
            viewer.post(&url, kit.clone()).await.status,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            ed.post(&url, json!({"name":"Projects","kit":"missing"}))
                .await
                .status,
            StatusCode::UNPROCESSABLE_ENTITY
        );
        let installed = ed.post(&url, kit.clone()).await;
        assert_eq!(installed.status, StatusCode::CREATED);
        assert_eq!(installed.body["fields"][2]["key"], "year");
        assert_eq!(ed.post(&url, kit).await.status, StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn create_collection_and_conflict_on_slug() {
        let env = env().await;
        let ed = env.authed(Role::Owner).await;
        let url = format!("/api/editor/sites/{}/collections", env.site_id);
        let created = ed.post(&url, json!({ "name": "News" })).await;
        assert_eq!(created.status, StatusCode::CREATED);
        assert_eq!(created.body["slug"], "news");
        assert_eq!(created.body["fields"][0]["key"], "title");

        let clash = ed
            .post(
                &format!("/api/editor/collections/{}/items", env.collection_id),
                json!({ "slug": "same", "data": { "title": "A" } }),
            )
            .await;
        assert_eq!(clash.status, StatusCode::CREATED);
        let clash2 = ed
            .post(
                &format!("/api/editor/collections/{}/items", env.collection_id),
                json!({ "slug": "same", "data": { "title": "B" } }),
            )
            .await;
        assert_eq!(clash2.status, StatusCode::CONFLICT);
        assert_eq!(
            clash2.body["message"],
            "An item with this slug already exists."
        );

        let dup_col = ed.post(&url, json!({ "name": "News" })).await;
        assert_eq!(dup_col.status, StatusCode::CONFLICT);
        assert_eq!(
            dup_col.body["message"],
            "A collection with this slug already exists."
        );
    }

    #[tokio::test]
    async fn write_without_csrf_is_403() {
        let env = env().await;
        let user = insert_user(&env.pool, Role::Editor).await;
        let session = session_cookie(&env.pool, &user).await;
        let res = env
            .app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(format!(
                        "/api/editor/collections/{}/items",
                        env.collection_id
                    ))
                    .header(header::HOST, "localhost:4848")
                    .header(header::ORIGIN, "http://localhost:4848")
                    .header(header::COOKIE, session)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(
                        json!({ "slug": "hello", "data": { "title": "Hi" } }).to_string(),
                    ))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn item_list_cursor_returns_the_boundary_row() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let url = format!("/api/editor/collections/{}/items", env.collection_id);
        for slug in ["a", "b", "c"] {
            let res = ed
                .post(&url, json!({ "slug": slug, "data": { "title": slug } }))
                .await;
            assert_eq!(res.status, StatusCode::CREATED);
        }
        let first = ed.get(&format!("{url}?limit=2")).await;
        assert_eq!(first.status, StatusCode::OK);
        assert_eq!(first.body["items"].as_array().unwrap().len(), 2);
        assert_eq!(first.body["next_after"], "b");
        let rest = ed.get(&format!("{url}?limit=2&after=b")).await;
        assert_eq!(rest.body["items"].as_array().unwrap().len(), 1);
        assert_eq!(rest.body["items"][0]["slug"], "c");
        assert!(rest.body["next_after"].is_null());
    }

    #[tokio::test]
    async fn page_list_cursor_returns_the_boundary_row() {
        let env = env().await;
        for slug in ["about", "blog"] {
            pages::create(
                &env.pool,
                Page {
                    id: new_id(),
                    site_id: env.site_id.clone(),
                    slug: slug.into(),
                    title: slug.into(),
                    tree: tree(),
                    seo: Map::new(),
                    updated_at: 0,
                },
            )
            .await
            .unwrap();
        }
        let ed = env.authed(Role::Editor).await;
        let first = ed
            .get(&format!("/api/editor/sites/{}/pages?limit=2", env.site_id))
            .await;
        assert_eq!(first.status, StatusCode::OK);
        assert_eq!(first.body["pages"].as_array().unwrap().len(), 2);
        assert_eq!(first.body["next_after"], "about");
        let rest = ed
            .get(&format!(
                "/api/editor/sites/{}/pages?limit=2&after=about",
                env.site_id
            ))
            .await;
        assert_eq!(rest.body["pages"].as_array().unwrap().len(), 1);
        assert_eq!(rest.body["pages"][0]["slug"], "blog");
        assert!(rest.body["next_after"].is_null());
    }

    #[tokio::test]
    async fn duplicate_retries_when_copy_slug_exists() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let url = format!("/api/editor/collections/{}/items", env.collection_id);
        let zz = ed
            .post(&url, json!({ "slug": "zz", "data": { "title": "Z" } }))
            .await;
        assert_eq!(zz.status, StatusCode::CREATED);
        let copy = ed
            .post(
                &url,
                json!({ "slug": "zz-copy", "data": { "title": "Zc" } }),
            )
            .await;
        assert_eq!(copy.status, StatusCode::CREATED);
        let id = zz.body["id"].as_str().unwrap();
        let dup = ed
            .post(&format!("/api/editor/items/{id}/duplicate"), json!({}))
            .await;
        assert_eq!(dup.status, StatusCode::CREATED);
        assert_eq!(dup.body["slug"], "zz-copy-2");
        assert_eq!(dup.body["status"], "draft");
    }

    #[test]
    fn first_free_copy_n_fills_gaps_and_skips_taken() {
        assert_eq!(first_free_copy_n("zz", &[]), Some(1));
        assert_eq!(first_free_copy_n("zz", &["zz-copy".into()]), Some(2));
        assert_eq!(
            first_free_copy_n("zz", &["zz-copy".into(), "zz-copy-3".into()]),
            Some(2)
        );
        assert_eq!(
            first_free_copy_n(
                "zz",
                &["zz-copy".into(), "zz-copy-2".into(), "zz-copy-3".into()]
            ),
            Some(4)
        );
        let (lo, hi) = copy_slug_range("zz");
        assert_eq!(lo, "zz-copy");
        assert_eq!(hi, "zz-copz");
        assert!(lo.as_str() <= "zz-copy-2" && "zz-copy-2" < hi.as_str());
        assert!("zz-coq" >= hi.as_str());
        let long = "a".repeat(MAX_SLUG_LEN);
        let (lo, hi) = copy_slug_range(&long);
        for n in 1..=30 {
            let slug = copy_slug(&long, n);
            assert!(slug.len() <= MAX_SLUG_LEN);
            assert!(
                lo.as_str() <= slug.as_str() && slug.as_str() < hi.as_str(),
                "{n}: {slug} outside {lo}..{hi}"
            );
        }
    }

    #[tokio::test]
    async fn duplicate_picks_next_free_after_a_block_of_copies() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let url = format!("/api/editor/collections/{}/items", env.collection_id);
        let zz = ed
            .post(&url, json!({ "slug": "zz", "data": { "title": "Z" } }))
            .await;
        assert_eq!(zz.status, StatusCode::CREATED);
        let id = zz.body["id"].as_str().unwrap().to_owned();
        let mut data = Map::new();
        data.insert("title".into(), json!("Z"));
        for n in 1..=80 {
            items::create(
                &env.pool,
                Item {
                    id: new_id(),
                    collection_id: env.collection_id.clone(),
                    slug: copy_slug("zz", n),
                    data: data.clone(),
                    status: ItemStatus::Draft,
                    updated_at: 0,
                },
            )
            .await
            .unwrap();
        }
        let dup = ed
            .post(&format!("/api/editor/items/{id}/duplicate"), json!({}))
            .await;
        assert_eq!(dup.status, StatusCode::CREATED);
        assert_eq!(dup.body["slug"], "zz-copy-81");
        assert_eq!(dup.body["status"], "draft");
    }

    #[tokio::test]
    async fn duplicate_max_length_slug_more_than_twenty_times() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let url = format!("/api/editor/collections/{}/items", env.collection_id);
        let slug = "a".repeat(MAX_SLUG_LEN);
        let src = ed
            .post(&url, json!({ "slug": slug, "data": { "title": "A" } }))
            .await;
        assert_eq!(src.status, StatusCode::CREATED);
        let id = src.body["id"].as_str().unwrap();
        let mut last = String::new();
        for n in 1..=30 {
            let dup = ed
                .post(&format!("/api/editor/items/{id}/duplicate"), json!({}))
                .await;
            assert_eq!(dup.status, StatusCode::CREATED, "duplicate {n}");
            last = dup.body["slug"].as_str().unwrap().to_owned();
            assert_eq!(last, copy_slug(&slug, n));
        }
        assert_eq!(last, copy_slug(&slug, 30));
    }

    #[tokio::test]
    async fn collection_create_is_capped_per_site() {
        let env = env().await;
        for i in 1..collections::MAX_PER_SITE {
            let collection = Collection {
                id: new_id(),
                site_id: env.site_id.clone(),
                name: format!("C{i}"),
                slug: format!("c{i}"),
            };
            let title = Field {
                id: new_id(),
                collection_id: collection.id.clone(),
                name: "Title".into(),
                key: "title".into(),
                field_type: FieldType::Text,
                required: true,
                position: 0,
            };
            collections::create_with_title(&env.pool, collection, title)
                .await
                .unwrap();
        }
        let ed = env.authed(Role::Owner).await;
        let denied = ed
            .post(
                &format!("/api/editor/sites/{}/collections", env.site_id),
                json!({ "name": "Overflow" }),
            )
            .await;
        assert_eq!(denied.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(denied.body["field"], "name");
        assert_eq!(denied.body["message"], "too many");
    }

    #[test]
    fn field_keyify_from_name() {
        assert_eq!(field_keyify("Published on"), "published_on");
        assert_eq!(field_keyify("  1Title  "), "title");
        assert_eq!(field_keyify("!!!"), "");
    }

    #[tokio::test]
    async fn editor_field_crud_schema_rules_and_auth() {
        let env = env().await;
        let viewer = env.authed(Role::Viewer).await;
        let url = format!("/api/editor/collections/{}/fields", env.collection_id);
        let denied = viewer
            .post(&url, json!({ "name": "Summary", "type": "text" }))
            .await;
        assert_eq!(denied.status, StatusCode::FORBIDDEN);

        let ed = env.authed(Role::Editor).await;
        let created = ed
            .post(
                &url,
                json!({ "name": "Summary", "type": "richtext", "required": false }),
            )
            .await;
        assert_eq!(created.status, StatusCode::CREATED);
        assert_eq!(created.body["key"], "summary");
        assert_eq!(created.body["type"], "richtext");
        assert_eq!(created.body["required"], false);
        let field_id = created.body["id"].as_str().unwrap().to_owned();

        let renamed = ed
            .patch(
                &format!("/api/editor/fields/{field_id}"),
                json!({ "name": "Excerpt" }),
            )
            .await;
        assert_eq!(renamed.status, StatusCode::OK);
        assert_eq!(renamed.body["name"], "Excerpt");
        assert_eq!(renamed.body["key"], "summary");

        let bad_type = ed
            .post(&url, json!({ "name": "Nope", "type": "widget" }))
            .await;
        assert_eq!(bad_type.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(bad_type.body["field"], "type");

        let clash = ed
            .post(&url, json!({ "name": "Other", "key": "summary" }))
            .await;
        assert_eq!(clash.status, StatusCode::CONFLICT);

        let item = ed
            .post(
                &format!("/api/editor/collections/{}/items", env.collection_id),
                json!({ "slug": "hello", "data": { "title": "Hi", "summary": "x" } }),
            )
            .await;
        assert_eq!(item.status, StatusCode::CREATED);
        let item_id = item.body["id"].as_str().unwrap().to_owned();

        let type_change = ed
            .patch(
                &format!("/api/editor/fields/{field_id}"),
                json!({ "type": "number" }),
            )
            .await;
        assert_eq!(type_change.status, StatusCode::CONFLICT);
        assert_eq!(
            type_change.body["message"],
            "cannot change type or key while items exist"
        );

        let key_change = ed
            .patch(
                &format!("/api/editor/fields/{field_id}"),
                json!({ "key": "excerpt" }),
            )
            .await;
        assert_eq!(key_change.status, StatusCode::CONFLICT);

        let required = ed
            .patch(
                &format!("/api/editor/fields/{field_id}"),
                json!({ "required": true }),
            )
            .await;
        assert_eq!(required.status, StatusCode::OK);
        assert_eq!(required.body["required"], true);

        let title_id = collections::list_fields(&env.pool, &env.collection_id)
            .await
            .unwrap()
            .into_iter()
            .find(|f| f.key == "title")
            .unwrap()
            .id;
        let title_del = ed.delete(&format!("/api/editor/fields/{title_id}")).await;
        assert_eq!(title_del.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(title_del.body["field"], "key");
        assert_eq!(
            title_del.body["message"],
            "cannot delete or rename the title field"
        );
        let title_key = ed
            .patch(
                &format!("/api/editor/fields/{title_id}"),
                json!({ "key": "headline" }),
            )
            .await;
        assert_eq!(title_key.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(title_key.body["field"], "key");

        let required_new = ed
            .post(
                &url,
                json!({ "name": "Subtitle", "type": "text", "required": true }),
            )
            .await;
        assert_eq!(required_new.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(required_new.body["field"], "required");
        assert_eq!(
            required_new.body["message"],
            "cannot add a required field while items exist"
        );

        let gone = ed.delete(&format!("/api/editor/fields/{field_id}")).await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT);
        let got = ed.get(&format!("/api/editor/items/{item_id}")).await;
        assert_eq!(got.status, StatusCode::OK);
        assert!(got.body["data"].get("summary").is_none());
        assert_eq!(got.body["data"]["title"], "Hi");

        let user = insert_user(&env.pool, Role::Editor).await;
        let session = session_cookie(&env.pool, &user).await;
        let csrf = env
            .app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri(&url)
                    .header(header::HOST, "localhost:4848")
                    .header(header::ORIGIN, "http://localhost:4848")
                    .header(header::COOKIE, session)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(json!({ "name": "Body" }).to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(csrf.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn title_required_cannot_be_turned_off() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let title_id = collections::list_fields(&env.pool, &env.collection_id)
            .await
            .unwrap()
            .into_iter()
            .find(|f| f.key == "title")
            .unwrap()
            .id;
        let off = ed
            .patch(
                &format!("/api/editor/fields/{title_id}"),
                json!({ "required": false }),
            )
            .await;
        assert_eq!(off.status, StatusCode::BAD_REQUEST);
        assert_eq!(off.body["error"], "bad_request");
        assert_eq!(off.body["message"], "the title field must stay required");
        let still = collections::get_field(&env.pool, &title_id)
            .await
            .unwrap()
            .unwrap();
        assert!(still.required);
    }

    #[tokio::test]
    async fn collection_can_be_renamed_and_deleted() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let renamed = ed
            .patch(
                &format!("/api/editor/collections/{}", env.collection_id),
                json!({ "name": "Articles" }),
            )
            .await;
        assert_eq!(renamed.status, StatusCode::OK);
        assert_eq!(renamed.body["name"], "Articles");
        assert_eq!(renamed.body["slug"], "posts");
        let slug = ed
            .patch(
                &format!("/api/editor/collections/{}", env.collection_id),
                json!({ "slug": "articles" }),
            )
            .await;
        assert_eq!(slug.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(slug.body["field"], "slug");
        assert_eq!(slug.body["message"], "cannot be changed");
        let still = ed
            .get(&format!("/api/editor/collections/{}", env.collection_id))
            .await;
        assert_eq!(still.status, StatusCode::OK);
        assert_eq!(still.body["slug"], "posts");
        assert_eq!(still.body["name"], "Articles");
        let gone = ed
            .delete(&format!("/api/editor/collections/{}", env.collection_id))
            .await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT);
        let missing = ed
            .get(&format!("/api/editor/collections/{}", env.collection_id))
            .await;
        assert_eq!(missing.status, StatusCode::NOT_FOUND);
        let viewer = env.authed(Role::Viewer).await;
        let denied = viewer
            .post(
                &format!("/api/editor/sites/{}/collections", env.site_id),
                json!({ "name": "News" }),
            )
            .await;
        assert_eq!(denied.status, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn delete_collection_refuses_while_pages_bind_slug() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let page = pages::create(
            &env.pool,
            Page {
                id: new_id(),
                site_id: env.site_id.clone(),
                slug: "blog".into(),
                title: "Blog".into(),
                tree: Node {
                    id: new_id(),
                    kind: "collection-list".into(),
                    style: Map::new(),
                    text: None,
                    binding: Some(gesso_core::content::Binding {
                        collection: "posts".into(),
                        field: Some("title".into()),
                        ..Default::default()
                    }),
                    children: vec![],
                },
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        let blocked = ed
            .delete(&format!("/api/editor/collections/{}", env.collection_id))
            .await;
        assert_eq!(blocked.status, StatusCode::CONFLICT, "{:?}", blocked.body);
        assert_eq!(blocked.body["error"], "in_use");
        assert_eq!(blocked.body["pages"][0]["id"], page.id);
        assert_eq!(blocked.body["pages"][0]["slug"], "blog");

        let trashed = ed.delete(&format!("/api/editor/pages/{}", page.id)).await;
        assert_eq!(trashed.status, StatusCode::NO_CONTENT);
        let still = ed
            .delete(&format!("/api/editor/collections/{}", env.collection_id))
            .await;
        assert_eq!(still.status, StatusCode::CONFLICT);
        assert_eq!(still.body["pages"][0]["id"], page.id);

        let owner = env.authed(Role::Owner).await;
        let purge = owner
            .delete(&format!("/api/editor/pages/{}/permanent", page.id))
            .await;
        assert_eq!(purge.status, StatusCode::NO_CONTENT);
        let gone = ed
            .delete(&format!("/api/editor/collections/{}", env.collection_id))
            .await;
        assert_eq!(gone.status, StatusCode::NO_CONTENT);
    }

    #[tokio::test]
    async fn page_rename_reslug_trash_restore_and_purge() {
        let env = env().await;
        let ed = env.authed(Role::Editor).await;
        let listed = ed
            .get(&format!("/api/editor/sites/{}/pages", env.site_id))
            .await;
        let home_id = listed.body["pages"][0]["id"].as_str().unwrap().to_owned();
        let created = ed
            .post(
                "/api/editor/pages",
                json!({ "title": "About", "slug": "about", "site_id": env.site_id }),
            )
            .await;
        assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
        let id = created.body["id"].as_str().unwrap().to_owned();
        assert_eq!(created.body["slug"], "about");

        let renamed = ed
            .patch(
                &format!("/api/editor/pages/{id}"),
                json!({ "title": "Our team" }),
            )
            .await;
        assert_eq!(renamed.status, StatusCode::OK);
        assert_eq!(renamed.body["name"], "Our team");
        assert_eq!(renamed.body["slug"], "about");

        let reslug = ed
            .patch(
                &format!("/api/editor/pages/{id}"),
                json!({ "slug": "team" }),
            )
            .await;
        assert_eq!(reslug.status, StatusCode::OK);
        assert_eq!(reslug.body["slug"], "team");

        let clash = ed
            .patch(&format!("/api/editor/pages/{id}"), json!({ "slug": "" }))
            .await;
        assert_eq!(clash.status, StatusCode::CONFLICT);

        let viewer = env.authed(Role::Viewer).await;
        let forbidden = viewer
            .patch(
                &format!("/api/editor/pages/{id}"),
                json!({ "title": "Nope" }),
            )
            .await;
        assert_eq!(forbidden.status, StatusCode::FORBIDDEN);

        let trashed = ed.delete(&format!("/api/editor/pages/{id}")).await;
        assert_eq!(trashed.status, StatusCode::NO_CONTENT);
        let live = ed.get(&format!("/api/editor/pages/{id}")).await;
        assert_eq!(live.status, StatusCode::NOT_FOUND);
        let bin = ed
            .get(&format!("/api/editor/sites/{}/pages/trashed", env.site_id))
            .await;
        assert_eq!(bin.status, StatusCode::OK);
        assert_eq!(bin.body["pages"].as_array().unwrap().len(), 1);
        assert_eq!(bin.body["pages"][0]["id"], id);

        let restored = ed
            .post(&format!("/api/editor/pages/{id}/restore"), json!({}))
            .await;
        assert_eq!(restored.status, StatusCode::OK);
        assert_eq!(restored.body["slug"], "team");
        assert!(ed
            .get(&format!("/api/editor/sites/{}/pages/trashed", env.site_id))
            .await
            .body["pages"]
            .as_array()
            .unwrap()
            .is_empty());

        ed.delete(&format!("/api/editor/pages/{id}")).await;
        let refused = ed
            .delete(&format!("/api/editor/pages/{id}/permanent"))
            .await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "owners only");
        let owner = env.authed(Role::Owner).await;
        let purge = owner
            .delete(&format!("/api/editor/pages/{id}/permanent"))
            .await;
        assert_eq!(purge.status, StatusCode::NO_CONTENT);
        let gone = ed
            .get(&format!("/api/editor/sites/{}/pages/trashed", env.site_id))
            .await;
        assert!(gone.body["pages"].as_array().unwrap().is_empty());
        let live_home = ed.get(&format!("/api/editor/pages/{home_id}")).await;
        assert_eq!(live_home.status, StatusCode::OK);
        let purge_live = owner
            .delete(&format!("/api/editor/pages/{home_id}/permanent"))
            .await;
        assert_eq!(purge_live.status, StatusCode::NOT_FOUND);
    }
}
