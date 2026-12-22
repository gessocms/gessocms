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
            FROM pages WHERE deleted_at IS NULL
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

/// Counts are mutually exclusive and cover every page outside the trash,
/// including those beyond the first page.
pub async fn summary(pool: &SqlitePool) -> Result<(i64, i64, i64), DbError> {
    Ok(sqlx::query_as(
        "SELECT count(*) FILTER (WHERE published_at IS NULL),
                count(*) FILTER (WHERE updated_at <= published_at),
                count(*) FILTER (WHERE updated_at > published_at)
         FROM pages WHERE deleted_at IS NULL",
    )
    .fetch_one(pool)
    .await?)
}

#[derive(sqlx::FromRow)]
pub struct Event {
    pub id: i64,
    pub at: i64,
    pub action: String,
    pub page: String,
    pub title: String,
    pub actor: Option<String>,
    /// The page still exists outside the trash, so it can be opened.
    pub open: bool,
}

/// Editorial history of pages. Purged pages keep their rows under the title
/// they had. Never expose authentication events, IPs, patch bodies or details.
pub async fn activity(
    pool: &SqlitePool,
    page: Option<&str>,
    before: i64,
) -> Result<Vec<Event>, DbError> {
    Ok(sqlx::query_as(
        "SELECT a.id, a.at, a.event AS action, a.subject AS page,
                COALESCE(p.title, a.label, 'Deleted page') AS title,
                COALESCE(u.display_name, u.name) AS actor,
                p.id IS NOT NULL AND p.deleted_at IS NULL AS open
         FROM audit_log a LEFT JOIN pages p ON p.id = a.subject
              LEFT JOIN users u ON u.id = a.actor
         WHERE a.id < ?1 AND a.subject IS NOT NULL AND (?2 IS NULL OR a.subject = ?2)
           AND a.event IN ('page.create', 'page.publish', 'page.unpublish', 'page.update',
               'page.trash', 'page.restore', 'page.delete', 'page.schedule',
               'page.schedule.cancel', 'page.schedule.stale', 'page.schedule.failed',
               'page.approval.submit', 'page.approval.approve',
               'page.approval.request_changes', 'page.approval.withdraw',
               'change_keep', 'change_undo', 'version_save', 'version_restore',
               'version_delete')
         ORDER BY a.id DESC LIMIT 31",
    )
    .bind(before)
    .bind(page)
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

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(summary(&pool).await.unwrap(), (1, 0, 0));
        let listed = pages(&pool, "", "", 0).await.unwrap();
        assert_eq!(
            listed.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
            ["kept"]
        );
        assert!(pages(&pool, "gone", "draft", 0).await.unwrap().is_empty());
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
        assert!(activity(&pool, Some("p"), i64::MAX).await.unwrap()[0].open);
        sqlx::query("DELETE FROM pages WHERE id = 'p'")
            .execute(&pool)
            .await
            .unwrap();
        let rows = activity(&pool, Some("p"), i64::MAX).await.unwrap();
        assert_eq!(
            rows.iter().map(|e| e.action.as_str()).collect::<Vec<_>>(),
            ["page.delete", "page.publish", "page.create"]
        );
        assert!(rows.iter().all(|e| e.title == "Pricing" && !e.open));
    }
}
