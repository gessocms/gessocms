//! Version snapshots of pages and items. Snapshots are immutable.
//!
//! There are four kinds, each with a limit of its own: what somebody named,
//! what visitors saw, the drafts that something was about to replace, and how
//! each hour of editing left a draft. They are written and thinned out by the
//! write that makes them necessary, never by a timer.

use crate::changes::{self, SaveError, Saved};
use crate::pending::{self, Who};
use crate::revisions::{self, Author, Base, Clash};
use crate::rights::{Because, Right};
use crate::sessions::Asked;
use crate::targets::Doc;
use crate::together::Dropped;
use crate::{audit, clamp_limit, now_ms, DbError};
use gesso_core::content::{
    new_id, Target, TargetKind, ValidationError, Version, VersionKind, VersionSummary,
};
use gesso_core::zone::Zone;
use serde_json::{json, Value};
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::HashMap;
use std::str::FromStr;

/// Named snapshots kept per page or item.
pub const MAX_PER_TARGET: i64 = 50;
/// Published states that are all kept. The latest is what visitors see. Of the
/// older ones the last of each day stays for [`DAILY`], and then the last of
/// each month.
pub const MAX_PUBLISHED: i64 = 20;
/// Copies kept per page or item of what was replaced.
pub const MAX_SAFETY: i64 = 10;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;
/// How long every hour of editing is kept.
const HOURLY: i64 = 7 * DAY;
/// How long the last of each day is kept.
const DAILY: i64 = 90 * DAY;
/// Together, the hourly versions of one page or item hold this much at most.
/// The oldest go first.
const MAX_HOURLY_BYTES: i64 = 8 * 1024 * 1024;

struct VersionRow {
    id: String,
    site_id: String,
    target_kind: String,
    target_id: String,
    kind: String,
    name: String,
    snapshot_json: String,
    author_id: Option<String>,
    created_at: i64,
}

struct VersionSummaryRow {
    id: String,
    site_id: String,
    target_kind: String,
    target_id: String,
    kind: String,
    name: String,
    author_id: Option<String>,
    author_name: Option<String>,
    created_at: i64,
}

fn to_version(row: VersionRow) -> Result<Version, DbError> {
    Ok(Version {
        id: row.id,
        site_id: row.site_id,
        target_kind: TargetKind::from_str(&row.target_kind)?,
        target_id: row.target_id,
        kind: row.kind.parse()?,
        name: row.name,
        snapshot: serde_json::from_str(&row.snapshot_json)?,
        author_id: row.author_id,
        created_at: row.created_at,
    })
}

fn to_summary(row: VersionSummaryRow) -> Result<VersionSummary, DbError> {
    Ok(VersionSummary {
        id: row.id,
        site_id: row.site_id,
        target_kind: TargetKind::from_str(&row.target_kind)?,
        target_id: row.target_id,
        kind: row.kind.parse()?,
        name: row.name,
        author_id: row.author_id,
        author_name: row.author_name,
        put_back: false,
        suggestion: None,
        decided_by: None,
        created_at: row.created_at,
    })
}

pub async fn create(pool: &SqlitePool, mut version: Version) -> Result<Version, DbError> {
    version.validate()?;
    if version.created_at == 0 {
        version.created_at = now_ms();
    }
    let mut conn = crate::turn(pool).await?;
    insert(&mut conn, &version).await?;
    Ok(version)
}

async fn insert(conn: &mut SqliteConnection, version: &Version) -> Result<(), DbError> {
    let snapshot_json = serde_json::to_string(&version.snapshot)?;
    let target_kind = version.target_kind.as_str();
    let kind = version.kind.as_str();
    let author_id = version.author_id.as_deref();
    sqlx::query!(
        r#"
        INSERT INTO versions (id, site_id, target_kind, target_id, kind, name, snapshot_json, author_id, created_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
        "#,
        version.id,
        version.site_id,
        target_kind,
        version.target_id,
        kind,
        version.name,
        snapshot_json,
        author_id,
        version.created_at
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Option<Version>, DbError> {
    let mut conn = pool.acquire().await?;
    get_in(&mut conn, id).await
}

async fn get_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Version>, DbError> {
    let row = sqlx::query_as!(
        VersionRow,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", target_kind AS "target_kind!",
               target_id AS "target_id!", kind AS "kind!", name AS "name!", snapshot_json AS "snapshot_json!",
               author_id, created_at AS "created_at!"
        FROM versions
        WHERE id = ?
        "#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?;
    row.map(to_version).transpose()
}

/// One version of this page or item. Not found for any other.
pub async fn get_for(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
    id: &str,
) -> Result<Option<Version>, DbError> {
    let row = sqlx::query_as!(
        VersionRow,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", target_kind AS "target_kind!",
               target_id AS "target_id!", kind AS "kind!", name AS "name!", snapshot_json AS "snapshot_json!",
               author_id, created_at AS "created_at!"
        FROM versions
        WHERE id = ? AND site_id = ? AND target_id = ?
        "#,
        id,
        site_id,
        target.id
    )
    .fetch_optional(&mut *conn)
    .await?;
    row.map(to_version).transpose()
}

/// Snapshots of one page or item, newest first.
pub async fn list(
    pool: &SqlitePool,
    site_id: &str,
    target: &Target,
    limit: i64,
) -> Result<Vec<VersionSummary>, DbError> {
    list_after(pool, site_id, target, None, limit).await
}

/// The versions that are older than `after`, or the newest ones.
pub async fn list_after(
    pool: &SqlitePool,
    site_id: &str,
    target: &Target,
    after: Option<&str>,
    limit: i64,
) -> Result<Vec<VersionSummary>, DbError> {
    let limit = clamp_limit(limit);
    let kind = target.kind.as_str();
    let rows = sqlx::query_as!(
        VersionSummaryRow,
        r#"
        SELECT v.id AS "id!", v.site_id AS "site_id!", v.target_kind AS "target_kind!",
               v.target_id AS "target_id!", v.kind AS "kind!", v.name AS "name!", v.author_id,
               coalesce(u.display_name, u.name) AS "author_name?: String",
               v.created_at AS "created_at!"
        FROM versions v LEFT JOIN users u ON u.id = v.author_id
        WHERE v.site_id = ?1 AND v.target_kind = ?2 AND v.target_id = ?3
          AND (?4 IS NULL OR (v.created_at, v.id) <
               (SELECT o.created_at, o.id FROM versions o WHERE o.id = ?4))
        ORDER BY v.created_at DESC, v.id DESC
        LIMIT ?5
        "#,
        site_id,
        kind,
        target.id,
        after,
        limit
    )
    .fetch_all(pool)
    .await?;
    // A version that was put back keeps the moment when visitors first saw it.
    // So does one whose fields were renamed or deleted while it was online, but
    // that one took nobody's place.
    let again: Vec<String> = sqlx::query_scalar(
        "SELECT v.id FROM versions v WHERE v.target_id = ? AND v.kind = 'published'
             AND v.replaced IS NOT NULL
             AND EXISTS (SELECT 1 FROM versions o WHERE o.target_id = v.target_id
                 AND o.kind = 'published' AND o.live_at = v.live_at
                 AND o.created_at < v.created_at)",
    )
    .bind(&target.id)
    .fetch_all(pool)
    .await?;
    let mut listed = rows
        .into_iter()
        .map(to_summary)
        .collect::<Result<Vec<_>, _>>()?;
    // The first suggestion that somebody kept after each of these copies.
    let kept: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT v.id, (SELECT c.set_id FROM edits e JOIN changes c ON c.id = e.change_id
                       WHERE e.target_id = v.target_id AND e.at >= v.created_at
                         AND c.set_id IS NOT NULL ORDER BY e.revision LIMIT 1)
         FROM versions v WHERE v.target_id = ? AND v.kind = 'safety' AND v.name = ?",
    )
    .bind(&target.id)
    .bind(BEFORE_SUGGESTION)
    .fetch_all(pool)
    .await?;
    let mut kept: HashMap<String, Option<String>> = kept.into_iter().collect();
    // Who wrote right after a version that they did not choose. A version that
    // its own author gave up names no writers.
    let decided: Vec<(String, Option<String>)> = sqlx::query_as(
        "SELECT v.id, (SELECT coalesce(u.display_name, u.name) FROM users u WHERE u.id =
                         (SELECT e.actor FROM edits e
                          WHERE e.target_id = v.target_id AND e.at >= v.created_at
                          ORDER BY e.revision LIMIT 1) AND u.id IS NOT v.author_id)
         FROM versions v WHERE v.target_id = ? AND v.kind = 'safety' AND v.name = ?
           AND v.authors_json IS NOT NULL",
    )
    .bind(&target.id)
    .bind(NOT_CHOSEN)
    .fetch_all(pool)
    .await?;
    let mut decided: HashMap<String, Option<String>> = decided.into_iter().collect();
    for version in &mut listed {
        version.put_back = again.contains(&version.id);
        version.suggestion = kept.remove(&version.id).flatten();
        version.decided_by = decided.remove(&version.id).flatten();
    }
    Ok(listed)
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    let res = sqlx::query!("DELETE FROM versions WHERE id = ?", id)
        .execute(&mut *crate::turn(pool).await?)
        .await?;
    if res.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

/// Delete one version. Site and target must match or this is not found.
/// When visitors first saw a published version.
pub async fn live_since(conn: &mut SqliteConnection, id: &str) -> Result<i64, DbError> {
    Ok(
        sqlx::query_scalar("SELECT coalesce(live_at, created_at) FROM versions WHERE id = ?")
            .bind(id)
            .fetch_one(conn)
            .await?,
    )
}

pub async fn delete_for(
    pool: &SqlitePool,
    asked: Asked<'_>,
    site_id: &str,
    target: &Target,
    version_id: &str,
    actor: Option<&str>,
    ip: Option<&str>,
) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    let version = get_for(&mut tx, site_id, target, version_id)
        .await?
        .ok_or(DbError::NotFound)?;
    if version.kind == VersionKind::Published && way_back(&mut tx, target, &version.id).await? {
        return Err(DbError::Refused {
            field: "version",
            message: "This version is on the site, or was right before. It stays, so that there is a way back.".into(),
        });
    }
    sqlx::query!("DELETE FROM versions WHERE id = ?", version.id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut *tx,
        "version_delete",
        actor,
        Some(&target.id),
        ip,
        Some(&version.name),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

pub struct NewNamed<'a> {
    pub site_id: &'a str,
    pub target: &'a Target,
    pub name: &'a str,
    pub author_id: Option<&'a str>,
    pub ip: Option<&'a str>,
}

/// Snapshot the current draft under `name`.
pub async fn save_named(
    pool: &SqlitePool,
    asked: Asked<'_>,
    new: NewNamed<'_>,
) -> Result<Version, DbError> {
    let mut tx = asked.begin(pool).await?;
    let version = save_named_in(&mut tx, new).await?;
    tx.commit().await?;
    Ok(version)
}

/// [`save_named`] as part of a larger write.
pub async fn save_named_in(
    conn: &mut SqliteConnection,
    new: NewNamed<'_>,
) -> Result<Version, DbError> {
    let name = new.name.trim();
    if name.is_empty() {
        return Err(DbError::Validation(ValidationError::Empty("name")));
    }
    if name.len() > gesso_core::content::MAX_NAME_LEN {
        return Err(DbError::Validation(ValidationError::TooLong("name")));
    }
    let doc = Doc::get_in_site(conn, new.site_id, new.target)
        .await?
        .ok_or(DbError::NotFound)?;
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM versions WHERE target_id = ? AND kind = 'named'")
            .bind(&new.target.id)
            .fetch_one(&mut *conn)
            .await?;
    if count >= MAX_PER_TARGET {
        return Err(DbError::Validation(ValidationError::TooLong("versions")));
    }
    let version = Version {
        id: new_id(),
        site_id: new.site_id.to_owned(),
        target_kind: new.target.kind,
        target_id: new.target.id.clone(),
        kind: VersionKind::Named,
        name: name.to_owned(),
        snapshot: doc.snapshot(),
        author_id: new.author_id.map(str::to_owned),
        created_at: now_ms(),
    };
    version.validate()?;
    insert(conn, &version).await?;
    name_authors_in(conn, new.target, &version.id).await?;
    audit::record(
        &mut *conn,
        "version_save",
        new.author_id,
        Some(&new.target.id),
        new.ip,
        Some(&version.name),
    )
    .await?;
    Ok(version)
}

/// Names of safety copies. The editor shows them as they are.
pub const BEFORE_BULK: &str = "Before a bulk change";
pub const BEFORE_RESTORE: &str = "Before a restore";
pub const BEFORE_SUGGESTION: &str = "Before a suggestion was kept";
pub const BEFORE_LIVE: &str = "Before going back to what is live";
/// The version of somebody who wrote at the same time as another person, and
/// was not chosen.
pub const NOT_CHOSEN: &str = "Not chosen when two people changed the same";

/// Keep the draft as it is now, before something replaces it, and return the
/// version that holds it. Nothing is added when the newest one holds the same.
pub async fn safety_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
    author_id: Option<&str>,
    name: &str,
) -> Result<String, DbError> {
    let doc = Doc::get_in_site(conn, site_id, target)
        .await?
        .ok_or(DbError::NotFound)?;
    let (id, new) = keep_aside_in(conn, &doc, author_id, name).await?;
    if new {
        name_authors_in(conn, target, &id).await?;
    }
    Ok(id)
}

/// Keep the version that lost when two people changed the same: the draft
/// `doc` as it is, or with the edits of `author` that are given up.
pub(crate) async fn not_chosen_in(
    conn: &mut SqliteConnection,
    doc: &Doc,
    dropped: Dropped,
    author: Option<&str>,
) -> Result<(), DbError> {
    let Dropped::Ours(patch) = dropped else {
        let (site, target) = (doc.site_id(), doc.target());
        let by = revisions::head_in(conn, &target).await?.user;
        safety_in(conn, site, &target, by.as_deref(), NOT_CHOSEN).await?;
        return Ok(());
    };
    let mut ours = doc.clone();
    // Written in a block that is gone, or not to be stored at all: then there
    // is nothing to go back to.
    if ours.apply(&patch).is_err() {
        return Ok(());
    }
    keep_aside_in(conn, &ours, author, NOT_CHOSEN).await?;
    Ok(())
}

/// Store what `doc` says as a safety copy, and say whether it is a new one.
async fn keep_aside_in(
    conn: &mut SqliteConnection,
    doc: &Doc,
    author_id: Option<&str>,
    name: &str,
) -> Result<(String, bool), DbError> {
    let target = &doc.target();
    let snapshot = doc.snapshot();
    let last: Option<(String, i64, String, String)> = sqlx::query_as(
        "SELECT snapshot_json, created_at, id, name FROM versions WHERE target_id = ?
         ORDER BY created_at DESC, id DESC LIMIT 1",
    )
    .bind(&target.id)
    .fetch_optional(&mut *conn)
    .await?;
    // Whoever was not chosen looks for a version that says so.
    let told = |last: &str| name != NOT_CHOSEN || last == NOT_CHOSEN;
    let there = (last.as_ref()).filter(|(last, _, _, named)| told(named) && same(last, &snapshot));
    if let Some((_, _, id, _)) = there {
        return Ok((id.clone(), false));
    }
    let version = Version {
        id: new_id(),
        site_id: doc.site_id().to_owned(),
        target_kind: target.kind,
        target_id: target.id.clone(),
        kind: VersionKind::Safety,
        name: name.to_owned(),
        snapshot,
        author_id: author_id.map(str::to_owned),
        created_at: now_ms().max(last.map_or(0, |(_, at, ..)| at + 1)),
    };
    version.validate()?;
    insert(conn, &version).await?;
    thin_out(conn, target, VersionKind::Safety, MAX_SAFETY).await?;
    Ok((version.id, true))
}

/// Note in a copy of the draft whose text it holds that visitors do not see.
async fn name_authors_in(
    conn: &mut SqliteConnection,
    target: &Target,
    version: &str,
) -> Result<(), DbError> {
    let authors = pending::authors_in(conn, target).await?;
    sqlx::query("UPDATE versions SET authors_json = ? WHERE id = ?")
        .bind(serde_json::to_string(&authors)?)
        .bind(version)
        .execute(conn)
        .await?;
    Ok(())
}

/// Who is named for the text of a version where nobody noted it: the authors
/// it was stored with, or whoever saved it, before there were any.
pub async fn authors_of(
    conn: &mut SqliteConnection,
    version: &Version,
) -> Result<Vec<Who>, DbError> {
    let stored: Option<String> =
        sqlx::query_scalar("SELECT authors_json FROM versions WHERE id = ?")
            .bind(&version.id)
            .fetch_one(conn)
            .await?;
    if stored.is_some() {
        return pending::parse(stored.as_deref());
    }
    let who = version.author_id.clone().map(|user_id| Who {
        user_id,
        edits: 1,
        at: version.created_at,
        ..Who::default()
    });
    Ok(who.into_iter().collect())
}

/// [`safety_in`] before a suggestion is kept: one copy for all that are kept in
/// a row, as long as nobody writes in between.
pub(crate) async fn before_suggestion_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
    author_id: Option<&str>,
) -> Result<(), DbError> {
    let still: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM versions v
            WHERE v.id = (SELECT id FROM versions WHERE target_id = ?1
                          ORDER BY created_at DESC, id DESC LIMIT 1)
              AND v.kind = 'safety' AND v.name = ?2
              AND NOT EXISTS (SELECT 1 FROM edits e LEFT JOIN changes c ON c.id = e.change_id
                  WHERE e.target_id = ?1 AND e.at >= v.created_at AND c.source IS NOT 'ai'))",
    )
    .bind(&target.id)
    .bind(BEFORE_SUGGESTION)
    .fetch_one(&mut *conn)
    .await?;
    if still {
        return Ok(());
    }
    safety_in(conn, site_id, target, author_id, BEFORE_SUGGESTION).await?;
    Ok(())
}

/// Keep the draft as the last edit left it when `now` begins another hour of
/// editing. Call it before the write, with the time of that last edit. Most
/// writes come in the same hour and cost nothing here.
pub(crate) async fn hourly_in(
    conn: &mut SqliteConnection,
    target: &Target,
    (edited, now): (i64, i64),
    snapshot: impl FnOnce() -> Value,
) -> Result<(), DbError> {
    // What is later than now was written while the clock was ahead. It says
    // nothing about how long ago anything was.
    if edited <= now && now.div_euclid(HOUR) <= edited.div_euclid(HOUR) {
        return Ok(());
    }
    let last: Option<(String, i64)> = sqlx::query_as(
        "SELECT snapshot_json, created_at FROM versions WHERE target_id = ? AND created_at <= ?
         ORDER BY created_at DESC, id DESC LIMIT 1",
    )
    .bind(&target.id)
    .bind(now)
    .fetch_optional(&mut *conn)
    .await?;
    let since = match &last {
        Some((_, at)) => *at,
        None => {
            sqlx::query_scalar("SELECT at FROM edits WHERE target_id = ? ORDER BY revision LIMIT 1")
                .bind(&target.id)
                .fetch_optional(&mut *conn)
                .await?
                // An import keeps the day of the last edit at the source.
                .map_or(edited, |first: i64| first.min(edited))
        }
    };
    if (0..HOUR).contains(&(now - since)) {
        return Ok(());
    }
    let snapshot = snapshot();
    if last.is_some_and(|(last, _)| same(&last, &snapshot)) {
        return Ok(());
    }
    let site_id: String = sqlx::query_scalar(
        "SELECT site_id FROM pages WHERE id = ?1 UNION ALL
         SELECT c.site_id FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE i.id = ?1",
    )
    .bind(&target.id)
    .fetch_one(&mut *conn)
    .await?;
    let site_id = site_id.as_str();
    if crate::standing::settled_in(conn, target).await? {
        // Content from a starter, an import or an earlier release went online
        // without a version. This is the one it would have.
        keep_live_in(conn, site_id, target, Went::default()).await?;
        return Ok(());
    }
    let version = Version {
        id: new_id(),
        site_id: site_id.to_owned(),
        target_kind: target.kind,
        target_id: target.id.clone(),
        kind: VersionKind::Hourly,
        name: String::new(),
        snapshot,
        author_id: revisions::head_in(conn, target).await?.user,
        created_at: edited.min(now),
    };
    version.validate()?;
    insert(conn, &version).await?;
    name_authors_in(conn, target, &version.id).await?;
    sqlx::query("UPDATE versions SET until = ? WHERE id = ?")
        .bind(now)
        .bind(&version.id)
        .execute(&mut *conn)
        .await?;
    thin_out_hourly(conn, site_id, target, now).await
}

/// All of the last seven days stay, then the last of each day for ninety. What a
/// clock that was ahead dated later than now counts as the oldest, here and in
/// [`thin_out_published`].
async fn thin_out_hourly(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
    now: i64,
) -> Result<(), DbError> {
    // `octet_length` does not read the text.
    let kept: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        "SELECT id, created_at, coalesce(until, created_at), octet_length(snapshot_json)
         FROM versions WHERE target_id = ? AND kind = 'hourly'
         ORDER BY created_at > ?, created_at DESC, id DESC",
    )
    .bind(&target.id)
    .bind(now)
    .fetch_all(&mut *conn)
    .await?;
    let zone = zone_in(conn, site_id).await?;
    let (mut day, mut bytes) = (String::new(), 0);
    for (n, (id, at, until, size)) in kept.into_iter().enumerate() {
        let its_day = day_of(&zone, at);
        let is_last = its_day != day;
        day = its_day;
        let age = now - until;
        let stays = age < HOURLY || (age < DAILY && is_last);
        // The newest one stays however large it is.
        if stays && (n == 0 || bytes + size <= MAX_HOURLY_BYTES) {
            bytes += size;
        } else {
            remove(conn, &id).await?;
        }
    }
    Ok(())
}

/// The newest [`MAX_PUBLISHED`] stay, then the last of each day for ninety, and
/// the last of each month for ever.
pub(crate) async fn thin_out_published(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
    now: i64,
) -> Result<(), DbError> {
    let kept: Vec<(String, i64)> = sqlx::query_as(
        "SELECT id, created_at FROM versions WHERE target_id = ? AND kind = 'published'
         ORDER BY created_at > ?, created_at DESC, id DESC",
    )
    .bind(&target.id)
    .bind(now)
    .fetch_all(&mut *conn)
    .await?;
    if kept.len() as i64 <= MAX_PUBLISHED {
        return Ok(());
    }
    let zone = zone_in(conn, site_id).await?;
    let mut day = String::new();
    for (n, (id, at)) in kept.into_iter().enumerate() {
        let its_day = day_of(&zone, at);
        let cut = if now - at < DAILY { 10 } else { 7 };
        let is_last = day.get(..cut) != its_day.get(..cut);
        day = its_day;
        if (n as i64) >= MAX_PUBLISHED && !is_last {
            remove(conn, &id).await?;
        }
    }
    Ok(())
}

async fn remove(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM versions WHERE id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

async fn zone_in(conn: &mut SqliteConnection, site_id: &str) -> Result<Zone, DbError> {
    let site = crate::sites::get_in(conn, site_id).await?;
    Ok(site.map(|site| site.time_zone()).unwrap_or_default())
}

/// `2026-12-31`, as the people of the site see it.
fn day_of(zone: &Zone, at: i64) -> String {
    let mut day = zone.local_ms(at);
    day.truncate(10);
    day
}

fn same(stored: &str, snapshot: &Value) -> bool {
    serde_json::from_str::<Value>(stored).is_ok_and(|stored| stored == *snapshot)
}

/// What visitors see of a page or an item, as a version holds it, and since
/// when. `None` when they see nothing.
pub(crate) async fn live_snapshot_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<(Value, i64)>, DbError> {
    type Row = (Option<String>, String, String, String, i64);
    let row: Option<Row> = sqlx::query_as(match target.kind {
        TargetKind::Page => {
            "SELECT published_title, published_slug, published_tree_json, published_seo_json,
                    published_at FROM pages WHERE id = ? AND published_at IS NOT NULL"
        }
        TargetKind::Item => {
            "SELECT NULL, published_slug, published_data_json, published_seo_json, published_at
             FROM items WHERE id = ? AND published_at IS NOT NULL"
        }
    })
    .bind(&target.id)
    .fetch_optional(conn)
    .await?;
    let Some((title, slug, body, seo, at)) = row else {
        return Ok(None);
    };
    let body: Value = serde_json::from_str(&body)?;
    let seo: Value = serde_json::from_str(&seo)?;
    let snapshot = match target.kind {
        TargetKind::Page => json!({ "title": title, "slug": slug, "tree": body, "seo": seo }),
        TargetKind::Item => json!({ "slug": slug, "data": body, "seo": seo }),
    };
    Ok(Some((snapshot, at)))
}

/// What a page or an item was before the last publish, or is right now.
#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
pub(crate) struct Published {
    pub id: String,
    pub snapshot_json: String,
    /// When visitors first saw it.
    pub live_at: Option<i64>,
    pub authors_json: Option<String>,
    pub created_at: i64,
    /// The version it took the place of.
    pub replaced: Option<String>,
}

/// The latest published versions, newest first.
pub(crate) async fn published_in(
    conn: &mut SqliteConnection,
    target: &Target,
    limit: i64,
) -> Result<Vec<Published>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, snapshot_json, live_at, authors_json, created_at, replaced FROM versions
         WHERE target_id = ? AND kind = 'published'
         ORDER BY created_at DESC, id DESC LIMIT ?",
    )
    .bind(&target.id)
    .bind(limit)
    .fetch_all(conn)
    .await?)
}

/// One published version.
pub(crate) async fn published_as_in(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<Option<Published>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, snapshot_json, live_at, authors_json, created_at, replaced FROM versions
         WHERE id = ? AND kind = 'published'",
    )
    .bind(id)
    .fetch_optional(conn)
    .await?)
}

/// Note which version left the site for this one. None when nothing was online.
pub(crate) async fn replaces_in(
    conn: &mut SqliteConnection,
    id: &str,
    before: Option<&str>,
) -> Result<(), DbError> {
    sqlx::query("UPDATE versions SET replaced = ? WHERE id = ?")
        .bind(before)
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Whether [`crate::published::put_back_in`] has something to put back once
/// this version is live.
pub async fn can_put_back_in(conn: &mut SqliteConnection, id: &str) -> Result<bool, DbError> {
    let version = published_as_in(conn, id).await?;
    Ok(match version.and_then(|version| version.replaced) {
        Some(before) => published_as_in(conn, &before).await?.is_some(),
        None => false,
    })
}

/// Whether a version is the live one or the one before.
async fn way_back(conn: &mut SqliteConnection, target: &Target, id: &str) -> Result<bool, DbError> {
    let latest = published_in(conn, target, 2).await?;
    Ok(latest.iter().any(|version| version.id == id))
}

/// Who put something on the site, and whose changes went with it.
#[derive(Debug, Default, Clone)]
pub struct Went<'a> {
    pub by: Option<&'a str>,
    pub authors: Vec<Who>,
    /// It went online just now, whatever `published_at` says.
    pub now: bool,
}

/// Keep what visitors see as the newest published version, unless it is that
/// already. Returns the version. Call it before the site changes, so that
/// content from a starter, an import or an earlier release has a way back too,
/// and after.
pub async fn keep_live_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
    went: Went<'_>,
) -> Result<Option<String>, DbError> {
    let Some((snapshot, live_at)) = live_snapshot_in(conn, target).await? else {
        return Ok(None);
    };
    let last = published_in(conn, target, 1).await?.into_iter().next();
    if let Some(last) = last.as_ref().filter(|v| same(&v.snapshot_json, &snapshot)) {
        let mut authors = pending::parse(last.authors_json.as_deref())?;
        if pending::add(&mut authors, went.authors) {
            sqlx::query("UPDATE versions SET authors_json = ? WHERE id = ?")
                .bind(serde_json::to_string(&authors)?)
                .bind(&last.id)
                .execute(conn)
                .await?;
        }
        return Ok(Some(last.id.clone()));
    }
    let at = if went.now { now_ms() } else { live_at };
    let version = Version {
        id: new_id(),
        site_id: site_id.to_owned(),
        target_kind: target.kind,
        target_id: target.id.clone(),
        kind: VersionKind::Published,
        name: String::new(),
        snapshot,
        author_id: went.by.map(str::to_owned),
        created_at: at.max(last.map_or(0, |last| last.created_at + 1)),
    };
    version.validate()?;
    insert(conn, &version).await?;
    sqlx::query("UPDATE versions SET live_at = ?, authors_json = ? WHERE id = ?")
        .bind(live_at)
        .bind(serde_json::to_string(&went.authors)?)
        .bind(&version.id)
        .execute(&mut *conn)
        .await?;
    thin_out_published(conn, site_id, target, now_ms()).await?;
    Ok(Some(version.id))
}

/// Delete all but the latest `keep` versions of one kind.
async fn thin_out(
    conn: &mut SqliteConnection,
    target: &Target,
    kind: VersionKind,
    keep: i64,
) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM versions WHERE id IN (SELECT id FROM versions
             WHERE target_id = ? AND kind = ? ORDER BY created_at DESC, id DESC LIMIT -1 OFFSET ?)",
    )
    .bind(&target.id)
    .bind(kind.as_str())
    .bind(keep)
    .execute(conn)
    .await?;
    Ok(())
}

/// A saved version as a draft, with the checks that restoring it would make.
pub async fn preview(pool: &SqlitePool, mut doc: Doc, version_id: &str) -> Result<Doc, DbError> {
    let mut conn = pool.acquire().await?;
    let version = get_for(&mut conn, doc.site_id(), &doc.target(), version_id)
        .await?
        .ok_or(DbError::NotFound)?;
    doc.load_in(&mut conn, version.snapshot).await?;
    Ok(doc)
}

/// Write a stored snapshot back onto the draft after checking it again, as one
/// kept change that can be undone, name and settings included.
/// This replaces everything, so it is refused when someone else has written
/// after the state in `base`.
#[allow(clippy::too_many_arguments)]
pub async fn restore(
    pool: &SqlitePool,
    asked: Asked<'_>,
    site_id: &str,
    target: &Target,
    version_id: &str,
    base: Base<'_>,
    actor: Option<&str>,
    ip: Option<&str>,
) -> Result<Saved, SaveError> {
    let all = (site_id, target, version_id, None);
    bring_back(pool, asked, all, base, actor, ip).await
}

/// Single blocks of a page, or fields of an item, out of a version.
pub struct Picked<'a> {
    pub site_id: &'a str,
    pub target: &'a Target,
    pub version_id: &'a str,
    /// Ids of blocks, or keys of fields.
    pub only: &'a [String],
    /// Each of them was here before, but the page never looked like this.
    pub right: Right<'a>,
}

/// [`restore`] for what [`Picked`] names. Everything else stays as it is, the
/// title and the settings too.
pub async fn restore_some(
    pool: &SqlitePool,
    asked: Asked<'_>,
    some: Picked<'_>,
    base: Base<'_>,
    actor: Option<&str>,
    ip: Option<&str>,
) -> Result<Saved, SaveError> {
    let only = Some((some.only, some.right));
    let some = (some.site_id, some.target, some.version_id, only);
    bring_back(pool, asked, some, base, actor, ip).await
}

/// Who wrote right after a version that they did not choose, when that is not
/// its author.
async fn decided_in(
    conn: &mut SqliteConnection,
    version: &Version,
) -> Result<Option<String>, DbError> {
    let who: Option<Option<String>> = sqlx::query_scalar(
        "SELECT actor FROM edits WHERE target_id = ? AND at >= ? ORDER BY revision LIMIT 1",
    )
    .bind(&version.target_id)
    .bind(version.created_at)
    .fetch_optional(conn)
    .await?;
    Ok(who
        .flatten()
        .filter(|who| version.author_id.as_ref() != Some(who)))
}

type What<'a> = (
    &'a str,
    &'a Target,
    &'a str,
    Option<(&'a [String], Right<'a>)>,
);

async fn bring_back(
    pool: &SqlitePool,
    asked: Asked<'_>,
    (site_id, target, version_id, only): What<'_>,
    base: Base<'_>,
    actor: Option<&str>,
    ip: Option<&str>,
) -> Result<Saved, SaveError> {
    let mut tx = asked.begin(pool).await?;
    if let Some(done) = changes::repeated_in(&mut tx, site_id, target, &base).await? {
        return Ok(done);
    }
    let seen = Base {
        revision: base.accept.or(base.revision),
        ..base
    };
    if revisions::behind_in(&mut tx, target, &seen).await? {
        let head = revisions::head_in(&mut tx, target).await?;
        return Err(SaveError::Clash(Clash {
            by: head.name,
            by_user: head.user,
            ..Clash::default()
        }));
    }
    let version = get_for(&mut tx, site_id, target, version_id)
        .await?
        .ok_or(DbError::NotFound)?;
    let doc = Doc::get_in_site(&mut tx, site_id, target)
        .await?
        .ok_or(DbError::NotFound)?;
    // Edits that were never published are nowhere else. Whoever decided against
    // these words hears that they are back, as their author heard of it.
    let decider = match version.name == NOT_CHOSEN && version.author_id.as_deref() == actor {
        true => decided_in(&mut tx, &version).await?,
        false => None,
    };
    let (by, name) = match decider.as_deref() {
        Some(by) => (Some(by), NOT_CHOSEN),
        None => (actor, BEFORE_RESTORE),
    };
    safety_in(&mut tx, site_id, target, by, name).await?;
    let authors = authors_of(&mut tx, &version).await?;
    let mut old = doc.clone();
    old.load_in(&mut tx, version.snapshot).await?;
    let mut right = Right::Allowed(Because::WasHere);
    if let Some((ids, given)) = only {
        old = doc.with(&old, ids)?;
        right = given;
    }
    let by = Author {
        user: actor,
        client: base.client,
        batch: base.batch,
        back: Some(&authors),
        ..Author::default()
    };
    let change = changes::replace_in(&mut tx, site_id, &doc, &old, (&by, right), ip).await?;
    let detail = match (only, target.kind) {
        (None, _) => version.name,
        (Some((ids, _)), TargetKind::Page) => audit::counted(ids.len(), "block"),
        (Some((ids, _)), TargetKind::Item) => audit::counted(ids.len(), "field"),
    };
    let (event, id) = ("version_restore", Some(target.id.as_str()));
    audit::record(&mut *tx, event, actor, id, ip, Some(&detail)).await?;
    let revision = revisions::current_in(&mut tx, target).await?;
    tx.commit().await?;
    Ok(Saved {
        change,
        revision,
        behind: false,
        repeated: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::{self, sample_tree};
    use crate::sites;
    use crate::test_pool;
    use gesso_core::content::{new_id, Page, Site};
    use serde_json::Map;

    async fn seed() -> (sqlx::SqlitePool, Site, Page) {
        let pool = test_pool().await;
        let site = sites::create(
            &pool,
            Site {
                id: new_id(),
                name: "Acme".into(),
                domain: "acme.test".into(),
                settings: Map::new(),
                created_at: 0,
            },
        )
        .await
        .unwrap();
        let page = pages::create(
            &pool,
            Page {
                id: new_id(),
                site_id: site.id.clone(),
                slug: "home".into(),
                title: "Home".into(),
                tree: sample_tree(),
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        (pool, site, page)
    }

    #[tokio::test]
    async fn version_create_get_list_delete() {
        let (pool, site, page) = seed().await;

        let created = create(
            &pool,
            Version {
                id: new_id(),
                site_id: site.id.clone(),
                target_kind: TargetKind::Page,
                target_id: page.id.clone(),
                kind: VersionKind::Named,
                name: String::new(),
                snapshot: serde_json::to_value(&page.tree).unwrap(),
                author_id: None,
                created_at: 0,
            },
        )
        .await
        .unwrap();
        let got = get(&pool, &created.id).await.unwrap().unwrap();
        assert_eq!(got.target_kind, TargetKind::Page);
        assert_eq!(got.snapshot, serde_json::to_value(&page.tree).unwrap());
        assert_eq!(got.name, "");

        let listed = list(&pool, &site.id, &Target::page(&page.id), 50)
            .await
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, created.id);

        pages::delete(&pool, &page.id).await.unwrap();
        assert!(get(&pool, &created.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn named_save_list_restore_round_trip() {
        let (pool, site, page) = seed().await;
        let original = page.tree.clone();
        let saved = save_named(
            &pool,
            Asked::Here,
            NewNamed {
                site_id: &site.id,
                target: &Target::page(&page.id),
                name: "  Before  ",
                author_id: None,
                ip: Some("127.0.0.1"),
            },
        )
        .await
        .unwrap();
        assert_eq!(saved.name, "Before");

        let listed = list(&pool, &site.id, &Target::page(&page.id), 50)
            .await
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "Before");

        let mut edited = page.clone();
        edited.tree.children[0].text = Some("Changed".into());
        pages::update(&pool, &edited).await.unwrap();
        assert_eq!(
            pages::get(&pool, &page.id)
                .await
                .unwrap()
                .unwrap()
                .tree
                .children[0]
                .text
                .as_deref(),
            Some("Changed")
        );

        restore(
            &pool,
            Asked::Here,
            &site.id,
            &Target::page(&page.id),
            &saved.id,
            Base::default(),
            None,
            Some("127.0.0.1"),
        )
        .await
        .unwrap();
        let restored = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(restored.tree, original);

        let audit = crate::audit::recent(&pool, 10).await.unwrap();
        assert!(audit.iter().any(|e| e.event == "version_save"));
        assert!(audit.iter().any(|e| e.event == "version_restore"));
        assert!(audit.iter().any(|e| e.ip.as_deref() == Some("127.0.0.1")));
    }

    #[tokio::test]
    async fn restore_from_another_page_is_not_found() {
        let (pool, site, page) = seed().await;
        let other = pages::create(
            &pool,
            Page {
                id: new_id(),
                site_id: site.id.clone(),
                slug: "other".into(),
                title: "Other".into(),
                tree: sample_tree(),
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        let saved = save_named(
            &pool,
            Asked::Here,
            NewNamed {
                site_id: &site.id,
                target: &Target::page(&page.id),
                name: "A",
                author_id: None,
                ip: None,
            },
        )
        .await
        .unwrap();
        let err = restore(
            &pool,
            Asked::Here,
            &site.id,
            &Target::page(&other.id),
            &saved.id,
            Base::default(),
            None,
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, SaveError::Db(DbError::NotFound)));
    }

    #[tokio::test]
    async fn restore_rejects_a_tree_that_fails_validate() {
        let (pool, site, page) = seed().await;
        let mut bad = page.tree.clone();
        bad.style.insert(
            "background".into(),
            serde_json::Value::String("url(https://x)".into()),
        );
        create(
            &pool,
            Version {
                id: new_id(),
                site_id: site.id.clone(),
                target_kind: TargetKind::Page,
                target_id: page.id.clone(),
                kind: VersionKind::Named,
                name: "evil".into(),
                snapshot: serde_json::to_value(&bad).unwrap(),
                author_id: None,
                created_at: 0,
            },
        )
        .await
        .unwrap();
        let listed = list(&pool, &site.id, &Target::page(&page.id), 50)
            .await
            .unwrap();
        let id = listed[0].id.clone();
        let err = restore(
            &pool,
            Asked::Here,
            &site.id,
            &Target::page(&page.id),
            &id,
            Base::default(),
            None,
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, SaveError::Db(DbError::Validation(_))));
        let still = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(still.tree, page.tree);
    }

    #[tokio::test]
    async fn per_page_cap() {
        let (pool, site, page) = seed().await;
        for i in 0..MAX_PER_TARGET {
            save_named(
                &pool,
                Asked::Here,
                NewNamed {
                    site_id: &site.id,
                    target: &Target::page(&page.id),
                    name: &format!("v{i}"),
                    author_id: None,
                    ip: None,
                },
            )
            .await
            .unwrap();
        }
        let err = save_named(
            &pool,
            Asked::Here,
            NewNamed {
                site_id: &site.id,
                target: &Target::page(&page.id),
                name: "overflow",
                author_id: None,
                ip: None,
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(
            err,
            DbError::Validation(ValidationError::TooLong("versions"))
        ));
        let oldest = list(&pool, &site.id, &Target::page(&page.id), 50)
            .await
            .unwrap();
        let last = oldest.last().unwrap();
        delete_for(
            &pool,
            Asked::Here,
            &site.id,
            &Target::page(&page.id),
            &last.id,
            Some("actor"),
            Some("10.0.0.1"),
        )
        .await
        .unwrap();
        save_named(
            &pool,
            Asked::Here,
            NewNamed {
                site_id: &site.id,
                target: &Target::page(&page.id),
                name: "freed",
                author_id: None,
                ip: None,
            },
        )
        .await
        .unwrap();
        let err = delete_for(
            &pool,
            Asked::Here,
            &site.id,
            &Target::page("missing"),
            &last.id,
            None,
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DbError::NotFound));
    }

    #[tokio::test]
    async fn concurrent_restore_serializes() {
        let path = std::env::temp_dir().join(format!("gesso-ver-{}.db", new_id()));
        let url = format!("sqlite://{}", path.display());
        let pool = crate::connect(&url).await.unwrap();
        let site = sites::create(
            &pool,
            Site {
                id: new_id(),
                name: "Acme".into(),
                domain: "acme.test".into(),
                settings: Map::new(),
                created_at: 0,
            },
        )
        .await
        .unwrap();
        let page = pages::create(
            &pool,
            Page {
                id: new_id(),
                site_id: site.id.clone(),
                slug: "home".into(),
                title: "Home".into(),
                tree: sample_tree(),
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        let a = save_named(
            &pool,
            Asked::Here,
            NewNamed {
                site_id: &site.id,
                target: &Target::page(&page.id),
                name: "a",
                author_id: None,
                ip: None,
            },
        )
        .await
        .unwrap();
        let target = Target::page(&page.id);
        let ra = restore(
            &pool,
            Asked::Here,
            &site.id,
            &target,
            &a.id,
            Base::default(),
            None,
            None,
        );
        let rb = restore(
            &pool,
            Asked::Here,
            &site.id,
            &target,
            &a.id,
            Base::default(),
            None,
            None,
        );
        let (x, y) = tokio::join!(ra, rb);
        assert!(x.is_ok());
        assert!(y.is_ok());
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    #[tokio::test]
    async fn restore_is_refused_when_someone_else_wrote_since() {
        let (pool, site, page) = seed().await;
        let saved = save_named(
            &pool,
            Asked::Here,
            NewNamed {
                site_id: &site.id,
                target: &Target::page(&page.id),
                name: "a",
                author_id: None,
                ip: None,
            },
        )
        .await
        .unwrap();
        let mut edited = page.clone();
        edited.tree.children[0].text = Some("Theirs".into());
        pages::update(&pool, &edited).await.unwrap();
        let old = Base {
            revision: Some(1),
            client: Some("tab"),
            ..Base::default()
        };
        let err = restore(
            &pool,
            Asked::Here,
            &site.id,
            &Target::page(&page.id),
            &saved.id,
            old,
            None,
            None,
        )
        .await;
        assert!(matches!(err, Err(SaveError::Clash(_))));
        let still = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(still.tree, edited.tree);
        let seen = Base {
            accept: Some(2),
            ..old
        };
        restore(
            &pool,
            Asked::Here,
            &site.id,
            &Target::page(&page.id),
            &saved.id,
            seen,
            None,
            None,
        )
        .await
        .unwrap();
    }
}
