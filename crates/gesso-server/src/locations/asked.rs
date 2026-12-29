//! What head office changes for many locations, when somebody else has to
//! approve it first.
//!
//! Whoever decides sees what the sender saw: how many locations it reaches,
//! which have something of their own, and pages of some of them. A location that
//! writes something of its own meanwhile makes the request out of date.

use super::changes::{self, back_in, look_in, own_of, save_in, stop_in, try_in, Few, New};
use super::offers::{self, answer_in, put_in, title_in, where_in, Answer, Cells, WhereBody};
use super::{group_names, head_only, Desk};
use crate::auth::AuthUser;
use crate::content::schema::FieldOut;
use crate::http::wire::{Fail, Res, WireBody};
use crate::http::AppState;
use crate::publish::Instead;
use crate::reviews::{frame_of, line, AtOnce, By, Face, On};
use gesso_core::content::{new_id, Target};
use gesso_core::local::Act;
use gesso_core::places::{Spot, Where};
use gesso_core::reach::Reach;
use gesso_core::roles::Permission;
use gesso_db::locations::{self, Entry, Offer, Setup};
use gesso_db::{own_roles, revisions, DbError};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Lines about single locations in a request. All of them count.
const LINES: usize = 50;
const FRAMES: usize = 3;

/// The change is gone from everywhere, and everything else stays.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Back {}

/// Nobody tries the new layout any more.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EndTrial {}

impl WireBody for Back {
    const MAX_BYTES: usize = 16;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

impl WireBody for EndTrial {
    const MAX_BYTES: usize = 16;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// The locations with their setup, as every request here reads them.
struct Read {
    desk: Desk,
    all: Vec<Entry>,
    setup: Setup,
}

impl Read {
    /// Nothing when the site has no locations any more.
    async fn of(conn: &mut SqliteConnection, site: &str) -> Res<Option<Self>> {
        if !locations::on_in(conn, site).await? || locations::site_in(conn, site).await?.is_none() {
            return Ok(None);
        }
        let desk = Desk::open(conn, site).await?;
        Ok(Some(Self {
            all: desk.entries(conn, &Reach::Everywhere).await?,
            setup: locations::setup_in(conn, site).await?.unwrap_or_default(),
            desk,
        }))
    }

    fn name(&self, id: &str) -> String {
        let entry = self.all.iter().find(|entry| entry.id == id);
        entry.map_or_else(|| "?".to_owned(), |entry| self.desk.title(entry))
    }

    fn names<'a>(&self, ids: impl IntoIterator<Item = &'a String>) -> Vec<String> {
        let by: HashMap<&str, &Entry> = self.all.iter().map(|e| (e.id.as_str(), e)).collect();
        let name = |id: &String| {
            let entry = by.get(id.as_str());
            entry.map_or_else(|| "?".to_owned(), |entry| self.desk.title(entry))
        };
        ids.into_iter().map(name).collect()
    }

    /// Which locations are meant, as somebody reads it.
    fn at(&self, at: &Where) -> Value {
        let groups = group_names(&self.all);
        let mut names: Vec<String> = (at.groups.iter())
            .map(|id| groups.get(id).map_or_else(|| id.clone(), |g| g.0.clone()))
            .collect();
        names.extend(self.names(&at.places));
        json!({ "how": at.how, "names": names })
    }

    /// All locations with whether visitors find this service there.
    async fn offering(
        &self,
        conn: &mut SqliteConnection,
        service: &str,
    ) -> Result<BTreeMap<&String, bool>, DbError> {
        let mut clocks = changes::Clocks::of(conn, &self.desk.collection.site_id).await?;
        let offers = |entry: &'_ Entry| {
            let today = clocks.at(entry).get(..10).unwrap_or_default().to_owned();
            let spot = Spot::of(&entry.id, &entry.data);
            self.setup.offers(&spot, service, &today)
        };
        let all: Vec<bool> = self.all.iter().map(offers).collect();
        Ok(self.all.iter().map(|entry| &entry.id).zip(all).collect())
    }

    /// Pages of the first of these locations that visitors can open.
    fn frames(&self, request: &str, is_one: impl Fn(&Entry) -> bool) -> Value {
        let some = self.all.iter().filter(|entry| entry.live && is_one(entry));
        let some = some.take(FRAMES);
        let frames = some.map(|entry| frame_of(request, &entry.id, &self.desk.title(entry)));
        json!({ "frames": frames.collect::<Vec<_>>() })
    }
}

/// Whether two changes put something in the same place.
fn is_same_place(one: &Act, other: &Act) -> bool {
    match (one, other) {
        (Act::Field { field: a, .. }, Act::Field { field: b, .. }) => a == b,
        (Act::Price { entry: a, .. }, Act::Price { entry: b, .. }) => a == b,
        (Act::Same { blocks: a }, Act::Same { blocks: b }) => a.iter().any(|id| b.contains(id)),
        _ => false,
    }
}

/// What an act puts there. The id that a new section gets says nothing.
fn put_there(act: &Act) -> Res<Value> {
    let mut act = serde_json::to_value(act).map_err(DbError::from)?;
    if let Some(section) = act.get_mut("section").and_then(Value::as_object_mut) {
        section.remove("id");
    }
    Ok(act)
}

impl AtOnce for New {
    const NEEDS: Permission = Permission::Publish;

    /// Without an id it is a new one.
    fn target(&self, _: &str, given: Option<&str>) -> Option<String> {
        Some(given.map_or_else(new_id, str::to_owned))
    }

    async fn check(&self, conn: &mut SqliteConnection, on: On<'_>, user: &AuthUser) -> Res<()> {
        head_only(&user.0.reach())?;
        let desk = Desk::open(conn, on.site).await?;
        self.clone().check_in(conn, on.site, &desk).await
    }

    /// It rests on what the locations wrote themselves in the same place, on
    /// who offers the service whose price it is, and on the other changes there.
    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let Some(read) = Read::of(conn, on.site).await? else {
            return Ok(None);
        };
        let now = locations::change_in(conn, on.site, on.target).await?;
        let offering = match &self.act {
            Act::Price { entry, .. } => read.offering(conn, entry).await?,
            _ => BTreeMap::new(),
        };
        let mut own = Vec::new();
        for entry in &read.all {
            if self.at.has(&Spot::of(&entry.id, &entry.data)) {
                let says = own_of(&self.act, entry, &read.setup);
                own.push(json!([entry.id, entry.live, says, offering.get(&entry.id)]));
            }
        }
        let others = read
            .setup
            .changes
            .iter()
            .filter(|other| other.id != on.target && is_same_place(&other.act, &self.act));
        let others = others.map(|other| {
            json!([
                other.id,
                other.act,
                other.at,
                other.few,
                other.starts,
                other.ends
            ])
        });
        let others: Vec<Value> = others.collect();
        let price = match &self.act {
            Act::Price { entry, .. } => {
                let item = gesso_db::items::get_in(conn, entry).await?;
                item.map(|item| super::text(&item.data, "price").to_owned())
            }
            _ => None,
        };
        let shown = match &now {
            None => json!({}),
            Some(now) => json!({
                "name": now.title,
                "puts": put_there(&now.act)?,
                "where": read.at(&now.at),
                "few": now.few.as_ref().map(|few| read.names(few)),
                "starts": now.starts,
                "ends": now.ends,
                "back": now.back_at.is_some(),
            }),
        };
        let title = format!("Change for locations: {}", self.title.trim());
        Ok(Some(
            Face::new(title, shown).on(json!([own, others, price])),
        ))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        let desk = Desk::open(conn, on.site).await?;
        let at = (on.site, on.target);
        save_in(conn, by.actor, by.writer, at, &desk, self)
            .await
            .map(drop)
    }

    async fn look(&self, conn: &mut SqliteConnection, on: On<'_>, id: &str) -> Res<Value> {
        let Some(read) = Read::of(conn, on.site).await? else {
            return Ok(Value::Null);
        };
        let mut body = self.clone();
        body.check_in(conn, on.site, &read.desk).await?;
        let reach = &Reach::Everywhere;
        let (mut answer, change) = look_in(conn, on.site, &read.desk, reach, body).await?;
        let show = answer["show"].as_array().into_iter().flatten();
        let frames: Vec<Value> = show
            .filter_map(|one| Some(frame_of(id, one["id"].as_str()?, one["name"].as_str()?)))
            .collect();
        answer["frames"] = json!(frames);
        answer["change"] = json!({
            "act": change.act, "where": read.at(&change.at),
            "few": change.few.as_ref().map(|few| read.names(few)),
            "from": change.starts, "until": change.ends,
        });
        if let Act::Field { field, .. } = &change.act {
            let field = read.desk.fields.iter().find(|one| one.key == *field);
            answer["field"] = json!(field.cloned().map(FieldOut::from));
        }
        if let Act::Price { entry, .. } = &change.act {
            answer["entry"] = json!(title_in(conn, entry).await?);
        }
        Ok(answer)
    }

    /// Also one that only a few get, or that begins later.
    fn seen(&self, on: On<'_>, instead: &mut Instead) {
        let changes = instead.setup.iter_mut().flat_map(|all| &mut all.changes);
        for change in changes.filter(|change| change.id == on.target) {
            change.few = None;
            change.starts = None;
            change.ends = None;
        }
    }
}

impl AtOnce for Back {
    const NEEDS: Permission = Permission::Publish;

    async fn check(&self, _: &mut SqliteConnection, _: On<'_>, user: &AuthUser) -> Res<()> {
        head_only(&user.0.reach())
    }

    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let Some(change) = locations::change_in(conn, on.site, on.target).await? else {
            return Ok(None);
        };
        let Some(read) = Read::of(conn, on.site).await? else {
            return Ok(None);
        };
        let has = |entry: &&Entry| change.at.has(&Spot::of(&entry.id, &entry.data));
        let has = read.all.iter().filter(has).map(|entry| &entry.id);
        let has: Vec<&String> = has.collect();
        let title = format!("Take back for all locations: {}", change.title);
        let shown = json!({ "counts": change.back_at.is_none() });
        let what = json!([
            change.act,
            change.at,
            change.few,
            change.starts,
            change.ends,
            has
        ]);
        Ok(Some(Face::new(title, shown).on(what)))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        back_in(conn, by.actor, on.site, on.target).await
    }

    async fn look(&self, conn: &mut SqliteConnection, on: On<'_>, id: &str) -> Res<Value> {
        let change = locations::change_in(conn, on.site, on.target).await?;
        let read = Read::of(conn, on.site).await?;
        let (Some(change), Some(read)) = (change, read) else {
            return Ok(Value::Null);
        };
        Ok(read.frames(id, |entry| {
            let few = change.few.as_ref();
            change.at.has(&Spot::of(&entry.id, &entry.data))
                && few.is_none_or(|few| few.contains(&entry.id))
        }))
    }
}

/// The locations that try a layout, by name.
async fn trying(conn: &mut SqliteConnection, read: &Read) -> Res<Value> {
    let page = read.desk.collection.template_page_id.as_deref();
    let few = match page {
        Some(page) => locations::trying_in(conn, page).await?,
        None => BTreeSet::new(),
    };
    Ok(json!({ "few": read.names(&few) }))
}

impl AtOnce for Few {
    const NEEDS: Permission = Permission::Publish;

    async fn check(&self, conn: &mut SqliteConnection, on: On<'_>, user: &AuthUser) -> Res<()> {
        head_only(&user.0.reach())?;
        changes::may_try(conn, user, on.target, self.seen.as_deref()).await
    }

    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let Some(read) = Read::of(conn, on.site).await? else {
            return Ok(None);
        };
        if read.desk.collection.template_page_id.as_deref() != Some(on.target) {
            return Ok(None);
        }
        let shown = trying(conn, &read).await?;
        let draft = revisions::current_in(conn, &Target::page(on.target)).await?;
        let title = "Try the new layout at a few locations".to_owned();
        Ok(Some(Face::new(title, shown).on(json!(draft))))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        let desk = Desk::open(conn, on.site).await?;
        try_in(conn, by.actor, &desk, &self.few).await
    }

    async fn look(&self, conn: &mut SqliteConnection, on: On<'_>, id: &str) -> Res<Value> {
        let read = Read::of(conn, on.site).await?;
        Ok(read.map_or(Value::Null, |read| {
            read.frames(id, |entry| self.few.contains(&entry.id))
        }))
    }

    fn drafts<'a>(&'a self, on: On<'a>) -> Vec<&'a str> {
        vec![on.target]
    }
}

impl AtOnce for EndTrial {
    const NEEDS: Permission = Permission::Publish;

    fn target(&self, site: &str, _: Option<&str>) -> Option<String> {
        Some(site.to_owned())
    }

    async fn check(&self, _: &mut SqliteConnection, _: On<'_>, user: &AuthUser) -> Res<()> {
        head_only(&user.0.reach())
    }

    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let Some(read) = Read::of(conn, on.site).await? else {
            return Ok(None);
        };
        let shown = trying(conn, &read).await?;
        let title = "Stop trying the new layout".to_owned();
        Ok(Some(Face::new(title, shown)))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        let desk = Desk::open(conn, on.site).await?;
        stop_in(conn, by.actor, &desk).await
    }

    async fn look(&self, conn: &mut SqliteConnection, on: On<'_>, id: &str) -> Res<Value> {
        let Some(read) = Read::of(conn, on.site).await? else {
            return Ok(Value::Null);
        };
        let trial = read.setup.trial.as_ref().map(|trial| trial.few());
        let few = trial.unwrap_or_default();
        Ok(read.frames(id, |entry| few.contains(&entry.id)))
    }
}

/// `yes`, `no`, or nothing when the entry decides.
fn offered(offer: &Offer) -> Value {
    json!({
        "offered": offer.offered, "day": offer.from_day,
        "price": offer.price, "note": offer.note,
    })
}

impl Cells {
    fn places(&self) -> impl Iterator<Item = &String> {
        self.each().flat_map(|one| &one.locations)
    }

    fn offered(&self) -> BTreeSet<&String> {
        self.each().flat_map(|one| &one.entries).collect()
    }

    fn boxes(&self) -> BTreeSet<(&String, &String)> {
        let mut out = BTreeSet::new();
        for one in self.each() {
            for location in &one.locations {
                out.extend(one.entries.iter().map(|entry| (location, entry)));
            }
        }
        out
    }

    /// Of what a location says about a service, the parts that this changes.
    fn about(&self, offer: &Offer) -> Value {
        json!([
            self.offered.map(|_| (offer.offered, &offer.from_day)),
            self.price.as_ref().map(|_| &offer.price),
            self.note.as_ref().map(|_| &offer.note),
        ])
    }
}

impl AtOnce for Cells {
    const NEEDS: Permission = Permission::Publish;

    fn target(&self, _: &str, _: Option<&str>) -> Option<String> {
        self.locations.first().cloned()
    }

    /// The lines leave some out when there are many.
    fn replaces(&self, other: &Self) -> bool {
        other.boxes().is_subset(&self.boxes())
    }

    async fn is_inside(
        &self,
        conn: &mut SqliteConnection,
        _: On<'_>,
        reach: &Reach,
    ) -> Result<bool, DbError> {
        for id in self.places() {
            if !own_roles::has_in(conn, reach, &Target::item(id)).await? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    async fn check(&self, conn: &mut SqliteConnection, on: On<'_>, user: &AuthUser) -> Res<()> {
        let desk = Desk::open(conn, on.site).await?;
        match self.may_in(conn, &desk, on.site, &user.0.reach()).await? {
            // That question has a list of its own.
            true => Err(Fail::field(
                "offered",
                "Head office decides about this. Ask for it on its own.",
            )),
            false => Ok(()),
        }
    }

    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let Some(read) = Read::of(conn, on.site).await? else {
            return Ok(None);
        };
        let known = |id: &String| read.all.iter().any(|entry| entry.id == *id);
        if !self.places().all(known) {
            return Ok(None);
        }
        let mut titles = BTreeMap::new();
        let mut offering = BTreeMap::new();
        for entry in self.offered() {
            offering.insert(entry, read.offering(conn, entry).await?);
            match title_in(conn, entry).await? {
                Some(title) => titles.insert(entry, title),
                None => return Ok(None),
            };
        }
        let mut lines = Map::new();
        let mut every = Vec::new();
        for one in self.each() {
            for (location, name) in one.locations.iter().zip(read.names(&one.locations)) {
                for entry in &one.entries {
                    let offer = read.setup.offer(location, entry).cloned();
                    let offer = offer.unwrap_or_default();
                    if lines.len() < LINES {
                        let about = format!("{} · {name}", titles[entry]);
                        line(&mut lines, &about, offered(&offer));
                    }
                    every.push(json!([one.about(&offer), offering[entry].get(location)]));
                }
            }
        }
        let names: Vec<&String> = titles.values().collect();
        let places: BTreeSet<&String> = self.places().collect();
        let title = match (names.as_slice(), places.len()) {
            ([one], 1) => format!("Change \"{one}\" at one location"),
            ([one], many) => format!("Change \"{one}\" at {many} locations"),
            _ => format!("Change what {} locations offer", places.len()),
        };
        Ok(Some(
            Face::new(title, json!({ "offers": lines })).on(json!(every)),
        ))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        put_in(conn, by.actor, on.site, &self, false).await
    }

    async fn look(&self, conn: &mut SqliteConnection, on: On<'_>, id: &str) -> Res<Value> {
        let read = Read::of(conn, on.site).await?;
        Ok(read.map_or(Value::Null, |read| {
            read.frames(id, |entry| self.places().any(|id| *id == entry.id))
        }))
    }

    /// Also one that counts from a day on.
    fn seen(&self, _: On<'_>, instead: &mut Instead) {
        for (location, offers) in instead.setup.iter_mut().flat_map(|all| &mut all.offers) {
            let these = self.each().filter(|one| one.locations.contains(location));
            let entries: BTreeSet<&String> = these.flat_map(|one| &one.entries).collect();
            let ours = offers.iter_mut().filter(|(id, _)| entries.contains(id));
            ours.for_each(|(_, offer)| offer.from_day = None);
        }
    }
}

impl AtOnce for WhereBody {
    const NEEDS: Permission = Permission::Publish;

    async fn check(&self, conn: &mut SqliteConnection, on: On<'_>, user: &AuthUser) -> Res<()> {
        head_only(&user.0.reach())?;
        offers::offered_in(conn, on.site, on.target).await.map(drop)
    }

    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let Some(read) = Read::of(conn, on.site).await? else {
            return Ok(None);
        };
        let Some(title) = title_in(conn, on.target).await? else {
            return Ok(None);
        };
        let rule = locations::for_in(conn, on.target).await?;
        let mut own = Vec::new();
        for (location, offers) in &read.setup.offers {
            let says = offers.get(on.target);
            own.extend(says.filter(|o| !offers::is_empty(o)).map(|o| (location, o)));
        }
        own.sort_by_key(|(location, _)| *location);
        let offering = read.offering(conn, on.target).await?;
        let shown = json!({
            "where": read.at(&rule.at),
            "owner": rule.owner.as_deref().map(|owner| read.name(owner)),
            "own": own.len(),
        });
        let title = format!("Who offers \"{title}\"");
        Ok(Some(Face::new(title, shown).on(json!([own, offering]))))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        where_in(conn, by.actor, on.target, self).await
    }

    /// Locations where it is not as before.
    async fn look(&self, conn: &mut SqliteConnection, on: On<'_>, id: &str) -> Res<Value> {
        let Some(read) = Read::of(conn, on.site).await? else {
            return Ok(Value::Null);
        };
        let mut clocks = changes::Clocks::of(conn, on.site).await?;
        let mut different = BTreeSet::new();
        for entry in &read.all {
            let spot = Spot::of(&entry.id, &entry.data);
            let today = clocks.at(entry).get(..10).unwrap_or_default().to_owned();
            let own = read
                .setup
                .offer(&entry.id, on.target)
                .filter(|_| !self.clear);
            let next = own.and_then(|own| own.offered);
            let next = next.unwrap_or_else(|| self.at.has(&spot));
            if next != read.setup.offers(&spot, on.target, &today) {
                different.insert(entry.id.clone());
            }
        }
        Ok(read.frames(id, |entry| different.contains(&entry.id)))
    }
}

impl AtOnce for Answer {
    const NEEDS: Permission = Permission::Publish;

    fn target(&self, _: &str, _: Option<&str>) -> Option<String> {
        self.ids.first().cloned()
    }

    /// The lines leave some out when there are many.
    fn replaces(&self, other: &Self) -> bool {
        other.ids.iter().all(|id| self.ids.contains(id))
    }

    async fn check(&self, _: &mut SqliteConnection, _: On<'_>, user: &AuthUser) -> Res<()> {
        head_only(&user.0.reach())?;
        match self.yes {
            true => Ok(()),
            false => Err(Fail::field("yes", "A no needs no approval.")),
        }
    }

    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let Some(read) = Read::of(conn, on.site).await? else {
            return Ok(None);
        };
        let mut lines = Map::new();
        let mut every = Vec::new();
        for id in &self.ids {
            // It goes with the location or the service that it was about.
            let Some(asked) = locations::request_in(conn, on.site, id).await? else {
                return Ok(None);
            };
            let name = read.name(&asked.location_id);
            let title = title_in(conn, &asked.item_id).await?.unwrap_or_default();
            let offer = read.setup.offer(&asked.location_id, &asked.item_id);
            let says = offered(&offer.cloned().unwrap_or_default());
            if lines.len() < LINES {
                line(&mut lines, &format!("{title} · {name}"), says.clone());
            }
            every.push(json!([asked.status, asked.offered, asked.from_day, says]));
        }
        let title = match self.ids.len() {
            1 => "Say yes to a question of a location".to_owned(),
            many => format!("Say yes to {many} questions of locations"),
        };
        Ok(Some(
            Face::new(title, json!({ "offers": lines })).on(json!(every)),
        ))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        answer_in(conn, by.actor, on.site, &self).await.map(drop)
    }

    async fn look(&self, conn: &mut SqliteConnection, on: On<'_>, id: &str) -> Res<Value> {
        let Some(read) = Read::of(conn, on.site).await? else {
            return Ok(Value::Null);
        };
        let mut asking = BTreeSet::new();
        for question in &self.ids {
            let asked = locations::request_in(conn, on.site, question).await?;
            asking.extend(asked.map(|asked| asked.location_id));
        }
        Ok(read.frames(id, |entry| asking.contains(&entry.id)))
    }
}
