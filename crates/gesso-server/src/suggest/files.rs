//! Files that a change brings.
//!
//! An app names an address, and nothing asks for it: it can carry words that
//! were read on this site. The file is loaded when a person keeps the change,
//! see [`load`]. Or the app sends the file itself, to an address that works
//! once. Until a file is here, pages name it by an id that stands for it, and
//! [`settle_in`] puts the real one in its place.

use super::change::{decided, take, Done, Who};
use super::decide::Which;
use super::names::Names;
use super::refusal::{Code, Problem};
use super::say::{files as say, whole};
use super::value::refuse;
use crate::auth::AuthUser;
use crate::host::switch;
use crate::http::wire::{Fail, Res};
use crate::http::{ApiError, AppState};
use crate::import::migrate::{fetch_document, FetchError};
use crate::media::sniff::{Group, Kind};
use crate::media::{self, Ingested};
use axum::http::StatusCode;
use gesso_core::changes::{ChangeStatus, Node, Op};
use gesso_core::content::new_id;
use gesso_core::roles::Permission;
use gesso_db::change_files::{self as store, File};
use gesso_db::change_sets::{self, part, ChangeSet, Hand, Part};
use gesso_db::connections::{self, Connected, Level};
use gesso_db::revisions::Author;
use gesso_db::rights::{Because, Right};
use gesso_db::targets::Doc;
use gesso_db::{audit, usage, DbError};
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

/// Where apps send a file, with the token behind it.
pub(crate) const SEND_TO: &str = "/mcp/files/";
/// Characters of an address.
const MAX_URL: usize = 2_000;
/// How long somebody who keeps a change waits for one file.
const WAIT: Duration = Duration::from_secs(20);
/// Files loaded at the same time.
const AT_ONCE: usize = 4;

/// Arguments of `add_media`.
pub(crate) struct New<'a> {
    pub name: &'a str,
    pub alt: &'a str,
    pub url: Option<&'a str>,
    pub change: Option<&'a str>,
}

/// What the name of a file, or the end of its address, says it is.
fn kind_of(name: &str, url: Option<&str>) -> Group {
    let of = |text: &str| {
        let text = text.split(['?', '#']).next().unwrap_or(text);
        let ext = text.rsplit('/').next()?.rsplit_once('.')?.1;
        let ext = ext.to_ascii_lowercase();
        let ext = if ext == "jpeg" { "jpg" } else { &ext };
        Some(Kind::from_ext(ext)?.group())
    };
    of(name).or_else(|| of(url?)).unwrap_or(Group::Image)
}

fn check_url(url: &str) -> Result<String, Problem> {
    let wrong = || refuse(Code::ValueRefused, say::URL).allowed(say::URL_ALLOWED);
    let read = url::Url::parse(url).map_err(|_| wrong())?;
    let plain = matches!(read.scheme(), "https" | "http")
        && read.host_str().is_some()
        && read.username().is_empty()
        && read.password().is_none();
    let read = String::from(read);
    match plain && read.len() <= MAX_URL {
        true => Ok(read),
        false => Err(wrong().into()),
    }
}

/// Put a file into a change that is not here yet. The second value is where
/// the app sends it, when it named no address.
pub(crate) async fn add(
    conn: &mut SqliteConnection,
    state: &AppState,
    site: &str,
    who: Who<'_>,
    new: New<'_>,
) -> Result<(Done, Option<String>), Problem> {
    let name = media::clean_name(new.name);
    if new.name.trim().is_empty() {
        return Err(refuse(Code::ValueRefused, say::NAME).into());
    }
    let alt = media::clean_alt(new.alt)
        .map_err(|_| refuse(Code::ValueRefused, say::long_alt(media::MAX_ALT_CHARS)))?;
    let url = new.url.map(str::trim).filter(|url| !url.is_empty());
    let url = url.map(check_url).transpose()?;
    if url.is_none() && who.connection.is_none() {
        return Err(refuse(Code::ValueRefused, say::URL)
            .allowed(say::URL_ALLOWED)
            .into());
    }
    let kind = kind_of(&name, url.as_deref());
    let note = say::note(&name);
    let note = new.change.is_none().then_some(note.as_str());
    let set = take(conn, site, who, new.change, note).await?;
    if store::count_in(conn, &set.id).await? >= store::MOST {
        let what = say::many(store::MOST);
        return Err(refuse(Code::ValueRefused, what)
            .next(whole::NEW_CHANGE)
            .into());
    }
    let random = || crate::auth::new_secret().map_err(|_| DbError::Busy);
    let token = match url {
        Some(_) => None,
        None => Some(random()?),
    };
    let hash = token.as_deref().map(crate::auth::hash_secret);
    let id = media::content_hash(random()?.as_bytes());
    let file = store::New {
        set: &set.id,
        id: &id,
        name: &name,
        alt: &alt,
        kind: kind.as_str(),
        url: url.as_deref(),
        token_hash: hash.as_ref().map(<[u8; 32]>::as_slice),
    };
    let added = store::add_in(conn, &file).await;
    added.map_err(|error| decided(error, &name))?;
    let mut names = Names::load(conn, site).await?;
    names.learn(conn, &id).await?;
    let file = names.file(&id).ok_or(DbError::NotFound)?;
    let mut line = super::read::file_line(file);
    line.push('\n');
    line.push_str(&match (&token, &url) {
        (Some(token), _) => say::send(&format!("{}{SEND_TO}{token}", state.origin)),
        (None, url) => say::waits(url.as_deref().unwrap_or_default()),
    });
    line.push('\n');
    line.push_str(&say::use_it(&file.address, &set.id));
    let done = Done {
        docs: Vec::new(),
        files: vec![line],
        site: Vec::new(),
        notes: Vec::new(),
        edits: 1,
        set,
    };
    Ok((done, token))
}

/// Something that a file is replaced by: the file of the library, or nothing.
type Places = BTreeMap<String, Option<(String, String)>>;

/// What stands in the place of a text. `None` when it says nothing about them.
fn text_with(text: &str, places: &Places) -> Option<String> {
    let mut out = None::<String>;
    for (id, to) in places {
        let now = out.as_deref().unwrap_or(text);
        if !now.contains(id.as_str()) {
            continue;
        }
        let path = store::path(id);
        out = Some(match to {
            Some((media, path_to)) => now.replace(&path, path_to).replace(id, media),
            None if now == path || now == id => String::new(),
            // The picture goes, and the words around it stay.
            None => without_pictures(now, &path).replace(&path, ""),
        });
    }
    out
}

fn without_pictures(html: &str, path: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find("<img ") {
        let end = rest[at..].find('>').map_or(rest.len(), |end| at + end + 1);
        out.push_str(&rest[..at]);
        if !rest[at..end].contains(path) {
            out.push_str(&rest[at..end]);
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Whether anything changed. A value that is empty now is taken away.
fn write_value(value: &mut Value, places: &Places) -> bool {
    match value {
        Value::String(text) => match text_with(text, places) {
            Some(new) => {
                *text = new;
                true
            }
            None => false,
        },
        Value::Array(all) => {
            let mut changed = false;
            all.retain_mut(|one| {
                let written = write_value(one, places);
                changed |= written;
                !(written && *one == "")
            });
            changed
        }
        Value::Object(all) => write_map(all, places),
        _ => false,
    }
}

/// The same for one value of a few with names. Returns whether it changed, and
/// whether it stays.
fn write_named(one: &mut Value, places: &Places) -> (bool, bool) {
    let changed = write_value(one, places);
    (changed, !(changed && *one == ""))
}

fn write_map(all: &mut Map<String, Value>, places: &Places) -> bool {
    let mut changed = false;
    all.retain(|_, one| {
        let (written, stays) = write_named(one, places);
        changed |= written;
        stays
    });
    changed
}

fn write_node(node: &mut Node, places: &Places) -> bool {
    let mut changed = false;
    node.props.retain(|_, one| {
        let (written, stays) = write_named(one, places);
        changed |= written;
        stays
    });
    if let Some(new) = node
        .content
        .as_deref()
        .and_then(|text| text_with(text, places))
    {
        node.content = Some(new);
        changed = true;
    }
    for child in &mut node.children {
        changed |= write_node(child, places);
    }
    changed
}

fn write_op(op: &mut Op, places: &Places) -> bool {
    match op {
        Op::Insert { node, .. } => write_node(node, places),
        Op::Set { id, prop, value } => {
            let changed = write_value(value, places);
            if changed && *value == "" {
                *op = Op::Unset {
                    id: std::mem::take(id),
                    prop: std::mem::take(prop),
                };
            }
            changed
        }
        Op::SetContent {
            content: Some(text),
            ..
        } => match text_with(text, places) {
            Some(new) => {
                *text = new;
                true
            }
            None => false,
        },
        _ => false,
    }
}

/// The draft with the files in their places, when it names one of them.
fn write_doc(doc: &Doc, places: &Places) -> Result<Option<Doc>, DbError> {
    let mut doc = doc.clone();
    let changed = match &mut doc {
        Doc::Page(page) => {
            let mut tree = serde_json::to_value(&page.tree)?;
            let changed = write_value(&mut tree, places) | write_map(&mut page.seo, places);
            page.tree = serde_json::from_value(tree)?;
            changed
        }
        Doc::Item { item, .. } => {
            write_map(&mut item.data, places) | write_map(&mut item.seo, places)
        }
    };
    Ok(changed.then_some(doc))
}

/// Put the files that are here now in the place of what stood for them, in the
/// suggestions and drafts of a change, and nothing in the place of those that a
/// person has discarded.
pub(crate) async fn settle_in(
    conn: &mut SqliteConnection,
    set: &ChangeSet,
    by: Option<&str>,
) -> Result<(), DbError> {
    let files = store::of_set_in(conn, &set.id).await?;
    if files.is_empty() {
        return Ok(());
    }
    let parts = change_sets::parts_in(conn, &set.id).await?;
    let gone = |file: &File| {
        let part = parts.iter().find(|part| part.subject == file.id);
        part.is_some_and(|part| part.status == ChangeStatus::Undone)
    };
    let mut places = Places::new();
    for file in files {
        let row = match &file.media_id {
            Some(media) => gesso_db::media::get_in(conn, media).await?,
            None => None,
        };
        let to = match row {
            Some(row) => Some((row.id.clone(), format!("/media/{}.{}", row.id, row.ext))),
            None if gone(&file) => None,
            None => continue,
        };
        places.insert(file.id, to);
    }
    if places.is_empty() {
        return Ok(());
    }
    store::rewrite_edits_in(conn, &set.id, |patch| {
        let mut changed = false;
        for op in patch {
            changed |= write_op(op, &places);
        }
        changed
    })
    .await?;
    let Some(user) = set.user_id.as_deref().or(by) else {
        return Ok(());
    };
    for draft in parts.iter().filter(|one| one.kind == part::DRAFT) {
        let Some(target) = draft.target() else {
            continue;
        };
        let doc = Doc::get_in_site(conn, &set.site_id, &target).await?;
        let Some(doc) = doc
            .map(|doc| write_doc(&doc, &places))
            .transpose()?
            .flatten()
        else {
            continue;
        };
        let right = Right::Allowed(Because::ServerMade);
        let waiting = draft.status == ChangeStatus::Proposed;
        let written = if waiting && !change_sets::touched_in(conn, draft).await? {
            let hand = Hand {
                user,
                app: &set.app,
                ip: None,
                right,
            };
            change_sets::write_own_in(conn, &set.id, &doc, (&[], &[]), hand).await
        } else {
            let author = Author {
                user: Some(user),
                agent: Some(&set.app),
                suggestion: Some(&set.id),
                ..Author::default()
            };
            doc.update_in(conn, &author, right).await
        };
        match written {
            // A field that has to have a file goes on without one. Its page
            // says so before somebody publishes it.
            Ok(_) | Err(DbError::Validation(_)) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// The app whose suggestion brings a file that this draft shows and that is not
/// here yet.
pub(crate) async fn awaited_in(
    conn: &mut SqliteConnection,
    doc: &Doc,
) -> Result<Option<String>, DbError> {
    let text = serde_json::to_string(&doc.node())?;
    store::awaited_in(conn, &text).await
}

/// Whether the pages and entries that `which` is about name one of these
/// files, by id. Whole changes are asked about all.
async fn named_in(
    conn: &mut SqliteConnection,
    set: &ChangeSet,
    which: Which<'_>,
    files: &[File],
) -> Result<Vec<bool>, DbError> {
    let mut texts = Vec::new();
    for edit in change_sets::edits_in(conn, &set.id).await? {
        if edit.status == ChangeStatus::Proposed && which.has(&edit.target.id) {
            texts.push(serde_json::to_string(&edit.patch)?);
        }
    }
    for one in change_sets::parts_in(conn, &set.id).await? {
        let draft = one.kind == part::DRAFT && one.status == ChangeStatus::Proposed;
        if let Some(target) = one.target().filter(|_| draft && which.has(&one.subject)) {
            if let Some(doc) = Doc::get_in(conn, &target).await? {
                texts.push(serde_json::to_string(&doc.node())?);
            }
        }
    }
    // By its own id, or by the one it has in the library.
    let has = |file: &File| {
        let ids = [Some(&file.id), file.media_id.as_ref()];
        let mut ids = ids.into_iter().flatten();
        ids.any(|id| texts.iter().any(|text| text.contains(id.as_str())))
    };
    Ok(files.iter().map(has).collect())
}

/// 409: a change cannot be kept because of this file.
fn stopped(file: &File, message: String) -> Fail {
    let body = json!({ "error": "file", "message": message, "of": [file.id] });
    Fail::Body(StatusCode::CONFLICT, Box::new(body))
}

fn is_open(parts: &[Part], file: &File) -> bool {
    let part = parts.iter().find(|part| part.subject == file.id);
    part.is_some_and(|part| part.status == ChangeStatus::Proposed)
}

/// Decide about the files of what a person keeps. Those that a kept page shows
/// are kept with it. Refuses while one of them is not here.
pub(crate) async fn keep_in(
    conn: &mut SqliteConnection,
    set: &ChangeSet,
    which: Which<'_>,
) -> Res<()> {
    let mut files = store::of_set_in(conn, &set.id).await?;
    if files.is_empty() {
        return Ok(());
    }
    let parts = change_sets::parts_in(conn, &set.id).await?;
    files.retain(|file| is_open(&parts, file));
    let named = named_in(conn, set, which, &files).await?;
    for (file, named) in files.iter().zip(named) {
        if !named && !which.has(&file.id) {
            continue;
        }
        let part = parts.iter().find(|part| part.subject == file.id);
        let part = part.ok_or(DbError::NotFound)?;
        let status = match &file.media_id {
            Some(media) => {
                store::settled_in(conn, media).await?;
                ChangeStatus::Kept
            }
            None if named => {
                let why = match file.url {
                    Some(_) => say::not_loaded(&file.name),
                    None => say::not_sent(&file.name, &set.app),
                };
                return Err(stopped(file, why));
            }
            None => ChangeStatus::Undone,
        };
        change_sets::decided_in(conn, &part.id, status).await?;
    }
    Ok(())
}

/// Gone with whatever is in it.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Load the files that a person is about to keep and that the change takes from
/// other sites. This is the one moment at which their addresses are asked. Call
/// it before the transaction of [`super::decide::keep`]: it can take a while,
/// and every file that arrived is there for the next try.
pub(crate) async fn load(
    state: &AppState,
    (user, ip): (&AuthUser, Option<&str>),
    set: &ChangeSet,
    which: Which<'_>,
) -> Res<()> {
    user.require(Permission::Edit)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let mut files = store::of_set_in(&mut conn, &set.id).await?;
    let parts = change_sets::parts_in(&mut conn, &set.id).await?;
    files.retain(|file| file.media_id.is_none() && file.url.is_some() && is_open(&parts, file));
    let named = named_in(&mut conn, set, which, &files).await?;
    drop(conn);
    let mut wanted: Vec<File> = files
        .into_iter()
        .zip(named)
        .filter(|(file, named)| *named || which.has(&file.id))
        .map(|(file, _)| file)
        .collect();
    wanted.reverse();
    if wanted.is_empty() {
        return Ok(());
    }
    let (state, set) = (state.clone(), set.clone());
    let (user, ip) = (user.clone(), ip.map(str::to_owned));
    // It ends as a whole, whoever stops waiting for it.
    let all = tokio::spawn(async move { load_all(&state, &user, ip, &set, wanted).await });
    all.await.map_err(|_| ApiError::internal())?
}

async fn load_all(
    state: &AppState,
    user: &AuthUser,
    ip: Option<String>,
    set: &ChangeSet,
    mut wanted: Vec<File>,
) -> Res<()> {
    let mut running = tokio::task::JoinSet::new();
    let mut failed = None;
    loop {
        while running.len() < AT_ONCE && failed.is_none() {
            let Some(file) = wanted.pop() else { break };
            let (state, set) = (state.clone(), set.clone());
            let (user, ip) = (user.clone(), ip.clone());
            running.spawn(async move {
                let by = (By::Person(&user), ip.as_deref());
                load_one(&state, by, &set, file).await
            });
        }
        match running.join_next().await {
            None => break,
            Some(Ok(Ok(()))) => {}
            Some(Ok(Err(why))) => failed = failed.or(Some(why)),
            Some(Err(_)) => failed = failed.or(Some(ApiError::internal().into())),
        }
    }
    failed.map_or(Ok(()), Err)
}

/// Whose word a file is taken on. They are asked for again when it is here:
/// that can be minutes later.
#[derive(Clone, Copy)]
pub(crate) enum By<'a> {
    /// Who keeps the change.
    Person(&'a AuthUser),
    /// The app that sends the file, for the person it belongs to.
    App(&'a Connected),
}

impl By<'_> {
    fn id(&self) -> &str {
        match self {
            Self::Person(user) => &user.0.user_id,
            Self::App(of) => &of.user_id,
        }
    }

    async fn begin(&self, state: &AppState) -> Result<gesso_db::Tx, ApiError> {
        let of = match self {
            Self::Person(user) => {
                let tx = user.begin(&state.pool).await?;
                state.switch.still_open()?;
                return Ok(tx);
            }
            Self::App(of) => of,
        };
        let mut tx = gesso_db::begin_immediate(&state.pool).await?;
        state.switch.still_open()?;
        let now = connections::by_id_in(&mut tx, &of.id, gesso_db::now_ms()).await?;
        match now.is_some_and(|now| may_send(&now)) {
            true => Ok(tx),
            false => Err(ApiError::not_found()),
        }
    }
}

/// Whether an app may send files for a change now.
pub(crate) fn may_send(of: &Connected) -> bool {
    !of.needs_two_factor
        && !of.rights.reach().is_limited()
        && of.level.within(of.rights.access()) >= Level::Suggest
}

/// Why another site gave out no file. The words of [`FetchError`] are about an
/// import.
fn reason(why: &FetchError) -> String {
    match why {
        FetchError::Status(404 | 410) => say::NOT_THERE.to_owned(),
        FetchError::Status(401 | 403) => say::NOT_GIVEN.to_owned(),
        FetchError::Status(code) => say::answered(*code),
        why => why.to_string(),
    }
}

async fn load_one(
    state: &AppState,
    by: (By<'_>, Option<&str>),
    set: &ChangeSet,
    file: File,
) -> Res<()> {
    let url = file.url.clone().unwrap_or_default();
    let folder = Folder(state.media.spool_dir.join(format!("change-{}", new_id())));
    let max = state.media.limits.largest() as u64;
    let loopback = state.config.import_test_allow_loopback;
    let got = tokio::time::timeout(WAIT, fetch_document(&url, &folder.0, max, loopback)).await;
    let failed = |why: &str| stopped(&file, say::failed(&file.name, why));
    let path = match got {
        Ok(Ok(path)) => path,
        Ok(Err(why)) => return Err(failed(&reason(&why))),
        Err(_) => return Err(failed(say::SLOW)),
    };
    let got = media::ingest_file(state, &path, &file.name, &file.alt, by.0.id()).await;
    let got = got.map_err(|error| {
        let error = ApiError::from(error);
        failed(error.message())
    })?;
    arrive(state, by, set, &file, got, false).await
}

/// Note a file that is in the folder of the library now. `settle` puts it into
/// the change at once.
pub(crate) async fn arrive(
    state: &AppState,
    (by, ip): (By<'_>, Option<&str>),
    set: &ChangeSet,
    file: &File,
    got: Ingested<'_>,
    settle: bool,
) -> Res<()> {
    if got.row.kind != file.kind {
        let what = say::other_kind(&file.name);
        media::rollback_ingested(state, vec![got]).await;
        return Err(stopped(file, what));
    }
    let user = by.id();
    let noted = async {
        let mut tx = by.begin(state).await?;
        if let Some(new) = got.new_row() {
            gesso_db::media::insert_in(&mut tx, &new).await?;
        }
        let id = &got.row.id;
        let new = got.new_row().is_some();
        // Somebody may have decided meanwhile, or the app has sent it twice.
        let parts = change_sets::parts_in(&mut tx, &set.id).await?;
        if !is_open(&parts, file) || !store::arrived_in(&mut tx, &file.id, id, new).await? {
            return Ok(false);
        }
        if settle {
            settle_in(&mut tx, set, Some(user)).await?;
        }
        if new {
            let detail = say::brought(&set.app, &got.row.mime, got.row.bytes);
            let user = Some(user);
            audit::record(&mut *tx, "media.upload", user, Some(id), ip, Some(&detail)).await?;
        }
        tx.commit().await.map_err(DbError::from)?;
        Ok::<_, ApiError>(true)
    };
    match noted.await {
        Ok(true) => {}
        Ok(false) => {
            media::rollback_ingested(state, vec![got]).await;
            return Err(stopped(file, say::TOO_LATE.to_owned()));
        }
        Err(error) => {
            media::rollback_ingested(state, vec![got]).await;
            return Err(error.into());
        }
    }
    let is_new = got.new_row().is_some();
    let id = got.row.id.clone();
    got.settled().await;
    if is_new {
        media::look_later(state, id);
    }
    Ok(())
}

/// Take files out of the library that came with a change nobody kept and that
/// nothing shows.
pub(crate) async fn clear(state: &AppState) -> Result<(), DbError> {
    const MOST: i64 = 100;
    let mut conn = state.pool.acquire().await?;
    let left = store::leftovers(&mut conn, MOST).await?;
    drop(conn);
    if left.is_empty() {
        return Ok(());
    }
    let ids: Vec<&str> = left.iter().map(String::as_str).collect();
    let look = usage::last_look(&state.pool, &ids).await?;
    for id in &left {
        // Not with the lock of a file in hand.
        state.switch.writable().await;
        // Somebody works with the same file right now. The next round comes.
        let locks = &state.media.locks;
        let Ok(_lock) = locks.lock_timeout(id, media::HASH_LOCK_WAIT).await else {
            continue;
        };
        let mut tx = switch::turn(state).await?;
        let Some(row) = gesso_db::media::get_in(&mut tx, id).await? else {
            continue;
        };
        let used = look.find(&mut tx, id).await?;
        let used = !used.is_empty() || used.versions > 0;
        if used || store::is_suggested_in(&mut tx, id).await? {
            store::settled_in(&mut tx, id).await?;
            tx.commit().await?;
            continue;
        }
        let detail = Some(say::NOT_KEPT);
        audit::record(&mut *tx, "media.delete", None, Some(id), None, detail).await?;
        gesso_db::media::delete_in(&mut tx, id).await?;
        media::going(state, id).await;
        tx.commit().await?;
        media::remove_files(state, &row).await;
    }
    Ok(())
}
