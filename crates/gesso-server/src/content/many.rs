//! Several pages at once: what there is to know before they go online together,
//! and what is done to each of them. Every page stands or falls alone, with the
//! rights, the reviews and the checks that it has when it is the only one.

use super::editor_routes::{check_id, require_site};
use super::live::Actor;
use super::{parts, trash};
use crate::auth::AuthUser;
use crate::http::wire::{parse_fail, Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp, Turn};
use crate::policy::Bypass;
use crate::publish::seen::plan_known;
use crate::publish::{go_live, owe_if, publish_with, take_down, Along, Shown, MAX_WITH};
use crate::subject::Facts;
use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Extension, Json, Router};
use gesso_core::content::Target;
use gesso_core::roles::Permission;
use gesso_db::{approvals, own_roles, pages, standing, targets, DbError};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Connection, SqliteConnection};
use std::collections::BTreeMap;
use std::time::Instant;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site_id}/pages/bulk", post(bulk))
        .route("/sites/{site_id}/pages/drafts", post(drafts))
}

/// Pages somebody is about to publish or to take away.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Chosen {
    ids: Vec<String>,
    /// Drafts that an earlier answer had.
    #[serde(default)]
    known: Vec<String>,
}

fn check_ids(ids: &[String]) -> Res<()> {
    match ids.is_empty() || ids.len() > MAX_WITH {
        true => Err(Fail::field("ids", "Choose 1 to 100 pages.")),
        false => Ok(()),
    }
}

impl WireBody for Chosen {
    const MAX_BYTES: usize = 16 * 1024;
    fn validate(&self) -> Res<()> {
        check_ids(&self.ids)
    }
}

/// `POST /sites/{site}/pages/drafts`: what to look at in each of these pages,
/// and the drafts that visitors would miss when they go live.
async fn drafts(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    _turn: Turn,
    Path(site): Path<String>,
    Wire(body): Wire<Chosen>,
) -> Res<Json<Value>> {
    require_site(&state.pool, &site).await?;
    crate::publish::offers_of_pages(&state, &user, &site, &body.ids, &body.known)
        .await
        .map(Json)
}

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum Action {
    Publish,
    Unpublish,
    Trash,
}

impl Action {
    fn permission(self) -> Permission {
        match self {
            Self::Publish | Self::Unpublish => Permission::Publish,
            Self::Trash => Permission::Delete,
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bulk {
    action: Action,
    ids: Vec<String>,
    /// For `publish`: other drafts of the site to publish first.
    #[serde(default)]
    with: Vec<Along>,
    /// For `publish`: lead to the other languages from the header.
    #[serde(default)]
    languages: bool,
    /// For `publish`, by page: what the answer about these pages said of it, as
    /// that names it.
    #[serde(default)]
    seen: BTreeMap<String, String>,
    /// For `unpublish` and `trash`, by page: the date it was planned for. A
    /// page with another plan stays.
    #[serde(default)]
    plans: BTreeMap<String, String>,
}

impl WireBody for Bulk {
    const MAX_BYTES: usize = 64 * 1024;
    fn validate(&self) -> Res<()> {
        check_ids(&self.ids)?;
        if self.with.len() > MAX_WITH {
            return Err(crate::publish::too_many());
        }
        let more = !self.with.is_empty() || self.languages;
        match more && self.action != Action::Publish {
            true => Err(parse_fail()),
            false => Ok(()),
        }
    }
}

/// `POST /sites/{site}/pages/bulk`: do one thing to many pages. The answer lists
/// what happened to every one of them. Others get their turn in between.
async fn bulk(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(site): Path<String>,
    Wire(body): Wire<Bulk>,
) -> Res<Json<Value>> {
    user.require(body.action.permission())?;
    require_site(&state.pool, &site).await?;
    // The header belongs to the whole site.
    if body.languages && user.0.reach().is_limited() {
        return Err(ApiError::outside().into());
    }
    let ip = ip.to_string();
    let actor = Actor::of(&user, &ip);
    let mut tx = user.begin(&state.pool).await?;
    // Every page is stored on its own, and all of them share one rebuild.
    let owed = owe_if(&state, false);
    // As with many items: whoever asked hears in time which ones are done.
    let started = Instant::now();
    let is_late = |told: usize| told > 0 && started.elapsed() >= state.answer_after;
    let mut more = false;
    let result = |id: &str, done: Res<bool>| match done {
        Ok(_) => json!({ "id": id, "ok": true }),
        Err(fail) => json!({ "id": id, "ok": false, "error": fail.body().1 }),
    };
    let mut with = Vec::with_capacity(body.with.len());
    for other in &body.with {
        more = is_late(with.len());
        if more {
            break;
        }
        tx = user.pass(tx, &state.pool).await?;
        let mut step = tx.begin().await.map_err(DbError::from)?;
        let went = publish_with(&mut step, &state, &user, &bypass, actor, &site, other).await;
        match went.is_ok() {
            true => {
                step.commit().await.map_err(DbError::from)?;
                owed.note();
            }
            false => step.rollback().await.map_err(DbError::from)?,
        }
        with.push(result(other.id(), went.map(|()| true)));
    }
    let mut results = Vec::with_capacity(body.ids.len());
    let mut done = 0;
    for id in &body.ids {
        more = more || is_late(with.len() + results.len());
        if more {
            break;
        }
        tx = user.pass(tx, &state.pool).await?;
        let mut step = tx.begin().await.map_err(DbError::from)?;
        let went = one(&mut step, &state, &user, &bypass, actor, &site, id, &body).await;
        match went {
            Ok(changed) => {
                step.commit().await.map_err(DbError::from)?;
                done += 1;
                if changed {
                    owed.note();
                }
            }
            Err(_) => step.rollback().await.map_err(DbError::from)?,
        }
        results.push(result(id, went));
    }
    if body.languages && done > 0 {
        tx = user.pass(tx, &state.pool).await?;
        crate::publish::languages_too(&mut tx, &user, &bypass, actor, &site).await?;
        owed.note();
    }
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    owed.pay().await;
    let failed = results.len() - done;
    Ok(Json(
        json!({ "done": done, "failed": failed, "results": results, "with": with, "more": more }),
    ))
}

/// One of them. Returns whether visitors may see a difference.
#[allow(clippy::too_many_arguments)]
async fn one(
    conn: &mut SqliteConnection,
    state: &AppState,
    user: &AuthUser,
    bypass: &Bypass,
    actor: Actor<'_>,
    site: &str,
    id: &str,
    body: &Bulk,
) -> Res<bool> {
    check_id(id)?;
    let page = pages::get_in(conn, id).await?;
    if page.is_none_or(|page| page.site_id != site || !page.has_address()) {
        return Err(ApiError::not_found().into());
    }
    let target = Target::page(id);
    if !own_roles::has_in(conn, &user.0.reach(), &target).await? {
        return Err(ApiError::outside().into());
    }
    let info = targets::info_in(conn, &target).await?;
    let public = info.is_some_and(|info| info.published);
    let (_, about) = Facts::draft(conn, &target).await?;
    let plan = body.plans.get(id).map(String::as_str);
    match body.action {
        Action::Publish => {
            // Somebody was faster, or it had nothing new.
            if standing::settled_in(conn, &target).await? {
                return Ok(false);
            }
            let shown = Shown {
                user,
                about: &about,
                seen: body.seen.get(id).map(String::as_str),
            };
            let admitted = shown.admit(conn, bypass, "publish").await?;
            go_live(conn, state, actor, &target, admitted).await?;
        }
        Action::Unpublish => {
            if !public {
                return Ok(false);
            }
            parts::check_unused(conn, &target).await?;
            plan_known(conn, &about, plan).await?;
            if approvals::guards_live(conn, &target).await? {
                bypass.admit(conn, user, id, "page.unpublish").await?;
            }
            take_down(conn, state, actor, &target).await?;
        }
        Action::Trash => {
            parts::check_unused(conn, &target).await?;
            // Visitors lose it too, as when it is the only one.
            if public && !user.can(Permission::Publish) {
                return Err(ApiError::forbidden(
                    "This is online, so taking it away needs the right to publish.",
                )
                .into());
            }
            plan_known(conn, &about, plan).await?;
            if approvals::guards_live(conn, &target).await? {
                bypass.admit(conn, user, id, "page.trash").await?;
            }
            trash::move_to_trash(conn, state, actor, &target, false).await?;
        }
    }
    Ok(true)
}
