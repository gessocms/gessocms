//! Imports of whole sites: the job, and an entry for everything it makes.
//!
//! The entries are written before the first one is carried out. A batch of work
//! and the entries it settles are stored in one transaction, so a job that was
//! cut off goes on with the first entry that is still pending.

use crate::{now_ms, DbError};
use gesso_core::content::validate_id;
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

/// What an entry makes, in the order the steps are taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    Collection,
    Field,
    File,
    Item,
    /// References to items that did not exist yet when the item was made.
    Link,
    Page,
    Template,
    List,
    Home,
    Redirect,
    /// The start page of the import takes the place of the one of the site,
    /// which is the target.
    Front,
}

impl Step {
    pub const ALL: [Self; 11] = [
        Self::Collection,
        Self::Field,
        Self::File,
        Self::Item,
        Self::Link,
        Self::Page,
        Self::Template,
        Self::List,
        Self::Home,
        Self::Redirect,
        Self::Front,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Collection => "collection",
            Self::Field => "field",
            Self::File => "file",
            Self::Item => "item",
            Self::Link => "link",
            Self::Page => "page",
            Self::Template => "template",
            Self::List => "list",
            Self::Home => "home",
            Self::Redirect => "redirect",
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
                                  created_at, updated_at)
         VALUES (?, ?, ?, 'reading', ?, ?, ?, ?, ?)",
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
    let row: Option<JobRow> = sqlx::query_as("SELECT * FROM import_jobs WHERE id = ?")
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
         FROM import_jobs WHERE site_id = ? ORDER BY created_at DESC, id DESC LIMIT ?",
    )
    .bind(site_id)
    .bind(limit)
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(to_job).collect()
}

/// Ids of all jobs, to find folders nobody needs any more.
pub async fn ids(pool: &SqlitePool) -> Result<Vec<String>, DbError> {
    Ok(sqlx::query_scalar("SELECT id FROM import_jobs")
        .fetch_all(pool)
        .await?)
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
            .fetch_optional(pool)
            .await?;
    tries.ok_or(DbError::NotFound)
}

/// The server stops in good order while it works on this job, so the start
/// it made on it does not count as one that went wrong.
pub async fn forgive_try(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE import_jobs SET tries = tries - 1 WHERE id = ? AND tries > 0")
        .bind(id)
        .execute(pool)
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
                                         state, live, revision, detail) ",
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
                .push_bind(&e.detail);
        });
        query.build().execute(&mut *conn).await?;
    }
    Ok(())
}

/// Store what became of an entry: its target, outcome, publishing, revision
/// and detail.
pub async fn settle_in(
    conn: &mut SqliteConnection,
    job: &str,
    entry: &Entry,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE import_entries SET target_id = ?, state = ?, live = ?, revision = ?, detail = ?
         WHERE job_id = ? AND seq = ?",
    )
    .bind(&entry.target_id)
    .bind(entry.outcome.as_str())
    .bind(entry.live.number())
    .bind(entry.revision)
    .bind(&entry.detail)
    .bind(job)
    .bind(entry.seq)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

/// Every entry of a job, in order.
pub async fn entries(pool: &SqlitePool, job: &str) -> Result<Vec<Entry>, DbError> {
    let rows: Vec<EntryRow> =
        sqlx::query_as("SELECT * FROM import_entries WHERE job_id = ? ORDER BY seq")
            .bind(job)
            .fetch_all(pool)
            .await?;
    rows.into_iter().map(to_entry).collect()
}

/// Which entries [`find`] returns.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub step: Option<Step>,
    pub outcome: Option<Outcome>,
    /// Only entries that say something went differently.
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
         AND (NOT ?4 OR detail IS NOT NULL)";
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
    pub entries: i64,
}

pub async fn counts(pool: &SqlitePool, job: &str) -> Result<Vec<Count>, DbError> {
    Ok(sqlx::query_as(
        "SELECT step, state, live, count(*) AS entries FROM import_entries
         WHERE job_id = ? GROUP BY step, state, live",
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
    pub sources: Vec<String>,
    /// Collection, id and slug of every item outside the trash. An item whose
    /// live version has another slug is here twice.
    pub items: Vec<(String, String, String)>,
}

pub async fn taken_in(conn: &mut SqliteConnection, site_id: &str) -> Result<Taken, DbError> {
    let pages = sqlx::query_scalar(
        "SELECT slug FROM pages WHERE site_id = ?1 AND page_kind = 'page'
         UNION SELECT published_slug FROM pages
               WHERE site_id = ?1 AND page_kind = 'page' AND published_slug IS NOT NULL",
    )
    .bind(site_id)
    .fetch_all(&mut *conn)
    .await?;
    let sources = sqlx::query_scalar(
        "SELECT source FROM redirects WHERE site_id = ?1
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
    Ok(Taken {
        pages,
        sources,
        items,
    })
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
}

/// `None` when it is gone.
pub async fn present_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Present>, DbError> {
    Ok(sqlx::query_as(
        "SELECT revision, deleted_at IS NOT NULL AS trashed FROM items WHERE id = ?1
         UNION ALL SELECT revision, deleted_at IS NOT NULL FROM pages WHERE id = ?1",
    )
    .bind(id)
    .fetch_optional(conn)
    .await?)
}

/// Something that keeps an import from being taken back.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, sqlx::FromRow)]
pub struct Blocker {
    /// `edited` since the import, `added` to a collection it made, has a
    /// `value` in a field it made, or `refers` to something it made.
    pub reason: String,
    /// `item`, `page` or `item_template`.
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
                    i.deleted_at IS NOT NULL AS trashed,
                    i.id IN (SELECT id FROM made WHERE step = 'item') AS ours, ",
        crate::targets::item_title!(),
        " AS title
             FROM items i JOIN collections c ON c.id = i.collection_id WHERE c.site_id = ?2)
         SELECT 'edited' AS reason, 'item' AS kind, i.id, i.title, 0 AS trashed
         FROM named i JOIN made m ON m.id = i.id AND m.step = 'item'
         WHERE i.revision <> m.revision AND NOT i.trashed
         UNION ALL
         SELECT 'edited', p.page_kind, p.id, p.title, 0
         FROM pages p JOIN made m ON m.id = p.id AND m.step IN ('page', 'template', 'list', 'home')
         WHERE p.revision <> m.revision AND p.deleted_at IS NULL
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

/// Items in a collection, the ones in the trash included.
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

/// Jobs of a site that still keep an uploaded file.
pub async fn count_open_in(conn: &mut SqliteConnection, site_id: &str) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM import_jobs
         WHERE site_id = ? AND state NOT IN ('done', 'undone')",
    )
    .bind(site_id)
    .fetch_one(conn)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::revisions::Author;
    use crate::{collections, items, pages, published, redirects};
    use gesso_core::content::{new_id, Collection, Item, ItemStatus, Page};
    use serde_json::{json, Map};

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
        let about = pages::create_in(&mut conn, page("about", "who"))
            .await
            .unwrap();
        published::publish_page_in(&mut conn, &about.id, published::Approval::Required)
            .await
            .unwrap();
        pages::rename_in(&mut conn, &about.id, None, Some("team"), &Author::default())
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
        pages::create_template_in(&mut conn, &posts.id, page("", "x"))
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
        let mut counts = counts(&pool, &id).await.unwrap();
        counts.sort_by_key(|c| c.entries);
        assert_eq!(counts[2].entries, 2499);
        delete_in(&mut pool.acquire().await.unwrap(), &id)
            .await
            .unwrap();
        assert!(entries(&pool, &id).await.unwrap().is_empty());
    }
}
