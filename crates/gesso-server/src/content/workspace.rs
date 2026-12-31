//! What the content workspace asks for beside the collections and items
//! themselves: kits to start from, the address an
//! item could have, its neighbours in a list, a list as CSV, and saved views.

use super::editor_routes::{check_id, require_collection};
use super::items::RowsQuery;
use super::kits::{self, Language};
use crate::auth::{AuthUser, Part};
use crate::forms::csv::escape_cell;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp, Turn};
use crate::media::handlers;
use axum::body::{Body, Bytes};
use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch};
use axum::{Extension, Json, Router};
use gesso_core::content::{
    address, validate_id, value, Collection, Field, FieldType, Filter, SortKey, Target,
    MAX_NAME_LEN,
};
use gesso_core::languages;
use gesso_core::names;
use gesso_core::reach::Reach;
use gesso_core::roles::Permission;
use gesso_db::listing::{self, Choice, Listed};
use gesso_db::views::{self, View};
use gesso_db::{audit, collections, items, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeSet, HashMap};
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/kits", get(list_kits))
        .route("/collections/{id}/address", get(check_address))
        .route("/collections/{id}/place", get(place))
        .route("/collections/{id}/items.csv", get(export))
}

pub(super) fn view_routes() -> Router<AppState> {
    Router::new()
        .route("/collections/{id}/views", get(list_views).post(create_view))
        .route("/views/{id}", patch(update_view).delete(delete_view))
}

#[derive(Deserialize)]
struct KitsQuery {
    language: Option<String>,
}

async fn list_kits(Query(query): Query<KitsQuery>) -> Json<Value> {
    let language = Language::of(query.language.as_deref());
    Json(json!({ "kits": kits::all(language) }))
}

#[derive(Deserialize)]
struct AddressQuery {
    /// A title, or an address as somebody types it.
    #[serde(default)]
    text: String,
    /// The item that will have it. Its own address is not in its way.
    item: Option<String>,
}

#[derive(Serialize)]
struct AddressBody {
    /// How the text is spelled in an address. May be taken.
    wanted: String,
    /// What is wrong with it, as a sentence.
    problem: Option<String>,
    /// The same with a number behind it when it is taken.
    slug: String,
    /// The whole address of `slug`. `null` when items have no pages.
    path: Option<String>,
}

/// The address an item can have for a title or for what is typed.
async fn check_address(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<AddressQuery>,
) -> Res<Json<AddressBody>> {
    check_id(&id)?;
    if q.text.len() > 1024 {
        return Err(Fail::field("text", "too long"));
    }
    let item = match q.item.as_deref().filter(|id| !id.is_empty()) {
        Some(id) => {
            check_id(id)?;
            Some(Target::item(id))
        }
        None => None,
    };
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let collection = collections::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let fallback = match collection.singular_name.as_str() {
        "" => "item",
        name => name,
    };
    // An item in another language stays in its folder, whatever its title is.
    let slug = match &item {
        Some(item) => items::slug_of_in(&mut tx, &item.id).await?,
        None => None,
    };
    let folder = slug.as_deref().and_then(|slug| languages::split(slug).0);
    let wanted = match folder {
        Some(folder) => {
            let text = q.text.trim().trim_start_matches('/');
            let text = text
                .strip_prefix(folder)
                .filter(|rest| rest.starts_with('/'));
            let own = address::slug_or(text.unwrap_or(&q.text), fallback);
            format!("{folder}/{own}")
        }
        None => address::slug_or(&q.text, fallback),
    };
    let mut problem = None;
    let mut numbers = address::Numbers::default();
    while let Some(slug) = numbers.next(&wanted) {
        let found = items::slug_in_the_way(&mut tx, &collection, &slug, item.as_ref()).await?;
        let found = found.filter(|found| !(found.kind == "item" && found.trashed));
        numbers.tried(found.is_none());
        if let Some(found) = found {
            problem.get_or_insert_with(|| found.message());
        }
    }
    // Without a free one the person sees what is in the way.
    let slug = numbers.found(&wanted).unwrap_or_else(|| wanted.clone());
    Ok(Json(AddressBody {
        path: collection.path_of(&slug).map(|p| address::url_path(&p)),
        wanted,
        problem,
        slug,
    }))
}

/// A list as the table shows it, without the page of it.
struct List {
    collection: Collection,
    fields: Vec<Field>,
    filters: Vec<Filter>,
    state: Option<listing::State>,
    sort: Option<SortKey>,
    text: String,
    reach: Reach,
}

impl List {
    async fn read(conn: &mut SqliteConnection, id: &str, q: &RowsQuery, reach: Reach) -> Res<Self> {
        check_id(id)?;
        Ok(Self {
            collection: collections::get_in(conn, id)
                .await?
                .ok_or_else(ApiError::not_found)?,
            fields: collections::list_fields_on(conn, id).await?,
            filters: q.filters()?,
            state: q.state()?,
            sort: q.sort(),
            text: q.q.clone(),
            reach,
        })
    }

    fn query(&self) -> listing::Query<'_> {
        listing::Query {
            collection_id: &self.collection.id,
            state: self.state,
            text: &self.text,
            filters: &self.filters,
            sort: self.sort.clone(),
            after: None,
            offset: 0,
            limit: listing::MAX_LIMIT,
            want: listing::Want::Whole,
            reach: self.reach.clone(),
            among: None,
        }
    }

    /// What is left of these ids of the list. They were in it when the export
    /// began, so nobody looks for the words and filters again.
    fn some<'a>(&'a self, ids: &'a [String]) -> listing::Query<'a> {
        let trash = listing::State::Trashed;
        listing::Query {
            state: self.state.filter(|state| *state == trash),
            text: "",
            filters: &[],
            among: Some(ids),
            ..self.query()
        }
    }
}

#[derive(Serialize)]
struct PlaceBody {
    /// Counted from 1. 0 when the item is not in this list.
    number: i64,
    total: i64,
    previous: Option<Choice>,
    next: Option<Choice>,
}

/// Where `?item=` stands in a list, and which items are before and after it.
async fn place(
    State(state): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Path(id): Path<String>,
    Query(q): Query<RowsQuery>,
) -> Res<Json<PlaceBody>> {
    let item = q.item.as_deref().unwrap_or_default();
    validate_id(item).map_err(|_| Fail::field("item", "invalid id"))?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let list = List::read(&mut tx, &id, &q, reach).await?;
    let found = listing::place_in(&mut tx, &list.query(), &list.fields, item).await?;
    let Some(found) = found else {
        return Ok(Json(PlaceBody {
            number: 0,
            total: 0,
            previous: None,
            next: None,
        }));
    };
    let ids: Vec<String> = found.previous.iter().chain(&found.next).cloned().collect();
    let named = listing::choices_in(&mut tx, &list.collection.site_id, &ids, &list.reach).await?;
    let name = |id: Option<String>| named.iter().find(|c| Some(&c.id) == id.as_ref()).cloned();
    Ok(Json(PlaceBody {
        number: found.number,
        total: found.total,
        previous: name(found.previous),
        next: name(found.next),
    }))
}

/// A whole list with every field, sent while it is read.
async fn export(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Query(q): Query<RowsQuery>,
) -> Res<Response> {
    let (list, ids) = {
        let _turn = state.heavy.turn(&user.0.user_id).await;
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        let list = List::read(&mut conn, &id, &q, user.0.reach()).await?;
        // A filter that does not work is an answer, not half a file.
        let ids = listing::ids_in(&mut conn, &list.query(), &list.fields).await?;
        drop(conn);
        let ip = ip.to_string();
        let detail = format!("{} items", ids.len());
        audit::record(
            &mut *gesso_db::turn(&state.pool).await?,
            "item.export",
            Some(&user.0.user_id),
            Some(&id),
            Some(&ip),
            Some(&detail),
        )
        .await?;
        (list, ids)
    };
    let name = format!("attachment; filename=\"{}.csv\"", list.collection.slug);
    let (send, rows) = mpsc::channel::<Result<Bytes, std::io::Error>>(2);
    tokio::spawn(async move {
        if let Err(error) = write_csv(&state, &user.0.user_id, &list, &ids, &send).await {
            tracing::error!(%error, "item export failed");
            // The browser then says that the download failed.
            let _ = send.send(Err(std::io::Error::other("export failed"))).await;
        }
    });
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
            (header::CONTENT_DISPOSITION, name),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        Body::from_stream(ReceiverStream::new(rows)),
    )
        .into_response())
}

fn line(cells: impl IntoIterator<Item = String>) -> String {
    let cells: Vec<String> = cells.into_iter().map(|cell| escape_cell(&cell)).collect();
    cells.join(",") + "\r\n"
}

async fn write_csv(
    state: &AppState,
    user: &str,
    list: &List,
    ids: &[String],
    send: &mpsc::Sender<Result<Bytes, std::io::Error>>,
) -> Result<(), DbError> {
    let names = list.fields.iter().map(|f| f.name.clone());
    let own = [
        "Address",
        "Status",
        "Publication date",
        "Last edited",
        "Created by",
    ];
    // Spreadsheets take a file without this mark for an old encoding.
    let head = "\u{feff}".to_owned() + &line(names.chain(own.map(str::to_owned)));
    if send.send(Ok(head.into())).await.is_err() {
        return Ok(());
    }
    for some in ids.chunks(listing::MAX_LIMIT as usize) {
        let mut left = some.to_vec();
        while !left.is_empty() {
            let mut out = String::new();
            {
                // For each page anew: a slow download must not hold up others.
                let _turn = state.heavy.turn(user).await;
                let mut conn = state.pool.acquire().await?;
                let page = listing::list_in(&mut conn, &list.some(&left), &list.fields).await?;
                let shown = Shown::read(&mut conn, list, &page.items).await?;
                for row in &page.items {
                    out.push_str(&shown.line(list, row));
                }
                // Of long items not all have room on one page.
                match page.next {
                    Some(_) => left.retain(|id| page.items.iter().all(|row| row.item.id != *id)),
                    None => left.clear(),
                }
            }
            // Whoever asked has left.
            if send.send(Ok(out.into())).await.is_err() {
                return Ok(());
            }
        }
    }
    Ok(())
}

/// What the ids in some rows stand for.
struct Shown {
    items: HashMap<String, String>,
    files: HashMap<String, String>,
}

impl Shown {
    async fn read(
        conn: &mut SqliteConnection,
        list: &List,
        rows: &[Listed],
    ) -> Result<Self, DbError> {
        let data = || rows.iter().map(|row| &row.item.data);
        let links = data().flat_map(|data| value::references(&list.fields, data));
        let ids: BTreeSet<String> = links.map(|link| link.id.to_owned()).collect();
        let ids: Vec<String> = ids.into_iter().collect();
        let files = data().flat_map(|data| value::files(&list.fields, data));
        let files: BTreeSet<String> = files.map(|link| link.id.to_owned()).collect();
        Ok(Self {
            items: listing::choices_in(conn, &list.collection.site_id, &ids, &list.reach)
                .await?
                .into_iter()
                .map(|choice| (choice.id, choice.title))
                .collect(),
            files: handlers::named_in(conn, &files)
                .await?
                .into_iter()
                .map(|file| (file.id.clone(), file.src().to_owned()))
                .collect(),
        })
    }

    fn line(&self, list: &List, row: &Listed) -> String {
        let item = &row.item;
        let day = |ms: i64| value::utc_from_ms(ms);
        let fields = list.fields.iter().map(|f| self.cell(f, &item.data));
        let path = list.collection.path_of(&item.slug);
        let own = [
            path.map_or_else(|| item.slug.clone(), |path| address::url_path(&path)),
            row.state.clone(),
            item.live
                .as_ref()
                .map_or_else(String::new, |live| day(live.first_published_at)),
            day(item.updated_at),
            row.author.clone().unwrap_or_default(),
        ];
        line(fields.chain(own))
    }

    fn cell(&self, field: &Field, data: &Map<String, Value>) -> String {
        let value = data.get(&field.key).unwrap_or(&Value::Null);
        let name = |value: &Value| -> String {
            let id = match value {
                Value::String(s) => s,
                other => return other.to_string(),
            };
            let named = match field.field_type {
                ty if ty.refers() => self.items.get(id),
                FieldType::Image | FieldType::Gallery | FieldType::File => self.files.get(id),
                _ => None,
            };
            named.unwrap_or(id).clone()
        };
        match value {
            Value::Null => String::new(),
            Value::Array(list)
                if !matches!(field.field_type, FieldType::Repeater | FieldType::Json) =>
            {
                list.iter().map(name).collect::<Vec<_>>().join(", ")
            }
            value => name(value),
        }
    }
}

/// Longest query of a view, which holds filters and names of columns.
const MAX_QUERY: usize = 8 * 1024;
const QUERY_KEYS: [&str; 5] = ["q", "state", "sort", "filter", "columns"];

#[derive(Serialize)]
struct ViewOut {
    id: String,
    name: String,
    shared: bool,
    /// The person who asks made it.
    mine: bool,
    query: Map<String, Value>,
}

fn out(view: View, user: &str) -> ViewOut {
    ViewOut {
        mine: view.owner.as_deref() == Some(user),
        id: view.id,
        name: view.name,
        shared: view.shared,
        query: view.query,
    }
}

#[derive(Serialize)]
struct Views {
    views: Vec<ViewOut>,
}

async fn list_views(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Res<Json<Views>> {
    require_collection(&state.pool, &id).await?;
    let user = &user.0.user_id;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let views = views::list_in(&mut conn, &id, user).await?;
    let views = views.into_iter().map(|view| out(view, user)).collect();
    Ok(Json(Views { views }))
}

fn check_view(name: Option<&str>, query: Option<&Map<String, Value>>) -> Res<()> {
    if name.is_some_and(|name| names::clean(name).is_none()) {
        return Err(Fail::field("name", "required"));
    }
    if name.is_some_and(|name| name.len() > MAX_NAME_LEN) {
        return Err(Fail::field("name", "too long"));
    }
    let Some(query) = query else { return Ok(()) };
    if let Some(key) = query.keys().find(|key| !QUERY_KEYS.contains(&key.as_str())) {
        return Err(Fail::field(
            format!("query.{key}"),
            "There is no such setting.",
        ));
    }
    let text = |key: &str| query.get(key).is_none_or(Value::is_string);
    if !["q", "state", "sort"].into_iter().all(text) {
        return Err(Fail::field("query", "This view is not valid."));
    }
    let filters = query.get("filter").cloned().unwrap_or(json!([]));
    let columns = query.get("columns").cloned().unwrap_or(json!([]));
    if serde_json::from_value::<Vec<Filter>>(filters).is_err()
        || serde_json::from_value::<Vec<String>>(columns).is_err()
        || serde_json::to_string(query).is_ok_and(|text| text.len() > MAX_QUERY)
    {
        return Err(Fail::field("query", "This view is not valid."));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateView {
    name: String,
    #[serde(default)]
    shared: bool,
    query: Map<String, Value>,
}

impl WireBody for CreateView {
    const MAX_BYTES: usize = 2 * MAX_QUERY;
    fn validate(&self) -> Res<()> {
        check_view(Some(&self.name), Some(&self.query))
    }
}

/// Everybody keeps their own views. Those everybody sees are for people who
/// arrange the collection.
fn check_owner(user: &AuthUser, view: &View) -> Res<()> {
    if view.shared {
        user.require(Permission::ManageSchema)?;
    } else if view.owner.as_deref() != Some(user.0.user_id.as_str()) {
        return Err(ApiError::not_found().into());
    }
    Ok(())
}

/// Views of one person are theirs alone. Shared ones are in the log.
async fn log(
    conn: &mut SqliteConnection,
    event: &str,
    user: &AuthUser,
    ip: std::net::IpAddr,
    view: &View,
) -> Res<()> {
    let (user, ip) = (Some(user.0.user_id.as_str()), ip.to_string());
    let of = Some(view.collection_id.as_str());
    audit::record(conn, event, user, of, Some(&ip), Some(&view.name)).await?;
    Ok(())
}

async fn create_view(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(body): Wire<CreateView>,
) -> Res<(StatusCode, Json<ViewOut>)> {
    require_collection(&state.pool, &id).await?;
    let view = View {
        id: String::new(),
        collection_id: id,
        owner: Some(user.0.user_id.clone()),
        shared: body.shared,
        name: names::clean(&body.name).unwrap_or_default(),
        query: body.query,
    };
    check_owner(&user, &view)?;
    let mut tx = user.begin(&state.pool).await?;
    let view = views::create_in(&mut tx, view).await?;
    if view.shared {
        log(&mut tx, "view.create", &user, ip, &view).await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    Ok((StatusCode::CREATED, Json(out(view, &user.0.user_id))))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateView {
    name: Option<String>,
    shared: Option<bool>,
    query: Option<Map<String, Value>>,
}

impl WireBody for UpdateView {
    const MAX_BYTES: usize = 2 * MAX_QUERY;
    fn validate(&self) -> Res<()> {
        check_view(self.name.as_deref(), self.query.as_ref())
    }
}

async fn update_view(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(body): Wire<UpdateView>,
) -> Res<Json<ViewOut>> {
    check_id(&id)?;
    let mut tx = user.begin(&state.pool).await?;
    let before = views::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    check_owner(&user, &before)?;
    let mut view = before.clone();
    if let Some(name) = body.name.as_deref().and_then(names::clean) {
        view.name = name;
    }
    if let Some(query) = body.query {
        view.query = query;
    }
    if let Some(shared) = body.shared.filter(|shared| *shared != before.shared) {
        view.shared = shared;
        // Whoever takes it back keeps it for themselves.
        view.owner = Some(user.0.user_id.clone());
        user.require(Permission::ManageSchema)?;
    }
    views::update_in(&mut tx, &view).await?;
    if view.shared || before.shared {
        log(&mut tx, "view.update", &user, ip, &view).await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(out(view, &user.0.user_id)))
}

async fn delete_view(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    check_id(&id)?;
    let mut tx = user.begin(&state.pool).await?;
    let view = views::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    check_owner(&user, &view)?;
    views::delete_in(&mut tx, &id).await?;
    if view.shared {
        log(&mut tx, "view.delete", &user, ip, &view).await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}
