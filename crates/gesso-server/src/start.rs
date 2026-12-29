//! The way of a new site to its first visitors: which made-up facts are still
//! in its pages, one's own put in all of these places at once, and which pages
//! can go online.

use crate::appearance;
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use crate::publish::sections::{asks_for_mail, mail_in};
use crate::publish::whole::{self, Trade};
use crate::reviews::{AtOnce, By, Face, On};
use crate::samples::{self, Left};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::content::{new_id, validate_id, Target};
use gesso_core::roles::Permission;
use gesso_core::sections::{Fact, Sample};
use gesso_db::revisions::Author;
use gesso_db::rights::{Because, Right};
use gesso_db::targets::Doc;
use gesso_db::versions::{self, BEFORE_BULK};
use gesso_db::{audit, sites, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A site that an import made can hold thousands of pages. The first ones are
/// enough to begin with, and the list of pages has them all.
const MOST: i64 = 300;
/// Longest fact, in characters.
const MAX_FACT: usize = 200;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site}/start", get(look))
        .route("/sites/{site}/reminders", get(reminders::look))
        .route("/sites/{site}/start/facts", get(details).post(fill))
        .route("/sites/{site}/start/undo", post(undo))
}

#[derive(Serialize)]
struct Ready {
    id: String,
    title: String,
    slug: String,
    /// The page can go online by itself when nothing of this holds it back.
    left: Vec<Left>,
    /// It waits for what somebody else wrote, or for a review.
    held: bool,
    /// Ids of the pages in this list that its links and buttons lead to.
    leads: Vec<String>,
    /// What its language is called, on a site with several.
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,
}

#[derive(Serialize)]
struct Filled {
    id: String,
    /// In how many places one's own facts were put.
    places: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Start {
    /// Visitors find a page at the address of the site.
    online: bool,
    /// Another page is online already. The list has those that are not.
    begun: bool,
    /// What has one right answer, in the order of the pages.
    facts: Vec<Sample>,
    /// What was put in for a fact, as long as it can be changed here.
    own: Vec<Put>,
    /// What the example has not got, and somebody can add.
    asks: Vec<Sample>,
    /// A page has a place for a map of the address.
    map: bool,
    /// The map is shown there.
    map_on: bool,
    pages: Vec<Ready>,
    /// There are more pages than these.
    more: bool,
    /// The examples have no words in the language of the site, or it is English.
    in_english: bool,
    /// Posts of the starter that nobody has published.
    example_items: i64,
    /// The last time that facts were put in, as long as it can be taken back.
    filled: Option<Filled>,
}

/// One's own fact in the place of a made-up one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Put {
    #[serde(flatten)]
    sample: Sample,
    /// Many a shop is open as the example says. Any other detail that is the same
    /// is nobody's own.
    now: String,
}

impl Put {
    fn is_own(&self) -> bool {
        !self.now.is_empty() && (self.now != self.sample.text || self.sample.what == Fact::Hours)
    }
}

/// Where facts were put, and what stood there before.
#[derive(Default, Serialize, Deserialize)]
struct Places {
    /// All that were put in, one after the other. They are taken back together.
    #[serde(default)]
    own: Vec<Put>,
    #[serde(default)]
    map: bool,
    docs: Vec<Place>,
    /// The texts above and below every page, and the revision that has the new ones.
    around: Option<(Vec<String>, u32)>,
}

impl Places {
    fn count(&self) -> usize {
        self.docs.len() + usize::from(self.around.is_some())
    }
}

#[derive(Serialize, Deserialize)]
struct Place {
    target: Target,
    /// The version that holds what stood there before.
    version: String,
    /// When the new facts were stored. A later edit moves it.
    at: i64,
}

fn stored_at(doc: &Doc) -> i64 {
    match doc {
        Doc::Page(page) => page.updated_at,
        Doc::Item { item, .. } => item.updated_at,
    }
}

async fn begun(conn: &mut SqliteConnection, site: &str) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pages WHERE site_id = ? AND page_kind = 'page'
           AND deleted_at IS NULL AND published_at IS NOT NULL)",
    )
    .bind(site)
    .fetch_one(conn)
    .await?)
}

/// Ids of the pages of a site of one kind, the home page first.
async fn ids(conn: &mut SqliteConnection, site: &str, kind: &str) -> Result<Vec<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM pages WHERE site_id = ? AND page_kind = ? AND deleted_at IS NULL
         ORDER BY slug <> '', id LIMIT ?",
    )
    .bind(site)
    .bind(kind)
    .bind(MOST + 1)
    .fetch_all(conn)
    .await?)
}

pub(crate) async fn trade(conn: &mut SqliteConnection, site: &str) -> Res<Trade> {
    let site = (sites::get_in(conn, site).await?).ok_or_else(ApiError::not_found)?;
    own_hours(conn, Trade::of(site.starter(), &site.id), &site.id)
        .await
        .map_err(Into::into)
}

async fn read(conn: &mut SqliteConnection, site: &str, me: &str) -> Res<Start> {
    let trade = trade(conn, site).await?;
    let begun = begun(conn, site).await?;
    let (filled, own, map_on) = match last_fill(conn, site).await? {
        None => (None, Vec::new(), false),
        Some((id, last)) => {
            let places = last.count();
            (Some(Filled { id, places }), last.own, last.map)
        }
    };
    let mut around = samples::on_every_page(conn, site, trade).await?;
    for left in &mut around {
        // Visitors have read it already.
        left.holds &= !begun;
    }

    let mut all = ids(conn, site, "page").await?;
    if begun {
        let online: BTreeSet<String> = sqlx::query_scalar(
            "SELECT id FROM pages WHERE site_id = ? AND page_kind = 'page'
               AND deleted_at IS NULL AND published_at IS NOT NULL",
        )
        .bind(site)
        .fetch_all(&mut *conn)
        .await
        .map_err(DbError::from)?
        .into_iter()
        .collect();
        all.retain(|id| !online.contains(id));
    }
    let more = all.len() as i64 > MOST;
    all.truncate(MOST as usize);
    let mut pages = Vec::with_capacity(all.len());
    let mut hrefs = HashMap::new();
    let mut parts = HashMap::new();
    let mut map = map_on;
    for id in all {
        let Some(page) = gesso_db::pages::get_in(conn, &id).await? else {
            continue;
        };
        let mut left = samples::on_page(conn, &page, trade, &mut parts).await?;
        left.extend(around.iter().cloned());
        let own = own.iter().map(|put| Sample {
            text: put.now.clone(),
            what: put.sample.what,
        });
        let mut addresses = left.iter().map(|left| left.sample.clone()).chain(own);
        map = map
            || addresses.any(|sample| {
                sample.what == Fact::Address && samples::empty_map(&page, &sample).is_some()
            });
        let tree = gesso_core::changes::editor_tree(&page.tree, &page.seo);
        let tree = serde_json::to_value(&tree).map_err(DbError::from)?;
        let (links, _) = crate::render::hrefs(&tree);
        hrefs.insert(page.id.clone(), links);
        let target = Target::page(&page.id);
        let held = (crate::publish::held(conn, me, &target).await?).is_held();
        pages.push(Ready {
            id: page.id,
            title: page.title,
            slug: page.slug,
            left,
            held,
            leads: Vec::new(),
            language: None,
        });
    }
    let ids = pages.iter().map(|page| &*page.id);
    let languages = gesso_db::translations::names_of(conn, site, ids).await?;
    let by_slug: HashMap<String, String> = pages
        .iter()
        .map(|page| (page.slug.clone(), page.id.clone()))
        .collect();
    for page in &mut pages {
        page.language = languages.get(&page.id).cloned();
        let links = hrefs.remove(&page.id).unwrap_or_default();
        let slugs = links.iter().filter_map(|href| appearance::page_slug(href));
        let ids: BTreeSet<_> = slugs.filter_map(|slug| by_slug.get(slug)).collect();
        page.leads = ids
            .into_iter()
            .filter(|id| **id != page.id)
            .cloned()
            .collect();
    }
    // The way visitors find them: the home page, then the menu.
    let frame = appearance::load_in(conn, site).await?;
    let menu = frame.links();
    pages.sort_by_cached_key(|page| {
        let at =
            |link: &appearance::MenuEntry| appearance::page_slug(&link.href) == Some(&page.slug);
        let at = menu.iter().position(at).unwrap_or(usize::MAX);
        (!page.slug.is_empty(), at, page.title.clone())
    });
    let facts = one_answer(pages.iter().flat_map(|page| &page.left));
    let example_items = sqlx::query_scalar(
        "SELECT count(*) FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE c.site_id = ? AND i.sample AND i.deleted_at IS NULL AND i.published_at IS NULL",
    )
    .bind(site)
    .fetch_one(&mut *conn)
    .await
    .map_err(DbError::from)?;
    let settings = sites::get_in(conn, site).await?.map(|site| site.settings);
    let lang = settings.and_then(|settings| crate::templates::spoken(&settings));
    Ok(Start {
        in_english: lang.is_none(),
        online: begun && !crate::home::home_waits_in(conn, site).await?,
        begun,
        asks: asks(lang, &own, &facts),
        facts,
        own,
        map,
        map_on,
        pages,
        more,
        example_items,
        filled,
    })
}

/// Refuse to put pages online that have something of the example that whoever
/// presses the button was not told about: a detail taken back in another tab, or
/// put back by a colleague.
pub(crate) async fn only_what_was_named(
    conn: &mut SqliteConnection,
    site: &str,
    pages: impl Iterator<Item = &str>,
    named: &[Sample],
) -> Res<()> {
    let trade = trade(conn, site).await?;
    let around = samples::on_every_page(conn, site, trade).await?;
    let mut parts = HashMap::new();
    for id in pages {
        let Some(page) = gesso_db::pages::get_in(conn, id).await? else {
            continue;
        };
        let left = samples::on_page(conn, &page, trade, &mut parts).await?;
        let mut left = left.iter().chain(&around);
        let Some(new) = left.find(|left| !named.contains(&left.sample)) else {
            continue;
        };
        let (title, text) = (&page.title, whole::shown(&new.sample.text, 60));
        let message = match new.sample.what {
            Fact::Picture => format!("“{title}” has a picture of the example again."),
            _ => format!("“{title}” has “{text}” from the example again."),
        };
        let body = json!({
            "error": "example",
            "id": page.id,
            "title": title,
            "message": format!("{message} Nothing went online. Look at it first."),
        });
        return Err(Fail::Body(StatusCode::CONFLICT, Box::new(body)));
    }
    Ok(())
}

/// The newest one, unless it was taken back.
async fn last_fill(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<Option<(String, Places)>, DbError> {
    let row: Option<(String, String, bool)> = sqlx::query_as(
        "SELECT id, places_json, undone_at IS NOT NULL FROM fact_fills
         WHERE site_id = ? ORDER BY at DESC, id DESC LIMIT 1",
    )
    .bind(site)
    .fetch_optional(conn)
    .await?;
    let Some((id, places, false)) = row else {
        return Ok(None);
    };
    Ok(Some((id, serde_json::from_str(&places)?)))
}

/// `trade` for a site that gave its own opening hours: they are no example,
/// also when one has the same.
pub(crate) async fn own_hours(
    conn: &mut SqliteConnection,
    trade: Trade,
    site: &str,
) -> Result<Trade, DbError> {
    let given = given_hours(conn, site).await?;
    Ok(given
        .iter()
        .fold(trade, |trade, hours| trade.open_at(hours)))
}

/// The opening hours that a site gave as its own.
pub(crate) async fn given_hours(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<Vec<String>, DbError> {
    let own = last_fill(conn, site).await?.map(|(_, last)| last.own);
    let own = own.unwrap_or_default().into_iter();
    let given = own.filter(|put| put.sample.what == Fact::Hours && put.is_own());
    Ok(given.map(|put| put.now).collect())
}

/// One's own details, each once, as long as the site still says them: a ready-made
/// section that asks for one gets it. The hours of several places are one line.
pub(crate) async fn known(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<BTreeMap<Fact, String>, DbError> {
    let mut known: BTreeMap<Fact, Vec<String>> = BTreeMap::new();
    let Some((_, last)) = last_fill(conn, site).await? else {
        return Ok(BTreeMap::new());
    };
    let frame = serde_json::to_string(&appearance::load_in(conn, site).await?)?;
    for put in last.own {
        let is_own = put.is_own();
        let Put { sample, now } = put;
        let of = known.entry(sample.what).or_default();
        if !sample.what.is_one() || !is_own || of.contains(&now) {
            continue;
        }
        let stored = serde_json::to_string(&now)?;
        let stored = &stored[1..stored.len() - 1];
        let on_a_page: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pages WHERE site_id = ? AND deleted_at IS NULL
               AND instr(tree_json, ?) > 0)",
        )
        .bind(site)
        .bind(stored)
        .fetch_one(&mut *conn)
        .await?;
        // No page has asked for it yet, or somebody has written another one since.
        let unsaid = asks_for_mail(&sample.text) && !writes_mail(conn, site, &frame).await?;
        if on_a_page || frame.contains(stored) || unsaid {
            of.push(now);
        }
    }
    let line = |(what, mut said): (Fact, Vec<String>)| {
        if what != Fact::Hours {
            said.truncate(1);
        }
        (!said.is_empty()).then(|| (what, said.join("; ")))
    };
    Ok(known.into_iter().filter_map(line).collect())
}

/// Whether the site has a link that writes a mail, on a page or around all of them.
async fn writes_mail(
    conn: &mut SqliteConnection,
    site: &str,
    frame: &str,
) -> Result<bool, DbError> {
    const LINK: &str = "mailto:";
    let on_a_page: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pages WHERE site_id = ?1 AND deleted_at IS NULL
           AND (instr(tree_json, ?2) > 0 OR instr(seo_json, ?2) > 0))",
    )
    .bind(site)
    .bind(LINK)
    .fetch_one(conn)
    .await?;
    Ok(on_a_page || frame.contains(LINK))
}

/// How many changes of the details are looked through for the one that visitors
/// can read: whoever changes a number publishes the pages later.
const FILLS: i64 = 10;

/// The business behind a site for search engines, from its own details. Only what
/// a page shows that is online, so that both say the same.
pub(crate) async fn business(
    pool: &sqlx::SqlitePool,
    site: &str,
    starter: Option<&str>,
) -> Result<Option<serde_json::Value>, DbError> {
    let fills: Vec<String> = sqlx::query_scalar(
        "SELECT places_json FROM fact_fills WHERE site_id = ? ORDER BY at DESC, id DESC LIMIT ?",
    )
    .bind(site)
    .bind(FILLS)
    .fetch_all(pool)
    .await?;
    let mut own: Vec<Put> = Vec::new();
    for places in fills {
        let places: Places = serde_json::from_str(&places)?;
        own.extend(places.own.into_iter().filter(Put::is_own));
    }
    let mut about = serde_json::Map::new();
    for (what, key) in [
        (Fact::Address, "address"),
        (Fact::Phone, "telephone"),
        (Fact::Mail, "email"),
        (Fact::Hours, "openingHoursSpecification"),
    ] {
        let mut tried: Vec<&str> = Vec::new();
        for put in own.iter().filter(|put| put.sample.what == what) {
            if tried.contains(&&*put.now) {
                continue;
            }
            tried.push(&put.now);
            if !is_read(pool, site, &put.now).await? {
                continue;
            }
            let value = match what {
                Fact::Hours => gesso_render::local::spans(&put.now),
                _ => Some(json!(put.now)),
            };
            about.extend(value.map(|value| (key.to_owned(), value)));
            break;
        }
    }
    if about.is_empty() {
        return Ok(None);
    }
    // An event or a club has an address too, and is no shop.
    let kind = match starter {
        Some("restaurant") if about.contains_key("address") => "Restaurant",
        Some("club" | "event" | "handbook") => "Organization",
        _ if about.contains_key("address") => "LocalBusiness",
        _ => "Organization",
    };
    if kind == "Organization" {
        about.remove("openingHoursSpecification");
    }
    about.insert("@type".into(), json!(kind));
    Ok(Some(about.into()))
}

/// Whether something that is online has this text.
async fn is_read(pool: &sqlx::SqlitePool, site: &str, text: &str) -> Result<bool, DbError> {
    let stored = serde_json::to_string(text)?;
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pages WHERE site_id = ? AND deleted_at IS NULL
           AND published_at IS NOT NULL AND instr(published_tree_json, ?) > 0)",
    )
    .bind(site)
    .bind(&stored[1..stored.len() - 1])
    .fetch_one(pool)
    .await?)
}

fn publisher(user: &AuthUser, site: &str) -> Result<(), ApiError> {
    user.require(Permission::Publish)?;
    validate_id(site).map_err(|_| ApiError::not_found())
}

/// Whoever only writes asks somebody else for the part that visitors see at once.
fn writer(user: &AuthUser, site: &str) -> Result<(), ApiError> {
    user.require(Permission::Edit)?;
    validate_id(site).map_err(|_| ApiError::not_found())
}

async fn look(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Start>> {
    writer(&user, &site)?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let start = read(&mut tx, &site, &user.0.user_id).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(start))
}

/// One's own details, and the made-up ones that are still there.
#[derive(Serialize)]
struct Details {
    own: Vec<Put>,
    facts: Vec<Sample>,
    /// What the example has not got, and somebody can add.
    asks: Vec<Sample>,
}

/// Pages that are searched for made-up details, once a site is online.
const SEARCHED: usize = 20;

/// The same fields as before the first visitors, without the look at every page.
async fn details(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Details>> {
    writer(&user, &site)?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let trade = trade(&mut tx, &site).await?;
    let own = last_fill(&mut tx, &site).await?;
    let own = own.map_or_else(Vec::new, |(_, last)| last.own);
    let mut left = Vec::new();
    if trade.has_example() {
        left = samples::on_every_page(&mut tx, &site, trade).await?;
        let mut parts = HashMap::new();
        for id in (ids(&mut tx, &site, "page").await?.iter()).take(SEARCHED) {
            if let Some(page) = gesso_db::pages::get_in(&mut tx, id).await? {
                left.extend(samples::on_page(&mut tx, &page, trade, &mut parts).await?);
            }
        }
    }
    let settings = sites::get_in(&mut tx, &site)
        .await?
        .map(|site| site.settings);
    let lang = settings.and_then(|settings| crate::templates::spoken(&settings));
    tx.commit().await.map_err(DbError::from)?;
    let facts = one_answer(left.iter());
    let asks = asks(lang, &own, &facts);
    Ok(Json(Details { own, facts, asks }))
}

/// Most starters have a number and no mail address, and a section can ask for one:
/// whoever has details has a field for it. It stands for the words of the section.
fn asks(lang: Option<&str>, own: &[Put], facts: &[Sample]) -> Vec<Sample> {
    let mut known = own.iter().map(|put| &put.sample).chain(facts).peekable();
    if known.peek().is_none() || known.any(|sample| sample.what == Fact::Mail) {
        return Vec::new();
    }
    let text = mail_in(lang).to_owned();
    vec![Sample {
        text,
        what: Fact::Mail,
    }]
}

/// What has one right answer, each once.
fn one_answer<'a>(left: impl Iterator<Item = &'a Left>) -> Vec<Sample> {
    let mut facts: Vec<Sample> = Vec::new();
    for left in left {
        if left.sample.what.is_one() && !facts.contains(&left.sample) {
            facts.push(left.sample.clone());
        }
    }
    facts.sort_by_key(|fact| fact.what);
    facts
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Own {
    what: Fact,
    /// The made-up one, also when one's own is already in its place.
    was: String,
    /// Nothing puts the made-up one back. Hours like the made-up ones are one's own.
    now: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Facts {
    #[serde(default)]
    facts: Vec<Own>,
    /// Show the address on a map, which visitors get from Google. As it was
    /// when nobody says.
    #[serde(default)]
    map: Option<bool>,
}

impl WireBody for Facts {
    const MAX_BYTES: usize = 64 * 1024;

    fn validate(&self) -> Res<()> {
        match self.facts.len() {
            0 if self.map.is_some() => Ok(()),
            1..=50 => Ok(()),
            _ => Err(Fail::field("facts", "Send between 1 and 50 facts.")),
        }
    }
}

/// The facts as they go into the pages. A field is named by its place in the list.
fn checked(facts: Vec<Own>, own: &[Put]) -> Res<Vec<Put>> {
    let known = whole::made_up_facts();
    let mut out = Vec::with_capacity(facts.len());
    for (at, fact) in facts.into_iter().enumerate() {
        let refuse = |why: &'static str| Fail::field(format!("facts.{at}"), why);
        let sample = Sample {
            text: fact.was,
            what: fact.what,
        };
        let is_sample = known.contains(&sample)
            || sample.what == Fact::Mail
                && (asks_for_mail(&sample.text)
                    || samples::addresses(&sample.text).eq([&*sample.text]));
        if !sample.what.is_one() || !is_sample {
            return Err(refuse("That is no example of a starter."));
        }
        let now = fact.now.split_whitespace().collect::<Vec<_>>().join(" ");
        if now.is_empty() && own.iter().any(|put| put.sample == sample) {
            out.push(Put { sample, now });
            continue;
        }
        if now.is_empty() {
            return Err(refuse("Write your own here, or leave it out."));
        }
        if now.chars().count() > MAX_FACT {
            return Err(refuse("Use at most 200 characters."));
        }
        if now.contains(['<', '>']) || now.chars().any(char::is_control) {
            return Err(refuse("Leave out < and >."));
        }
        if sample.what == Fact::Phone && now.chars().filter(char::is_ascii_digit).count() < 3 {
            return Err(refuse("Write a phone number that people can call."));
        }
        if sample.what == Fact::Mail && !crate::forms::valid_email(&now) {
            return Err(refuse("Write an email address, like name@example.com."));
        }
        out.push(Put { sample, now });
    }
    Ok(out)
}

/// Everything a fact can stand in: pages, shared parts, layouts and items.
async fn everywhere(conn: &mut SqliteConnection, site: &str) -> Result<Vec<Target>, DbError> {
    let mut out = Vec::new();
    for kind in ["page", "part", "template"] {
        out.extend(ids(conn, site, kind).await?.iter().map(Target::page));
    }
    let items: Vec<String> = sqlx::query_scalar(
        "SELECT i.id FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE c.site_id = ? AND i.deleted_at IS NULL ORDER BY i.id LIMIT ?",
    )
    .bind(site)
    .bind(MOST)
    .fetch_all(conn)
    .await?;
    out.extend(items.iter().map(Target::item));
    Ok(out)
}

/// Shorter than this, one's own fact can stand in a page by chance.
const TELLING: usize = 5;

/// What one request changes.
struct Change {
    /// Every fact that is one's own afterwards.
    own: Vec<Put>,
    /// The ones that this request brings, with what stands in their place now.
    new: Vec<(Sample, String)>,
    map: bool,
    /// It has just been taken off.
    map_off: bool,
    /// Something is as it was before, and so by whoever wrote that.
    returns: bool,
}

impl Change {
    fn of(last: &Places, facts: Vec<Put>, map: Option<bool>) -> Self {
        let mut own = last.own.clone();
        let mut new = Vec::new();
        let mut returns = false;
        for put in facts {
            let is_own = put.is_own();
            let now = match is_own {
                true => put.now.clone(),
                false => put.sample.text.clone(),
            };
            let at = own.iter().position(|old| old.sample == put.sample);
            let old = at.map(|at| own.remove(at).now);
            if old.as_ref() != Some(&now) {
                let what = put.sample.what;
                let text = old.unwrap_or_else(|| put.sample.text.clone());
                new.push((Sample { text, what }, now));
            }
            if is_own {
                own.push(put);
            } else {
                returns = true;
            }
        }
        let map = map.unwrap_or(last.map);
        Self {
            returns: returns || last.map && !map,
            own,
            new,
            map,
            map_off: last.map && !map,
        }
    }

    /// Put everything into a document that still has the example.
    fn put_all(&self, doc: &mut Doc) -> usize {
        let puts = self.own.iter().map(|put| (&put.sample, &*put.now));
        puts.map(|(sample, own)| put(doc, sample, own, self.map))
            .sum()
    }

    /// Change only what is new, in a document that somebody has edited since.
    fn put_new(&self, doc: &mut Doc) -> usize {
        let new = self.new.iter();
        // An address stays where somebody has edited the page around it.
        let telling =
            new.filter(|(old, now)| old.text.chars().count() >= TELLING && !asks_for_mail(now));
        let mut count = telling.map(|(old, now)| put(doc, old, now, false)).sum();
        let Doc::Page(page) = doc else { return count };
        for put in self.own.iter().filter(|p| p.sample.what == Fact::Address) {
            let here = Sample {
                text: put.now.clone(),
                what: Fact::Address,
            };
            count += match (self.map, self.map_off) {
                (true, _) => samples::put_page(page, &here, &put.now, true),
                (_, true) => samples::take_map(page, &put.now),
                _ => 0,
            };
        }
        count
    }
}

fn put(doc: &mut Doc, sample: &Sample, own: &str, map: bool) -> usize {
    match doc {
        Doc::Page(page) => samples::put_page(page, sample, own, map),
        Doc::Item { item, .. } => {
            samples::put_map(&mut item.data, sample, own)
                + samples::put_map(&mut item.seo, sample, own)
        }
    }
}

/// Everything in a document that a fact can stand in.
fn content(doc: &Doc) -> Result<Value, DbError> {
    Ok(match doc {
        Doc::Page(page) => serde_json::to_value((&page.tree, &page.seo))?,
        Doc::Item { item, .. } => serde_json::to_value((&item.data, &item.seo))?,
    })
}

/// The header and footer have no draft: visitors read a new text at once. So
/// it takes the same right and approval as in the appearance, except on a site
/// that nobody can open yet.
async fn may_change_frame(
    conn: &mut SqliteConnection,
    user: &AuthUser,
    bypass: &Bypass,
    site: &str,
) -> Res<()> {
    if crate::home::is_public(conn, site).await? {
        if !user.can(Permission::ManageAppearance) {
            return Err(ApiError::approval_required().into());
        }
        bypass
            .live(conn, user, site, site, "appearance.update")
            .await?;
    }
    Ok(())
}

async fn fill(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(site): Path<String>,
    Wire(facts): Wire<Facts>,
) -> Res<Json<Start>> {
    writer(&user, &site)?;
    let ip = ip.to_string();
    let actor = Actor::of(&user, &ip);
    let mut tx = user.begin(&state.pool).await?;
    let look = fill_in(&mut tx, actor, actor.user, &site, facts).await?;
    if look {
        may_change_frame(&mut tx, &user, &bypass, &site).await?;
    }
    let start = read(&mut tx, &site, &user.0.user_id).await?;
    let owed = crate::publish::owe_if(&state, look);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    owed.pay().await;
    Ok(Json(start))
}

/// Put the facts of this person everywhere, and say whether visitors read
/// them at once in the header or the footer.
async fn fill_in(
    tx: &mut SqliteConnection,
    actor: Actor<'_>,
    writer: &str,
    site: &str,
    Facts { facts, map }: Facts,
) -> Res<bool> {
    trade(tx, site).await?;
    // Rows from before one's own facts were kept stay as they are.
    let last = last_fill(tx, site).await?;
    let last = last.filter(|(_, places)| !places.own.is_empty());
    let (id, mut places) = last.map_or_else(|| (None, Places::default()), |(id, p)| (Some(id), p));
    let change = Change::of(&places, checked(facts, &places.own)?, map);

    let mut changed = 0;
    for target in everywhere(tx, site).await? {
        let Some(mut doc) = Doc::get_in(tx, &target).await? else {
            continue;
        };
        let was = content(&doc)?;
        let known = places.docs.iter().position(|place| place.target == target);
        // Nobody has edited it since, so it can begin at the example again.
        let mut back = None;
        if let Some(place) = known.map(|at| &places.docs[at]) {
            if place.at == stored_at(&doc) {
                let id = &place.version;
                if let Some(version) = versions::get_for(tx, site, &target, id).await? {
                    back = Some(versions::authors_of(tx, &version).await?);
                    doc.load_in(tx, version.snapshot).await?;
                }
            }
        }
        let edited = known.is_some() && back.is_none();
        // A page that was made since has one's own details from the start, and no
        // example to go back to.
        let late = known.is_none() && {
            let text = was.to_string();
            let mut own = places.own.iter().map(|put| &*put.now);
            own.any(|own| own.chars().count() >= TELLING && text.contains(own))
        };
        match edited || late {
            true => change.put_new(&mut doc),
            false => change.put_all(&mut doc),
        };
        if content(&doc)? == was {
            continue;
        }
        changed += 1;
        let version = match known {
            Some(_) => None,
            None => {
                let by = Some(writer);
                Some(versions::safety_in(tx, site, &target, by, BEFORE_BULK).await?)
            }
        };
        let author = Author {
            back: back.as_deref().filter(|_| change.returns),
            ..Author::user(writer)
        };
        let right = Right::Allowed(Because::NoLook);
        let doc = doc.update_in(tx, &author, right).await?;
        let at = stored_at(&doc);
        if let Some(version) = version.filter(|_| !late) {
            places.docs.push(Place {
                at,
                version,
                target,
            });
        } else if let Some(place) = known
            .filter(|_| back.is_some())
            .map(|k| &mut places.docs[k])
        {
            place.at = at;
        }
    }

    let mut frame = appearance::load_in(tx, site).await?;
    let was: Vec<String> = (frame.own_words().iter())
        .map(|text| (**text).clone())
        .collect();
    let revision = frame.revision();
    let known = places.around.as_ref();
    let back = known.filter(|(_, at)| *at == revision);
    if let Some((before, _)) = back {
        for (text, was) in frame.own_words().into_iter().zip(before) {
            text.clone_from(was);
        }
    }
    for text in frame.own_words() {
        match known.is_some() && back.is_none() {
            true => {
                for (old, now) in &change.new {
                    if old.text.chars().count() >= TELLING && !asks_for_mail(now) {
                        samples::put_text(text, old, now);
                    }
                }
            }
            false => {
                for put in &change.own {
                    samples::put_text(text, &put.sample, &put.now);
                }
            }
        }
    }
    let look = !frame.own_words().iter().map(|text| &**text).eq(&was);
    if look {
        changed += 1;
        let edited = known.is_some() && back.is_none();
        let after = appearance::write_in(tx, actor, site, frame).await?;
        places.around = match places.around.take() {
            Some(around) if edited => Some(around),
            Some((before, _)) => Some((before, after.revision())),
            None => Some((was, after.revision())),
        };
    }

    let news = !change.new.is_empty() || change.map != places.map || change.returns;
    places.own = change.own;
    places.map = change.map;
    // Hours like those of the example change no page, and are one's own from now on.
    // So is a mail address that no page asks for yet.
    let same = (places.own.iter())
        .any(|put| put.now == put.sample.text || asks_for_mail(&put.sample.text));
    if news && (id.is_some() || changed > 0 || same) {
        store(tx, writer, site, id.as_deref(), &places).await?;
    }
    if changed > 0 {
        let detail = format!("in {}", audit::counted(changed, "place"));
        record(tx, "site.facts", actor, site, &detail).await?;
    }
    Ok(look)
}

/// Facts that are put in one after the other are one change, to take back at
/// once. With none left there is nothing to take back.
async fn store(
    conn: &mut SqliteConnection,
    writer: &str,
    site: &str,
    id: Option<&str>,
    places: &Places,
) -> Result<(), DbError> {
    let now = gesso_db::now_ms();
    let json = serde_json::to_string(places)?;
    let query = match id {
        Some(id) => sqlx::query(
            "UPDATE fact_fills SET user_id = ?, at = ?, places_json = ?, undone_at = ? WHERE id = ?",
        )
        .bind(writer)
        .bind(now)
        .bind(json)
        .bind(places.own.is_empty().then_some(now))
        .bind(id.to_owned()),
        None => sqlx::query(
            "INSERT INTO fact_fills (id, site_id, user_id, at, places_json) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(new_id())
        .bind(site.to_owned())
        .bind(writer)
        .bind(now)
        .bind(json),
    };
    query.execute(conn).await?;
    Ok(())
}

async fn record(
    conn: &mut SqliteConnection,
    event: &str,
    actor: Actor<'_>,
    site: &str,
    detail: &str,
) -> Result<(), DbError> {
    audit::record(
        conn,
        event,
        Some(actor.user),
        Some(site),
        actor.ip,
        Some(detail),
    )
    .await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Undo {
    id: String,
}

impl WireBody for Undo {
    const MAX_BYTES: usize = 1024;

    fn validate(&self) -> Res<()> {
        validate_id(&self.id).map_err(|_| ApiError::not_found().into())
    }
}

#[derive(Serialize)]
struct Undone {
    /// Places that somebody has edited since. They stay as they are.
    kept: usize,
    #[serde(flatten)]
    start: Start,
}

async fn undo(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(site): Path<String>,
    Wire(Undo { id }): Wire<Undo>,
) -> Res<Json<Undone>> {
    writer(&user, &site)?;
    let ip = ip.to_string();
    let actor = Actor::of(&user, &ip);
    let mut tx = user.begin(&state.pool).await?;
    let (kept, look) = undo_in(&mut tx, actor, actor.user, &site, &id).await?;
    if look {
        may_change_frame(&mut tx, &user, &bypass, &site).await?;
    }
    let start = read(&mut tx, &site, &user.0.user_id).await?;
    let owed = crate::publish::owe_if(&state, look);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    owed.pay().await;
    Ok(Json(Undone { kept, start }))
}

/// How many places stay as they are, and whether the header or the footer changed.
async fn undo_in(
    tx: &mut SqliteConnection,
    actor: Actor<'_>,
    writer: &str,
    site: &str,
    id: &str,
) -> Res<(usize, bool)> {
    let last = last_fill(tx, site).await?.filter(|(last, _)| last == id);
    let (_, places) = last.ok_or_else(ApiError::not_found)?;
    let total = places.count();
    let mut back = 0;
    for Place {
        target,
        version,
        at,
    } in places.docs
    {
        let doc = Doc::get_in(tx, &target).await?;
        let Some(mut doc) = doc.filter(|doc| stored_at(doc) == at) else {
            continue;
        };
        let Some(version) = versions::get_for(tx, site, &target, &version).await? else {
            continue;
        };
        // What stood there is still by whoever wrote it.
        let authors = versions::authors_of(tx, &version).await?;
        let by = Author {
            back: Some(&authors),
            ..Author::user(writer)
        };
        doc.load_in(tx, version.snapshot).await?;
        let right = Right::Allowed(Because::WasHere);
        doc.update_in(tx, &by, right).await?;
        back += 1;
    }
    let mut look = false;
    if let Some((before, revision)) = places.around {
        let mut frame = appearance::load_in(tx, site).await?;
        if frame.revision() == revision {
            for (text, was) in frame.own_words().into_iter().zip(before) {
                *text = was;
            }
            appearance::write_in(tx, actor, site, frame).await?;
            look = true;
            back += 1;
        }
    }
    sqlx::query("UPDATE fact_fills SET undone_at = ? WHERE id = ?")
        .bind(gesso_db::now_ms())
        .bind(id)
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?;
    let detail = format!("in {}", audit::counted(back, "place"));
    record(tx, "site.facts.undo", actor, site, &detail).await?;
    Ok((total - back, look))
}

/// The header and the footer as they are, with the facts that are in place.
async fn around(conn: &mut SqliteConnection, site: &str) -> Res<(Vec<String>, Places)> {
    let mut look = appearance::load_in(conn, site).await?;
    let words = look
        .own_words()
        .iter()
        .map(|text| (**text).clone())
        .collect();
    let last = last_fill(conn, site).await?;
    Ok((words, last.map(|(_, places)| places).unwrap_or_default()))
}

/// Which of them is in the pages, by the example that it stands for.
fn in_place<'a>(
    places: &Places,
    samples: impl Iterator<Item = &'a str>,
) -> serde_json::Map<String, Value> {
    let mut out = serde_json::Map::new();
    for sample in samples {
        let own = places.own.iter().find(|put| put.sample.text == sample);
        out.insert(sample.to_owned(), json!(own.map_or(sample, |put| &put.now)));
    }
    out
}

/// The drafts get their own details with it, and it says which ones: only the
/// header and the footer have no draft, and so need the approval.
impl AtOnce for Facts {
    const NEEDS: Permission = Permission::ManageAppearance;

    fn target(&self, site: &str, _: Option<&str>) -> Option<String> {
        Some(site.to_owned())
    }

    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let (words, places) = around(conn, on.site).await?;
        let samples = self.facts.iter().map(|fact| fact.was.as_str());
        let shown = json!({
            "facts": in_place(&places, samples),
            "map": self.map.map(|_| places.map),
            "around": words,
        });
        Ok(Some(Face::new("Change your own details".to_owned(), shown)))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        fill_in(conn, by.actor, by.writer, on.site, self)
            .await
            .map(drop)
    }

    async fn look(&self, conn: &mut SqliteConnection, on: On<'_>, id: &str) -> Res<Value> {
        Ok(appearance::front_frame(conn, on.site, "", id).await?)
    }
}

impl AtOnce for Undo {
    const NEEDS: Permission = Permission::ManageAppearance;

    fn target(&self, site: &str, _: Option<&str>) -> Option<String> {
        Some(site.to_owned())
    }

    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let last = last_fill(conn, on.site).await?.map(|(id, _)| id);
        let (words, places) = around(conn, on.site).await?;
        let samples = places.own.iter().map(|put| put.sample.text.as_str());
        let shown = json!({
            "facts": in_place(&places, samples),
            "around": words,
        });
        let title = "Take your own details back".to_owned();
        Ok(Some(Face::new(title, shown).on(json!(last))))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        undo_in(conn, by.actor, by.writer, on.site, &self.id)
            .await
            .map(drop)
    }

    async fn look(&self, conn: &mut SqliteConnection, on: On<'_>, id: &str) -> Res<Value> {
        Ok(appearance::front_frame(conn, on.site, "", id).await?)
    }
}

mod reminders;
#[cfg(test)]
mod tests;
