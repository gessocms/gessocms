//! Roles of the site's own, and what every person may do and where.
//!
//! Whoever asks for somebody else's rights (does the person who planned this
//! still publish, who hears about this review) asks here, so that a role of
//! the site's own and its limits count everywhere.

use crate::sessions::Asked;
use crate::users::Audit;
use crate::{audit, now_ms, targets, DbError};
use gesso_core::content::{new_id, Target, TargetKind};
use gesso_core::reach::{Place, Reach};
use gesso_core::roles::{Access, Permission, Permissions, Role};
use serde::{Deserialize, Serialize};
use sqlx::{AssertSqlSafe, SqliteConnection, SqlitePool};
use std::collections::HashSet;

/// Nobody can tell more of them apart.
pub const MAX_ROLES: i64 = 50;

/// The role of the site's own that somebody has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnRole {
    pub id: String,
    pub name: String,
    pub holds: Permissions,
    /// Where the person works: the places of the role, or their own.
    pub reach: Reach,
}

/// What one person may do, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rights {
    pub role: Role,
    pub design: bool,
    /// An editor who may read what visitors sent.
    pub messages: bool,
    pub own: Option<OwnRole>,
}

impl Rights {
    pub fn access(&self) -> Access {
        let own = self.own.as_ref().map(|own| own.holds);
        Access {
            role: self.role,
            design: self.design,
            messages: self.messages,
            own: own.unwrap_or_default(),
        }
    }

    pub fn can(&self, permission: Permission) -> bool {
        self.access().can(permission)
    }

    pub fn reach(&self) -> Reach {
        match (&self.own, self.role) {
            (Some(own), _) => own.reach.clone(),
            // A role that is gone reaches nothing.
            (None, Role::Custom) => Reach::only(Vec::new()),
            (None, _) => Reach::Everywhere,
        }
    }

    /// Whether they may do this to a page or an item.
    pub async fn may_in(
        &self,
        conn: &mut SqliteConnection,
        permission: Permission,
        target: &Target,
    ) -> Result<bool, DbError> {
        Ok(self.can(permission) && has_in(conn, &self.reach(), target).await?)
    }
}

/// Columns of the view `person_rights`, for `sqlx(flatten)`.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RightsRow {
    role: String,
    design: bool,
    messages: bool,
    role_id: Option<String>,
    role_name: Option<String>,
    holds: Option<String>,
    places: Option<String>,
}

/// The columns of [`RightsRow`], with `r` as the view.
macro_rules! rights_columns {
    () => {
        "r.role, r.design, r.messages, r.role_id, r.role_name, r.holds, r.places"
    };
}
pub(crate) use rights_columns;

/// A role of the site's own from its columns. What cannot be read allows
/// nothing.
pub(crate) fn own_role(
    id: Option<String>,
    name: Option<String>,
    holds: Option<&str>,
    places: Option<&str>,
) -> Option<OwnRole> {
    let holds = holds.and_then(|raw| serde_json::from_str(raw).ok());
    let reach = match places.map(serde_json::from_str::<Vec<Place>>) {
        None => Reach::Everywhere,
        Some(places) => Reach::only(places.unwrap_or_default()),
    };
    Some(OwnRole {
        id: id?,
        name: name.unwrap_or_default(),
        holds: holds.unwrap_or_default(),
        reach,
    })
}

impl From<RightsRow> for Rights {
    fn from(row: RightsRow) -> Self {
        Self {
            // A role that this version does not know may do nothing.
            role: Role::parse(&row.role).unwrap_or(Role::Custom),
            design: row.design,
            messages: row.messages,
            own: own_role(
                row.role_id,
                row.role_name,
                row.holds.as_deref(),
                row.places.as_deref(),
            ),
        }
    }
}

/// What a person may do now. `None` when there is nobody with this id.
pub async fn rights_in(
    conn: &mut SqliteConnection,
    user_id: &str,
) -> Result<Option<Rights>, DbError> {
    let row: Option<RightsRow> = sqlx::query_as(concat!(
        "SELECT ",
        rights_columns!(),
        " FROM person_rights r WHERE r.user_id = ?"
    ))
    .bind(user_id)
    .fetch_optional(conn)
    .await?;
    Ok(row.map(Rights::from))
}

/// What somebody is told about, or asked to do something about.
#[derive(Debug, Clone, Copy)]
pub enum About<'a> {
    Target(&'a Target),
    /// A review request.
    Request(&'a str),
    /// What belongs to all of the site, which a part of it is not.
    Site,
    /// Wherever they work.
    Any,
}

/// Everybody who may do this, and works on what it is about. Without a
/// permission: everybody who works on it. A team is small enough to look at
/// each of them.
pub async fn holding_in(
    conn: &mut SqliteConnection,
    permission: Option<Permission>,
    about: About<'_>,
) -> Result<Vec<String>, DbError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        user_id: String,
        #[sqlx(flatten)]
        rights: RightsRow,
    }
    let all: Vec<Row> = sqlx::query_as(concat!(
        "SELECT r.user_id, ",
        rights_columns!(),
        " FROM person_rights r ORDER BY r.user_id"
    ))
    .fetch_all(&mut *conn)
    .await?;
    let mut spot = None;
    let mut out = Vec::new();
    for row in all {
        let rights = Rights::from(row.rights);
        if permission.is_some_and(|permission| !rights.can(permission)) {
            continue;
        }
        let reach = rights.reach();
        let has = match about {
            _ if !reach.is_limited() => true,
            About::Target(target) => {
                if spot.is_none() {
                    spot = Some(spot_in(conn, target).await?);
                }
                let spot = spot.as_ref().and_then(Option::as_ref);
                spot.is_some_and(|spot| spot.is_in(&reach))
            }
            About::Request(id) => has_request_in(conn, &reach, id).await?,
            About::Site => false,
            About::Any => true,
        };
        if has {
            out.push(row.user_id);
        }
    }
    Ok(out)
}

/// Where a page or an item is, as far as limits go by it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Spot {
    Page {
        id: String,
        address: String,
    },
    Item {
        id: String,
        collection: String,
    },
    /// A layout or a shared part, which many pages show.
    Shared,
}

impl Spot {
    pub fn is_in(&self, reach: &Reach) -> bool {
        match self {
            Self::Page { id, address } => reach.has_page(id, address),
            Self::Item { id, collection } => reach.has_item(id, collection),
            Self::Shared => !reach.is_limited(),
        }
    }
}

/// Also finds what is in the trash. `None` when it does not exist.
pub async fn spot_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<Spot>, DbError> {
    let id = target.id.clone();
    Ok(match target.kind {
        TargetKind::Page => {
            let row: Option<(String, String)> =
                sqlx::query_as("SELECT page_kind, slug FROM pages WHERE id = ?")
                    .bind(&id)
                    .fetch_optional(conn)
                    .await?;
            row.map(|(kind, address)| match kind.as_str() {
                "page" => Spot::Page { id, address },
                _ => Spot::Shared,
            })
        }
        TargetKind::Item => {
            let row = sqlx::query_scalar("SELECT collection_id FROM items WHERE id = ?");
            let collection = row.bind(&id).fetch_optional(conn).await?;
            collection.map(|collection| Spot::Item { id, collection })
        }
    })
}

/// Whether a page or an item is in this part of the site. What does not exist
/// is in none.
pub async fn has_in(
    conn: &mut SqliteConnection,
    reach: &Reach,
    target: &Target,
) -> Result<bool, DbError> {
    if !reach.is_limited() {
        return Ok(true);
    }
    let spot = spot_in(conn, target).await?;
    Ok(spot.is_some_and(|spot| spot.is_in(reach)))
}

/// Whether this person may give a page this address. Where a page is decides
/// who works on it, so this is asked wherever an address changes.
pub(crate) async fn may_address_in(
    conn: &mut SqliteConnection,
    person: Option<&str>,
    address: &str,
) -> Result<(), DbError> {
    let Some(person) = person else {
        return Ok(());
    };
    let rights = rights_in(conn, person).await?;
    let reach = rights.map_or(Reach::Everywhere, |rights| rights.reach());
    match reach.has_address(address) {
        true => Ok(()),
        false => Err(DbError::Outside),
    }
}

/// SQL for lists: conditions that leave only what is in reach.
pub trait Within {
    /// Of the pages `t`: `id` and `slug`, and `page_kind` for visitors only.
    fn pages(&self, t: &str) -> String;
    /// Of the items `t`: `id` and `collection_id`.
    fn items(&self, t: &str) -> String;
    /// Of the items `t` of one collection, or `None` when all of them are in
    /// reach. SQLite does not see that [`Within::items`] is then always true, and
    /// takes a slower way.
    fn items_of(&self, t: &str, collection: &str) -> Option<String>;
    /// The collections that are in reach as a whole, and the items `t` in reach
    /// that are in none of them. `None` without a limit.
    fn split_items(&self, t: &str) -> Option<(Vec<&str>, String)>;
    /// Of the collections `t`, those that something of is in reach.
    fn collections(&self, t: &str) -> String;
    /// Of the ids in the column `id`, which are pages or items.
    fn targets(&self, id: &str) -> String;
    /// Of the review requests `t`: those about one page or entry in reach.
    fn requests(&self, t: &str) -> String;
    /// Of the change sets `t`: those that touch nothing outside.
    fn change_sets(&self, t: &str) -> String;
}

/// Whether everything that a review request is about is in reach.
pub async fn has_request_in(
    conn: &mut SqliteConnection,
    reach: &Reach,
    id: &str,
) -> Result<bool, DbError> {
    if !reach.is_limited() {
        return Ok(true);
    }
    let sql = format!(
        "SELECT EXISTS (SELECT 1 FROM review_requests t WHERE t.id = ? AND {})",
        reach.requests("t")
    );
    let has = sqlx::query_scalar(AssertSqlSafe(sql)).bind(id);
    Ok(has.fetch_one(conn).await?)
}

/// Whether everything that a set of suggestions touches is in reach.
pub async fn has_change_in(
    conn: &mut SqliteConnection,
    reach: &Reach,
    id: &str,
) -> Result<bool, DbError> {
    if !reach.is_limited() {
        return Ok(true);
    }
    let sql = format!(
        "SELECT EXISTS (SELECT 1 FROM change_sets t WHERE t.id = ? AND {})",
        reach.change_sets("t")
    );
    let has = sqlx::query_scalar(AssertSqlSafe(sql)).bind(id);
    Ok(has.fetch_one(conn).await?)
}

/// Those of these pages and items that are in reach.
pub async fn within_in(
    conn: &mut SqliteConnection,
    reach: &Reach,
    ids: &[String],
) -> Result<HashSet<String>, DbError> {
    if !reach.is_limited() {
        return Ok(ids.iter().cloned().collect());
    }
    let sql = format!(
        "SELECT value FROM json_each(?) WHERE {}",
        reach.targets("value")
    );
    let ids = serde_json::to_string(ids)?;
    let found: Vec<String> = sqlx::query_scalar(AssertSqlSafe(sql))
        .bind(ids)
        .fetch_all(conn)
        .await?;
    Ok(found.into_iter().collect())
}

/// No limit: nothing for the database to do.
const ALL: &str = "1";

/// Ids as SQL has them between the brackets of `IN ()`.
pub(crate) fn listed(ids: &[&str]) -> String {
    let quoted = ids.iter().map(|id| quote(id)).collect::<Vec<_>>();
    quoted.join(",")
}

/// The rows of `t` with these ids. For an empty list SQLite would go through an
/// index of all rows. No id is NULL, and that it looks up at once.
fn single(t: &str, ids: &[&str]) -> String {
    match ids {
        [] => format!("{t}.id IN (NULL)"),
        ids => format!("{t}.id IN ({})", listed(ids)),
    }
}

/// A text as SQL has it. Places are checked when they are stored, and nothing
/// depends on that here.
fn quote(text: &str) -> String {
    let clean: String = text.chars().filter(|c| *c != '\0').collect();
    format!("'{}'", clean.replace('\'', "''"))
}

struct Sorted<'a> {
    folders: Vec<&'a str>,
    pages: Vec<&'a str>,
    collections: Vec<&'a str>,
    items: Vec<(&'a str, &'a str)>,
}

fn sort(places: &[Place]) -> Sorted<'_> {
    let mut out = Sorted {
        folders: vec![],
        pages: vec![],
        collections: vec![],
        items: vec![],
    };
    for place in places {
        match place {
            Place::Folder { at } => out.folders.push(at),
            Place::Page { id } => out.pages.push(id),
            Place::Collection { id } => out.collections.push(id),
            Place::Item { collection, id } => out.items.push((collection, id)),
        }
    }
    out
}

impl Within for Reach {
    fn pages(&self, t: &str) -> String {
        let Some(places) = self.places() else {
            return ALL.into();
        };
        let Sorted { folders, pages, .. } = sort(places);
        let mut any = vec![format!("{t}.id IN ({})", listed(&pages))];
        any.extend(folders.iter().map(|at| match *at {
            "" => ALL.to_owned(),
            at => {
                let below = quote(&format!("{at}/"));
                let length = at.chars().count() + 1;
                format!(
                    "{t}.slug = {} OR substr({t}.slug, 1, {length}) = {below}",
                    quote(at)
                )
            }
        }));
        format!("({t}.page_kind = 'page' AND ({}))", any.join(" OR "))
    }

    fn items(&self, t: &str) -> String {
        let Some(places) = self.places() else {
            return ALL.into();
        };
        let sorted = sort(places);
        let items: Vec<&str> = sorted.items.iter().map(|(_, id)| *id).collect();
        format!(
            "({t}.collection_id IN ({}) OR {t}.id IN ({}))",
            listed(&sorted.collections),
            listed(&items)
        )
    }

    fn items_of(&self, t: &str, collection: &str) -> Option<String> {
        if self.has_collection(collection) {
            return None;
        }
        let sorted = sort(self.places()?);
        let items: Vec<&str> = sorted.items.iter().map(|(_, id)| *id).collect();
        Some(single(t, &items))
    }

    fn split_items(&self, t: &str) -> Option<(Vec<&str>, String)> {
        let sorted = sort(self.places()?);
        let items: Vec<&str> = sorted.items.iter().map(|(_, id)| *id).collect();
        let (items, whole) = (single(t, &items), listed(&sorted.collections));
        let rest = format!("({items} AND +{t}.collection_id NOT IN ({whole}))");
        Some((sorted.collections, rest))
    }

    fn collections(&self, t: &str) -> String {
        let Some(places) = self.places() else {
            return ALL.into();
        };
        let sorted = sort(places);
        let mut ids = sorted.collections;
        ids.extend(sorted.items.iter().map(|(collection, _)| *collection));
        format!("{t}.id IN ({})", listed(&ids))
    }

    fn targets(&self, id: &str) -> String {
        if !self.is_limited() {
            return ALL.into();
        }
        format!(
            "(EXISTS (SELECT 1 FROM pages w WHERE w.id = {id} AND {})
              OR EXISTS (SELECT 1 FROM items w WHERE w.id = {id} AND {}))",
            self.pages("w"),
            self.items("w")
        )
    }

    fn requests(&self, t: &str) -> String {
        let Some(places) = self.places() else {
            return ALL.into();
        };
        // What is new has no row yet. The home page is a matter of the site.
        format!(
            "(({t}.kind IN ('item.update', 'item.unpublish', 'item.delete', 'item.end',
                 'page.unpublish', 'page.trash', 'page.end') AND {own})
              OR ({t}.kind = 'location.offers' AND {own} AND NOT EXISTS (
                  SELECT 1 FROM json_tree({t}.payload, '$.change') x
                  WHERE x.path LIKE '%.locations' AND NOT {place}))
              OR ({t}.kind = 'pages.publish' AND {own}
                  AND NOT coalesce(json_extract({t}.payload, '$.change.menu'), 0)
                  AND NOT coalesce(json_extract({t}.payload, '$.change.languages'), 0)
                  AND NOT EXISTS (
                  SELECT 1 FROM json_each({t}.payload, '$.change.ids') x WHERE NOT {place}))
              OR ({t}.kind = 'item.create'
                  AND json_extract({t}.payload, '$.after.collectionId') IN ({list})))",
            own = self.targets(&format!("{t}.target_id")),
            place = self.targets("x.value"),
            list = listed(&sort(places).collections)
        )
    }

    fn change_sets(&self, t: &str) -> String {
        if !self.is_limited() {
            return ALL.into();
        }
        format!(
            "(NOT EXISTS (SELECT 1 FROM changes x WHERE x.set_id = {t}.id AND NOT {})
              AND NOT EXISTS (SELECT 1 FROM change_parts x WHERE x.set_id = {t}.id
                  AND NOT (x.subject_kind IN ('page', 'item') AND {}))
              AND (EXISTS (SELECT 1 FROM changes x WHERE x.set_id = {t}.id)
                   OR EXISTS (SELECT 1 FROM change_parts x WHERE x.set_id = {t}.id)))",
            self.targets("x.target_id"),
            self.targets("x.subject")
        )
    }
}

/// Where the people with a role work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Where {
    Everywhere,
    /// In the places of the role.
    Places,
    /// In places that each person has for themselves.
    Person,
}

impl Where {
    fn as_str(self) -> &'static str {
        match self {
            Self::Everywhere => "everywhere",
            Self::Places => "places",
            Self::Person => "person",
        }
    }

    fn parse(raw: &str) -> Self {
        match raw {
            "everywhere" => Self::Everywhere,
            "places" => Self::Places,
            _ => Self::Person,
        }
    }
}

/// What an owner decided about a role.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewRole {
    pub name: String,
    pub holds: Permissions,
    pub reach: Where,
    #[serde(default)]
    pub places: Vec<Place>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Definition {
    pub id: String,
    #[serde(flatten)]
    pub is: NewRole,
    /// How many have it.
    pub people: i64,
}

impl Definition {
    pub fn access(&self) -> Access {
        Access {
            role: Role::Custom,
            design: false,
            messages: false,
            own: self.is.holds,
        }
    }
}

fn refused(field: &'static str, message: &str) -> DbError {
    DbError::Refused {
        field,
        message: message.to_owned(),
    }
}

/// Bring a list of places in order, and refuse what is none.
pub async fn check_places_in(
    conn: &mut SqliteConnection,
    places: Vec<Place>,
) -> Result<Vec<Place>, DbError> {
    if places.len() > gesso_core::reach::MAX_PLACES {
        return Err(refused("places", "Choose at most 200 places."));
    }
    let mut out = Vec::new();
    for place in places {
        let place = match place {
            Place::Folder { at } => Place::Folder {
                at: at.trim().trim_matches('/').to_owned(),
            },
            other => other,
        };
        let there: bool = match &place {
            // It may not have a page yet.
            Place::Folder { at } => gesso_core::content::validate_path(at, true).is_ok(),
            Place::Page { id } => {
                let sql = "SELECT EXISTS (SELECT 1 FROM pages WHERE id = ? AND page_kind = 'page')";
                sqlx::query_scalar(sql)
                    .bind(id)
                    .fetch_one(&mut *conn)
                    .await?
            }
            Place::Collection { id } => {
                let sql = "SELECT EXISTS (SELECT 1 FROM collections WHERE id = ?)";
                sqlx::query_scalar(sql)
                    .bind(id)
                    .fetch_one(&mut *conn)
                    .await?
            }
            Place::Item { collection, id } => {
                let sql = "SELECT EXISTS (SELECT 1 FROM items WHERE id = ? AND collection_id = ?)";
                let query = sqlx::query_scalar(sql).bind(id).bind(collection);
                query.fetch_one(&mut *conn).await?
            }
        };
        if !there {
            return Err(refused("places", "One of these places is not there."));
        }
        if !out.contains(&place) {
            out.push(place);
        }
    }
    Ok(out)
}

/// What people call each of these places, in their order. `None` for one that
/// is gone, and for a folder: that is its address.
pub async fn names_of(pool: &SqlitePool, places: &[Place]) -> Result<Vec<Option<String>>, DbError> {
    let mut conn = pool.acquire().await?;
    let mut names = Vec::with_capacity(places.len());
    for place in places {
        let target = match place {
            Place::Folder { .. } => {
                names.push(None);
                continue;
            }
            Place::Collection { id } => {
                let name = sqlx::query_scalar("SELECT name FROM collections WHERE id = ?");
                names.push(name.bind(id).fetch_optional(&mut *conn).await?);
                continue;
            }
            Place::Page { id } => Target::page(id),
            Place::Item { id, .. } => Target::item(id),
        };
        let info = targets::info_in(&mut conn, &target).await?;
        names.push(info.map(|info| info.title));
    }
    Ok(names)
}

async fn check_in(conn: &mut SqliteConnection, mut new: NewRole) -> Result<NewRole, DbError> {
    new.name = new.name.split_whitespace().collect::<Vec<_>>().join(" ");
    let length = new.name.chars().count();
    if !(1..=60).contains(&length) || new.name.chars().any(char::is_control) {
        return Err(refused(
            "name",
            "Give the role a name of up to 60 characters.",
        ));
    }
    let taken = Role::ALL.into_iter().chain([Role::Custom]);
    if (taken.map(Role::as_str)).any(|name| name.eq_ignore_ascii_case(&new.name)) {
        return Err(refused(
            "name",
            "Every site has a role with this name. Choose another.",
        ));
    }
    if new.holds != new.holds.complete() {
        return Err(refused(
            "holds",
            "One of these permissions needs another one.",
        ));
    }
    let limited = new.reach != Where::Everywhere;
    if limited
        && new
            .holds
            .list()
            .iter()
            .any(|one| one.is_for_the_whole_site())
    {
        return Err(refused(
            "holds",
            "One of these permissions is for the whole site, so this role cannot be limited to a part of it.",
        ));
    }
    new.places = match new.reach {
        Where::Places => check_places_in(conn, new.places).await?,
        _ => Vec::new(),
    };
    if new.reach == Where::Places && new.places.is_empty() {
        return Err(refused("places", "Choose at least one place."));
    }
    Ok(new)
}

#[derive(sqlx::FromRow)]
struct RoleRow {
    id: String,
    name: String,
    holds: String,
    reach: String,
    places: String,
    people: i64,
}

macro_rules! roles {
    ($rest:literal) => {
        concat!(
            "SELECT o.id, o.name, o.holds, o.reach, o.places,
                    (SELECT count(*) FROM users u WHERE u.role_id = o.id) AS people
             FROM roles o ",
            $rest
        )
    };
}

impl From<RoleRow> for Definition {
    fn from(row: RoleRow) -> Self {
        Self {
            id: row.id,
            is: NewRole {
                name: row.name,
                holds: serde_json::from_str(&row.holds).unwrap_or_default(),
                reach: Where::parse(&row.reach),
                places: serde_json::from_str(&row.places).unwrap_or_default(),
            },
            people: row.people,
        }
    }
}

pub async fn list(pool: &SqlitePool) -> Result<Vec<Definition>, DbError> {
    let rows: Vec<RoleRow> = sqlx::query_as(roles!("ORDER BY o.name"))
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(Definition::from).collect())
}

pub async fn get_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Definition>, DbError> {
    let row: Option<RoleRow> = sqlx::query_as(roles!("WHERE o.id = ?"))
        .bind(id)
        .fetch_optional(conn)
        .await?;
    Ok(row.map(Definition::from))
}

/// Which role somebody gets, and where, as it is stored with a person or an
/// invitation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Given {
    pub role: Role,
    #[serde(default)]
    pub design: bool,
    #[serde(default)]
    pub messages: bool,
    /// One of the site's own roles, when `role` is `custom`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_id: Option<String>,
    /// For a role that leaves it to the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub places: Option<Vec<Place>>,
}

impl Given {
    pub fn plain(access: Access) -> Self {
        Self {
            role: access.role,
            design: access.design,
            messages: access.messages,
            role_id: None,
            places: None,
        }
    }

    /// The columns `role_id` and `places`.
    pub(crate) fn columns(&self) -> Result<(Option<&str>, Option<String>), DbError> {
        let places = self
            .places
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        Ok((self.role_id.as_deref(), places))
    }

    /// What this comes to with the roles as they are. A role that is gone
    /// allows nothing.
    pub async fn rights_in(&self, conn: &mut SqliteConnection) -> Result<Rights, DbError> {
        let found = match &self.role_id {
            Some(id) if self.role == Role::Custom => get_in(conn, id).await?,
            _ => None,
        };
        Ok(Rights {
            role: self.role,
            design: self.design,
            messages: self.messages,
            own: found.map(|found| OwnRole {
                reach: match found.is.reach {
                    Where::Everywhere => Reach::Everywhere,
                    Where::Places => Reach::only(found.is.places),
                    Where::Person => Reach::only(self.places.clone().unwrap_or_default()),
                },
                id: found.id,
                name: found.is.name,
                holds: found.is.holds,
            }),
        })
    }

    /// Bring this in order against the roles and places there are, and say
    /// what it comes to.
    pub async fn check_in(
        mut self,
        conn: &mut SqliteConnection,
    ) -> Result<(Self, Rights), DbError> {
        if self.role != Role::Custom {
            (self.role_id, self.places) = (None, None);
            let rights = self.rights_in(conn).await?;
            return Ok((self, rights));
        }
        (self.design, self.messages) = (false, false);
        let id = self.role_id.as_deref().unwrap_or_default();
        let Some(found) = get_in(conn, id).await? else {
            return Err(refused(
                "roleId",
                "This role is not there any more. Choose another.",
            ));
        };
        self.places = match found.is.reach {
            Where::Person => {
                let places = check_places_in(conn, self.places.unwrap_or_default()).await?;
                if places.is_empty() {
                    return Err(refused("places", "Choose where this person works."));
                }
                Some(places)
            }
            _ => None,
        };
        let rights = self.rights_in(conn).await?;
        Ok((self, rights))
    }
}

/// What a person was given.
pub(crate) async fn given_in(conn: &mut SqliteConnection, user_id: &str) -> Result<Given, DbError> {
    let row: crate::users::GivenRow = sqlx::query_as(
        "SELECT role, may_design, may_read_messages, role_id, places FROM users WHERE id = ?",
    )
    .bind(user_id)
    .fetch_one(conn)
    .await?;
    row.try_into()
}

/// What changed for somebody, for the log.
pub(crate) async fn told_change(
    conn: &mut SqliteConnection,
    was: &Given,
    is: &Given,
) -> Result<String, DbError> {
    let yes = |on: bool| if on { "yes" } else { "no" };
    let places = |given: &Given| match &given.places {
        Some(places) => places.iter().map(told_place).collect::<Vec<_>>().join(", "),
        None => String::new(),
    };
    let before = name_in(conn, was.role.as_str(), was.role_id.as_deref()).await?;
    let after = name_in(conn, is.role.as_str(), is.role_id.as_deref()).await?;
    Ok(audit::changes(&[
        ("role", &before, &after),
        ("may change the design", yes(was.design), yes(is.design)),
        (
            "may read form messages",
            yes(was.messages),
            yes(is.messages),
        ),
        ("places", &places(was), &places(is)),
    ]))
}

fn told_place(place: &Place) -> String {
    match place {
        Place::Folder { at } => format!("/{at}"),
        Place::Page { id } => format!("page {id}"),
        Place::Collection { id } => format!("collection {id}"),
        Place::Item { id, .. } => format!("item {id}"),
    }
}

/// A role by its name, for the log.
pub(crate) async fn name_in(
    conn: &mut SqliteConnection,
    role: &str,
    id: Option<&str>,
) -> Result<String, DbError> {
    let own: Option<String> = sqlx::query_scalar("SELECT name FROM roles WHERE id = ?")
        .bind(id)
        .fetch_optional(conn)
        .await?;
    Ok(own.unwrap_or_else(|| role.to_owned()))
}

fn told(role: &NewRole) -> String {
    let holds: Vec<&str> = role
        .holds
        .list()
        .into_iter()
        .map(Permission::as_str)
        .collect();
    let places = match role.reach {
        Where::Everywhere => "everywhere".into(),
        Where::Person => "in places of each person".into(),
        Where::Places => format!("in {} places", role.places.len()),
    };
    format!("{}: {}; {places}", role.name, holds.join(", "))
}

/// Make a role or change one. Whoever has it can do from now on what it says,
/// and nothing that began before counts any more.
pub async fn save(
    pool: &SqlitePool,
    asked: Asked<'_>,
    id: Option<&str>,
    new: NewRole,
    by: Audit<'_>,
) -> Result<Definition, DbError> {
    let mut tx = asked.begin(pool).await?;
    let new = check_in(&mut tx, new).await?;
    let before = match id {
        Some(id) => Some(get_in(&mut tx, id).await?.ok_or(DbError::NotFound)?),
        None => None,
    };
    let twin: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM roles WHERE name = ? AND id IS NOT ?)")
            .bind(&new.name)
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    if twin {
        return Err(refused(
            "name",
            "There is a role with this name. Choose another.",
        ));
    }
    let now = now_ms();
    let (holds, places) = (
        serde_json::to_string(&new.holds)?,
        serde_json::to_string(&new.places)?,
    );
    let id = match &before {
        Some(before) => {
            sqlx::query(
                "UPDATE roles SET name = ?, holds = ?, reach = ?, places = ?, updated_at = ? WHERE id = ?",
            )
            .bind(&new.name)
            .bind(holds)
            .bind(new.reach.as_str())
            .bind(places)
            .bind(now)
            .bind(&before.id)
            .execute(&mut *tx)
            .await?;
            before.id.clone()
        }
        None => {
            let all: i64 = sqlx::query_scalar("SELECT count(*) FROM roles")
                .fetch_one(&mut *tx)
                .await?;
            if all >= MAX_ROLES {
                return Err(refused(
                    "name",
                    "There can be 50 roles. Delete one that nobody has.",
                ));
            }
            let id = new_id();
            sqlx::query(
                "INSERT INTO roles (id, name, holds, reach, places, created_at, updated_at)
                 VALUES (?, ?, ?, ?, ?, ?6, ?6)",
            )
            .bind(&id)
            .bind(&new.name)
            .bind(holds)
            .bind(new.reach.as_str())
            .bind(places)
            .bind(now)
            .execute(&mut *tx)
            .await?;
            id
        }
    };
    let (event, detail) = match &before {
        Some(before) => (
            "role_saved",
            audit::changes(&[("role", &told(&before.is), &told(&new))]),
        ),
        None => ("role_made", told(&new)),
    };
    audit::record(&mut *tx, event, by.actor, None, by.ip, Some(&detail)).await?;
    if let Some(before) = before {
        let less = !new.holds.has_all(before.is.holds);
        let people: Vec<String> = sqlx::query_scalar("SELECT id FROM users WHERE role_id = ?")
            .bind(&id)
            .fetch_all(&mut *tx)
            .await?;
        for person in people {
            if less {
                crate::users::end_links_by(&mut tx, &person).await?;
            }
            // What they planned may be out of their reach by now, too.
            let rights = rights_in(&mut tx, &person).await?;
            crate::schedules::end_of(&mut tx, &person, rights.as_ref()).await?;
        }
    }
    let saved = get_in(&mut tx, &id).await?.ok_or(DbError::NotFound)?;
    tx.commit().await?;
    Ok(saved)
}

/// Delete a role that nobody has. Open invitations with it end. While
/// somebody has it, or a group of the sign-in provider gives it, it stays.
pub async fn remove(
    pool: &SqlitePool,
    asked: Asked<'_>,
    id: &str,
    by: Audit<'_>,
) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    let role = get_in(&mut tx, id).await?.ok_or(DbError::NotFound)?;
    if role.people > 0 {
        return Err(refused(
            "role",
            "Somebody still has this role. Give them another one first.",
        ));
    }
    let mapped: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sso, json_tree(sso.rules) t
         WHERE t.key IN ('roleId', 'newcomerRoleId') AND t.atom = ?)",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if mapped {
        return Err(refused(
            "role",
            "A group of your sign-in provider gives this role. Change that first.",
        ));
    }
    sqlx::query("DELETE FROM roles WHERE id = ?")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let name = Some(role.is.name.as_str());
    audit::record(&mut *tx, "role_deleted", by.actor, None, by.ip, name).await?;
    tx.commit().await?;
    Ok(())
}
