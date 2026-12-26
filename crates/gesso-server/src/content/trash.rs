//! Moving pages and items to the trash, back out of it, and away for good.

use super::live::{self, Actor};
use crate::auth::AuthUser;
use crate::http::wire::Res;
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use crate::subject::{Facts, Subject};
use crate::webhooks::{Event, ItemAction};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use gesso_core::content::{Target, TargetKind};
use gesso_core::roles::Permission;
use gesso_db::revisions::Author;
use gesso_db::{approvals, audit, items, pages, DbError};
use serde::Deserialize;
use serde_json::Value;
use sqlx::SqliteConnection;

/// The signed-in person, if they hold `permission`.
pub(super) fn allowed(user: Option<Extension<AuthUser>>, permission: Permission) -> Res<AuthUser> {
    let Some(Extension(user)) = user else {
        return Err(ApiError::unauthorized().into());
    };
    user.require(permission)?;
    Ok(user)
}

/// What the webhooks hear about something that is in the trash, or just was.
async fn event(
    conn: &mut SqliteConnection,
    about: &Facts,
    action: ItemAction,
) -> Result<Event, DbError> {
    let target = &about.target;
    Ok(match target.kind {
        TargetKind::Page => Event::Named {
            name: match action {
                ItemAction::Trashed => "page.trashed",
                ItemAction::Restored => "page.restored",
                _ => "page.deleted",
            },
            data: about.data(),
        },
        TargetKind::Item => {
            let item = items::get_any_in(conn, &target.id)
                .await?
                .ok_or(DbError::NotFound)?;
            live::event(action, &item, &about.title, &about.site, Vec::new())
        }
    })
}

/// Move a page or an item to the trash, with its old addresses: they lead
/// nowhere from now on, and work again once it is back. Tell whoever had scheduled it, and
/// record it. An item that others point at stays, unless `detach` takes it out
/// of them.
pub(crate) async fn move_to_trash(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    target: &Target,
    detach: bool,
) -> Result<(), DbError> {
    let (_, about) = Facts::draft(conn, target).await?;
    let mut detail = None;
    let schedule = match target.kind {
        TargetKind::Page => pages::trash_in(conn, &target.id).await?.1,
        TargetKind::Item => {
            let referrers = items::referrers_in(conn, &target.id).await?;
            if !referrers.is_empty() {
                if !detach {
                    return Err(DbError::Referenced(referrers));
                }
                let n = items::detach_in(conn, &target.id, &Author::user(actor.user)).await?;
                detail = Some(format!("taken out of {n} other items"));
            }
            items::trash_in(conn, &target.id).await?
        }
    };
    audit::record(
        &mut *conn,
        &target.event("trash"),
        Some(actor.user),
        Some(&target.id),
        actor.ip,
        detail.as_deref(),
    )
    .await?;
    let event = event(conn, &about, ItemAction::Trashed).await?;
    crate::webhooks::queue_in(conn, &event).await?;
    let why = format!("The {} was moved to the trash.", about.noun());
    crate::notify::schedule_cancelled(conn, state, &about, schedule, (actor.user, actor.ip), &why)
        .await
}

#[derive(Deserialize)]
pub(crate) struct TrashQuery {
    /// Take the item out of the items that point at it, instead of refusing.
    #[serde(default)]
    detach: bool,
    /// The date it is planned for, as the person saw it. That ends.
    plan: Option<String>,
    /// Revision of the draft they saw. Without it nothing is compared.
    base: Option<i64>,
}

pub(crate) async fn trash(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Subject(target): Subject,
    Query(query): Query<TrashQuery>,
) -> Res<StatusCode> {
    let user = allowed(user, Permission::Delete)?;
    let mut tx = user.begin(&state.pool).await?;
    super::parts::check_unused(&mut tx, &target).await?;
    let (_, about) = Facts::draft(&mut tx, &target).await?;
    super::pages::unmoved(&mut tx, &target, query.base).await?;
    // Visitors lose it too. Everybody who may delete may do that, but not
    // every key of theirs.
    let info = gesso_db::targets::info_in(&mut tx, &target).await?;
    if info.is_some_and(|info| info.published) && !user.can(Permission::Publish) {
        return Err(ApiError::forbidden(
            "This is online, so taking it away needs the right to publish.",
        )
        .into());
    }
    crate::publish::seen::plan_known(&mut tx, &about, query.plan.as_deref()).await?;
    if approvals::guards_live(&mut tx, &target).await? {
        let action = target.event("trash");
        bypass.admit(&mut tx, &user, &target.id, &action).await?;
    }
    let ip = ip.to_string();
    let actor = Actor::of(&user, &ip);
    move_to_trash(&mut tx, &state, actor, &target, query.detach).await?;
    let owed = crate::publish::owe(&state);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    owed.pay().await;
    Ok(StatusCode::NO_CONTENT)
}

/// Bring a draft back from the trash.
pub(crate) async fn take_out(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    target: &Target,
) -> Result<(), DbError> {
    match target.kind {
        TargetKind::Page => drop(pages::restore_in(conn, &target.id).await?),
        TargetKind::Item => drop(items::restore_in(conn, &target.id).await?),
    }
    audit::record(
        &mut *conn,
        &target.event("restore"),
        Some(actor.user),
        Some(&target.id),
        actor.ip,
        None,
    )
    .await?;
    let about = Facts::of(conn, target).await?;
    let event = event(conn, &about, ItemAction::Restored).await?;
    crate::webhooks::queue_in(conn, &event).await
}

pub(crate) async fn restore(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
) -> Res<Json<Value>> {
    let user = allowed(user, Permission::Delete)?;
    let mut tx = user.begin(&state.pool).await?;
    let ip = ip.to_string();
    let actor = Actor::of(&user, &ip);
    take_out(&mut tx, actor, &target).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(Json(
        super::draft_body(&state.pool, &target, &user.0.reach()).await?,
    ))
}

/// Delete something in the trash for good, with its versions, comments and
/// reviews. What belongs to a location alone goes to the trash with it. Returns
/// whether visitors lose something.
pub(super) async fn delete_for_good(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    target: &Target,
) -> Result<bool, DbError> {
    let mut seen = false;
    for own in gesso_db::locations::owned_in(conn, &target.id).await? {
        let own = Target::item(&own);
        let info = gesso_db::targets::info_in(conn, &own).await?;
        seen |= info.is_some_and(|info| info.published);
        move_to_trash(conn, state, actor, &own, true).await?;
    }
    // Recorded first, while it can still be named.
    let about = Facts::of(conn, target).await?;
    let event = event(conn, &about, ItemAction::Deleted).await?;
    match target.kind {
        TargetKind::Page => pages::purge_in(conn, &target.id).await?,
        TargetKind::Item => items::purge_in(conn, &target.id).await?,
    }
    audit::record(
        &mut *conn,
        &target.event("delete"),
        Some(actor.user),
        Some(&target.id),
        actor.ip,
        None,
    )
    .await?;
    crate::webhooks::queue_in(conn, &event).await?;
    Ok(seen)
}

pub(crate) async fn purge(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
) -> Res<StatusCode> {
    let user = allowed(user, Permission::Purge)?;
    let mut tx = user.begin(&state.pool).await?;
    let ip = ip.to_string();
    let actor = Actor::of(&user, &ip);
    let seen = delete_for_good(&mut tx, &state, actor, &target).await?;
    let owed = crate::publish::owe_if(&state, seen);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    owed.pay().await;
    Ok(StatusCode::NO_CONTENT)
}
