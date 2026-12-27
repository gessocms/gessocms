//! Imports of whole sites: the job, and an entry for everything it makes.
//!
//! The entries are written before the first one is carried out. A batch of work
//! and the entries it settles are stored in one transaction, so a job that was
//! cut off goes on with the first entry that is still pending.

use crate::revisions::Author;
use crate::rights::{Because, Right};
use crate::stop::Watch;
use crate::{addresses, approvals, items, now_ms, pages, DbError};
use gesso_core::content::{validate_id, Target, TargetKind};
use sqlx::{QueryBuilder, Sqlite, SqliteConnection, SqlitePool};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// The file is fetched and read.
    Reading,
    /// Waits for somebody to look at the plan.
    Review,
    Running,
    Cancelled,
    Failed,
    Done,
    Undoing,
    Undone,
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Reading => "reading",
            Self::Review => "review",
            Self::Running => "running",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
            Self::Done => "done",
            Self::Undoing => "undoing",
            Self::Undone => "undone",
        }
    }

    fn parse(raw: &str) -> Result<Self, DbError> {
        Ok(match raw {
            "reading" => Self::Reading,
            "review" => Self::Review,
            "running" => Self::Running,
            "cancelled" => Self::Cancelled,
            "failed" => Self::Failed,
            "done" => Self::Done,
            "undoing" => Self::Undoing,
            "undone" => Self::Undone,
            _ => return Err(DbError::NotFound),
        })
    }

    /// Whether the server works on it without being asked.
    pub fn is_active(self) -> bool {
        matches!(self, Self::Reading | Self::Running | Self::Undoing)
    }
}

/// The source of the step that takes over the colours of the old site.
pub const THEME: &str = "theme";

/// What an entry makes, in the order the steps are taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Collection,
    Field,
    File,
    Form,
    /// A draft of the site leaves its address to something the old site showed
    /// there.
    Aside,
    Item,
    /// References to items that did not exist yet when the item was made.
    Link,
    Page,
    Template,
    List,
    Home,
    Redirect,
    /// Menu, header and footer around the pages. With [`THEME`] as its source,
    /// the colours, fonts and sizes.
    Look,
    /// The start page of the import takes the place of the one of the site,
    /// which is the target.
    Front,
}

impl Step {
    pub const ALL: [Self; 14] = [
        Self::Collection,
        Self::Field,
        Self::File,
        Self::Form,
        Self::Aside,
        Self::Item,
        Self::Link,
        Self::Page,
        Self::Template,
        Self::List,
        Self::Home,
        Self::Redirect,
        Self::Look,
        Self::Front,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Collection => "collection",
            Self::Field => "field",
            Self::File => "file",
            Self::Form => "form",
            Self::Aside => "aside",
            Self::Item => "item",
            Self::Link => "link",
            Self::Page => "page",
            Self::Template => "template",
            Self::List => "list",
            Self::Home => "home",
            Self::Redirect => "redirect",
            Self::Look => "look",
            Self::Front => "front",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == raw)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Pending,
    Done,
    /// The site had it already, and the import uses that.
    Reused,
    Skipped,
    Failed,
    Undone,
}

impl Outcome {
    pub const ALL: [Self; 6] = [
        Self::Pending,
        Self::Done,
        Self::Reused,
        Self::Skipped,
        Self::Failed,
        Self::Undone,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Done => "done",
            Self::Reused => "reused",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
            Self::Undone => "undone",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == raw)
    }
}

/// Whether visitors get what an entry made.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Live {
    #[default]
    No,
    Wanted,
    Yes,
}

impl Live {
    fn number(self) -> i64 {
        match self {
            Self::No => 0,
            Self::Wanted => 1,
            Self::Yes => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub id: String,
    pub site_id: String,
    /// Who started it. `None` once that account is gone.
    pub user_id: Option<String>,
    pub state: State,
    /// Name of the file, or address of the feed.
    pub source: String,
    pub is_feed: bool,
    pub site_url: Option<String>,
    pub format: Option<String>,
    pub choices: String,
    pub snapshot: Option<String>,
    pub report: Option<String>,
    pub problem: Option<String>,
    /// Go on without files that cannot be fetched.
    pub skip_missing: bool,
    /// What it did last was taking the import back.
    pub is_undo: bool,
    /// Starts since the last piece of work that was finished.
    pub tries: i64,
    pub created_at: i64,
    pub updated_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
}

#[derive(sqlx::FromRow)]
struct JobRow {
    id: String,
    site_id: String,
    user_id: Option<String>,
    state: String,
    source: String,
    is_feed: bool,
    site_url: Option<String>,
    format: Option<String>,
    choices_json: String,
    snapshot_json: Option<String>,
    report_json: Option<String>,
    problem: Option<String>,
    skip_missing: bool,
    is_undo: bool,
    tries: i64,
    created_at: i64,
    updated_at: i64,
    started_at: Option<i64>,
    finished_at: Option<i64>,
}

fn to_job(row: JobRow) -> Result<Job, DbError> {
    Ok(Job {
        state: State::parse(&row.state)?,
        id: row.id,
        site_id: row.site_id,
        user_id: row.user_id,
        source: row.source,
        is_feed: row.is_feed,
        site_url: row.site_url,
        format: row.format,
        choices: row.choices_json,
        snapshot: row.snapshot_json,
        report: row.report_json,
        problem: row.problem,
        skip_missing: row.skip_missing,
        is_undo: row.is_undo,
        tries: row.tries,
        created_at: row.created_at,
        updated_at: row.updated_at,
        started_at: row.started_at,
        finished_at: row.finished_at,
    })
}

pub struct NewJob<'a> {
    pub id: &'a str,
    pub site_id: &'a str,
    pub user_id: &'a str,
    pub source: &'a str,
    pub is_feed: bool,
    pub site_url: Option<&'a str>,
}

/// Add a job whose file is read next.
pub async fn create_in(conn: &mut SqliteConnection, new: &NewJob<'_>) -> Result<(), DbError> {
    validate_id(new.id)?;
    let now = now_ms();
    sqlx::query(
        "INSERT INTO import_jobs (id, site_id, user_id, state, source, is_feed, site_url,
                                  created_at, updated_at, knows_days)
         VALUES (?, ?, ?, 'reading', ?, ?, ?, ?, ?, 1)",
    )
    .bind(new.id)
    .bind(new.site_id)
    .bind(new.user_id)
    .bind(new.source)
    .bind(new.is_feed)
    .bind(new.site_url)
    .bind(now)
    .bind(now)
    .execute(conn)
    .await
    .map_err(crate::map_db_err)?;
    Ok(())
}

pub async fn get_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Job>, DbError> {
    let row: Option<JobRow> =
        sqlx::query_as("SELECT * FROM import_jobs WHERE id = ? AND NOT is_hidden")
            .bind(id)
            .fetch_optional(conn)
            .await?;
    row.map(to_job).transpose()
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Option<Job>, DbError> {
    get_in(&mut *pool.acquire().await?, id).await
}

/// The jobs of a site, latest first, without their plans.
pub async fn list(pool: &SqlitePool, site_id: &str, limit: i64) -> Result<Vec<Job>, DbError> {
    let rows: Vec<JobRow> = sqlx::query_as(
        "SELECT id, site_id, user_id, state, source, is_feed, site_url, format,
                '{}' AS choices_json, NULL AS snapshot_json, NULL AS report_json, problem,
                skip_missing, is_undo, tries, created_at, updated_at, started_at, finished_at
         FROM import_jobs WHERE site_id = ? AND NOT is_hidden
         ORDER BY created_at DESC, id DESC LIMIT ?",
    )
    .bind(site_id)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(to_job).collect()
}

/// Ids of all jobs on a list, to find folders nobody needs any more.
pub async fn ids(pool: &SqlitePool) -> Result<Vec<String>, DbError> {
    Ok(
        sqlx::query_scalar("SELECT id FROM import_jobs WHERE NOT is_hidden")
            .fetch_all(pool)
            .await?,
    )
}

/// The job that waits longest in one of these states.
pub async fn next(pool: &SqlitePool, states: &[State]) -> Result<Option<Job>, DbError> {
    let mut query = QueryBuilder::<Sqlite>::new("SELECT * FROM import_jobs WHERE state IN (");
    let mut list = query.separated(", ");
    for state in states {
        list.push_bind(state.as_str());
    }
    query.push(") ORDER BY updated_at, id LIMIT 1");
    let row: Option<JobRow> = query.build_query_as().fetch_optional(pool).await?;
    row.map(to_job).transpose()
}

/// Move a job on. False when it is in none of the `from` states any more, so
/// somebody else was faster.
pub async fn go(
    conn: &mut SqliteConnection,
    id: &str,
    from: &[State],
    to: State,
    problem: Option<&str>,
) -> Result<bool, DbError> {
    let now = now_ms();
    let mut query = QueryBuilder::<Sqlite>::new("UPDATE import_jobs SET state = ");
    query.push_bind(to.as_str());
    query.push(", problem = ").push_bind(problem);
    query.push(", tries = 0, updated_at = ").push_bind(now);
    if to == State::Running {
        query
            .push(", started_at = coalesce(started_at, ")
            .push_bind(now)
            .push(")");
    }
    if to == State::Undoing {
        query.push(", is_undo = 1");
    }
    if matches!(to, State::Done | State::Undone) {
        query.push(", finished_at = ").push_bind(now);
    }
    query
        .push(" WHERE id = ")
        .push_bind(id)
        .push(" AND state IN (");
    let mut list = query.separated(", ");
    for state in from {
        list.push_bind(state.as_str());
    }
    query.push(")");
    Ok(query.build().execute(conn).await?.rows_affected() == 1)
}

/// Note that the server starts on a job. Returns how often it did since
/// somebody moved the job on, without the starts of [`forgive_try`]. Entries
/// that were settled in between do not reset it: a file that takes the server
/// down a little further each time would do so for ever.
pub async fn add_try(pool: &SqlitePool, id: &str) -> Result<i64, DbError> {
    let tries: Option<i64> =
        sqlx::query_scalar("UPDATE import_jobs SET tries = tries + 1 WHERE id = ? RETURNING tries")
            .bind(id)
            .fetch_optional(&mut *crate::turn(pool).await?)
            .await?;
    tries.ok_or(DbError::NotFound)
}

/// The server stops in good order while it works on this job, so the start
/// it made on it does not count as one that went wrong.
pub async fn forgive_try(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE import_jobs SET tries = tries - 1 WHERE id = ? AND tries > 0")
        .bind(id)
        .execute(&mut *crate::turn(pool).await?)
        .await?;
    Ok(())
}

/// Whether another import changes this site now. Two at the same time would
/// plan around a site that changes.
pub async fn other_at_work_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    id: &str,
) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM import_jobs
         WHERE site_id = ? AND id <> ? AND state IN ('running', 'undoing'))",
    )
    .bind(site_id)
    .bind(id)
    .fetch_one(conn)
    .await?)
}

/// Whether the job is still in this state, so its next piece of work may be
/// stored.
pub async fn hold_in(conn: &mut SqliteConnection, id: &str, state: State) -> Result<bool, DbError> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM import_jobs WHERE id = ? AND state = ?)")
            .bind(id)
            .bind(state.as_str())
            .fetch_one(conn)
            .await?,
    )
}

pub async fn set_format(
    conn: &mut SqliteConnection,
    id: &str,
    format: &str,
) -> Result<(), DbError> {
    set(
        conn,
        "UPDATE import_jobs SET format = ? WHERE id = ?",
        id,
        format,
    )
    .await
}

pub async fn set_choices(
    conn: &mut SqliteConnection,
    id: &str,
    choices: &str,
) -> Result<(), DbError> {
    let sql = "UPDATE import_jobs SET choices_json = ? WHERE id = ?";
    set(conn, sql, id, choices).await
}

/// Somebody who does nothing for longer than this has a break.
const BREAK: i64 = 5 * 60 * 1000;
/// What one change takes that stands alone.
const ALONE: i64 = 60 * 1000;

/// Somebody is at work on the choices of a job that waits for them.
pub async fn work_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE import_jobs SET work_ms = work_ms + max(0, min(?1 - coalesce(worked_at, updated_at), ?2)),
                                worked_at = ?1
         WHERE id = ?3 AND state = 'review'",
    )
    .bind(now_ms())
    .bind(BREAK)
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

/// The time people needed for an import so far, in milliseconds: choosing, and
/// changing in the editor what it made. Breaks are left out.
pub async fn worked(pool: &SqlitePool, id: &str) -> Result<i64, DbError> {
    let sql = "WITH mine AS (
             SELECT e.at, e.at - lag(e.at) OVER (ORDER BY e.at) AS since
             FROM import_entries i JOIN edits e ON e.target_id = i.target_id
             WHERE i.job_id = ?1 AND i.step IN ('item', 'page', 'template', 'list', 'home')
               AND i.state = 'done' AND e.revision > coalesce(i.revision, 1) AND e.client IS NOT NULL)
         SELECT (SELECT work_ms FROM import_jobs WHERE id = ?1)
              + coalesce((SELECT sum(CASE WHEN since IS NULL OR since > ?2 THEN ?3 ELSE since END)
                          FROM mine), 0)";
    let ms: Option<i64> = sqlx::query_scalar(sql)
        .bind(id)
        .bind(BREAK)
        .bind(ALONE)
        .fetch_optional(pool)
        .await?
        .flatten();
    Ok(ms.unwrap_or(0))
}

pub async fn set_snapshot(
    conn: &mut SqliteConnection,
    id: &str,
    snapshot: &str,
) -> Result<(), DbError> {
    let sql = "UPDATE import_jobs SET snapshot_json = ? WHERE id = ?";
    set(conn, sql, id, snapshot).await
}

pub async fn set_report(
    conn: &mut SqliteConnection,
    id: &str,
    report: &str,
) -> Result<(), DbError> {
    set(
        conn,
        "UPDATE import_jobs SET report_json = ? WHERE id = ?",
        id,
        report,
    )
    .await
}

pub async fn set_skip_missing(
    conn: &mut SqliteConnection,
    id: &str,
    skip: bool,
) -> Result<(), DbError> {
    sqlx::query("UPDATE import_jobs SET skip_missing = ? WHERE id = ?")
        .bind(skip)
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Whose rights the rest of the job is made with.
pub async fn set_user(conn: &mut SqliteConnection, id: &str, user: &str) -> Result<(), DbError> {
    let sql = "UPDATE import_jobs SET user_id = ? WHERE id = ?";
    set(conn, sql, id, user).await
}

async fn set(
    conn: &mut SqliteConnection,
    sql: &'static str,
    id: &str,
    value: &str,
) -> Result<(), DbError> {
    let done = sqlx::query(sql).bind(value).bind(id).execute(conn).await?;
    match done.rows_affected() {
        0 => Err(DbError::NotFound),
        _ => Ok(()),
    }
}

/// The address of the old site, once the export says it. One that a person gave
/// stays.
pub async fn set_site_url(conn: &mut SqliteConnection, id: &str, url: &str) -> Result<(), DbError> {
    let sql = "UPDATE import_jobs SET site_url = coalesce(site_url, ?) WHERE id = ?";
    set(conn, sql, id, url).await
}

/// Take a job off the list. What it brought in stays known, see [`known_in`].
pub async fn hide_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM import_entries
         WHERE job_id = ? AND NOT (step IN ('item', 'page') AND state = 'done')",
    )
    .bind(id)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE import_jobs SET is_hidden = 1, choices_json = '{}', snapshot_json = NULL,
             report_json = NULL, problem = NULL WHERE id = ?",
    )
    .bind(id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Memo of an entry that was public at the old site, or planned for a day.
pub const PUBLIC: &str = "public";
/// Memo of a file that is asked for again after the import was done.
pub const LATE: &str = "late";

/// Memo of a file whose host did not answer when the import stopped there.
pub const SILENT: &str = "silent";

/// Entries that were public at the old site and are drafts here that wait for
/// nothing.
macro_rules! unpublished {
    () => {
        "job_id = ?1 AND state = 'done' AND live = 0 AND memo = 'public'
         AND EXISTS (SELECT 1 FROM items WHERE id = target_id AND deleted_at IS NULL
                         AND published_at IS NULL
                     UNION ALL SELECT 1 FROM pages WHERE id = target_id AND deleted_at IS NULL
                         AND published_at IS NULL)
         AND NOT EXISTS (SELECT 1 FROM schedules s
                         WHERE s.target_id = import_entries.target_id AND s.status = 'pending')"
    };
}

/// How many entries and pages could still go online.
pub async fn unpublished(pool: &SqlitePool, id: &str) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT count(*) FROM import_entries WHERE step IN ('item', 'page') AND ",
        unpublished!()
    ))
    .bind(id)
    .fetch_one(pool)
    .await?)
}

/// How many entries and pages go online on a day that is still to come.
pub async fn planned(pool: &SqlitePool, id: &str) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM schedules s JOIN import_entries e ON e.target_id = s.target_id
         WHERE s.status = 'pending' AND e.job_id = ? AND e.step IN ('item', 'page')
             AND e.state = 'done'",
    )
    .bind(id)
    .fetch_one(pool)
    .await?)
}

/// Old addresses of feeds that lead to a content type since an import. Nothing
/// else that is led on has no page or item as its target.
pub async fn feeds_in(conn: &mut SqliteConnection, id: &str) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM import_entries
         WHERE job_id = ? AND step = 'redirect' AND state = 'done' AND target_id IS NULL",
    )
    .bind(id)
    .fetch_one(conn)
    .await?)
}

/// Pages of the site that visitors look for since an import, and that are
/// drafts: the start page, and lists of collections it put something online
/// in. Id, title and path. Those that [`unpublished`] counts wait for the same
/// button as its entries.
pub async fn hidden_pages_in(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<Vec<(String, String, String)>, DbError> {
    Ok(sqlx::query_as(concat!(
        // By address, so that a site with many drafts is not read as a whole.
        "SELECT p.id, p.title, p.slug FROM import_jobs j JOIN pages p
             ON p.site_id = j.site_id AND p.slug IN (
                 SELECT '' WHERE EXISTS (SELECT 1 FROM import_entries
                                         WHERE job_id = ?1 AND live = 2)
                 UNION ALL
                 SELECT c.route FROM import_entries e JOIN collections c ON c.id = e.target_id
                 WHERE e.job_id = ?1 AND e.step = 'collection' AND c.route IS NOT NULL
                     AND EXISTS (SELECT 1 FROM import_entries i JOIN items t ON t.id = i.target_id
                                 WHERE i.job_id = ?1 AND i.step = 'item' AND i.live = 2
                                     AND t.collection_id = c.id AND t.published_at IS NOT NULL))
         WHERE j.id = ?1 AND p.page_kind = 'page' AND p.published_at IS NULL
             AND p.deleted_at IS NULL
             AND NOT EXISTS (SELECT 1 FROM schedules s
                             WHERE s.target_id = p.id AND s.status = 'pending')
             AND NOT EXISTS (SELECT 1 FROM pages o
                             WHERE o.site_id = p.site_id AND o.published_slug = p.slug
                                 AND o.published_at IS NOT NULL)
             AND NOT EXISTS (SELECT 1 FROM import_entries WHERE target_id = p.id AND ",
        unpublished!(),
        ") ORDER BY p.slug LIMIT 50"
    ))
    .bind(id)
    .fetch_all(conn)
    .await?)
}

/// Ask for everything of [`unpublished`] to go online, with the pages around
/// it. Returns how many there are.
pub async fn publish_again_in(conn: &mut SqliteConnection, id: &str) -> Result<u64, DbError> {
    let done = sqlx::query(concat!(
        "UPDATE import_entries SET live = 1 WHERE ",
        unpublished!()
    ))
    .bind(id)
    .execute(&mut *conn)
    .await?;
    // The start page can take its place now.
    sqlx::query(
        "UPDATE import_entries SET state = 'pending', detail = NULL
         WHERE job_id = ? AND step = 'front' AND state = 'skipped'",
    )
    .bind(id)
    .execute(conn)
    .await?;
    Ok(done.rows_affected())
}

/// Ask for the files that failed once more. Returns how many there are.
pub async fn fetch_again_in(conn: &mut SqliteConnection, id: &str) -> Result<u64, DbError> {
    let done = sqlx::query(
        "UPDATE import_entries SET state = 'pending', detail = NULL, memo = 'late'
         WHERE job_id = ? AND step = 'file' AND state = 'failed' AND source LIKE 'http%://%'",
    )
    .bind(id)
    .execute(conn)
    .await?;
    Ok(done.rows_affected())
}

/// Something an earlier import brought in and that is still on the site.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Known {
    pub id: String,
    /// Key of the collection in the export, empty for a page.
    pub collection: String,
    /// Slug or path in the export.
    pub source: String,
    /// Its title when it came in.
    pub title: String,
    /// Address of the old site, if that was known.
    pub site_url: Option<String>,
    pub at: i64,
    /// Slug or path now.
    pub slug: String,
    /// Slug of its collection now.
    pub now_in: Option<String>,
}

/// What earlier imports brought to a site, the latest last.
pub async fn known_in(conn: &mut SqliteConnection, site_id: &str) -> Result<Vec<Known>, DbError> {
    Ok(sqlx::query_as(
        "SELECT e.target_id AS id, e.collection, e.source, e.title, j.site_url,
                coalesce(j.finished_at, j.started_at, j.created_at) AS at,
                coalesce(i.slug, p.slug) AS slug, c.slug AS now_in
         FROM import_jobs j JOIN import_entries e ON e.job_id = j.id
         LEFT JOIN items i ON e.step = 'item' AND i.id = e.target_id AND i.deleted_at IS NULL
         LEFT JOIN collections c ON c.id = i.collection_id
         LEFT JOIN pages p ON e.step = 'page' AND p.id = e.target_id AND p.deleted_at IS NULL
         WHERE j.site_id = ? AND e.step IN ('item', 'page') AND e.state = 'done'
           AND coalesce(i.id, p.id) IS NOT NULL
         ORDER BY at, e.seq",
    )
    .bind(site_id)
    .fetch_all(conn)
    .await?)
}

/// Jobs that were done before `before`.
pub async fn done_before(pool: &SqlitePool, before: i64) -> Result<Vec<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM import_jobs WHERE state = 'done' AND NOT is_hidden AND finished_at < ?",
    )
    .bind(before)
    .fetch_all(pool)
    .await?)
}

/// Forget a job. What it imported stays.
pub async fn delete_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM import_jobs WHERE id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub seq: i64,
    pub step: Step,
    /// Key of the collection in the export.
    pub collection: String,
    /// Slug, path, address or key in the export.
    pub source: String,
    pub title: String,
    pub target_id: Option<String>,
    pub outcome: Outcome,
    pub live: Live,
    /// Revision of the draft as the import left it.
    pub revision: Option<i64>,
    pub detail: Option<String>,
    /// What taking this step back needs to know.
    pub memo: Option<String>,
}

#[derive(sqlx::FromRow)]
struct EntryRow {
    seq: i64,
    step: String,
    collection: String,
    source: String,
    title: String,
    target_id: Option<String>,
    state: String,
    live: i64,
    revision: Option<i64>,
    detail: Option<String>,
    memo: Option<String>,
}

fn to_entry(row: EntryRow) -> Result<Entry, DbError> {
    Ok(Entry {
        seq: row.seq,
        step: Step::parse(&row.step).ok_or(DbError::NotFound)?,
        collection: row.collection,
        source: row.source,
        title: row.title,
        target_id: row.target_id,
        outcome: Outcome::parse(&row.state).ok_or(DbError::NotFound)?,
        live: match row.live {
            0 => Live::No,
            1 => Live::Wanted,
            _ => Live::Yes,
        },
        revision: row.revision,
        detail: row.detail,
        memo: row.memo,
    })
}

/// Write down what a job will make. Replaces what was there.
pub async fn write_entries_in(
    conn: &mut SqliteConnection,
    job: &str,
    entries: &[Entry],
) -> Result<(), DbError> {
    sqlx::query("DELETE FROM import_entries WHERE job_id = ?")
        .bind(job)
        .execute(&mut *conn)
        .await?;
    // SQLite takes up to 32,766 values in one statement.
    for chunk in entries.chunks(1000) {
        let mut query = QueryBuilder::<Sqlite>::new(
            "INSERT INTO import_entries (job_id, seq, step, collection, source, title, target_id,
                                         state, live, revision, detail, memo) ",
        );
        query.push_values(chunk, |mut row, e| {
            row.push_bind(job)
                .push_bind(e.seq)
                .push_bind(e.step.as_str())
                .push_bind(&e.collection)
                .push_bind(&e.source)
                .push_bind(&e.title)
                .push_bind(&e.target_id)
                .push_bind(e.outcome.as_str())
                .push_bind(e.live.number())
                .push_bind(e.revision)
                .push_bind(&e.detail)
                .push_bind(&e.memo);
        });
        query.build().execute(&mut *conn).await?;
    }
    Ok(())
}

/// Store what became of an entry: everything but what it was made from.
pub async fn settle_in(
    conn: &mut SqliteConnection,
    job: &str,
    entry: &Entry,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE import_entries SET target_id = ?, state = ?, live = ?, revision = ?, detail = ?,
             memo = ? WHERE job_id = ? AND seq = ?",
    )
    .bind(&entry.target_id)
    .bind(entry.outcome.as_str())
    .bind(entry.live.number())
    .bind(entry.revision)
    .bind(&entry.detail)
    .bind(&entry.memo)
    .bind(job)
    .bind(entry.seq)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Every entry of a job, in order.
pub async fn entries(pool: &SqlitePool, job: &str) -> Result<Vec<Entry>, DbError> {
    let mut conn = pool.acquire().await?;
    entries_in(&mut conn, job).await
}

pub async fn entries_in(conn: &mut SqliteConnection, job: &str) -> Result<Vec<Entry>, DbError> {
    let rows: Vec<EntryRow> =
        sqlx::query_as("SELECT * FROM import_entries WHERE job_id = ? ORDER BY seq")
            .bind(job)
            .fetch_all(conn)
            .await?;
    rows.into_iter().map(to_entry).collect()
}

/// Which entries [`find`] returns.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub step: Option<Step>,
    pub outcome: Option<Outcome>,
    /// Only entries that say something went differently. Those that failed have
    /// to be asked for.
    pub with_detail: bool,
    /// The entries after this one.
    pub after: i64,
}

/// One page of entries, and how many there are in all.
pub async fn find(
    pool: &SqlitePool,
    job: &str,
    filter: &Filter,
    limit: i64,
) -> Result<(Vec<Entry>, i64), DbError> {
    const WHERE: &str = "FROM import_entries WHERE job_id = ?1
         AND (?2 IS NULL OR step = ?2) AND (?3 IS NULL OR state = ?3)
         AND (NOT ?4 OR (detail IS NOT NULL AND (state <> 'failed' OR ?3 IS NOT NULL)))";
    let step = filter.step.map(Step::as_str);
    let outcome = filter.outcome.map(Outcome::as_str);
    let count = sqlx::AssertSqlSafe(format!("SELECT count(*) {WHERE}"));
    let total: i64 = sqlx::query_scalar(count)
        .bind(job)
        .bind(step)
        .bind(outcome)
        .bind(filter.with_detail)
        .fetch_one(pool)
        .await?;
    let page = sqlx::AssertSqlSafe(format!(
        "SELECT * {WHERE} AND seq > ?5 ORDER BY seq LIMIT ?6"
    ));
    let rows: Vec<EntryRow> = sqlx::query_as(page)
        .bind(job)
        .bind(step)
        .bind(outcome)
        .bind(filter.with_detail)
        .bind(filter.after)
        .bind(limit)
        .fetch_all(pool)
        .await?;
    let list = rows.into_iter().map(to_entry).collect::<Result<_, _>>()?;
    Ok((list, total))
}

/// How many entries of a step came to what.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Count {
    pub step: String,
    pub state: String,
    pub live: i64,
    /// Files that another site has. The rest came in the export.
    pub away: bool,
    pub entries: i64,
}

pub async fn counts(pool: &SqlitePool, job: &str) -> Result<Vec<Count>, DbError> {
    Ok(sqlx::query_as(
        "SELECT step, state, live, step = 'file' AND source LIKE 'http%://%' AS away,
                count(*) AS entries
         FROM import_entries WHERE job_id = ? GROUP BY step, state, live, away",
    )
    .bind(job)
    .fetch_all(pool)
    .await?)
}

/// Everything on a site that has an address or could get one, to plan around.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Taken {
    /// Paths of pages: of the draft and of the live version.
    pub pages: Vec<String>,
    /// Where redirects start, and old addresses that pages list themselves.
    /// Those that wait for something in the trash are free.
    pub sources: Vec<String>,
    /// Collection, id and slug of every item outside the trash. An item whose
    /// live version has another slug is here twice.
    pub items: Vec<(String, String, String)>,
    /// Paths of drafts, and of things in the trash, that nobody but their
    /// editors ever sees and that wait for no date and no review.
    pub yielding: Vec<String>,
}

/// See [`Taken::yielding`]. The index of the addresses in use covers what is
/// published, so the last part has to say that this is what it looks for.
pub(crate) const YIELDING: &str = concat!(
    "
    WITH hidden AS (
        SELECT id, slug AS path FROM pages
        WHERE site_id = ?1 AND page_kind = 'page' AND published_at IS NULL AND slug <> ''
        UNION ALL
        SELECT i.id, ",
    crate::item_path!("c.route", "i.slug"),
    " FROM items i
        JOIN collections c ON c.id = i.collection_id
        WHERE c.site_id = ?1 AND c.route IS NOT NULL AND i.published_at IS NULL)
    SELECT path FROM hidden h
    WHERE NOT EXISTS (SELECT 1 FROM schedules s
                      WHERE s.target_id = h.id AND s.status = 'pending')
      AND NOT EXISTS (SELECT 1 FROM approvals a
                      WHERE a.target_id = h.id AND a.status IN ('in_review', 'approved'))
      AND NOT EXISTS (SELECT 1 FROM pages p
                      WHERE p.site_id = ?1 AND p.published_slug = h.path
                        AND p.published_at IS NOT NULL)"
);

/// Ends with the request that asked for it.
pub async fn taken_in(conn: &mut SqliteConnection, site_id: &str) -> Result<Taken, DbError> {
    let watch = Watch::over(conn).await?;
    let pages = sqlx::query_scalar(
        "SELECT slug FROM pages WHERE site_id = ?1 AND page_kind = 'page'
         UNION SELECT published_slug FROM pages
               WHERE site_id = ?1 AND page_kind = 'page' AND published_slug IS NOT NULL",
    )
    .bind(site_id)
    .fetch_all(&mut *conn)
    .await?;
    let sources = sqlx::query_scalar(
        "SELECT r.source FROM redirects r
               LEFT JOIN pages p ON p.id = r.target_id LEFT JOIN items i ON i.id = r.target_id
               WHERE r.site_id = ?1 AND p.deleted_at IS NULL AND i.deleted_at IS NULL
         UNION SELECT j.value FROM pages p, json_each(p.seo_json, '$.gesso_redirects') j
               WHERE p.site_id = ?1
         UNION SELECT j.value FROM pages p, json_each(p.published_seo_json, '$.gesso_redirects') j
               WHERE p.site_id = ?1",
    )
    .bind(site_id)
    .fetch_all(&mut *conn)
    .await?;
    let items = sqlx::query_as(
        "SELECT i.collection_id, i.id, i.slug FROM items i JOIN collections c
           ON c.id = i.collection_id WHERE c.site_id = ?1 AND i.deleted_at IS NULL
         UNION SELECT i.collection_id, i.id, i.published_slug FROM items i JOIN collections c
           ON c.id = i.collection_id
         WHERE c.site_id = ?1 AND i.deleted_at IS NULL AND i.published_slug IS NOT NULL",
    )
    .bind(site_id)
    .fetch_all(&mut *conn)
    .await?;
    let yielding = sqlx::query_scalar(YIELDING)
        .bind(site_id)
        .fetch_all(&mut *conn)
        .await?;
    watch.done(conn).await?;
    Ok(Taken {
        pages,
        sources,
        items,
        yielding,
    })
}

/// Make whatever has the address `path`, and is not public, leave it. Returns
/// its id, its title and the address it has now, or `None` when nothing is
/// there, visitors see it, or it waits for a date or a review by now.
pub async fn move_aside_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    path: &str,
    by: &Author<'_>,
) -> Result<Option<(Target, String, String)>, DbError> {
    let Some(found) = addresses::in_the_way(conn, site_id, path, None).await? else {
        return Ok(None);
    };
    let target = match (found.kind, &found.id) {
        ("page", Some(id)) => Target::page(id),
        ("item", Some(id)) => Target::item(id),
        _ => return Ok(None),
    };
    let is_live: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pages WHERE id = ?1 AND published_at IS NOT NULL
                        UNION ALL SELECT 1 FROM items WHERE id = ?1 AND published_at IS NOT NULL)",
    )
    .bind(&target.id)
    .fetch_one(&mut *conn)
    .await?;
    if is_live || is_waiting(conn, &target).await? {
        return Ok(None);
    }
    let free = addresses::free_path_in(conn, site_id, path).await?;
    readdress_in(conn, &target, &free, by).await?;
    Ok(Some((target, found.title, free)))
}

/// Whether a draft is planned for a date, or with somebody for review.
pub async fn is_waiting(conn: &mut SqliteConnection, target: &Target) -> Result<bool, DbError> {
    let planned: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM schedules WHERE target_id = ? AND status = 'pending')",
    )
    .bind(&target.id)
    .fetch_one(&mut *conn)
    .await?;
    Ok(planned || approvals::is_open(conn, target).await?)
}

/// Give what [`move_aside_in`] moved its address back. False when it is not
/// where it was put, or something else has the address.
pub async fn move_back_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    id: &str,
    (from, back): (&str, &str),
    by: &Author<'_>,
) -> Result<bool, DbError> {
    let there: Option<String> = sqlx::query_scalar(concat!(
        "SELECT 'page' FROM pages WHERE id = ?1 AND slug = ?2
         UNION ALL SELECT 'item' FROM items i JOIN collections c ON c.id = i.collection_id
                   WHERE i.id = ?1 AND ",
        crate::item_path!("c.route", "i.slug"),
        " = ?2",
    ))
    .bind(id)
    .bind(from)
    .fetch_optional(&mut *conn)
    .await?;
    let target = match there.as_deref() {
        Some("page") => Target::page(id),
        Some(_) => Target::item(id),
        None => return Ok(false),
    };
    let taken = addresses::in_the_way(conn, site_id, back, Some(&target)).await?;
    if taken.is_some() {
        return Ok(false);
    }
    readdress_in(conn, &target, back, by).await?;
    Ok(true)
}

/// Change the address of something that is not public. What is in the trash has
/// no draft anybody works on, so nothing is signed there.
async fn readdress_in(
    conn: &mut SqliteConnection,
    target: &Target,
    path: &str,
    by: &Author<'_>,
) -> Result<(), DbError> {
    let slug = path.rsplit('/').next().unwrap_or(path);
    if target.kind == TargetKind::Page {
        if pages::get_in(conn, &target.id).await?.is_some() {
            let right = Right::Allowed(Because::NoLook);
            pages::rename_in(conn, &target.id, None, Some(path), by, right).await?;
        } else {
            sqlx::query("UPDATE pages SET slug = ? WHERE id = ?")
                .bind(path)
                .bind(&target.id)
                .execute(conn)
                .await?;
        }
        return Ok(());
    }
    match items::get_in(conn, &target.id).await? {
        Some(mut item) => {
            slug.clone_into(&mut item.slug);
            // It is as old as it was.
            items::complete_in(conn, &item, by).await?;
        }
        None => {
            sqlx::query("UPDATE items SET slug = ? WHERE id = ?")
                .bind(slug)
                .bind(&target.id)
                .execute(conn)
                .await?;
        }
    }
    Ok(())
}

/// Somebody who can stand behind an imported writer.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, sqlx::FromRow)]
pub struct Member {
    pub id: String,
    pub name: String,
    #[serde(skip)]
    pub email: Option<String>,
}

pub async fn members(pool: &SqlitePool) -> Result<Vec<Member>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, coalesce(display_name, name) AS name, email FROM users
         ORDER BY created_at, id",
    )
    .fetch_all(pool)
    .await?)
}

/// An imported item, page or template as it is now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct Present {
    pub revision: i64,
    pub trashed: bool,
    pub live: bool,
}

/// `None` when it is gone.
pub async fn present_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Present>, DbError> {
    Ok(sqlx::query_as(
        "SELECT revision, deleted_at IS NOT NULL AS trashed, published_at IS NOT NULL AS live
         FROM items WHERE id = ?1
         UNION ALL
         SELECT revision, deleted_at IS NOT NULL, published_at IS NOT NULL
         FROM pages WHERE id = ?1",
    )
    .bind(id)
    .fetch_optional(conn)
    .await?)
}

/// Somebody put it online or planned that. An import records neither for each
/// thing it makes, and a plan that comes due says `scheduled`.
macro_rules! put_online_by_hand {
    ($id:literal) => {
        concat!(
            "EXISTS (SELECT 1 FROM audit_log a WHERE a.subject = ",
            $id,
            " AND (a.event IN ('item.schedule', 'page.schedule', 'item.put_back', 'page.put_back')
                   OR a.event IN ('item.publish', 'page.publish')
                      AND coalesce(a.detail, '') <> 'scheduled'))"
        )
    };
}

/// It has comments, was sent for review, or waits for the answer to a request.
macro_rules! discussed {
    ($id:literal) => {
        concat!(
            "(EXISTS (SELECT 1 FROM comment_threads WHERE target_id = ",
            $id,
            ") OR EXISTS (SELECT 1 FROM review_history WHERE target_id = ",
            $id,
            ") OR EXISTS (SELECT 1 FROM review_requests WHERE status = 'pending' AND target_id = ",
            $id,
            "))"
        )
    };
}

/// What people did with something of an import since.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::FromRow)]
pub struct Touched {
    /// Visitors see it, or will on a day somebody chose, and not only because
    /// the import said so.
    pub published: bool,
    pub discussed: bool,
}

pub async fn touched_in(conn: &mut SqliteConnection, id: &str) -> Result<Touched, DbError> {
    Ok(sqlx::query_as(concat!(
        "SELECT (EXISTS (SELECT 1 FROM items WHERE id = ?1 AND published_at IS NOT NULL
                         UNION ALL
                         SELECT 1 FROM pages WHERE id = ?1 AND published_at IS NOT NULL
                         UNION ALL
                         SELECT 1 FROM schedules WHERE target_id = ?1 AND status = 'pending')
                 AND ",
        put_online_by_hand!("?1"),
        ") AS published, ",
        discussed!("?1"),
        " AS discussed"
    ))
    .bind(id)
    .fetch_one(conn)
    .await?)
}

/// Whether visitors see something now that an import made: a page or an item,
/// also one that somebody published later, an old address that leads to one,
/// the menu or the start page.
pub async fn is_public_in(conn: &mut SqliteConnection, job: &str) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (
             SELECT 1 FROM import_entries e WHERE e.job_id = ? AND e.state = 'done'
                 AND (e.step IN ('look', 'front')
                      OR e.step IN ('item', 'page', 'template', 'list', 'home', 'redirect')
                         AND (EXISTS (SELECT 1 FROM items i WHERE i.id = e.target_id
                                          AND i.published_at IS NOT NULL)
                              OR EXISTS (SELECT 1 FROM pages p WHERE p.id = e.target_id
                                             AND p.published_at IS NOT NULL))))",
    )
    .bind(job)
    .fetch_one(conn)
    .await?)
}

/// End every undo that runs on a site. Whoever goes on with it has to ask again.
pub async fn stop_undoing_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    problem: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE import_jobs SET state = 'failed', problem = ?, tries = 0, updated_at = ?
         WHERE site_id = ? AND state = 'undoing'",
    )
    .bind(problem)
    .bind(now_ms())
    .bind(site_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Something that keeps an import from being taken back.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, sqlx::FromRow)]
pub struct Blocker {
    /// `edited` since the import, `published` or scheduled by somebody since,
    /// `discussed` in comments or a review, `added` to a collection it made,
    /// has a `value` in a field it made, or `refers` to something it made.
    /// See [`said_in`] for `said`, `offered` and `rules`.
    pub reason: String,
    /// `item`, `page`, `item_template`, `collection`, or a `change` for many.
    pub kind: String,
    pub id: String,
    pub title: String,
    pub trashed: bool,
}

/// What people did with an import since. Things of the import that are in the
/// trash or gone do not count.
pub async fn blockers_in(
    conn: &mut SqliteConnection,
    job: &str,
    site_id: &str,
) -> Result<Vec<Blocker>, DbError> {
    let sql = concat!(
        "WITH made AS MATERIALIZED (
             SELECT step, target_id AS id, revision FROM import_entries
             WHERE job_id = ?1 AND state = 'done' AND target_id IS NOT NULL
               AND step NOT IN ('file', 'link', 'redirect', 'front')),
         named AS MATERIALIZED (
             SELECT i.id, i.collection_id, i.revision, i.data_json, i.published_data_json,
                    i.deleted_at IS NOT NULL AS trashed, i.published_at IS NOT NULL AS is_live,
                    i.id IN (SELECT id FROM made WHERE step = 'item') AS ours, ",
        crate::targets::item_title!(),
        " AS title
             FROM items i JOIN collections c ON c.id = i.collection_id WHERE c.site_id = ?2)
         SELECT * FROM (
             SELECT CASE WHEN i.revision <> m.revision THEN 'edited'
                         WHEN (i.is_live OR EXISTS (SELECT 1 FROM schedules s
                                   WHERE s.target_id = i.id AND s.status = 'pending')) AND ",
        put_online_by_hand!("i.id"),
        "                THEN 'published'
                         WHEN ",
        discussed!("i.id"),
        "                THEN 'discussed' END AS reason,
                    'item' AS kind, i.id, i.title, 0 AS trashed
             FROM named i JOIN made m ON m.id = i.id AND m.step = 'item' WHERE NOT i.trashed
             UNION ALL
             SELECT CASE WHEN p.revision <> m.revision THEN 'edited'
                         WHEN (p.published_at IS NOT NULL OR EXISTS (SELECT 1 FROM schedules s
                                   WHERE s.target_id = p.id AND s.status = 'pending')) AND ",
        put_online_by_hand!("p.id"),
        "                THEN 'published'
                         WHEN ",
        discussed!("p.id"),
        "                THEN 'discussed' END, p.page_kind, p.id, p.title, 0
             FROM pages p
             JOIN made m ON m.id = p.id AND m.step IN ('page', 'template', 'list', 'home')
             WHERE p.deleted_at IS NULL)
         WHERE reason IS NOT NULL
         UNION ALL
         SELECT 'added', 'item', i.id, i.title, i.trashed FROM named i
         WHERE NOT i.ours
           AND i.collection_id IN (SELECT id FROM made WHERE step = 'collection')
         UNION ALL
         SELECT 'value', 'item', i.id, i.title, i.trashed
         FROM named i JOIN fields f ON f.collection_id = i.collection_id
         JOIN made m ON m.id = f.id AND m.step = 'field'
         WHERE NOT i.ours AND json_extract(i.data_json, '$.' || f.key) IS NOT NULL
           AND i.collection_id NOT IN (SELECT id FROM made WHERE step = 'collection')
         UNION ALL
         SELECT DISTINCT 'refers', 'item', i.id, i.title, 0
         FROM named i, json_tree(json_array(json(i.data_json),
                                 json(coalesce(i.published_data_json, 'null')))) j
         WHERE NOT i.ours AND NOT i.trashed AND j.type = 'text'
           AND i.collection_id NOT IN (SELECT id FROM made WHERE step = 'collection')
           AND j.atom IN (SELECT id FROM made WHERE step = 'item')"
    );
    Ok(sqlx::query_as(sql)
        .bind(job)
        .bind(site_id)
        .fetch_all(conn)
        .await?)
}

/// What head office said for many locations since an import brought them: a
/// change that was not taken back, who offers an entry and what it costs
/// there, and the rules for all. Nothing of it is in the entries themselves,
/// and all of it would go with them.
pub async fn said_in(
    conn: &mut SqliteConnection,
    job: &str,
    site_id: &str,
) -> Result<Vec<Blocker>, DbError> {
    let sql = concat!(
        "WITH made AS MATERIALIZED (
             SELECT step, target_id AS id FROM import_entries
             WHERE job_id = ?1 AND state = 'done' AND step IN ('item', 'collection')),
         since AS MATERIALIZED (
             SELECT coalesce(finished_at, updated_at) AS at FROM import_jobs WHERE id = ?1),
         home AS MATERIALIZED (
             SELECT s.collection_id AS id FROM location_sites s
             JOIN made m ON m.id = s.collection_id WHERE s.site_id = ?2),
         named AS MATERIALIZED (
             SELECT i.id, ",
        crate::targets::item_title!(),
        " AS title FROM items i JOIN collections c ON c.id = i.collection_id
             JOIN made m ON m.id = i.id AND m.step = 'item' WHERE i.deleted_at IS NULL)
         SELECT 'said' AS reason, 'change' AS kind, l.id, l.title, 0 AS trashed
         FROM location_changes l, since
         WHERE l.site_id = ?2 AND l.created_at >= since.at AND l.back_at IS NULL
           AND (EXISTS (SELECT 1 FROM home)
                OR EXISTS (SELECT 1 FROM json_tree(json_array(json(l.act), json(l.at),
                                                              json(coalesce(l.few, '[]')))) j
                           WHERE j.type = 'text' AND j.atom IN (SELECT id FROM made)))
         UNION ALL
         SELECT 'offered', 'item', n.id, n.title, 0 FROM named n, since
         WHERE EXISTS (SELECT 1 FROM location_offers o WHERE o.item_id = n.id
                           AND o.updated_at > since.at)
            OR EXISTS (SELECT 1 FROM location_offers o WHERE o.location_id = n.id
                           AND o.updated_at > since.at)
            OR EXISTS (SELECT 1 FROM audit_log a WHERE a.subject = n.id
                           AND a.event = 'location.where')
         UNION ALL
         SELECT 'rules', 'collection', c.id, c.name, 0 FROM home h
         JOIN collections c ON c.id = h.id
         WHERE EXISTS (SELECT 1 FROM audit_log a WHERE a.subject = h.id
                           AND a.event = 'location.rules')"
    );
    Ok(sqlx::query_as(sql)
        .bind(job)
        .bind(site_id)
        .fetch_all(conn)
        .await?)
}

/// Items in a collection, the ones in the trash included.
/// How many entries an import made in one collection of the export.
pub async fn made_in(
    conn: &mut SqliteConnection,
    job: &str,
    collection: &str,
) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM import_entries
         WHERE job_id = ? AND collection = ? AND step = 'item' AND state = 'done'",
    )
    .bind(job)
    .bind(collection)
    .fetch_one(conn)
    .await?)
}

pub async fn items_in(conn: &mut SqliteConnection, collection_id: &str) -> Result<i64, DbError> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM items WHERE collection_id = ?")
            .bind(collection_id)
            .fetch_one(conn)
            .await?,
    )
}

/// Jobs that were left alone since `before` and never made anything.
pub async fn stale(pool: &SqlitePool, before: i64) -> Result<Vec<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM import_jobs WHERE started_at IS NULL AND updated_at < ?
           AND state IN ('review', 'cancelled', 'failed')",
    )
    .bind(before)
    .fetch_all(pool)
    .await?)
}

/// Jobs of a site that still keep an uploaded file. One that could not be read
/// does not.
pub async fn count_open_in(conn: &mut SqliteConnection, site_id: &str) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM import_jobs
         WHERE site_id = ? AND state NOT IN ('done', 'undone')
             AND NOT (state = 'failed' AND started_at IS NULL)",
    )
    .bind(site_id)
    .fetch_one(conn)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{collections, published, redirects};
    use gesso_core::content::{new_id, Collection, Item, ItemStatus, Page};
    use serde_json::{json, Map};
    use std::collections::HashMap;

    async fn job(pool: &SqlitePool) -> String {
        let site = new_id();
        sqlx::query("INSERT INTO sites (id, name, domain, created_at) VALUES (?, 'S', ?, 0)")
            .bind(&site)
            .bind(format!("{}.test", site.to_lowercase()))
            .execute(pool)
            .await
            .unwrap();
        let user = new_id();
        sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES (?, ?, 'owner', 0)")
            .bind(&user)
            .bind(&user)
            .execute(pool)
            .await
            .unwrap();
        let id = new_id();
        let new = NewJob {
            id: &id,
            site_id: &site,
            user_id: &user,
            source: "export.xml",
            is_feed: false,
            site_url: None,
        };
        create_in(&mut pool.acquire().await.unwrap(), &new)
            .await
            .unwrap();
        id
    }

    fn entry(seq: i64, step: Step) -> Entry {
        Entry {
            seq,
            step,
            collection: "posts".into(),
            source: format!("s{seq}"),
            title: "T".into(),
            target_id: Some(new_id()),
            outcome: Outcome::Pending,
            live: Live::Wanted,
            revision: None,
            detail: None,
            memo: None,
        }
    }

    #[tokio::test]
    async fn a_job_moves_only_from_where_it_is() {
        let pool = crate::connect("sqlite::memory:").await.unwrap();
        let id = job(&pool).await;
        let mut conn = pool.acquire().await.unwrap();
        for state in [
            State::Review,
            State::Running,
            State::Cancelled,
            State::Failed,
            State::Done,
            State::Undoing,
            State::Undone,
            State::Reading,
        ] {
            let now = get_in(&mut conn, &id).await.unwrap().unwrap().state;
            assert!(!go(&mut conn, &id, &[state], state, None).await.unwrap());
            assert!(go(&mut conn, &id, &[now], state, Some("why"))
                .await
                .unwrap());
            let job = get_in(&mut conn, &id).await.unwrap().unwrap();
            assert_eq!((job.state, job.problem.as_deref()), (state, Some("why")));
        }
        let job = get_in(&mut conn, &id).await.unwrap().unwrap();
        assert!(job.started_at.is_some() && job.finished_at.is_some() && job.is_undo);
        drop(conn);
        let next = |states: &'static [State]| next(&pool, states);
        assert_eq!(next(&[State::Reading]).await.unwrap().unwrap().id, id);
        assert!(next(&[State::Running, State::Undoing])
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn starts_are_counted_until_somebody_moves_the_job_on() {
        let pool = crate::connect("sqlite::memory:").await.unwrap();
        let id = job(&pool).await;
        assert_eq!(add_try(&pool, &id).await.unwrap(), 1);
        assert_eq!(add_try(&pool, &id).await.unwrap(), 2);
        let mut conn = pool.acquire().await.unwrap();
        assert!(!hold_in(&mut conn, &id, State::Running).await.unwrap());
        assert!(hold_in(&mut conn, &id, State::Reading).await.unwrap());
        assert_eq!(get_in(&mut conn, &id).await.unwrap().unwrap().tries, 2);
        drop(conn);
        forgive_try(&pool, &id).await.unwrap();
        assert_eq!(get(&pool, &id).await.unwrap().unwrap().tries, 1);
        let mut conn = pool.acquire().await.unwrap();
        go(&mut conn, &id, &[State::Reading], State::Running, None)
            .await
            .unwrap();
        assert_eq!(get_in(&mut conn, &id).await.unwrap().unwrap().tries, 0);
    }

    #[tokio::test]
    async fn what_nobody_sees_makes_room_and_comes_back() {
        let pool = crate::connect("sqlite::memory:").await.unwrap();
        let id = job(&pool).await;
        let site = get(&pool, &id).await.unwrap().unwrap().site_id;
        let mut conn = pool.acquire().await.unwrap();
        let by = Author::default();
        let mut made = HashMap::new();
        for slug in ["about", "live", "gone", "waits", "asked"] {
            let page = Page {
                id: new_id(),
                site_id: site.clone(),
                slug: slug.into(),
                title: slug.into(),
                tree: crate::pages::sample_tree(),
                seo: Map::new(),
                updated_at: 0,
            };
            let page = pages::create_in(&mut conn, page, Right::Design)
                .await
                .unwrap();
            made.insert(slug, page.id);
        }
        published::publish_page_in(&mut conn, &made["live"], published::Approval::Required)
            .await
            .unwrap();
        pages::trash_in(&mut conn, &made["gone"]).await.unwrap();
        let at = "2099-01-01T00:00:00.000Z";
        sqlx::query(
            "INSERT INTO schedules (target_kind, target_id, actor, publish_at, due_at, bypass)
             SELECT 'page', ?, id, ?, 4070908800000, 0 FROM users",
        )
        .bind(&made["waits"])
        .bind(at)
        .execute(&mut *conn)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO approvals (target_kind, target_id, status, revision, note)
             VALUES ('page', ?, 'in_review', 'r', '')",
        )
        .bind(&made["asked"])
        .execute(&mut *conn)
        .await
        .unwrap();
        let mut found = taken_in(&mut conn, &site).await.unwrap().yielding;
        found.sort();
        assert_eq!(found, ["about", "gone"]);

        // The plan can be older than the schedule or the review.
        for slug in ["live", "waits", "asked"] {
            let aside = move_aside_in(&mut conn, &site, slug, &by).await.unwrap();
            assert_eq!(aside, None, "{slug}");
        }
        for slug in ["about", "gone"] {
            let (target, title, now) = move_aside_in(&mut conn, &site, slug, &by)
                .await
                .unwrap()
                .unwrap();
            assert_eq!((&target.id, title.as_str()), (&made[slug], slug));
            assert_eq!(now, format!("{slug}-2"));
            let way = addresses::in_the_way(&mut conn, &site, slug, None).await;
            assert_eq!(way.unwrap(), None);
            // Only from where it was put.
            let id = target.id.as_str();
            for (from, is_back) in [("elsewhere", false), (now.as_str(), true)] {
                let back = move_back_in(&mut conn, &site, id, (from, slug), &by).await;
                assert_eq!(back.unwrap(), is_back);
            }
            let way = addresses::in_the_way(&mut conn, &site, slug, None).await;
            assert_eq!(way.unwrap().unwrap().id.as_deref(), Some(id));
        }
    }

    #[tokio::test]
    async fn what_came_in_is_known_as_long_as_it_is_there() {
        let pool = crate::connect("sqlite::memory:").await.unwrap();
        let id = job(&pool).await;
        let site = get(&pool, &id).await.unwrap().unwrap().site_id;
        let mut conn = pool.acquire().await.unwrap();
        let mut entries = Vec::new();
        for (seq, slug) in ["about", "team"].into_iter().enumerate() {
            let page = Page {
                id: new_id(),
                site_id: site.clone(),
                slug: slug.into(),
                title: "Now".into(),
                tree: crate::pages::sample_tree(),
                seo: Map::new(),
                updated_at: 0,
            };
            let mut e = entry(seq as i64 + 1, Step::Page);
            e.collection = String::new();
            e.target_id = Some(
                pages::create_in(&mut conn, page, Right::Design)
                    .await
                    .unwrap()
                    .id,
            );
            e.outcome = Outcome::Done;
            entries.push(e);
        }
        entries.push(entry(3, Step::File));
        write_entries_in(&mut conn, &id, &entries).await.unwrap();
        set_site_url(&mut conn, &id, "https://old.example")
            .await
            .unwrap();
        set_site_url(&mut conn, &id, "https://other.example")
            .await
            .unwrap();
        for state in [State::Running, State::Done] {
            let now = get_in(&mut conn, &id).await.unwrap().unwrap().state;
            assert!(go(&mut conn, &id, &[now], state, None).await.unwrap());
        }

        // Also after somebody has taken the import off the list.
        hide_in(&mut conn, &id).await.unwrap();
        assert_eq!(get_in(&mut conn, &id).await.unwrap(), None);
        let known = known_in(&mut conn, &site).await.unwrap();
        let first = &known[0];
        assert_eq!(
            (first.source.as_str(), first.slug.as_str()),
            ("s1", "about")
        );
        assert_eq!(first.site_url.as_deref(), Some("https://old.example"));
        assert_eq!(known.len(), 2);
        let team = entries[1].target_id.as_deref().unwrap();
        pages::trash_in(&mut conn, team).await.unwrap();
        assert_eq!(known_in(&mut conn, &site).await.unwrap().len(), 1);
        drop(conn);
        assert!(list(&pool, &site, 9).await.unwrap().is_empty());
        assert!(ids(&pool).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn everything_with_an_address_is_found() {
        let pool = crate::connect("sqlite::memory:").await.unwrap();
        let id = job(&pool).await;
        let site = get(&pool, &id).await.unwrap().unwrap().site_id;
        let mut conn = pool.acquire().await.unwrap();
        let page = |slug: &str, old: &str| Page {
            id: new_id(),
            site_id: site.clone(),
            slug: slug.into(),
            title: "T".into(),
            tree: crate::pages::sample_tree(),
            seo: Map::from_iter([("gesso_redirects".to_owned(), json!([old]))]),
            updated_at: 0,
        };
        let about = pages::create_in(&mut conn, page("about", "who"), Right::Design)
            .await
            .unwrap();
        published::publish_page_in(&mut conn, &about.id, published::Approval::Required)
            .await
            .unwrap();
        pages::rename_in(
            &mut conn,
            &about.id,
            None,
            Some("team"),
            &Author::default(),
            Right::Design,
        )
        .await
        .unwrap();
        let posts = Collection {
            id: new_id(),
            site_id: site.clone(),
            name: "Posts".into(),
            slug: "posts".into(),
            ..Collection::default()
        };
        collections::create_in(&mut conn, posts.clone())
            .await
            .unwrap();
        pages::create_template_in(&mut conn, &posts.id, page("", "x"), Right::Design)
            .await
            .unwrap();
        let mut ids = Vec::new();
        for slug in ["a", "b"] {
            let item = Item {
                id: new_id(),
                collection_id: posts.id.clone(),
                slug: slug.into(),
                status: ItemStatus::Published,
                updated_at: 7,
                ..Item::default()
            };
            ids.push(items::create_in(&mut conn, item).await.unwrap().id);
        }
        let mut item = items::get_in(&mut conn, &ids[0]).await.unwrap().unwrap();
        item.slug = "c".into();
        let item = items::complete_in(&mut conn, &item, &Author::default())
            .await
            .unwrap();
        assert_eq!((item.updated_at, item.revision), (7, 2));
        let stored = items::get_in(&mut conn, &item.id).await.unwrap().unwrap();
        assert_eq!(stored.updated_at, 7);
        let gone = gesso_core::content::Target::item(&ids[1]);
        redirects::add_in(&mut conn, &site, "before", &gone)
            .await
            .unwrap();
        items::trash_in(&mut conn, &ids[1]).await.unwrap();
        let target = gesso_core::content::Target::page(&about.id);
        redirects::add_in(&mut conn, &site, "Old/Page.html", &target)
            .await
            .unwrap();
        let mut taken = taken_in(&mut conn, &site).await.unwrap();
        taken.pages.sort();
        taken.sources.sort();
        assert_eq!(taken.pages, ["about", "team"]);
        assert_eq!(taken.sources, ["Old/Page.html", "who", "x"]);
        let items = ["a", "c"].map(|slug| (posts.id.clone(), ids[0].clone(), slug.to_owned()));
        assert_eq!(taken.items, items);
        for (to, was_there) in [("else", false), (about.id.as_str(), true)] {
            let gone = redirects::delete_in(&mut conn, &site, "Old/Page.html", to)
                .await
                .unwrap();
            assert_eq!(gone, was_there);
        }
    }

    #[tokio::test]
    async fn entries_are_counted_filtered_and_paged() {
        let pool = crate::connect("sqlite::memory:").await.unwrap();
        let id = job(&pool).await;
        let mut list: Vec<Entry> = (1..=2500).map(|n| entry(n, Step::Item)).collect();
        list.push(entry(2501, Step::Redirect));
        let mut conn = pool.acquire().await.unwrap();
        for _ in 0..2 {
            write_entries_in(&mut conn, &id, &list).await.unwrap();
        }
        let first = Entry {
            outcome: Outcome::Failed,
            live: Live::No,
            detail: Some("Too long.".into()),
            revision: Some(3),
            ..list[0].clone()
        };
        settle_in(&mut conn, &id, &first).await.unwrap();
        drop(conn);
        let all = entries(&pool, &id).await.unwrap();
        assert_eq!((all.len(), &all[0], &all[1]), (2501, &first, &list[1]));
        let filter = Filter {
            step: Some(Step::Item),
            after: 2,
            ..Filter::default()
        };
        let (page, total) = find(&pool, &id, &filter, 10).await.unwrap();
        assert_eq!((page.len(), page[0].seq, total), (10, 3, 2500));
        let filter = Filter {
            outcome: Some(Outcome::Failed),
            with_detail: true,
            ..Filter::default()
        };
        assert_eq!(
            find(&pool, &id, &filter, 10).await.unwrap(),
            (vec![first], 1)
        );
        let filter = Filter {
            with_detail: true,
            ..Filter::default()
        };
        assert_eq!(find(&pool, &id, &filter, 10).await.unwrap(), (vec![], 0));
        let mut counts = counts(&pool, &id).await.unwrap();
        counts.sort_by_key(|c| c.entries);
        assert_eq!(counts[2].entries, 2499);
        delete_in(&mut pool.acquire().await.unwrap(), &id)
            .await
            .unwrap();
        assert!(entries(&pool, &id).await.unwrap().is_empty());
    }
}
