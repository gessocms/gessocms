//! One location, for whoever works there: its facts, the parts of the shared
//! page that are free, what it added, what it offers and its own news. Its
//! entry is saved and published like any other.

use super::offers::{is_empty, may_add, own_location, owned_by};
use super::{text, title_of, Desk};
use crate::auth::doors::Part;
use crate::auth::AuthUser;
use crate::content::live::{self, Actor};
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use gesso_core::content::address::slug_or;
use gesso_core::content::{new_id, Collection, Item, ItemStatus, Target};
use gesso_core::local::{is_on, Parts, PARTS};
use gesso_core::places::Spot;
use gesso_core::roles::Permission;
use gesso_db::locations;
use gesso_db::{collections, items, DbError};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;

/// What of the shared page a location may change.
#[derive(Default)]
pub(super) struct Open {
    pub free: Vec<Value>,
    pub places: Vec<Value>,
    /// Whether there is a layout online.
    pub is_there: bool,
    /// The heading above what comes next, which says what a text is about.
    under: Option<String>,
}

impl Open {
    fn look(&mut self, node: &Value, free: bool) {
        let props = node.get("props").and_then(Value::as_object);
        let prop = |key: &str| props.and_then(|p| p.get(key)).and_then(Value::as_str);
        let id = node.get("id").and_then(Value::as_str).unwrap_or_default();
        let kind = node.get("kind").and_then(Value::as_str).unwrap_or_default();
        let named = prop("called").filter(|name| !name.trim().is_empty());
        let local = prop("local");
        let free = free || local == Some("free");
        if local == Some("place") {
            self.places.push(json!({ "id": id, "name": named }));
        }
        let bound = node.get("binding").is_some_and(|b| !b.is_null());
        if free && !bound {
            let says = ["text", "label", "href", "src", "alt"];
            let mut has: Map<String, Value> = says
                .into_iter()
                .filter_map(|key| Some((key.to_owned(), prop(key)?.into())))
                .collect();
            if let Some(content) = node.get("text").and_then(Value::as_str) {
                has.entry("text").or_insert_with(|| content.into());
            }
            if ["heading", "text", "button", "link", "image"].contains(&kind) && !has.is_empty() {
                // Somebody of a location writes plain words.
                if let Some(Value::String(html)) = has.get_mut("text") {
                    if props.is_some_and(|p| p.get("rich") == Some(&Value::Bool(true))) {
                        *html = gesso_core::content::value::plain_text(html);
                    }
                }
                self.free
                    .push(json!({ "id": id, "kind": kind, "says": has, "under": self.under }));
            }
        }
        if kind == "heading" {
            let words = node.get("text").and_then(Value::as_str);
            let words = words.map(gesso_core::content::value::plain_text);
            self.under = words.filter(|words| !words.trim().is_empty());
        }
        let children = node.get("children").and_then(Value::as_array);
        for child in children.into_iter().flatten() {
            self.look(child, free);
        }
    }
}

/// The first place in the layout of a content type where locations may add
/// something.
pub(crate) async fn place_in(conn: &mut SqliteConnection, of: &Collection) -> Res<Option<String>> {
    let Some(page) = &of.template_page_id else {
        return Ok(None);
    };
    let mut out = Open::default();
    if let Some(tree) = crate::publish::draft::tree_online(conn, &of.site_id, page).await? {
        out.look(&tree, false);
    }
    let first = out.places.first().and_then(|place| place["id"].as_str());
    Ok(first.map(str::to_owned))
}

/// The layout of the locations as visitors have it.
pub(super) async fn open_in(conn: &mut SqliteConnection, site: &str, desk: &Desk) -> Res<Open> {
    let mut out = Open::default();
    let Some(page) = &desk.collection.template_page_id else {
        return Ok(out);
    };
    let tree = crate::publish::draft::tree_online(conn, site, page).await?;
    if let Some(tree) = tree {
        out.is_there = true;
        out.look(&tree, false);
    }
    Ok(out)
}

pub(super) async fn read(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Part(reach): Part,
    Path((site, id)): Path<(String, String)>,
) -> Res<Json<Value>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let desk = Desk::open(&mut conn, &site).await?;
    let item = own_location(&mut conn, &desk, &reach, &id).await?;
    let setup = locations::setup_in(&mut conn, &site)
        .await?
        .unwrap_or_default();
    let open = open_in(&mut conn, &site, &desk).await?;
    let spot = Spot::of(&id, &item.data);
    let today = locations::today_in(&mut conn, &site, &id).await?;
    let requests = locations::requests_in(&mut conn, &site, Some(&id), 100).await?;
    let mut offered = Vec::new();
    let mut own = Vec::new();
    let mut lists = Vec::new();
    for list in &setup.lists {
        let Some(collection) = collections::get_in(&mut conn, &list.collection).await? else {
            continue;
        };
        for entry in locations::entries_in(&mut conn, &list.collection).await? {
            let owner = setup
                .fors
                .get(&entry.id)
                .and_then(|rule| rule.owner.as_ref());
            let title = title_of(&collection, &entry);
            if owner == Some(&id) {
                let state = if !entry.live {
                    "draft"
                } else if entry.edited {
                    "waiting"
                } else {
                    "live"
                };
                own.push(json!({
                    "id": entry.id, "title": title, "kind": list.kind, "state": state,
                    "collection": collection.id,
                }));
            } else if owner.is_none() && entry.live {
                let said = setup.offer(&id, &entry.id);
                let asked = requests.iter().find(|r| r.item_id == entry.id);
                offered.push(json!({
                    "id": entry.id, "title": title, "kind": list.kind,
                    "summary": text(&entry.data, "summary"), "price": text(&entry.data, "price"),
                    "on": setup.offers(&spot, &entry.id, &today),
                    "own": said.filter(|said| !is_empty(said)), "asked": asked,
                }));
            }
        }
        if may_add(&setup.rules, list.kind) {
            let one = match collection.singular_name.is_empty() {
                true => &collection.name,
                false => &collection.singular_name,
            };
            lists.push(json!({
                "collection": collection.id, "kind": list.kind, "name": collection.name, "one": one,
            }));
        }
    }
    let clock = locations::clock_in(&mut conn, &site, &id).await?;
    let changes = setup.changes.iter().filter(|change| {
        let few = change.few.as_ref();
        change.at.has(&spot)
            && few.is_none_or(|few| few.contains(&id))
            && change.ends.as_ref().is_none_or(|ends| *ends > clock)
    });
    let changes: Vec<Value> = changes
        .map(|c| {
            let counts = is_on(&clock, c.starts.as_deref(), c.ends.as_deref());
            json!({ "id": c.id, "title": c.title, "act": c.act, "from": c.starts, "until": c.ends,
                "counts": counts })
        })
        .collect();
    let live = items::live_path_in(&mut conn, &Target::item(&id)).await?;
    Ok(Json(json!({
        "id": id,
        "name": item.title(&desk.collection),
        "path": live,
        "revision": item.revision,
        "status": item.status,
        "data": item.data.iter().filter(|(key, _)| *key != PARTS).collect::<Map2<'_>>(),
        "parts": Parts::of(&item.data),
        "free": open.free,
        "places": open.places,
        "offered": offered,
        "own": own,
        "lists": lists,
        "changes": changes,
        "rules": setup.rules,
        "may": {
            "edit": user.can(Permission::Edit), "publish": user.can(Permission::Publish),
            "delete": user.can(Permission::Delete),
        },
    })))
}

type Map2<'a> = std::collections::BTreeMap<&'a String, &'a Value>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NewEntry {
    collection: String,
    title: String,
    #[serde(default)]
    summary: String,
}

impl WireBody for NewEntry {
    const MAX_BYTES: usize = 8 * 1024;
    fn validate(&self) -> Res<()> {
        let title = self.title.trim().chars().count();
        if title == 0 || title > 120 {
            return Err(Fail::field("title", "Give it a name of up to 120 letters."));
        }
        match self.summary.chars().count() {
            0..=300 => Ok(()),
            _ => Err(Fail::field("summary", "This text is too long.")),
        }
    }
}

/// Start something that belongs to this location alone, as a draft.
pub(super) async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site, id)): Path<(String, String)>,
    Wire(body): Wire<NewEntry>,
) -> Res<(StatusCode, Json<Value>)> {
    user.require(Permission::Edit)?;
    let mut tx = user.begin(&state.pool).await?;
    let desk = Desk::open(&mut tx, &site).await?;
    own_location(&mut tx, &desk, &user.0.reach(), &id).await?;
    let lists = locations::lists_in(&mut tx, &site).await?;
    let list = lists.iter().find(|list| list.collection == body.collection);
    let list = list.filter(|list| may_add(&desk.rules, list.kind));
    if list.is_none() {
        return Err(ApiError::not_found().into());
    }
    let collection = collections::get_in(&mut tx, &body.collection).await?;
    let collection = collection.ok_or_else(ApiError::not_found)?;
    let title = body.title.trim();
    let mut data = Map::new();
    let key = collection
        .title_field
        .clone()
        .unwrap_or_else(|| "title".into());
    data.insert(key, title.into());
    let fields = collections::list_fields_on(&mut tx, &collection.id).await?;
    if !body.summary.trim().is_empty() && fields.iter().any(|f| f.key == "summary") {
        data.insert("summary".into(), body.summary.trim().into());
    }
    let slug = slug_or(title, "entry");
    let slug = items::free_slug_in(&mut tx, &collection, &slug).await?;
    let item = Item {
        id: new_id(),
        collection_id: collection.id.clone(),
        slug,
        data,
        status: ItemStatus::Draft,
        updated_at: 0,
        seo: Map::new(),
        position: 0,
        revision: 0,
        created_at: 0,
        created_by: None,
        deleted_at: None,
        first_published_at: None,
        live: None,
    };
    let ip = ip.to_string();
    let item = live::create_item(&mut tx, &state, Actor::of(&user, &ip), item).await?;
    locations::set_for_in(&mut tx, &item.id, &owned_by(&id)).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    let body = json!({ "id": item.id, "collection": collection.id, "slug": collection.slug });
    Ok((StatusCode::CREATED, Json(body)))
}
