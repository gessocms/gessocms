//! A draft as it would be on the site: `GET /pages/{id}/preview` and
//! `/items/{id}/preview` answer with its page, `/checks` with what to look at
//! before it goes live. Both put the page together exactly like a publish.

use super::nearby::Nearby;
use super::seen;
use super::site::{Ask, Filled, Instead, Row, Shown as Wanted, Site, Uses, Which};
use super::{blocking, PublishError};
use crate::auth::{AuthUser, Part};
use crate::http::wire::{Fail, Res};
use crate::http::{ApiError, AppState, Turn};
use crate::render::{self, bound};
use crate::subject::{Facts, Subject};
use axum::extract::{Query, State};
use axum::http::{header, HeaderName, HeaderValue};
use axum::response::Html;
use axum::{Extension, Json};
use gesso_core::content::value::references;
use gesso_core::content::{address, Collection, Shape, Target, TargetKind};
use gesso_core::languages::Languages;
use gesso_core::reach::Reach;
use gesso_core::zone::Zone;
use gesso_db::listing::{self, Choice};
use gesso_db::published::{self, PublishedItem, PublishedRow};
use gesso_db::releases::{self, Belongs};
use gesso_db::standing::Pending;
use gesso_db::targets::Doc;
use gesso_db::{addresses, drafts, items, translations, DbError};
use gesso_db::{own_roles, parts};
use gesso_render::FieldValue;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

mod along;
mod elsewhere;
mod first;
mod guests;
mod local;
mod readable;
pub(crate) mod samples;
mod translated;
mod waiting;

pub(crate) use guests::shown;
pub(crate) use local::published as tree_online;
pub(crate) use waiting::{but_me_in, held, is_translated, list_page, others_in, Others};

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Look {
    /// The item a template shows. Without it, the first one of a list.
    item: Option<String>,
    /// Page of the list that is spread over pages.
    page: Option<u32>,
    /// Somebody asked for the pictures that a draft of an app takes from other
    /// sites. Until then the browser may not load them.
    #[serde(default)]
    outside: bool,
    /// The name of the website that it is shown on, when that is another one.
    #[serde(skip)]
    called: Option<String>,
}

/// What is around a draft, and who looks at it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Around {
    /// The live site, with drafts in the lists that would be empty.
    Editor,
    /// The live site, for somebody without an account.
    Live,
    /// Every other draft too.
    Drafts,
}

impl Around {
    /// Somebody who works on a part of the site does not meet the drafts of
    /// others in it.
    fn of(reach: &Reach) -> Self {
        match reach.is_limited() {
            true => Self::Live,
            false => Self::Editor,
        }
    }
}

/// The language that a draft is in, on a site with several. Lists, the pages that
/// lead to it and what goes online with it are those of the same language.
#[derive(Clone, PartialEq, Eq)]
struct Speech {
    all: Languages,
    lang: String,
}

impl Speech {
    async fn of(conn: &mut SqliteConnection, facts: &Facts) -> Result<Option<Self>, DbError> {
        let (site, slug) = (&facts.site, &facts.slug);
        let lang = match facts.target.kind {
            TargetKind::Item => translations::language_of_item(conn, site, slug).await?,
            TargetKind::Page => {
                translations::language_of(conn, site, &facts.target.id, slug).await?
            }
        };
        let Some(lang) = lang else {
            return Ok(None);
        };
        let all = translations::languages_in(conn, site).await?;
        Ok(Some(Self { all, lang }))
    }

    /// Where the page is that the main language has at `path`, as long as it
    /// has the same address in both.
    fn place(speech: Option<&Self>, path: &str) -> String {
        speech.map_or_else(|| path.to_owned(), |own| own.all.put(&own.lang, path))
    }

    /// How the slugs of its items begin: `pt-br/`, or nothing in the main one.
    fn before(&self) -> String {
        let folder = self.all.folder(&self.lang);
        folder.map_or_else(String::new, |folder| folder + "/")
    }
}

/// The site as it would be if one draft went live now.
struct Draft {
    doc: Doc,
    facts: Facts,
    speech: Option<Speech>,
    site: Site,
    /// The draft, when it is a page of the site.
    row: Option<Arc<Row>>,
    /// The item that is shown: the draft itself, or the sample of a template.
    item: Option<PublishedItem>,
    /// Place in `Site::schema` of the collection whose items the page lays out.
    shape: Option<usize>,
    /// Without the outer slashes; `None` when it has no page to show.
    path: Option<String>,
    /// Its page, when it has one.
    filled: Option<Filled>,
}

pub(crate) fn broken(err: PublishError) -> ApiError {
    match err {
        PublishError::Db(err) => err.into(),
        err => {
            tracing::error!(error = %err, "could not put a draft together");
            ApiError::internal()
        }
    }
}

fn designs_of(rows: Vec<(String, PublishedRow)>) -> Result<Vec<(String, Row)>, PublishError> {
    let rows = rows.into_iter();
    rows.map(|(id, row)| Ok((id, Row::new(row)?))).collect()
}

/// What a stored draft is like once it is published.
pub(super) fn as_row(page: &gesso_core::content::Page) -> Result<PublishedRow, DbError> {
    Ok(PublishedRow {
        id: page.id.clone(),
        site_id: page.site_id.clone(),
        slug: page.slug.clone(),
        title: page.title.clone(),
        tree_json: serde_json::to_string(&page.tree)?,
        seo_json: serde_json::to_string(&page.seo)?,
        published_at: page.updated_at,
    })
}

/// Put the shared parts in a row. One that was never published has to go live
/// with a draft, so its own draft is shown there.
async fn place(
    pool: &sqlx::SqlitePool,
    row: &mut PublishedRow,
    version: parts::Version,
) -> Result<(), DbError> {
    let mut conn = pool.acquire().await?;
    let site = row.site_id.clone();
    parts::place_in(&mut conn, &site, std::iter::once(row), version).await
}

/// Which version of a page or an item is put together.
#[derive(Clone, Copy, PartialEq)]
enum Of {
    Draft,
    /// What visitors see now.
    Live,
}

impl Draft {
    async fn load(
        state: &AppState,
        reach: &Reach,
        target: &Target,
        sample: Option<&str>,
        number: u32,
    ) -> Res<Self> {
        let around = Around::of(reach);
        Self::within(state, reach, target, sample, Of::Draft, around, number).await
    }

    /// What the draft would be if it said `after`.
    async fn if_it_said(state: &AppState, reach: &Reach, target: &Target, after: Doc) -> Res<Self> {
        let (of, around) = (Of::Draft, Around::of(reach));
        Self::made(
            state,
            reach,
            target,
            None,
            (of, Some(after), Instead::default()),
            around,
            1,
        )
        .await
    }

    /// With page `number` of its list. It reads what this page shows and what it
    /// leads to, not the site around it.
    async fn within(
        state: &AppState,
        reach: &Reach,
        target: &Target,
        sample: Option<&str>,
        of: Of,
        around: Around,
        number: u32,
    ) -> Res<Self> {
        Self::made(
            state,
            reach,
            target,
            sample,
            (of, None, Instead::default()),
            around,
            number,
        )
        .await
    }

    async fn made(
        state: &AppState,
        reach: &Reach,
        target: &Target,
        sample: Option<&str>,
        (of, says, instead): (Of, Option<Doc>, Instead),
        around: Around,
        number: u32,
    ) -> Res<Self> {
        let pool = &state.pool;
        let mut conn = pool.acquire().await.map_err(DbError::from)?;
        let (mut doc, mut facts) = Facts::draft(&mut conn, target).await?;
        let another = says.is_some();
        if let Some(after) = says {
            doc = after;
        } else if of == Of::Live {
            doc = (doc.live_in(&mut conn).await?).ok_or_else(ApiError::not_found)?;
        }
        if another || of == Of::Live {
            facts.slug = match &doc {
                Doc::Page(page) => page.slug.clone(),
                Doc::Item { item, .. } => item.slug.clone(),
            };
        }
        let site = gesso_db::sites::get_in(&mut conn, &facts.site)
            .await?
            .ok_or_else(ApiError::not_found)?;
        let schema = published::site_schema_in(&mut conn, &facts.site).await?;
        let shape = match &facts.collection {
            Some(id) => schema.iter().position(|s| &s.collection.id == id),
            None => None,
        };
        let chosen = match target.kind {
            TargetKind::Item => Some(target.id.as_str()),
            TargetKind::Page => sample,
        };
        let at_path =
            translations::place_of(&mut conn, &facts.site, &target.id, &facts.slug).await?;
        // Its own item is let in at the door.
        let reach = match target.kind {
            TargetKind::Item => &Reach::Everywhere,
            TargetKind::Page => reach,
        };
        let item = match (shape, chosen) {
            (Some(at), chosen) => {
                bound::sample(&mut conn, reach, &schema[at].collection, &at_path, chosen).await?
            }
            (None, Some(_)) => {
                return Err(ApiError::bad_request("This page does not lay out items.").into());
            }
            (None, None) => None,
        };
        let speech = Speech::of(&mut conn, &facts).await?;
        let mut item = item.map(|(item, _)| item);
        let own_item = matches!(doc, Doc::Item { .. });
        if let Some(item) = item.as_mut().filter(|_| own_item) {
            item.slug.clone_from(&facts.slug);
        }
        drop(conn);

        let all_drafts = around == Around::Drafts;
        let mut templates = match (&facts.collection, all_drafts) {
            (None, _) => Vec::new(),
            (Some(_), true) => drafts::template_rows(pool, &facts.site).await?,
            (Some(_), false) => published::template_rows(pool, &facts.site).await?,
        };
        templates.retain(|(key, _)| {
            let collection = key.split('/').next();
            facts.collection.as_deref() == collection
        });
        let mut row = None;
        if let Doc::Page(page) = &doc {
            let mut own = as_row(page)?;
            let version = match (of, all_drafts) {
                (Of::Live, _) => parts::Version::Live,
                (Of::Draft, false) => parts::Version::Next,
                (Of::Draft, true) => parts::Version::Draft,
            };
            place(pool, &mut own, version).await?;
            match &facts.collection {
                Some(id) => templates = vec![(id.clone(), own)],
                None => row = Some(own),
            }
        }
        let (row, templates) = blocking(move || {
            let row = row.map(Row::new).transpose()?;
            Ok((row.map(Arc::new), designs_of(templates)?))
        })
        .await
        .map_err(broken)?;

        let own = Uses {
            collections: shape
                .map(|at| schema[at].collection.slug.clone())
                .into_iter()
                .collect(),
            ..Uses::default()
        };
        let mut only = vec![&own];
        match &facts.collection {
            Some(id) => only.extend(
                (templates.iter())
                    .filter(|(key, _)| key.split('/').next() == Some(id))
                    .map(|(_, row)| &row.uses),
            ),
            None => only.extend(row.iter().map(|row| &row.uses)),
        }
        let path = match shape {
            Some(at) => (item.as_ref()).and_then(|item| schema[at].collection.path_of(&item.slug)),
            None => Some(facts.slug.clone()),
        };
        let stand_ins = around == Around::Editor && matches!(doc, Doc::Page(_));
        let ask = Ask {
            base_url: None,
            default_url: state.config.site_url.as_deref(),
            pretty: false,
            media_dir: Some(&state.media_dir),
            only: Some(&only),
            // The live version of an item is among the live items.
            drafts: (facts.collection.clone().zip(item.clone()))
                .filter(|_| of == Of::Draft || !own_item)
                .into_iter()
                .collect(),
            // An item is shown with what visitors get around it.
            stand_ins,
            all_drafts,
            out: Some(&state.public_dir),
            near: Some(Nearby::new(&facts.site, all_drafts, row.as_deref()).from(path.as_deref())),
            part: None,
            instead,
        };
        let site = Site::load(pool, site, &[], &templates, ask)
            .await
            .map_err(broken)?;
        let what = match &item {
            Some(item) => Some(Which::Item(item.id.clone())),
            None => row.clone().map(Which::Page),
        };
        let shown = path.clone().zip(what);
        let shown = shown.map(|(path, what)| Wanted { what, path, number });
        let mut named: Vec<String> = item.iter().map(|item| item.id.clone()).collect();
        if let (Doc::Item { item, .. }, Some(at)) = (&doc, shape) {
            let links = references(&schema[at].fields, &item.data);
            named.extend(links.into_iter().map(|link| link.id.to_owned()));
        }
        let (mut site, mut filled) =
            (site.fill(shown.into_iter().collect(), named).await).map_err(broken)?;
        if let (true, Some(row), Some(speech)) = (stand_ins, &row, &speech) {
            let mut conn = pool.acquire().await.map_err(DbError::from)?;
            also_empty(&mut conn, &mut site, row, speech).await?;
        }
        Ok(Self {
            doc,
            facts,
            speech,
            site,
            row,
            item,
            shape,
            path,
            filled: filled.pop().flatten(),
        })
    }

    fn shape(&self) -> Option<&Shape> {
        self.shape.map(|at| &self.site.schema[at])
    }
}

/// The lists of a page that are empty in its own language, while another one has
/// something to show there.
async fn also_empty(
    conn: &mut SqliteConnection,
    site: &mut Site,
    row: &Row,
    speech: &Speech,
) -> Result<(), DbError> {
    let listed = site.schema.iter().map(|shape| &shape.collection);
    let listed = listed.filter(|c| row.uses.collections.contains(&c.slug));
    let mut empty = Vec::new();
    // Slugs of a language are next to each other in the index.
    let before = speech.before();
    let own = match before.is_empty() {
        true => "instr(slug, '/') = 0 AND ?2 = ''",
        false => "slug > ?2 AND slug < rtrim(?2, '/') || '0'",
    };
    let here = format!("FROM items WHERE collection_id = ?1 AND deleted_at IS NULL AND {own}");
    let sql = format!(
        "SELECT NOT EXISTS (SELECT 1 {here} AND published_at IS NOT NULL)
            AND EXISTS (SELECT 1 {here})"
    );
    for collection in listed.filter(|c| !site.drafts_of.contains(&c.slug)) {
        let waits: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(sql.as_str()))
            .bind(&collection.id)
            .bind(&before)
            .fetch_one(&mut *conn)
            .await?;
        if waits {
            empty.push(collection.slug.clone());
        }
    }
    site.drafts_of.extend(empty);
    Ok(())
}

/// Whether an app made this draft and no person has read it.
async fn is_unread(state: &AppState, target: &Target) -> Res<bool> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    Ok(gesso_db::pending::unread_in(&mut conn, target)
        .await?
        .is_some())
}

type Seen = ([(HeaderName, HeaderValue); 3], Html<String>);

/// What visitors see at a page or an item, as it would be with a change that
/// nobody made yet. What is new in it has a frame.
pub(crate) async fn with_change(state: &AppState, target: &Target, instead: Instead) -> Res<Seen> {
    let reach = &Reach::Everywhere;
    let live = (Of::Live, None, Instead::default());
    let mut now = Draft::made(state, reach, target, None, live, Around::Live, 1).await?;
    let of = (Of::Live, None, instead);
    let draft = Draft::made(state, reach, target, None, of, Around::Live, 1).await?;
    let filled = now.filled.take();
    respond(draft, 1, false, move |html| {
        let before = filled.and_then(|filled| now.site.html(&filled.page).ok());
        match before {
            Some(before) => first::marked(&before, html),
            None => html,
        }
    })
    .await
}

/// The page of a draft as visitors would see it, without anything that runs.
pub(super) async fn preview(
    State(state): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Subject(target): Subject,
    Query(look): Query<Look>,
) -> Res<Seen> {
    shown_as(&state, &reach, &target, &look, |html| html).await
}

/// The same on a website of this name, as `say` changes it.
pub(crate) async fn preview_as(
    state: &AppState,
    target: &Target,
    name: String,
    say: impl FnOnce(String) -> String + Send + 'static,
) -> Res<Seen> {
    let look = Look {
        called: Some(name),
        ..Look::default()
    };
    shown_as(state, &Reach::Everywhere, target, &look, say).await
}

async fn shown_as(
    state: &AppState,
    reach: &Reach,
    target: &Target,
    look: &Look,
    say: impl FnOnce(String) -> String + Send + 'static,
) -> Res<Seen> {
    let number = look.page.unwrap_or(1).max(1);
    let mut draft = Draft::load(state, reach, target, look.item.as_deref(), number).await?;
    if draft.path.is_none() {
        let why = match (&draft.item, draft.shape()) {
            (None, Some(_)) => {
                "Nothing of this content type is there yet. Add one to see it in the layout."
            }
            _ => "This content type has no pages of its own. Give it a web address first.",
        };
        return Err(ApiError::conflict(why).into());
    }
    if let Some(name) = &look.called {
        draft.site.render.name.clone_from(name);
    }
    let closed = !look.outside && is_unread(state, target).await?;
    respond(draft, number, closed, say).await
}

async fn respond(
    mut draft: Draft,
    number: u32,
    closed: bool,
    say: impl FnOnce(String) -> String + Send + 'static,
) -> Res<Seen> {
    let filled = draft.filled.take();
    let filled = filled.filter(|filled| number <= filled.pages.max(1));
    let filled = filled.ok_or_else(ApiError::not_found)?;
    let shown = blocking(move || {
        let html = say(draft.site.html(&filled.page)?);
        draft.site.texts.check()?;
        Ok(match closed {
            true => (
                gesso_render::closed(&html),
                gesso_render::SitePolicy::unread_preview(),
            ),
            false => {
                let policy = draft.site.preview_policy(&filled.page);
                (html, policy)
            }
        })
    });
    let (html, policy) = shown.await.map_err(broken)?;
    let policy = HeaderValue::from_str(&policy).map_err(|_| ApiError::internal())?;
    let headers = [
        (header::CONTENT_SECURITY_POLICY, policy),
        (
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("SAMEORIGIN"),
        ),
        (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
    ];
    Ok((headers, Html(html)))
}

/// The page of a draft as visitors would get it, or nothing for something
/// without a page of its own.
pub(crate) async fn draft_html(state: &AppState, reach: &Reach, target: &Target) -> Res<String> {
    let mut draft = Draft::load(state, reach, target, None, 1).await?;
    let filled = draft.filled.take().ok_or_else(ApiError::not_found)?;
    let shown = blocking(move || {
        let html = draft.site.html(&filled.page)?;
        draft.site.texts.check()?;
        Ok(html)
    });
    Ok(shown.await.map_err(broken)?)
}

/// How much a finding matters.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
enum Level {
    /// Publishing refuses the draft.
    Stop,
    /// Visitors would notice.
    Warn,
    /// Good to know.
    Note,
}

#[derive(Serialize)]
struct Finding {
    /// Stable name for programs.
    code: String,
    level: Level,
    /// A word or two for a list of checks.
    title: &'static str,
    message: String,
    /// Keys of the fields it is about.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fields: Vec<String>,
    /// Ids of the blocks it is about.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    nodes: Vec<String>,
    /// Addresses it is about.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    links: Vec<String>,
    /// Ids of drafts. It is settled once one of them goes out too.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    drafts: Vec<String>,
    /// The texts and pictures of an example it is about, each with its place.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    samples: Vec<samples::Left>,
    /// Other places that have to change as well.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    places: Vec<elsewhere::Place>,
    /// Changes of head office for many locations that it is about.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    changes: Vec<local::Many>,
    /// Where the translation that it is about stands beside its original.
    #[serde(skip_serializing_if = "Option::is_none")]
    translation: Option<translated::Beside>,
    /// Visitors see the same now, at the same place.
    known: bool,
}

impl Finding {
    fn new(level: Level, code: &str, title: &'static str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            level,
            title,
            message: message.into(),
            fields: Vec::new(),
            nodes: Vec::new(),
            links: Vec::new(),
            drafts: Vec::new(),
            samples: Vec::new(),
            places: Vec::new(),
            changes: Vec::new(),
            translation: None,
            known: false,
        }
    }

    /// Whether `live`, the findings of what visitors see now, say this too.
    /// What a translation lacks is said each time: the original can have got it
    /// after the translation went online.
    fn is_in(&self, live: &[Finding]) -> bool {
        if self.code == translated::LACKS {
            return false;
        }
        // A field can name one draft that visitors missed before, and a new one.
        let named = |f: &Self| f.code == "reference_draft";
        let places = |f: &Self| -> BTreeSet<String> {
            let drafts = named(f).then_some(&f.drafts);
            [&f.nodes, &f.links, &f.fields]
                .into_iter()
                .chain(drafts)
                .flatten()
                .cloned()
                .collect()
        };
        let own = places(self);
        let same = live.iter().filter(|f| f.code == self.code);
        if own.is_empty() || self.code == "binding" {
            return same
                .into_iter()
                .any(|f| f.message == self.message && places(f).is_superset(&own));
        }
        same.flat_map(places)
            .collect::<BTreeSet<_>>()
            .is_superset(&own)
    }

    fn fields(mut self, fields: Vec<String>) -> Self {
        self.fields = fields;
        self
    }

    fn nodes(mut self, nodes: Vec<String>) -> Self {
        self.nodes = nodes;
        self
    }

    fn links(mut self, links: Vec<String>) -> Self {
        self.links = links;
        self
    }

    fn drafts(mut self, drafts: Vec<String>) -> Self {
        self.drafts = drafts;
        self
    }
}

/// Everything to look at before this draft goes live, the worst first, and
/// whether it can go out without another question.
pub(super) async fn checks(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    _turn: Turn,
    Subject(target): Subject,
    Query(look): Query<Look>,
) -> Res<Json<Value>> {
    let sample = look.item.as_deref();
    let number = look.page.unwrap_or(1).max(1);
    let draft = Draft::load(&state, &user.0.reach(), &target, sample, number).await?;
    let checked = looked_at(&state, &user, (&target, None), draft, (sample, number)).await?;
    Ok(Json(checked))
}

/// The same for a draft that would say `after`, before anybody keeps what makes
/// it say so.
pub(crate) async fn checks_if(
    state: &AppState,
    user: &AuthUser,
    target: &Target,
    after: Doc,
) -> Res<Value> {
    let draft = Draft::if_it_said(state, &user.0.reach(), target, after.clone()).await?;
    looked_at(state, user, (target, Some(&after)), draft, (None, 1)).await
}

async fn looked_at(
    state: &AppState,
    user: &AuthUser,
    (target, after): (&Target, Option<&Doc>),
    draft: Draft,
    (sample, number): (Option<&str>, u32),
) -> Res<Value> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let seen = seen::token(&mut conn, target).await?;
    drop(conn);
    // What visitors could press, for the places that say it too.
    let says = draft.doc.clone();
    let drafts = named_drafts(state, &draft).await?;
    let mut with = Offers::default();
    with.first(state, &draft, &drafts).await?;
    let Examined {
        path,
        facts,
        row,
        mut findings,
        hidden,
    } = examine(state, draft, drafts).await?;
    with.linked(state, &facts, &hidden).await?;
    with.settle(state, &facts, &mut findings).await?;
    let reach = user.0.reach();
    with.only(state, &reach).await?;
    let going = along::Going {
        site: &facts.site,
        ids: std::slice::from_ref(&facts.target.id),
        collection: (facts.collection.as_deref()).filter(|_| facts.target.kind == TargetKind::Item),
    };
    along::look(state, user, going, row.as_deref(), &mut with.0).await?;
    unnamed(state, &reach, &mut findings).await?;
    for offer in &mut with.0 {
        unnamed(state, &reach, &mut offer.findings).await?;
    }
    let mut waiting = waiting::of(state, user, &facts, after).await?;
    // The menu is not theirs to change, and its page not theirs to publish.
    if reach.is_limited() {
        (waiting.menu, waiting.list, waiting.languages) = (None, None, None);
    }
    // Putting the page together once more is only worth it when there is
    // something to compare.
    let asks = |f: &Finding| f.level != Level::Stop;
    if waiting.standing.public && findings.iter().any(asks) {
        let around = Around::of(&reach);
        let live = Draft::within(state, &reach, target, sample, Of::Live, around, number).await?;
        let named = named_drafts(state, &live).await?;
        let live = examine(state, live, named).await?.findings;
        for f in findings.iter_mut().filter(|f| asks(f)) {
            f.known |= f.is_in(&live);
        }
    }
    if waiting.standing.public {
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        findings.extend(elsewhere::still_there(&mut conn, target, &says, &reach).await?);
    }
    findings.sort_by_key(|f| (f.level, f.known));
    let clear = |f: &Finding| f.level == Level::Note || (f.level == Level::Warn && f.known);
    let at_once = waiting.plain && findings.iter().all(clear);
    let (address, _) = super::address_of(state, &facts).await?;
    let path = path.as_deref().map(address::url_path);
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let site = super::address_of_site(state, &mut conn, &facts.site).await?;
    drop(conn);
    Ok(json!({
        // What this answer is about. Publishing sends it back.
        "seen": seen,
        "url": path.as_ref().and_then(|path| Some(site? + path)),
        "path": path,
        "live": address,
        "findings": findings,
        "drafts": with.0,
        "standing": waiting.standing,
        "waiting": waiting.others,
        "plan": waiting.plan,
        "release": waiting.release,
        "review": waiting.review,
        "menu": waiting.menu,
        "languages": waiting.languages,
        "list": waiting.list,
        "shownOn": waiting.shown_on,
        "lays": waiting.lays,
        "atOnce": at_once,
    }))
}

struct Examined {
    path: Option<String>,
    facts: Facts,
    row: Option<Arc<Row>>,
    findings: Vec<Finding>,
    hidden: Hidden,
}

/// What one version of a page or an item says about itself, and its finished
/// page about the site.
async fn examine(state: &AppState, draft: Draft, drafts: Vec<Choice>) -> Res<Examined> {
    let mut findings = refusals(state, &draft.doc).await?;
    findings.extend(deleted_files(state, &draft.doc).await?);
    if matches!(draft.doc, Doc::Page(_)) {
        let lost = crate::seo::lost_addresses(state, &draft.facts.target.id).await?;
        findings.extend(old_addresses(&lost));
    }
    if let Doc::Page(page) = &draft.doc {
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        for part in part_drafts(&mut conn, page).await? {
            findings.extend(hidden_parts(vec![part]));
        }
    }
    let (draft, found, linked, below) = blocking(move || {
        let mut found = Vec::new();
        let mut linked = Linked::default();
        template(&draft, &mut found);
        if let Doc::Page(page) = &draft.doc {
            let row = as_row(page)?.parse()?;
            let tree = render::tree_with_props(&row);
            let no_page = !page.has_address();
            let trade = draft.site.trade();
            along::written(&tree, &page.title, &page.seo, no_page, trade, &mut found);
            along::code_gone(&tree, &draft.site.render, &mut found);
            let shell = &draft.site.render.shell;
            let filled = draft.filled.as_ref();
            let night = filled.and_then(|filled| gesso_render::night(shell, &filled.page.tree));
            let (theme, design) = (shell.theme.as_ref(), &shell.design);
            let root = draft.doc.node();
            found.extend(readable::hard_to_read(&root, theme, design, night.as_ref()));
        }
        bindings(&draft, &mut found);
        content(&draft, &drafts, &mut found);
        empty_lists(&draft, &mut found);
        if let Some(filled) = &draft.filled {
            lists(&draft.site.schema, filled, &mut found);
            linked = Linked::on(&draft, &draft.site.html(&filled.page)?);
        }
        draft.site.texts.check()?;
        // The pages of services at a location, and those that it wrote.
        let below = draft.site.below().into_iter().map(|below| below.path);
        let below: Vec<String> = below.filter(|path| linked.has(path)).collect();
        Ok((draft, found, linked, below))
    })
    .await
    .map_err(broken)?;
    findings.extend(found);
    findings.extend(of_addons(state, &draft.doc).await?);
    let near = draft.site.near.as_ref();
    let mut near = near.ok_or_else(ApiError::internal)?.clone();
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    findings.extend(left_open(&mut conn, &draft.doc).await?);
    findings.extend(translated::lacks(&mut conn, &draft.doc).await?);
    findings.extend(local::look(&mut conn, &draft.doc).await?);
    near.look(&mut conn, linked.paths()).await?;
    near.add(below);
    let mut hidden = linked.check(&near, &mut findings);
    hidden.around.extend(draft.site.menu_drafts.iter().cloned());
    // A sample item says nothing about where a template would be, and a shared
    // part has no place of its own.
    let own = match &draft.doc {
        Doc::Item { .. } => true,
        Doc::Page(page) => page.has_address(),
    };
    let path = draft.path.filter(|_| own);
    // Once another page is online, visitors have read what stands on each.
    let Facts { target, site, .. } = &draft.facts;
    let first = match target.kind {
        TargetKind::Page => !crate::home::other_page_in(&mut conn, site, &target.id).await?,
        TargetKind::Item => !crate::home::is_public(&mut conn, site).await?,
    };
    if first && path.is_some() {
        let left = crate::samples::on_every_page(&mut conn, site, draft.site.trade()).await?;
        findings.extend(samples::around(&left));
    }
    Ok(Examined {
        path,
        facts: draft.facts,
        row: draft.row,
        findings,
        hidden,
    })
}

/// Old addresses that a host cannot forward.
fn old_addresses(lost: &[(String, Vec<String>)]) -> Vec<Finding> {
    let one = |(host, sources): &(String, Vec<String>)| {
        let host = match host.as_str() {
            "cloudflare" => "Cloudflare Pages",
            "workers" => "Cloudflare Workers",
            "netlify" => "Netlify",
            "s3" => "S3",
            _ => "your host",
        };
        let message = format!(
            "{host} does not forward {}. Links to them find no page there.",
            some(sources)
        );
        Finding::new(Level::Note, "old_address", "Old addresses", message).links(sources.clone())
    };
    lost.iter().map(one).collect()
}

/// Id and name of the shared parts of a page that visitors do not get yet.
async fn part_drafts(
    conn: &mut SqliteConnection,
    page: &gesso_core::content::Page,
) -> Result<Vec<(String, String)>, DbError> {
    let used = parts::needed_in(conn, page).await?;
    if used.is_empty() {
        return Ok(Vec::new());
    }
    let all = parts::list_in(conn, &page.site_id).await?;
    let hidden = all.into_iter();
    let hidden = hidden.filter(|part| part.published_at.is_none() && used.contains(&part.id));
    Ok(hidden.map(|part| (part.id, part.title)).collect())
}

fn hidden_parts(hidden: Vec<(String, String)>) -> Option<Finding> {
    let names = quoted(hidden.iter().map(|(_, name)| name.as_str()));
    let (are, them) = match hidden.len() {
        0 => return None,
        1 => ("is", "it"),
        _ => ("are", "them"),
    };
    let message = format!(
        "{names} {are} not published yet. Visitors do not see {them} here until you publish {them} too."
    );
    let found = Finding::new(Level::Warn, "part_draft", "Shared parts", message);
    Some(found.drafts(hidden.into_iter().map(|(id, _)| id).collect()))
}

/// Places in square brackets that the AI left to a person.
async fn left_open(conn: &mut SqliteConnection, doc: &Doc) -> Result<Option<Finding>, DbError> {
    use crate::suggest::{say, unsaid};
    let open = unsaid::open_in(doc);
    if open.is_empty() || !unsaid::from_ai_in(conn, &doc.target()).await? {
        return Ok(None);
    }
    let mut places: Vec<String> = Vec::new();
    let mut texts: Vec<String> = Vec::new();
    for (at, text) in open {
        if !places.contains(&at) {
            places.push(at);
        }
        if !texts.contains(&text) {
            texts.push(text);
        }
    }
    let message = say::unsaid::open(&texts);
    let found = Finding::new(Level::Warn, "open_place", "Left open by the AI", message);
    Ok(Some(match doc {
        Doc::Page(_) => {
            // The title and what search engines read stand in no block.
            places.retain(|at| !matches!(at.as_str(), "title" | "description"));
            found.nodes(places)
        }
        Doc::Item { .. } => found.fields(places),
    }))
}

/// Files of the library that a draft still shows, but nobody gets.
async fn deleted_files(state: &AppState, doc: &Doc) -> Res<Option<Finding>> {
    let missing = super::media::missing_images(state, doc).await?;
    if missing == 0 {
        return Ok(None);
    }
    // Not deleted, but not here yet: it comes with a suggestion.
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    if let Some(app) = crate::suggest::files::awaited_in(&mut conn, doc).await? {
        let message = crate::suggest::say::files::awaited(&app);
        let title = "Pictures and files";
        return Ok(Some(Finding::new(
            Level::Warn,
            "awaited_file",
            title,
            message,
        )));
    }
    let message = match missing {
        1 => "1 file was deleted from the media library. Visitors do not get it.".into(),
        n => format!("{n} files were deleted from the media library. Visitors do not get them."),
    };
    let title = "Deleted files";
    Ok(Some(Finding::new(
        Level::Warn,
        "deleted_file",
        title,
        message,
    )))
}

/// The drafts an item points at. Visitors do not see them until they are
/// published as well.
async fn named_drafts(state: &AppState, draft: &Draft) -> Res<Vec<Choice>> {
    let (Doc::Item { item, .. }, Some(shape)) = (&draft.doc, draft.shape()) else {
        return Ok(Vec::new());
    };
    let mut ids: Vec<String> = Vec::new();
    for link in references(&shape.fields, &item.data) {
        if link.id != item.id && !ids.iter().any(|id| id == link.id) {
            ids.push(link.id.to_owned());
        }
    }
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let mut found =
        listing::choices_in(&mut conn, &draft.facts.site, &ids, &Reach::Everywhere).await?;
    found.retain(|choice| choice.state == "draft");
    found.sort_by_key(|choice| ids.iter().position(|id| *id == choice.id));
    Ok(found)
}

/// A draft that can go out in the same step.
#[derive(Serialize)]
struct Offer {
    id: String,
    title: String,
    /// `item`, `template`, `part` for a shared part, or `page`.
    kind: &'static str,
    /// Where visitors would find it, if it gets a page.
    #[serde(skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    /// Name of the collection of an item.
    #[serde(skip_serializing_if = "Option::is_none")]
    collection: Option<String>,
    /// Id of that collection.
    #[serde(skip)]
    of: Option<String>,
    /// What this says is about the draft as it was then. Publishing it too
    /// sends this back.
    seen: String,
    /// Visitors see an older version of it.
    public: bool,
    /// Without it, visitors would miss something. Not set for what somebody took
    /// off the site.
    suggested: bool,
    /// Not while it still has contact data of the starter, holds what somebody
    /// else wrote, waits for a review, or while publishing would refuse it.
    /// Somebody has to choose it then.
    ready: bool,
    /// Changes of others that go online with it.
    waiting: Vec<Others>,
    /// It has to be reviewed before it can go out.
    review: bool,
    /// The agent that made it, while nobody has read it. Somebody has to choose
    /// it then.
    #[serde(rename = "unreadBy", skip_serializing_if = "Option::is_none")]
    unread_by: Option<String>,
    /// Came with the starter, and nobody has changed it.
    sample: bool,
    /// The menu, the header or the footer leads there.
    in_menu: bool,
    /// When it goes live by itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    scheduled_for: Option<String>,
    /// The release that it waits in. It goes online with the rest of that.
    #[serde(skip_serializing_if = "Option::is_none")]
    release: Option<Belongs>,
    /// What to look at in it, the worst first.
    findings: Vec<Finding>,
}

/// Most drafts of one list that are offered with a page.
const MAX_LISTED: i64 = 20;

/// Everything a visitor would miss after this publish, the nearest first.
#[derive(Default)]
struct Offers(Vec<Offer>);

/// Some of the drafts that a finding is about are outside the part of the site
/// that somebody works on. They read that there are some, and not which.
async fn unnamed(state: &AppState, reach: &Reach, findings: &mut [Finding]) -> Res<()> {
    if !reach.is_limited() {
        return Ok(());
    }
    let ids: Vec<String> = findings.iter().flat_map(|f| f.drafts.clone()).collect();
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let own = own_roles::within_in(&mut conn, reach, &ids).await?;
    for f in findings {
        if f.drafts.iter().any(|id| !own.contains(id)) {
            f.drafts.retain(|id| own.contains(id));
            f.message = "Something here is not published yet, and it is outside the part of the site you work on.".into();
        }
    }
    Ok(())
}

impl Offers {
    /// Leave out what is outside the part of the site that somebody works on.
    async fn only(&mut self, state: &AppState, reach: &Reach) -> Res<()> {
        if reach.is_limited() {
            let ids: Vec<String> = self.0.iter().map(|offer| offer.id.clone()).collect();
            let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
            let own = own_roles::within_in(&mut conn, reach, &ids).await?;
            self.0.retain(|offer| own.contains(&offer.id));
        }
        Ok(())
    }

    fn has(&self, id: &str) -> bool {
        self.0.iter().any(|offer| offer.id == id)
    }

    /// Add a page of the site, or a design.
    async fn page(&mut self, conn: &mut SqliteConnection, id: &str, suggested: bool) -> Res<()> {
        self.page_or(conn, id, suggested, false).await
    }

    /// The pages whose drafts show this shared part while visitors see them
    /// without it. Nobody meets the part before one of them goes out too, and
    /// that may bring more along, so somebody has to choose it.
    async fn shows(&mut self, conn: &mut SqliteConnection, site: &str, part: &str) -> Res<()> {
        let used = gesso_db::parts::uses(conn, site, part).await?;
        for place in used.places {
            let waits = place.draft && !place.live && !place.trashed;
            if waits && matches!(place.kind, "page" | "part") {
                self.page_or(conn, &place.id, false, true).await?;
            }
        }
        Ok(())
    }

    /// `older`: also when visitors have an older version of it.
    async fn page_or(
        &mut self,
        conn: &mut SqliteConnection,
        id: &str,
        suggested: bool,
        older: bool,
    ) -> Res<()> {
        let seen = seen::token(conn, &Target::page(id)).await;
        type Found = (String, String, String, bool, Option<String>, bool);
        let page: Option<Found> = sqlx::query_as(
            "SELECT title, slug, page_kind,
                    EXISTS (SELECT 1 FROM redirects WHERE target_id = ?1 AND source = slug),
                    (SELECT publish_at FROM schedules WHERE target_id = ?1 AND status = 'pending'),
                    published_at IS NOT NULL
             FROM pages WHERE id = ?1 AND (published_at IS NULL OR page_kind = 'part' OR ?2)
               AND deleted_at IS NULL",
        )
        .bind(id)
        .bind(older)
        .fetch_optional(conn)
        .await
        .map_err(DbError::from)?;
        let Some((title, slug, kind, was_public, scheduled_for, public)) =
            page.filter(|_| !self.has(id))
        else {
            return Ok(());
        };
        let page = kind == "page";
        self.0.push(Offer {
            id: id.to_owned(),
            title,
            kind: match kind.as_str() {
                "page" => "page",
                "part" => "part",
                _ => "template",
            },
            path: page.then(|| address::url_path(&slug)),
            collection: None,
            of: None,
            seen: seen?,
            public,
            suggested: suggested && !was_public && !public,
            ready: true,
            waiting: Vec::new(),
            review: false,
            unread_by: None,
            sample: false,
            in_menu: false,
            scheduled_for,
            release: None,
            findings: Vec::new(),
        });
        Ok(())
    }

    async fn item(&mut self, conn: &mut SqliteConnection, choice: &Choice) -> Res<()> {
        let seen = seen::token(conn, &Target::item(&choice.id)).await;
        type Found = (Option<String>, String, String, bool, bool, Option<String>);
        let item: Option<Found> = sqlx::query_as(
            "SELECT c.route, c.name, i.slug, i.first_published_at IS NOT NULL, i.sample,
                    (SELECT publish_at FROM schedules WHERE target_id = i.id AND status = 'pending')
             FROM items i JOIN collections c ON c.id = i.collection_id
             WHERE i.id = ? AND i.published_at IS NULL AND i.deleted_at IS NULL",
        )
        .bind(&choice.id)
        .fetch_optional(conn)
        .await
        .map_err(DbError::from)?;
        let Some((route, name, slug, was_public, sample, scheduled_for)) =
            item.filter(|_| self.0.len() < super::MAX_WITH && !self.has(&choice.id))
        else {
            return Ok(());
        };
        self.0.push(Offer {
            id: choice.id.clone(),
            title: choice.title.clone(),
            kind: "item",
            path: route.map(|route| address::url_path(&format!("{route}/{slug}"))),
            collection: Some(name),
            of: Some(choice.collection_id.clone()),
            seen: seen?,
            public: false,
            suggested: !was_public,
            ready: true,
            waiting: Vec::new(),
            review: false,
            unread_by: None,
            sample,
            in_menu: false,
            scheduled_for,
            release: None,
            findings: Vec::new(),
        });
        Ok(())
    }

    /// What the draft itself needs, and the pages that lead to it.
    async fn first(&mut self, state: &AppState, draft: &Draft, named: &[Choice]) -> Res<()> {
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        if matches!(draft.doc, Doc::Item { .. }) {
            if let Some(shape) = draft.shape() {
                let speech = draft.speech.as_ref();
                return self
                    .around(&mut conn, &shape.collection, speech, named)
                    .await;
            }
        }
        if let Doc::Page(page) = &draft.doc {
            self.parts_on(&mut conn, page).await?;
            if page.is_part() {
                return self.shows(&mut conn, &page.site_id, &page.id).await;
            }
        }
        if draft.shape.is_some() {
            return Ok(());
        }
        for slug in &draft.site.drafts_of {
            self.listed(&mut conn, draft, slug).await?;
        }
        let (site, own) = (&draft.facts.site, &draft.facts.target.id);
        let front = Speech::place(draft.speech.as_ref(), "");
        self.at(&mut conn, site, &front, own).await
    }

    /// The shared parts of a page or a design with something that visitors do
    /// not see yet.
    async fn parts_on(
        &mut self,
        conn: &mut SqliteConnection,
        page: &gesso_core::content::Page,
    ) -> Res<()> {
        for (id, _) in part_drafts(conn, page).await? {
            self.page(conn, &id, true).await?;
        }
        // Visitors see an older version of these, here and elsewhere.
        let used = parts::needed_in(conn, page).await?;
        if used.is_empty() {
            return Ok(());
        }
        for part in parts::list_in(conn, &page.site_id).await? {
            let changed = part.standing.public && part.standing.pending != Pending::None;
            if changed && used.contains(&part.id) {
                self.page(conn, &part.id, false).await?;
            }
        }
        Ok(())
    }

    /// What items of a collection need: what they name, their design and the
    /// shared parts in it, the page at the address of the collection, and the front page. No visitor finds them
    /// without the last two.
    async fn around(
        &mut self,
        conn: &mut SqliteConnection,
        collection: &Collection,
        speech: Option<&Speech>,
        named: &[Choice],
    ) -> Res<()> {
        for choice in named {
            self.item(conn, choice).await?;
        }
        if let Some(route) = &collection.route {
            if let Some(id) = &collection.template_page_id {
                let group = match speech {
                    Some(_) => translations::group_in(conn, id).await?,
                    None => Vec::new(),
                };
                let own = group
                    .iter()
                    .find(|one| Some(&one.lang) == speech.map(|s| &s.lang));
                let id = own.map_or(id, |own| &own.target.id);
                self.page(conn, id, true).await?;
                // Its items look like the design that is public, once there is one.
                if let Some(design) = Doc::get_in(conn, &Target::page(id)).await? {
                    let live = design.clone().live_in(conn).await?;
                    if let Doc::Page(design) = live.unwrap_or(design) {
                        self.parts_on(conn, &design).await?;
                    }
                }
            }
            let list = Speech::place(speech, route);
            self.at(conn, &collection.site_id, &list, "").await?;
        }
        let front = Speech::place(speech, "");
        self.at(conn, &collection.site_id, &front, "").await
    }

    /// The page at this address, unless it is `but`.
    async fn at(
        &mut self,
        conn: &mut SqliteConnection,
        site: &str,
        slug: &str,
        but: &str,
    ) -> Res<()> {
        let page: Option<String> = sqlx::query_scalar(
            "SELECT id FROM pages WHERE site_id = ? AND slug = ? AND page_kind = 'page' AND id <> ?",
        )
        .bind(site)
        .bind(slug)
        .bind(but)
        .fetch_optional(&mut *conn)
        .await
        .map_err(DbError::from)?;
        match page {
            Some(id) => self.page(conn, &id, true).await,
            None => Ok(()),
        }
    }

    /// The drafts that a list of the page would show, and what they name.
    async fn listed(&mut self, conn: &mut SqliteConnection, draft: &Draft, slug: &str) -> Res<()> {
        let listed = |row: &Arc<Row>| row.uses.collections.iter().any(|c| c == slug);
        let shape = draft.site.schema.iter().find(|s| s.collection.slug == slug);
        let Some(shape) = shape.filter(|_| draft.row.as_ref().is_some_and(listed)) else {
            return Ok(());
        };
        let mut ids: Vec<(String, bool)> = sqlx::query_as(
            "SELECT id, sample FROM items WHERE collection_id = ?1 AND deleted_at IS NULL
               AND (?3 IS NULL OR substr(slug, 1, instr(slug, '/')) = ?3)
             ORDER BY updated_at DESC, slug LIMIT ?2",
        )
        .bind(&shape.collection.id)
        .bind(MAX_LISTED + 1)
        .bind(draft.speech.as_ref().map(Speech::before))
        .fetch_all(&mut *conn)
        .await
        .map_err(DbError::from)?;
        if ids.len() as i64 > MAX_LISTED {
            return Ok(());
        }
        // Somebody who writes for this list decides about each text. Samples are
        // there to be seen until then.
        let samples = ids.iter().all(|(_, sample)| *sample);
        let from = self.0.len();
        let mut seen = 0;
        while seen < ids.len() {
            let part: Vec<String> = ids[seen..].iter().map(|(id, _)| id.clone()).collect();
            seen = ids.len();
            for choice in
                listing::choices_in(conn, &draft.facts.site, &part, &Reach::Everywhere).await?
            {
                self.item(conn, &choice).await?;
            }
            for id in part {
                let Some(item) = items::get_in(conn, &id).await? else {
                    continue;
                };
                let of = |s: &&Shape| s.collection.id == item.collection_id;
                let fields = draft.site.schema.iter().find(of).map(|s| &s.fields);
                for link in references(fields.map_or(&[], |f| f), &item.data) {
                    if ids.len() < super::MAX_WITH && !ids.iter().any(|(id, _)| id == link.id) {
                        ids.push((link.id.to_owned(), false));
                    }
                }
            }
        }
        for offer in &mut self.0[from..] {
            offer.suggested &= samples;
        }
        Ok(())
    }

    /// Say in each finding which of the offers would settle it.
    async fn settle(&self, state: &AppState, facts: &Facts, findings: &mut [Finding]) -> Res<()> {
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        for f in findings {
            if f.code == "list_drafts" {
                let of = std::mem::take(&mut f.fields);
                let fills = |offer: &&Offer| offer.of.as_ref().is_some_and(|id| of.contains(id));
                f.drafts = self.0.iter().filter(fills).map(|o| o.id.clone()).collect();
            } else if let ("link_draft", [path]) = (&*f.code, f.links.as_slice()) {
                let but = Some(&facts.target);
                let there = path.trim_matches('/');
                let there = addresses::in_the_way(&mut conn, &facts.site, there, but).await?;
                let Some(there) = there.filter(|there| !there.trashed) else {
                    continue;
                };
                f.message = format!(
                    "It links to “{}” ({path}), which visitors do not see yet.",
                    there.title
                );
                f.drafts = there.id.into_iter().collect();
            }
        }
        Ok(())
    }

    /// Drafts that the page links to, and those in the menu around it.
    async fn linked(&mut self, state: &AppState, facts: &Facts, hidden: &Hidden) -> Res<()> {
        if facts.collection.is_some() && facts.target.kind == TargetKind::Page {
            return Ok(());
        }
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        let but = Some(&facts.target);
        for path in &hidden.own {
            self.leads_to(&mut conn, &facts.site, path, but, true)
                .await?;
        }
        self.onward(&mut conn, &facts.site, but).await?;
        for path in &hidden.around {
            self.leads_to(&mut conn, &facts.site, path, but, false)
                .await?;
        }
        Ok(())
    }

    /// Add what is at an address that a page, or the menu around it, links to.
    async fn leads_to(
        &mut self,
        conn: &mut SqliteConnection,
        site: &str,
        path: &str,
        but: Option<&Target>,
        suggested: bool,
    ) -> Res<()> {
        let found = addresses::in_the_way(conn, site, path.trim_matches('/'), but).await?;
        let Some(found) = found.filter(|found| !found.trashed) else {
            return Ok(());
        };
        let (kind, Some(id)) = (found.kind, found.id) else {
            return Ok(());
        };
        if kind == "page" {
            self.page(conn, &id, suggested).await?;
            for offer in self.0.iter_mut().filter(|offer| offer.id == id) {
                offer.in_menu |= !suggested;
            }
        } else if kind == "item" && suggested {
            for choice in listing::choices_in(conn, site, &[id], &Reach::Everywhere).await? {
                self.item(conn, &choice).await?;
            }
        }
        Ok(())
    }

    /// What the pages that go out too link to in turn. The button on a front
    /// page that nobody has opened yet must not lead nowhere.
    async fn onward(
        &mut self,
        conn: &mut SqliteConnection,
        site: &str,
        but: Option<&Target>,
    ) -> Res<()> {
        let mut at = 0;
        while at < self.0.len() && self.0.len() < super::MAX_WITH {
            let offer = &self.0[at];
            at += 1;
            if offer.kind != "page" || !offer.suggested {
                continue;
            }
            let Some(page) = gesso_db::pages::get_in(conn, &offer.id.clone()).await? else {
                continue;
            };
            let tree = serde_json::to_value(&page.tree).map_err(DbError::from)?;
            let tree = gesso_core::changes::merge_extras_into_tree(&tree, &page.seo);
            for path in along::tree_paths(&tree, Some(&page.slug)) {
                self.leads_to(conn, site, &path, but, true).await?;
            }
        }
        Ok(())
    }
}

/// The drafts to offer when these items of a collection are published together,
/// without those that the caller has in `known`.
pub(crate) async fn offers(
    state: &AppState,
    user: &AuthUser,
    collection: &Collection,
    ids: &[String],
    known: &[String],
) -> Res<Value> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let chosen = chosen(&mut conn, user, collection, ids).await?;
    let fields = gesso_db::collections::list_fields_on(&mut conn, &collection.id).await?;
    let mut named: Vec<String> = Vec::new();
    let all = translations::languages_in(&mut conn, &collection.site_id).await?;
    let mut spoken: BTreeSet<String> = BTreeSet::new();
    for id in ids {
        let Some(item) = items::get_in(&mut conn, id).await? else {
            continue;
        };
        spoken.insert(all.of_item(&item.slug).to_owned());
        for link in references(&fields, &item.data) {
            let is_known = |id: &String| id == link.id;
            if named.len() < super::MAX_WITH && !ids.iter().chain(&named).any(is_known) {
                named.push(link.id.to_owned());
            }
        }
    }
    let named =
        listing::choices_in(&mut conn, &collection.site_id, &named, &Reach::Everywhere).await?;
    let mut offers = Offers::default();
    for lang in spoken {
        let all = all.clone();
        let speech = all.several().then_some(Speech { all, lang });
        offers
            .around(&mut conn, collection, speech.as_ref(), &named)
            .await?;
    }
    offers.onward(&mut conn, &collection.site_id, None).await?;
    drop(conn);
    offers.0.retain(|offer| !known.contains(&offer.id));
    let reach = user.0.reach();
    offers.only(state, &reach).await?;
    let going = along::Going {
        site: &collection.site_id,
        ids,
        collection: Some(&collection.id),
    };
    along::look(state, user, going, None, &mut offers.0).await?;
    for offer in &mut offers.0 {
        unnamed(state, &reach, &mut offer.findings).await?;
    }
    Ok(json!({ "drafts": offers.0, "chosen": chosen }))
}

/// The same for pages of a site: `chosen` has what to look at in each of them,
/// as when it goes out alone, and `drafts` what visitors would miss then.
pub(crate) async fn offers_of_pages(
    state: &AppState,
    user: &AuthUser,
    site: &str,
    ids: &[String],
    known: &[String],
) -> Res<Value> {
    let me = user.0.user_id.as_str();
    let reach = user.0.reach();
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let own = own_roles::within_in(&mut conn, &reach, ids).await?;
    let mut offers = Offers::default();
    let mut pages = Vec::new();
    for id in ids.iter().filter(|id| own.contains(*id)) {
        let page = gesso_db::pages::get_in(&mut conn, id).await?;
        if let Some(page) = page.filter(|page| page.site_id == site && page.has_address()) {
            offers.page_or(&mut conn, id, true, true).await?;
            pages.push(page);
        }
    }
    let ids: Vec<String> = offers.0.iter().map(|offer| offer.id.clone()).collect();
    for (offer, page) in offers.0.iter_mut().zip(&pages) {
        // What a page with nothing new links to is no business of this step.
        let settled = gesso_db::standing::settled_in(&mut conn, &Target::page(&page.id)).await?;
        offer.suggested = !settled;
    }
    for page in &pages {
        offers.parts_on(&mut conn, page).await?;
    }
    offers.onward(&mut conn, site, None).await?;
    let first = !crate::home::is_public(&mut conn, site).await?;
    drop(conn);
    offers.0.retain(|offer| !known.contains(&offer.id));
    offers.only(state, &reach).await?;
    let going = along::Going {
        site,
        ids: &ids,
        collection: None,
    };
    along::look(state, user, going, None, &mut offers.0).await?;
    for offer in &mut offers.0 {
        unnamed(state, &reach, &mut offer.findings).await?;
    }
    let (mut chosen, drafts): (Vec<_>, Vec<_>) =
        (offers.0.into_iter()).partition(|offer| ids.contains(&offer.id));
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    // What stands on every page is read for the first time with these.
    if let Some(front) = chosen.first_mut().filter(|_| first) {
        let trade = crate::start::trade(&mut conn, site).await?;
        let left = crate::samples::on_every_page(&mut conn, site, trade).await?;
        front.findings.extend(samples::around(&left));
        front.findings.sort_by_key(|f| f.level);
    }
    let all = translations::languages_in(&mut conn, site).await?;
    let translated = |page: &gesso_core::content::Page| all.folder(all.at(&page.slug)).is_some();
    let languages = match pages.iter().any(translated) && !reach.is_limited() {
        true => waiting::links_to_languages(&mut conn, site, &ids).await?,
        false => None,
    };
    let mut out = Vec::with_capacity(chosen.len());
    for offer in chosen {
        let target = Target::page(&offer.id);
        let plan = seen::planned(&mut conn, me, &target).await?;
        let settled = gesso_db::standing::settled_in(&mut conn, &target).await?;
        let mut said = serde_json::to_value(&offer).map_err(DbError::from)?;
        said["plan"] = json!(plan);
        // Visitors see all of it already.
        said["settled"] = json!(settled);
        out.push(said);
    }
    Ok(json!({ "drafts": drafts, "chosen": out, "languages": languages }))
}

/// What to say about each of the items that somebody chose to publish.
async fn chosen(
    conn: &mut SqliteConnection,
    user: &AuthUser,
    collection: &Collection,
    ids: &[String],
) -> Res<Vec<Value>> {
    let me = user.0.user_id.as_str();
    let reach = user.0.reach();
    let mut out = Vec::with_capacity(ids.len());
    for id in ids.iter().filter(|id| reach.has_item(id, &collection.id)) {
        let target = Target::item(id);
        let Some(info) = gesso_db::targets::info_in(conn, &target)
            .await?
            .filter(|info| info.collection_id.as_ref() == Some(&collection.id) && !info.deleted)
        else {
            continue;
        };
        let sample: bool = sqlx::query_scalar("SELECT sample FROM items WHERE id = ?")
            .bind(id)
            .fetch_one(&mut *conn)
            .await
            .map_err(DbError::from)?;
        out.push(json!({
            "id": id,
            "title": info.title,
            // Came with the starter, and nobody has changed it.
            "sample": sample,
            "seen": seen::token(conn, &target).await?,
            "waiting": others_in(conn, me, &target).await?,
            "plan": seen::planned(conn, me, &target).await?,
            "review": gesso_db::approvals::check(conn, &target).await.is_err(),
        }));
    }
    Ok(out)
}

/// Lists of this page that visitors would find empty.
fn empty_lists(draft: &Draft, out: &mut Vec<Finding>) {
    let (Doc::Page(_), None) = (&draft.doc, draft.shape) else {
        return;
    };
    let Some(uses) = draft.row.as_ref().map(|row| &row.uses) else {
        return;
    };
    let of = |slug: &String| {
        draft
            .site
            .schema
            .iter()
            .find(|s| s.collection.slug == *slug)
    };
    let empty = draft.site.drafts_of.iter();
    let empty = empty.filter(|slug| uses.collections.contains(slug));
    for collection in empty.filter_map(of).map(|s| &s.collection) {
        let found = match &draft.speech {
            None => nothing_live(std::iter::once(collection.name.as_str())),
            Some(own) => {
                let message = format!(
                    "Nothing of “{}” is on the site in {} yet. Visitors do not see its list until you publish some of it.",
                    collection.name,
                    own.all.name(&own.lang)
                );
                Finding::new(Level::Warn, "list_drafts", "Lists", message)
            }
        };
        // Which drafts fill it is known to the caller.
        out.push(found.fields(vec![collection.id.clone()]));
    }
}

fn nothing_live<'a>(names: impl Iterator<Item = &'a str>) -> Finding {
    let message = format!(
        "Nothing of {} is on the site yet. Visitors do not see its list until you publish some of it.",
        quoted(names)
    );
    Finding::new(Level::Warn, "list_drafts", "Lists", message)
}

/// What publishing would refuse, in the words it would use.
/// What programs of add-ons say about an entry. They cannot stop anybody.
async fn of_addons(state: &AppState, doc: &Doc) -> Res<Vec<Finding>> {
    let Doc::Item { site_id, item } = doc else {
        return Ok(Vec::new());
    };
    let said = crate::addons::hooks::check_entry(state, site_id, item).await?;
    let one = |said: crate::addons::hooks::Said| {
        let message = format!("{}: {}", said.by, said.message);
        Finding::new(Level::Warn, "addon", "From an add-on", message)
            .fields(said.field.into_iter().collect())
    };
    Ok(said.into_iter().map(one).collect())
}

async fn refusals(state: &AppState, doc: &Doc) -> Res<Vec<Finding>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let Err(err) = published::check_ready(&mut conn, doc).await else {
        return Ok(Vec::new());
    };
    let fail = Fail::from(err);
    let (status, body) = fail.body();
    if status.is_server_error() {
        return Err(ApiError::internal().into());
    }
    let text = |v: &Value, key: &str| v[key].as_str().unwrap_or_default().to_owned();
    let one = |v: &Value, code: String| {
        let field = Some(text(v, "field")).filter(|field| !field.is_empty());
        Finding::new(
            Level::Stop,
            &code,
            "Cannot be published",
            text(v, "message"),
        )
        .fields(field.into_iter().collect())
    };
    Ok(match body["problems"].as_array() {
        Some(problems) => problems.iter().map(|p| one(p, text(p, "code"))).collect(),
        None => vec![one(&body, text(&body, "error"))],
    })
}

/// Whether the page that lays out an item is there, and what it is for.
fn template(draft: &Draft, out: &mut Vec<Finding>) {
    let Some(collection) = draft.shape().map(|s| &s.collection) else {
        return;
    };
    let name = &collection.name;
    let title = "Item pages";
    let is_item = matches!(draft.doc, Doc::Item { .. });
    if collection.route.is_none() {
        out.push(match is_item {
            true => Finding::new(
                Level::Note,
                "no_page",
                title,
                format!("“{name}” has no web address, so this item has no page of its own. Lists can still show it."),
            ),
            false => Finding::new(
                Level::Warn,
                "no_page",
                title,
                format!("“{name}” has no web address, so this layout is not used for any page yet."),
            ),
        });
    } else if is_item && !draft.site.has_template(&collection.id) {
        out.push(match collection.template_page_id {
            Some(ref id) => design_is_draft(name).drafts(vec![id.clone()]),
            None => Finding::new(
                Level::Note,
                "template_missing",
                title,
                format!("“{name}” has no layout of its own, so this page uses the built-in one."),
            ),
        });
    }
    if !is_item && draft.item.is_none() {
        let message = format!(
            "“{name}” has nothing in it yet, so there is nothing to check the layout with."
        );
        out.push(Finding::new(Level::Note, "no_items", title, message));
    }
}

fn design_is_draft(name: &str) -> Finding {
    let message =
        format!("The layout of “{name}” is not published yet, so this page uses the built-in one.");
    Finding::new(Level::Warn, "template_draft", "Item pages", message)
}

/// Bindings of the page or template that no longer work.
fn bindings(draft: &Draft, out: &mut Vec<Finding>) {
    let Doc::Page(page) = &draft.doc else { return };
    let Ok(page) = as_row(page).and_then(|row| row.parse()) else {
        return;
    };
    let tree = crate::render::tree_with_props(&page);
    let own = draft.shape().map(|s| s.collection.slug.as_str());
    broken_bindings(&tree, &draft.site.schema, own, out);
}

/// `own` is the collection whose items the page lays out.
fn broken_bindings(tree: &Value, schema: &[Shape], own: Option<&str>, out: &mut Vec<Finding>) {
    let mut nodes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (node, why) in bound::problems(tree, schema, own) {
        nodes.entry(why).or_default().push(node);
    }
    for (why, nodes) in nodes {
        out.push(Finding::new(Level::Warn, "binding", "Connected content", why).nodes(nodes));
    }
}

/// Names as a sentence takes them: “Cover”, “Photos” and 3 more.
fn quoted<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let mut names: Vec<String> = names.map(|name| format!("“{name}”")).collect();
    if names.len() > 4 {
        let more = names.len() - 3;
        names.truncate(3);
        names.push(format!("{more} more"));
    }
    match names.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        Some((last, _)) => last.clone(),
        None => String::new(),
    }
}

/// What an item is missing for visitors, search engines and social cards.
fn content(draft: &Draft, drafts: &[Choice], out: &mut Vec<Finding>) {
    let Doc::Item { item, .. } = &draft.doc else {
        return;
    };
    let Some(subject) = draft.site.find(&item.id) else {
        return;
    };
    let fields = &subject.shape.fields;
    let resolvers = draft.site.resolvers();
    let resolver = resolvers.at(draft.path.as_deref().unwrap_or_default());

    // Fields by what they name and nobody sees. Without a draft it is gone.
    let mut lost: BTreeMap<Option<&str>, BTreeSet<String>> = BTreeMap::new();
    for link in references(fields, &item.data) {
        if resolver.item(link.id).is_none() {
            let draft = drafts.iter().find(|draft| draft.id == link.id);
            let keys = lost.entry(draft.map(|draft| &*draft.id)).or_default();
            keys.insert(key_of(&link.field).to_owned());
        }
    }
    for (id, keys) in lost {
        let names = fields.iter().filter(|f| keys.contains(&f.key));
        let names = quoted(names.map(|f| f.name.as_str()));
        let draft = drafts.iter().find(|draft| Some(&*draft.id) == id);
        let message = match draft {
            Some(draft) => format!(
                "“{}” is a draft. Visitors do not see it under {names} until you publish it too.",
                draft.title
            ),
            None => format!("What {names} names is not on the site, so visitors do not see it."),
        };
        out.push(
            Finding::new(Level::Warn, "reference_draft", "References", message)
                .fields(keys.into_iter().collect())
                .drafts(id.into_iter().map(str::to_owned).collect()),
        );
    }
    quality(&subject, draft.path.is_some(), draft.filled.as_ref(), out);
    out.extend(along::made_up(
        &subject.shape.collection,
        &item.data,
        draft.site.trade(),
    ));
}

/// What an item shows, and what others show of it.
fn quality(
    subject: &render::Subject<'_>,
    has_page: bool,
    page: Option<&Filled>,
    out: &mut Vec<Finding>,
) {
    let fields = &subject.shape.fields;
    let bare = |value: &FieldValue| match value {
        FieldValue::Image(image) => image.alt.trim().is_empty(),
        FieldValue::Images(images) => images.iter().any(|i| i.alt.trim().is_empty()),
        FieldValue::RichText(text) => gesso_render::rich_text_lacks_alt(&text.html.get()),
        _ => false,
    };
    let bare = fields
        .iter()
        .filter(|f| subject.item.data.get(&f.key).is_some_and(bare));
    let bare: Vec<_> = bare.collect();
    if !bare.is_empty() {
        let message = format!(
            "Pictures in {} have no description. People who cannot see them miss what they show. Pictures that only decorate need none.",
            quoted(bare.iter().map(|f| f.name.as_str()))
        );
        let keys = bare.iter().map(|f| f.key.clone()).collect();
        out.push(Finding::new(Level::Warn, "alt", "Describe the picture", message).fields(keys));
    }

    if !has_page {
        return;
    }
    let seo = subject.seo(&Zone::default());
    let blank = |text: &Option<String>| text.as_deref().is_none_or(|t| t.trim().is_empty());
    let shown = page.and_then(|page| gesso_render::shown_image(&page.page.tree));
    if seo.noindex {
        let message = "This page asks Google not to show it.";
        out.push(Finding::new(
            Level::Note,
            "noindex",
            "Google and sharing",
            message,
        ));
    }
    if blank(&seo.description) {
        let message = "Write a short description. Google shows it below the name.";
        out.push(Finding::new(
            Level::Note,
            "description",
            "Google and sharing",
            message,
        ));
    }
    if blank(&seo.social_image) && seo.image.is_none() && shown.is_none() {
        let message = "Links to this page in chats and social media have no picture.";
        out.push(Finding::new(
            Level::Note,
            "social_image",
            "Google and sharing",
            message,
        ));
    }
}

/// `steps[2].photo` is about the field `steps`.
fn key_of(place: &str) -> &str {
    place.split(['[', '.']).next().unwrap_or(place)
}

/// Lists that leave out items because of the limit of a page.
fn lists(schema: &[Shape], filled: &Filled, out: &mut Vec<Finding>) {
    if !filled.left_out.is_empty() {
        let message = "This page would be too large for a browser, so the marked blocks are left out. Show long texts once, or show shorter ones.";
        let found = Finding::new(Level::Warn, "page_too_large", "Page size", message);
        out.push(found.nodes(filled.left_out.clone()));
    }
    for cut in &filled.cut {
        let shape = schema.iter().find(|s| s.collection.slug == cut.collection);
        let name = shape.map_or(cut.collection.as_str(), |s| &s.collection.name);
        let message = format!(
            "The list of “{name}” shows {} of {} items. Spread it over several pages or add a filter.",
            cut.shown, cut.total
        );
        out.push(
            Finding::new(Level::Warn, "list_cut", "Lists", message).nodes(vec![cut.node.clone()]),
        );
    }
}

/// Up to five addresses for a sentence.
fn some(links: &[String]) -> String {
    let first = links.iter().take(5).cloned().collect::<Vec<_>>().join(", ");
    match links.len().saturating_sub(5) {
        0 => first,
        more => format!("{first} and {more} more"),
    }
}

/// Addresses that nobody can open: of no page at all, and of drafts.
#[derive(Default)]
struct Dead {
    missing: Vec<String>,
    hidden: Vec<String>,
}

impl Dead {
    /// `near` has looked these paths up.
    fn among(paths: BTreeSet<String>, near: &Nearby) -> Self {
        let mut dead = Self::default();
        for path in paths {
            match near.opens(&path) {
                Some(true) => {}
                _ if near.forwards(&path) => {}
                Some(false) => dead.hidden.push(address::url_path(&path)),
                None => dead.missing.push(address::url_path(&path)),
            }
        }
        dead
    }

    /// Links that are not in the draft, so they are the same elsewhere.
    fn shared(self, code: &str, title: &'static str, say: fn(String) -> String) -> Option<Finding> {
        let to = match (self.missing.is_empty(), self.hidden.is_empty()) {
            (true, true) => return None,
            (false, true) => format!("missing pages ({})", some(&self.missing)),
            (true, false) => format!("unpublished pages ({})", some(&self.hidden)),
            (false, false) => format!(
                "missing pages ({}) and unpublished pages ({})",
                some(&self.missing),
                some(&self.hidden)
            ),
        };
        let links = [self.missing, self.hidden].concat();
        Some(Finding::new(Level::Note, code, title, say(to)).links(links))
    }
}

/// Drafts that a finished page links to, by address.
#[derive(Default)]
struct Hidden {
    /// From the page itself.
    own: Vec<String>,
    /// From the menu, the header and the footer, also where they are left out.
    around: Vec<String>,
}

/// Where the links of a finished page lead. Those of the site around it and of
/// a template are apart: nothing in the draft can mend them.
#[derive(Default)]
struct Linked {
    own: BTreeSet<String>,
    layout: BTreeSet<String>,
    around: BTreeSet<String>,
}

impl Linked {
    fn on(draft: &Draft, html: &str) -> Self {
        let base = &draft.site.render.base_url;
        let at = draft.path.as_deref();
        let (before, main, after) = gesso_render::own_part(html);
        let mut around = linked_paths(before, base, at);
        around.extend(linked_paths(after, base, at));
        let mut own = linked_paths(main, base, at);
        let mut layout = BTreeSet::new();
        if let Doc::Item { item, .. } = &draft.doc {
            let mut written = BTreeSet::new();
            if let Some(subject) = draft.site.find(&item.id) {
                for value in subject.item.data.values() {
                    written_paths(value, base, at, &mut written);
                }
            }
            (own, layout) = own.into_iter().partition(|path| written.contains(path));
        }
        Self {
            own,
            layout,
            around,
        }
    }

    fn has(&self, path: &str) -> bool {
        let all = [&self.own, &self.layout, &self.around];
        all.into_iter().any(|paths| paths.contains(path))
    }

    fn paths(&self) -> impl Iterator<Item = &str> {
        let all = [&self.own, &self.layout, &self.around];
        all.into_iter().flatten().map(String::as_str)
    }

    /// Say which of them lead nowhere. `near` has looked them up.
    fn check(self, near: &Nearby, out: &mut Vec<Finding>) -> Hidden {
        let title = "Links and buttons";
        let dead = |among| Dead::among(among, near);
        let Dead { missing, hidden } = dead(self.own);
        out.extend(dead_links(missing));
        // Each on its own: publishing one of them settles only that. The caller
        // knows their names.
        for path in &hidden {
            let message = format!("It links to {path}, which visitors do not see yet.");
            let found = Finding::new(Level::Warn, "link_draft", title, message);
            out.push(found.links(vec![path.clone()]));
        }
        let layout = dead(self.layout);
        let mut own = hidden;
        own.extend(layout.hidden.iter().cloned());
        out.extend(layout.shared("template_links", "Template", |to| {
            format!("The layout links to {to}.")
        }));
        let around = dead(self.around);
        let hidden = Hidden {
            own,
            around: around.hidden.clone(),
        };
        out.extend(around.shared("site_links", "Site menu", |to| {
            format!("The menu, header or footer of the site links to {to}.")
        }));
        hidden
    }
}

fn dead_links(missing: Vec<String>) -> Option<Finding> {
    let message = format!("Fix links to missing pages ({}).", some(&missing));
    let title = "Links and buttons";
    (!missing.is_empty())
        .then(|| Finding::new(Level::Warn, "link_missing", title, message).links(missing))
}

/// Paths of this site that somebody wrote into a field of the item at `at`.
fn written_paths(value: &FieldValue, base_url: &str, at: Option<&str>, out: &mut BTreeSet<String>) {
    match value {
        FieldValue::RichText(text) => out.extend(linked_paths(&text.html.get(), base_url, at)),
        FieldValue::Text(text) | FieldValue::LongText(text) => {
            out.extend(site_path(text.trim(), base_url));
        }
        FieldValue::Rows(rows) => {
            for value in rows.iter().flat_map(BTreeMap::values) {
                written_paths(value, base_url, at, out);
            }
        }
        _ => {}
    }
}

/// Paths of this site that `html` links to, without the outer slashes. Leaves
/// out files and what Gesso answers itself. `at` is the path of the page around
/// it, where relative addresses start.
pub(super) fn linked_paths(html: &str, base_url: &str, at: Option<&str>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (start, _) in html.match_indices("<a ") {
        let tag = &html[start..];
        let tag = &tag[..tag.find('>').unwrap_or(tag.len())];
        let Some((_, rest)) = tag.split_once(" href=\"") else {
            continue;
        };
        let href = rest.split('"').next().unwrap_or_default();
        let below = || at.and_then(|at| relative_path(href, at));
        out.extend(site_path(href, base_url).or_else(below));
    }
    out
}

/// Where an address such as `hello` or `../about/` leads from the page at `at`,
/// as a browser reads it. `None` for every other address.
fn relative_path(href: &str, at: &str) -> Option<String> {
    let path = href.split(['?', '#']).next().unwrap_or_default();
    let first = path.split('/').next().unwrap_or_default();
    if first.is_empty() || first.contains(':') || path.contains('\\') {
        return None;
    }
    let mut parts: Vec<&str> = at.split('/').filter(|part| !part.is_empty()).collect();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    let path = parts.join("/");
    let name = parts.last().copied().unwrap_or_default();
    // Next to a page there are no files but the feeds.
    let is_file = matches!(name, "feed.xml" | "feed.json") || address::served_name(&path).is_some();
    match name.contains('.') && !is_file {
        true => Some(path),
        false => page_at(&path),
    }
}

/// The path of an address on this site that a page can have.
fn site_path(href: &str, base_url: &str) -> Option<String> {
    let inside = match href.strip_prefix(base_url).filter(|_| !base_url.is_empty()) {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '?', '#']) => rest,
        _ if href.starts_with('/') && !href.starts_with("//") => href,
        _ => return None,
    };
    let path = inside.split(['?', '#']).next().unwrap_or_default();
    page_at(path.trim_matches('/'))
}

/// The slug of the page that a link on this site leads to.
pub(crate) fn page_path(href: &str) -> Option<String> {
    site_path(href, "")
}

/// The path of the page, for a path without the outer slashes that can be one.
fn page_at(path: &str) -> Option<String> {
    // `/blog/page/2/` goes on with a list.
    let path = match path.rsplit_once('/') {
        Some((list, n)) if n.bytes().all(|b| b.is_ascii_digit()) => {
            list.strip_suffix("/page").unwrap_or(match list {
                "page" => "",
                _ => path,
            })
        }
        _ => path,
    };
    let file = path
        .rsplit('/')
        .next()
        .is_some_and(|last| last.contains('.'));
    (!file && address::served_name(path).is_none()).then(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_addresses_start_at_the_page() {
        let from = |href| relative_path(href, "blog/first");
        assert_eq!(from("hello").as_deref(), Some("blog/first/hello"));
        assert_eq!(from("./hello/?a=1#b").as_deref(), Some("blog/first/hello"));
        assert_eq!(from("../../about/").as_deref(), Some("about"));
        assert_eq!(from("../../../../about").as_deref(), Some("about"));
        assert_eq!(from("..").as_deref(), Some("blog"));
        assert_eq!(from("old.html").as_deref(), Some("blog/first/old.html"));
        assert_eq!(from("../feed.xml"), None);
        assert_eq!(from("../../media/a.pdf"), None);
        for other in [
            "",
            "#top",
            "?q=1",
            "/about",
            "//cdn.test/x",
            "mailto:a@b.test",
            "tel:1",
        ] {
            assert_eq!(from(other), None, "{other}");
        }
        assert_eq!(relative_path("hello", "").as_deref(), Some("hello"));
    }

    #[test]
    fn many_names_are_cut() {
        assert_eq!(quoted(["A"].into_iter()), "“A”");
        assert_eq!(quoted(["A", "B", "C"].into_iter()), "“A”, “B” and “C”");
        let many = ["A", "B", "C", "D", "E"];
        assert_eq!(quoted(many.into_iter()), "“A”, “B”, “C” and 2 more");
    }
}
