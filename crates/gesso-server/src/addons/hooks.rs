//! What programs of add-ons do for a site, each only where an owner allowed it:
//! change pages, check entries, read and write files of entries, and suggest
//! something by themselves. What they answer goes the way of everything else:
//! a page through [`super::page`], new and changed entries through the service
//! for suggestions, where a person decides.

use super::page;
use super::program::{keep, known, may_run, Broken, Limits, Machine};
use crate::alarm::Alarm;
use crate::auth::AuthUser;
use crate::host::switch::{self, Switch};
use crate::http::{ApiError, AppState};
use crate::suggest::change::{self, Edits, New, Who};
use crate::suggest::refusal::Problem;
use gesso_core::content::{Collection, Field, Item};
use gesso_core::reach::Reach;
use gesso_db::addons::{self, Active};
use gesso_db::listing::{self, Query, State, Want};
use gesso_db::sessions::SessionUser;
use gesso_db::{audit, collections, DbError};
use gesso_render::addon::{FileFormat, Use};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::{SqliteConnection, SqlitePool};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// Entries that a program gets or gives in one go.
const MAX_ENTRIES: usize = 5000;
/// Of what it gets, as JSON.
const MAX_GIVEN: usize = 8 * 1024 * 1024;
/// Entries that one file or one run can suggest.
const MAX_NEW: usize = 500;
/// Suggestions of one add-on that wait for a person before it runs again.
const MAX_WAITING: i64 = 3;

/// A program that is ready for one thing it may do.
#[derive(Clone)]
struct Ready {
    name: String,
    machine: Arc<Machine>,
    settings: Map<String, Value>,
}

impl Ready {
    async fn of(conn: &mut SqliteConnection, site: &str, one: &Active) -> Result<Self, Broken> {
        let addon = &one.installed.addon;
        let sha256 = &one.installed.sha256;
        let failed = |error: DbError| {
            tracing::error!(%error, addon = addon.id, "a program could not be read");
            Broken::Failed
        };
        let machine = match known(sha256) {
            Some(machine) => machine,
            None => {
                let wasm = addons::program_in(conn, site, &one.installed).await;
                let wasm = wasm.map_err(failed)?.ok_or(Broken::Failed)?;
                let uses = addon.program.iter().flat_map(|program| &program.uses);
                let functions: Vec<&str> = uses.map(|what| what.function()).collect();
                let read = tokio::task::spawn_blocking(move || Machine::read(&wasm, &functions));
                keep(sha256, read.await.map_err(|_| Broken::Failed)??)
            }
        };
        Ok(Self {
            name: addon.name.clone(),
            machine,
            settings: one.settings(),
        })
    }

    /// On a thread of its own, since a program computes for as long as it may.
    async fn call<T>(&self, what: Use, mut input: Value, limits: Limits) -> Result<T, Broken>
    where
        T: serde::de::DeserializeOwned + Send + 'static,
    {
        input["settings"] = json!(self.settings);
        let machine = self.machine.clone();
        let called =
            tokio::task::spawn_blocking(move || machine.call(what.function(), &input, limits));
        called.await.map_err(|_| Broken::Failed)?
    }
}

async fn those_that_may(
    conn: &mut SqliteConnection,
    site: &str,
    what: Use,
) -> Result<Vec<Active>, DbError> {
    if !may_run() {
        return Ok(Vec::new());
    }
    let mut all = addons::active_in(conn, site).await?;
    all.retain(|one| one.may(what));
    Ok(all)
}

/// Note how it went, for the screen of add-ons. Not while nobody can change
/// anything: what asked for it does not wait for that, and it is noted the next
/// time.
async fn went(pool: &SqlitePool, open: &Switch, site: &str, id: &str, problem: Option<&str>) {
    let noted = async {
        let mut tx = gesso_db::begin_immediate(pool).await?;
        if open.now().read_only() {
            return Ok(());
        }
        addons::went_in(&mut tx, site, id, problem).await?;
        tx.commit().await.map_err(DbError::from)
    };
    if let Err(error) = noted.await {
        tracing::warn!(%error, addon = id, "could not note how a program went");
    }
}

// ---------------------------------------------------------------- pages

/// Programs that change pages on their way to visitors. Empty for nearly every
/// site, and then nothing happens.
#[derive(Default)]
pub(crate) struct Changers(Vec<Changer>);

struct Changer {
    /// Another one whenever its pages have to be made again.
    key: String,
    id: String,
    was: Option<String>,
    ready: Result<Ready, Broken>,
    asked: AtomicUsize,
    failed: AtomicUsize,
    problem: Mutex<Option<String>>,
}

/// After so many pages in a row nothing more is asked of it: it would only take
/// time from all the others.
const GIVES_UP: usize = 3;

/// What a program knows about a page.
#[derive(Serialize, Clone, Copy)]
pub(crate) struct About<'a> {
    pub path: &'a str,
    pub title: &'a str,
    pub lang: &'a str,
}

impl Changers {
    pub(crate) async fn load(pool: &SqlitePool, site: &str) -> Result<Self, DbError> {
        if !may_run() {
            return Ok(Self::default());
        }
        let mut conn = pool.acquire().await?;
        let mut all = Vec::new();
        for one in those_that_may(&mut conn, site, Use::PagesChange).await? {
            let ready = Ready::of(&mut conn, site, &one).await;
            all.push(Changer {
                key: format!("{} {}", one.installed.sha256, json!(one.settings())),
                id: one.installed.addon.id.clone(),
                was: one.state.problem.clone(),
                ready,
                asked: AtomicUsize::new(0),
                failed: AtomicUsize::new(0),
                problem: Mutex::new(None),
            });
        }
        Ok(Self(all))
    }

    /// For what decides whether a page has to be made again. `None` without any,
    /// so that the pages of all other sites stay as they are.
    pub(crate) fn key(&self) -> Option<String> {
        let keys: Vec<&str> = self.0.iter().map(|one| one.key.as_str()).collect();
        (!keys.is_empty()).then(|| keys.join("\n"))
    }

    /// The page as visitors get it. One that a program cannot change, or
    /// changes in a way it may not, stays as it was.
    pub(crate) fn change(&self, mut html: String, about: About<'_>) -> String {
        for one in &self.0 {
            match one.change(&html, about) {
                Ok(Some(changed)) => {
                    one.failed.store(0, Ordering::Relaxed);
                    html = changed;
                }
                Ok(None) => {}
                Err(broken) => {
                    one.failed.fetch_add(1, Ordering::Relaxed);
                    let mut problem = one.problem.lock().unwrap_or_else(PoisonError::into_inner);
                    problem.get_or_insert_with(|| format!("/{}: {broken}", about.path));
                }
            }
        }
        html
    }

    /// What there is to say on the screen of add-ons, see [`tell`].
    pub(crate) fn news(&self) -> Vec<News> {
        let mut out = Vec::new();
        for one in &self.0 {
            let now = one
                .problem
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            // Without a new page there is no news.
            if one.asked.load(Ordering::Relaxed) > 0 && now != one.was {
                out.push(News {
                    addon: one.id.clone(),
                    problem: now,
                });
            }
        }
        out
    }
}

/// How a program did with the pages of a site.
#[derive(Debug, Clone)]
pub(crate) struct News {
    addon: String,
    problem: Option<String>,
}

/// Say on the screen of add-ons how publishing went for their programs.
pub(crate) async fn tell(pool: &SqlitePool, open: &Switch, site: &str, news: &[News]) {
    for one in news {
        went(pool, open, site, &one.addon, one.problem.as_deref()).await;
    }
}

impl Changer {
    fn change(&self, html: &str, about: About<'_>) -> Result<Option<String>, Broken> {
        if self.failed.load(Ordering::Relaxed) >= GIVES_UP {
            return Ok(None);
        }
        self.asked.fetch_add(1, Ordering::Relaxed);
        let ready = self.ready.as_ref().map_err(Clone::clone)?;
        let (before, body, after) = page::body_of(html).ok_or(Broken::Failed)?;
        let input = json!({ "page": about, "html": body, "settings": ready.settings });
        let name = Use::PagesChange.function();
        let changed: String = ready.machine.call(name, &input, Limits::SHORT)?;
        if changed == body {
            return Ok(None);
        }
        page::check(body, &changed).map_err(|page::Refused(why)| {
            Broken::Says(format!("The page was not changed: {why}."))
        })?;
        Ok(Some([before, &changed, after].concat()))
    }
}

// ---------------------------------------------------------------- entries

/// A collection as a program reads it.
fn shape_of(collection: &Collection, fields: &[Field]) -> Value {
    let fields: Vec<Value> = fields
        .iter()
        .map(|field| json!({ "key": field.key, "name": field.name, "type": field.field_type }))
        .collect();
    json!({ "slug": collection.slug, "name": collection.name,
            "title_field": collection.title_field, "fields": fields })
}

fn entry_of(collection: &Collection, item: &Item) -> Value {
    json!({ "address": format!("{}/{}", collection.slug, item.slug), "slug": item.slug,
            "title": item.title(collection), "values": item.data })
}

/// What an add-on says about an entry.
pub(crate) struct Said {
    /// Name of the add-on.
    pub by: String,
    pub message: String,
    pub field: Option<String>,
}

#[derive(Deserialize)]
struct Found {
    message: String,
    #[serde(default)]
    field: Option<String>,
}

/// Ask every program that checks entries about this one.
pub(crate) async fn check_entry(
    state: &AppState,
    site: &str,
    item: &Item,
) -> Result<Vec<Said>, DbError> {
    let mut conn = state.pool.acquire().await?;
    let mut all = Vec::new();
    for one in those_that_may(&mut conn, site, Use::EntriesCheck).await? {
        all.push((Ready::of(&mut conn, site, &one).await, one));
    }
    if all.is_empty() {
        return Ok(Vec::new());
    }
    let collection = collections::get_in(&mut conn, &item.collection_id).await?;
    let collection = &collection.ok_or(DbError::NotFound)?;
    let fields = &collections::list_fields_on(&mut conn, &collection.id).await?;
    drop(conn);
    let mut out = Vec::new();
    for (ready, one) in all {
        let addon = &one.installed.addon;
        let input = json!({ "collection": shape_of(collection, fields),
                            "entry": entry_of(collection, item) });
        let found = match ready {
            Ok(ready) => ready.call(Use::EntriesCheck, input, Limits::SHORT).await,
            Err(broken) => Err(broken),
        };
        let found: Result<Vec<Found>, Broken> = found;
        let problem = found.as_ref().err().map(ToString::to_string);
        if problem != one.state.problem {
            let problem = problem.as_deref();
            went(&state.pool, &state.switch, site, &addon.id, problem).await;
        }
        for found in found.into_iter().flatten().take(20) {
            let message = gesso_core::names::plain(&found.message);
            let message: String = message.trim().chars().take(300).collect();
            let known = |key: &String| fields.iter().any(|field| field.key == *key);
            if !message.is_empty() {
                out.push(Said {
                    by: addon.name.clone(),
                    message,
                    field: found.field.filter(known),
                });
            }
        }
    }
    Ok(out)
}

/// All entries of a collection outside the trash, or only those that visitors
/// see, as a program gets them. Refuses more than fits instead of leaving some
/// out without a word.
async fn entries(
    conn: &mut SqliteConnection,
    collection: &Collection,
    fields: &[Field],
    state: Option<State>,
    room: &mut usize,
) -> Result<Result<Vec<Value>, String>, DbError> {
    let mut out = Vec::new();
    let mut after = None;
    loop {
        let query = Query {
            collection_id: &collection.id,
            state,
            text: "",
            filters: &[],
            sort: None,
            after: after.as_deref(),
            offset: 0,
            limit: 200,
            want: Want::Whole,
            reach: Reach::Everywhere,
            among: None,
        };
        let page = listing::list_in(conn, &query, fields).await?;
        for row in &page.items {
            let entry = entry_of(collection, &row.item);
            let size = entry.to_string().len();
            if out.len() >= MAX_ENTRIES || size > *room {
                return Ok(Err(format!(
                    "“{}” has more entries than an add-on can take in one go.",
                    collection.name
                )));
            }
            *room -= size;
            out.push(entry);
        }
        after = page.next;
        if after.is_none() {
            return Ok(Ok(out));
        }
    }
}

// ---------------------------------------------------------------- files

/// A file that a program can read or write here.
#[derive(Serialize)]
pub(super) struct Offer {
    addon: String,
    name: String,
    #[serde(flatten)]
    format: FileFormat,
    reads: bool,
    writes: bool,
}

pub(super) async fn offers(conn: &mut SqliteConnection, site: &str) -> Result<Vec<Offer>, DbError> {
    let mut out = Vec::new();
    if !may_run() {
        return Ok(out);
    }
    for one in addons::active_in(conn, site).await? {
        let (reads, writes) = (one.may(Use::EntriesImport), one.may(Use::EntriesExport));
        let addon = &one.installed.addon;
        let formats = addon.program.iter().flat_map(|program| &program.formats);
        out.extend(formats.filter(|_| reads || writes).map(|format| Offer {
            addon: addon.id.clone(),
            name: addon.name.clone(),
            format: format.clone(),
            reads,
            writes,
        }));
    }
    Ok(out)
}

/// A program for files of this kind, and what the kind is.
async fn for_files(
    conn: &mut SqliteConnection,
    site: &str,
    what: Use,
    (addon, format): (&str, &str),
) -> Result<(Ready, FileFormat), Failed> {
    let mut all = those_that_may(conn, site, what).await?;
    all.retain(|one| one.installed.addon.id == addon);
    let one = all.pop().ok_or(DbError::NotFound)?;
    let formats = one
        .installed
        .addon
        .program
        .iter()
        .flat_map(|program| &program.formats);
    let format = formats.into_iter().find(|one| one.id == format).cloned();
    let format = format.ok_or(DbError::NotFound)?;
    Ok((Ready::of(conn, site, &one).await?, format))
}

/// Why no file or no entries came of it.
pub(super) enum Failed {
    Db(DbError),
    Api(ApiError),
    Says(String),
}

impl From<DbError> for Failed {
    fn from(error: DbError) -> Self {
        Self::Db(error)
    }
}

impl From<ApiError> for Failed {
    fn from(error: ApiError) -> Self {
        Self::Api(error)
    }
}

impl From<Broken> for Failed {
    fn from(broken: Broken) -> Self {
        Self::Says(broken.to_string())
    }
}

impl From<Problem> for Failed {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::Refused(refusal) => Self::Says(refusal.plain()),
            Problem::Broken(error) => Self::Db(error),
        }
    }
}

/// Text, or anything else in base64.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Content {
    Text(String),
    Base64(String),
}

impl Content {
    fn of(bytes: Vec<u8>) -> Self {
        use base64::Engine as _;
        match String::from_utf8(bytes) {
            Ok(text) => Self::Text(text),
            Err(other) => {
                let standard = base64::engine::general_purpose::STANDARD;
                Self::Base64(standard.encode(other.as_bytes()))
            }
        }
    }

    fn bytes(self) -> Result<Vec<u8>, Broken> {
        use base64::Engine as _;
        match self {
            Self::Text(text) => Ok(text.into_bytes()),
            Self::Base64(text) => {
                let standard = base64::engine::general_purpose::STANDARD;
                standard.decode(text).map_err(|_| Broken::Answer)
            }
        }
    }
}

/// Write the entries of a collection to a file.
pub(super) async fn export(
    state: &AppState,
    collection: &Collection,
    which: (&str, &str),
) -> Result<(FileFormat, Vec<u8>), Failed> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let site = &collection.site_id;
    let (ready, format) = for_files(&mut conn, site, Use::EntriesExport, which).await?;
    let fields = collections::list_fields_on(&mut conn, &collection.id).await?;
    let mut room = MAX_GIVEN;
    let all = entries(&mut conn, collection, &fields, None, &mut room).await?;
    drop(conn);
    let input = json!({ "format": format.id, "collection": shape_of(collection, &fields),
                        "entries": all.map_err(Failed::Says)? });
    let file: Content = ready.call(Use::EntriesExport, input, Limits::LONG).await?;
    Ok((format, file.bytes()?))
}

/// An entry as a program suggests it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewEntry {
    /// Slug of its collection. Only a program that runs by itself says it.
    #[serde(default)]
    collection: Option<String>,
    title: String,
    #[serde(default)]
    slug: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    fields: Map<String, Value>,
}

/// Read entries from a file. They become drafts of one change, which somebody
/// looks through, keeps or throws away. Answers with its id and how many.
pub(super) async fn import(
    state: &AppState,
    (user, ip): (&AuthUser, &str),
    collection: &Collection,
    which: (&str, &str),
    file: Vec<u8>,
) -> Result<(String, usize), Failed> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let site = &collection.site_id;
    let (ready, format) = for_files(&mut conn, site, Use::EntriesImport, which).await?;
    let fields = collections::list_fields_on(&mut conn, &collection.id).await?;
    drop(conn);
    let input = json!({ "format": format.id, "file": Content::of(file),
                        "collection": shape_of(collection, &fields) });
    let found: Vec<NewEntry> = ready.call(Use::EntriesImport, input, Limits::LONG).await?;
    if found.is_empty() {
        return Err(Failed::Says("There are no entries in this file.".into()));
    }
    let app = as_app(&ready.name);
    let who = Who {
        user,
        app: &app,
        connection: None,
        person: false,
        ip: Some(ip),
    };
    let mut tx = user.begin(&state.pool).await?;
    let note = format!("Entries from a file ({})", format.name);
    let slug = &collection.slug;
    let made = make(&mut tx, state, (site, slug), who, &note, None, &found).await?;
    record(
        &mut tx,
        who,
        &made,
        &format!("{} entries for {slug}", found.len()),
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(state);
    Ok((made, found.len()))
}

/// How a suggestion names an add-on.
fn as_app(name: &str) -> String {
    format!("{name} (add-on)")
}

async fn record(
    conn: &mut SqliteConnection,
    who: Who<'_>,
    set: &str,
    detail: &str,
) -> Result<(), DbError> {
    let detail = format!("by {}: {detail}", who.app);
    let user = Some(who.id());
    audit::record(
        conn,
        "change.suggest",
        user,
        Some(set),
        who.ip,
        Some(&detail),
    )
    .await
}

/// Suggest new entries in one change. Answers with its id.
async fn make(
    conn: &mut SqliteConnection,
    state: &AppState,
    (site, kind): (&str, &str),
    who: Who<'_>,
    note: &str,
    change: Option<String>,
    all: &[NewEntry],
) -> Result<String, Failed> {
    if all.len() > MAX_NEW {
        let message = format!(
            "There are {} entries in it. The most is {MAX_NEW}.",
            all.len()
        );
        return Err(Failed::Says(message));
    }
    let mut change = change;
    for (n, entry) in all.iter().enumerate() {
        let new = New {
            kind: match (kind, &entry.collection) {
                ("", Some(own)) => own,
                (chosen, _) => chosen,
            },
            title: &entry.title,
            slug: entry.slug.as_deref(),
            description: entry.description.as_deref(),
            fields: Some(&entry.fields),
            blocks: None,
            note: change.is_none().then_some(note),
            change: change.as_deref(),
            translation_of: None,
            language: None,
        };
        let done = change::create(conn, state, site, who, new).await;
        let title: String = entry.title.chars().take(60).collect();
        let done = done.map_err(|why| why.before(&format!("Entry {} “{title}”: ", n + 1)))?;
        change = Some(done.set.id);
    }
    Ok(change.ok_or(DbError::NotFound)?)
}

// ---------------------------------------------------------------- by itself

/// What a program that runs by itself suggests.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ideas {
    /// One sentence for whoever decides.
    #[serde(default)]
    note: String,
    /// New values, by the address of the entry and the key of the field.
    #[serde(default)]
    set: Vec<NewValue>,
    #[serde(default)]
    new: Vec<NewEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewValue {
    /// `menu/soup`
    entry: String,
    field: String,
    value: Value,
}

/// Run each program when its time comes. Sleeps while none is due.
pub(crate) async fn run(state: AppState) {
    let alarm = Alarm::new(&state.pool, &["addon_programs"]);
    loop {
        match run_due(&state, gesso_db::now_ms()).await {
            Ok(next) => alarm.wait(next).await,
            Err(error) => {
                tracing::error!(%error, "a program of an add-on could not be run");
                alarm.rest().await;
            }
        }
    }
}

/// Run what is due at `now`. Returns when the next one is.
pub(super) async fn run_due(state: &AppState, now: i64) -> Result<Option<i64>, DbError> {
    if !may_run() {
        return Ok(None);
    }
    loop {
        let mut conn = state.pool.acquire().await?;
        let next = addons::next_run(&mut conn).await?;
        drop(conn);
        if next.is_none_or(|due| due > now) {
            return Ok(next);
        }
        let mut tx = switch::turn(state).await?;
        let due = addons::take_due(&mut tx, now).await?;
        tx.commit().await?;
        let Some((site, addon)) = due else {
            continue;
        };
        let problem = match once(state, &site, &addon, now).await {
            Ok(()) => None,
            Err(Failed::Says(why)) => Some(why),
            Err(Failed::Api(error)) => Some(error.message().to_owned()),
            Err(Failed::Db(error)) => {
                tracing::error!(%error, addon, "the suggestions of an add-on were not stored");
                Some(ApiError::internal().message().to_owned())
            }
        };
        let mut tx = switch::turn(state).await?;
        addons::went_in(&mut tx, &site, &addon, problem.as_deref()).await?;
        tx.commit().await?;
    }
}

/// The person for whom a program suggests, as they are now.
async fn person(conn: &mut SqliteConnection, id: Option<&str>) -> Result<AuthUser, Failed> {
    let gone = || {
        Failed::Says(
            "Whoever turned this on may no longer edit the site. Turn it off and on again.".into(),
        )
    };
    let user = gesso_db::users::get(&mut *conn, id.ok_or_else(gone)?).await?;
    // It reads the whole site, so it needs somebody who may.
    let user = user.filter(|user| !user.reach().is_limited());
    let user = user.ok_or_else(gone)?;
    let user = AuthUser(SessionUser {
        session: None,
        user_id: user.id,
        name: user.name,
        role: user.role,
        design: user.design,
        messages: false,
        own: user.own,
        strong: false,
        needs_two_factor: false,
        visits_until: None,
    });
    match user.can(gesso_core::roles::Permission::Edit) {
        true => Ok(user),
        false => Err(gone()),
    }
}

async fn once(state: &AppState, site: &str, addon: &str, now: i64) -> Result<(), Failed> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let mut all = those_that_may(&mut conn, site, Use::Schedule).await?;
    all.retain(|one| one.installed.addon.id == addon);
    let Some(one) = all.pop() else {
        return Ok(());
    };
    let decided_by = one.state.decided_by.clone();
    let user = person(&mut conn, decided_by.as_deref()).await?;
    let ready = Ready::of(&mut conn, site, &one).await?;
    let app = as_app(&ready.name);
    // Nobody reads the fourth list of the same ideas.
    if gesso_db::change_sets::waiting_of_in(&mut conn, site, &app).await? >= MAX_WAITING {
        return Ok(());
    }
    let mut room = MAX_GIVEN;
    let (mut shapes, mut given) = (Vec::new(), Vec::new());
    for shape in gesso_db::published::site_schema_in(&mut conn, site).await? {
        let (collection, fields) = (&shape.collection, &shape.fields);
        // What is online, with its latest words.
        let live = Some(State::Live);
        let all = entries(&mut conn, collection, fields, live, &mut room).await?;
        given.extend(all.map_err(Failed::Says)?);
        shapes.push(shape_of(collection, fields));
    }
    drop(conn);
    let input = json!({ "now": now, "collections": shapes, "entries": given });
    let ideas: Ideas = ready.call(Use::Schedule, input, Limits::LONG).await?;
    if ideas.set.is_empty() && ideas.new.is_empty() {
        return Ok(());
    }
    let who = Who {
        user: &user,
        app: &app,
        connection: None,
        person: false,
        ip: None,
    };
    let note = gesso_core::names::plain(ideas.note.trim());
    let note = match note.is_empty() {
        true => "Ideas for the site".to_owned(),
        false => note.chars().take(300).collect(),
    };
    let mut tx = switch::turn(state).await?;
    // They may have lost the right while the program was running.
    person(&mut tx, decided_by.as_deref()).await?;
    let mut set = None;
    if !ideas.set.is_empty() {
        let edits: Vec<Value> = ideas
            .set
            .iter()
            .map(|one| {
                json!({ "at": format!("{}#{}", one.entry, one.field), "do": "set",
                        "value": one.value })
            })
            .collect();
        let ask = Edits {
            edits: &edits,
            rev: None,
            note: &note,
            change: None,
            most: i64::try_from(MAX_NEW).unwrap_or(i64::MAX),
        };
        set = Some(change::edit(&mut tx, site, who, ask).await?.set.id);
    }
    if !ideas.new.is_empty() {
        set = Some(make(&mut tx, state, (site, ""), who, &note, set, &ideas.new).await?);
    }
    let detail = format!("{} values, {} entries", ideas.set.len(), ideas.new.len());
    record(&mut tx, who, &set.unwrap_or_default(), &detail).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(state);
    Ok(())
}
