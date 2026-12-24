//! The way of a new site to its first visitors: which made-up facts are still
//! in its pages, one's own put in all of these places at once, and which pages
//! can go online.

use crate::appearance;
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use crate::samples;
use axum::extract::{Path, State};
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
use sqlx::SqliteConnection;
use std::collections::{BTreeSet, HashMap};

/// A site that an import made can hold thousands of pages. The first ones are
/// enough to begin with, and the list of pages has them all.
const MOST: i64 = 300;
/// Longest fact, in characters.
const MAX_FACT: usize = 200;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site}/start", get(look))
        .route("/sites/{site}/start/facts", post(fill))
        .route("/sites/{site}/start/undo", post(undo))
}

/// A made-up text that is still there.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Left {
    #[serde(flatten)]
    sample: Sample,
    /// The page or the shared part it stands in, to open it there. `None` for
    /// what stands above and below every page.
    page_id: Option<String>,
    node_id: Option<String>,
}

#[derive(Serialize)]
struct Ready {
    id: String,
    title: String,
    slug: String,
    left: Vec<Left>,
    /// Ids of the pages in this list that its links and buttons lead to.
    leads: Vec<String>,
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
    online: bool,
    /// What has one right answer, in the order of the pages.
    facts: Vec<Sample>,
    pages: Vec<Ready>,
    /// There are more pages than these.
    more: bool,
    /// Posts of the starter that nobody has published.
    example_items: i64,
    /// The last time that facts were put in, as long as it can be taken back.
    filled: Option<Filled>,
}

/// Where facts were put, and what stood there before.
#[derive(Default, Serialize, Deserialize)]
struct Places {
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

async fn online(conn: &mut SqliteConnection, site: &str) -> Result<bool, DbError> {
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

async fn known(conn: &mut SqliteConnection, site: &str) -> Res<Vec<Sample>> {
    (sites::get_in(conn, site).await?).ok_or_else(ApiError::not_found)?;
    Ok(samples::known().map_err(|_| ApiError::internal())?)
}

async fn read(conn: &mut SqliteConnection, site: &str) -> Res<Start> {
    let known = known(conn, site).await?;
    let left_in = |page: &gesso_core::content::Page| -> Vec<Left> {
        let left = samples::in_page(&known, page).into_iter();
        left.map(|(sample, node_id)| Left {
            sample,
            page_id: Some(page.id.clone()),
            node_id,
        })
        .collect()
    };
    let mut parts = HashMap::new();
    for id in ids(conn, site, "part").await? {
        if let Some(part) = gesso_db::pages::get_in(conn, &id).await? {
            let left = samples::in_page(&known, &part);
            if !left.is_empty() {
                parts.insert(id, left);
            }
        }
    }
    let in_part = |id: &String| -> Vec<Left> {
        let left = parts.get(id).into_iter().flatten();
        left.map(|(sample, node_id): &(Sample, Option<String>)| Left {
            sample: sample.clone(),
            page_id: Some(id.clone()),
            node_id: node_id.clone(),
        })
        .collect()
    };
    let mut frame = appearance::load_in(conn, site).await?;
    let around = frame.parts_around();
    let words: Vec<Sample> = (frame.own_words().into_iter())
        .flat_map(|text| samples::found(&known, text))
        .collect();

    let mut all = ids(conn, site, "page").await?;
    let more = all.len() as i64 > MOST;
    all.truncate(MOST as usize);
    let mut pages = Vec::with_capacity(all.len());
    let mut hrefs = HashMap::new();
    for id in all {
        let Some(page) = gesso_db::pages::get_in(conn, &id).await? else {
            continue;
        };
        let mut left = left_in(&page);
        let used = gesso_core::parts::used(&page.tree, &page.seo);
        left.extend(used.iter().chain(&around).flat_map(in_part));
        left.extend(words.iter().map(|sample| Left {
            sample: sample.clone(),
            page_id: None,
            node_id: None,
        }));
        let mut seen: Vec<Sample> = Vec::new();
        left.retain(|left| {
            let new = !seen.contains(&left.sample);
            seen.push(left.sample.clone());
            new
        });
        let tree = gesso_core::changes::editor_tree(&page.tree, &page.seo);
        let tree = serde_json::to_value(&tree).map_err(DbError::from)?;
        let (links, _) = crate::render::hrefs(&tree);
        hrefs.insert(page.id.clone(), links);
        pages.push(Ready {
            id: page.id,
            title: page.title,
            slug: page.slug,
            left,
            leads: Vec::new(),
        });
    }
    let by_slug: HashMap<String, String> = pages
        .iter()
        .map(|page| (page.slug.clone(), page.id.clone()))
        .collect();
    for page in &mut pages {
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
    let menu = frame.links();
    pages.sort_by_cached_key(|page| {
        let at =
            |link: &appearance::MenuEntry| appearance::page_slug(&link.href) == Some(&page.slug);
        let at = menu.iter().position(at).unwrap_or(usize::MAX);
        (!page.slug.is_empty(), at, page.title.clone())
    });
    let mut facts: Vec<Sample> = Vec::new();
    for left in pages.iter().flat_map(|page| &page.left) {
        if left.sample.what.is_one() && !facts.contains(&left.sample) {
            facts.push(left.sample.clone());
        }
    }
    facts.sort_by_key(|fact| fact.what);
    let example_items = sqlx::query_scalar(
        "SELECT count(*) FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE c.site_id = ? AND i.sample AND i.deleted_at IS NULL AND i.published_at IS NULL",
    )
    .bind(site)
    .fetch_one(&mut *conn)
    .await
    .map_err(DbError::from)?;
    let last = last_fill(conn, site).await?;
    Ok(Start {
        online: online(conn, site).await?,
        facts,
        pages,
        more,
        example_items,
        filled: last.map(|(id, places)| Filled {
            id,
            places: places.count(),
        }),
    })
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

fn publisher(user: &AuthUser, site: &str) -> Result<(), ApiError> {
    user.require(Permission::Publish)?;
    validate_id(site).map_err(|_| ApiError::not_found())
}

async fn look(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Start>> {
    publisher(&user, &site)?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let start = read(&mut tx, &site).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(start))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Own {
    what: Fact,
    /// The made-up one.
    was: String,
    now: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Facts {
    facts: Vec<Own>,
}

impl WireBody for Facts {
    const MAX_BYTES: usize = 64 * 1024;

    fn validate(&self) -> Res<()> {
        match self.facts.len() {
            1..=50 => Ok(()),
            _ => Err(Fail::field("facts", "Send between 1 and 50 facts.")),
        }
    }
}

/// The facts as they go into the pages. A field is named by its place in the list.
fn checked(known: &[Sample], facts: Vec<Own>) -> Res<Vec<(Sample, String)>> {
    let mut out = Vec::with_capacity(facts.len());
    for (at, fact) in facts.into_iter().enumerate() {
        let refuse = |why: &'static str| Fail::field(format!("facts.{at}"), why);
        let sample = Sample {
            text: fact.was,
            what: fact.what,
        };
        let is_sample = known.contains(&sample)
            || sample.what == Fact::Mail && samples::addresses(&sample.text).eq([&*sample.text]);
        if !sample.what.is_one() || !is_sample {
            return Err(refuse("That is no example of a starter."));
        }
        let now = fact.now.split_whitespace().collect::<Vec<_>>().join(" ");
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
            return Err(refuse("Write a mail address, like name@example.com."));
        }
        if now != sample.text {
            out.push((sample, now));
        }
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

/// What stands around every page has no draft. Before the first page is online
/// nobody sees a change of it.
async fn may_change_frame(
    conn: &mut SqliteConnection,
    (user, bypass): (&AuthUser, &Bypass),
    site: &str,
) -> Res<()> {
    if online(conn, site).await? {
        let live = bypass.live(conn, user, site, site, "appearance.update");
        live.await?;
    }
    Ok(())
}

async fn fill(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(site): Path<String>,
    Wire(Facts { facts }): Wire<Facts>,
) -> Res<Json<Start>> {
    publisher(&user, &site)?;
    let ip = ip.to_string();
    let actor = Actor::of(&user, &ip);
    let mut tx = user.begin(&state.pool).await?;
    let facts = checked(&known(&mut tx, &site).await?, facts)?;
    let mut places = Places::default();
    for target in everywhere(&mut tx, &site).await? {
        let Some(mut doc) = Doc::get_in(&mut tx, &target).await? else {
            continue;
        };
        let mut count = 0;
        for (sample, own) in &facts {
            count += match &mut doc {
                Doc::Page(page) => samples::put_page(page, sample, own),
                Doc::Item { item, .. } => {
                    samples::put_map(&mut item.data, sample, own)
                        + samples::put_map(&mut item.seo, sample, own)
                }
            };
        }
        if count > 0 {
            let by = Some(actor.user);
            let version = versions::safety_in(&mut tx, &site, &target, by, BEFORE_BULK).await?;
            let doc = doc
                .update_in(
                    &mut tx,
                    &Author::user(actor.user),
                    Right::Allowed(Because::NoLook),
                )
                .await?;
            places.docs.push(Place {
                at: stored_at(&doc),
                version,
                target,
            });
        }
    }
    let mut frame = appearance::load_in(&mut tx, &site).await?;
    let before: Vec<String> = frame
        .own_words()
        .iter()
        .map(|text| (**text).clone())
        .collect();
    let mut count = 0;
    for (sample, own) in &facts {
        for text in frame.own_words() {
            count += samples::put_text(text, sample, own);
        }
    }
    if count > 0 {
        may_change_frame(&mut tx, (&user, &bypass), &site).await?;
        let after = appearance::write_in(&mut tx, actor, &site, frame).await?;
        places.around = Some((before, after.revision()));
    }
    if places.count() > 0 {
        sqlx::query(
            "INSERT INTO fact_fills (id, site_id, user_id, at, places_json) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(new_id())
        .bind(&site)
        .bind(actor.user)
        .bind(gesso_db::now_ms())
        .bind(serde_json::to_string(&places).map_err(DbError::from)?)
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?;
        let detail = format!("in {}", audit::counted(places.count(), "place"));
        record(&mut tx, "site.facts", actor, &site, &detail).await?;
    }
    let start = read(&mut tx, &site).await?;
    let owed = crate::publish::owe_if(&state, places.around.is_some());
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    owed.pay().await;
    Ok(Json(start))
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
struct Undo {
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
    publisher(&user, &site)?;
    let ip = ip.to_string();
    let actor = Actor::of(&user, &ip);
    let mut tx = user.begin(&state.pool).await?;
    let last = last_fill(&mut tx, &site)
        .await?
        .filter(|(last, _)| *last == id);
    let (_, places) = last.ok_or_else(ApiError::not_found)?;
    let total = places.count();
    let mut back = 0;
    for Place {
        target,
        version,
        at,
    } in places.docs
    {
        let doc = Doc::get_in(&mut tx, &target).await?;
        let Some(mut doc) = doc.filter(|doc| stored_at(doc) == at) else {
            continue;
        };
        let Some(version) = versions::get_for(&mut tx, &site, &target, &version).await? else {
            continue;
        };
        // What stood there is still by whoever wrote it.
        let authors = versions::authors_of(&mut tx, &version).await?;
        let by = Author {
            back: Some(&authors),
            ..Author::user(actor.user)
        };
        doc.load_in(&mut tx, version.snapshot).await?;
        let right = Right::Allowed(Because::WasHere);
        doc.update_in(&mut tx, &by, right).await?;
        back += 1;
    }
    let mut look = false;
    if let Some((before, revision)) = places.around {
        let mut frame = appearance::load_in(&mut tx, &site).await?;
        if frame.revision() == revision {
            may_change_frame(&mut tx, (&user, &bypass), &site).await?;
            for (text, was) in frame.own_words().into_iter().zip(before) {
                *text = was;
            }
            appearance::write_in(&mut tx, actor, &site, frame).await?;
            look = true;
            back += 1;
        }
    }
    sqlx::query("UPDATE fact_fills SET undone_at = ? WHERE id = ?")
        .bind(gesso_db::now_ms())
        .bind(&id)
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?;
    let detail = format!("in {}", audit::counted(back, "place"));
    record(&mut tx, "site.facts.undo", actor, &site, &detail).await?;
    let start = read(&mut tx, &site).await?;
    let owed = crate::publish::owe_if(&state, look);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    owed.pay().await;
    Ok(Json(Undone {
        kept: total - back,
        start,
    }))
}

#[cfg(test)]
mod tests;
