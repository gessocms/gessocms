//! List/record/transition changes and list/save/restore named versions of
//! pages and items.

use crate::auth::AuthUser;
use crate::content::presence::{save_fail, valid_token, written};
use crate::content::{draft_body, live};
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::subject::{Facts, Named, Subject};
use crate::webhooks::{Event, ItemAction};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::changes::{ChangeSource, Patch, MAX_NODES, MAX_OPS};
use gesso_core::content::{validate_id, Target, Version, VersionKind, MAX_NAME_LEN};
use gesso_core::names;
use gesso_core::paragraphs::Was;
use gesso_core::roles::Permission;
use gesso_core::sections::Drafted;
use gesso_db::changes::{self, Change, ChangeSummary, Key, NewChange, Saved};
use gesso_db::revisions::Base;
use gesso_db::sessions::{Asked, SessionUser};
use gesso_db::standing::{self, Standing};
use gesso_db::targets::Doc;
use gesso_db::versions::{self, NewNamed};
use gesso_db::Right;
use gesso_db::{items, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::str::FromStr;

/// JSON escaping can double a patch. `gesso_core` caps what is inside it.
const BODY_LIMIT: usize = 256 * 1024;

pub fn router() -> Router<AppState> {
    let history = Router::new()
        .route("/changes", get(list_changes).post(record_change))
        .route("/changes/{change_id}/keep", post(keep_change))
        .route("/changes/{change_id}/undo", post(undo_change))
        .route("/versions", get(list_versions).post(save_version))
        .route(
            "/versions/{version_id}",
            get(preview_version).delete(delete_version),
        )
        .route("/versions/{version_id}/restore", post(restore_version));
    Router::new()
        .nest("/sites/{site_id}/pages/{target}", history.clone())
        .nest("/sites/{site_id}/items/{target}", history)
        .route("/pages/{id}/back-to-live", post(back_to_live))
        .route("/items/{id}/back-to-live", post(back_to_live))
}

fn check_id(id: &str) -> Res<()> {
    validate_id(id).map_err(|_| Fail::from(ApiError::bad_request("invalid id")))
}

/// The site in the path of the request.
#[derive(Deserialize)]
struct In {
    site_id: String,
}

#[derive(Deserialize)]
struct InChange {
    site_id: String,
    change_id: String,
}

#[derive(Deserialize)]
struct InVersion {
    site_id: String,
    version_id: String,
}

/// The draft with this history.
async fn require_draft(pool: &sqlx::SqlitePool, site_id: &str, target: &Target) -> Res<Doc> {
    check_id(site_id)?;
    let mut conn = pool.acquire().await.map_err(DbError::from)?;
    Doc::get_in_site(&mut conn, site_id, target)
        .await?
        .ok_or_else(|| ApiError::not_found().into())
}

#[derive(Deserialize)]
struct ListQuery {
    after: Option<String>,
    limit: Option<i64>,
}

fn page_limit(raw: Option<i64>) -> i64 {
    match raw {
        Some(n) if n > 0 => n.min(200),
        _ => 50,
    }
}

#[derive(Serialize)]
struct ChangeOut {
    id: String,
    #[serde(flatten)]
    of: Named,
    site_id: String,
    source: &'static str,
    status: &'static str,
    patch: Patch,
    inverse: Patch,
    created_by: Option<String>,
    created_at: i64,
    updated_at: i64,
}

/// A write to the draft. The change fields are absent when there was nothing
/// left to apply.
#[derive(Serialize)]
struct SavedOut {
    #[serde(flatten)]
    change: Option<ChangeOut>,
    /// Draft revision that holds this write.
    revision: i64,
    /// The draft also holds edits by others that this editor has not loaded.
    behind: bool,
    /// This batch was already saved by an earlier request.
    repeated: bool,
    /// What visitors see now, and what waits.
    standing: Option<Standing>,
}

#[derive(Serialize)]
struct ChangeSummaryOut {
    id: String,
    #[serde(flatten)]
    of: Named,
    site_id: String,
    source: &'static str,
    status: &'static str,
    created_by: Option<String>,
    created_at: i64,
    updated_at: i64,
}

#[derive(Serialize)]
struct ChangesBody {
    changes: Vec<ChangeSummaryOut>,
    next_after: Option<String>,
}

#[derive(Serialize)]
struct VersionOut {
    id: String,
    #[serde(flatten)]
    of: Named,
    site_id: String,
    name: String,
    /// `named`, `published`, `safety` or `hourly`.
    kind: VersionKind,
    created_by: Option<String>,
    /// Absent when nobody is known. The account may be gone since.
    author: Option<String>,
    created_at: i64,
    /// It was online before, and somebody put it back.
    put_back: bool,
    /// The suggestion that somebody kept after this copy was made.
    #[serde(skip_serializing_if = "Option::is_none")]
    suggestion: Option<String>,
    /// Who kept their own words instead of the author's.
    #[serde(skip_serializing_if = "Option::is_none")]
    decided_by: Option<String>,
}

#[derive(Serialize)]
struct VersionsBody {
    versions: Vec<VersionOut>,
    /// Send it as `after` for the older ones.
    #[serde(rename = "nextAfter")]
    next_after: Option<String>,
}

fn change_out(c: Change) -> ChangeOut {
    ChangeOut {
        id: c.id,
        of: Named::from(&c.target),
        site_id: c.site_id,
        source: c.source.as_str(),
        status: c.status.as_str(),
        patch: c.patch,
        inverse: c.inverse,
        created_by: c.created_by,
        created_at: c.created_at,
        updated_at: c.updated_at,
    }
}

fn version_out(v: Version, target: &Target, author: Option<String>) -> VersionOut {
    VersionOut {
        id: v.id,
        of: Named::from(target),
        site_id: v.site_id,
        name: v.name,
        kind: v.kind,
        created_by: v.author_id,
        author,
        created_at: v.created_at,
        put_back: false,
        suggestion: None,
        decided_by: None,
    }
}

async fn saved_out(pool: &sqlx::SqlitePool, target: &Target, saved: Saved) -> Res<SavedOut> {
    let mut conn = pool.acquire().await.map_err(DbError::from)?;
    Ok(SavedOut {
        standing: standing::of(&mut conn, target).await?,
        change: saved.change.map(change_out),
        revision: saved.revision,
        behind: saved.behind,
        repeated: saved.repeated,
    })
}

fn summary_out(c: ChangeSummary) -> ChangeSummaryOut {
    ChangeSummaryOut {
        id: c.id,
        of: Named::from(&c.target),
        site_id: c.site_id,
        source: c.source.as_str(),
        status: c.status.as_str(),
        created_by: c.created_by,
        created_at: c.created_at,
        updated_at: c.updated_at,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordChange {
    source: Option<String>,
    patch: Drafted,
    #[serde(default)]
    keep: bool,
    /// The rest only applies with `keep`. See [`Seen`].
    base: Option<i64>,
    /// Refuse it when anybody has written since `base`, also when it would fit.
    #[serde(default)]
    exact: bool,
    client: Option<String>,
    batch: Option<String>,
    accept: Option<i64>,
    /// Revision up to which the user chose to leave what others changed.
    yields: Option<i64>,
    /// What rich texts said before, by the id of their block.
    #[serde(default)]
    was: BTreeMap<String, Was>,
    user: Option<String>,
}

impl WireBody for RecordChange {
    const MAX_BYTES: usize = BODY_LIMIT;
    fn validate(&self) -> Res<()> {
        if let Some(source) = &self.source {
            ChangeSource::from_str(source).map_err(|_| Fail::field("source", "invalid source"))?;
        }
        if self.patch.patch.is_empty() || self.patch.patch.len() > MAX_OPS {
            return Err(ApiError::unprocessable("invalid patch").into());
        }
        check_tokens(&self.client, &self.batch)
    }
}

/// What the editor had on screen when it asked for a write.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Seen {
    /// Draft revision it loaded. Without it nothing is compared.
    base: Option<i64>,
    /// The tab. Its own earlier writes count as seen.
    client: Option<String>,
    /// Names this write, so sending it twice applies it once.
    batch: Option<String>,
    /// Revision up to which the user chose to overwrite what others changed.
    accept: Option<i64>,
    /// Who made the edit. See [`check_user`].
    user: Option<String>,
}

impl Seen {
    fn base(&self) -> Base<'_> {
        Base {
            revision: self.base,
            client: self.client.as_deref(),
            batch: self.batch.as_deref(),
            accept: self.accept,
            ..Base::default()
        }
    }
}

impl WireBody for Seen {
    const MAX_BYTES: usize = 1024;
    fn validate(&self) -> Res<()> {
        check_tokens(&self.client, &self.batch)
    }
}

/// Which version comes back, and how much of it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Restore {
    /// Ids of blocks, or keys of fields. Without it all of it comes back.
    only: Option<Vec<String>>,
    /// The rest is as in [`Seen`].
    base: Option<i64>,
    client: Option<String>,
    batch: Option<String>,
    accept: Option<i64>,
    user: Option<String>,
}

impl WireBody for Restore {
    const MAX_BYTES: usize = 128 * 1024;
    fn validate(&self) -> Res<()> {
        check_tokens(&self.client, &self.batch)?;
        match &self.only {
            Some(only) if !(1..=MAX_NODES).contains(&only.len()) => {
                Err(Fail::field("only", "Choose what to put back."))
            }
            _ => Ok(()),
        }
    }
}

/// Tabs share one sign-in. An edit made by one person waits for them; it is
/// never saved in the name of whoever signed in afterwards.
pub(crate) fn check_user(made_by: Option<&str>, user: &SessionUser) -> Res<()> {
    if made_by.is_none_or(|id| id == user.user_id) {
        return Ok(());
    }
    Err(Fail::Body(
        StatusCode::CONFLICT,
        Box::new(json!({
            "error": "other_account",
            "message": "This edit was made by someone else. Sign in as that person to save it.",
        })),
    ))
}

fn check_tokens(client: &Option<String>, batch: &Option<String>) -> Res<()> {
    for (field, value) in [("client", client), ("batch", batch)] {
        if value.as_ref().is_some_and(|v| !valid_token(v)) {
            return Err(Fail::field(field, "invalid id"));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveVersion {
    name: String,
}

impl WireBody for SaveVersion {
    const MAX_BYTES: usize = 4 * 1024;
    fn validate(&self) -> Res<()> {
        let Some(name) = names::clean(&self.name) else {
            return Err(Fail::field("name", "required"));
        };
        if name.len() > MAX_NAME_LEN {
            return Err(Fail::field("name", "too long"));
        }
        Ok(())
    }
}

async fn list_changes(
    State(state): State<AppState>,
    Subject(target): Subject,
    Path(In { site_id }): Path<In>,
    Query(q): Query<ListQuery>,
) -> Res<Json<ChangesBody>> {
    require_draft(&state.pool, &site_id, &target).await?;
    if let Some(after) = &q.after {
        check_id(after)?;
    }
    let limit = page_limit(q.limit);
    let listed = changes::list(&state.pool, &site_id, &target, q.after.as_deref(), limit).await?;
    let next_after = if listed.len() as i64 >= limit {
        listed.last().map(|c| c.id.clone())
    } else {
        None
    };
    Ok(Json(ChangesBody {
        changes: listed.into_iter().map(summary_out).collect(),
        next_after,
    }))
}

async fn record_change(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    Path(In { site_id }): Path<In>,
    Wire(body): Wire<RecordChange>,
) -> Res<Response> {
    check_user(body.user.as_deref(), &user)?;
    let right = Right::of(user.access());
    require_draft(&state.pool, &site_id, &target).await?;
    let source = match body.source.as_deref() {
        Some(s) => {
            ChangeSource::from_str(s).map_err(|_| Fail::field("source", "invalid source"))?
        }
        None => ChangeSource::User,
    };
    let ip = ip.to_string();
    let new = NewChange {
        site_id: &site_id,
        target: &target,
        source,
        patch: body.patch.patch,
        built: &body.patch.known,
        created_by: Some(&user.user_id),
        ip: Some(&ip),
        keep: body.keep,
        right,
    };
    if !body.keep || source != ChangeSource::User {
        let change = changes::record(&state.pool, Asked::By(&user), new).await?;
        return Ok((StatusCode::CREATED, Json(change_out(change))).into_response());
    }
    let was = written(&body.was, |id| (id.to_owned(), "text".into()));
    let base = Base {
        revision: body.base,
        client: body.client.as_deref(),
        batch: body.batch.as_deref(),
        accept: body.accept,
        yields: body.yields,
        was: &was,
        exact: body.exact,
    };
    let saved = match changes::save(&state.pool, Asked::By(&user), new, base).await {
        Ok(saved) => saved,
        Err(err) => return Err(save_fail(&state.pool, &target, &user.user_id, err).await),
    };
    let status = if saved.repeated || saved.change.is_none() {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((status, Json(saved_out(&state.pool, &target, saved).await?)).into_response())
}

async fn keep_change(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    Path(InChange { site_id, change_id }): Path<InChange>,
    Wire(seen): Wire<Seen>,
) -> Res<Json<SavedOut>> {
    check_id(&change_id)?;
    check_user(seen.user.as_deref(), &user)?;
    let before = require_draft(&state.pool, &site_id, &target).await?;
    let ip = ip.to_string();
    let saved = changes::keep(
        &state.pool,
        Asked::By(&user),
        Key {
            site_id: &site_id,
            target: &target,
            id: &change_id,
        },
        seen.base(),
        Some(&user.user_id),
        Some(&ip),
        Right::of(user.access()),
    )
    .await;
    let saved = match saved {
        Ok(saved) => saved,
        Err(err) => return Err(save_fail(&state.pool, &target, &user.user_id, err).await),
    };
    tell(&state, &before, &target).await?;
    Ok(Json(saved_out(&state.pool, &target, saved).await?))
}

async fn undo_change(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    Path(InChange { site_id, change_id }): Path<InChange>,
    Wire(seen): Wire<Seen>,
) -> Res<Json<SavedOut>> {
    check_id(&change_id)?;
    check_user(seen.user.as_deref(), &user)?;
    let before = require_draft(&state.pool, &site_id, &target).await?;
    let ip = ip.to_string();
    let saved = changes::undo(
        &state.pool,
        Asked::By(&user),
        Key {
            site_id: &site_id,
            target: &target,
            id: &change_id,
        },
        seen.base(),
        Some(&user.user_id),
        Some(&ip),
    )
    .await;
    let saved = match saved {
        Ok(saved) => saved,
        Err(err) => return Err(save_fail(&state.pool, &target, &user.user_id, err).await),
    };
    tell(&state, &before, &target).await?;
    Ok(Json(saved_out(&state.pool, &target, saved).await?))
}

async fn list_versions(
    State(state): State<AppState>,
    Subject(target): Subject,
    Path(In { site_id }): Path<In>,
    Query(q): Query<ListQuery>,
) -> Res<Json<VersionsBody>> {
    require_draft(&state.pool, &site_id, &target).await?;
    if let Some(after) = &q.after {
        check_id(after)?;
    }
    let (limit, after) = (page_limit(q.limit), q.after.as_deref());
    let listed = versions::list_after(&state.pool, &site_id, &target, after, limit).await?;
    let full = listed.len() as i64 >= limit;
    Ok(Json(VersionsBody {
        next_after: listed.last().filter(|_| full).map(|v| v.id.clone()),
        versions: listed
            .into_iter()
            .map(|v| VersionOut {
                id: v.id,
                of: Named::from(&target),
                site_id: v.site_id,
                name: v.name,
                kind: v.kind,
                created_by: v.author_id,
                author: v.author_name,
                created_at: v.created_at,
                put_back: v.put_back,
                suggestion: v.suggestion,
                decided_by: v.decided_by,
            })
            .collect(),
    }))
}

async fn save_version(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    Path(In { site_id }): Path<In>,
    Wire(body): Wire<SaveVersion>,
) -> Res<(StatusCode, Json<VersionOut>)> {
    require_draft(&state.pool, &site_id, &target).await?;
    let ip = ip.to_string();
    let saved = versions::save_named(
        &state.pool,
        Asked::By(&user),
        NewNamed {
            site_id: &site_id,
            target: &target,
            name: &names::clean(&body.name).unwrap_or_default(),
            author_id: Some(&user.user_id),
            ip: Some(&ip),
        },
    )
    .await?;
    let author = gesso_db::account::display_name(&state.pool, &user.user_id).await?;
    let made = version_out(saved, &target, Some(author));
    Ok((StatusCode::CREATED, Json(made)))
}

/// The draft as it was in a version, without changing anything.
async fn preview_version(
    State(state): State<AppState>,
    Subject(target): Subject,
    Path(InVersion {
        site_id,
        version_id,
    }): Path<InVersion>,
) -> Res<Response> {
    check_id(&version_id)?;
    let doc = require_draft(&state.pool, &site_id, &target).await?;
    Ok(
        match versions::preview(&state.pool, doc, &version_id).await? {
            Doc::Page(page) => Json(crate::import::to_editor(&page)).into_response(),
            Doc::Item { item, .. } => Json(item).into_response(),
        },
    )
}

/// The draft with `changeId`, the change to undo to have the edits again. It is
/// null when the draft said the same already.
async fn restore_version(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    Path(InVersion {
        site_id,
        version_id,
    }): Path<InVersion>,
    Wire(body): Wire<Restore>,
) -> Res<Json<Value>> {
    check_id(&version_id)?;
    check_user(body.user.as_deref(), &user)?;
    let before = require_draft(&state.pool, &site_id, &target).await?;
    let ip = ip.to_string();
    let (pool, asked) = (&state.pool, Asked::By(&user));
    let base = Base {
        revision: body.base,
        client: body.client.as_deref(),
        batch: body.batch.as_deref(),
        accept: body.accept,
        ..Base::default()
    };
    let (by, ip) = (Some(user.user_id.as_str()), Some(ip.as_str()));
    let restored = match &body.only {
        None => versions::restore(pool, asked, &site_id, &target, &version_id, base, by, ip).await,
        Some(only) => {
            let some = versions::Picked {
                site_id: &site_id,
                target: &target,
                version_id: &version_id,
                only,
                right: Right::of(user.access()),
            };
            versions::restore_some(pool, asked, some, base, by, ip).await
        }
    };
    let saved = match restored {
        Ok(saved) => saved,
        Err(err) => return Err(save_fail(&state.pool, &target, &user.user_id, err).await),
    };
    let mut body = draft_body(&state.pool, &target, &user.reach()).await?;
    body["changeId"] = json!(saved.change.map(|change| change.id));
    tell(&state, &before, &target).await?;
    Ok(Json(body))
}

/// Put what visitors see into the draft, as one change that can be undone.
/// `changeId` is absent when the draft said the same already.
async fn back_to_live(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    Wire(seen): Wire<Seen>,
) -> Res<Json<Value>> {
    check_user(seen.user.as_deref(), &user)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let (before, about) = Facts::draft(&mut conn, &target).await?;
    drop(conn);
    let site_id = about.site;
    let ip = ip.to_string();
    let (by, ip) = (Some(user.user_id.as_str()), Some(ip.as_str()));
    let done = changes::back_to_live(
        &state.pool,
        Asked::By(&user),
        &site_id,
        &target,
        seen.base(),
        by,
        ip,
    )
    .await;
    let saved = match done {
        Ok(saved) => saved,
        Err(err) => return Err(save_fail(&state.pool, &target, &user.user_id, err).await),
    };
    if saved.change.is_some() {
        tell(&state, &before, &target).await?;
    }
    Ok(Json(json!({
        "changeId": saved.change.map(|change| change.id),
        "draft": draft_body(&state.pool, &target, &user.reach()).await?,
    })))
}

/// Tell the webhooks about a draft that went back to an earlier state.
async fn tell(state: &AppState, before: &Doc, target: &Target) -> Res<()> {
    let event = match before {
        Doc::Page(page) => Event::ContentUpdated {
            kind: "page".into(),
            id: page.id.clone(),
            collection_id: None,
            site_id: Some(page.site_id.clone()),
        },
        Doc::Item { site_id, item } => {
            let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
            let Some(after) = items::get_in(&mut conn, &target.id).await? else {
                return Ok(());
            };
            let changed = live::changed(Some(item), &after);
            if changed.is_empty() {
                return Ok(());
            }
            let about = Facts::of(&mut conn, target).await?;
            live::event(ItemAction::Updated, &after, &about.title, site_id, changed)
        }
    };
    crate::webhooks::emit(state, event);
    Ok(())
}

async fn delete_version(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    Path(InVersion {
        site_id,
        version_id,
    }): Path<InVersion>,
) -> Res<StatusCode> {
    if !user.access().can(Permission::Delete) {
        return Err(ApiError::not_allowed().into());
    }
    check_id(&version_id)?;
    require_draft(&state.pool, &site_id, &target).await?;
    let ip = ip.to_string();
    versions::delete_for(
        &state.pool,
        Asked::By(&user),
        &site_id,
        &target,
        &version_id,
        Some(&user.user_id),
        Some(&ip),
    )
    .await?;
    Ok(StatusCode::OK)
}
