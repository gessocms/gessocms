//! Dashboard reads only summaries. Draft trees are loaded separately on demand.
use crate::audit::{self, SITTING_MS};
use crate::listing::{counts_of, counts_of_all, Counts};
use crate::own_roles::Within;
use crate::sessions::Asked;
use crate::standing::{
    changed_items, changed_pages, page_changed, ready, standing_columns, standing_joins, Standing,
};
use crate::targets::{item_title, targets};
use crate::users::Audit;
use crate::DbError;
use gesso_core::reach::Reach;
use sqlx::{AssertSqlSafe, FromRow, Row, SqlitePool};

pub struct Card {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub updated: i64,
    pub standing: Standing,
}

/// `filter` is `draft`, `live`, `changed` or `scheduled`. They overlap: see
/// [`crate::listing::State`]. `published` is the older name of `live`.
pub async fn pages(
    pool: &SqlitePool,
    search: &str,
    filter: &str,
    offset: i64,
    reach: &Reach,
) -> Result<Vec<Card>, DbError> {
    let sql = concat!(
        "WITH cards AS (
            SELECT p.id, p.title AS name, p.slug, p.updated_at AS updated, ",
        standing_columns!("p", page_changed!()),
        ", ",
        page_changed!(),
        " AS changed FROM pages p",
        standing_joins!("p"),
        "WHERE p.deleted_at IS NULL AND p.page_kind = 'page' AND $reach
        )
        SELECT * FROM cards
        WHERE (?1 = '' OR instr(lower(name || ' /' || slug), lower(?1)) > 0)
          AND CASE ?2 WHEN 'draft' THEN NOT public AND pending <> 'planned'
                      WHEN 'live' THEN public WHEN 'published' THEN public
                      WHEN 'changed' THEN changed WHEN 'scheduled' THEN pending = 'planned'
                      WHEN 'approved' THEN id IN (",
        ready!(),
        ")
                      ELSE 1 END
        ORDER BY updated DESC, slug, id DESC LIMIT 13 OFFSET ?3"
    )
    .replacen("$reach", &reach.pages("p"), 1);
    let rows = sqlx::query(AssertSqlSafe(sql))
        .bind(search)
        .bind(filter)
        .bind(offset)
        .fetch_all(pool)
        .await?;
    rows.iter()
        .map(|row| {
            Ok(Card {
                id: row.try_get("id")?,
                name: row.try_get("name")?,
                slug: row.try_get("slug")?,
                updated: row.try_get("updated")?,
                standing: Standing::from_row(row)?,
            })
        })
        .collect()
}

macro_rules! summary {
    ($from:literal, $t:literal, $changed:expr) => {
        concat!(
            "WITH planned AS (SELECT target_id FROM schedules WHERE status = 'pending')
             SELECT count(*) FILTER (WHERE NOT public AND NOT planned) AS draft,
                    count(*) FILTER (WHERE public) AS live,
                    count(*) FILTER (WHERE public AND NOT changed) AS published,
                    count(*) FILTER (WHERE changed) AS changed,
                    0 AS trashed,
                    count(*) FILTER (WHERE planned) AS scheduled,
                    count(*) FILTER (WHERE NOT planned AND id IN (
                        SELECT target_id FROM approvals WHERE ready = 1)
                        AND (NOT public OR changed)) AS approved,
                    count(*) AS total
             FROM (SELECT ",
            $t,
            ".id, ",
            $t,
            ".published_at IS NOT NULL AS public, ",
            $t,
            ".id IN planned AS planned, ",
            $t,
            ".id IN (",
            $changed,
            ") AS changed FROM ",
            $from,
            " WHERE deleted_at IS NULL)"
        )
    };
}

/// Both lists come from an index, so no item is read for this.
const ITEMS: &str = summary!(
    "items i INDEXED BY items_standing_idx",
    "i",
    changed_items!()
);

/// Every page and every item outside the trash that somebody works on.
pub async fn summary(pool: &SqlitePool, reach: &Reach) -> Result<(Counts, Counts), DbError> {
    if let Some((collections, single)) = reach.split_items("i") {
        let count = |sql: String| sqlx::query_as::<_, Counts>(AssertSqlSafe(sql)).fetch_one(pool);
        let here = |t: &str, which: String| format!("{t}.deleted_at IS NULL AND {which}");
        let pages = counts_of("pages p", "p", &here("p", reach.pages("p")));
        let items = counts_of("items i", "i", &here("i", single));
        let (pages, single) = (count(pages).await?, count(items).await?);
        let whole = counts_of_all(&mut *pool.acquire().await?, &collections).await?;
        // Nothing here tells of the trash.
        let items = Counts {
            draft: whole.draft + single.draft,
            live: whole.live + single.live,
            published: whole.published + single.published,
            changed: whole.changed + single.changed,
            trashed: 0,
            scheduled: whole.scheduled + single.scheduled,
            approved: whole.approved + single.approved,
            total: whole.total + single.total,
        };
        return Ok((pages, items));
    }
    let pages = summary!(
        "(SELECT * FROM pages WHERE page_kind = 'page') p",
        "p",
        changed_pages!()
    );
    let pages = sqlx::query_as(pages).fetch_one(pool).await?;
    Ok((pages, sqlx::query_as(ITEMS).fetch_one(pool).await?))
}

#[derive(sqlx::FromRow)]
pub struct Event {
    pub id: i64,
    pub at: i64,
    /// An event of the audit log. What was done with a suggestion is
    /// `suggestion.keep`, `suggestion.discard` or `suggestion.undo`.
    pub action: String,
    /// `page`, `item`, `part` for a shared part, or `suggestion` for one that
    /// changes no text of a page.
    pub kind: String,
    /// Id of the page, the item or the suggestion.
    pub page: String,
    /// Collection of an item that still exists.
    pub collection: Option<String>,
    pub title: String,
    pub actor: Option<String>,
    /// It still exists outside the trash, so it can be opened.
    pub open: bool,
    /// The app that suggested it. Empty for the AI in the editor.
    #[sqlx(skip)]
    pub app: Option<String>,
    /// The suggestion, as long as it can be opened.
    #[sqlx(skip)]
    pub suggestion: Option<String>,
    detail: Option<String>,
    /// Saves that the event stands for, and when the first of them was.
    edits: i64,
    since: i64,
}

impl Event {
    /// Tell a decision about a suggestion from an edit.
    fn read(&mut self) {
        let detail = self.detail.take().unwrap_or_default();
        if let Some(way) = self.action.strip_prefix("change.") {
            self.action = format!("suggestion.{way}");
            self.app = detail.strip_prefix("by ").map(str::to_owned);
            self.suggestion = Some(self.page.clone());
            return;
        }
        let (from, way) = match (&*self.action, detail.rsplit_once(", ")) {
            ("change_undo", Some((from, "discarded"))) => (from, "discard"),
            ("change_undo", Some((from, "taken back"))) => (from, "undo"),
            ("change_keep", _) => (&*detail, "keep"),
            _ => return,
        };
        if let Some(rest) = from.strip_prefix("suggestion by ") {
            let Some((app, id)) = rest.rsplit_once(" (") else {
                return;
            };
            self.app = Some(app.to_owned());
            self.suggestion = id.strip_suffix(')').map(str::to_owned);
        } else if from != "AI suggestion" {
            return;
        }
        self.action = format!("suggestion.{way}");
    }

    /// Whether this goes on with what `newer` says.
    fn is_run(&self, newer: &Self) -> bool {
        self.action == newer.action
            && self.suggestion == newer.suggestion
            && (self.action == "change_keep" || self.action.starts_with("suggestion."))
    }
}

/// One line of the feed: an event, or a run of edits by one person.
pub struct Entry {
    /// Newest event in the run.
    pub event: Event,
    pub count: i64,
    oldest: i64,
}

pub struct Activity {
    pub entries: Vec<Entry>,
    /// Pass as `before` for older entries. `None` at the end.
    pub next: Option<i64>,
}

const ENTRIES: usize = 30;
const CHUNK: i64 = 200;
/// Longest stretch of history one request reads.
const MAX_CHUNKS: usize = 20;

/// What happened to pages and items, newest first, or to one of them. Edits by
/// one person to one of them within a sitting are one entry. Older logs have a
/// row for every save.
pub async fn activity(
    pool: &SqlitePool,
    page: Option<&str>,
    before: i64,
    reach: &Reach,
) -> Result<Activity, DbError> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut cursor = before;
    for _ in 0..MAX_CHUNKS {
        let rows = events(pool, page, cursor, reach).await?;
        let last = (rows.len() as i64) < CHUNK;
        for row in rows {
            // The latest entry for this person and page, unless it is too old.
            let run = entries.iter().rposition(|e| {
                e.event.page == row.page
                    && e.event.actor == row.actor
                    && e.oldest - row.at < SITTING_MS
            });
            let (id, edits, since) = (row.id, row.edits, row.since);
            match run.map(|i| &mut entries[i]) {
                Some(e) if row.is_run(&e.event) => {
                    e.count += edits;
                    e.oldest = since;
                }
                _ => {
                    if entries.len() == ENTRIES {
                        return Ok(Activity {
                            entries,
                            next: Some(cursor),
                        });
                    }
                    entries.push(Entry {
                        count: edits,
                        oldest: since,
                        event: row,
                    });
                }
            }
            cursor = id;
        }
        if last {
            return Ok(Activity {
                entries,
                next: None,
            });
        }
    }
    Ok(Activity {
        entries,
        next: Some(cursor),
    })
}

/// What was purged keeps its rows under the title it had. Never expose
/// authentication events, IPs, patch bodies or audit details, of which only the
/// app of a suggestion is told.
async fn events(
    pool: &SqlitePool,
    page: Option<&str>,
    before: i64,
    reach: &Reach,
) -> Result<Vec<Event>, DbError> {
    let sql = concat!(
        "SELECT a.id, a.at, a.event AS action, a.subject AS page, i.collection_id AS collection,
                CASE WHEN a.event GLOB 'change.*' THEN 'suggestion'
                     WHEN i.id IS NOT NULL OR a.event GLOB 'item.*' THEN 'item'
                     WHEN p.page_kind = 'part' OR a.event GLOB 'part.*' THEN 'part'
                     ELSE 'page' END AS kind,
                COALESCE(p.title, iif(i.id IS NULL, NULL, ",
        item_title!(),
        "), a.label, CASE WHEN a.event GLOB 'item.*' THEN 'Deleted item'
                          WHEN a.event GLOB 'change.*' THEN '' ELSE 'Deleted page' END) AS title,
                COALESCE(u.display_name, u.name) AS actor,
                (p.id IS NOT NULL AND p.deleted_at IS NULL)
                    OR (i.id IS NOT NULL AND i.deleted_at IS NULL)
                    OR a.event GLOB 'change.*' AS open,
                iif(a.event GLOB 'change[._]*', a.detail, NULL) AS detail, a.edits, COALESCE(a.since, a.at) AS since
         FROM audit_log a LEFT JOIN pages p ON p.id = a.subject
              LEFT JOIN items i ON i.id = a.subject
              LEFT JOIN collections c ON c.id = i.collection_id
              LEFT JOIN users u ON u.id = a.actor
         WHERE a.id < ?1 AND a.subject IS NOT NULL AND $reach AND (?2 IS NULL OR a.subject = ?2)
           AND (a.event IN ('change_keep', 'change_undo', 'version_save', 'version_restore',
                   'version_delete', 'back_to_live')
                -- What a suggestion does to a page has its own row there.
                OR (a.event IN ('change.keep', 'change.discard', 'change.undo')
                    AND EXISTS (SELECT 1 FROM change_sets s WHERE s.id = a.subject)
                    AND NOT EXISTS (SELECT 1 FROM changes e WHERE e.set_id = a.subject))
                OR (substr(a.event, 1, 5) IN ('page.', 'item.', 'part.') AND substr(a.event, 6) IN
                   ('create', 'publish', 'unpublish', 'put_back', 'update', 'trash', 'restore', 'delete',
                    'schedule', 'schedule.cancel', 'schedule.stale', 'schedule.failed',
                    'approval.submit', 'approval.approve', 'approval.request_changes',
                    'approval.withdraw')))
         ORDER BY a.id DESC LIMIT ?3"
    )
    .replacen("$reach", &reach.targets("a.subject"), 1);
    let mut events: Vec<Event> = sqlx::query_as(AssertSqlSafe(sql))
        .bind(before)
        .bind(page)
        .bind(CHUNK)
        .fetch_all(pool)
        .await?;
    events.iter_mut().for_each(Event::read);
    let named: Vec<&String> = events
        .iter()
        .filter_map(|e| e.suggestion.as_ref())
        .collect();
    if named.is_empty() {
        return Ok(events);
    }
    let there: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM change_sets WHERE id IN (SELECT value FROM json_each(?))",
    )
    .bind(serde_json::to_string(&named)?)
    .fetch_all(pool)
    .await?;
    for event in &mut events {
        event.suggestion = event.suggestion.take().filter(|id| there.contains(id));
    }
    Ok(events)
}

/// Kind of the target `t`, with shared parts by their own name.
macro_rules! kind {
    () => {
        "iif(EXISTS (SELECT 1 FROM pages p WHERE p.id = t.id AND p.page_kind = 'part'), 'part', t.kind) AS kind"
    };
}

/// A page or an item in the publishing calendar.
#[derive(sqlx::FromRow)]
pub struct Entered {
    /// `page`, `item`, or `part` for a shared part.
    pub kind: String,
    pub id: String,
    pub collection_id: Option<String>,
    pub title: String,
}

#[derive(sqlx::FromRow)]
pub struct Due {
    #[sqlx(flatten)]
    pub about: Entered,
    pub due_at: i64,
    pub status: String,
}

/// What is scheduled in a stretch of time, soonest first. What goes online with
/// a release is not in it: see [`releases_due`].
pub async fn due(
    pool: &SqlitePool,
    site_id: &str,
    start: i64,
    end: i64,
    reach: &Reach,
) -> Result<Vec<Due>, DbError> {
    Ok(sqlx::query_as(AssertSqlSafe(format!(
        "WITH targets AS ({targets})
         SELECT {kind}, t.id, t.collection_id, t.title, s.due_at, s.status
         FROM schedules s JOIN targets t ON t.kind = s.target_kind AND t.id = s.target_id
         WHERE t.site_id = ?1 AND t.deleted_at IS NULL AND s.due_at >= ?2 AND s.due_at < ?3
           AND s.release_id IS NULL AND {within}
         ORDER BY s.due_at, t.id",
        targets = targets("SELECT target_id FROM schedules WHERE due_at >= ?2 AND due_at < ?3"),
        kind = kind!(),
        within = reach.targets("t.id")
    )))
    .bind(site_id)
    .bind(start)
    .bind(end)
    .fetch_all(pool)
    .await?)
}

/// What goes offline in a stretch of time, soonest first.
pub async fn ending(
    pool: &SqlitePool,
    site_id: &str,
    start: i64,
    end: i64,
    reach: &Reach,
) -> Result<Vec<Due>, DbError> {
    Ok(sqlx::query_as(AssertSqlSafe(format!(
        "WITH targets AS ({targets})
         SELECT {kind}, t.id, t.collection_id, t.title, e.due_at, e.status
         FROM end_dates e JOIN targets t ON t.kind = e.target_kind AND t.id = e.target_id
         WHERE t.site_id = ?1 AND t.deleted_at IS NULL AND e.due_at >= ?2 AND e.due_at < ?3
           AND {within}
         ORDER BY e.due_at, t.id",
        targets = targets("SELECT target_id FROM end_dates WHERE due_at >= ?2 AND due_at < ?3"),
        kind = kind!(),
        within = reach.targets("t.id")
    )))
    .bind(site_id)
    .bind(start)
    .bind(end)
    .fetch_all(pool)
    .await?)
}

/// What went online by hand or with an import and is still there, with when.
#[derive(sqlx::FromRow)]
pub struct Online {
    #[sqlx(flatten)]
    pub about: Entered,
    pub at: i64,
}

/// The most that the calendar shows of one stretch of time.
pub const ONLINE: usize = 500;

/// What visitors see since a stretch of time, soonest first: an item from the
/// day it first went online, or the one it names, and a page from the last time
/// it was published. Layouts and shared parts are no news for visitors. What a
/// plan put online is not in it: see [`due`]. One more than [`ONLINE`] when
/// there is more.
pub async fn online(
    pool: &SqlitePool,
    site_id: &str,
    start: i64,
    end: i64,
    reach: &Reach,
) -> Result<Vec<Online>, DbError> {
    Ok(sqlx::query_as(AssertSqlSafe(format!(
        "WITH online(id, at) AS MATERIALIZED (
             SELECT * FROM (
                 SELECT i.id, i.first_published_at AS at
                 FROM collections c CROSS JOIN items i ON i.collection_id = c.id
                 WHERE c.site_id = ?1 AND i.published_at IS NOT NULL AND i.deleted_at IS NULL
                   AND i.first_published_at >= ?2 AND i.first_published_at < ?3
                 UNION ALL
                 SELECT id, published_at FROM pages INDEXED BY pages_online_idx
                 WHERE published_at IS NOT NULL AND published_at >= ?2 AND published_at < ?3
                   AND deleted_at IS NULL AND +site_id = ?1 AND page_kind = 'page') o
             WHERE {reached}
               AND NOT EXISTS (SELECT 1 FROM schedules s WHERE s.target_id = o.id
                   AND s.status = 'published' AND s.release_id IS NULL
                   AND s.due_at BETWEEN o.at - 86400000 AND o.at)
             ORDER BY at, id LIMIT ?4),
         targets AS ({targets})
         SELECT {kind}, t.id, t.collection_id, t.title, o.at
         FROM online o CROSS JOIN targets t ON t.id = o.id
         ORDER BY o.at, o.id",
        targets = targets("SELECT id FROM online"),
        kind = kind!(),
        reached = reach.targets("o.id")
    )))
    .bind(site_id)
    .bind(start)
    .bind(end)
    .bind(ONLINE as i64 + 1)
    .fetch_all(pool)
    .await?)
}

/// A release in the calendar, on the day it is planned for or went online.
#[derive(Debug, sqlx::FromRow, serde::Serialize)]
pub struct ReleaseDue {
    pub id: String,
    pub name: String,
    pub state: String,
    pub at: i64,
    pub count: i64,
}

/// For those who work on all of the site: a release is about all of it.
pub async fn releases_due(
    pool: &SqlitePool,
    site_id: &str,
    start: i64,
    end: i64,
) -> Result<Vec<ReleaseDue>, DbError> {
    Ok(sqlx::query_as(
        "SELECT * FROM (
            SELECT r.id, r.name, r.state, iif(r.state = 'planned', r.due_at, r.published_at) AS at,
                (SELECT count(*) FROM release_entries e WHERE e.release_id = r.id) AS count
            FROM releases r WHERE r.site_id = ? AND r.state IN ('planned', 'published'))
         WHERE at >= ? AND at < ? ORDER BY at, id",
    )
    .bind(site_id)
    .bind(start)
    .bind(end)
    .fetch_all(pool)
    .await?)
}

/// Something that waits for a review, and by when it should be done.
#[derive(sqlx::FromRow)]
pub struct Waits {
    #[sqlx(flatten)]
    pub about: Entered,
    /// A day such as `2031-05-04`.
    pub due_on: Option<String>,
}

/// A release that waits for a review until a day.
#[derive(Debug, sqlx::FromRow, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseWanted {
    pub id: String,
    pub name: String,
    pub due_on: String,
}

pub async fn releases_wanted(
    pool: &SqlitePool,
    site_id: &str,
) -> Result<Vec<ReleaseWanted>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, name, due_on FROM releases
         WHERE site_id = ? AND state = 'open' AND review = 'in_review' AND due_on IS NOT NULL
         ORDER BY due_on, id",
    )
    .bind(site_id)
    .fetch_all(pool)
    .await?)
}

/// What waits for a review: what is due first, then by title.
pub async fn in_review(
    pool: &SqlitePool,
    site_id: &str,
    reach: &Reach,
) -> Result<Vec<Waits>, DbError> {
    Ok(sqlx::query_as(AssertSqlSafe(format!(
        "WITH targets AS ({targets})
         SELECT {kind}, t.id, t.collection_id, t.title, a.due_on
         FROM approvals a JOIN targets t ON t.kind = a.target_kind AND t.id = a.target_id
         WHERE t.site_id = ? AND t.deleted_at IS NULL AND a.status = 'in_review' AND {within}
         ORDER BY a.due_on IS NULL, a.due_on, t.title COLLATE NOCASE, t.id",
        // As the index of what waits has it.
        targets = targets(
            "SELECT target_id FROM approvals WHERE status IN ('in_review', 'changes_requested')"
        ),
        kind = kind!(),
        within = reach.targets("t.id")
    )))
    .bind(site_id)
    .fetch_all(pool)
    .await?)
}

/// Approved drafts that nobody has published or planned, by title. An
/// index knows them, and few wait at a time: the lists of pages and items have
/// the rest.
pub async fn ready(
    pool: &SqlitePool,
    site_id: &str,
    reach: &Reach,
) -> Result<Vec<Entered>, DbError> {
    Ok(sqlx::query_as(AssertSqlSafe(format!(
        "WITH targets AS ({targets})
         SELECT {kind}, t.id, t.collection_id, t.title
         FROM approvals a JOIN targets t ON t.kind = a.target_kind AND t.id = a.target_id
         WHERE t.site_id = ? AND t.deleted_at IS NULL AND {within}
         ORDER BY t.title COLLATE NOCASE, t.id LIMIT 50",
        targets = targets(crate::standing::READY),
        kind = kind!(),
        within = reach.targets("t.id")
    )))
    .bind(site_id)
    .fetch_all(pool)
    .await?)
}

#[derive(sqlx::FromRow)]
pub struct Invitation {
    pub id: String,
    pub role: String,
    pub design: bool,
    pub messages: bool,
    /// What the site calls the role, when it is one of its own.
    pub role_name: Option<String>,
    /// Whom it is for, in the words of whoever made it.
    pub for_whom: Option<String>,
    pub created: i64,
    pub expires: i64,
    pub used: Option<i64>,
    pub sender: Option<String>,
}

pub async fn invitations(pool: &SqlitePool, offset: i64) -> Result<Vec<Invitation>, DbError> {
    Ok(sqlx::query_as(
        "SELECT i.public_id AS id, i.role, i.may_design AS design, i.may_read_messages AS messages,
                (SELECT name FROM roles r WHERE r.id = i.role_id) AS role_name, i.for_whom,
                i.created_at AS created, i.expires_at AS expires, i.used_at AS used,
                coalesce(u.display_name, u.name) AS sender
         FROM invites i LEFT JOIN users u ON u.id = i.created_by
         ORDER BY i.created_at DESC, i.public_id DESC LIMIT 21 OFFSET ?",
    )
    .bind(offset)
    .fetch_all(pool)
    .await?)
}

/// Take an invitation back that nobody has used. Returns the role it was for.
pub async fn cancel_invite(
    pool: &SqlitePool,
    asked: Asked<'_>,
    id: &str,
    by: Audit<'_>,
) -> Result<Option<String>, DbError> {
    let mut tx = asked.begin(pool).await?;
    let given: Option<crate::users::GivenRow> = sqlx::query_as(
        "SELECT role, may_design, may_read_messages, role_id, places FROM invites
         WHERE public_id = ? AND used_at IS NULL AND expires_at > ?",
    )
    .bind(id)
    .bind(crate::now_ms())
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(given) = given {
        let given = crate::own_roles::Given::try_from(given)?;
        let rights = given.rights_in(&mut tx).await?;
        asked.may_give(&rights)?;
    }
    let role: Option<String> = sqlx::query_scalar(
        "DELETE FROM invites WHERE public_id=? AND used_at IS NULL AND expires_at>? RETURNING role",
    )
    .bind(id)
    .bind(crate::now_ms())
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(role) = &role {
        audit::record(
            &mut *tx,
            "invite_revoked",
            by.actor,
            None,
            by.ip,
            Some(role),
        )
        .await?;
        tx.commit().await?;
    }
    Ok(role)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{audit, pages, sites, test_pool};
    use gesso_core::content::{new_id, Page, Site};
    use gesso_core::reach::Place;
    use serde_json::Map;

    /// After an import every item was saved and published at the same moment, so
    /// the times say nothing and the texts would have to be compared.
    #[tokio::test]
    async fn counting_changes_reads_no_text_and_misses_none() {
        let posts = crate::items::tests::posts(Vec::new()).await;
        let (pool, posts) = (&posts.pool, &posts.collection.id);
        let every = "WITH live(live) AS (VALUES (0), (1)), gone(gone) AS (VALUES (NULL), (9)),
                 times(at) AS (VALUES (1), (5), (9)), same(same) AS (VALUES (0), (1))
             INSERT INTO items (id, collection_id, slug, data_json, created_at, updated_at, deleted_at,
                 published_at, first_published_at, published_slug, published_data_json, published_seo_json)
             SELECT 'i' || row_number() OVER (), ?, 's' || row_number() OVER (), '{\"a\":1}', 1, at, gone,
                 iif(live, 5, NULL), iif(live, 5, NULL), iif(live, 's' || row_number() OVER (), NULL),
                 iif(live, iif(same, '{\"a\":1}', '{\"a\":2}'), NULL), iif(live, '{}', NULL)
             FROM live, gone, times, same";
        sqlx::query(every).bind(posts).execute(pool).await.unwrap();
        let read = concat!(
            "SELECT count(*) FROM items i NOT INDEXED WHERE i.deleted_at IS NULL AND ",
            crate::standing::item_changed!()
        );
        let read: i64 = sqlx::query_scalar(read).fetch_one(pool).await.unwrap();
        // Saved at the moment of publishing, and later.
        assert_eq!(read, 2);
        let (_, all) = summary(pool, &Reach::Everywhere).await.unwrap();
        let mut conn = pool.acquire().await.unwrap();
        let one = crate::listing::counts_in(&mut conn, posts, &Reach::Everywhere)
            .await
            .unwrap();
        // Who is limited to all of it has the same numbers, and to one of its
        // entries those of one.
        let whole = Reach::only(vec![Place::Collection { id: posts.into() }]);
        let sql = "SELECT id FROM items WHERE deleted_at IS NULL AND collection_id = ?";
        let ids: Vec<String> = sqlx::query_scalar(sql)
            .bind(posts)
            .fetch_all(&mut *conn)
            .await
            .unwrap();
        let each = |id: &String| Place::Item {
            collection: posts.into(),
            id: id.clone(),
        };
        let every = Reach::only(ids.iter().map(each).collect());
        let counted = crate::listing::counts_in(&mut conn, posts, &every);
        let counted = counted.await.unwrap();
        assert_eq!(
            counted,
            Counts {
                trashed: 0,
                ..one.clone()
            }
        );
        let single = Reach::only(vec![each(&ids[0])]);
        let counted = crate::listing::counts_in(&mut conn, posts, &single);
        assert_eq!(counted.await.unwrap().total, 1);
        drop(conn);
        assert_eq!(summary(pool, &whole).await.unwrap().1, all);
        // Nothing counts twice for who has all of it and some of it by name.
        let both = Reach::only(vec![
            each(&ids[0]),
            Place::Collection { id: posts.into() },
            each(&ids[1]),
            Place::Collection { id: posts.into() },
        ]);
        assert_eq!(summary(pool, &both).await.unwrap().1, all);
        assert_eq!(summary(pool, &every).await.unwrap().1, all);
        for (reach, total) in [(&single, 1), (&Reach::only(vec![]), 0)] {
            assert_eq!(summary(pool, reach).await.unwrap().1.total, total);
        }
        assert_eq!((all.changed, one.changed), (read, read));
        assert_eq!((all.live, all.published, all.draft), (6, 4, 6));

        // The program that SQLite makes of it opens the table and never looks
        // into a row of it.
        let root = "SELECT rootpage FROM sqlite_schema WHERE type = 'table' AND name = 'items'";
        let root: i64 = sqlx::query_scalar(root).fetch_one(pool).await.unwrap();
        let steps = sqlx::AssertSqlSafe(format!("EXPLAIN {ITEMS}"));
        let steps: Vec<(i64, String, i64, i64)> =
            sqlx::query_as(steps).fetch_all(pool).await.unwrap();
        let of = |name: &'static str| steps.iter().filter(move |step| step.1 == name);
        let tables = of("OpenRead").filter(|step| step.3 == root);
        let tables: Vec<i64> = tables.map(|step| step.2).collect();
        // Once for each count that asks what has changed.
        assert_eq!(tables.len(), 3);
        assert!(!of("Column").any(|step| tables.contains(&step.2)));
    }

    /// The pages of a starter are made in one go, and their ids have no order.
    #[tokio::test]
    async fn pages_made_together_always_stand_in_the_same_order() {
        let pool = test_pool().await;
        let site = Site {
            id: new_id(),
            name: "Acme".into(),
            domain: "acme.test".into(),
            settings: Map::new(),
            created_at: 0,
        };
        let site = sites::create(&pool, site).await.unwrap();
        for (id, slug) in [("1", ""), ("3", "contact"), ("2", "about")] {
            let page = Page {
                id: format!("01J{id:0>23}"),
                site_id: site.id.clone(),
                slug: slug.into(),
                title: "Page".into(),
                tree: pages::sample_tree(),
                seo: Map::new(),
                updated_at: 0,
            };
            pages::create(&pool, page).await.unwrap();
        }
        let sql = "UPDATE pages SET updated_at = 5";
        sqlx::query(sql).execute(&pool).await.unwrap();
        let cards = super::pages(&pool, "", "", 0, &Reach::Everywhere)
            .await
            .unwrap();
        let order: Vec<&str> = cards.iter().map(|card| card.slug.as_str()).collect();
        assert_eq!(order, ["", "about", "contact"]);
    }

    #[tokio::test]
    async fn a_sitting_of_edits_is_one_entry_and_pages_do_not_repeat() {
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
                site_id: site.id,
                slug: String::new(),
                title: "Home".into(),
                tree: pages::sample_tree(),
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        for (id, name) in [("ana", "Ana"), ("bo", "Bo")] {
            sqlx::query(
                "INSERT INTO users (id, name, role, created_at) VALUES (?, ?, 'editor', 0)",
            )
            .bind(id)
            .bind(name)
            .execute(&pool)
            .await
            .unwrap();
        }
        // Two people save in turn, 250 times each.
        for i in 0..500 {
            let who = if i % 2 == 0 { "ana" } else { "bo" };
            audit::record(&pool, "change_keep", Some(who), Some(&page.id), None, None)
                .await
                .unwrap();
        }
        audit::record(
            &pool,
            "page.publish",
            Some("ana"),
            Some(&page.id),
            None,
            None,
        )
        .await
        .unwrap();
        // An hour earlier, a separate sitting.
        sqlx::query("UPDATE audit_log SET at = at - 3600000 WHERE id <= 100")
            .execute(&pool)
            .await
            .unwrap();
        let all = activity(&pool, None, i64::MAX, &Reach::Everywhere)
            .await
            .unwrap();
        let got: Vec<_> = all
            .entries
            .iter()
            .map(|e| {
                (
                    e.event.action.as_str(),
                    e.event.actor.as_deref().unwrap(),
                    e.count,
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                ("page.publish", "Ana", 1),
                ("change_keep", "Bo", 200),
                ("change_keep", "Ana", 200),
                ("change_keep", "Bo", 50),
                ("change_keep", "Ana", 50),
            ]
        );
        assert_eq!(all.next, None);

        // A row that stands for several saves counts them all.
        let mut conn = pool.acquire().await.unwrap();
        for _ in 0..3 {
            audit::record_edit(&mut conn, Some("bo"), &page.id, None)
                .await
                .unwrap();
        }
        drop(conn);
        let all = activity(&pool, None, i64::MAX, &Reach::Everywhere)
            .await
            .unwrap();
        assert_eq!(all.entries[0].count, 203);

        for _ in 0..35 {
            audit::record(
                &pool,
                "version_save",
                Some("bo"),
                Some(&page.id),
                None,
                None,
            )
            .await
            .unwrap();
        }
        let first = activity(&pool, Some(&page.id), i64::MAX, &Reach::Everywhere)
            .await
            .unwrap();
        assert_eq!(first.entries.len(), 30);
        let rest = activity(
            &pool,
            Some(&page.id),
            first.next.unwrap(),
            &Reach::Everywhere,
        )
        .await
        .unwrap();
        assert_eq!(rest.entries.len(), 10);
        assert!(rest.entries[0].event.id < first.entries[29].event.id);
    }

    /// An app may call itself what it wants.
    #[test]
    fn a_decision_about_a_suggestion_is_no_edit() {
        let read = |action: &str, detail: Option<&str>| {
            let mut event = Event {
                id: 1,
                at: 1,
                action: action.into(),
                kind: "page".into(),
                page: "p".into(),
                collection: None,
                title: "Home".into(),
                actor: None,
                open: true,
                app: None,
                suggestion: None,
                detail: detail.map(str::to_owned),
                edits: 1,
                since: 1,
            };
            event.read();
            (event.action, event.app, event.suggestion)
        };
        let told = |way: &str, app: Option<&str>, id: Option<&str>| {
            let own = |text: Option<&str>| text.map(str::to_owned);
            (format!("suggestion.{way}"), own(app), own(id))
        };
        let odd = "suggestion by Me (v2), discarded (ch_1)";
        let named = Some("Me (v2), discarded");
        for (action, detail, expected) in [
            ("change_keep", "AI suggestion", told("keep", None, None)),
            (
                "change_undo",
                "AI suggestion, discarded",
                told("discard", None, None),
            ),
            (
                "change_undo",
                "AI suggestion, taken back",
                told("undo", None, None),
            ),
            ("change_keep", odd, told("keep", named, Some("ch_1"))),
            (
                "change_undo",
                &format!("{odd}, taken back"),
                told("undo", named, Some("ch_1")),
            ),
            (
                "change.keep",
                "by Claude",
                told("keep", Some("Claude"), Some("p")),
            ),
        ] {
            assert_eq!(read(action, Some(detail)), expected, "{detail}");
        }
        for detail in [None, Some("suggested change")] {
            assert_eq!(read("change_keep", detail).0, "change_keep");
            assert_eq!(read("change_undo", detail).0, "change_undo");
        }
    }

    #[tokio::test]
    async fn trashed_pages_are_neither_counted_nor_listed() {
        let pool = crate::test_pool().await;
        sqlx::raw_sql(
            "INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', '', 0);
             INSERT INTO pages (id, site_id, slug, title, tree_json, updated_at, deleted_at)
                VALUES ('kept', 's', 'kept', 'Kept', '{}', 1, NULL),
                       ('gone', 's', 'gone', 'Gone', '{}', 1, 5);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let one = Counts {
            draft: 1,
            total: 1,
            ..Counts::default()
        };
        let none = Counts::default();
        assert_eq!(
            summary(&pool, &Reach::Everywhere).await.unwrap(),
            (one, none)
        );
        let listed = pages(&pool, "", "", 0, &Reach::Everywhere).await.unwrap();
        assert_eq!(
            listed.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["kept"]
        );
        assert!(pages(&pool, "gone", "draft", 0, &Reach::Everywhere)
            .await
            .unwrap()
            .is_empty());
    }

    #[tokio::test]
    async fn activity_still_names_a_page_after_it_is_purged() {
        let pool = crate::test_pool().await;
        sqlx::raw_sql(
            "INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', '', 0);
             INSERT INTO pages (id, site_id, slug, title, tree_json, updated_at)
                VALUES ('p', 's', 'p', 'Pricing', '{}', 1);",
        )
        .execute(&pool)
        .await
        .unwrap();
        for event in ["page.create", "page.publish", "page.delete", "login"] {
            crate::audit::record(&pool, event, None, Some("p"), None, None)
                .await
                .unwrap();
        }
        let before = activity(&pool, Some("p"), i64::MAX, &Reach::Everywhere)
            .await
            .unwrap();
        assert!(before.entries[0].event.open);
        sqlx::query("DELETE FROM pages WHERE id = 'p'")
            .execute(&pool)
            .await
            .unwrap();
        let rows = activity(&pool, Some("p"), i64::MAX, &Reach::Everywhere)
            .await
            .unwrap()
            .entries;
        assert_eq!(
            rows.iter()
                .map(|e| e.event.action.as_str())
                .collect::<Vec<_>>(),
            ["page.delete", "page.publish", "page.create"]
        );
        assert!(rows
            .iter()
            .all(|e| e.event.title == "Pricing" && !e.event.open));
    }
}
