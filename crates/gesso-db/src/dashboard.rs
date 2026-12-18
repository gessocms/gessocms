//! Dashboard reads only summaries. Draft trees are loaded separately on demand.
use crate::DbError;
use sqlx::SqlitePool;

pub struct Card {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub updated: i64,
    pub state: String,
}

pub async fn pages(
    pool: &SqlitePool,
    search: &str,
    filter: &str,
    offset: i64,
) -> Result<Vec<Card>, DbError> {
    Ok(sqlx::query_as!(
        Card,
        r#"
        WITH cards AS (
            SELECT id, title, slug, updated_at,
              CASE WHEN published_at IS NULL THEN 'draft'
                   WHEN updated_at > published_at THEN 'changed'
                   ELSE 'published' END AS state
            FROM pages
        )
        SELECT id AS "id!", title AS "name!", slug AS "slug!", updated_at AS "updated!",
               state AS "state!: String"
        FROM cards
        WHERE (? = '' OR instr(lower(title || ' /' || slug), lower(?)) > 0)
          AND (? = '' OR state = ?)
        ORDER BY updated_at DESC, id DESC LIMIT 13 OFFSET ?
    "#,
        search,
        search,
        filter,
        filter,
        offset
    )
    .fetch_all(pool)
    .await?)
}

/// Counts are mutually exclusive and cover all pages, including those beyond the first page.
pub async fn summary(pool: &SqlitePool) -> Result<(i64, i64, i64), DbError> {
    Ok(sqlx::query_as(
        "SELECT count(*) FILTER (WHERE published_at IS NULL),
                count(*) FILTER (WHERE updated_at <= published_at),
                count(*) FILTER (WHERE updated_at > published_at)
         FROM pages",
    )
    .fetch_one(pool)
    .await?)
}

pub struct Event {
    pub id: i64,
    pub at: i64,
    pub action: String,
    pub page: String,
    pub title: String,
    pub actor: Option<String>,
}

/// Never expose authentication events, IPs, patch bodies or audit details.
pub async fn activity(
    pool: &SqlitePool,
    page: Option<&str>,
    before: i64,
) -> Result<Vec<Event>, DbError> {
    Ok(sqlx::query_as!(
        Event,
        r#"
        SELECT a.id AS "id!", a.at AS "at!", a.event AS "action!",
               p.id AS "page!", p.title AS "title!",
               coalesce(u.display_name, u.name) AS "actor?: String"
        FROM audit_log a JOIN pages p ON p.id=a.subject LEFT JOIN users u ON u.id=a.actor
        WHERE a.id < ? AND (? IS NULL OR p.id = ?)
          AND a.event IN ('page.create','page.publish','page.unpublish',
              'change_keep','change_undo','version_save','version_restore','version_delete')
        ORDER BY a.id DESC LIMIT 31
    "#,
        before,
        page,
        page
    )
    .fetch_all(pool)
    .await?)
}

pub struct Invitation {
    pub id: String,
    pub role: String,
    pub created: i64,
    pub expires: i64,
    pub used: Option<i64>,
    pub sender: Option<String>,
}

pub async fn invitations(pool: &SqlitePool, offset: i64) -> Result<Vec<Invitation>, DbError> {
    Ok(sqlx::query_as!(
        Invitation,
        r#"
        SELECT i.public_id AS "id!", i.role AS "role!", i.created_at AS "created!",
               i.expires_at AS "expires!", i.used_at AS "used?",
               coalesce(u.display_name,u.name) AS "sender?: String"
        FROM invites i LEFT JOIN users u ON u.id=i.created_by
        ORDER BY i.created_at DESC, i.public_id DESC LIMIT 21 OFFSET ?
    "#,
        offset
    )
    .fetch_all(pool)
    .await?)
}

pub async fn cancel_invite(pool: &SqlitePool, id: &str) -> Result<bool, DbError> {
    let now = crate::now_ms();
    Ok(sqlx::query!(
        "DELETE FROM invites WHERE public_id=? AND used_at IS NULL AND expires_at>?",
        id,
        now
    )
    .execute(pool)
    .await?
    .rows_affected()
        == 1)
}
