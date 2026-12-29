//! Which location offers what, at which price, and the questions of a location
//! to head office.

pub(super) use super::changes::offered_in;
use super::{head_only, text, title_of, Desk};
use crate::auth::doors::Part;
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::home::Waiting;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use crate::publish::{owe, owe_if};
use axum::extract::{Path, State};
use axum::{Extension, Json};
use gesso_core::content::value::is_date;
use gesso_core::content::Target;
use gesso_core::places::Where;
use gesso_core::reach::Reach;
use gesso_core::roles::Permission;
use gesso_db::locations::{self, For, ListKind, Offer};
use gesso_db::{audit, collections, own_roles, DbError};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Boxes of the table that one request can change.
const MAX_CELLS: usize = 5_000;
const LISTED: i64 = 500;

pub(super) async fn list(
    State(state): State<AppState>,
    Part(reach): Part,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let desk = Desk::open(&mut conn, &site).await?;
    let own: BTreeSet<String> = match reach.is_limited() {
        true => {
            let own = desk.entries(&mut conn, &reach).await?;
            own.into_iter().map(|entry| entry.id).collect()
        }
        false => BTreeSet::new(),
    };
    let setup = locations::setup_in(&mut conn, &site)
        .await?
        .unwrap_or_default();
    let mut entries = Vec::new();
    for list in &setup.lists {
        let Some(collection) = collections::get_in(&mut conn, &list.collection).await? else {
            continue;
        };
        for entry in locations::entries_in(&mut conn, &list.collection).await? {
            let rule = setup.fors.get(&entry.id).cloned().unwrap_or_default();
            let theirs = rule
                .owner
                .as_ref()
                .is_some_and(|owner| !own.contains(owner));
            if reach.is_limited() && theirs {
                continue;
            }
            entries.push(json!({
                "id": entry.id, "title": title_of(&collection, &entry), "kind": list.kind,
                "collection": collection.id, "owner": rule.owner, "where": rule.at,
                "live": entry.live, "price": text(&entry.data, "price"),
                "path": collection.path_of(&entry.slug),
            }));
        }
    }
    let offers: BTreeMap<&String, _> = (setup.offers.iter())
        .filter(|(id, _)| !reach.is_limited() || own.contains(*id))
        .collect();
    Ok(Json(json!({ "entries": entries, "offers": offers })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Cells {
    pub(super) locations: BTreeSet<String>,
    pub(super) entries: BTreeSet<String>,
    /// `null` is what the entry says for this location. Left out, it stays.
    #[serde(default, with = "said")]
    pub(super) offered: Option<Option<bool>>,
    #[serde(default)]
    from_day: Option<String>,
    #[serde(default, with = "said")]
    pub(super) price: Option<Option<String>>,
    #[serde(default, with = "said")]
    pub(super) note: Option<Option<String>>,
    /// For head office, when a location has to ask.
    #[serde(default)]
    reason: String,
    /// Other boxes that get something else in the same step.
    #[serde(default)]
    more: Vec<Cells>,
}

/// Most groups of boxes in one step.
const MAX_MORE: usize = 100;

impl Cells {
    /// Each group of boxes that get the same.
    pub(super) fn each(&self) -> impl Iterator<Item = &Self> + Clone {
        std::iter::once(self).chain(&self.more)
    }
}

/// Tells `null` from nothing.
mod said {
    use serde::{Deserialize, Deserializer};

    pub(super) fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
        from: D,
    ) -> Result<Option<Option<T>>, D::Error> {
        Option::deserialize(from).map(Some)
    }
}

impl WireBody for Cells {
    const MAX_BYTES: usize = 256 * 1024;
    fn validate(&self) -> Res<()> {
        let count = |one: &Self| one.locations.len().saturating_mul(one.entries.len());
        let nested = self.more.iter().any(|one| !one.more.is_empty());
        let cells = self.each().map(count).fold(0, usize::saturating_add);
        let many = self.more.len() > MAX_MORE || cells > MAX_CELLS;
        if nested || many || self.each().any(|one| count(one) == 0) {
            return Err(Fail::field(
                "locations",
                "Choose up to 5,000 boxes at a time.",
            ));
        }
        self.each().try_for_each(Self::says)
    }
}

impl Cells {
    fn says(&self) -> Res<()> {
        if self.from_day.as_deref().is_some_and(|day| !is_date(day)) {
            return Err(Fail::field("from_day", "Enter a day."));
        }
        let long = |text: &Option<Option<String>>, most: usize| {
            let text = text.as_ref().and_then(Option::as_ref);
            text.is_some_and(|text| text.chars().count() > most)
        };
        if long(&self.price, 60) {
            return Err(Fail::field("price", "A price has up to 60 letters."));
        }
        if long(&self.note, 300) {
            return Err(Fail::field("note", "This sentence is too long."));
        }
        if self.reason.chars().count() > 1000 {
            return Err(Fail::field("reason", "This text is too long."));
        }
        Ok(())
    }
}

fn blank(text: Option<String>) -> Option<String> {
    text.map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

/// Turn entries on or off at some locations, or set what they cost there. A
/// location that has to ask leaves a question instead.
pub(super) async fn set(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(site): Path<String>,
    Wire(body): Wire<Cells>,
) -> Res<Json<Value>> {
    user.require(Permission::Edit)?;
    let reach = user.0.reach();
    let mut tx = user.begin(&state.pool).await?;
    let desk = Desk::open(&mut tx, &site).await?;
    let by = Some(user.0.user_id.as_str());
    let ip = ip.to_string();
    let asks = body.may_in(&mut tx, &desk, &site, &reach).await?;
    let changes = body
        .each()
        .any(|one| one.price.is_some() || one.note.is_some() || (one.offered.is_some() && !asks));
    if changes {
        let subject = body.entries.first().map_or("", String::as_str);
        let about = "location.offers";
        bypass.live(&mut tx, &user, &site, subject, about).await?;
        put_in(&mut tx, Actor::of(&user, &ip), &site, &body, asks).await?;
    }
    for body in body.each() {
        let Some(Some(offered)) = body.offered.filter(|_| asks) else {
            continue;
        };
        for location in &body.locations {
            for entry in &body.entries {
                let day = body.from_day.as_deref();
                let ask = (location.as_str(), entry.as_str());
                let reason = body.reason.trim();
                let id = locations::ask_in(&mut tx, &site, ask, offered, reason, day, by).await?;
                let about = "location.ask";
                audit::record(&mut *tx, about, by, Some(&id), Some(&ip), Some(reason)).await?;
            }
        }
    }
    let owed = owe_if(&state, changes);
    tx.commit().await.map_err(DbError::from)?;
    let online = owed.pay().await;
    Ok(Json(json!({ "asked": asks, "staticExport": online })))
}

impl Cells {
    /// Refuse what this person may not say about these locations. Whether they
    /// have to ask head office about what they offer.
    pub(super) async fn may_in(
        &self,
        conn: &mut SqliteConnection,
        desk: &Desk,
        site: &str,
        reach: &Reach,
    ) -> Res<bool> {
        let mut asks = false;
        for one in self.each() {
            asks |= one.may_these_in(conn, desk, site, reach).await?;
        }
        Ok(asks)
    }

    async fn may_these_in(
        &self,
        conn: &mut SqliteConnection,
        desk: &Desk,
        site: &str,
        reach: &Reach,
    ) -> Res<bool> {
        for id in &self.locations {
            own_location(conn, desk, reach, id).await?;
        }
        let many = self.locations.len() > 1;
        for id in &self.entries {
            offered_in(conn, site, id).await?;
            let owner = locations::for_in(conn, id).await?.owner;
            if owner.is_some_and(|owner| !self.locations.contains(&owner) || many) {
                return Err(Fail::field("entries", "This belongs to another location."));
            }
        }
        let own_words = self.price.is_some() || self.note.is_some();
        if reach.is_limited() && own_words && !desk.rules.own_prices {
            return Err(Fail::field("price", "Head office decides about prices."));
        }
        let asks = reach.is_limited() && desk.rules.ask && self.offered.is_some();
        if asks && self.offered == Some(None) {
            let why = "Say whether this location offers it or not. Head office decides.";
            return Err(Fail::field("offered", why));
        }
        Ok(asks)
    }
}

/// What a location `asks` about whether it offers something is left out.
pub(super) async fn put_in(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    site: &str,
    body: &Cells,
    asks: bool,
) -> Res<()> {
    for one in body.each() {
        put_these_in(conn, actor, site, one, asks).await?;
    }
    Ok(())
}

async fn put_these_in(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    site: &str,
    body: &Cells,
    asks: bool,
) -> Res<()> {
    let by = Some(actor.user);
    for location in &body.locations {
        let today = locations::today_in(conn, site, location).await?;
        for entry in &body.entries {
            let mut offer = locations::offer_in(conn, location, entry).await?;
            if let Some(offered) = body.offered.filter(|_| !asks) {
                offer.switch(offered, body.from_day.as_deref(), &today);
            }
            if let Some(price) = &body.price {
                offer.price = blank(price.clone());
            }
            if let Some(note) = &body.note {
                offer.note = blank(note.clone());
            }
            locations::set_offer_in(conn, location, entry, &offer, by).await?;
        }
    }
    let (entries, places) = (body.entries.len(), body.locations.len());
    let count = format!("{entries} at {places} locations");
    let subject = body.entries.first().map(String::as_str);
    let about = "location.offers";
    audit::record(conn, about, by, subject, actor.ip, Some(&count)).await?;
    Ok(())
}

/// Refuse a location that somebody does not work on, or that is none.
pub(super) async fn own_location(
    conn: &mut SqliteConnection,
    desk: &Desk,
    reach: &Reach,
    id: &str,
) -> Res<gesso_core::content::Item> {
    let item = gesso_db::items::get_in(conn, id).await?;
    let item = item.ok_or_else(ApiError::not_found)?;
    if !own_roles::has_in(conn, reach, &Target::item(id)).await? {
        return Err(ApiError::forbidden("This is not one of your locations.").into());
    }
    match item.collection_id == desk.collection.id {
        true => Ok(item),
        false => Err(ApiError::not_found().into()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WhereBody {
    #[serde(rename = "where")]
    pub(super) at: Where,
    /// Forget what single locations say, so that this counts for all of them.
    #[serde(default)]
    pub(super) clear: bool,
}

impl WireBody for WhereBody {
    const MAX_BYTES: usize = 256 * 1024;
    fn validate(&self) -> Res<()> {
        match self.at.is_said() || self.at.is_nobody() {
            true => Ok(()),
            false => Err(Fail::field(
                "where",
                "Choose at least one location or group.",
            )),
        }
    }
}

/// Which locations offer an entry.
pub(super) async fn set_where(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path((site, entry)): Path<(String, String)>,
    Wire(body): Wire<WhereBody>,
) -> Res<Json<Value>> {
    user.require(Permission::Publish)?;
    head_only(&user.0.reach())?;
    let mut tx = user.begin(&state.pool).await?;
    Desk::open(&mut tx, &site).await?;
    offered_in(&mut tx, &site, &entry).await?;
    let about = "location.where";
    bypass.live(&mut tx, &user, &site, &entry, about).await?;
    let ip = ip.to_string();
    where_in(&mut tx, Actor::of(&user, &ip), &entry, body).await?;
    let owed = owe(&state);
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(json!({ "staticExport": owed.pay().await })))
}

pub(super) async fn where_in(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    entry: &str,
    body: WhereBody,
) -> Res<()> {
    let mut all = locations::for_in(conn, entry).await?;
    // Used by everybody now, whoever wrote it.
    all.owner = None;
    all.at = body.at;
    locations::set_for_in(conn, entry, &all).await?;
    if body.clear {
        locations::clear_offers_in(conn, entry).await?;
    }
    let (about, by) = ("location.where", Some(actor.user));
    audit::record(conn, about, by, Some(entry), actor.ip, None).await?;
    Ok(())
}

pub(super) async fn requests(
    State(state): State<AppState>,
    Part(reach): Part,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let desk = Desk::open(&mut conn, &site).await?;
    let own = desk.entries(&mut conn, &reach).await?;
    let names: HashMap<&str, String> = own
        .iter()
        .map(|entry| (entry.id.as_str(), desk.title(entry)))
        .collect();
    let mut out = Vec::new();
    for request in locations::requests_in(&mut conn, &site, None, LISTED).await? {
        let Some(name) = names.get(request.location_id.as_str()) else {
            continue;
        };
        let title = title_in(&mut conn, &request.item_id).await?;
        let mut row = serde_json::to_value(&request).map_err(DbError::from)?;
        row["location"] = json!(name);
        row["title"] = json!(title);
        out.push(row);
    }
    Ok(Json(json!({ "requests": out })))
}

pub(super) async fn title_in(conn: &mut SqliteConnection, id: &str) -> Res<Option<String>> {
    let Some(item) = gesso_db::items::get_in(conn, id).await? else {
        return Ok(None);
    };
    let collection = collections::get_in(conn, &item.collection_id).await?;
    Ok(collection.map(|collection| item.title(&collection)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Answer {
    pub(super) ids: BTreeSet<String>,
    pub(super) yes: bool,
    #[serde(default)]
    answer: String,
}

impl WireBody for Answer {
    const MAX_BYTES: usize = 64 * 1024;
    fn validate(&self) -> Res<()> {
        if self.ids.is_empty() || self.ids.len() > LISTED as usize {
            return Err(Fail::field("ids", "Choose up to 500 questions."));
        }
        match self.answer.chars().count() {
            0..=1000 => Ok(()),
            _ => Err(Fail::field("answer", "This text is too long.")),
        }
    }
}

/// What locations ask about services, for those who may say yes.
pub(crate) async fn questions_in(
    conn: &mut SqliteConnection,
    site: &str,
    user: &AuthUser,
) -> Result<Vec<Waiting>, DbError> {
    let may = user.can(Permission::Publish) && !user.0.reach().is_limited();
    if !may || !locations::on_in(conn, site).await? {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for ask in locations::requests_in(conn, site, None, 20).await? {
        if ask.status != "open" {
            break;
        }
        let ids = [&ask.location_id, &ask.item_id];
        let mut names = Vec::new();
        for id in ids {
            let target = gesso_db::targets::info_in(conn, &Target::item(id)).await?;
            names.extend(target.map(|target| target.title));
        }
        out.push(Waiting {
            kind: "location_request".to_owned(),
            id: ask.id,
            title: names.join(" · "),
            by: ask.asked_name,
            note: ask.reason,
            at: ask.asked_at,
            ..Waiting::default()
        });
    }
    Ok(out)
}

pub(super) async fn answer(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(site): Path<String>,
    Wire(body): Wire<Answer>,
) -> Res<Json<Value>> {
    user.require(Permission::Publish)?;
    head_only(&user.0.reach())?;
    let mut tx = user.begin(&state.pool).await?;
    Desk::open(&mut tx, &site).await?;
    if body.yes {
        let subject = body.ids.first().map_or("", String::as_str);
        let about = "location.approve";
        bypass.live(&mut tx, &user, &site, subject, about).await?;
    }
    let ip = ip.to_string();
    let done = answer_in(&mut tx, Actor::of(&user, &ip), &site, &body).await?;
    let owed = owe_if(&state, body.yes && done > 0);
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(
        json!({ "done": done, "staticExport": owed.pay().await }),
    ))
}

/// Returns how many of the questions were still open.
pub(super) async fn answer_in(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    site: &str,
    body: &Answer,
) -> Res<usize> {
    let about = match body.yes {
        true => "location.approve",
        false => "location.decline",
    };
    let by = Some(actor.user);
    let text = body.answer.trim();
    let mut done = 0;
    for id in &body.ids {
        let answered = locations::answer_in(conn, site, id, body.yes, text, by).await?;
        if answered.is_some() {
            done += 1;
            audit::record(&mut *conn, about, by, Some(id), actor.ip, Some(text)).await?;
        }
    }
    Ok(done)
}

/// Whether locations may add entries to a list of this kind.
pub(super) fn may_add(rules: &locations::Rules, kind: ListKind) -> bool {
    match kind {
        ListKind::Offers => true,
        ListKind::Services => rules.own_services,
        ListKind::Pages => false,
    }
}

/// The rule of an entry that belongs to one location.
pub(super) fn owned_by(location: &str) -> For {
    For {
        owner: Some(location.to_owned()),
        at: Where::only(location),
    }
}

pub(super) fn is_empty(offer: &Offer) -> bool {
    *offer == Offer::default()
}
