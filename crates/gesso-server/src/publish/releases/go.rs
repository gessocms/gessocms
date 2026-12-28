//! Everything of a release goes online in one step, now or at its moment, and
//! comes back in one step. All of it or none of it: visitors never see half.

use super::super::schedule::{self, moment_of};
use super::super::{
    go_live_held, live_event, named, owe, owe_if, take_down_but, Cleared, Owed, Shown,
};
use super::{changes, note, reader, release_of, view, View};
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::notify::{self, About, Kind, Notice, To};
use crate::policy::Bypass;
use crate::subject::Facts;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use gesso_core::content::{Item, Target, TargetKind};
use gesso_core::roles::Permission;
use gesso_db::own_roles::About as Of;
use gesso_db::published::{self, Approval};
use gesso_db::releases::{self, Entry, Release};
use gesso_db::schedules::{self, Plan};
use gesso_db::{approvals, audit, items, pending, standing, users, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{Connection, SqliteConnection};
use std::collections::BTreeSet;

/// An entry as somebody saw it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Seen {
    pub id: String,
    pub seen: String,
}

/// Refuse when something came in or went out since.
pub(super) fn same(held: &[Entry], seen: &[Seen]) -> Res<()> {
    let now: BTreeSet<&str> = held.iter().map(|entry| entry.id.as_str()).collect();
    let then: BTreeSet<&str> = seen.iter().map(|one| one.id.as_str()).collect();
    if now == then {
        return Ok(());
    }
    Err(Fail::Body(
        StatusCode::CONFLICT,
        Box::new(json!({
            "error": "moved",
            "what": "release",
            "message": "What is in this release changed in the meantime. Look at it again.",
        })),
    ))
}

pub(super) fn missing(entry: &Entry) -> Fail {
    let (title, kind) = (&entry.title, super::kind_of(entry));
    let message = format!("The {kind} “{title}” is gone. Take it out of the release.");
    let body = json!({ "error": "release", "message": message, "id": entry.target_id });
    Fail::Body(StatusCode::UNPROCESSABLE_ENTITY, Box::new(body))
}

/// How one entry goes online.
enum How {
    /// Somebody published it by itself already.
    Not,
    Draft(Target, (Approval, Cleared)),
    Plan(Target, Box<Plan>),
    Change,
}

struct Job {
    entry: Entry,
    how: How,
}

/// Why something of a release is in the way.
#[derive(Debug, Serialize)]
struct Problem {
    /// The page, the item or the change.
    id: String,
    title: String,
    message: String,
}

/// Who does it, and until which moment an item may name a later day.
#[derive(Clone, Copy)]
struct Run<'a> {
    state: &'a AppState,
    actor: Actor<'a>,
    site: &'a str,
    until: i64,
}

/// A refusal as a sentence. What is wrong with the server goes on as it is.
fn sentence(fail: Fail) -> Res<String> {
    let (status, body) = fail.body();
    if status.is_server_error() {
        return Err(Fail::Body(status, Box::new(body)));
    }
    let message = body["message"].as_str().unwrap_or("It cannot go online.");
    Ok(message.to_owned())
}

fn refusal(problems: &[Problem]) -> Fail {
    let first = problems.first();
    let message = first.map_or_else(String::new, |first| {
        format!("“{}” is in the way. {}", first.title, first.message)
    });
    let body = json!({ "error": "release", "message": message, "problems": problems });
    Fail::Body(StatusCode::UNPROCESSABLE_ENTITY, Box::new(body))
}

impl Run<'_> {
    /// Put everything online. One thing can need another: a page a shared part,
    /// or an address that a second page gives up. So what is refused is tried
    /// again after the others, as long as that helps.
    async fn all(&self, conn: &mut SqliteConnection, jobs: &[Job]) -> Res<Vec<Problem>> {
        let mut left: Vec<&Job> = jobs.iter().collect();
        loop {
            let (before, mut refused) = (left.len(), Vec::new());
            let mut problems = Vec::new();
            for job in left {
                let mut attempt = conn.begin().await.map_err(DbError::from)?;
                match self.one(&mut attempt, job).await {
                    Ok(()) => attempt.commit().await.map_err(DbError::from)?,
                    Err(fail) => {
                        attempt.rollback().await.map_err(DbError::from)?;
                        problems.push(Problem {
                            id: job.entry.target_id.clone(),
                            title: job.entry.title.clone(),
                            message: sentence(fail)?,
                        });
                        refused.push(job);
                    }
                }
            }
            if refused.is_empty() || refused.len() == before {
                return Ok(problems);
            }
            left = refused;
        }
    }

    async fn one(&self, conn: &mut SqliteConnection, job: &Job) -> Res<()> {
        let id = job.entry.id.as_str();
        match &job.how {
            How::Not => Ok(()),
            How::Change => {
                let (version, undo) =
                    changes::apply_in(conn, self.state, self.actor, self.site, &job.entry).await?;
                Ok(releases::went_in(conn, id, version.as_deref(), true, Some(&undo)).await?)
            }
            How::Draft(target, admitted) => {
                self.not_later(conn, target).await?;
                let public = is_public(conn, target).await?;
                let version = go_live_held(conn, self.state, self.actor, target, *admitted, None);
                let version = version.await?;
                pending::read_in(conn, target).await?;
                Ok(releases::went_in(conn, id, version.as_deref(), public, None).await?)
            }
            How::Plan(target, plan) => {
                let public = is_public(conn, target).await?;
                let before = match target.kind {
                    TargetKind::Item => items::get_in(conn, &target.id).await?,
                    TargetKind::Page => None,
                };
                let version = published::publish_plan_in(conn, target, plan).await?;
                let (event, me) = (target.event("publish"), Some(self.actor.user));
                let detail = Some("scheduled");
                audit::record(&mut *conn, &event, me, Some(&target.id), None, detail).await?;
                schedules::cancel_in(conn, target).await?;
                let about = Facts::of(conn, target).await?;
                let event = live_event(conn, &about, before.as_ref()).await?;
                crate::webhooks::queue_in(conn, &event).await?;
                Ok(releases::went_in(conn, id, Some(&version), public, None).await?)
            }
        }
    }

    /// An item does not go online before the day it names.
    async fn not_later(&self, conn: &mut SqliteConnection, target: &Target) -> Res<()> {
        if target.kind == TargetKind::Page {
            return Ok(());
        }
        let item = items::get_in(conn, &target.id).await?;
        let day = item.as_ref().and_then(Item::planned_date);
        if day.is_some_and(|day| day > self.until) {
            let message = "Its date is later than the release. Change the date, or take it out.";
            return Err(ApiError::unprocessable(message).into());
        }
        Ok(())
    }
}

async fn is_public(conn: &mut SqliteConnection, target: &Target) -> Result<bool, DbError> {
    Ok(standing::of(conn, target)
        .await?
        .is_some_and(|now| now.public))
}

/// Everything in the release that somebody wants online, once it is what they
/// saw and has the approval it needs. True when an owner went past that for a
/// change without a draft.
async fn admit(
    conn: &mut SqliteConnection,
    user: &AuthUser,
    bypass: &Bypass,
    release: &Release,
    seen: &[Seen],
    verb: &str,
) -> Res<(Vec<Job>, bool)> {
    let held = releases::entries_in(conn, &release.id).await?;
    if held.is_empty() {
        return Err(ApiError::unprocessable("Put something into the release first.").into());
    }
    same(&held, seen)?;
    let waits = approvals::required(conn, &release.site_id).await? && release.review != "approved";
    let mut jobs = Vec::with_capacity(held.len());
    let mut past = false;
    for entry in held {
        let Some(target) = entry.draft() else {
            user.require(changes::permission(&entry))?;
            if waits {
                bypass.admit(conn, user, &release.id, &entry.kind).await?;
                past = true;
            }
            jobs.push(Job {
                entry,
                how: How::Change,
            });
            continue;
        };
        let about = match Facts::draft(conn, &target).await {
            Err(DbError::NotFound) => return Err(missing(&entry)),
            found => found?.1,
        };
        if standing::settled_in(conn, &target).await? {
            jobs.push(Job {
                entry,
                how: How::Not,
            });
            continue;
        }
        let token = seen.iter().find(|one| one.id == entry.id);
        let shown = Shown {
            user,
            about: &about,
            seen: token.map(|one| one.seen.as_str()),
        };
        let admitted = (shown.admit(conn, bypass, verb).await)
            .map_err(|fail| named(fail, &target.id, &about.title))?;
        jobs.push(Job {
            entry: Entry {
                title: about.title,
                ..entry
            },
            how: How::Draft(target, admitted),
        });
    }
    Ok((jobs, past))
}

fn publisher(user: Option<Extension<AuthUser>>) -> Result<AuthUser, ApiError> {
    let user = reader(user)?;
    user.require(Permission::Publish)?;
    Ok(user)
}

/// A release that is not online yet.
async fn waiting(conn: &mut SqliteConnection, id: &str) -> Res<Release> {
    let release = release_of(conn, id).await?;
    match release.state.as_str() {
        "open" | "planned" => Ok(release),
        _ => Err(ApiError::conflict("This release is online already.").into()),
    }
}

/// Do all of it and take it back at once, to say what would be in the way.
pub(super) async fn check(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let user = publisher(user)?;
    let mut tx = user.begin(&state.pool).await?;
    let release = waiting(&mut tx, &id).await?;
    releases::unplan_in(&mut tx, &id, None).await?;
    let mut jobs = Vec::new();
    let mut problems = Vec::new();
    for entry in releases::entries_in(&mut tx, &id).await? {
        let how = match entry.draft() {
            None => How::Change,
            Some(target) => match Facts::draft(&mut tx, &target).await {
                Err(DbError::NotFound) => {
                    problems.push(Problem {
                        message: sentence(missing(&entry))?,
                        id: entry.target_id,
                        title: entry.title,
                    });
                    continue;
                }
                Err(err) => return Err(err.into()),
                Ok(_) if standing::settled_in(&mut tx, &target).await? => How::Not,
                // The approval is on the screen beside each of them.
                Ok(_) => How::Draft(target, (Approval::Bypassed, Cleared::own())),
            },
        };
        jobs.push(Job { entry, how });
    }
    let run = Run {
        state: &state,
        actor: Actor {
            user: &user.0.user_id,
            ip: None,
        },
        site: &release.site_id,
        until: release.due_at.unwrap_or_else(gesso_db::now_ms),
    };
    problems.extend(run.all(&mut tx, &jobs).await?);
    tx.rollback().await.map_err(DbError::from)?;
    Ok(Json(json!({ "problems": problems })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Publish {
    seen: Vec<Seen>,
}

impl WireBody for Publish {
    const MAX_BYTES: usize = 64 * 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

pub(super) async fn publish(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ip: ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
    Wire(input): Wire<Publish>,
) -> Res<Json<Value>> {
    let user = publisher(user)?;
    publish_as(state, user, ip, bypass, id, input.seen).await
}

/// The same for whoever may publish and has not opened the release, like a key.
pub(crate) async fn publish_as(
    state: AppState,
    user: AuthUser,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    id: String,
    seen: Vec<Seen>,
) -> Res<Json<Value>> {
    user.require(Permission::Publish)?;
    let (me, ip) = (user.0.user_id.as_str(), ip.to_string());
    let mut tx = user.begin(&state.pool).await?;
    let release = waiting(&mut tx, &id).await?;
    let (jobs, _) = admit(&mut tx, &user, &bypass, &release, &seen, "publish").await?;
    // A plan of the whole release ends here, and none of its drafts keeps one.
    releases::unplan_in(&mut tx, &id, None).await?;
    let run = Run {
        state: &state,
        actor: Actor {
            user: me,
            ip: Some(&ip),
        },
        site: &release.site_id,
        until: gesso_db::now_ms(),
    };
    let problems = run.all(&mut tx, &jobs).await?;
    if !problems.is_empty() {
        return Err(refusal(&problems));
    }
    releases::published_in(&mut tx, &id, me).await?;
    note(&mut tx, "release.publish", (me, &ip), &release, "").await?;
    if release.state == "planned" {
        plan_ended(
            &mut tx,
            &state,
            &release,
            me,
            "The release was published early.",
        )
        .await?;
    }
    let release = release_of(&mut tx, &id).await?;
    let view = view(&mut tx, &user, release).await?;
    let owed = owe(&state);
    tx.commit().await.map_err(DbError::from)?;
    answer(&state, view, owed).await
}

/// What the screen shows after everybody can see it.
async fn answer(state: &AppState, view: View, owed: Owed) -> Res<Json<Value>> {
    crate::webhooks::wake(state);
    let (exported, error) = owed.pay_and_tell().await;
    let mut body = serde_json::to_value(view).map_err(DbError::from)?;
    body["staticExport"] = json!(exported);
    body["error"] = json!(error);
    Ok(Json(body))
}

/// Tell whoever planned the release that somebody else ended that.
pub(in crate::publish) async fn plan_moved(
    conn: &mut SqliteConnection,
    state: &AppState,
    release: &Release,
    at: &str,
    (me, ip): (&str, &str),
) -> Result<(), DbError> {
    note(conn, "release.plan", (me, ip), release, at).await?;
    if release.actor.as_deref() == Some(me) {
        return Ok(());
    }
    let zone = gesso_db::sites::zone_in(conn, &release.site_id).await?;
    let why = format!("It is now set for {}.", notify::readable(at, &zone));
    plan_ended(conn, state, release, me, &why).await
}

async fn plan_ended(
    conn: &mut SqliteConnection,
    state: &AppState,
    release: &Release,
    me: &str,
    why: &str,
) -> Result<(), DbError> {
    let Some(at) = &release.publish_at else {
        return Ok(());
    };
    let zone = gesso_db::sites::zone_in(conn, &release.site_id).await?;
    let detail = format!("It was set for {}. {why}", notify::readable(at, &zone));
    tell(
        conn,
        state,
        release,
        Kind::ReleaseCancelled,
        Some(me),
        detail.trim_end(),
    )
    .await
}

/// Tell whoever planned the release.
async fn tell(
    conn: &mut SqliteConnection,
    state: &AppState,
    release: &Release,
    kind: Kind,
    actor: Option<&str>,
    detail: &str,
) -> Result<(), DbError> {
    let Some(owner) = &release.actor else {
        return Ok(());
    };
    let notice = Notice {
        kind,
        site: &release.site_id,
        title: &release.name,
        about: About::Release(&release.id),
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SetPlan {
    publish_at: String,
    seen: Vec<Seen>,
}

impl WireBody for SetPlan {
    const MAX_BYTES: usize = 64 * 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// Everything goes online at this moment, as it is now.
pub(super) async fn plan(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
    Wire(input): Wire<SetPlan>,
) -> Res<Json<View>> {
    let user = publisher(user)?;
    let (me, ip) = (user.0.user_id.as_str(), ip.to_string());
    let mut tx = user.begin(&state.pool).await?;
    let (publish_at, due) = moment_of(&mut tx, &input.publish_at)
        .await?
        .ok_or_else(|| Fail::field("publishAt", "Choose a moment that is still to come."))?;
    let release = waiting(&mut tx, &id).await?;
    let (jobs, past) = admit(&mut tx, &user, &bypass, &release, &input.seen, "schedule").await?;
    releases::unplan_in(&mut tx, &id, None).await?;
    let actor = Actor {
        user: me,
        ip: Some(&ip),
    };
    let run = Run {
        state: &state,
        actor,
        site: &release.site_id,
        until: due,
    };
    // What would be refused then is refused now, while somebody is there.
    let mut trial = tx.begin().await.map_err(DbError::from)?;
    let problems = run.all(&mut trial, &jobs).await?;
    trial.rollback().await.map_err(DbError::from)?;
    if !problems.is_empty() {
        return Err(refusal(&problems));
    }
    for job in &jobs {
        if let How::Draft(target, admitted) = &job.how {
            schedule::plan_in(&mut tx, &state, actor, target, *admitted, due).await?;
            releases::hold_plan_in(&mut tx, &id, target).await?;
            pending::read_in(&mut tx, target).await?;
        }
    }
    releases::plan_in(&mut tx, &id, me, (&publish_at, due), past).await?;
    note(&mut tx, "release.plan", (me, &ip), &release, &publish_at).await?;
    if release.state == "planned" {
        let zone = gesso_db::sites::zone_in(&mut tx, &release.site_id).await?;
        let why = format!(
            "It is now set for {}.",
            notify::readable(&publish_at, &zone)
        );
        plan_ended(&mut tx, &state, &release, me, &why).await?;
    }
    let release = release_of(&mut tx, &id).await?;
    let view = view(&mut tx, &user, release).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(Json(view))
}

pub(super) async fn unplan(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<Json<View>> {
    let user = publisher(user)?;
    let me = user.0.user_id.as_str();
    let mut tx = user.begin(&state.pool).await?;
    let release = release_of(&mut tx, &id).await?;
    if release.state == "planned" {
        releases::unplan_in(&mut tx, &id, None).await?;
        let at = release.publish_at.clone().unwrap_or_default();
        note(
            &mut tx,
            "release.plan.cancel",
            (me, &ip.to_string()),
            &release,
            &at,
        )
        .await?;
        plan_ended(&mut tx, &state, &release, me, "").await?;
    }
    let release = release_of(&mut tx, &id).await?;
    let view = view(&mut tx, &user, release).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    Ok(Json(view))
}

/// Publish every release whose moment has come. One that cannot be handled must
/// not hold up the rest.
pub(crate) async fn fire_due(state: &AppState, now: i64) -> Result<(), DbError> {
    let mut outcome = Ok(());
    for id in releases::due(&state.pool, now).await? {
        match fire(state, now, &id).await {
            Ok(Some(owed)) => drop(owed.pay().await),
            Ok(None) => {}
            Err(err) => outcome = Err(err),
        }
    }
    outcome
}

async fn fire(state: &AppState, now: i64, id: &str) -> Result<Option<Owed>, DbError> {
    let mut tx = crate::host::switch::turn(state).await?;
    // Look again under the lock: somebody can have moved it.
    let release = releases::get_in(&mut tx, id).await?;
    let ripe = |r: &Release| {
        let come = r.due_at.is_some_and(|due| due <= now) || r.reason.is_some();
        r.state == "planned" && come
    };
    let Some(release) = release.filter(ripe) else {
        return Ok(None);
    };
    let mut attempt = tx.begin().await?;
    let refused = match fire_in(&mut attempt, state, &release, now).await {
        Ok(refused) => refused,
        // The database, and not the release, so try again.
        Err(fail) => {
            let (status, body) = fail.body();
            tracing::error!(%status, %body, "a planned release could not go online");
            return Err(DbError::Busy);
        }
    };
    if refused.is_some() {
        attempt.rollback().await?;
    } else {
        attempt.commit().await?;
    }
    let zone = gesso_db::sites::zone_in(&mut tx, &release.site_id).await?;
    let at = release.publish_at.clone().unwrap_or_default();
    let when = notify::readable(&at, &zone);
    let by = release.actor.clone().unwrap_or_default();
    let (kind, detail) = match &refused {
        None => {
            releases::published_in(&mut tx, id, &by).await?;
            (Kind::ReleasePublished, format!("It was set for {when}."))
        }
        Some(reason) => {
            releases::unplan_in(&mut tx, id, Some(reason)).await?;
            (
                Kind::ReleaseFailed,
                format!("It was set for {when}, and this was in the way: {reason}"),
            )
        }
    };
    let (event, detail_of) = match &refused {
        None => ("release.publish", "scheduled"),
        Some(reason) => ("release.failed", reason.as_str()),
    };
    let subject = format!("{}: {detail_of}", release.name);
    audit::record(
        &mut *tx,
        event,
        release.actor.as_deref(),
        Some(id),
        None,
        Some(&subject),
    )
    .await?;
    tell(&mut tx, state, &release, kind, None, &detail).await?;
    let owed = owe_if(state, refused.is_none());
    tx.commit().await?;
    crate::webhooks::wake(state);
    Ok(refused.is_none().then_some(owed))
}

/// Why it cannot go online, or nothing once it is.
async fn fire_in(
    conn: &mut SqliteConnection,
    state: &AppState,
    release: &Release,
    now: i64,
) -> Res<Option<String>> {
    let backed = schedules::is_backed(
        conn,
        release.actor.as_deref(),
        Of::Site,
        release.bypass,
        now,
    )
    .await?;
    let access = match &release.actor {
        _ if !backed || release.reason.is_some() => None,
        Some(id) => users::get(&mut *conn, id).await?.map(|user| user.access()),
        None => None,
    };
    let held = releases::entries_in(conn, &release.id).await?;
    let Some((actor, access)) = (release.actor.as_deref().zip(access))
        .filter(|(_, access)| access.can(Permission::Publish))
        .filter(|(_, access)| {
            let changes = held.iter().filter(|entry| entry.draft().is_none());
            changes
                .clone()
                .all(|entry| changes::allowed(entry, *access))
        })
    else {
        return Ok(Some(
            "The person who planned it can no longer publish.".into(),
        ));
    };
    let past = access.can(Permission::BypassApproval);
    let bound = approvals::required(conn, &release.site_id).await?;
    let mut jobs = Vec::with_capacity(held.len());
    for entry in held {
        let how = match entry.draft() {
            None if bound && release.review != "approved" && !(release.bypass && past) => {
                return Ok(Some(format!(
                    "Somebody has to approve “{}” first.",
                    entry.title
                )));
            }
            None => How::Change,
            Some(target) => match releases::plan_of_in(conn, &release.id, &target).await? {
                Some(plan) if plan.bypass && !past => {
                    return Ok(Some(
                        "The person who planned it can no longer publish.".into(),
                    ));
                }
                Some(plan) => How::Plan(target, Box::new(plan)),
                None if standing::settled_in(conn, &target).await.unwrap_or(false) => How::Not,
                None => {
                    return Ok(Some(format!(
                        "The plan of “{}” ended in the meantime.",
                        entry.title
                    )));
                }
            },
        };
        jobs.push(Job { entry, how });
    }
    let run = Run {
        state,
        actor: Actor {
            user: actor,
            ip: None,
        },
        site: &release.site_id,
        until: now,
    };
    let problems = run.all(conn, &jobs).await?;
    Ok(problems
        .first()
        .map(|first| format!("“{}”: {}", first.title, first.message)))
}

/// What was online before the release is there again, all of it.
pub(super) async fn put_back(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let user = publisher(user)?;
    let mut tx = user.begin(&state.pool).await?;
    let release = release_of(&mut tx, &id).await?;
    if release.state != "published" {
        return Err(ApiError::conflict("This release is not online.").into());
    }
    let owed = put_back_in(&mut tx, &state, &user, &release, &ip.to_string()).await?;
    let release = release_of(&mut tx, &id).await?;
    let view = view(&mut tx, &user, release).await?;
    tx.commit().await.map_err(DbError::from)?;
    answer(&state, view, owed).await
}

/// [`put_back`] in the transaction of the caller, who commits and then pays.
pub(super) async fn put_back_in(
    tx: &mut SqliteConnection,
    state: &AppState,
    user: &AuthUser,
    release: &Release,
    ip: &str,
) -> Res<Owed> {
    user.require(Permission::Publish)?;
    let entries = releases::entries_in(tx, &release.id).await?;
    entries_back_in(tx, state, user, &release.site_id, entries, ip).await?;
    releases::put_back_in(tx, &release.id).await?;
    let who = (user.0.user_id.as_str(), ip);
    note(tx, "release.put_back", who, release, "").await?;
    Ok(owe(state))
}

/// What was online before these entries of a release, all of it or nothing.
pub(super) async fn entries_back_in(
    tx: &mut SqliteConnection,
    state: &AppState,
    user: &AuthUser,
    site: &str,
    mut left: Vec<Entry>,
    ip: &str,
) -> Res<()> {
    user.require(Permission::Publish)?;
    let me = user.0.user_id.as_str();
    for entry in left.iter().filter(|entry| entry.draft().is_none()) {
        user.require(changes::permission(entry))?;
    }
    left.reverse();
    let actor = Actor {
        user: me,
        ip: Some(ip),
    };
    // One thing can need another here too.
    loop {
        let (before, mut refused, mut problems) = (left.len(), Vec::new(), Vec::new());
        for entry in left {
            let mut attempt = tx.begin().await.map_err(DbError::from)?;
            match back(&mut attempt, state, actor, site, &entry).await {
                Ok(()) => attempt.commit().await.map_err(DbError::from)?,
                Err(fail) => {
                    attempt.rollback().await.map_err(DbError::from)?;
                    problems.push(Problem {
                        id: entry.target_id.clone(),
                        title: entry.title.clone(),
                        message: sentence(fail)?,
                    });
                    refused.push(entry);
                }
            }
        }
        if refused.is_empty() {
            break;
        }
        if refused.len() == before {
            return Err(refusal(&problems));
        }
        left = refused;
    }
    Ok(())
}

async fn back(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    site: &str,
    entry: &Entry,
) -> Res<()> {
    let Some(target) = entry.draft() else {
        return changes::undo_in(conn, actor, site, entry).await;
    };
    // It was online before the release, by itself.
    let Some(version) = &entry.version else {
        return Ok(());
    };
    let live = match published::live_version_in(conn, &target).await {
        Err(DbError::NotFound) => None,
        live => live?,
    };
    match live {
        None if !entry.was_public => return Ok(()),
        None => {
            let message = "Somebody took it off the site since.";
            return Err(ApiError::conflict(message).into());
        }
        Some(live) if live != *version => {
            let message = "Something newer was published since.";
            return Err(ApiError::conflict(message).into());
        }
        Some(_) => {}
    }
    if !entry.was_public {
        return off_again(conn, state, actor, &target).await;
    }
    let before = match target.kind {
        TargetKind::Item => items::get_in(conn, &target.id).await?,
        TargetKind::Page => None,
    };
    published::put_back_in(conn, &target, Some(actor.user)).await?;
    tell_back(conn, actor, &target, before.as_ref()).await
}

/// It was not online before.
async fn off_again(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    target: &Target,
) -> Res<()> {
    crate::content::parts::check_unseen(conn, target).await?;
    // A day that somebody planned for a later draft of it stays.
    Ok(take_down_but(conn, state, actor, target, true).await?)
}

async fn tell_back(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    target: &Target,
    before: Option<&Item>,
) -> Res<()> {
    let (event, me) = (target.event("put_back"), Some(actor.user));
    audit::record(&mut *conn, &event, me, Some(&target.id), actor.ip, None).await?;
    let about = Facts::of(conn, target).await?;
    let event = live_event(conn, &about, before).await?;
    Ok(crate::webhooks::queue_in(conn, &event).await?)
}

/// Show visitors what they saw of a page at an earlier time: this version, or
/// nothing where it was not online. The caller commits, and pays what is owed.
pub(crate) async fn show_earlier_in(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    page: &Target,
    version: Option<&str>,
) -> Res<()> {
    let Some(version) = version else {
        return off_again(conn, state, actor, page).await;
    };
    published::bring_back_in(conn, page, version, Some(actor.user)).await?;
    tell_back(conn, actor, page, None).await
}
