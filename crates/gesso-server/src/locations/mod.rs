//! The screen "Locations": what head office changes once for many shops with
//! one design, and what somebody of one shop sees and writes.
//!
//! The entries themselves, their drafts, approval and history are those of
//! every content type. This adds what is between them: which location offers
//! what, changes for many, and the questions of a location. Whoever works on a
//! part of the site gets only their own locations here.

mod asked;
mod canvas;
mod changes;
mod offers;
mod one;
mod table;
#[cfg(test)]
pub(crate) mod tests;
mod values;

pub(crate) use asked::{Back, EndTrial};
pub(crate) use canvas::fill_in;
pub(crate) use changes::{planned_in, Clocks, Few, Looks, New};
pub(crate) use offers::{questions_in, Answer, Cells, WhereBody};
pub(crate) use one::place_in;

use crate::auth::doors::Part;
use crate::auth::AuthUser;
use crate::content::kits::{self, Language};
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use crate::publish::owe;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use gesso_core::content::value::item_title;
use gesso_core::content::{new_id, validate_id, Collection, Field, Target};
use gesso_core::local::{Parts, PARTS};
use gesso_core::places::Spot;
use gesso_core::reach::Reach;
use gesso_db::locations::{self, Entry, ListKind, Rules};
use gesso_db::{audit, collections, own_roles, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, HashMap, HashSet};

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site_id}/locations", get(overview))
        .route("/sites/{site_id}/locations/added", get(added))
        .route("/sites/{site_id}/locations/setup", post(setup))
        .route("/sites/{site_id}/locations/rules", put(set_rules))
        .route(
            "/sites/{site_id}/locations/changes",
            get(changes::list).post(changes::create),
        )
        .route(
            "/sites/{site_id}/locations/changes/check",
            post(changes::check),
        )
        .route(
            "/sites/{site_id}/locations/changes/look/{item}",
            get(changes::look),
        )
        .route(
            "/sites/{site_id}/locations/changes/{id}",
            put(changes::save).delete(changes::take_back),
        )
        .route(
            "/sites/{site_id}/locations/trial",
            put(changes::try_first).delete(changes::end_trial),
        )
        .route(
            "/sites/{site_id}/locations/services",
            get(offers::list).put(offers::set),
        )
        .route(
            "/sites/{site_id}/locations/services/{entry}",
            put(offers::set_where),
        )
        .route(
            "/sites/{site_id}/locations/requests",
            get(offers::requests).post(offers::answer),
        )
        .route("/sites/{site_id}/locations/table.csv", get(table::export))
        .route("/sites/{site_id}/locations/one/{id}", get(one::read))
        .route(
            "/sites/{site_id}/locations/one/{id}/entries",
            post(one::create),
        )
}

/// All facts of thousands of locations at once, which takes as long as another
/// import does.
pub(crate) fn upload_router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site_id}/locations/table", post(table::import))
        .layer(DefaultBodyLimit::max(table::MAX_BYTES))
}

/// The locations of a site.
struct Desk {
    collection: Collection,
    fields: Vec<Field>,
    rules: Rules,
}

impl Desk {
    async fn open(conn: &mut SqliteConnection, site: &str) -> Res<Self> {
        validate_id(site).map_err(|_| ApiError::bad_request("invalid id"))?;
        let found = match locations::on_in(conn, site).await? {
            true => locations::site_in(conn, site).await?,
            false => None,
        };
        let (id, rules) = found.ok_or_else(ApiError::not_found)?;
        let collection = collections::get_in(conn, &id).await?;
        Ok(Self {
            fields: collections::list_fields_on(conn, &id).await?,
            collection: collection.ok_or_else(ApiError::not_found)?,
            rules,
        })
    }

    fn title(&self, entry: &Entry) -> String {
        title_of(&self.collection, entry)
    }

    /// The locations that somebody with this reach works on.
    async fn entries(&self, conn: &mut SqliteConnection, reach: &Reach) -> Res<Vec<Entry>> {
        let mut all = locations::entries_in(conn, &self.collection.id).await?;
        if reach.is_limited() {
            let mut own = Vec::new();
            for entry in all {
                if own_roles::has_in(conn, reach, &Target::item(&entry.id)).await? {
                    own.push(entry);
                }
            }
            all = own;
        }
        Ok(all)
    }
}

fn title_of(collection: &Collection, entry: &Entry) -> String {
    item_title(collection.title_field.as_deref(), &entry.data, &entry.slug)
}

fn text<'a>(data: &'a Map<String, Value>, key: &str) -> &'a str {
    data.get(key).and_then(Value::as_str).map_or("", str::trim)
}

/// Only head office: whoever works on all of the site.
fn head_only(reach: &Reach) -> Res<()> {
    match reach.is_limited() {
        true => Err(
            ApiError::forbidden("Only somebody who works on all of the site can do this.").into(),
        ),
        false => Ok(()),
    }
}

#[derive(Serialize)]
struct Row {
    id: String,
    name: String,
    kind: &'static str,
    address: String,
    town: String,
    path: Option<String>,
    groups: Vec<String>,
    /// `live`, `waiting` with edits that are not online, or `draft`.
    state: &'static str,
    /// Parts of shared pages that it says in its own words.
    own: usize,
    added: usize,
    pages: usize,
    updated_at: i64,
}

/// The name of a group as somebody wrote it, from any of its locations.
fn group_names(entries: &[Entry]) -> BTreeMap<String, (String, usize)> {
    let mut out: BTreeMap<String, (String, usize)> = BTreeMap::new();
    for entry in entries {
        let region = text(&entry.data, "region");
        let named = entry.data.get("groups").and_then(Value::as_array);
        let named = named.into_iter().flatten();
        let named = named.filter_map(|row| row.get("name")?.as_str());
        let all = named.map(|name| ("groups", name));
        let mut seen = HashSet::new();
        for (field, name) in all.chain([("region", region)]) {
            let Some(id) = gesso_core::places::group(field, name) else {
                continue;
            };
            if seen.insert(id.clone()) {
                out.entry(id)
                    .or_insert_with(|| (name.trim().to_owned(), 0))
                    .1 += 1;
            }
        }
    }
    out
}

async fn overview(
    State(state): State<AppState>,
    Part(reach): Part,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    validate_id(&site).map_err(|_| ApiError::bad_request("invalid id"))?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let on = locations::on_in(&mut conn, &site).await?;
    if !on || locations::site_in(&mut conn, &site).await?.is_none() {
        return Ok(Json(json!({ "on": on, "collection": null })));
    }
    let desk = Desk::open(&mut conn, &site).await?;
    let entries = desk.entries(&mut conn, &reach).await?;
    let head = !reach.is_limited();
    let mut own_in: BTreeMap<String, usize> = BTreeMap::new();
    let mut rows = Vec::with_capacity(entries.len());
    for entry in &entries {
        let parts = Parts::of(&entry.data);
        for block in parts.own.keys() {
            *own_in.entry(block.clone()).or_default() += 1;
        }
        let address = [text(&entry.data, "street"), text(&entry.data, "town")];
        let address: Vec<&str> = address.into_iter().filter(|a| !a.is_empty()).collect();
        rows.push(Row {
            id: entry.id.clone(),
            name: desk.title(entry),
            kind: "page",
            address: address.join(", "),
            town: text(&entry.data, "town").to_owned(),
            path: desk.collection.path_of(&entry.slug),
            groups: Spot::of(&entry.id, &entry.data).groups,
            state: match (entry.live, entry.edited) {
                (false, _) => "draft",
                (true, true) => "waiting",
                (true, false) => "live",
            },
            own: parts.own.len(),
            added: parts.added.len(),
            pages: parts.pages.len(),
            updated_at: entry.updated_at,
        });
    }
    let groups = group_names(&entries).into_iter();
    let groups: Vec<Value> = groups
        .map(|(id, (name, count))| json!({ "id": id, "name": name, "count": count }))
        .collect();
    let lists = lists_of(&mut conn, &site).await?;
    let trial: Option<String> = match head {
        true => sqlx::query_scalar("SELECT few FROM location_trials WHERE collection_id = ?")
            .bind(&desk.collection.id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(DbError::from)?,
        false => None,
    };
    let trial = trial.map(|few| serde_json::from_str::<Value>(&few).unwrap_or_default());
    let requests = match head {
        true => locations::waiting_in(&mut conn, &site).await?,
        false => 0,
    };
    Ok(Json(json!({
        "on": true,
        "head": head,
        "collection": {
            "id": desk.collection.id, "name": desk.collection.name,
            "singular_name": desk.collection.singular_name, "slug": desk.collection.slug,
            "route": desk.collection.route, "template": desk.collection.template_page_id,
        },
        "fields": desk.fields.iter().filter(|f| f.key != gesso_core::local::PARTS)
            .cloned().map(crate::content::schema::FieldOut::from).collect::<Vec<_>>(),
        "rules": desk.rules,
        "lists": lists,
        "groups": groups,
        "rows": rows,
        "own_in": own_in,
        "requests": requests,
        "trial": trial,
    })))
}

/// What locations wrote themselves, for head office: their versions of the free
/// parts, their sections and their pages.
async fn added(
    State(state): State<AppState>,
    Part(reach): Part,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    head_only(&reach)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let desk = Desk::open(&mut conn, &site).await?;
    let open = one::open_in(&mut conn, &site, &desk).await?;
    let (mut own, mut sections, mut pages) = (Vec::new(), Vec::new(), Vec::new());
    for entry in locations::entries_in(&mut conn, &desk.collection.id).await? {
        let parts = Parts::of(&entry.data);
        let who = json!({ "id": entry.id, "name": desk.title(&entry) });
        for (block, says) in parts.own {
            own.push(json!({ "location": who, "block": block, "says": says }));
        }
        for section in parts.added {
            sections.push(json!({ "location": who, "section": section }));
        }
        for page in parts.pages {
            pages.push(json!({ "location": who, "title": page.title, "slug": page.slug }));
        }
    }
    Ok(Json(json!({
        "free": open.free, "places": open.places, "own": own, "sections": sections, "pages": pages,
    })))
}

/// The content types that locations offer from, with their names.
async fn lists_of(conn: &mut SqliteConnection, site: &str) -> Res<Vec<Value>> {
    let mut out = Vec::new();
    for list in locations::lists_in(conn, site).await? {
        if let Some(of) = collections::get_in(conn, &list.collection).await? {
            let one = if of.singular_name.is_empty() {
                &of.name
            } else {
                &of.singular_name
            };
            out.push(json!({
                "collection": of.id, "name": of.name, "one": one, "slug": of.slug,
                "kind": list.kind, "own_pages": list.own_pages,
            }));
        }
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Setup {
    /// A content type that has the locations already.
    #[serde(default)]
    collection: Option<String>,
    /// In which language new content types get their names.
    #[serde(default)]
    language: Option<String>,
}

impl WireBody for Setup {
    const MAX_BYTES: usize = 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// Make the content types that a site with locations needs, or use one it has.
async fn setup(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(site): Path<String>,
    Wire(body): Wire<Setup>,
) -> Res<Json<Value>> {
    user.require(gesso_core::roles::Permission::ManageSettings)?;
    validate_id(&site).map_err(|_| ApiError::bad_request("invalid id"))?;
    let mut tx = user.begin(&state.pool).await?;
    if !locations::on_in(&mut tx, &site).await? {
        return Err(ApiError::not_found().into());
    }
    if locations::site_in(&mut tx, &site).await?.is_some() {
        return Err(ApiError::conflict("This site has its locations already.").into());
    }
    let subject = locations::EXTENSION;
    let about = "location.setup";
    bypass.live(&mut tx, &user, &site, subject, about).await?;
    let made = set_up_in(
        &mut tx,
        &site,
        body.collection.as_deref(),
        body.language.as_deref(),
    )
    .await?;
    let ip = ip.to_string();
    let by = Some(user.0.user_id.as_str());
    audit::record(&mut *tx, about, by, Some(&made), Some(&ip), None).await?;
    let owed = owe(&state);
    tx.commit().await.map_err(DbError::from)?;
    owed.pay().await;
    Ok(Json(json!({ "collection": made })))
}

/// Returns the content type of the locations.
pub(crate) async fn set_up_in(
    conn: &mut SqliteConnection,
    site: &str,
    existing: Option<&str>,
    language: Option<&str>,
) -> Res<String> {
    let language = Language::of(language);
    let mut made = HashMap::new();
    for id in ["locations", "services", "offers"] {
        let kit = kits::find(id, language).ok_or_else(ApiError::internal)?;
        let found = match (id, existing) {
            ("locations", Some(chosen)) => {
                let found = collections::get_in(conn, chosen).await?;
                let found = found.filter(|c| c.site_id == site);
                Some(found.ok_or_else(ApiError::not_found)?)
            }
            _ => collections::by_slug_in(conn, site, id).await?,
        };
        let collection = match found {
            Some(found) => {
                complete_in(conn, &kit, &found).await?;
                found
            }
            None => {
                let mut collection = kit.collection(site);
                collection.id = new_id();
                let fields = kit.fields_in(conn, site, &collection.id).await?;
                kits::create_in(conn, &mut collection, &fields).await?;
                collection
            }
        };
        made.insert(id, collection.id);
    }
    locations::set_site_in(conn, site, &made["locations"], &Rules::default()).await?;
    let services = Some((ListKind::Services, true));
    locations::set_list_in(conn, site, &made["services"], services).await?;
    let offers = Some((ListKind::Offers, false));
    locations::set_list_in(conn, site, &made["offers"], offers).await?;
    Ok(made["locations"].clone())
}

/// What a content type has stays, and what the screens read is added. Returns
/// the ids of the new fields.
async fn complete_in(
    conn: &mut SqliteConnection,
    kit: &kits::Kit,
    of: &Collection,
) -> Result<Vec<String>, DbError> {
    let has = collections::list_fields_on(conn, &of.id).await?;
    let mut position = has.len() as i64;
    let mut made = Vec::new();
    for mut field in kit.fields_in(conn, &of.site_id, &of.id).await? {
        let known = has.iter().any(|f| f.key == field.key);
        let title = Some(&field.key) == kit_title(kit).as_ref();
        if !known && !title {
            field.position = position;
            position += 1;
            field.required = false;
            made.push(field.id.clone());
            collections::create_field_in(conn, field).await?;
        }
    }
    Ok(made)
}

/// What an import set up here, so that it can be taken back.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Moved {
    /// It turned on the add-on.
    on: bool,
    collections: Vec<String>,
    fields: Vec<String>,
    /// Who offers what was written down. What people say later stays.
    pub is_said: bool,
}

/// Make the locations an import brings the ones of the site, unless it has some,
/// and turn on the add-on, as a starter for a chain of shops does.
pub(crate) async fn move_in(
    conn: &mut SqliteConnection,
    places: &Collection,
    services: Option<&Collection>,
    language: Option<&str>,
) -> Result<Moved, DbError> {
    let site = places.site_id.as_str();
    let mut made = Moved::default();
    let known = locations::site_in(conn, site).await?;
    if known.is_some_and(|(id, _)| id != places.id) {
        return Ok(made);
    }
    if !collections::list_fields_on(conn, &places.id)
        .await?
        .iter()
        .any(|f| f.key == PARTS)
    {
        let kit = kits::find("locations", Language::of(language)).ok_or(DbError::NotFound)?;
        made.fields = complete_in(conn, &kit, places).await?;
    }
    if locations::site_in(conn, site).await?.is_none() {
        locations::set_site_in(conn, site, &places.id, &Rules::default()).await?;
    }
    if !locations::on_in(conn, site).await? {
        made.on = true;
        let name = locations::EXTENSION;
        match gesso_db::extensions::get(conn, site, name).await? {
            Some(_) => drop(gesso_db::extensions::set_enabled(conn, site, name, true).await?),
            None => drop(gesso_db::extensions::install(conn, site, name, &Map::new()).await?),
        }
    }
    if let Some(services) = services {
        let lists = locations::lists_in(conn, site).await?;
        if !lists.iter().any(|list| list.collection == services.id) {
            let list = Some((ListKind::Services, true));
            locations::set_list_in(conn, site, &services.id, list).await?;
        }
    }
    Ok(made)
}

/// The other content types that locations offer from, once everything of the
/// import has its address.
pub(crate) async fn move_on(
    conn: &mut SqliteConnection,
    site: &str,
    language: Option<&str>,
    made: &mut Moved,
) -> Result<(), DbError> {
    for (id, kind, own_pages) in [
        ("services", ListKind::Services, true),
        ("offers", ListKind::Offers, false),
    ] {
        let lists = locations::lists_in(conn, site).await?;
        if lists.iter().any(|list| list.kind == kind)
            || collections::by_slug_in(conn, site, id).await?.is_some()
            || collections::list_in(conn, site).await?.len() as i64 >= collections::MAX_PER_SITE
        {
            continue;
        }
        let kit = kits::find(id, Language::of(language)).ok_or(DbError::NotFound)?;
        let mut collection = kit.collection(site);
        collection.id = new_id();
        let fields = kit.fields_in(conn, site, &collection.id).await?;
        kits::create_in(conn, &mut collection, &fields).await?;
        locations::set_list_in(conn, site, &collection.id, Some((kind, own_pages))).await?;
        made.collections.push(collection.id);
    }
    Ok(())
}

/// Take back what [`move_in`] and [`move_on`] made, but nothing that somebody
/// uses by now.
pub(crate) async fn move_out(
    conn: &mut SqliteConnection,
    site: &str,
    made: &Moved,
) -> Result<(), DbError> {
    for id in &made.collections {
        if gesso_db::imports::items_in(conn, id).await? == 0 {
            match collections::delete_in(conn, id).await {
                Ok(()) | Err(DbError::NotFound) => {}
                Err(err) => return Err(err),
            }
        }
    }
    for id in &made.fields {
        match collections::delete_field_in(conn, id).await {
            Ok(()) | Err(DbError::NotFound | DbError::Refused { .. }) => {}
            Err(err) => return Err(err),
        }
    }
    if made.on && locations::entries_of_site_in(conn, site).await? == 0 {
        locations::forget_in(conn, site).await?;
        match gesso_db::extensions::uninstall(conn, site, locations::EXTENSION).await {
            Ok(()) | Err(DbError::NotFound) => {}
            Err(err) => return Err(err),
        }
    }
    Ok(())
}

fn kit_title(kit: &kits::Kit) -> Option<String> {
    kit.collection("").title_field
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RulesBody {
    rules: Rules,
    /// By id of a content type. `null` ends that locations offer from it.
    #[serde(default)]
    lists: BTreeMap<String, Option<(ListKind, bool)>>,
}

impl WireBody for RulesBody {
    const MAX_BYTES: usize = 8 * 1024;
    fn validate(&self) -> Res<()> {
        match self.lists.len() {
            0..=20 => Ok(()),
            _ => Err(Fail::field("lists", "These are too many content types.")),
        }
    }
}

async fn set_rules(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(site): Path<String>,
    Wire(body): Wire<RulesBody>,
) -> Res<Json<Value>> {
    user.require(gesso_core::roles::Permission::ManageSettings)?;
    let mut tx = user.begin(&state.pool).await?;
    let desk = Desk::open(&mut tx, &site).await?;
    let about = "location.rules";
    bypass
        .live(&mut tx, &user, &site, &desk.collection.id, about)
        .await?;
    locations::set_site_in(&mut tx, &site, &desk.collection.id, &body.rules).await?;
    for (id, list) in &body.lists {
        let of = collections::get_in(&mut tx, id).await?;
        let of = of.filter(|c| c.site_id == site && c.id != desk.collection.id);
        if of.is_none() {
            return Err(Fail::field("lists", "This content type does not exist."));
        }
        locations::set_list_in(&mut tx, &site, id, *list).await?;
    }
    let ip = ip.to_string();
    let by = Some(user.0.user_id.as_str());
    audit::record(
        &mut *tx,
        about,
        by,
        Some(&desk.collection.id),
        Some(&ip),
        None,
    )
    .await?;
    let owed = owe(&state);
    let lists = lists_of(&mut tx, &site).await?;
    tx.commit().await.map_err(DbError::from)?;
    owed.pay().await;
    Ok(Json(json!({ "rules": body.rules, "lists": lists })))
}
