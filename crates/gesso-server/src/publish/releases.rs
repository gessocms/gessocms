//! Releases: several drafts and changes that go online together. One review,
//! one plan, one publish and one way back for all of them.
//!
//! Whoever may take part can look at one, so the routes sit outside the editor
//! guard, and every handler asks for what it needs. All rules are those of a
//! single draft: this only does the same for each of them, in one transaction.

mod changes;
mod go;
mod review;
#[cfg(test)]
mod tests;

pub(super) use go::{fire_due, plan_moved};
pub(crate) use go::{publish_as, show_earlier_in, Seen};

use super::draft::{others_in, Others};
use super::seen;
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::content::{validate_id, TargetKind};
use gesso_core::roles::Permission;
use gesso_db::approvals::Reviewer;
use gesso_db::releases::{self, Entry, New, Release, MAX_ENTRIES, MAX_OPEN};
use gesso_db::standing::{self, Standing};
use gesso_db::{approvals, audit, targets, translations, users, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqliteConnection;

const MAX_NAME: usize = 100;
const MAX_NOTE: usize = 2000;
/// Drafts that somebody can choose from at once.
const OFFERED: i64 = 50;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/sites/{site}/releases", get(list).post(create))
        .route("/releases/{id}", get(read).patch(rename).delete(remove))
        .route("/releases/{id}/drafts", get(drafts))
        .route("/releases/{id}/entries", post(add))
        .route(
            "/releases/{id}/entries/{entry}",
            axum::routing::delete(take_out),
        )
        .route("/releases/{id}/review", post(review::change))
        .route("/releases/{id}/check", post(go::check))
        .route("/releases/{id}/publish", post(go::publish))
        .route("/releases/{id}/schedule", post(go::plan).delete(go::unplan))
        .route("/releases/{id}/put-back", post(go::put_back))
}

/// The person who asks, if they may take part in what is not online yet.
fn reader(user: Option<Extension<AuthUser>>) -> Result<AuthUser, ApiError> {
    let Extension(user) = user.ok_or_else(ApiError::unauthorized)?;
    user.require(Permission::Comment)?;
    Ok(user)
}

fn editor(user: Option<Extension<AuthUser>>) -> Result<AuthUser, ApiError> {
    let user = reader(user)?;
    user.require(Permission::Edit)?;
    Ok(user)
}

async fn release_of(conn: &mut SqliteConnection, id: &str) -> Res<Release> {
    validate_id(id).map_err(|_| ApiError::not_found())?;
    let found = releases::get_in(conn, id).await?;
    Ok(found.ok_or_else(ApiError::not_found)?)
}

/// A release whose content can still change.
async fn open_one(conn: &mut SqliteConnection, id: &str) -> Res<Release> {
    let release = release_of(conn, id).await?;
    if release.is_open() {
        return Ok(release);
    }
    Err(ApiError::conflict(match release.state.as_str() {
        "planned" => {
            "This release is planned. Take it off the schedule before you change what is in it."
        }
        _ => "This release is online already.",
    })
    .into())
}

/// Put it into the audit log.
async fn note(
    conn: &mut SqliteConnection,
    action: &str,
    (me, ip): (&str, &str),
    release: &Release,
    detail: &str,
) -> Result<(), DbError> {
    let detail = match detail {
        "" => release.name.clone(),
        detail => format!("{}: {detail}", release.name),
    };
    let ip = Some(ip).filter(|ip| !ip.is_empty());
    audit::record(conn, action, Some(me), Some(&release.id), ip, Some(&detail)).await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    #[serde(flatten)]
    release: Release,
    entries: i64,
    by: Option<String>,
}

async fn list(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    let user = reader(user)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    gesso_db::sites::get_in(&mut conn, &site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut out = Vec::new();
    for (release, entries) in releases::list_in(&mut conn, &site).await? {
        let by = name_of(&mut conn, release.created_by.as_deref()).await?;
        out.push(Listed {
            release,
            entries,
            by,
        });
    }
    Ok(Json(
        json!({ "releases": out, "canEdit": user.can(Permission::Edit) }),
    ))
}

async fn name_of(conn: &mut SqliteConnection, id: Option<&str>) -> Result<Option<String>, DbError> {
    match id {
        Some(id) => users::shown_name_in(conn, id).await,
        None => Ok(None),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    name: String,
    #[serde(default)]
    note: String,
    /// Put in what is in this other release: one that was put back, for
    /// example.
    #[serde(default)]
    from: Option<String>,
}

impl WireBody for Named {
    const MAX_BYTES: usize = 16 * 1024;

    fn validate(&self) -> Res<()> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(Fail::field("name", "Give the release a name."));
        }
        if name.chars().count() > MAX_NAME {
            return Err(Fail::field("name", "Use at most 100 characters."));
        }
        if self.note.chars().count() > MAX_NOTE {
            return Err(Fail::field("note", "Use at most 2000 characters."));
        }
        Ok(())
    }
}

async fn create(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(input): Wire<Named>,
) -> Res<(StatusCode, Json<View>)> {
    let user = editor(user)?;
    let me = user.0.user_id.as_str();
    let mut tx = user.begin(&state.pool).await?;
    gesso_db::sites::get_in(&mut tx, &site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if releases::open_count(&mut *tx, &site).await? >= MAX_OPEN {
        let message = "A site can have 50 releases that are not online yet. Publish or delete one.";
        return Err(ApiError::conflict(message).into());
    }
    let named = (input.name.trim(), input.note.trim());
    let id = releases::create_in(&mut tx, &site, named, me).await?;
    if let Some(from) = &input.from {
        let old = release_of(&mut tx, from).await?;
        if old.site_id != site {
            return Err(ApiError::not_found().into());
        }
        copy(&mut tx, &user, &old, &id).await?;
    }
    let release = release_of(&mut tx, &id).await?;
    note(
        &mut tx,
        "release.create",
        (me, &ip.to_string()),
        &release,
        "",
    )
    .await?;
    let view = view(&mut tx, &user, release).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok((StatusCode::CREATED, Json(view)))
}

/// What is in `old` and in no other open release.
async fn copy(conn: &mut SqliteConnection, user: &AuthUser, old: &Release, id: &str) -> Res<()> {
    for entry in releases::entries_in(conn, &old.id).await? {
        let title = match entry.draft() {
            Some(target) => {
                if releases::holding_in(conn, &target).await?.is_some() {
                    continue;
                }
                match targets::info_in(conn, &target).await? {
                    Some(info) if !info.deleted => info.title,
                    _ => continue,
                }
            }
            None if user.can(changes::permission(&entry)) => entry.title.clone(),
            None => continue,
        };
        let payload = entry.payload.as_deref().map(serde_json::from_str);
        let payload: Option<Value> = payload.transpose().map_err(DbError::from)?;
        let new = New {
            kind: &entry.kind,
            target_id: &entry.target_id,
            title: &title,
            payload: payload.as_ref(),
            base: entry.base.as_deref(),
            by: &user.0.user_id,
        };
        releases::add_in(conn, id, new).await?;
    }
    Ok(())
}

async fn rename(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(input): Wire<Named>,
) -> Res<Json<View>> {
    let user = editor(user)?;
    let mut tx = user.begin(&state.pool).await?;
    let old = release_of(&mut tx, &id).await?;
    releases::rename_in(&mut tx, &id, (input.name.trim(), input.note.trim())).await?;
    let release = release_of(&mut tx, &id).await?;
    if old.name != release.name {
        let who = (user.0.user_id.as_str(), &*ip.to_string());
        note(&mut tx, "release.rename", who, &old, &release.name).await?;
    }
    let view = view(&mut tx, &user, release).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(view))
}

/// Delete the release. The drafts in it stay.
async fn remove(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    let user = editor(user)?;
    let mut tx = user.begin(&state.pool).await?;
    let release = release_of(&mut tx, &id).await?;
    if release.state == "planned" {
        return Err(
            ApiError::conflict("Take the plan of this release back before you delete it.").into(),
        );
    }
    // What was in it is needed for the way back, so it takes the right to
    // publish to give that up.
    if release.state == "published" {
        user.require(Permission::Publish)?;
    }
    releases::delete_in(&mut tx, &id).await?;
    let who = (user.0.user_id.as_str(), &*ip.to_string());
    note(&mut tx, "release.delete", who, &release, "").await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Search {
    #[serde(default)]
    q: String,
}

/// Drafts that could go along.
async fn drafts(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Path(id): Path<String>,
    Query(search): Query<Search>,
) -> Res<Json<Value>> {
    editor(user)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let release = release_of(&mut conn, &id).await?;
    let q: String = search.q.trim().chars().take(100).collect();
    let found = releases::candidates_in(&mut conn, &release.site_id, &q, OFFERED + 1).await?;
    let more = found.len() > OFFERED as usize;
    let found = &found[..found.len().min(OFFERED as usize)];
    Ok(Json(json!({ "drafts": found, "more": more })))
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Add {
    /// Ids of pages and items.
    Drafts(Vec<String>),
    /// The same for rows that somebody ticked in a list: what cannot go in
    /// stays out, and the answer says why.
    Ticked(Vec<String>),
    Change(changes::Change),
}

impl WireBody for Add {
    const MAX_BYTES: usize = 512 * 1024;

    fn validate(&self) -> Res<()> {
        match self {
            Self::Drafts(ids) | Self::Ticked(ids) if ids.is_empty() || ids.len() > MAX_ENTRIES => {
                Err(Fail::field("drafts", "Choose between 1 and 100 drafts."))
            }
            _ => Ok(()),
        }
    }
}

async fn add(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(mut input): Wire<Add>,
) -> Res<Json<Added>> {
    let user = editor(user)?;
    if let Add::Change(change) = &mut input {
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        let release = release_of(&mut conn, &id).await?;
        drop(conn);
        changes::prepare(&state, &user, &release.site_id, change).await?;
    }
    let mut tx = user.begin(&state.pool).await?;
    let release = open_one(&mut tx, &id).await?;
    let held = releases::entries_in(&mut tx, &id).await?;
    let mut left = Vec::new();
    match input {
        Add::Drafts(ids) => {
            for draft in &ids {
                if let Some(why) = put_in(&mut tx, &user, &release, &held, draft).await? {
                    return Err(Fail::field("drafts", why));
                }
            }
        }
        Add::Ticked(ids) => {
            for draft in &ids {
                left.extend(put_in(&mut tx, &user, &release, &held, draft).await?);
            }
        }
        Add::Change(change) => {
            let place = (release.site_id.as_str(), id.as_str());
            changes::add_in(&mut tx, &user, place, &held, change).await?;
        }
    }
    let now = releases::entries_in(&mut tx, &id).await?;
    if now.len() > MAX_ENTRIES {
        return Err(
            ApiError::unprocessable("A release holds at most 100 drafts and changes.").into(),
        );
    }
    let new: Vec<&str> = (now.iter())
        .filter(|entry| !held.iter().any(|old| old.id == entry.id))
        .map(|entry| entry.title.as_str())
        .collect();
    if !new.is_empty() {
        let who = (user.0.user_id.as_str(), &*ip.to_string());
        note(&mut tx, "release.add", who, &release, &shortened(&new)).await?;
    }
    let release = release_of(&mut tx, &id).await?;
    let view = view(&mut tx, &user, release).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(Added { view, left }))
}

#[derive(Serialize)]
struct Added {
    #[serde(flatten)]
    view: View,
    /// Why some of those that were ticked are not in it, a sentence for each.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    left: Vec<String>,
}

/// The first names of a long list, for the audit log.
fn shortened(names: &[&str]) -> String {
    let first = names.iter().take(5).copied().collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(5) {
        0 => first,
        more => format!("{first} and {more} more"),
    }
}

/// Put one draft in, unless it is there. Says why it cannot.
async fn put_in(
    conn: &mut SqliteConnection,
    user: &AuthUser,
    release: &Release,
    held: &[Entry],
    id: &str,
) -> Res<Option<String>> {
    let gone = || Ok(Some("One of these drafts is gone.".to_owned()));
    let Some(target) = targets::find_in(conn, id).await? else {
        return gone();
    };
    let Some(info) = targets::info_in(conn, &target).await? else {
        return gone();
    };
    if info.site_id != release.site_id || info.deleted {
        return gone();
    }
    if held
        .iter()
        .any(|entry| entry.draft().as_ref() == Some(&target))
    {
        return Ok(None);
    }
    let title = &info.title;
    if let Some((_, name)) = releases::holding_in(conn, &target).await? {
        return Ok(Some(format!(
            "“{title}” is in the release “{name}” already."
        )));
    }
    let leaves = |entry: &Entry| entry.kind == changes::UNPUBLISH && entry.target_id == target.id;
    if held.iter().any(leaves) {
        return Ok(Some(format!(
            "The release takes “{title}” off the site. Take that out first."
        )));
    }
    if standing::settled_in(conn, &target).await? {
        return Ok(Some(format!("Visitors see “{title}” as it is already.")));
    }
    let new = New {
        kind: target.kind.as_str(),
        target_id: &target.id,
        title,
        payload: None,
        base: None,
        by: &user.0.user_id,
    };
    releases::add_in(conn, &release.id, new).await?;
    Ok(None)
}

async fn take_out(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Path((id, entry)): Path<(String, String)>,
) -> Res<Json<View>> {
    let user = editor(user)?;
    let mut tx = user.begin(&state.pool).await?;
    let release = open_one(&mut tx, &id).await?;
    let entries = releases::entries_in(&mut tx, &id).await?;
    let found = entries.into_iter().find(|one| one.id == entry);
    let found = found.ok_or_else(ApiError::not_found)?;
    releases::remove_in(&mut tx, &id, &entry).await?;
    let who = (user.0.user_id.as_str(), &*ip.to_string());
    note(&mut tx, "release.take_out", who, &release, &found.title).await?;
    let release = release_of(&mut tx, &id).await?;
    let view = view(&mut tx, &user, release).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(view))
}

async fn read(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Path(id): Path<String>,
) -> Res<Json<View>> {
    let user = reader(user)?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let release = release_of(&mut tx, &id).await?;
    let view = view(&mut tx, &user, release).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(view))
}

/// One draft or change, as the screen of a release shows it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct EntryView {
    id: String,
    kind: String,
    target_id: String,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    collection_id: Option<String>,
    #[serde(skip)]
    slug: Option<String>,
    /// What its language is called, on a site with several.
    #[serde(skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    /// What this says is about the entry as it was then. Publishing sends it
    /// back.
    seen: String,
    /// It is in the trash, or deleted for good.
    gone: bool,
    /// Visitors see it as it is: somebody published it by itself.
    settled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    standing: Option<Standing>,
    /// Somebody has to approve it before it can go online.
    needs_approval: bool,
    /// Changes of others that go online with it.
    waiting: Vec<Others>,
    /// This person may put it online.
    allowed: bool,
    /// What a change without a draft does.
    #[serde(skip_serializing_if = "Value::is_null")]
    change: Value,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Can {
    edit: bool,
    submit: bool,
    approve: bool,
    request_changes: bool,
    publish: bool,
    put_back: bool,
    bypass: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct View {
    #[serde(flatten)]
    release: Release,
    entries: Vec<EntryView>,
    created_by: Option<String>,
    submitted_by: Option<String>,
    reviewed_by: Option<String>,
    planned_by: Option<String>,
    published_by: Option<String>,
    /// Whom somebody asked for the review. Nobody means everybody who may
    /// approve.
    asked: Vec<Reviewer>,
    due_on: Option<String>,
    /// Whom this person can ask.
    can_ask: Vec<Reviewer>,
    /// Something in it was changed after it was sent for a review.
    moved: bool,
    /// Why this person cannot approve it: `submitted` or `edited`.
    conflict: Option<&'static str>,
    can: Can,
}

async fn view(conn: &mut SqliteConnection, user: &AuthUser, release: Release) -> Res<View> {
    let me = user.0.user_id.as_str();
    let id = release.id.as_str();
    let bound = approvals::required(conn, &release.site_id).await?;
    let approved = release.review == "approved";
    let held = releases::entries_in(conn, id).await?;
    let mut entries = Vec::with_capacity(held.len());
    for entry in &held {
        entries.push(entry_view(conn, user, entry, bound && !approved).await?);
    }
    let drafts = |entries: &[EntryView]| -> Vec<usize> {
        let all = entries.iter().enumerate();
        all.filter_map(|(at, one)| one.slug.as_ref().map(|_| at))
            .collect()
    };
    let drafts = drafts(&entries);
    let places = drafts.iter().map(|&at| &entries[at]);
    let places = places.map(|one| (&*one.target_id, one.slug.as_deref().unwrap_or_default()));
    let names = translations::names_in(conn, &release.site_id, places.collect()).await?;
    for (at, name) in drafts.into_iter().zip(names.unwrap_or_default()) {
        entries[at].language = Some(name);
    }
    let waits = release.is_open() || release.state == "planned";
    let deciding = waits && release.review == "in_review" && user.can(Permission::Approve);
    let conflict = match deciding {
        true => review::conflict_in(conn, me, &release, &held).await?,
        false => None,
    };
    let any = !held.is_empty();
    let moved = review::moved_in(conn, &release, &held).await?;
    let submit = user.can(Permission::Edit)
        && release.is_open()
        && any
        && (moved || !matches!(release.review.as_str(), "in_review" | "approved"));
    let publisher = user.can(Permission::Publish);
    let can = Can {
        edit: user.can(Permission::Edit),
        submit,
        approve: deciding && conflict.is_none(),
        request_changes: deciding && conflict != Some("submitted"),
        publish: publisher && waits && any && entries.iter().all(|entry| entry.allowed),
        put_back: publisher && release.state == "published",
        bypass: user.can(Permission::BypassApproval),
    };
    Ok(View {
        entries,
        created_by: name_of(conn, release.created_by.as_deref()).await?,
        submitted_by: name_of(conn, release.submitted_by.as_deref()).await?,
        reviewed_by: name_of(conn, release.reviewed_by.as_deref()).await?,
        planned_by: name_of(conn, release.actor.as_deref()).await?,
        published_by: name_of(conn, release.published_by.as_deref()).await?,
        asked: approvals::asked_in(conn, id).await?,
        due_on: releases::due_on_in(conn, id).await?,
        can_ask: match submit {
            true => review::could(conn, me, &held).await?,
            false => Vec::new(),
        },
        moved,
        conflict,
        can,
        release,
    })
}

async fn entry_view(
    conn: &mut SqliteConnection,
    user: &AuthUser,
    entry: &Entry,
    waits: bool,
) -> Res<EntryView> {
    let mut out = EntryView {
        id: entry.id.clone(),
        kind: entry.kind.clone(),
        target_id: entry.target_id.clone(),
        title: entry.title.clone(),
        collection_id: None,
        slug: None,
        language: None,
        seen: entry.id.clone(),
        gone: false,
        settled: false,
        standing: None,
        needs_approval: waits,
        waiting: Vec::new(),
        allowed: user.can(Permission::Publish),
        change: Value::Null,
    };
    let Some(target) = entry.draft() else {
        out.allowed = changes::allowed(entry, user.0.access());
        out.change = changes::details(entry)?;
        return Ok(out);
    };
    out.needs_approval = false;
    let Some(info) = targets::info_in(conn, &target).await? else {
        out.gone = true;
        return Ok(out);
    };
    out.title = info.title;
    out.collection_id = info.collection_id;
    out.slug = Some(info.slug);
    out.gone = info.deleted;
    if info.deleted {
        return Ok(out);
    }
    out.seen = seen::token(conn, &target).await?;
    out.settled = standing::settled_in(conn, &target).await?;
    out.standing = standing::of(conn, &target).await?;
    out.waiting = others_in(conn, &user.0.user_id, &target).await?;
    out.needs_approval = match approvals::check(conn, &target).await {
        Ok(()) => false,
        Err(DbError::ApprovalRequired) => !out.settled,
        Err(err) => return Err(err.into()),
    };
    Ok(out)
}

/// What a sentence calls a draft that is not there.
fn kind_of(entry: &Entry) -> &'static str {
    match entry.draft().map(|target| target.kind) {
        Some(TargetKind::Page) => "page",
        Some(TargetKind::Item) => "item",
        None => "change",
    }
}

// ---- For a promotion, which is a release that another installation filled ---

/// Put a draft into a release.
pub(crate) async fn put_draft_in(
    conn: &mut SqliteConnection,
    user: &AuthUser,
    release: &str,
    draft: &str,
) -> Res<()> {
    let release = open_one(conn, release).await?;
    let held = releases::entries_in(conn, &release.id).await?;
    match put_in(conn, user, &release, &held, draft).await? {
        Some(why) => Err(Fail::field("drafts", why)),
        None => Ok(()),
    }
}

/// Put another look into a release. `document` is the whole one, with the
/// revision of the one that is there now.
pub(crate) async fn put_look_in(
    conn: &mut SqliteConnection,
    user: &AuthUser,
    place: (&str, &str),
    document: crate::appearance::Appearance,
) -> Res<()> {
    let document = Box::new(document);
    let change = changes::Change::Look { document };
    changes::add_in(conn, user, place, &[], change).await
}

/// A release as its screen shows it.
pub(crate) async fn shown_in(conn: &mut SqliteConnection, user: &AuthUser, id: &str) -> Res<Value> {
    let release = release_of(conn, id).await?;
    let view = view(conn, user, release).await?;
    Ok(serde_json::to_value(view).map_err(DbError::from)?)
}

/// The way back of a release that somebody deleted, with what it had.
pub(crate) async fn take_back_deleted_in(
    conn: &mut SqliteConnection,
    state: &AppState,
    user: &AuthUser,
    site: &str,
    went: Vec<Entry>,
    ip: &str,
) -> Res<super::Owed> {
    go::entries_back_in(conn, state, user, site, went, ip).await?;
    Ok(super::owe(state))
}

/// End a release for good: what is online of it goes back, and one that is not
/// online is deleted. The caller commits, and pays what is owed after that.
pub(crate) async fn take_back_in(
    conn: &mut SqliteConnection,
    state: &AppState,
    user: &AuthUser,
    id: &str,
    ip: &str,
) -> Res<Option<super::Owed>> {
    let release = release_of(conn, id).await?;
    match release.state.as_str() {
        "published" => go::put_back_in(conn, state, user, &release, ip)
            .await
            .map(Some),
        "put_back" => Ok(None),
        _ => {
            let release = open_one(conn, id).await?;
            releases::delete_in(conn, id).await?;
            let who = (user.0.user_id.as_str(), ip);
            note(conn, "release.delete", who, &release, "").await?;
            Ok(None)
        }
    }
}
