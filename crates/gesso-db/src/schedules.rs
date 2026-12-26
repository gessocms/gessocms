//! Persistent schedules for publishing the draft of a page or an item.
//!
//! What a plan holds: the draft as it was when somebody pressed Schedule, with
//! the names they were shown. Nothing that happens to the draft later changes
//! it, whoever does it: no typing, no undo, no restored version, no kept
//! suggestion. Those wait until somebody schedules or publishes again. Drafts
//! are saved while people write, so only that press says that a text is ready.
//!
//! While the draft says something else than its plan, [`crate::standing`] says
//! so everywhere (`older_plan`). It ends when both say the same again: see
//! [`line_up_in`].
//!
//! A schedule that ends keeps its row until the outcome is reported to the
//! person who set it: [`unreported`] lists those, [`mark_reported`] settles one.

use crate::own_roles::{self, About, Rights};
use crate::pending::{self, Who};
use crate::published::{self, Approval};
use crate::revisions;
use crate::targets::{self, Doc};
use crate::{approvals, audit, begin_immediate, items, DbError};
use gesso_core::content::value::utc_from_ms;
use gesso_core::content::{Target, ValidationError};
use gesso_core::reach::Reach;
use gesso_core::roles::Permission;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::{Acquire, SqliteConnection, SqliteExecutor, SqlitePool};

/// Most outcomes handled in one pass.
const BATCH: i64 = 25;

/// When and in which state the last schedule is. [`DbError::NotFound`] when the
/// target does not exist.
pub async fn status(
    pool: &SqlitePool,
    target: &Target,
) -> Result<Option<(String, String)>, DbError> {
    let mut conn = pool.acquire().await?;
    targets::info_in(&mut conn, target)
        .await?
        .ok_or(DbError::NotFound)?;
    Ok(
        sqlx::query_as("SELECT publish_at, status FROM schedules WHERE target_id = ?")
            .bind(&target.id)
            .fetch_optional(&mut *conn)
            .await?,
    )
}

/// When a page or item goes live, if that is planned.
pub async fn due_in(conn: &mut SqliteConnection, target: &Target) -> Result<Option<i64>, DbError> {
    let sql = "SELECT due_at FROM schedules WHERE target_id = ? AND status = 'pending'";
    let due = sqlx::query_scalar(sql).bind(&target.id);
    Ok(due.fetch_optional(conn).await?)
}

/// Another draft with the same plan.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Together {
    pub id: String,
    pub title: String,
}

/// What the same person planned for the same moment on the same site. That is
/// how drafts end up that were scheduled in one step. Only those in `reach`.
pub async fn together_in(
    conn: &mut SqliteConnection,
    target: &Target,
    reach: &Reach,
) -> Result<Vec<Together>, DbError> {
    let Some(own) = targets::info_in(conn, target).await? else {
        return Ok(Vec::new());
    };
    let same: Vec<Target> = sqlx::query_as::<_, (String, String)>(
        "SELECT other.target_kind, other.target_id
         FROM schedules own JOIN schedules other
              ON other.due_at = own.due_at AND other.actor = own.actor
              AND other.status = 'pending' AND other.target_id <> own.target_id
         WHERE own.target_id = ? AND own.status = 'pending' ORDER BY other.rowid LIMIT 100",
    )
    .bind(&target.id)
    .fetch_all(&mut *conn)
    .await?
    .into_iter()
    .map(|(kind, id)| {
        Ok(Target {
            kind: kind.parse()?,
            id,
        })
    })
    .collect::<Result<_, DbError>>()?;
    let ids: Vec<String> = same.iter().map(|other| other.id.clone()).collect();
    let inside = own_roles::within_in(conn, reach, &ids).await?;
    let mut out = Vec::new();
    for Target { kind, id } in same {
        if !inside.contains(&id) {
            continue;
        }
        let info = targets::info_in(
            conn,
            &Target {
                kind,
                id: id.clone(),
            },
        )
        .await?;
        if let Some(info) = info.filter(|info| !info.deleted && info.site_id == own.site_id) {
            out.push(Together {
                id,
                title: info.title,
            });
        }
    }
    Ok(out)
}

/// Why the last schedule did not publish.
pub async fn reason(pool: &SqlitePool, target: &Target) -> Result<Option<String>, DbError> {
    let reason: Option<Option<String>> =
        sqlx::query_scalar("SELECT reason FROM schedules WHERE target_id = ?")
            .bind(&target.id)
            .fetch_optional(pool)
            .await?;
    Ok(reason.flatten())
}

pub async fn set_in(
    conn: &mut SqliteConnection,
    target: &Target,
    actor: &str,
    publish_at: &str,
    due_at: i64,
) -> Result<(), DbError> {
    approvals::check(conn, target).await?;
    put(conn, target, actor, publish_at, due_at, Approval::Required).await
}

/// Schedule a draft without the approval it needs. The caller records which
/// owner did that and why.
pub async fn set_bypassed_in(
    conn: &mut SqliteConnection,
    target: &Target,
    actor: &str,
    publish_at: &str,
    due_at: i64,
) -> Result<(), DbError> {
    put(conn, target, actor, publish_at, due_at, Approval::Bypassed).await
}

/// What was planned, by whom and for when.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Plan {
    /// Nobody once that account is gone.
    pub actor: Option<String>,
    pub publish_at: String,
    pub due_at: i64,
    pub bypass: bool,
    pub approved: bool,
    /// The newest draft revision that says what it holds.
    pub revision: Option<i64>,
    /// Content of the draft, as a version holds it. A plan from outside may not
    /// have it, and means the draft.
    pub snapshot: Option<Value>,
    pub authors: Option<Vec<Who>>,
}

/// The plan of a page or item that still waits for its time.
pub async fn plan_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<Plan>, DbError> {
    #[derive(sqlx::FromRow)]
    struct Row {
        actor: Option<String>,
        publish_at: String,
        due_at: i64,
        bypass: bool,
        approved: bool,
        revision: Option<i64>,
        snapshot_json: Option<String>,
        authors_json: Option<String>,
    }
    let row: Option<Row> = sqlx::query_as(
        "SELECT actor, publish_at, due_at, bypass, approved, revision, snapshot_json, authors_json
         FROM schedules WHERE target_id = ? AND status = 'pending'",
    )
    .bind(&target.id)
    .fetch_optional(conn)
    .await?;
    row.map(|row| {
        let snapshot = row.snapshot_json.as_deref().map(serde_json::from_str);
        let authors = row.authors_json.as_deref().map(serde_json::from_str);
        Ok(Plan {
            actor: row.actor,
            publish_at: row.publish_at,
            due_at: row.due_at,
            bypass: row.bypass,
            approved: row.approved,
            revision: row.revision,
            snapshot: snapshot.transpose()?,
            authors: authors.transpose()?,
        })
    })
    .transpose()
}

async fn put(
    conn: &mut SqliteConnection,
    target: &Target,
    actor: &str,
    publish_at: &str,
    due_at: i64,
    approval: Approval,
) -> Result<(), DbError> {
    let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
    let approved =
        approval == Approval::Required && approvals::binds(conn, target, doc.site_id()).await?;
    let plan = Plan {
        actor: Some(actor.to_owned()),
        publish_at: publish_at.to_owned(),
        due_at,
        bypass: approval == Approval::Bypassed,
        approved,
        revision: Some(revisions::current_in(conn, target).await?),
        snapshot: Some(doc.snapshot()),
        authors: Some(pending::authors_in(conn, target).await?),
    };
    store(conn, target, &plan).await
}

async fn store(conn: &mut SqliteConnection, target: &Target, plan: &Plan) -> Result<(), DbError> {
    let text = |json: Option<Value>| json.map(|json| json.to_string());
    let authors = plan.authors.as_ref().map(serde_json::to_value);
    sqlx::query(
        "INSERT INTO schedules (target_kind, target_id, actor, publish_at, due_at, bypass,
                                approved, revision, snapshot_json, authors_json)
         VALUES (?, ?, (SELECT id FROM users WHERE id = ?), ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(target_id) DO UPDATE SET actor = excluded.actor, publish_at = excluded.publish_at,
         due_at = excluded.due_at, bypass = excluded.bypass, approved = excluded.approved,
         revision = excluded.revision, snapshot_json = excluded.snapshot_json,
         authors_json = excluded.authors_json, status = 'pending', reported = 0, reason = NULL",
    )
    .bind(target.kind.as_str())
    .bind(&target.id)
    .bind(&plan.actor)
    .bind(&plan.publish_at)
    .bind(plan.due_at)
    .bind(plan.bypass)
    .bind(plan.approved)
    .bind(plan.revision)
    .bind(text(plan.snapshot.clone()))
    .bind(text(authors.transpose()?))
    .execute(conn)
    .await?;
    Ok(())
}

/// The draft was written. When it says what is planned again, after an undo for
/// example, the plan is about this draft: it holds this revision.
pub(crate) async fn line_up_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<(), DbError> {
    let Some(plan) = plan_in(conn, target).await? else {
        return Ok(());
    };
    let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
    match plan.snapshot.is_some_and(|planned| doc.says(&planned)) {
        true => respell_in(conn, target, &doc).await,
        false => Ok(()),
    }
}

/// Somebody decided about the draft as it is now. That holds for a plan of the
/// same text, also when the draft moves on.
pub async fn agree_in(
    conn: &mut SqliteConnection,
    target: &Target,
    agreed: bool,
) -> Result<(), DbError> {
    let now = revisions::current_in(conn, target).await?;
    sqlx::query(
        "UPDATE schedules SET approved = ? WHERE target_id = ? AND status = 'pending' AND revision = ?",
    )
    .bind(agreed)
    .bind(&target.id)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(())
}

/// The draft is stored differently now and says the same. So does its plan.
pub(crate) async fn respell_in(
    conn: &mut SqliteConnection,
    target: &Target,
    doc: &Doc,
) -> Result<(), DbError> {
    if let Some(mut plan) = plan_in(conn, target).await? {
        plan.revision = Some(revisions::current_in(conn, target).await?);
        plan.snapshot = Some(doc.snapshot());
        store(conn, target, &plan).await?;
    }
    Ok(())
}

/// Put a plan back that ended only because its page or item left the site.
pub async fn keep_in(
    conn: &mut SqliteConnection,
    target: &Target,
    plan: &Plan,
) -> Result<(), DbError> {
    store(conn, target, plan).await
}

/// Remember the plan that ends because its draft goes online early with
/// `version`, so that it is there again when that version leaves the site.
pub async fn keep_with_in(
    conn: &mut SqliteConnection,
    target: &Target,
    version: &str,
) -> Result<(), DbError> {
    let Some(plan) = plan_in(conn, target).await? else {
        return Ok(());
    };
    sqlx::query("UPDATE versions SET plan_json = ? WHERE id = ?")
        .bind(serde_json::to_string(&plan)?)
        .bind(version)
        .execute(conn)
        .await?;
    Ok(())
}

/// What became of a plan that ended with a version, now that the version left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Again {
    /// It is planned for this moment again.
    Planned(String),
    /// That moment is over.
    Over(String),
}

/// Plan again what [`keep_with_in`] remembered, unless there is a newer plan or
/// whoever made this one can no longer publish.
pub async fn plan_again_in(
    conn: &mut SqliteConnection,
    target: &Target,
    version: &str,
    now: i64,
) -> Result<Option<Again>, DbError> {
    let kept: Option<String> = sqlx::query_scalar("SELECT plan_json FROM versions WHERE id = ?")
        .bind(version)
        .fetch_optional(&mut *conn)
        .await?
        .flatten();
    let Some(kept) = kept else { return Ok(None) };
    let plan: Plan = serde_json::from_str(&kept)?;
    let about = About::Target(target);
    let backed = is_backed(conn, plan.actor.as_deref(), about, plan.bypass, now);
    if !backed.await? || due_in(conn, target).await?.is_some() {
        return Ok(None);
    }
    if plan.due_at <= now {
        return Ok(Some(Again::Over(plan.publish_at)));
    }
    store(conn, target, &plan).await?;
    line_up_in(conn, target).await?;
    Ok(Some(Again::Planned(plan.publish_at)))
}

/// A moment as schedules keep it: `2026-12-31T09:30:00.000Z`.
#[must_use]
pub fn moment(ms: i64) -> String {
    let text = utc_from_ms(ms);
    let whole = text.trim_end_matches('Z');
    format!("{whole}.{:03}Z", ms.rem_euclid(1000))
}

/// A pending schedule that was called off.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Cancelled {
    /// Who set it, if that person still has an account.
    pub actor: Option<String>,
    pub publish_at: String,
}

/// Remove the schedule of a page or item. Returns it if it was still waiting, so that the
/// person who set it can be told.
pub async fn cancel_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<Cancelled>, DbError> {
    let waiting = sqlx::query_as(
        "SELECT actor, publish_at FROM schedules WHERE target_id = ? AND status = 'pending'",
    )
    .bind(&target.id)
    .fetch_optional(&mut *conn)
    .await?;
    sqlx::query("DELETE FROM schedules WHERE target_id = ?")
        .bind(&target.id)
        .execute(conn)
        .await?;
    Ok(waiting)
}

/// Said when a plan ends with the right of whoever made it.
pub const NOBODY: &str = "the person who scheduled it can no longer publish";

/// End the plans of somebody who may do no more than this from now on, or
/// nothing at all, and cannot carry them out with it. Otherwise pages and the
/// calendar would name a time at which nothing happens. [`unreported`] has
/// them, so people hear of it.
///
/// The release or the last day that they planned ends in [`crate::releases`]
/// and [`crate::ends`], with the reason noted here: whoever carries plans out
/// comes for it at once, puts all of it back and tells people.
pub(crate) async fn end_of(
    conn: &mut SqliteConnection,
    user: &str,
    rights: Option<&Rights>,
) -> Result<(), DbError> {
    // What is planned: a page or an item, or a release, which has no kind.
    const PLANS: [(&str, &str); 3] = [
        (
            "SELECT target_kind, target_id, bypass FROM schedules
             WHERE actor = ? AND status = 'pending' AND release_id IS NULL",
            "UPDATE schedules SET status = 'stale', reason = ? WHERE target_id = ?",
        ),
        (
            "SELECT target_kind, target_id, bypass FROM end_dates
             WHERE actor = ? AND status = 'pending'",
            "UPDATE end_dates SET reason = ? WHERE target_id = ?",
        ),
        (
            "SELECT NULL, id, bypass FROM releases WHERE actor = ? AND state = 'planned'",
            "UPDATE releases SET reason = ? WHERE id = ?",
        ),
    ];
    for (planned, end) in PLANS {
        let all: Vec<(Option<String>, String, bool)> = sqlx::query_as(planned)
            .bind(user)
            .fetch_all(&mut *conn)
            .await?;
        for (kind, id, bypass) in all {
            let target = match kind {
                Some(kind) => Some(Target {
                    kind: kind.parse()?,
                    id: id.clone(),
                }),
                None => None,
            };
            let about = target.as_ref().map_or(About::Site, About::Target);
            let still = match rights {
                Some(rights) => backs_in(conn, rights, about, bypass).await?,
                None => false,
            };
            if !still {
                let end = sqlx::query(end).bind(NOBODY).bind(id);
                end.execute(&mut *conn).await?;
            }
        }
    }
    crate::approvals::excuse_in(conn, user, rights).await
}

/// Whether somebody with these rights can carry out what is planned for this.
async fn backs_in(
    conn: &mut SqliteConnection,
    rights: &Rights,
    about: About<'_>,
    bypass: bool,
) -> Result<bool, DbError> {
    let may =
        rights.can(Permission::Publish) && (!bypass || rights.can(Permission::BypassApproval));
    let reach = rights.reach();
    Ok(may
        && match about {
            _ if !reach.is_limited() => true,
            About::Target(target) => own_roles::has_in(conn, &reach, target).await?,
            _ => false,
        })
}

/// Whether the person who planned something can still carry it out, also when
/// it is no longer in their part of the site. `bypass`: without the approval
/// that the site asks for.
pub async fn is_backed(
    conn: &mut SqliteConnection,
    actor: Option<&str>,
    about: About<'_>,
    bypass: bool,
    now: i64,
) -> Result<bool, DbError> {
    let Some(actor) = actor else {
        return Ok(false);
    };
    // The account of a visitor can still be there a moment after their time.
    let over: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE id = ? AND visits_until <= ?)",
    )
    .bind(actor)
    .bind(now)
    .fetch_one(&mut *conn)
    .await?;
    match own_roles::rights_in(conn, actor).await? {
        Some(rights) if !over => backs_in(conn, &rights, about, bypass).await,
        _ => Ok(false),
    }
}

/// A plan that got another moment: who made it for when, and whether it went
/// past the approval that the site asks for.
pub struct Moved {
    pub by: Cancelled,
    pub bypass: bool,
}

/// Another moment for a plan. What it publishes stays as it was planned.
pub async fn move_in(
    conn: &mut SqliteConnection,
    target: &Target,
    publish_at: &str,
    due_at: i64,
) -> Result<Option<Moved>, DbError> {
    let old: Option<(Option<String>, String, bool)> = sqlx::query_as(
        "SELECT actor, publish_at, bypass FROM schedules
         WHERE target_id = ? AND status = 'pending'",
    )
    .bind(&target.id)
    .fetch_optional(&mut *conn)
    .await?;
    let sql = "UPDATE schedules SET publish_at = ?, due_at = ?
        WHERE target_id = ? AND status = 'pending'";
    sqlx::query(sql)
        .bind(publish_at)
        .bind(due_at)
        .bind(&target.id)
        .execute(conn)
        .await?;
    Ok(old.map(|(actor, publish_at, bypass)| Moved {
        by: Cancelled { actor, publish_at },
        bypass,
    }))
}

/// The release that this draft goes live with, and what it is called.
pub async fn release_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<(String, String)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT r.id, r.name FROM schedules s JOIN releases r ON r.id = s.release_id
         WHERE s.target_id = ? AND s.status = 'pending'",
    )
    .bind(&target.id)
    .fetch_optional(conn)
    .await?)
}

/// When the next schedule is due. Those of a release go with that.
pub async fn next_due(db: impl SqliteExecutor<'_>) -> Result<Option<i64>, DbError> {
    let sql = "SELECT min(due_at) FROM schedules WHERE status = 'pending' AND release_id IS NULL";
    Ok(sqlx::query_scalar(sql).fetch_one(db).await?)
}

/// Publish or fail every schedule that is due. `goes_live` is called before
/// each commit that puts something on the site.
pub async fn run_due(
    pool: &SqlitePool,
    now: i64,
    goes_live: impl Fn() + Sync,
) -> Result<(), DbError> {
    run_due_while(pool, now, || true, goes_live).await
}

/// The same as long as `open` says that something may be written. It is asked
/// when the turn at the database has come. The rest stays due.
pub async fn run_due_while(
    pool: &SqlitePool,
    now: i64,
    open: impl Fn() -> bool + Sync,
    goes_live: impl Fn() + Sync,
) -> Result<(), DbError> {
    let due: Vec<(String, String)> = sqlx::query_as(
        "SELECT target_kind, target_id FROM schedules
         WHERE status = 'pending' AND release_id IS NULL AND due_at <= ?
         ORDER BY due_at, target_id LIMIT ?",
    )
    .bind(now)
    .bind(BATCH)
    .fetch_all(pool)
    .await?;
    // One that cannot be handled must not hold up the rest.
    let mut outcome = Ok(());
    for (kind, id) in due {
        let target = Target {
            kind: kind.parse()?,
            id,
        };
        if let Err(err) = run_one(pool, now, &target, &open, &goes_live).await {
            outcome = Err(err);
        }
    }
    outcome
}

async fn run_one(
    pool: &SqlitePool,
    now: i64,
    target: &Target,
    open: &(impl Fn() -> bool + Sync),
    goes_live: &(impl Fn() + Sync),
) -> Result<(), DbError> {
    let mut tx = begin_immediate(pool).await?;
    if !open() {
        return Ok(());
    }
    // Look again under the write lock: a second worker sees the terminal status.
    let plan = plan_in(&mut tx, target).await?;
    let Some(plan) = plan.filter(|plan| plan.due_at <= now) else {
        return Ok(());
    };
    let (status, reason) = if !is_backed(
        &mut tx,
        plan.actor.as_deref(),
        About::Target(target),
        plan.bypass,
        now,
    )
    .await?
    {
        ("failed", Some(NOBODY.to_owned()))
    } else {
        // A savepoint, so a refusal half way leaves nothing behind.
        let mut attempt = tx.begin().await?;
        let actor = plan.actor.as_deref();
        match published::publish_plan_in(&mut attempt, target, &plan).await {
            Ok(_) => {
                audit::record(
                    &mut *attempt,
                    &target.event("publish"),
                    actor,
                    Some(&target.id),
                    None,
                    Some("scheduled"),
                )
                .await?;
                attempt.commit().await?;
                ("published", None)
            }
            Err(err @ (DbError::Sqlx(_) | DbError::Busy)) => return Err(err),
            Err(err) => {
                attempt.rollback().await?;
                let (status, reason) = match &err {
                    DbError::ApprovalRequired => ("stale", "nobody has approved it"),
                    DbError::Conflict | DbError::Address(_) => (
                        "failed",
                        "another published page or redirect uses its address",
                    ),
                    DbError::Validation(ValidationError::Item(_)) => {
                        ("failed", "some of its fields need attention")
                    }
                    // The same sentence as for somebody who publishes by hand.
                    DbError::Refused { message, .. } => ("failed", message.as_str()),
                    DbError::Brand(lock) => ("failed", lock.message()),
                    _ => ("failed", "the draft cannot be published"),
                };
                (status, Some(reason.to_owned()))
            }
        }
    };
    sqlx::query("UPDATE schedules SET status = ?, reason = ? WHERE target_id = ?")
        .bind(status)
        .bind(reason)
        .bind(&target.id)
        .execute(&mut *tx)
        .await?;
    if status == "published" {
        goes_live();
    }
    tx.commit().await?;
    Ok(())
}

/// How a schedule ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub target: Target,
    pub site_id: String,
    pub title: String,
    /// Path of the live version, if it has one.
    pub path: Option<String>,
    pub actor: Option<String>,
    pub publish_at: String,
    /// `published`, `stale` or `failed`.
    pub status: String,
    pub reason: Option<String>,
}

#[derive(sqlx::FromRow)]
struct Ended {
    target_kind: String,
    target_id: String,
    actor: Option<String>,
    publish_at: String,
    status: String,
    reason: Option<String>,
}

/// Outcomes nobody was told about yet.
pub async fn unreported(pool: &SqlitePool) -> Result<Vec<Outcome>, DbError> {
    let mut conn = pool.acquire().await?;
    let rows: Vec<Ended> = sqlx::query_as(
        "SELECT target_kind, target_id, actor, publish_at, status, reason FROM schedules
         WHERE status <> 'pending' AND reported = 0 LIMIT ?",
    )
    .bind(BATCH)
    .fetch_all(&mut *conn)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let target = Target {
            kind: row.target_kind.parse()?,
            id: row.target_id,
        };
        let Some(info) = targets::info_in(&mut conn, &target).await? else {
            continue;
        };
        out.push(Outcome {
            path: items::live_path_in(&mut conn, &target).await?,
            site_id: info.site_id,
            title: info.title,
            actor: row.actor,
            publish_at: row.publish_at,
            status: row.status,
            reason: row.reason,
            target,
        });
    }
    Ok(out)
}

/// Claim the report. `false` when another worker did it, or it was scheduled
/// again in the meantime.
pub async fn mark_reported(
    conn: &mut SqliteConnection,
    outcome: &Outcome,
) -> Result<bool, DbError> {
    let done = sqlx::query(
        "UPDATE schedules SET reported = 1 WHERE target_id = ? AND status = ? AND reported = 0",
    )
    .bind(&outcome.target.id)
    .bind(&outcome.status)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() > 0)
}
