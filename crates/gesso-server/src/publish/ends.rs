//! `/pages/{id}/end`, the same for items: the day it goes offline by itself.
//!
//! Choosing the day asks for what taking it off the site by hand asks for. The
//! same is asked again when the day has come, because a role, the approval that
//! the site wants or the place of a shared part can have changed since.

use super::schedule::moment_of;
use super::{owe_if, require_publisher, take_down_but, Owed};
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::content::parts::check_unused;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::notify::{self, About, Kind, Notice, To};
use crate::policy::Bypass;
use crate::reviews::{AtOnce, By, Face, On};
use crate::subject::{Facts, Subject};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::content::Target;
use gesso_core::reach::Reach;
use gesso_core::roles::Permission;
use gesso_db::ends::{self, End, Past};
use gesso_db::targets::find_in;
use gesso_db::{approvals, audit, own_roles, schedules, standing, users, DbError};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{Connection, SqliteConnection};

pub(super) fn routes() -> Router<AppState> {
    let end = get(read).post(set).delete(cancel);
    Router::new()
        .route("/pages/{id}/end", end.clone())
        .route("/items/{id}/end", end)
}

async fn view(conn: &mut SqliteConnection, me: &str, target: &Target) -> Result<Value, DbError> {
    let Some(end) = ends::of(conn, target).await? else {
        return Ok(Value::Null);
    };
    Ok(json!({
        "endAt": end.end_at,
        "status": end.status,
        "reason": end.reason,
        "by": name_of(conn, &end).await?,
        "you": end.actor.as_deref() == Some(me),
    }))
}

async fn name_of(conn: &mut SqliteConnection, end: &End) -> Result<Option<String>, DbError> {
    match &end.actor {
        Some(id) => users::shown_name_in(conn, id).await,
        None => Ok(None),
    }
}

async fn read(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Subject(target): Subject,
) -> Res<Json<Value>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    Facts::of(&mut conn, &target).await?;
    Ok(Json(view(&mut conn, &user.0.user_id, &target).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct SetEnd {
    end_at: String,
    /// The day of somebody else that this takes the place of, as it was shown.
    known: Option<String>,
}

impl WireBody for SetEnd {
    const MAX_BYTES: usize = 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// Refuse to end the day that somebody else chose when nobody was shown it.
async fn known(
    conn: &mut SqliteConnection,
    me: &str,
    about: &Facts,
    known: Option<&str>,
) -> Res<()> {
    let Some(end) = ends::waiting_in(conn, &about.target).await? else {
        return Ok(());
    };
    if end.actor.as_deref() == Some(me) || known == Some(end.end_at.as_str()) {
        return Ok(());
    }
    let title = &about.title;
    let by = name_of(conn, &end).await?;
    let message = match &by {
        Some(name) => format!("{name} chose the day on which “{title}” goes offline. Look at it before you change it."),
        None => format!("The day on which “{title}” goes offline is chosen already. Look at it before you change it."),
    };
    Err(Fail::Body(
        StatusCode::CONFLICT,
        Box::new(json!({
            "error": "look_first", "id": about.target.id, "title": title, "by": by,
            "end": end.end_at, "message": message,
        })),
    ))
}

async fn set(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Subject(target): Subject,
    Wire(input): Wire<SetEnd>,
) -> Res<Json<Value>> {
    let user = require_publisher(user)?;
    let me = user.0.user_id.as_str();
    let mut tx = user.begin(&state.pool).await?;
    let (_, about) = Facts::draft(&mut tx, &target).await?;
    known(&mut tx, me, &about, input.known.as_deref()).await?;
    let past = if approvals::binds(&mut tx, &target, &about.site).await? {
        let action = target.event("end");
        bypass.admit(&mut tx, &user, &target.id, &action).await?;
        Past::Bypassed
    } else {
        Past::Nothing
    };
    let ip = ip.to_string();
    let actor = Actor::of(&user, &ip);
    choose_in(&mut tx, &state, actor, me, &about, &input.end_at, past).await?;
    let view = view(&mut tx, me, &target).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(Json(view))
}

async fn still_to_come(conn: &mut SqliteConnection, end_at: &str) -> Res<(String, i64)> {
    let moment = moment_of(conn, end_at).await?;
    moment.ok_or_else(|| Fail::field("endAt", "Choose a time that is still to come."))
}

/// Choose the day, for whoever may. `backer` answers for it when it comes.
async fn choose_in(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    backer: &str,
    about: &Facts,
    end_at: &str,
    past: Past,
) -> Res<()> {
    let target = &about.target;
    let (end_at, due_at) = still_to_come(conn, end_at).await?;
    if about.collection.is_some() && target.kind == gesso_core::content::TargetKind::Page {
        return Err(
            ApiError::unprocessable("A page template does not go offline by itself.").into(),
        );
    }
    check_unused(conn, target).await?;
    gesso_db::brand::home::check_free_in(conn, &target.id).await?;
    let now = standing::of(conn, target).await?.unwrap_or_default();
    let starts = schedules::due_in(conn, target).await?;
    if !now.public && starts.is_none_or(|starts| starts >= due_at) {
        let message = match starts {
            Some(_) => "It goes online after that. Choose a later time.",
            None => "Visitors do not see this yet. Publish or schedule it first.",
        };
        return Err(Fail::field("endAt", message));
    }
    let replaced = ends::cancel_in(conn, target).await?;
    ends::set_in(conn, target, backer, (&end_at, due_at), past).await?;
    let event = target.event("end.plan");
    let id = Some(target.id.as_str());
    let (by, ip) = (Some(actor.user), actor.ip);
    audit::record(&mut *conn, &event, by, id, ip, Some(&end_at)).await?;
    let zone = gesso_db::sites::zone_in(conn, &about.site).await?;
    let why = format!("It is now set for {}.", notify::readable(&end_at, &zone));
    tell_cancelled(conn, state, about, replaced, actor.user, &why).await?;
    Ok(())
}

impl AtOnce for SetEnd {
    const NEEDS: Permission = Permission::Publish;

    async fn is_inside(
        &self,
        conn: &mut SqliteConnection,
        on: On<'_>,
        reach: &Reach,
    ) -> Result<bool, DbError> {
        match find_in(conn, on.target).await? {
            Some(target) => own_roles::has_in(conn, reach, &target).await,
            None => Ok(false),
        }
    }

    async fn check(&self, conn: &mut SqliteConnection, on: On<'_>, user: &AuthUser) -> Res<()> {
        still_to_come(conn, &self.end_at).await?;
        let target = find_in(conn, on.target).await?;
        let about = Facts::of(conn, &target.ok_or_else(ApiError::not_found)?).await?;
        known(conn, &user.0.user_id, &about, self.known.as_deref()).await
    }

    /// The day of somebody else that comes in between is not what the request
    /// was shown with, and neither is a page that went offline. A day that is
    /// over cannot be chosen any more.
    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let Some(target) = find_in(conn, on.target).await? else {
            return Ok(None);
        };
        let about = Facts::of(conn, &target).await?;
        if about.site != on.site || moment_of(conn, &self.end_at).await?.is_none() {
            return Ok(None);
        }
        let end = ends::waiting_in(conn, &target).await?;
        let now = standing::of(conn, &target).await?.unwrap_or_default();
        let starts = schedules::due_in(conn, &target).await?;
        let title = format!("Take \"{}\" offline on a day", about.title);
        let shown = json!({ "goesOffline": end.map(|end| end.end_at) });
        Ok(Some(
            Face::new(title, shown).on(json!([now.public, starts])),
        ))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        state: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        let target = find_in(conn, on.target).await?;
        let (_, about) = Facts::draft(conn, &target.ok_or_else(ApiError::not_found)?).await?;
        let (end_at, past) = (&self.end_at, Past::Agreed);
        choose_in(conn, state, by.actor, by.backer, &about, end_at, past).await
    }
}

#[derive(Deserialize)]
struct Cancel {
    known: Option<String>,
}

async fn cancel(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    Query(query): Query<Cancel>,
) -> Res<StatusCode> {
    let user = require_publisher(user)?;
    let me = user.0.user_id.as_str();
    let mut tx = user.begin(&state.pool).await?;
    let about = Facts::of(&mut tx, &target).await?;
    known(&mut tx, me, &about, query.known.as_deref()).await?;
    if let Some(end) = ends::cancel_in(&mut tx, &target).await? {
        let (event, ip) = (target.event("end.cancel"), ip.to_string());
        let at = Some(end.end_at.as_str());
        audit::record(&mut *tx, &event, Some(me), Some(&target.id), Some(&ip), at).await?;
        tell_cancelled(&mut tx, &state, &about, Some(end), me, "").await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(StatusCode::NO_CONTENT)
}

/// Another day for `end`. Whoever chose the first one still answers for it.
pub(super) async fn shift(
    conn: &mut SqliteConnection,
    state: &AppState,
    target: &Target,
    end: End,
    (end_at, due_at): (&str, i64),
    (me, ip): (&str, &str),
) -> Result<(), DbError> {
    let about = Facts::of(conn, target).await?;
    let actor = end.actor.clone().unwrap_or_else(|| me.to_owned());
    // What somebody approved was the other day.
    let past = match end.bypass {
        true => Past::Bypassed,
        false => Past::Nothing,
    };
    ends::set_in(conn, target, &actor, (end_at, due_at), past).await?;
    let event = target.event("end.plan");
    let id = Some(target.id.as_str());
    audit::record(&mut *conn, &event, Some(me), id, Some(ip), Some(end_at)).await?;
    if actor != me {
        let zone = gesso_db::sites::zone_in(conn, &about.site).await?;
        let why = format!("It is now set for {}.", notify::readable(end_at, &zone));
        tell_cancelled(conn, state, &about, Some(end), me, &why).await?;
    }
    Ok(())
}

/// Tell whoever chose the day that somebody else ended that.
async fn tell_cancelled(
    conn: &mut SqliteConnection,
    state: &AppState,
    about: &Facts,
    end: Option<End>,
    me: &str,
    why: &str,
) -> Result<(), DbError> {
    let Some(end) = end else { return Ok(()) };
    let zone = gesso_db::sites::zone_in(conn, &about.site).await?;
    let when = notify::readable(&end.end_at, &zone);
    let detail = format!("It was set for {when}. {why}");
    tell(
        conn,
        state,
        about,
        &end,
        (Kind::EndCancelled, Some(me)),
        detail.trim_end(),
    )
    .await
}

async fn tell(
    conn: &mut SqliteConnection,
    state: &AppState,
    about: &Facts,
    end: &End,
    (kind, actor): (Kind, Option<&str>),
    detail: &str,
) -> Result<(), DbError> {
    let Some(owner) = &end.actor else {
        return Ok(());
    };
    let notice = Notice {
        kind,
        site: &about.site,
        title: &about.title,
        about: About::Draft {
            target: &about.target,
            thread: None,
        },
        actor,
        detail,
        quote: "",
    };
    notify::send(
        conn,
        state,
        &notice,
        To::People(std::slice::from_ref(owner)),
    )
    .await
}

/// Take everything off the site whose day has come, with one rebuild for all of
/// it. One that cannot be handled must not hold up the rest.
pub(super) async fn fire_due(state: &AppState, now: i64) -> Result<(), DbError> {
    let all = owe_if(state, false);
    let mut outcome = Ok(());
    for target in ends::due(&state.pool, now).await? {
        match fire(state, now, &target).await {
            Ok(Some(owed)) => {
                all.note();
                owed.waive();
            }
            Ok(None) => {}
            Err(err) => outcome = Err(err),
        }
    }
    all.pay().await;
    outcome
}

async fn fire(state: &AppState, now: i64, target: &Target) -> Result<Option<Owed>, DbError> {
    let mut tx = crate::host::switch::turn(state).await?;
    // Look again under the lock: somebody can have moved it.
    let end = ends::waiting_in(&mut tx, target).await?;
    let Some(end) = end.filter(|end| end.due_at <= now || end.reason.is_some()) else {
        return Ok(None);
    };
    let about = Facts::of(&mut tx, target).await?;
    let mut attempt = tx.begin().await?;
    let refused = go(&mut attempt, state, &about, &end, now).await?;
    if refused.is_some() {
        attempt.rollback().await?;
    } else {
        attempt.commit().await?;
    }
    ends::settle_in(&mut tx, target, &end, refused.as_deref()).await?;
    let zone = gesso_db::sites::zone_in(&mut tx, &about.site).await?;
    let when = notify::readable(&end.end_at, &zone);
    let (kind, detail) = match &refused {
        None => (Kind::EndDone, format!("It was set for {when}.")),
        Some(reason) => (
            Kind::EndFailed,
            format!("It was set for {when}, and this was in the way: {reason}"),
        ),
    };
    tell(&mut tx, state, &about, &end, (kind, None), &detail).await?;
    let owed = owe_if(state, refused.is_none());
    tx.commit().await?;
    crate::webhooks::wake(state);
    Ok(refused.is_none().then_some(owed))
}

/// Why it cannot go offline, or nothing once it is.
async fn go(
    conn: &mut SqliteConnection,
    state: &AppState,
    about: &Facts,
    end: &End,
    now: i64,
) -> Result<Option<String>, DbError> {
    let target = &about.target;
    let backed = schedules::is_backed(
        conn,
        end.actor.as_deref(),
        own_roles::About::Target(target),
        end.bypass,
        now,
    )
    .await?;
    let backed = backed && end.reason.is_none();
    let Some(actor) = end.actor.as_deref().filter(|_| backed) else {
        return Ok(Some(
            "The person who chose the day can no longer publish.".into(),
        ));
    };
    let now = standing::of(conn, target).await?.unwrap_or_default();
    if !now.public {
        return Ok(Some("Visitors did not see it.".into()));
    }
    if !end.bypass && !end.agreed && approvals::binds(conn, target, &about.site).await? {
        return Ok(Some("Somebody has to approve it first.".into()));
    }
    match check_unused(conn, target).await {
        Ok(()) => {}
        Err(Fail::Body(_, body)) => {
            let message = body["message"].as_str();
            return Ok(Some(message.unwrap_or("It is still in use.").to_owned()));
        }
        Err(_) => return Ok(Some("It is still in use.".into())),
    }
    // It can come back by itself, like something for one season.
    let actor = Actor {
        user: actor,
        ip: None,
    };
    match take_down_but(conn, state, actor, target, true).await {
        Ok(()) => Ok(None),
        Err(DbError::Refused { message, .. }) => Ok(Some(message)),
        // It will not go away by trying again.
        Err(DbError::Brand(lock)) => Ok(Some(lock.message().to_owned())),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests;
