use super::seen::planned;
use super::{live_event, require_publisher, Along, Cleared, Shown};
use crate::alarm::Alarm;
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::notify::{self, About, Kind, Notice, To};
use crate::policy::Bypass;
use crate::subject::{Facts, Subject};
use crate::webhooks::Event;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::content::Target;
use gesso_core::roles::Permission;
use gesso_db::published::{self, Approval};
use gesso_db::schedules::Outcome;
use gesso_db::targets::Doc;
use gesso_db::{approvals, audit, own_roles, schedules, DbError};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use std::time::Duration;

pub(super) fn routes() -> Router<AppState> {
    let schedule = get(read).post(set).delete(cancel);
    Router::new()
        .route("/pages/{id}/schedule", schedule.clone())
        .route("/items/{id}/schedule", schedule)
}

async fn read(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Subject(target): Subject,
) -> Res<Json<Value>> {
    let Extension(user) = user.ok_or_else(ApiError::unauthorized)?;
    let schedule = schedules::status(&state.pool, &target).await?;
    let reason = schedules::reason(&state.pool, &target).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let with = schedules::together_in(&mut conn, &target, &user.0.reach()).await?;
    let planned = planned(&mut conn, &user.0.user_id, &target).await?;
    Ok(Json(match schedule {
        Some((publish_at, status)) => {
            let mut plan = json!({ "publish_at": publish_at, "status": status, "reason": reason });
            if let Some(now) = planned {
                plan["by"] = json!(now.by);
                plan["you"] = json!(now.you);
                plan["current"] = json!(now.current);
            }
            beside(plan, &with)
        }
        None => Value::Null,
    }))
}

/// Refuse to move the plan of one draft out of a release: all of that goes
/// online at one moment.
pub(super) async fn not_in_release(conn: &mut SqliteConnection, target: &Target) -> Res<()> {
    let Some((id, name)) = schedules::release_in(conn, target).await? else {
        return Ok(());
    };
    let body = json!({
        "error": "in_release",
        "release": id,
        "message": format!("This goes online with the release “{name}”. Change the date there."),
    });
    Err(Fail::Body(StatusCode::CONFLICT, Box::new(body)))
}

/// The plan of a draft, with what waits for the same moment if there is any.
fn beside(mut plan: Value, with: &[schedules::Together]) -> Value {
    if !with.is_empty() {
        plan["with"] = json!(with);
    }
    plan
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetSchedule {
    revision: String,
    publish_at: String,
    /// What the checks of this draft said, as they name it.
    seen: Option<String>,
    /// Drafts of the same site to publish at the same time.
    #[serde(default)]
    with: Vec<Along>,
    /// Put the page, or the page that lists an item, at the end of the menu,
    /// where it shows once it is live.
    #[serde(default)]
    menu: bool,
    /// Lead to the other languages from the header. A link shows once something
    /// is online in that language.
    #[serde(default)]
    languages: bool,
}

impl WireBody for SetSchedule {
    const MAX_BYTES: usize = 16 * 1024;

    fn validate(&self) -> Res<()> {
        match self.with.len() > super::MAX_WITH {
            true => Err(super::too_many()),
            false => Ok(()),
        }
    }
}

/// A moment as somebody sent it, `2030-01-02T03:04:05Z`, in the form that plans
/// keep and in milliseconds. Nothing when it is none, or over.
pub(crate) async fn moment_of(
    conn: &mut SqliteConnection,
    text: &str,
) -> Result<Option<(String, i64)>, DbError> {
    let at = match text.len() {
        20 if text.ends_with('Z') => format!("{}.000Z", text.trim_end_matches('Z')),
        24 => text.to_owned(),
        _ => return Ok(None),
    };
    // The canonical round-trip rejects malformed dates and explicit offsets.
    let due: Option<i64> = sqlx::query_scalar(
        "SELECT CASE WHEN strftime('%Y-%m-%dT%H:%M:%fZ', ?1, '+0 seconds') = ?1
         THEN unixepoch(?1) * 1000 + CAST(substr(?1, 21, 3) AS INTEGER) END",
    )
    .bind(&at)
    .fetch_one(conn)
    .await?;
    let due = due.filter(|due| *due > gesso_db::now_ms());
    Ok(due.map(|due| (at, due)))
}

async fn set(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Subject(target): Subject,
    Wire(input): Wire<SetSchedule>,
) -> Res<Json<Value>> {
    let user = require_publisher(user)?;
    let reach = user.0.reach();
    if (input.menu || input.languages) && reach.is_limited() {
        return Err(ApiError::outside().into());
    }
    let mut tx = user.begin(&state.pool).await?;
    let (_, due_at) = moment_of(&mut tx, &input.publish_at)
        .await?
        .ok_or_else(|| ApiError::unprocessable("enter a valid future UTC publish time"))?;
    let (doc, about) = Facts::draft(&mut tx, &target).await?;
    if approvals::doc_revision(&doc) != input.revision {
        return Err(ApiError::conflict("Draft changed. Reload before scheduling.").into());
    }
    not_in_release(&mut tx, &target).await?;
    let together = schedules::together_in(&mut tx, &target, &reach).await?;
    let ip = ip.to_string();
    let plan = Plan {
        state: &state,
        user: &user,
        bypass: &bypass,
        ip: &ip,
        due_at,
    };
    for other in input.with.iter().filter(|other| other.id() != target.id) {
        let moves = together.iter().any(|known| known.id == other.id());
        plan.with(&mut tx, &about.site, other, moves).await?;
    }
    plan.set(&mut tx, &about, &doc, input.seen.as_deref())
        .await?;
    // Whoever schedules a draft has it open.
    gesso_db::pending::read_in(&mut tx, &target).await?;
    let actor = Actor {
        user: &user.0.user_id,
        ip: Some(&ip),
    };
    if input.menu {
        super::menu_too(&mut tx, &user, &bypass, actor, &about).await?;
    }
    if input.languages {
        super::languages_too(&mut tx, &user, &bypass, actor, &about.site).await?;
    }
    let with = schedules::together_in(&mut tx, &target, &reach).await?;
    let standing = gesso_db::standing::of(&mut tx, &target).await?;
    let owed = super::owe_if(&state, input.menu || input.languages);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    owed.pay().await;
    let publish_at = standing.as_ref().and_then(|now| now.goes_live_at.clone());
    let plan = json!({ "publish_at": publish_at, "status": "pending", "standing": standing });
    Ok(Json(beside(plan, &with)))
}

/// A moment that somebody chose for one or more drafts.
struct Plan<'a> {
    state: &'a AppState,
    user: &'a AuthUser,
    bypass: &'a Bypass,
    ip: &'a str,
    due_at: i64,
}

impl Plan<'_> {
    /// Schedule a draft that goes out together with another, unless it is online
    /// by then anyway. `moves` when both had the same moment before.
    async fn with(
        &self,
        conn: &mut SqliteConnection,
        site: &str,
        along: &Along,
        moves: bool,
    ) -> Res<()> {
        let id = along.id();
        let unknown = || Fail::field("with", "Something to publish with it is gone.");
        let target = gesso_db::targets::find_in(conn, id)
            .await?
            .ok_or_else(unknown)?;
        if !own_roles::has_in(conn, &self.user.0.reach(), &target).await? {
            return Err(ApiError::outside().into());
        }
        let (doc, about) = match Facts::draft(conn, &target).await {
            Err(DbError::NotFound) => return Err(unknown()),
            found => found?,
        };
        if about.site != site {
            return Err(unknown());
        }
        not_in_release(conn, &target).await?;
        let sooner = schedules::due_in(conn, &target).await?;
        if gesso_db::standing::settled_in(conn, &target).await?
            || sooner.is_some_and(|due_at| due_at <= self.due_at && !moves)
        {
            return Ok(());
        }
        self.set(conn, &about, &doc, along.seen())
            .await
            .map_err(|fail| super::named(fail, id, &about.title))
    }

    async fn set(
        &self,
        conn: &mut SqliteConnection,
        about: &Facts,
        doc: &Doc,
        seen: Option<&str>,
    ) -> Res<()> {
        let target = &about.target;
        let Self {
            state,
            user,
            bypass,
            due_at,
            ..
        } = *self;
        let shown = Shown { user, about, seen };
        // An entry of head office can hold fields that are free here.
        if matches!(doc, Doc::Page(_)) {
            gesso_db::brand::home::check_free_in(conn, &target.id).await?;
        }
        published::check_ready(conn, doc).await?;
        // An item does not go online before the day it names.
        let named = match doc {
            Doc::Item { item, .. } => item.planned_date(),
            Doc::Page(_) => None,
        };
        let due_at = named.map_or(due_at, |named| named.max(due_at));
        let admitted = shown.admit(conn, bypass, "schedule").await?;
        let actor = Actor {
            user: &user.0.user_id,
            ip: Some(self.ip),
        };
        Ok(plan_in(conn, state, actor, target, admitted, due_at).await?)
    }
}

/// Publish a draft at `due`, instead of any moment that was chosen before. The
/// caller has checked that it can go out.
pub(crate) async fn plan_in(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    target: &Target,
    (approval, _): (Approval, Cleared),
    due: i64,
) -> Result<(), DbError> {
    let about = &Facts::of(conn, target).await?;
    let publish_at = &schedules::moment(due);
    let (actor, ip) = (actor.user, actor.ip);
    let replaced = schedules::cancel_in(conn, target).await?;
    match approval {
        Approval::Required => {
            schedules::set_in(conn, target, actor, publish_at, due).await?;
        }
        Approval::Bypassed => {
            schedules::set_bypassed_in(conn, target, actor, publish_at, due).await?;
        }
    }
    // Moving your own schedule is not a cancellation.
    if replaced
        .as_ref()
        .is_some_and(|old| old.actor.as_deref() != Some(actor))
    {
        let zone = gesso_db::sites::zone_in(conn, &about.site).await?;
        let why = format!("It is now set for {}.", notify::readable(publish_at, &zone));
        notify::schedule_cancelled(conn, state, about, replaced, (actor, ip), &why).await?;
    }
    audit::record(
        &mut *conn,
        &target.event("schedule"),
        Some(actor),
        Some(&target.id),
        ip,
        Some(publish_at),
    )
    .await?;
    let event = Event::Named {
        name: "schedule.created",
        data: about.data_with(json!({ "publishAt": publish_at })),
    };
    crate::webhooks::queue_in(conn, &event).await?;
    Ok(())
}

#[derive(Deserialize)]
struct Cancel {
    /// Also what was planned together with it.
    #[serde(default)]
    with: bool,
}

async fn cancel(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    Query(Cancel { with }): Query<Cancel>,
) -> Res<StatusCode> {
    let user = require_publisher(user)?;
    let mut tx = user.begin(&state.pool).await?;
    let mut all = Vec::new();
    if with {
        for other in schedules::together_in(&mut tx, &target, &user.0.reach()).await? {
            all.extend(gesso_db::targets::find_in(&mut tx, &other.id).await?);
        }
    }
    all.push(target);
    let actor = (user.0.user_id.as_str(), Some(&*ip.to_string()));
    for target in &all {
        not_in_release(&mut tx, target).await?;
        let (_, about) = Facts::draft(&mut tx, target).await?;
        let schedule = schedules::cancel_in(&mut tx, target).await?;
        notify::schedule_cancelled(&mut tx, &state, &about, schedule, actor, "").await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(StatusCode::NO_CONTENT)
}

/// Where something is written that happens later.
const CLOCKED: &[&str] = &[
    "schedules",
    "end_dates",
    "releases",
    "location_changes",
    "location_offers",
];

pub(crate) async fn run(state: AppState) {
    let mut alarm = Alarm::new(&state.pool, CLOCKED);
    // A copy of the demo is over by then, nobody else writes to it, and
    // hundreds of them would look at the same moment.
    if state.config.sandbox() {
        alarm = alarm.looking_every(Duration::from_secs(3600));
    }
    loop {
        state.switch.writable().await;
        let fired = fire_due(&state, gesso_db::now_ms()).await;
        match fired.and(next_due(&state).await) {
            Ok(due) => alarm.wait(due).await,
            Err(error) => {
                tracing::error!(%error, "scheduled publishing failed");
                alarm.rest().await;
            }
        }
    }
}

async fn next_due(state: &AppState) -> Result<Option<i64>, DbError> {
    let planned = next_planned(state).await?;
    let places = of_locations(state).await?;
    Ok([planned, places].into_iter().flatten().min())
}

/// When a plan, an end or a release is due next.
async fn next_planned(state: &AppState) -> Result<Option<i64>, DbError> {
    let starts = schedules::next_due(&state.pool).await?;
    let ends = gesso_db::ends::next_due(&state.pool).await?;
    let releases = gesso_db::releases::next_due(&state.pool).await?;
    Ok([starts, ends, releases].into_iter().flatten().min())
}

/// Do what was due while the server was off, before visitors get an answer: a
/// page that ended in that time is not shown again. Waits for the new site as
/// long as it takes.
pub(super) async fn make_up(state: &AppState) {
    // Another server has the site now, or it is about to.
    if state.switch.now().read_only() {
        return;
    }
    let now = gesso_db::now_ms();
    let done = async {
        if next_planned(state).await?.is_none_or(|due| due > now) {
            return Ok(());
        }
        tracing::info!("something was due while the server was off");
        let fired = fire_due(state, now).await;
        super::jobs::answered(state).await;
        fired
    };
    if let Err(error) = done.await {
        tracing::error!(%error, "scheduled publishing failed");
    }
}

/// When a change for locations begins or ends somewhere. The last rebuild knows
/// it. Before the first one, whatever waits for its time asks for one.
async fn of_locations(state: &AppState) -> Result<Option<i64>, DbError> {
    if let Some(due) = state.rebuild.due() {
        return Ok(due);
    }
    let waits = gesso_db::locations::waits(&state.pool).await?;
    if !waits {
        state.rebuild.set_due(None);
    }
    Ok(waits.then(gesso_db::now_ms))
}

/// Publish what is due and take down what ends, then pass on every outcome that nobody heard about:
/// those of this run, of an edit that made a schedule stale, and of a run that
/// was cut short.
pub(crate) async fn fire_due(state: &AppState, now: i64) -> Result<(), DbError> {
    let owed = super::owe_if(state, false);
    if of_locations(state).await?.is_some_and(|due| due <= now) {
        owed.note();
        state.rebuild.set_due(None);
    }
    let open = || !state.switch.now().read_only();
    let mut ran = schedules::run_due_while(&state.pool, now, open, || owed.note()).await;
    // An outcome that cannot be passed on must not hold up the rest.
    for outcome in schedules::unreported(&state.pool).await? {
        match report(state, &outcome).await {
            Ok(()) if outcome.status == "published" => owed.note(),
            Ok(()) => {}
            Err(err) => ran = Err(err),
        }
    }
    owed.pay().await;
    // Releases go first: one of them can bring back what ends on the same day.
    let released = super::releases::fire_due(state, now).await;
    ran.and(released)
        .and(super::ends::fire_due(state, now).await)
}

/// What the draft says since it was planned, and who wrote that. It is not
/// online, and whoever planned it would think that it is.
async fn written_later(
    conn: &mut SqliteConnection,
    target: &Target,
    reader: Option<&str>,
) -> Result<String, DbError> {
    let (mut own, mut others) = (false, Vec::new());
    for who in gesso_db::pending::authors_in(conn, target).await? {
        let name = match who.agent.is_empty() {
            true if Some(who.user_id.as_str()) == reader => {
                own = true;
                continue;
            }
            true => notify::name_of(conn, &who.user_id).await?,
            false => Some(who.agent),
        };
        let name = name.unwrap_or_else(|| "a former member".into());
        if !others.contains(&name) {
            others.push(name);
        }
    }
    let who = others.join(", ");
    Ok(match (own, others.is_empty()) {
        (true, true) => "What you changed after that is not online yet.".into(),
        (true, false) => format!("What you and {who} changed after that is not online yet."),
        (false, false) => format!("What {who} changed after that is not online yet."),
        (false, true) => String::new(),
    })
}

async fn report(state: &AppState, outcome: &Outcome) -> Result<(), DbError> {
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    if !schedules::mark_reported(&mut tx, outcome).await? {
        return Ok(());
    }
    let target = &outcome.target;
    let about = Facts::of(&mut tx, target).await?;
    let zone = gesso_db::sites::zone_in(&mut tx, &about.site).await?;
    let when = notify::readable(&outcome.publish_at, &zone);
    let mut cause = None;
    let (kind, event, detail) = if outcome.status == "published" {
        let event = live_event(&mut tx, &about, None).await?;
        let why = written_later(&mut tx, target, outcome.actor.as_deref()).await?;
        let detail = if why.is_empty() {
            format!("It was set for {when}.")
        } else {
            format!("It was set for {when}. {why}")
        };
        (Kind::SchedulePublished, event, detail)
    } else {
        let stale = outcome.status == "stale";
        let (kind, name) = if stale {
            // Without a reason an edit ended it, and somebody made that edit.
            if outcome.reason.is_none() {
                cause = approvals::last_editor(&mut tx, target).await?;
            }
            (Kind::ScheduleStale, "schedule.stale")
        } else {
            (Kind::ScheduleFailed, "schedule.failed")
        };
        let reason = outcome.reason.as_deref().unwrap_or(if stale {
            "the draft changed after it was scheduled"
        } else {
            "the draft cannot be published"
        });
        audit::record(
            &mut *tx,
            &target.event(name),
            cause.as_deref(),
            Some(&target.id),
            None,
            Some(reason),
        )
        .await?;
        let more = json!({ "publishAt": outcome.publish_at, "reason": reason });
        let data = about.data_with(more);
        // What refused it can have said why in a whole sentence.
        let detail = match reason.ends_with('.') {
            true => format!("It was set for {when}, and this was in the way: {reason}"),
            false => format!("It was set for {when}, but {reason}."),
        };
        (kind, Event::Named { name, data }, detail)
    };
    crate::webhooks::queue_in(&mut tx, &event).await?;
    // An edit of their own still ended the schedule, so tell them too.
    let setter = outcome.actor.as_ref();
    let actor = cause
        .as_deref()
        .filter(|cause| setter.is_none_or(|setter| cause != setter));
    // Somebody has to know that it does not go online: when whoever set it
    // has left, that is for the owners.
    let to = match setter {
        Some(setter) => To::People(std::slice::from_ref(setter)),
        None => To::Holding(Permission::ManageTeam, &[]),
    };
    let notice = Notice {
        kind,
        site: &about.site,
        title: &about.title,
        about: About::Draft {
            target,
            thread: None,
        },
        actor,
        detail: &detail,
        quote: "",
    };
    notify::send(&mut tx, state, &notice, to).await?;
    tx.commit().await?;
    crate::webhooks::wake(state);
    Ok(())
}
