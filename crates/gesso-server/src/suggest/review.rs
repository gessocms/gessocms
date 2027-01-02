//! The review of a change: what it would do to each page, who asked for it and
//! what leads away from the site, and the decision of a person.
//!
//! Reading it contacts nobody and writes nothing. The one thing here that
//! leaves this server is a picture that somebody asks for by its address, see
//! [`super::picture`].

use super::decide::{self, InTheWay, Kept, Theirs, Which};
use super::files;
use super::names::Names;
use super::outside::{self, Outside, What};
use super::read::fields_of;
use super::say::whole;
use super::site::{self, Stands};
use super::tell::{self, Told};
use crate::appearance::Appearance;
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::changes::ChangeStatus;
use gesso_core::content::{is_part_slug, Target, TargetKind};
use gesso_core::roles::Permission;
use gesso_core::suggest::Difference;
use gesso_db::change_files::{self, File};
use gesso_db::change_sets::{self, field_of, part, ChangeSet, Overlaps, Part, Reply, State as Is};
use gesso_db::changes::{self, Change};
use gesso_db::standing::{self, Standing};
use gesso_db::targets::{info_in, Doc};
use gesso_db::{approvals, audit, revisions, usage, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet};

/// Characters of an answer to the app.
const MAX_REPLY: usize = 1000;
/// Pages somebody decides about in one go.
const MOST: usize = 200;

/// Whoever may comment reads and answers. Every handler asks for what it
/// needs itself.
pub(crate) fn routes() -> Router<AppState> {
    Router::new()
        .route("/sites/{site}/changes/{change}", get(read))
        .route("/sites/{site}/changes/{change}/of/{subject}", get(page))
        .route(
            "/sites/{site}/changes/{change}/of/{subject}/checks",
            get(checks),
        )
        .route("/sites/{site}/changes/{change}/keep", post(keep))
        .route("/sites/{site}/changes/{change}/discard", post(discard))
        .route("/sites/{site}/changes/{change}/reopen", post(reopen))
        .route("/sites/{site}/changes/{change}/undo", post(undo))
        .route("/sites/{site}/changes/{change}/reply", post(reply))
        .route(
            "/sites/{site}/changes/{change}/picture",
            post(super::picture::load),
        )
}

/// One page, entry or file of a change, as a person reads it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Shown {
    id: String,
    /// `page`, `part` for a shared part, `template` for a layout, `item`,
    /// `media`, or `site`.
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    collection_id: Option<String>,
    title: String,
    /// `/pricing` or `posts/my-post`.
    address: String,
    status: ChangeStatus,
    /// The change made this draft.
    draft: bool,
    /// It is in the trash, so nothing can be kept.
    trashed: bool,
    /// Who changed the same place since.
    since: Option<String>,
    /// The places that somebody changed since, with all three texts.
    clashes: Vec<Difference>,
    /// Whether there is anything beside them.
    rest: bool,
    /// Whether blocks or fields change, so that there is a before and an after.
    edited: bool,
    /// Revision of the draft that this is about.
    revision: i64,
    /// Title, address, description, the trash, and whatever else a tool brings.
    parts: Vec<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    standing: Option<Standing>,
    /// What this person lacks to keep it: `design`, `publish`, `delete`,
    /// `approval` when only an owner can go ahead, or `room` when the page
    /// cannot hold it.
    #[serde(skip_serializing_if = "Option::is_none")]
    lacks: Option<&'static str>,
    /// What visitors see of it once it is kept. Nothing for a draft.
    #[serde(skip_serializing_if = "Option::is_none")]
    at_once: Option<AtOnce>,
    /// Where the menu, the look and the redirects stand that were kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    stands: Option<Stands>,
    /// The file that a change brings.
    #[serde(skip_serializing_if = "Option::is_none")]
    file: Option<FileOut>,
    /// What somebody should look at first, in words.
    problems: Vec<String>,
    /// How many blocks, fields and values change.
    changes: usize,
    /// What can be left out by itself: a block or a value of the page, and the
    /// name to leave it out by. Those with the same name go together.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    places: BTreeMap<String, String>,
    /// It was kept, and can be taken back by itself.
    undo: bool,
    /// It was taken back, and visitors read it until somebody publishes.
    still: bool,
    /// What goes online with this page and is not of this change.
    others: Vec<Beside>,
    /// The site asks for an approval before this page goes online.
    approval: bool,
}

/// Changes of a page that wait beside the suggestion.
#[derive(Debug, Serialize)]
struct Beside {
    /// Absent for an account that is gone.
    name: Option<String>,
    /// The one who looks.
    you: bool,
    edits: i64,
    /// Milliseconds of the first of them that is still there.
    at: i64,
}

/// Most of a suggestion ends in a draft. Some of it has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
enum AtOnce {
    /// Keeping it is enough for visitors to see it.
    Online,
    /// Somebody has to approve it after it is kept.
    Review,
    /// The site asks for approvals, and this cannot wait for one: an owner
    /// gives a reason.
    Reason,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FileOut {
    /// How pages of this change name it as long as it is not here.
    stands_for: String,
    /// Where it is, once it is here.
    path: Option<String>,
    url: Option<String>,
}

/// Something that leads away, and where it stands.
#[derive(Serialize)]
struct Leads {
    #[serde(flatten)]
    outside: Outside,
    /// Id of the page, entry or file.
    of: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct View {
    #[serde(flatten)]
    set: ChangeSet,
    /// The one who looks is the one who asked for it.
    yours: bool,
    /// What this answer is about. Keeping sends it back.
    seen: String,
    docs: Vec<Shown>,
    /// Every new address that leads away from the site.
    outside: Vec<Leads>,
    replies: Vec<Reply>,
    can: Can,
}

/// What this person may do now.
#[derive(Serialize)]
struct Can {
    decide: bool,
    /// Take back what this person suggested.
    withdraw: bool,
    publish: bool,
    reply: bool,
    undo: bool,
    reopen: bool,
}

/// What a change says right now. It is another one after every edit of the app
/// and every decision.
async fn seen_in(conn: &mut SqliteConnection, set: &ChangeSet) -> Result<String, DbError> {
    let all = All::of(conn, set).await?;
    let files = change_files::of_set_in(conn, &set.id).await?;
    Ok(seen_of(set, &all, &files))
}

/// The edits and parts of a change, read once for all its pages.
pub(super) struct All {
    pub edits: Vec<Change>,
    pub parts: Vec<Part>,
}

impl All {
    pub async fn of(conn: &mut SqliteConnection, set: &ChangeSet) -> Result<Self, DbError> {
        Ok(Self {
            edits: change_sets::edits_in(conn, &set.id).await?,
            parts: change_sets::parts_in(conn, &set.id).await?,
        })
    }
}

/// See [`seen_in`].
fn seen_of(set: &ChangeSet, All { edits, parts }: &All, files: &[File]) -> String {
    let mut all = Vec::with_capacity(edits.len() + parts.len() + files.len());
    for edit in edits {
        all.push(json!([edit.id, edit.status, edit.patch]));
    }
    for one in parts {
        all.push(json!([one.id, one.status, one.after, one.revision]));
    }
    // A file that the app has sent since is one that nobody has looked at. What
    // a person loads by keeping the change is what they have asked for.
    for file in files.iter().filter(|file| file.url.is_none()) {
        all.push(json!([file.id, file.media_id]));
    }
    approvals::digest(&json!([set.note, all]))
}

pub(super) async fn found(conn: &mut SqliteConnection, at: &At) -> Res<ChangeSet> {
    let set = change_sets::get_in(conn, &at.site, &at.change).await?;
    Ok(set.ok_or_else(ApiError::not_found)?)
}

fn part_out(part: &Part, now: Option<&Value>) -> Value {
    let mut out = json!({
        "kind": part.kind, "name": part.name, "before": part.before, "after": part.after,
    });
    // Only when it is news.
    if let Some(now) = now.filter(|now| **now != part.before && **now != part.after) {
        out["now"] = now.clone();
    }
    out
}

/// Before and after of one page or entry: the draft as it is, and with what is
/// still open in the change. Before is `None` for a draft that the change made.
async fn sides(
    conn: &mut SqliteConnection,
    set: &ChangeSet,
    all: &All,
    target: &Target,
) -> Result<Option<(Option<Doc>, Doc)>, DbError> {
    match Doc::get_in_site(conn, &set.site_id, target).await? {
        Some(draft) => Ok(Some(sides_of(conn, all, target, draft).await?)),
        None => Ok(None),
    }
}

/// [`sides`] for a draft that was read already.
async fn sides_of(
    conn: &mut SqliteConnection,
    all: &All,
    target: &Target,
    draft: Doc,
) -> Result<(Option<Doc>, Doc), DbError> {
    let mut after = draft.clone();
    for edit in &all.edits {
        if edit.status == ChangeStatus::Proposed && edit.target == *target {
            let (patch, _, _) = changes::look_beside_in(conn, edit, &after).await?;
            after = tell::with(conn, &after, &patch).await?.0;
        }
    }
    let mut new = false;
    for one in all.parts.iter().filter(|one| one.subject == target.id) {
        match one.kind.as_str() {
            part::DRAFT => new = one.status == ChangeStatus::Proposed,
            part::FIELD if one.status == ChangeStatus::Proposed => {
                let now = field_of(&draft, &one.name);
                if now == one.before {
                    let to = one.after.as_str().unwrap_or_default();
                    change_sets::set_field(&mut after, &one.name, to);
                }
            }
            _ => {}
        }
    }
    let before = if new { None } else { Some(draft) };
    Ok((before, after))
}

/// Before and after of what somebody decided about on one page or entry, as if
/// it had been the last thing that was written there.
async fn decided_sides(
    conn: &mut SqliteConnection,
    set: &ChangeSet,
    all: &All,
    target: &Target,
    status: ChangeStatus,
) -> Result<Option<(Option<Doc>, Doc)>, DbError> {
    let Some(mut before) = Doc::get_in_site(conn, &set.site_id, target).await? else {
        return Ok(None);
    };
    let mine = |edit: &&Change| edit.status == status && edit.target == *target;
    let edits: Vec<&Change> = all.edits.iter().filter(mine).collect();
    for edit in edits.iter().rev() {
        tell::anyway(&mut before, &edit.inverse);
    }
    let mut after = before.clone();
    for edit in &edits {
        tell::anyway(&mut after, &edit.patch);
    }
    Ok(Some((Some(before), after)))
}

fn nothing() -> BTreeSet<Outside> {
    BTreeSet::new()
}

/// What is the same for everything in a change.
struct Around<'a> {
    user: &'a AuthUser,
    /// Address of the site.
    own: Option<&'a str>,
    /// The site asks for an approval before something changes for visitors.
    review: bool,
    look: Appearance,
    files: Vec<File>,
}

/// What this person lacks to keep one part, and what visitors see of it.
async fn effect_in(
    conn: &mut SqliteConnection,
    one: &Part,
    around: &Around<'_>,
) -> Result<(Option<&'static str>, Option<AtOnce>), DbError> {
    let user = around.user;
    // What needs an approval, and cannot wait for one.
    let at_once = |review: bool| match review {
        false => (None, Some(AtOnce::Online)),
        true if user.can(Permission::BypassApproval) => (None, Some(AtOnce::Reason)),
        true => (Some("approval"), Some(AtOnce::Reason)),
    };
    Ok(match one.kind.as_str() {
        part::MENU | part::DESIGN | part::REDIRECT => {
            let effect = match (around.review, one.kind.as_str()) {
                (false, _) => AtOnce::Online,
                (true, part::REDIRECT) => AtOnce::Reason,
                (true, _) => AtOnce::Review,
            };
            (site::lacks(user, around.review, one), Some(effect))
        }
        part::TRASH => {
            let info = match one.target() {
                Some(target) => info_in(conn, &target).await?.map(|info| (target, info)),
                None => None,
            };
            let seen = info.filter(|(_, info)| info.published && !info.deleted);
            if !user.can(Permission::Delete) {
                (Some("delete"), None)
            } else if let Some((target, _)) = seen {
                at_once(approvals::guards_live(conn, &target).await?)
            } else {
                (None, None)
            }
        }
        part::ALT => {
            let used = usage::shown(conn, &one.subject).await?;
            match used.live_sites().is_empty() {
                true => (None, None),
                false if !user.can(Permission::Publish) => (Some("publish"), None),
                false => at_once(around.review),
            }
        }
        _ => (None, None),
    })
}

/// Everything about one page or entry that is not decided.
async fn open_doc(
    conn: &mut SqliteConnection,
    set: &ChangeSet,
    told: &Told,
    all: &All,
    around: &Around<'_>,
) -> Result<(Shown, Vec<Outside>), DbError> {
    let (own, parts) = (around.own, &all.parts);
    let mut shown = Shown {
        id: told.subject.clone(),
        kind: match &told.target {
            Some(target) => target.kind.as_str().to_owned(),
            None => parts
                .iter()
                .find(|one| one.subject == told.subject)
                .map_or_else(|| "site".to_owned(), |one| one.subject_kind.clone()),
        },
        collection_id: None,
        title: told.title.clone(),
        address: told.address.clone(),
        status: told.status,
        draft: told.draft,
        trashed: told.trashed,
        since: told.since.clone(),
        clashes: Vec::new(),
        rest: told.draft,
        edited: false,
        revision: 0,
        parts: Vec::new(),
        standing: None,
        lacks: None,
        at_once: None,
        stands: None,
        file: None,
        problems: told.problems.clone(),
        changes: 0,
        places: BTreeMap::new(),
        undo: false,
        still: told.still,
        others: Vec::new(),
        approval: false,
    };
    let is_open = told.status == ChangeStatus::Proposed;
    if !told.fits {
        shown.lacks = Some("room");
    }
    let mine = |one: &&Part| one.subject == told.subject && one.status == told.status;
    let mut leads: BTreeSet<Outside> = nothing();
    let mut now: Option<Doc> = None;
    shown.changes = parts.iter().filter(mine).count();
    let edits = all.edits.iter();
    let edits = edits.filter(|edit| edit.target.id == told.subject && edit.status == told.status);
    let edits: Vec<Change> = edits.cloned().collect();
    shown.changes += edits.iter().map(change_sets::places).sum::<usize>();
    let mut named: Vec<Part> = parts.iter().filter(mine).cloned().collect();
    shown.undo =
        !told.trashed && around.user.can(Permission::Edit) && decide::can_undo(&edits, &named);
    if is_open {
        named.retain(|one| !matches!(one.kind.as_str(), part::DRAFT | part::FILE));
        let names = named.iter().map(decide::place_of);
        shown.places.extend(names.map(|name| (name.clone(), name)));
    }
    if let Some(target) = &told.target {
        if let Some(info) = info_in(conn, target).await? {
            shown.revision = info.revision;
            if is_part_slug(&info.slug) {
                shown.kind = "part".into();
            } else if target.kind == TargetKind::Page && info.collection_id.is_some() {
                shown.kind = "template".into();
            }
            shown.collection_id = info.collection_id;
        }
        shown.standing = standing::of(conn, target).await?;
        shown.approval = around.review;
        for other in change_sets::others_in(conn, &set.id, target).await? {
            shown.others.push(Beside {
                name: match other.agent.as_str() {
                    "" => crate::notify::name_of(conn, &other.user_id).await?,
                    agent => Some(agent.to_owned()),
                },
                you: other.agent.is_empty() && other.user_id == around.user.0.user_id,
                edits: other.edits.max(1),
                at: other.at,
            });
        }
        if is_open && !told.trashed {
            let draft = Doc::get_in_site(conn, &set.site_id, target).await?;
            let node = draft.as_ref().map(Doc::node);
            for edit in &edits {
                shown.edited = true;
                let (patch, _, clash) = match &draft {
                    Some(draft) => changes::look_on_in(conn, edit, draft).await?,
                    None => return Err(DbError::NotFound),
                };
                if told.fits && !change_sets::may_keep_in(conn, edit, around.user.design()).await? {
                    shown.lacks = Some("design");
                }
                shown.rest |= !patch.is_empty();
                let clash = clash.unwrap_or_default();
                shown.clashes.extend(clash.differences);
                if let Some(node) = &node {
                    shown.places.extend(changes::groups(edit, node));
                }
            }
            if let Some(draft) = draft {
                let (before, after) = sides_of(conn, all, target, draft).await?;
                let old = before.as_ref().map(Doc::node);
                let old = old.map_or_else(nothing, |node| outside::of_node(&node, own));
                leads.extend(outside::new(&old, outside::of_node(&after.node(), own)));
                now = before;
            }
        }
    }
    // What was decided stays readable.
    shown.edited |= !is_open && !edits.is_empty();
    for one in parts.iter().filter(mine) {
        if is_open {
            let (lacks, at_once) = effect_in(conn, one, around).await?;
            shown.lacks = shown.lacks.or(lacks);
            shown.at_once = shown.at_once.max(at_once);
        }
        match one.kind.as_str() {
            part::DRAFT => shown.edited = is_open && !told.trashed,
            part::FIELD => {
                let is = now.as_ref().map(|doc| field_of(doc, &one.name));
                shown.rest |= is.as_ref().is_none_or(|is| *is == one.before);
                shown.parts.push(part_out(one, is.as_ref()));
            }
            part::ALT => {
                let file = gesso_db::media::get_in(conn, &one.subject).await?;
                let is = file.map(|file| Value::from(file.alt));
                shown.rest |= is.as_ref() == Some(&one.before);
                shown.parts.push(part_out(one, is.as_ref()));
            }
            kind => {
                shown.rest = true;
                let now = site::now(&around.look, one);
                let mut out = part_out(one, now.as_ref().filter(|_| is_open));
                if let Some(title) = site::title_of(&around.look, one) {
                    out["title"] = title.into();
                }
                shown.parts.push(out);
                if kind == part::FILE {
                    let file = around.files.iter().find(|file| file.id == one.subject);
                    if let Some(file) = file {
                        shown.file = Some(file_out(conn, file).await?);
                    }
                }
                if is_open && kind != part::TRASH {
                    leads.extend(of_part(one, own));
                }
            }
        }
    }
    Ok((shown, leads.into_iter().collect()))
}

async fn file_out(conn: &mut SqliteConnection, file: &File) -> Result<FileOut, DbError> {
    let here = match &file.media_id {
        Some(media) => gesso_db::media::get_in(conn, media).await?,
        None => None,
    };
    Ok(FileOut {
        stands_for: change_files::path(&file.id),
        path: here.map(|row| format!("/media/{}.{}", row.id, row.ext)),
        url: file.url.clone(),
    })
}

/// What a value that is no page leads to. A redirect always counts: it sends
/// visitors somewhere else than they asked for.
fn of_part(one: &Part, own: Option<&str>) -> Vec<Outside> {
    if one.kind.contains(REDIRECT) || one.name.contains(REDIRECT) {
        let list = |value: &Value| -> BTreeSet<Outside> {
            let one = std::slice::from_ref(value);
            let all = value.as_array().map_or(one, Vec::as_slice).iter();
            let lines = all.filter_map(|one| {
                let of = |key: &str| one.get(key).and_then(Value::as_str);
                let url = format!("{} \u{2192} {}", of("from")?, of("to")?);
                let what = What::Redirect;
                Some(Outside { what, url })
            });
            lines.collect()
        };
        return outside::new(&list(&one.before), list(&one.after));
    }
    // A file that comes with a change is a picture somewhere else.
    let what = match one.subject_kind.as_str() {
        "media" => What::Picture,
        _ => What::Link,
    };
    let before = outside::of_value(&one.before, what, own);
    outside::new(&before, outside::of_value(&one.after, what, own))
}
const REDIRECT: &str = "redirect";

async fn view(
    conn: &mut SqliteConnection,
    state: &AppState,
    user: &AuthUser,
    set: ChangeSet,
) -> Res<View> {
    let all = All::of(conn, &set).await?;
    let files = change_files::of_set_in(conn, &set.id).await?;
    let seen = seen_of(&set, &all, &files);
    let own = crate::publish::address_of_site(state, conn, &set.site_id).await?;
    let mut names = Names::load(conn, &set.site_id).await?;
    let told = tell::told_of(conn, &mut names, &set, (&all.edits, &all.parts)).await?;
    let around = Around {
        user,
        own: own.as_deref(),
        review: approvals::required(conn, &set.site_id).await?,
        look: crate::appearance::load_in(conn, &set.site_id).await?,
        files,
    };
    let stands = site::stands_in(conn, &set, &all.parts).await?;
    let mut docs = Vec::with_capacity(told.len());
    let mut leads = Vec::new();
    for one in &told {
        let (mut shown, more) = open_doc(conn, &set, one, &all, &around).await?;
        if shown.kind == "site" && shown.status == ChangeStatus::Kept {
            shown.stands = stands;
        }
        let of = |outside| Leads {
            outside,
            of: shown.id.clone(),
        };
        leads.extend(more.into_iter().map(of));
        docs.push(shown);
    }
    let open = set.state == Is::Open;
    let edits = user.can(Permission::Edit);
    Ok(View {
        yours: set.user_id.as_ref() == Some(&user.0.user_id),
        seen,
        docs,
        outside: leads,
        replies: change_sets::replies_in(conn, &set.id).await?,
        can: Can {
            decide: open && edits,
            withdraw: open && mine(user, &set),
            publish: edits && user.can(Permission::Publish),
            reply: open && user.can(Permission::Comment),
            undo: edits && decide::can_undo(&all.edits, &all.parts),
            reopen: edits && decide::can_reopen(&set, &all.edits, &all.parts),
        },
        set,
    })
}

#[derive(Deserialize)]
pub(super) struct At {
    pub site: String,
    pub change: String,
}

/// Every picture that a page of this change takes from another site, new or
/// not, or that comes with the change itself.
pub(super) async fn pictures_in(
    conn: &mut SqliteConnection,
    set: &ChangeSet,
) -> Result<BTreeSet<String>, DbError> {
    let mut out = nothing();
    let mut targets = BTreeMap::new();
    let all = All::of(conn, set).await?;
    for edit in &all.edits {
        targets.insert(edit.target.id.clone(), edit.target.clone());
    }
    for one in &all.parts {
        out.extend(of_part(one, None));
        if let Some(target) = one.target() {
            targets.insert(target.id.clone(), target);
        }
    }
    for target in targets.values() {
        if let Some((before, after)) = sides(conn, set, &all, target).await? {
            for doc in before.iter().chain([&after]) {
                out.extend(outside::of_node(&doc.node(), None));
            }
        }
    }
    out.retain(|one| one.what == What::Picture);
    Ok(out.into_iter().map(|one| one.url).collect())
}

async fn read(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(at): Path<At>,
) -> Res<Json<View>> {
    user.require(Permission::Comment)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let set = found(&mut conn, &at).await?;
    Ok(Json(view(&mut conn, &state, &user, set).await?))
}

#[derive(Deserialize)]
struct Of {
    site: String,
    change: String,
    subject: String,
}

/// `?status=kept` or `undone` for what somebody has decided about.
#[derive(Deserialize)]
struct Side {
    #[serde(default)]
    status: Option<ChangeStatus>,
}

/// Both sides of one page, for drawing them. Pages come one at a time, so a
/// change of twenty pages is never in memory as a whole.
/// The page or entry of this address. Only what is in the change can be read
/// by way of it.
fn target_in(all: &All, subject: &str) -> Res<Target> {
    let edit = all.edits.iter().find(|edit| edit.target.id == subject);
    if let Some(edit) = edit {
        return Ok(edit.target.clone());
    }
    let mut parts = all.parts.iter().filter(|one| one.subject == subject);
    let target = parts.find_map(Part::target);
    Ok(target.ok_or_else(ApiError::not_found)?)
}

/// What publishing would ask about once somebody has kept this page: the same
/// checks as after it, so that nobody is promised what does not happen.
async fn checks(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    _turn: crate::http::Turn,
    Path(of): Path<Of>,
) -> Res<Json<Value>> {
    user.require(Permission::Edit)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let at = At {
        site: of.site,
        change: of.change,
    };
    let set = found(&mut conn, &at).await?;
    let all = All::of(&mut conn, &set).await?;
    let target = target_in(&all, &of.subject)?;
    let sides = sides(&mut conn, &set, &all, &target).await?;
    let (_, after) = sides.ok_or_else(ApiError::not_found)?;
    drop(conn);
    let checks = crate::publish::checks_if(&state, &user, &target, after);
    Ok(Json(checks.await?))
}

async fn page(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(of): Path<Of>,
    Query(side): Query<Side>,
) -> Res<Json<Value>> {
    user.require(Permission::Comment)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let at = At {
        site: of.site,
        change: of.change,
    };
    let set = found(&mut conn, &at).await?;
    let all = All::of(&mut conn, &set).await?;
    let target = target_in(&all, &of.subject)?;
    let sides = match side
        .status
        .filter(|status| *status != ChangeStatus::Proposed)
    {
        Some(status) => decided_sides(&mut conn, &set, &all, &target, status).await?,
        None => sides(&mut conn, &set, &all, &target).await?,
    };
    let (before, after) = sides.ok_or_else(ApiError::not_found)?;
    let mut names = Names::load(&mut conn, &set.site_id).await?;
    for doc in before.iter().chain([&after]) {
        super::read::learn(&mut conn, &mut names, doc, &doc.node()).await?;
    }
    let fields = json!(fields_of(&names, &after));
    let items = before.iter().chain([&after]);
    let items: Vec<_> = items
        .filter_map(|doc| match doc {
            Doc::Item { item, .. } => Some(&**item),
            Doc::Page(_) => None,
        })
        .collect();
    let (refs, media) =
        crate::content::named_by(&mut conn, &set.site_id, &items, &user.0.reach()).await?;
    let revision = revisions::current_in(&mut conn, &target).await?;
    let side = |doc: &Doc| match doc {
        Doc::Page(page) => json!(crate::import::to_editor(page)),
        Doc::Item { item, .. } => json!(item),
    };
    Ok(Json(json!({
        "before": before.as_ref().map(side),
        "after": side(&after),
        "fields": fields,
        "looks": names.looks(),
        "refs": refs,
        "media": media,
        "revision": revision,
    })))
}

/// What to do with a place that somebody changed since.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Clashing {
    /// Theirs stays.
    Leave,
    /// The suggestion takes its place, if nobody wrote after this revision.
    Replace(i64),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Keeping {
    seen: String,
    /// Ids of pages, entries and files. Without it, all of them.
    only: Option<Vec<String>>,
    #[serde(default)]
    clashes: BTreeMap<String, Clashing>,
}

fn check_ids(only: Option<&Vec<String>>) -> Res<()> {
    match only {
        Some(ids) if ids.is_empty() || ids.len() > MOST => {
            Err(Fail::field("only", "Choose at least one page."))
        }
        _ => Ok(()),
    }
}

impl WireBody for Keeping {
    const MAX_BYTES: usize = 64 * 1024;
    fn validate(&self) -> Res<()> {
        check_ids(self.only.as_ref())
    }
}

fn which(only: Option<&Vec<String>>) -> Which<'_> {
    only.map_or(Which::All, |ids| Which::Only(ids))
}

/// 409 for a change that is no longer what somebody looked at. `error` is
/// `decided`, `moved` or `look_first`.
fn stale(error: &str, message: String, of: &[&Theirs]) -> Fail {
    let of: Vec<&str> = of.iter().map(|one| one.target.id.as_str()).collect();
    let body = json!({ "error": error, "message": message, "of": of });
    Fail::Body(StatusCode::CONFLICT, Box::new(body))
}

fn still_open(set: &ChangeSet) -> Res<()> {
    match set.state {
        Is::Open => Ok(()),
        state => Err(stale("decided", whole::over(state).to_owned(), &[])),
    }
}

fn by(theirs: &Theirs) -> &str {
    let by = theirs.clash.as_ref().and_then(|clash| clash.by.as_deref());
    by.unwrap_or(whole::SOMEBODY)
}

/// The change, when it is still what somebody looked at.
async fn as_seen(conn: &mut SqliteConnection, at: &At, seen: &str) -> Res<ChangeSet> {
    let set = found(conn, at).await?;
    still_open(&set)?;
    if seen_in(conn, &set).await? != seen {
        return Err(stale("moved", whole::added_to(&set.app), &[]));
    }
    Ok(set)
}

async fn keep(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(at): Path<At>,
    Wire(body): Wire<Keeping>,
) -> Res<Json<View>> {
    user.require(Permission::Edit)?;
    let ip = ip.to_string();
    let who = (&user, Some(ip.as_str()));
    let which = which(body.only.as_ref());
    let set = {
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        as_seen(&mut conn, &at, &body.seen).await?
    };
    // Nothing is locked while other sites are asked for their files.
    files::load(&state, who, &set, which).await?;
    let mut tx = user.begin(&state.pool).await?;
    state.switch.still_open()?;
    let set = as_seen(&mut tx, &at, &body.seen).await?;
    let say = |say: &Clashing| match *say {
        Clashing::Leave => Overlaps::Leave,
        Clashing::Replace(revision) => Overlaps::Replace(revision),
    };
    let clashes = body.clashes.iter().map(|(id, one)| (id.clone(), say(one)));
    let clashes: BTreeMap<String, Overlaps> = clashes.collect();
    let kept = decide::keep(&mut tx, &state, who, &bypass, &set, which, &clashes);
    let after = match kept.await? {
        (Kept::Done(_), after) => after,
        (Kept::Trashed(title), _) => {
            return Err(stale("moved", whole::in_trash(&title), &[]));
        }
        (Kept::Ask(theirs), _) => {
            let first = theirs.first().map_or(whole::SOMEBODY, by);
            let all: Vec<&Theirs> = theirs.iter().collect();
            return Err(stale("look_first", whole::same_place(first), &all));
        }
    };
    tx.commit().await.map_err(DbError::from)?;
    after.run(&state).await;
    answer(&state, &user, &at).await
}

/// The review as it is after a decision.
async fn answer(state: &AppState, user: &AuthUser, at: &At) -> Res<Json<View>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let set = found(&mut conn, at).await?;
    Ok(Json(view(&mut conn, state, user, set).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Discarding {
    seen: String,
    only: Option<Vec<String>>,
    /// Of the one page in `only`, what to leave out: names of [`Shown::places`].
    places: Option<Vec<String>>,
}

impl WireBody for Discarding {
    const MAX_BYTES: usize = 64 * 1024;
    fn validate(&self) -> Res<()> {
        let one = self.only.as_ref().is_some_and(|ids| ids.len() == 1);
        let some = |all: &Vec<String>| one && !all.is_empty() && all.len() <= MOST;
        if !self.places.as_ref().is_none_or(some) {
            return Err(Fail::field(
                "places",
                "Choose at least one change of one page.",
            ));
        }
        check_ids(self.only.as_ref())
    }
}

/// Whether this person typed it: they may take it back, whatever their role.
fn mine(user: &AuthUser, set: &ChangeSet) -> bool {
    set.by_person && set.user_id.as_ref() == Some(&user.0.user_id) && user.can(Permission::Comment)
}

async fn discard(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(at): Path<At>,
    Wire(body): Wire<Discarding>,
) -> Res<Json<View>> {
    user.require(Permission::Comment)?;
    let mut tx = user.begin(&state.pool).await?;
    let set = as_seen(&mut tx, &at, &body.seen).await?;
    if !mine(&user, &set) {
        user.require(Permission::Edit)?;
    }
    let ip = ip.to_string();
    let me = Some(user.0.user_id.as_str());
    match (&body.places, body.only.as_deref()) {
        (Some(places), Some([of])) => {
            let who = (user.0.user_id.as_str(), Some(ip.as_str()));
            if !decide::leave_out(&mut tx, who, &set, of, places).await? {
                return Err(stale("moved", whole::added_to(&set.app), &[]));
            }
        }
        _ => {
            let which = which(body.only.as_ref());
            decide::take_back(&mut tx, &state, (me, Some(&ip)), &set, which).await?;
        }
    }
    let detail = whole::by(&set.app);
    let id = Some(set.id.as_str());
    audit::record(&mut *tx, "change.discard", me, id, Some(&ip), Some(&detail)).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    answer(&state, &user, &at).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Chosen {
    only: Option<Vec<String>>,
}

impl WireBody for Chosen {
    const MAX_BYTES: usize = 64 * 1024;
    fn validate(&self) -> Res<()> {
        check_ids(self.only.as_ref())
    }
}

/// Bring back what somebody discarded, or kept and took back.
async fn reopen(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(at): Path<At>,
    Wire(body): Wire<Chosen>,
) -> Res<Json<View>> {
    user.require(Permission::Edit)?;
    let mut tx = user.begin(&state.pool).await?;
    let set = found(&mut tx, &at).await?;
    let ip = ip.to_string();
    let which = which(body.only.as_ref());
    let back = decide::bring_back(&mut tx, (&user, Some(&ip)), &set, which).await?;
    if let Err(title) = back {
        return Err(stale("look_first", whole::not_again(&title), &[]));
    }
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    answer(&state, &user, &at).await
}

async fn undo(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(at): Path<At>,
    Wire(body): Wire<Chosen>,
) -> Res<Json<View>> {
    user.require(Permission::Edit)?;
    let mut tx = user.begin(&state.pool).await?;
    let set = found(&mut tx, &at).await?;
    let ip = ip.to_string();
    let (who, which) = ((&user, Some(ip.as_str())), which(body.only.as_ref()));
    let after = match decide::undo(&mut tx, &state, who, &bypass, &set, which).await? {
        Ok(after) => after,
        Err(InTheWay::Trashed(title)) => {
            return Err(stale("moved", whole::trashed(&title), &[]));
        }
        Err(InTheWay::Site(why)) => return Err(stale("look_first", why, &[])),
        Err(InTheWay::Doc(theirs)) => {
            let info = info_in(&mut tx, &theirs.target).await?;
            let title = info.map(|info| info.title).unwrap_or_default();
            let said = whole::not_back(&title, by(&theirs));
            return Err(stale("look_first", said, &[&theirs]));
        }
    };
    tx.commit().await.map_err(DbError::from)?;
    after.run(&state).await;
    answer(&state, &user, &at).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    text: String,
}

impl WireBody for Answer {
    const MAX_BYTES: usize = 16 * 1024;
    fn validate(&self) -> Res<()> {
        let text = self.text.trim();
        if text.is_empty() || text.contains('\0') {
            return Err(Fail::field("text", "Write what should be different."));
        }
        if text.chars().count() > MAX_REPLY {
            return Err(Fail::field("text", "Use at most 1000 characters."));
        }
        Ok(())
    }
}

/// Answer the app. It reads the answer with the change and can say something
/// else in it.
async fn reply(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(at): Path<At>,
    Wire(body): Wire<Answer>,
) -> Res<Response> {
    user.require(Permission::Comment)?;
    let mut tx = user.begin(&state.pool).await?;
    let set = found(&mut tx, &at).await?;
    still_open(&set)?;
    let me = &user.0.user_id;
    if !change_sets::reply_in(&mut tx, &set.id, me, body.text.trim()).await? {
        return Err(ApiError::conflict("There are 50 answers already.").into());
    }
    tx.commit().await.map_err(DbError::from)?;
    let view = answer(&state, &user, &at).await?;
    Ok((StatusCode::CREATED, view).into_response())
}
