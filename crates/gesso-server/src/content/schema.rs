//! Collections in the editor: their settings, their fields and the templates
//! that lay out their items.

use super::editor_routes::{check_id, record, require_collection, require_site};
use super::kits;
use super::live::{self, Actor};
use crate::auth::AuthUser;
use crate::http::wire::{parse_fail, Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::import::{load_editor_by_id, EditorPage};
use crate::policy::Bypass;
use crate::publish::export_and_deploy;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post, put};
use axum::{Extension, Json, Router};
use gesso_core::changes::{extras_into_seo, NodeExtras};
use gesso_core::content::{
    address, new_id, validate_field_key, validate_route, validate_slug, Binding, Collection, Field,
    FieldOptions, FieldType, Node, Page, Settings, MAX_NAME_LEN,
};
use gesso_core::roles::Permission;
use gesso_db::{audit, collections, pages, DbError};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::str::FromStr;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/sites/{site_id}/collections",
            get(list_collections).post(create_collection),
        )
        .route("/sites/{site_id}/collections/order", put(order_collections))
        .route(
            "/collections/{id}",
            get(get_collection)
                .patch(patch_collection)
                .delete(delete_collection),
        )
        .route("/collections/{id}/duplicate", post(duplicate_collection))
        .route("/collections/{id}/fields", post(create_field))
        .route("/collections/{id}/fields/order", put(order_fields))
        .route("/fields/{id}", patch(patch_field).delete(delete_field))
        .route(
            "/collections/{id}/templates",
            get(list_templates).post(create_template),
        )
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
    help: String,
    options: FieldOptions,
}

impl From<Field> for FieldOut {
    fn from(field: Field) -> Self {
        Self {
            id: field.id,
            name: field.name,
            key: field.key,
            ty: field.field_type.as_str(),
            required: field.required,
            position: field.position,
            help: field.help,
            options: field.options,
        }
    }
}

#[derive(Serialize)]
struct CollectionOut {
    id: String,
    site_id: String,
    name: String,
    slug: String,
    singular_name: String,
    description: String,
    /// Path in front of every item: `blog` for `/blog/my-post/`.
    route: Option<String>,
    template_page_id: Option<String>,
    /// Key of the field that names an item.
    title_field: Option<String>,
    settings: Settings,
    /// Items outside the trash, and how many of them are live.
    items: i64,
    live: i64,
    fields: Vec<FieldOut>,
}

fn out(collection: Collection, fields: Vec<Field>, (items, live): (i64, i64)) -> CollectionOut {
    CollectionOut {
        id: collection.id,
        site_id: collection.site_id,
        name: collection.name,
        slug: collection.slug,
        singular_name: collection.singular_name,
        description: collection.description,
        route: collection.route,
        template_page_id: collection.template_page_id,
        title_field: collection.title_field,
        settings: collection.settings,
        items,
        live,
        fields: fields.into_iter().map(FieldOut::from).collect(),
    }
}

async fn body_of(conn: &mut sqlx::SqliteConnection, id: &str) -> Res<CollectionOut> {
    let collection = collections::get_in(conn, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let fields = collections::list_fields_on(conn, id).await?;
    let counts = collections::item_counts_in(conn, &collection.site_id).await?;
    let counts = counts.get(id).copied().unwrap_or_default();
    Ok(out(collection, fields, counts))
}

#[derive(Serialize)]
struct CollectionsBody {
    collections: Vec<CollectionOut>,
}

async fn list_collections(
    State(state): State<AppState>,
    Path(site_id): Path<String>,
) -> Res<Json<CollectionsBody>> {
    require_site(&state.pool, &site_id).await?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let listed = collections::list_in(&mut tx, &site_id).await?;
    let mut fields: HashMap<String, Vec<Field>> = HashMap::new();
    for field in collections::list_site_fields_in(&mut tx, &site_id).await? {
        let of = field.collection_id.clone();
        fields.entry(of).or_default().push(field);
    }
    let counts = collections::item_counts_in(&mut tx, &site_id).await?;
    let collections = listed
        .into_iter()
        .map(|c| {
            let fields = fields.remove(&c.id).unwrap_or_default();
            let counts = counts.get(&c.id).copied().unwrap_or_default();
            out(c, fields, counts)
        })
        .collect();
    Ok(Json(CollectionsBody { collections }))
}

async fn get_collection(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Res<Json<CollectionOut>> {
    check_id(&id)?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    Ok(Json(body_of(&mut tx, &id).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateCollection {
    /// One of `GET /kits`, or `journal`, `portfolio` and `directory` from
    /// before those existed.
    kit: Option<String>,
    /// Also make the collections that fields of the kit point into, such as
    /// Authors and Tags for Posts. Those the site has are used as they are.
    #[serde(default)]
    related: bool,
    name: String,
    slug: Option<String>,
    #[serde(default)]
    singular_name: String,
    #[serde(default)]
    description: String,
    /// Left out, the kit decides. `null` is a collection without pages.
    #[serde(default, deserialize_with = "sent")]
    route: Option<Option<String>>,
}

impl WireBody for CreateCollection {
    const MAX_BYTES: usize = 8 * 1024;
    fn validate(&self) -> Res<()> {
        check_name(&self.name)?;
        check_route(self.route.as_ref().and_then(Option::as_deref))?;
        if let Some(slug) = &self.slug {
            validate_slug(slug, false).map_err(|_| Fail::field("slug", "invalid slug"))?;
        }
        Ok(())
    }
}

fn check_name(name: &str) -> Res<()> {
    if name.trim().is_empty() {
        return Err(Fail::field("name", "required"));
    }
    if name.len() > MAX_NAME_LEN {
        return Err(Fail::field("name", "too long"));
    }
    Ok(())
}

fn check_route(route: Option<&str>) -> Res<()> {
    match route {
        Some(route) if validate_route(route).is_err() => Err(Fail::field(
            "route",
            "Use small letters, digits and hyphens, like blog or work/clients.",
        )),
        _ => Ok(()),
    }
}

/// An address in the way of a route is a problem of the route.
fn route_taken(err: DbError) -> Fail {
    let address = matches!(err, DbError::Address(_));
    let fail = Fail::from(err);
    match fail {
        Fail::Body(status, mut body) if address => {
            body["field"] = json!("route");
            Fail::Body(status, body)
        }
        fail => fail,
    }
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
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let slug = match body.slug {
        Some(slug) => slug,
        None => address::slug_or(&body.name, "collection"),
    };
    let id = new_id();
    let mut collection = Collection {
        id: id.clone(),
        site_id,
        name: body.name.trim().to_owned(),
        slug,
        singular_name: body.singular_name.trim().to_owned(),
        description: body.description.trim().to_owned(),
        route: body.route.clone().flatten(),
        title_field: Some("title".into()),
        ..Collection::default()
    };
    let kit = body.kit.as_deref();
    let (fields, related) = match kit.and_then(kits::find) {
        Some(kit) => {
            kit.fill(&mut collection);
            let site = &collection.site_id;
            let related = match body.related {
                true => kit.related_in(&mut tx, site).await?,
                false => Vec::new(),
            };
            let fields = kit.fields_in(&mut tx, site, &id).await?;
            if body.route.is_none() {
                collection.route.clone_from(&kit.route);
            }
            (fields, related)
        }
        None => (simple_fields(kit, &id)?, Vec::new()),
    };
    // Only an address that nobody asked for gives way to another.
    match body.route {
        None => kits::create_in(&mut tx, &mut collection, &fields).await,
        Some(_) => collections::create_with_fields_in(&mut tx, &collection, &fields).await,
    }
    .map_err(slug_taken)?;
    let body = body_of(&mut tx, &collection.id).await?;
    let ip = ip.to_string();
    for id in related.iter().chain([&collection.id]) {
        let actor = Some(user.0.user_id.as_str());
        audit::record(
            &mut *tx,
            "collection.create",
            actor,
            Some(id),
            Some(&ip),
            None,
        )
        .await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    Ok((StatusCode::CREATED, Json(body)))
}

/// A title, and the fields of the kits that were there first.
fn simple_fields(kit: Option<&str>, collection_id: &str) -> Res<Vec<Field>> {
    let title = Field {
        id: new_id(),
        collection_id: collection_id.to_owned(),
        name: "Title".into(),
        key: "title".into(),
        field_type: FieldType::Text,
        required: true,
        position: 0,
        ..Field::default()
    };
    let extras: &[(&str, FieldType)] = match kit {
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
            collection_id: collection_id.to_owned(),
            name: (*name).into(),
            key: name.to_ascii_lowercase(),
            field_type: *ty,
            position: fields.len() as i64,
            ..Field::default()
        });
    }
    Ok(fields)
}

fn slug_taken(err: DbError) -> Fail {
    match err {
        DbError::Conflict => {
            ApiError::conflict("A collection with this slug already exists.").into()
        }
        err => route_taken(err),
    }
}

/// Tell a value that was sent as `null` from one that was left out.
fn sent<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchCollection {
    name: Option<String>,
    /// Refused: pages and fields name the collection by it.
    slug: Option<String>,
    singular_name: Option<String>,
    description: Option<String>,
    #[serde(default, deserialize_with = "sent")]
    route: Option<Option<String>>,
    #[serde(default, deserialize_with = "sent")]
    template_page_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "sent")]
    title_field: Option<Option<String>>,
    /// Replaces all settings.
    settings: Option<Settings>,
}

impl WireBody for PatchCollection {
    const MAX_BYTES: usize = 8 * 1024;
    fn validate(&self) -> Res<()> {
        if self.slug.is_some() {
            return Err(Fail::field("slug", "cannot be changed"));
        }
        if self.name.is_none()
            && self.singular_name.is_none()
            && self.description.is_none()
            && self.route.is_none()
            && self.template_page_id.is_none()
            && self.title_field.is_none()
            && self.settings.is_none()
        {
            return Err(parse_fail());
        }
        if let Some(name) = &self.name {
            check_name(name)?;
        }
        check_route(self.route.as_ref().and_then(Option::as_deref))
    }
}

async fn patch_collection(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
    Wire(body): Wire<PatchCollection>,
) -> Res<Json<CollectionOut>> {
    user.require(Permission::ManageSchema)?;
    check_id(&id)?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let before = collections::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut next = before.clone();
    if let Some(name) = body.name {
        next.name = name.trim().to_owned();
    }
    if let Some(name) = body.singular_name {
        next.singular_name = name.trim().to_owned();
    }
    if let Some(description) = body.description {
        next.description = description.trim().to_owned();
    }
    if let Some(route) = body.route {
        next.route = route;
    }
    if let Some(page) = body.template_page_id {
        next.template_page_id = page;
    }
    if let Some(key) = body.title_field {
        next.title_field = key;
    }
    if let Some(settings) = body.settings {
        next.settings = settings;
    }
    let mut changed = Vec::new();
    for (name, differs) in [
        ("name", before.name != next.name),
        ("singular_name", before.singular_name != next.singular_name),
        ("description", before.description != next.description),
        ("route", before.route != next.route),
        (
            "template_page_id",
            before.template_page_id != next.template_page_id,
        ),
        ("title_field", before.title_field != next.title_field),
        ("settings", before.settings != next.settings),
    ] {
        if differs {
            changed.push(name);
        }
    }
    let shown = ["route", "template_page_id", "title_field", "settings"];
    let live = changed.iter().any(|name| shown.contains(name))
        && live::has_live_items(&mut tx, &id).await?;
    if live {
        bypass
            .live(&mut tx, &user, &before.site_id, &id, "collection.update")
            .await?;
    }
    if !changed.is_empty() {
        collections::update_in(&mut tx, &next)
            .await
            .map_err(route_taken)?;
        let detail = described(&mut tx, &before, &next).await?;
        let (who, ip) = (Some(user.0.user_id.as_str()), ip.to_string());
        let event = "collection.update";
        audit::record(&mut *tx, event, who, Some(&id), Some(&ip), Some(&detail)).await?;
    }
    let out = body_of(&mut tx, &id).await?;
    tx.commit().await.map_err(DbError::from)?;
    if live {
        export_and_deploy(&state).await;
    }
    Ok(Json(out))
}

/// Add a setting that is too long to show with its values.
fn also(detail: &mut String, what: &str) {
    if !detail.is_empty() {
        detail.push_str("; ");
    }
    detail.push_str(what);
}

/// For the activity log: which settings changed, from what to what.
async fn described(
    conn: &mut sqlx::SqliteConnection,
    before: &Collection,
    after: &Collection,
) -> Res<String> {
    let mut named = Vec::new();
    for id in [&before.template_page_id, &after.template_page_id] {
        named.push(match id {
            Some(id) => pages::get_in(conn, id).await?.map(|page| page.title),
            None => None,
        });
    }
    let path = |c: &Collection| c.route.as_deref().map(address::url_path);
    let text = |value: &Option<String>| value.clone().unwrap_or_default();
    let mut detail = audit::changes(&[
        ("name", &before.name, &after.name),
        ("singular name", &before.singular_name, &after.singular_name),
        ("description", &before.description, &after.description),
        ("address", &text(&path(before)), &text(&path(after))),
        ("template", &text(&named[0]), &text(&named[1])),
        (
            "title field",
            &text(&before.title_field),
            &text(&after.title_field),
        ),
    ]);
    if before.settings != after.settings {
        also(&mut detail, "settings");
    }
    Ok(detail)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Order {
    ids: Vec<String>,
}

impl WireBody for Order {
    const MAX_BYTES: usize = 16 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn order_collections(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site_id): Path<String>,
    Wire(body): Wire<Order>,
) -> Res<StatusCode> {
    user.require(Permission::ManageSchema)?;
    require_site(&state.pool, &site_id).await?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    collections::order_in(&mut tx, &site_id, &body.ids).await?;
    tx.commit().await.map_err(DbError::from)?;
    record(&state, "collection.order", &user, ip, &site_id, "").await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Duplicate {
    name: Option<String>,
}

impl WireBody for Duplicate {
    const MAX_BYTES: usize = 1024;
    fn validate(&self) -> Res<()> {
        self.name.as_deref().map_or(Ok(()), check_name)
    }
}

/// Copy the fields and settings of a collection. Items, their address and
/// their templates belong to the original.
async fn duplicate_collection(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(body): Wire<Duplicate>,
) -> Res<(StatusCode, Json<CollectionOut>)> {
    user.require(Permission::ManageSchema)?;
    check_id(&id)?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let source = collections::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let taken = collections::slugs_in(&mut tx, &source.site_id).await?;
    let base = match &body.name {
        Some(name) => address::slug_or(name, &source.slug),
        None => source.slug.clone(),
    };
    let slug = std::iter::once(base.clone())
        .chain((2..).map(|n| address::numbered(&base, n)))
        .find(|slug| !taken.contains(slug))
        .unwrap_or_default();
    let name = match body.name {
        Some(name) => name.trim().to_owned(),
        None => {
            let mut name = format!("{} copy", source.name);
            if name.len() > MAX_NAME_LEN {
                name = source.name.clone();
            }
            name
        }
    };
    let copy = Collection {
        id: new_id(),
        name,
        slug,
        route: None,
        template_page_id: None,
        ..source
    };
    let fields: Vec<Field> = collections::list_fields_on(&mut tx, &id)
        .await?
        .into_iter()
        .map(|field| Field {
            id: new_id(),
            collection_id: copy.id.clone(),
            ..field
        })
        .collect();
    collections::create_with_fields_in(&mut tx, &copy, &fields).await?;
    let out = body_of(&mut tx, &copy.id).await?;
    tx.commit().await.map_err(DbError::from)?;
    record(&state, "collection.create", &user, ip, &copy.id, &id).await;
    Ok((StatusCode::CREATED, Json(out)))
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
    let live = live::has_live_items(&mut tx, &id).await?;
    if live {
        let site = &collection.site_id;
        bypass
            .live(&mut tx, &user, site, &id, "collection.delete")
            .await?;
    }
    live::delete_collection(&mut tx, Actor::of(&user, &ip), &id).await?;
    tx.commit().await.map_err(DbError::from)?;
    if live {
        export_and_deploy(&state).await;
    }
    Ok(StatusCode::NO_CONTENT)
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
    #[serde(default)]
    help: String,
    #[serde(default)]
    options: FieldOptions,
}

fn field_type(raw: &str) -> Res<FieldType> {
    FieldType::from_str(raw).map_err(|_| Fail::field("type", "invalid type"))
}

fn check_field(
    name: Option<&str>,
    key: Option<&str>,
    ty: Option<&str>,
    position: Option<i64>,
) -> Res<()> {
    if let Some(name) = name {
        check_name(name)?;
    }
    if let Some(key) = key {
        validate_field_key(key).map_err(|_| Fail::field("key", "invalid key"))?;
    }
    if let Some(ty) = ty {
        field_type(ty)?;
    }
    if position.is_some_and(|p| p < 0) {
        return Err(Fail::field("position", "invalid position"));
    }
    Ok(())
}

impl WireBody for CreateField {
    const MAX_BYTES: usize = 64 * 1024;
    fn validate(&self) -> Res<()> {
        check_field(
            Some(&self.name),
            self.key.as_deref(),
            self.ty.as_deref(),
            self.position,
        )
    }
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
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let listed = collections::list_fields_on(&mut tx, &id).await?;
    let key = match body.key {
        Some(key) => key,
        None => {
            let base = address::field_key(&body.name);
            let taken = |key: &str| listed.iter().any(|f| f.key == key);
            match taken(&base) {
                // The same name twice is a mistake; a name nobody can spell is not.
                true if base == "field" => (2..)
                    .map(|n| format!("{base}_{n}"))
                    .find(|key| !taken(key))
                    .unwrap_or(base),
                _ => base,
            }
        }
    };
    let position = body
        .position
        .unwrap_or_else(|| listed.last().map_or(0, |f| f.position.saturating_add(1)));
    let field = Field {
        id: new_id(),
        collection_id: id.clone(),
        name: body.name.trim().to_owned(),
        key,
        field_type: field_type(body.ty.as_deref().unwrap_or("text"))?,
        required: body.required.unwrap_or(false),
        position,
        help: body.help.trim().to_owned(),
        options: body.options,
    };
    let field = collections::create_field_in(&mut tx, field).await?;
    tx.commit().await.map_err(DbError::from)?;
    record(&state, "field.create", &user, ip, &id, &field.key).await;
    Ok((StatusCode::CREATED, Json(field.into())))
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
    help: Option<String>,
    /// Replaces all options. A new type without options starts with none.
    options: Option<FieldOptions>,
    /// Go on although values will be lost, as the refusal before said.
    #[serde(default)]
    accept_loss: bool,
}

impl WireBody for PatchField {
    const MAX_BYTES: usize = 64 * 1024;
    fn validate(&self) -> Res<()> {
        if self.name.is_none()
            && self.key.is_none()
            && self.ty.is_none()
            && self.required.is_none()
            && self.position.is_none()
            && self.help.is_none()
            && self.options.is_none()
        {
            return Err(parse_fail());
        }
        check_field(
            self.name.as_deref(),
            self.key.as_deref(),
            self.ty.as_deref(),
            self.position,
        )
    }
}

async fn patch_field(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
    Wire(body): Wire<PatchField>,
) -> Res<Json<FieldOut>> {
    user.require(Permission::ManageSchema)?;
    check_id(&id)?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let before = collections::get_field_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut next = before.clone();
    if let Some(name) = body.name {
        next.name = name.trim().to_owned();
    }
    if let Some(key) = body.key {
        next.key = key;
    }
    if let Some(ty) = &body.ty {
        next.field_type = field_type(ty)?;
        if next.field_type != before.field_type && body.options.is_none() {
            next.options = FieldOptions::default();
        }
    }
    if let Some(required) = body.required {
        next.required = required;
    }
    if let Some(position) = body.position {
        next.position = position;
    }
    if let Some(help) = body.help {
        next.help = help.trim().to_owned();
    }
    if let Some(options) = body.options {
        next.options = options;
    }
    let collection = collections::get_in(&mut tx, &before.collection_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    // The other settings only count when the next version goes live.
    let shown = before.key != next.key
        || before.field_type != next.field_type
        || before.options != next.options;
    let live = shown && live::has_live_items(&mut tx, &collection.id).await?;
    if live {
        let (site, subject) = (&collection.site_id, &collection.id);
        bypass
            .live(&mut tx, &user, site, subject, "field.update")
            .await?;
    }
    let saved = collections::update_field_in(&mut tx, &next, body.accept_loss).await?;
    let yes = |field: &Field| if field.required { "yes" } else { "no" };
    let mut detail = audit::changes(&[
        ("name", &before.name, &saved.name),
        ("key", &before.key, &saved.key),
        (
            "type",
            before.field_type.as_str(),
            saved.field_type.as_str(),
        ),
        ("required", yes(&before), yes(&saved)),
        (
            "position",
            &before.position.to_string(),
            &saved.position.to_string(),
        ),
        ("help", &before.help, &saved.help),
    ]);
    if before.options != saved.options {
        also(&mut detail, "options");
    }
    if !detail.is_empty() {
        let detail = format!("{}: {detail}", before.name);
        let (who, ip) = (Some(user.0.user_id.as_str()), ip.to_string());
        let subject = Some(collection.id.as_str());
        let event = "field.update";
        audit::record(&mut *tx, event, who, subject, Some(&ip), Some(&detail)).await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    if live {
        export_and_deploy(&state).await;
    }
    Ok(Json(saved.into()))
}

async fn order_fields(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(body): Wire<Order>,
) -> Res<Json<CollectionOut>> {
    user.require(Permission::ManageSchema)?;
    require_collection(&state.pool, &id).await?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    collections::order_fields_in(&mut tx, &id, &body.ids).await?;
    let out = body_of(&mut tx, &id).await?;
    tx.commit().await.map_err(DbError::from)?;
    record(&state, "field.order", &user, ip, &id, "").await;
    Ok(Json(out))
}

async fn delete_field(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    user.require(Permission::ManageSchema)?;
    check_id(&id)?;
    let ip = ip.to_string();
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let field = collections::get_field_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let collection = collections::get_in(&mut tx, &field.collection_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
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
        export_and_deploy(&state).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn list_templates(State(state): State<AppState>, Path(id): Path<String>) -> Res<Json<Value>> {
    let collection = require_collection(&state.pool, &id).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let templates = pages::templates_in(&mut conn, &collection.site_id, Some(&id)).await?;
    let templates: Vec<Value> = templates
        .into_iter()
        .map(|t| {
            let assigned = collection.template_page_id.as_ref() == Some(&t.id);
            let mut out = json!(t);
            out["assigned"] = json!(assigned);
            out
        })
        .collect();
    Ok(Json(json!({ "templates": templates })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateTemplate {
    title: Option<String>,
    /// Start from the design of this page or template instead of a plain layout.
    copy_of: Option<String>,
}

impl WireBody for CreateTemplate {
    const MAX_BYTES: usize = 1024;
    fn validate(&self) -> Res<()> {
        self.title.as_deref().map_or(Ok(()), check_name)
    }
}

/// A new template. The first one of a collection lays out its items at once.
async fn create_template(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(body): Wire<CreateTemplate>,
) -> Res<(StatusCode, Json<EditorPage>)> {
    user.require(Permission::ManageSchema)?;
    check_id(&id)?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let collection = collections::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let (tree, mut seo) = match &body.copy_of {
        Some(source) => {
            check_id(source)?;
            let page = pages::get_in_site(&mut tx, &collection.site_id, source)
                .await?
                .ok_or_else(|| Fail::field("copy_of", "There is no such page."))?;
            let mut page = page.with_new_ids();
            // The old addresses lead to the page they came from.
            page.seo.remove("gesso_redirects");
            (page.tree, page.seo)
        }
        None => {
            let fields = collections::list_fields_on(&mut tx, &id).await?;
            plain_layout(&collection, &fields)
        }
    };
    seo.remove("canonical");
    let title = match body.title {
        Some(title) => title.trim().to_owned(),
        None => {
            let mut name = collection.singular().to_owned();
            if let Some(first) = name.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            format!("{name} page")
        }
    };
    let page = Page {
        id: new_id(),
        site_id: collection.site_id.clone(),
        slug: String::new(),
        title,
        tree,
        seo,
        updated_at: 0,
    };
    let page = pages::create_template_in(&mut tx, &id, page).await?;
    let (who, ip) = (Some(user.0.user_id.as_str()), ip.to_string());
    let event = "template.create";
    audit::record(&mut *tx, event, who, Some(&page.id), Some(&ip), Some(&id)).await?;
    tx.commit().await.map_err(DbError::from)?;
    let page = load_editor_by_id(&state.pool, &page.id).await?;
    Ok((StatusCode::CREATED, Json(page)))
}

/// A page that shows every field with something to read or look at, in order.
fn plain_layout(collection: &Collection, fields: &[Field]) -> (Node, Map<String, Value>) {
    let mut extras = NodeExtras::new();
    let mut style = Map::new();
    let bound = |field: Option<&str>, props: &[(&str, &str)]| Binding {
        collection: collection.slug.clone(),
        field: field.map(str::to_owned),
        props: props
            .iter()
            .map(|(name, key)| ((*name).to_owned(), (*key).to_owned()))
            .collect(),
        ..Binding::default()
    };
    let node = |kind: &str, binding| Node {
        id: new_id(),
        kind: kind.into(),
        style: Map::new(),
        text: None,
        binding,
        children: Vec::new(),
    };
    let heading = node("heading", Some(bound(Some("$title"), &[])));
    extras.insert(
        heading.id.clone(),
        Map::from_iter([("level".to_owned(), json!(1))]),
    );
    let mut children = vec![heading];
    for field in fields {
        if collection.title_field.as_ref() == Some(&field.key) {
            continue;
        }
        let key = field.key.as_str();
        let child = match field.field_type {
            FieldType::Image => {
                let mut image = node(
                    "image",
                    Some(bound(None, &[("src", key), ("alt", "$title")])),
                );
                image.style.insert("max-width".into(), json!("100%"));
                image
            }
            FieldType::Text
            | FieldType::LongText
            | FieldType::RichText
            | FieldType::Number
            | FieldType::Date
            | FieldType::DateTime
            | FieldType::Select
            | FieldType::Reference => node("text", Some(bound(Some(key), &[]))),
            FieldType::Url | FieldType::Email => {
                let mut link = node("link", Some(bound(None, &[("href", key)])));
                link.text = Some(field.name.clone());
                link
            }
            _ => continue,
        };
        children.push(child);
    }
    style.insert("padding".into(), json!("64px 24px"));
    let mut inner = node("container", None);
    inner.style.insert("max-width".into(), json!("720px"));
    inner.style.insert("margin".into(), json!("0 auto"));
    inner.children = children;
    let mut root = node("section", None);
    root.style = style;
    root.children = vec![inner];
    let mut seo = Map::new();
    extras_into_seo(&mut seo, &extras);
    (root, seo)
}
