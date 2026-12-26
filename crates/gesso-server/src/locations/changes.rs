//! One change of head office for many locations: a field, a price, a section,
//! or a layout that a few try first.

use super::{head_only, values, Desk};
use crate::auth::doors::Part;
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp, Turn};
use crate::policy::Bypass;
use crate::publish::{owe, Shown};
use crate::subject::Facts;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::{Extension, Json};
use gesso_core::content::address::url_path;
use gesso_core::content::value::{check_draft, tidy};
use gesso_core::content::{new_id, validate_id, Target};
use gesso_core::local::{is_blank, is_on, put, Act, Mode, Parts, PARTS};
use gesso_core::places::{How, Spot, Where};
use gesso_core::zone::Zone;
use gesso_db::locations::{self, Change, Entry, Setup};
use gesso_db::{audit, sites, DbError};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

/// The last change that each person looked at, for the pages that show it. It
/// is gone when the server stops; then somebody looks again.
#[derive(Default)]
pub(crate) struct Looks(Mutex<HashMap<String, (String, Change)>>);

impl Looks {
    /// More people than work in one head office at once.
    const MOST: usize = 32;

    fn keep(&self, user: &str, site: &str, change: Change) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if all.len() >= Self::MOST {
            all.clear();
        }
        all.insert(user.to_owned(), (site.to_owned(), change));
    }

    fn of(&self, user: &str, site: &str) -> Option<Change> {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (at, change) = all.get(user)?;
        (at == site).then(|| change.clone())
    }

    fn forget(&self, user: &str) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.remove(user);
    }
}

/// Names of locations in an answer about a change.
const NAMED: usize = 100;
const MAX_FEW: usize = 200;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct New {
    title: String,
    act: Act,
    #[serde(rename = "where")]
    at: Where,
    /// Those that try it first. Everybody without.
    #[serde(default)]
    few: Option<BTreeSet<String>>,
    /// `2027-01-31T09:00` on the clocks of each location.
    #[serde(default, rename = "from")]
    starts: Option<String>,
    #[serde(default, rename = "until")]
    ends: Option<String>,
    /// Names in braces that no location has a value of are meant like that.
    #[serde(default)]
    as_it_is: bool,
}

/// A time as a browser sends it, without seconds.
fn is_time(text: &str) -> bool {
    text.len() == 16 && gesso_core::content::value::to_utc(&format!("{text}:00Z")).is_some()
}

impl WireBody for New {
    const MAX_BYTES: usize = 256 * 1024;
    fn validate(&self) -> Res<()> {
        let title = self.title.trim().chars().count();
        if title == 0 || title > 200 {
            return Err(Fail::field(
                "title",
                "Give the change a name of up to 200 letters.",
            ));
        }
        if !self.at.is_said() {
            return Err(Fail::field(
                "where",
                "Choose at least one location or group.",
            ));
        }
        for (field, time) in [("from", &self.starts), ("until", &self.ends)] {
            if time.as_deref().is_some_and(|time| !is_time(time)) {
                return Err(Fail::field(field, "Enter a day and a time."));
            }
        }
        if self.ends.is_some() && self.ends <= self.starts {
            return Err(Fail::field("until", "It has to end after it starts."));
        }
        if self
            .few
            .as_ref()
            .is_some_and(|few| few.is_empty() || few.len() > MAX_FEW)
        {
            return Err(Fail::field(
                "few",
                "Choose up to 200 locations to try it first.",
            ));
        }
        Ok(())
    }
}

impl New {
    /// Refuse what the locations cannot have, and bring values into the form
    /// they are stored in.
    async fn check_in(&mut self, conn: &mut SqliteConnection, site: &str, desk: &Desk) -> Res<()> {
        match &mut self.act {
            Act::Field { field, value, .. } => {
                let title = desk.collection.title_field.as_deref();
                let known = desk.fields.iter().find(|f| f.key == *field);
                let known = known.filter(|f| f.key != PARTS && Some(&*f.key) != title);
                let Some(known) = known else {
                    return Err(Fail::field("field", "Choose a field of the locations."));
                };
                let mut data = serde_json::Map::new();
                data.insert(field.clone(), value.clone());
                let only = std::slice::from_ref(known);
                tidy(only, &mut data);
                let problems = check_draft(only, &data);
                if !problems.is_empty() {
                    return Err(Fail::problems(&problems));
                }
                *value = data.remove(field.as_str()).unwrap_or(Value::Null);
            }
            Act::Price { entry, price, .. } => {
                offered_in(conn, site, entry).await?;
                if price.chars().count() > 60 {
                    return Err(Fail::field("price", "A price has up to 60 letters."));
                }
            }
            Act::Section { section } => {
                if section.id.is_empty() {
                    section.id = new_id();
                }
                section.check().map_err(|why| Fail::field("section", why))?;
                if validate_id(&section.at).is_err() || !section.says() {
                    let why = "Choose a place on the page and fill in the section.";
                    return Err(Fail::field("section", why));
                }
            }
            Act::Same { blocks } => {
                let fine = |id: &String| validate_id(id).is_ok();
                if blocks.is_empty() || blocks.len() > 200 || !blocks.iter().all(fine) {
                    return Err(Fail::field("blocks", "Choose a part of the page."));
                }
            }
        }
        Ok(())
    }

    fn into_change(self, id: String, by: Option<String>, at: i64) -> Change {
        Change {
            id,
            title: self.title.trim().to_owned(),
            act: self.act,
            at: self.at,
            few: self.few,
            starts: self.starts,
            ends: self.ends,
            created_by: by,
            created_at: at,
            back_at: None,
        }
    }
}

/// An entry that locations offer: its content type.
pub(super) async fn offered_in(
    conn: &mut SqliteConnection,
    site: &str,
    entry: &str,
) -> Res<String> {
    let item = gesso_db::items::get_in(conn, entry).await?;
    let lists = locations::lists_in(conn, site).await?;
    let item = item.filter(|item| lists.iter().any(|l| l.collection == item.collection_id));
    let item = item.ok_or_else(|| Fail::field("entry", "Choose a service or an offer."))?;
    Ok(item.collection_id)
}

/// Where a change stands: how many locations get it, and how many have a value
/// of their own.
struct Stand {
    /// Those it is for, also when they keep what they have.
    reach: usize,
    /// Those that get it.
    of: usize,
    live: usize,
    /// It has not begun there.
    before: usize,
    own: Vec<Value>,
    own_count: usize,
    names: Vec<String>,
    /// Those that get it and show something else now, by id.
    has: HashSet<String>,
}

/// Whether locations keep what they wrote themselves.
fn keeps(act: &Act) -> bool {
    match act {
        Act::Field { mode, .. } | Act::Price { mode, .. } => *mode == Mode::Keep,
        Act::Section { .. } => true,
        Act::Same { .. } => false,
    }
}

/// What visitors of a location see now where a change would put something else.
fn shown_now(
    act: &Act,
    entry: &Entry,
    spot: &Spot,
    clock: &str,
    setup: &Setup,
    price: &str,
) -> Value {
    let counts = |change: &&Change| {
        let few = change.few.as_ref();
        change.at.has(spot)
            && few.is_none_or(|few| few.contains(&entry.id))
            && is_on(clock, change.starts.as_deref(), change.ends.as_deref())
    };
    let others = setup.changes.iter().filter(counts);
    match act {
        Act::Field { field, .. } => {
            let mut data = serde_json::Map::new();
            let own = entry.data.get(field).cloned();
            data.extend(own.map(|own| (field.clone(), own)));
            for other in others {
                if let Act::Field {
                    field: f,
                    value,
                    mode,
                } = &other.act
                {
                    if f == field {
                        put(&mut data, field, value, *mode);
                    }
                }
            }
            data.remove(field).unwrap_or(Value::Null)
        }
        Act::Price { entry: item, .. } => {
            let own = setup.offer(&entry.id, item).and_then(|o| o.price.clone());
            let mut now = own.clone().unwrap_or_else(|| price.to_owned());
            for other in others {
                if let Act::Price {
                    entry: e,
                    price,
                    mode,
                } = &other.act
                {
                    if e == item && (*mode != Mode::Keep || own.is_none()) {
                        now.clone_from(price);
                    }
                }
            }
            now.into()
        }
        _ => Value::Null,
    }
}

/// What clocks show at the locations of a site now.
pub(crate) struct Clocks {
    site: Zone,
    now: i64,
    known: HashMap<String, String>,
}

impl Clocks {
    pub(crate) async fn of(conn: &mut SqliteConnection, site: &str) -> Result<Self, DbError> {
        Ok(Self {
            site: sites::zone_in(conn, site).await?,
            now: gesso_db::now_ms(),
            known: HashMap::new(),
        })
    }

    pub(crate) fn at(&mut self, entry: &Entry) -> &str {
        let named = super::text(&entry.data, "zone").to_owned();
        let (site, now) = (&self.site, self.now);
        self.known.entry(named).or_insert_with_key(|name| {
            let own = Zone::named(name).filter(|_| !name.is_empty());
            own.as_ref().unwrap_or(site).local_ms(now)
        })
    }
}

/// `price` is what the entry of a [`Act::Price`] costs itself.
fn stand(
    change: &Change,
    desk: &Desk,
    all: &[Entry],
    setup: &Setup,
    clocks: &mut Clocks,
    price: &str,
) -> Stand {
    let keeps = keeps(&change.act);
    let mut out = Stand {
        reach: 0,
        of: 0,
        live: 0,
        before: 0,
        own: Vec::new(),
        own_count: 0,
        names: Vec::new(),
        has: HashSet::new(),
    };
    for entry in all {
        let spot = Spot::of(&entry.id, &entry.data);
        if !change.at.has(&spot) {
            continue;
        }
        let clock = clocks.at(entry);
        // A price is only for those who offer it.
        if let Act::Price { entry: item, .. } = &change.act {
            if !setup.offers(&spot, item, clock.get(..10).unwrap_or_default()) {
                continue;
            }
        }
        out.reach += 1;
        if change
            .starts
            .as_deref()
            .is_some_and(|starts| clock < starts)
        {
            out.before += 1;
        }
        let own = match &change.act {
            Act::Field { field, .. } => entry
                .data
                .get(field)
                .filter(|v| !is_blank(Some(v)))
                .cloned(),
            Act::Price { entry: item, .. } => {
                let offer = setup.offer(&entry.id, item);
                offer.and_then(|offer| offer.price.clone()).map(Value::from)
            }
            Act::Same { blocks } => {
                let own = Parts::of(&entry.data).own;
                let own = own.into_iter().find(|(id, _)| blocks.contains(id));
                own.map(|(_, own)| json!(own.values().next()))
            }
            Act::Section { .. } => None,
        };
        let gets = match &change.act {
            Act::Same { .. } => own.is_some(),
            _ => !keeps || own.is_none(),
        };
        if let Some(value) = own {
            out.own_count += 1;
            if out.own.len() < NAMED {
                out.own
                    .push(json!({ "id": entry.id, "name": desk.title(entry), "value": value }));
            }
        }
        if !gets {
            continue;
        }
        out.of += 1;
        let tries = change
            .few
            .as_ref()
            .is_none_or(|few| few.contains(&entry.id));
        if tries && entry.live && is_on(clock, change.starts.as_deref(), change.ends.as_deref()) {
            out.live += 1;
        }
        let now = shown_now(&change.act, entry, &spot, clock, setup, price);
        let same = match &change.act {
            Act::Field { value, mode, .. } => *mode != Mode::Add && *value == now,
            Act::Price { price, .. } => now == *price,
            _ => false,
        };
        if !same {
            out.has.insert(entry.id.clone());
            if out.names.len() < NAMED {
                out.names.push(desk.title(entry));
            }
        }
    }
    out
}

/// `placed` says whether the place of a section is still on the page.
fn wire(change: &Change, stand: &Stand, placed: bool, by: Option<&String>) -> Value {
    let ended = stand.reach > 0 && stand.live == 0 && stand.before == 0 && change.ends.is_some();
    let state = match () {
        () if change.back_at.is_some() => "back",
        () if ended => "ended",
        () if stand.live == 0 && stand.before > 0 => "planned",
        () if !placed => "hidden",
        () if change.few.is_some() => "few",
        () => "online",
    };
    let live = if change.back_at.is_some() || !placed {
        0
    } else {
        stand.live
    };
    json!({
        "id": change.id, "title": change.title, "act": change.act, "where": change.at,
        "few": change.few, "from": change.starts, "until": change.ends, "state": state,
        "live": live, "of": stand.of, "reach": stand.reach, "own": stand.own_count,
        "keeps": keeps(&change.act), "by": by, "at": change.created_at,
        "back_at": change.back_at,
    })
}

pub(super) async fn list(
    State(state): State<AppState>,
    Part(reach): Part,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    head_only(&reach)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let desk = Desk::open(&mut conn, &site).await?;
    let all = desk.entries(&mut conn, &reach).await?;
    let setup = locations::setup_in(&mut conn, &site)
        .await?
        .unwrap_or_default();
    let mut clocks = Clocks::of(&mut conn, &site).await?;
    let changes = locations::changes_in(&mut conn, &site, true).await?;
    let by: BTreeSet<&str> = (changes.iter())
        .filter_map(|c| c.created_by.as_deref())
        .collect();
    let names = locations::names_in(&mut conn, &by).await?;
    let places = Places::of(&mut conn, &site, &desk).await?;
    let rows = changes.iter().rev().take(200).map(|change| {
        let stand = stand(change, &desk, &all, &setup, &mut clocks, "");
        let by = change.created_by.as_ref().and_then(|by| names.get(by));
        wire(change, &stand, places.has(change), by)
    });
    let rows: Vec<Value> = rows.collect();
    Ok(Json(json!({ "changes": rows })))
}

/// The places for locations that visitors have now.
struct Places(Option<BTreeSet<String>>);

impl Places {
    async fn of(conn: &mut SqliteConnection, site: &str, desk: &Desk) -> Res<Self> {
        let open = super::one::open_in(conn, site, desk).await?;
        let ids = open.places.iter().filter_map(|place| place["id"].as_str());
        // Without a layout online, there is nothing to miss a place in.
        Ok(Self(
            open.is_there.then(|| ids.map(str::to_owned).collect()),
        ))
    }

    fn has(&self, change: &Change) -> bool {
        match (&self.0, &change.act) {
            (Some(places), Act::Section { section }) => places.contains(&section.at),
            _ => true,
        }
    }
}

/// What the entry of a new price costs on its own page, and where that is.
async fn price_in(
    conn: &mut SqliteConnection,
    site: &str,
    act: &Act,
) -> Res<Option<(String, Option<String>)>> {
    let Act::Price { entry, .. } = act else {
        return Ok(None);
    };
    let item = gesso_db::items::get_in(conn, entry).await?;
    let item = item.ok_or_else(ApiError::not_found)?;
    let lists = locations::lists_in(conn, site).await?;
    let is_alone = !lists
        .iter()
        .any(|l| l.collection == item.collection_id && l.own_pages);
    let target = Target::item(entry);
    let path = gesso_db::items::live_path_in(conn, &target).await?;
    let price = super::text(&item.data, "price").to_owned();
    Ok(Some((price, path.filter(|_| !is_alone))))
}

/// What a change would do, before anybody makes it.
pub(super) async fn check(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Part(reach): Part,
    Path(site): Path<String>,
    Wire(mut body): Wire<New>,
) -> Res<Json<Value>> {
    head_only(&reach)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let desk = Desk::open(&mut conn, &site).await?;
    body.check_in(&mut conn, &site, &desk).await?;
    let all = desk.entries(&mut conn, &reach).await?;
    let setup = locations::setup_in(&mut conn, &site)
        .await?
        .unwrap_or_default();
    let mut clocks = Clocks::of(&mut conn, &site).await?;
    let change = body.into_change(String::new(), None, 0);
    let price = price_in(&mut conn, &site, &change.act).await?;
    let (price, page) = price.unwrap_or_default();
    let stand = stand(&change, &desk, &all, &setup, &mut clocks, &price);
    let named = values::named(&change.act);
    let unknown = values::unknown(&desk, &named);
    let get = all
        .iter()
        .filter(|entry| entry.live && stand.has.contains(&entry.id));
    let lacks = values::lacks(&desk, &named, get);
    let nowhere = match &change.act {
        Act::Field { field, .. } => !values::is_shown_in(&mut conn, &site, field).await?,
        _ => false,
    };
    // Its own page, the search and the front page belong to no location.
    let everywhere = change.at.how == How::All && change.few.is_none();
    let page = page.map(|path| url_path(&path));
    let page = page.map(|path| json!({ "path": path, "price": price, "changes": everywhere }));
    // One that has something of its own there, and others that do not.
    let few = change.few.as_ref();
    let tries = |entry: &&Entry| {
        entry.live && stand.has.contains(&entry.id) && few.is_none_or(|few| few.contains(&entry.id))
    };
    let own = |entry: &&Entry| stand.own.iter().any(|own| own["id"] == entry.id);
    let (with, without): (Vec<_>, Vec<_>) = all.iter().filter(tries).partition(own);
    let first = with.len().min(3 - without.len().min(2));
    let show = with.iter().take(first).chain(&without).take(3);
    let show = show.map(|entry| json!({ "id": entry.id, "name": desk.title(entry) }));
    let show: Vec<Value> = show.collect();
    let shown = Change {
        few: None,
        starts: None,
        ends: None,
        ..change.clone()
    };
    state.looks.keep(&user.0.user_id, &site, shown);
    Ok(Json(json!({
        "reach": stand.reach, "of": stand.has.len(), "names": stand.names, "own": stand.own,
        "own_count": stand.own_count, "keeps": keeps(&change.act), "show": show,
        "lacks": lacks, "unknown": unknown, "page": page,
        "nowhere": nowhere,
    })))
}

/// The page of a location with the change that this person looks at.
pub(super) async fn look(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Part(reach): Part,
    _turn: Turn,
    Path((site, item)): Path<(String, String)>,
) -> Res<impl IntoResponse> {
    head_only(&reach)?;
    let change = state.looks.of(&user.0.user_id, &site);
    let change = change.ok_or_else(ApiError::not_found)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let desk = Desk::open(&mut conn, &site).await?;
    let item = gesso_db::items::get_in(&mut conn, &item).await?;
    let item = item.filter(|item| item.collection_id == desk.collection.id);
    let item = item.ok_or_else(ApiError::not_found)?;
    drop(conn);
    crate::publish::with_change(&state, &item.id, change).await
}

pub(super) async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(site): Path<String>,
    Wire(body): Wire<New>,
) -> Res<(StatusCode, Json<Value>)> {
    let kept = write(&state, &user, &ip.to_string(), &bypass, &site, None, body).await?;
    Ok((StatusCode::CREATED, Json(kept)))
}

pub(super) async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path((site, id)): Path<(String, String)>,
    Wire(body): Wire<New>,
) -> Res<Json<Value>> {
    write(
        &state,
        &user,
        &ip.to_string(),
        &bypass,
        &site,
        Some(&id),
        body,
    )
    .await
    .map(Json)
}

async fn write(
    state: &AppState,
    user: &AuthUser,
    ip: &str,
    bypass: &Bypass,
    site: &str,
    id: Option<&str>,
    mut body: New,
) -> Res<Value> {
    user.require(gesso_core::roles::Permission::Publish)?;
    head_only(&user.0.reach())?;
    let mut tx = user.begin(&state.pool).await?;
    let desk = Desk::open(&mut tx, site).await?;
    body.check_in(&mut tx, site, &desk).await?;
    if !body.as_it_is {
        values::refuse_unknown(&desk, &body.act)?;
    }
    let change = match id {
        Some(id) => {
            let old = locations::change_in(&mut tx, site, id).await?;
            let old = old.filter(|old| old.back_at.is_none());
            let old = old.ok_or_else(ApiError::not_found)?;
            body.into_change(old.id, old.created_by, old.created_at)
        }
        None => body.into_change(new_id(), Some(user.0.user_id.clone()), gesso_db::now_ms()),
    };
    let about = if id.is_some() {
        "location.change.save"
    } else {
        "location.change"
    };
    bypass.live(&mut tx, user, site, &change.id, about).await?;
    locations::save_change_in(&mut tx, site, &change).await?;
    let by = Some(user.0.user_id.as_str());
    let title = Some(change.title.as_str());
    audit::record(&mut *tx, about, by, Some(&change.id), Some(ip), title).await?;
    let all = desk.entries(&mut tx, &user.0.reach()).await?;
    let setup = locations::setup_in(&mut tx, site)
        .await?
        .unwrap_or_default();
    let mut clocks = Clocks::of(&mut tx, site).await?;
    let placed = Places::of(&mut tx, site, &desk).await?.has(&change);
    let owed = owe(state);
    tx.commit().await.map_err(DbError::from)?;
    state.looks.forget(&user.0.user_id);
    let online = owed.pay().await;
    let stand = stand(&change, &desk, &all, &setup, &mut clocks, "");
    let change = wire(&change, &stand, placed, None);
    Ok(json!({ "change": change, "staticExport": online }))
}

/// Take a change back everywhere. The values of the locations never changed.
pub(super) async fn take_back(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path((site, id)): Path<(String, String)>,
) -> Res<Json<Value>> {
    user.require(gesso_core::roles::Permission::Publish)?;
    head_only(&user.0.reach())?;
    let mut tx = user.begin(&state.pool).await?;
    Desk::open(&mut tx, &site).await?;
    let change = locations::change_in(&mut tx, &site, &id).await?;
    let mut change = change.ok_or_else(ApiError::not_found)?;
    let about = "location.change.back";
    bypass.live(&mut tx, &user, &site, &id, about).await?;
    change.back_at.get_or_insert_with(gesso_db::now_ms);
    locations::save_change_in(&mut tx, &site, &change).await?;
    let ip = ip.to_string();
    let by = Some(user.0.user_id.as_str());
    audit::record(
        &mut *tx,
        about,
        by,
        Some(&id),
        Some(&ip),
        Some(&change.title),
    )
    .await?;
    let owed = owe(&state);
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(json!({ "staticExport": owed.pay().await })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Few {
    few: BTreeSet<String>,
    /// What the checks of the layout said, as they name it.
    #[serde(default)]
    seen: Option<String>,
}

impl WireBody for Few {
    const MAX_BYTES: usize = 16 * 1024;
    fn validate(&self) -> Res<()> {
        match self.few.len() {
            1..=MAX_FEW => Ok(()),
            _ => Err(Fail::field(
                "few",
                "Choose up to 200 locations to try it first.",
            )),
        }
    }
}

/// Show the draft of the layout at a few locations first.
pub(super) async fn try_first(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(site): Path<String>,
    Wire(body): Wire<Few>,
) -> Res<Json<Value>> {
    user.require(gesso_core::roles::Permission::Publish)?;
    head_only(&user.0.reach())?;
    let mut tx = user.begin(&state.pool).await?;
    let desk = Desk::open(&mut tx, &site).await?;
    let page = desk.collection.template_page_id.as_deref();
    let page = page.ok_or_else(|| ApiError::conflict("The locations have no layout yet."))?;
    let about = "location.trial";
    bypass.live(&mut tx, &user, &site, page, about).await?;
    // Visitors of these locations get the draft, so it is asked about like one
    // that goes online for everybody.
    let facts = Facts::of(&mut tx, &Target::page(page)).await?;
    let shown = Shown {
        user: &user,
        about: &facts,
        seen: body.seen.as_deref(),
    };
    shown.not_moved(&mut tx).await?;
    shown.clear(&mut tx, false).await?;
    let by = Some(user.0.user_id.as_str());
    locations::set_trial_in(&mut tx, &desk.collection.id, page, &body.few, by).await?;
    let ip = ip.to_string();
    let count = format!("{} locations", body.few.len());
    audit::record(&mut *tx, about, by, Some(page), Some(&ip), Some(&count)).await?;
    let owed = owe(&state);
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(json!({ "staticExport": owed.pay().await })))
}

pub(super) async fn end_trial(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    user.require(gesso_core::roles::Permission::Publish)?;
    head_only(&user.0.reach())?;
    let mut tx = user.begin(&state.pool).await?;
    let desk = Desk::open(&mut tx, &site).await?;
    let about = "location.trial.end";
    let id = desk.collection.id.as_str();
    bypass.live(&mut tx, &user, &site, id, about).await?;
    locations::end_trial_in(&mut tx, id).await?;
    let ip = ip.to_string();
    let by = Some(user.0.user_id.as_str());
    audit::record(&mut *tx, about, by, Some(id), Some(&ip), None).await?;
    let owed = owe(&state);
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(json!({ "staticExport": owed.pay().await })))
}

/// Changes that begin or end between two moments, on the clock of the site,
/// for the calendar and for Home.
pub(crate) async fn planned_in(
    conn: &mut SqliteConnection,
    site: &str,
    (from, until): (i64, i64),
) -> Result<Vec<Value>, DbError> {
    if !locations::on_in(conn, site).await? {
        return Ok(Vec::new());
    }
    let zone = sites::zone_in(conn, site).await?;
    let mut out = Vec::new();
    for change in locations::changes_in(conn, site, false).await? {
        for (what, time) in [("start", &change.starts), ("end", &change.ends)] {
            let at = time.as_ref();
            let at = at.and_then(|time| zone.moment(&format!("{time}:00")));
            if let Some(at) = at.filter(|at| (from..until).contains(at)) {
                out.push(json!({ "id": change.id, "title": change.title, "what": what, "at": at }));
            }
        }
    }
    out.sort_by_key(|one| one["at"].as_i64());
    Ok(out)
}
