//! Collections in the editor: their settings, their fields and the templates
//! that lay out their items.

use super::editor_routes::{check_id, record, require_collection, require_site};
use super::kits::Language;
use super::live::{self, Actor};
use super::{first_pages, kits};
use crate::auth::{AuthUser, Part};
use crate::http::wire::{no_such_type, parse_fail, Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::import::{load_editor_by_id, EditorPage};
use crate::policy::Bypass;
use crate::publish::owe_if;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post, put};
use axum::{Extension, Json, Router};
use gesso_core::content::{
    address, new_id, validate_field_key, validate_route, validate_slug, Collection, Field,
    FieldOptions, FieldType, Page, Settings, SortKey, MAX_NAME_LEN,
};
use gesso_core::roles::Permission;
use gesso_db::{approvals, audit, collections, locations, pages, pending, translations, DbError};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};
use sqlx::{Connection, SqliteConnection};
use std::collections::HashMap;
use std::str::FromStr;

mod asked;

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
        .route("/sites/{site_id}/templates", get(site_templates))
}

#[derive(Serialize)]
pub(crate) struct FieldOut {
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
    /// Whether somebody who works on a part of the site can add entries here.
    /// Absent for everybody else. `false` for all where only head office adds
    /// entries.
    #[serde(skip_serializing_if = "Option::is_none")]
    adds: Option<bool>,
    /// Something of it is in the part of the site that whoever asks works on.
    /// Only there when it is not.
    #[serde(skip_serializing_if = "Clone::clone")]
    mine: bool,
    /// While the add-on for locations is on: this content type has the
    /// locations, or locations offer from it.
    #[serde(skip_serializing_if = "Option::is_none")]
    chain: Option<&'static str>,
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
        adds: None,
        mine: true,
        chain: None,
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
    let mut one = [out(collection, fields, counts)];
    know(conn, &one[0].site_id.clone(), &mut one).await?;
    let [one] = one;
    Ok(one)
}

/// What add-ons say about collections of a site: what they are for its
/// locations, and which of them get their entries from head office only.
async fn know(
    conn: &mut sqlx::SqliteConnection,
    site: &str,
    all: &mut [CollectionOut],
) -> Result<(), DbError> {
    let mut chain: HashMap<String, &str> = HashMap::new();
    if locations::on_in(conn, site).await? {
        if let Some((of, _)) = locations::site_in(conn, site).await? {
            let lists = locations::lists_in(conn, site).await?;
            chain.extend(lists.into_iter().map(|l| (l.collection, l.kind.as_str())));
            chain.insert(of, "locations");
        }
    }
    let closed = gesso_db::brand::home::closed_in(conn, site).await?;
    for one in all {
        one.chain = chain.get(&one.id).copied();
        if closed.contains(&one.id) {
            one.adds = Some(false);
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct CollectionsBody {
    collections: Vec<CollectionOut>,
}

async fn list_collections(
    State(state): State<AppState>,
    Part(reach): Part,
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
    let counts = collections::counts_within(&mut tx, &site_id, &reach).await?;
    let mut collections: Vec<CollectionOut> = listed
        .into_iter()
        .map(|c| {
            let fields = fields.remove(&c.id).unwrap_or_default();
            let counts = counts.get(&c.id).copied().unwrap_or_default();
            let (has, touches) = (reach.has_collection(&c.id), reach.touches_collection(&c.id));
            let mut out = out(c, fields, counts);
            out.adds = reach.is_limited().then_some(has);
            out.mine = !reach.is_limited() || touches;
            out
        })
        .collect();
    know(&mut tx, &site_id, &mut collections).await?;
    Ok(Json(CollectionsBody { collections }))
}

async fn get_collection(
    State(state): State<AppState>,
    Part(reach): Part,
    Path(id): Path<String>,
) -> Res<Json<CollectionOut>> {
    check_id(&id)?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let mut body = body_of(&mut tx, &id).await?;
    if reach.is_limited() {
        let counts = collections::counts_within(&mut tx, &body.site_id, &reach).await?;
        (body.items, body.live) = counts.get(&id).copied().unwrap_or_default();
        let is_closed = body.adds == Some(false);
        body.adds = Some(!is_closed && reach.has_collection(&id));
        body.mine = reach.touches_collection(&id);
    }
    Ok(Json(body))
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
    /// Also make the design of its pages and a page that lists them. The list
    /// is a draft that is offered when the first item is published.
    #[serde(default)]
    pages: bool,
    /// The language of the names that the kit gives, such as `es`. English
    /// without one.
    language: Option<String>,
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

pub(super) fn check_name(name: &str) -> Res<()> {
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

/// The folder of a language holds everything in it, so no collection has it.
async fn apart_from_languages(
    conn: &mut sqlx::SqliteConnection,
    collection: &Collection,
) -> Res<()> {
    let Some(route) = &collection.route else {
        return Ok(());
    };
    let all = translations::languages_in(conn, &collection.site_id).await?;
    let lang = all.at(route);
    match lang == all.main() {
        true => Ok(()),
        false => Err(Fail::field(
            "route",
            format!("The pages in {} have this address.", all.name(lang)),
        )),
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
    let mut tx = user.begin(&state.pool).await?;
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
    let (kit, with_pages) = (body.kit.as_deref(), body.pages);
    let language = Language::of(body.language.as_deref());
    let (fields, related) = match kit.and_then(|kit| kits::find(kit, language)) {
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
        None => (simple_fields(kit, &id, language)?, Vec::new()),
    };
    apart_from_languages(&mut tx, &collection).await?;
    // Only an address that nobody asked for gives way to another.
    match body.route {
        None => kits::create_in(&mut tx, &mut collection, &fields).await,
        Some(_) => collections::create_with_fields_in(&mut tx, &collection, &fields).await,
    }
    .map_err(slug_taken)?;
    let ip = ip.to_string();
    // A feed is there before its first item.
    let visible = collection.feed_route().is_some();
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
    if with_pages {
        let (actor, id) = (Actor::of(&user, &ip), &collection.id);
        let publish = user.can(Permission::Publish);
        let of = (id.as_str(), &related[..], language);
        first_pages::create_in(&mut tx, &state, actor, of, publish, user.design()).await?;
    }
    let body = body_of(&mut tx, &collection.id).await?;
    let owed = owe_if(&state, with_pages || visible);
    tx.commit().await.map_err(DbError::from)?;
    if with_pages {
        crate::webhooks::wake(&state);
    }
    owed.pay().await;
    Ok((StatusCode::CREATED, Json(body)))
}

/// A title, and the fields of the kits that were there first.
fn simple_fields(kit: Option<&str>, collection_id: &str, language: Language) -> Res<Vec<Field>> {
    let title = Field {
        id: new_id(),
        collection_id: collection_id.to_owned(),
        name: language.say("Title").into(),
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
            ApiError::conflict("A content type with this address already exists.").into()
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
pub(crate) struct PatchCollection {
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
    settings: Option<PatchSettings>,
}

/// Those that were left out stay as they are, so that two people who change
/// different ones both keep their change.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchSettings {
    sort: Option<Vec<SortKey>>,
    feed: Option<bool>,
    feed_full: Option<bool>,
    seo: Option<PatchSeo>,
    public_api: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchSeo {
    #[serde(default, deserialize_with = "sent")]
    title: Option<Option<String>>,
    #[serde(default, deserialize_with = "sent")]
    description: Option<Option<String>>,
    #[serde(default, deserialize_with = "sent")]
    image: Option<Option<String>>,
}

impl PatchSettings {
    fn onto(self, stored: &mut Settings) {
        fn put<T>(slot: &mut T, sent: Option<T>) {
            if let Some(value) = sent {
                *slot = value;
            }
        }
        put(&mut stored.sort, self.sort);
        put(&mut stored.feed, self.feed);
        put(&mut stored.feed_full, self.feed_full);
        put(&mut stored.public_api, self.public_api);
        if let Some(seo) = self.seo {
            put(&mut stored.seo.title, seo.title);
            put(&mut stored.seo.description, seo.description);
            put(&mut stored.seo.image, seo.image);
        }
    }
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
    let mut tx = user.begin(&state.pool).await?;
    let before = collections::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let ip = ip.to_string();
    let shown = live::Shown::of(&mut tx, &id).await?;
    let (by, event) = ((&user, &bypass), "collection.update");
    patch_in(&mut tx, Actor::of(&user, &ip), &before, body).await?;
    let visible = shown.changed(&mut tx, by, &before, event).await?;
    let out = body_of(&mut tx, &id).await?;
    let owed = owe_if(&state, visible);
    tx.commit().await.map_err(DbError::from)?;
    owed.pay().await;
    Ok(Json(out))
}

async fn patch_in(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    before: &Collection,
    body: PatchCollection,
) -> Res<()> {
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
        apart_from_languages(conn, &next).await?;
    }
    if let Some(page) = body.template_page_id {
        next.template_page_id = page;
    }
    if let Some(key) = body.title_field {
        next.title_field = key;
    }
    if let Some(settings) = body.settings {
        settings.onto(&mut next.settings);
    }
    if next == *before {
        return Ok(());
    }
    collections::update_in(conn, &next)
        .await
        .map_err(route_taken)?;
    let detail = described(conn, before, &next).await?;
    let (who, about) = (Some(actor.user), Some(before.id.as_str()));
    let event = "collection.update";
    audit::record(conn, event, who, about, actor.ip, Some(&detail)).await?;
    Ok(())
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
pub(crate) struct Order {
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
    let mut tx = user.begin(&state.pool).await?;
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
    let mut tx = user.begin(&state.pool).await?;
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
    let mut tx = user.begin(&state.pool).await?;
    let collection = collections::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    live::check_unused(&mut tx, &collection).await?;
    let shown = live::Shown::of(&mut tx, &id).await?;
    live::delete_collection(&mut tx, Actor::of(&user, &ip), &id).await?;
    let by = (&user, &bypass);
    let visible = shown
        .changed(&mut tx, by, &collection, "collection.delete")
        .await?;
    let owed = owe_if(&state, visible);
    tx.commit().await.map_err(DbError::from)?;
    owed.pay().await;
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
    FieldType::from_str(raw).map_err(|_| Fail::field("type", no_such_type()))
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
    let mut tx = user.begin(&state.pool).await?;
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
pub(crate) struct PatchField {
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
    let mut tx = user.begin(&state.pool).await?;
    let before = collections::get_field_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let collection = collections::get_in(&mut tx, &before.collection_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let shown = live::Shown::of(&mut tx, &collection.id).await?;
    let ip = ip.to_string();
    let saved = patch_field_in(&mut tx, Actor::of(&user, &ip), &before, body).await?;
    let by = (&user, &bypass);
    let visible = shown
        .changed(&mut tx, by, &collection, "field.update")
        .await?;
    let owed = owe_if(&state, visible);
    tx.commit().await.map_err(DbError::from)?;
    owed.pay().await;
    Ok(Json(saved.into()))
}

impl PatchField {
    /// The field as it will be.
    fn onto(&self, before: &Field) -> Res<Field> {
        let mut next = before.clone();
        if let Some(name) = &self.name {
            next.name = name.trim().to_owned();
        }
        if let Some(key) = &self.key {
            next.key.clone_from(key);
        }
        if let Some(ty) = &self.ty {
            next.field_type = field_type(ty)?;
            if next.field_type != before.field_type && self.options.is_none() {
                next.options = FieldOptions::default();
            }
        }
        if let Some(required) = self.required {
            next.required = required;
        }
        if let Some(position) = self.position {
            next.position = position;
        }
        if let Some(help) = &self.help {
            next.help = help.trim().to_owned();
        }
        if let Some(options) = &self.options {
            next.options = options.clone();
        }
        Ok(next)
    }
}

async fn patch_field_in(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    before: &Field,
    body: PatchField,
) -> Res<Field> {
    let next = body.onto(before)?;
    let saved = collections::update_field_in(conn, &next, body.accept_loss).await?;
    let yes = |field: &Field| if field.required { "yes" } else { "no" };
    let mut detail = audit::changes(&[
        ("name", &before.name, &saved.name),
        ("key", &before.key, &saved.key),
        (
            "type",
            before.field_type.as_str(),
            saved.field_type.as_str(),
        ),
        ("required", yes(before), yes(&saved)),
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
        let (who, about) = (Some(actor.user), Some(before.collection_id.as_str()));
        let event = "field.update";
        audit::record(conn, event, who, about, actor.ip, Some(&detail)).await?;
    }
    Ok(saved)
}

async fn order_fields(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
    Wire(body): Wire<Order>,
) -> Res<Json<CollectionOut>> {
    user.require(Permission::ManageSchema)?;
    let collection = require_collection(&state.pool, &id).await?;
    let mut tx = user.begin(&state.pool).await?;
    let shown = live::Shown::of(&mut tx, &id).await?;
    collections::order_fields_in(&mut tx, &id, &body.ids).await?;
    let by = (&user, &bypass);
    let visible = shown
        .changed(&mut tx, by, &collection, "field.order")
        .await?;
    let out = body_of(&mut tx, &id).await?;
    let owed = owe_if(&state, visible);
    tx.commit().await.map_err(DbError::from)?;
    owed.pay().await;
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
    // To its end, also when the browser that asked for it is closed.
    let work = tokio::spawn(async move {
        let ip = ip.to_string();
        remove_field(&state, (&user, &bypass), Actor::of(&user, &ip), &id).await
    });
    work.await.map_err(|_| ApiError::internal())??;
    Ok(StatusCode::NO_CONTENT)
}

/// Take the values of a field out of the items, then the field. With thousands
/// of items that takes seconds, so others can write after each piece, and every
/// piece asks again whether the field may go. Where one piece is enough, all of
/// it is one transaction.
async fn remove_field(
    state: &AppState,
    by: (&AuthUser, &Bypass),
    actor: Actor<'_>,
    id: &str,
) -> Res<()> {
    let mut stored = 0;
    let done = remove_pieces(state, by, actor, id, &mut stored).await;
    done.map_err(|fail| match stored {
        0 => fail,
        items => half_done(fail, items),
    })
}

/// `stored` is how many items have lost their value for good.
async fn remove_pieces(
    state: &AppState,
    by: (&AuthUser, &Bypass),
    actor: Actor<'_>,
    id: &str,
    stored: &mut usize,
) -> Res<()> {
    let owed = owe_if(state, false);
    let mut tx = by.0.begin(&state.pool).await?;
    let (mut after, mut items) = (String::new(), 0);
    let (mut noted, mut begun) = (false, None);
    loop {
        let collection = collection_of(&mut tx, id).await?;
        let shown = live::Shown::of(&mut tx, &collection.id).await?;
        let mut trial = tx.begin().await.map_err(DbError::from)?;
        let field = collections::forget_field_in(&mut trial, id).await?;
        let visible = shown.differs(&mut trial, &collection).await?;
        trial.rollback().await.map_err(DbError::from)?;
        if visible {
            owed.note();
            shown
                .admit(&mut tx, by, &collection, "field.delete", &mut noted)
                .await?;
        }
        let more = loop {
            let emptied = collections::empty_field_part_in(&mut tx, &field, &mut after).await?;
            items += emptied;
            if emptied == 0 || tx.is_long() {
                break emptied > 0;
            }
        };
        if !more {
            break;
        }
        begun = Some(live::field_part(&mut tx, actor, &field, begun, items).await?);
        tx.commit().await.map_err(DbError::from)?;
        *stored = items;
        tx = loop {
            // Half of the work is stored, so this waits as long as it takes.
            match by.0.begin(&state.pool).await {
                Err(DbError::Busy) => {}
                next => break next?,
            }
        };
        state.switch.still_open()?;
    }
    live::end_field(&mut tx, actor, id, begun).await?;
    tx.commit().await.map_err(DbError::from)?;
    owed.pay().await;
    Ok(())
}

/// The answer when a later piece is refused, whatever it was refused for. It
/// has a code of its own, because the same again may now be asked for another
/// way, and only this says what is gone.
fn half_done(fail: Fail, items: usize) -> Fail {
    let why = match &fail {
        // Somebody else was faster.
        Fail::Api(e) if e.body().0 == StatusCode::NOT_FOUND => return fail,
        Fail::Api(e) if e.body().0.is_client_error() => e.message(),
        Fail::Api(e) if e.message() == ApiError::read_only().message() => e.message(),
        Fail::Field { message, .. } => message,
        Fail::Body(_, body) => body["message"].as_str().unwrap_or_default(),
        Fail::Api(_) => "The server could not go on.",
    };
    let gone = audit::counted(items, "item");
    let message = format!(
        "{why} The values of {gone} are deleted already, and the field is still there. Delete it again to finish."
    );
    let body = json!({ "error": "half_done", "message": message, "items": items });
    Fail::Body(StatusCode::CONFLICT, Box::new(body))
}

async fn collection_of(conn: &mut SqliteConnection, id: &str) -> Res<Collection> {
    let field = collections::get_field_in(conn, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let collection = collections::get_in(conn, &field.collection_id).await?;
    Ok(collection.ok_or_else(ApiError::not_found)?)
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

/// Every template of a site with the collection it is for, for the library.
async fn site_templates(
    State(state): State<AppState>,
    Path(site_id): Path<String>,
) -> Res<Json<Value>> {
    require_site(&state.pool, &site_id).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let all = collections::list_in(&mut conn, &site_id).await?;
    let templates = pages::templates_in(&mut conn, &site_id, None).await?;
    let templates: Vec<Value> = templates
        .into_iter()
        .filter_map(|t| {
            let collection = all.iter().find(|c| c.id == t.collection_id)?;
            let mut out = json!(t);
            out["assigned"] = json!(collection.template_page_id.as_ref() == Some(&t.id));
            out["collection"] = json!({ "name": collection.name, "route": collection.route });
            Some(out)
        })
        .collect();
    Ok(Json(json!({ "templates": templates })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateTemplate {
    title: Option<String>,
    /// The language of the title it gets without one, such as `es`.
    language: Option<String>,
    /// Start from the design of this page or template instead of one made from
    /// the fields.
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
    let mut tx = user.begin(&state.pool).await?;
    let collection = collections::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut copy = None;
    let (tree, mut seo) = match &body.copy_of {
        Some(source) => {
            check_id(source)?;
            let page = pages::get_in_site(&mut tx, &collection.site_id, source)
                .await?
                .ok_or_else(|| Fail::field("copy_of", "There is no such page."))?;
            let blocks = page.tree.clone();
            let mut page = page.with_new_ids();
            let mut ids = pending::ids_of_copy(&blocks, &page.tree);
            ids.insert(String::new(), String::new());
            copy = Some((gesso_core::content::Target::page(source), ids));
            // The old addresses lead to the page they came from.
            page.seo.remove("gesso_redirects");
            (page.tree, page.seo)
        }
        None => {
            let page = first_pages::from_fields(&mut tx, &collection).await?;
            (page.tree, page.seo)
        }
    };
    seo.remove("canonical");
    let title = match body.title {
        Some(title) => title.trim().to_owned(),
        None => first_pages::template_title(&collection, Language::of(body.language.as_deref())),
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
    let page = pages::create_template_in(&mut tx, &id, page, user.design()).await?;
    let (made, me) = (gesso_core::content::Target::page(&page.id), &user.0.user_id);
    approvals::note_editor(&mut tx, &made, me).await?;
    // Whose text it holds that nobody has published: theirs in the copy too.
    if let Some((source, ids)) = copy {
        pending::made_from_in(&mut tx, &made, me, Some(&source), &ids).await?;
    }
    let (who, ip) = (Some(user.0.user_id.as_str()), ip.to_string());
    let event = "template.create";
    audit::record(&mut *tx, event, who, Some(&page.id), Some(&ip), Some(&id)).await?;
    tx.commit().await.map_err(DbError::from)?;
    let page = load_editor_by_id(&state.pool, &page.id).await?;
    Ok((StatusCode::CREATED, Json(page)))
}
