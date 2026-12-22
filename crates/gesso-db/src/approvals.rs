//! Who has to agree before a change reaches visitors.
//!
//! A page is bound by approval when its site requires it, or once somebody
//! sends that page for review. An approval names the exact draft it covers:
//! [`check`] compares the stored digest with the draft being published, so an
//! approval cannot be carried over to other content.

use crate::{now_ms, pages, DbError};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use gesso_core::content::Page;
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;

/// Digest of a value, for "is this still what I looked at?" checks.
pub fn digest(value: &serde_json::Value) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(value.to_string()))
}

/// Identifies one state of a draft: its content, address and search settings.
pub fn revision(page: &Page) -> String {
    digest(&json!([
        page.site_id,
        page.title,
        page.slug,
        page.seo,
        page.tree,
        page.updated_at
    ]))
}

/// Whether the site requires approval for every live change.
pub async fn required(conn: &mut SqliteConnection, site_id: &str) -> Result<bool, DbError> {
    let on: Option<bool> =
        sqlx::query_scalar("SELECT require_approval FROM site_policies WHERE site_id = ?")
            .bind(site_id)
            .fetch_optional(conn)
            .await?;
    Ok(on.unwrap_or(false))
}

pub async fn set_required(
    conn: &mut SqliteConnection,
    site_id: &str,
    required: bool,
    actor: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO site_policies (site_id, require_approval, updated_at, updated_by)
         VALUES (?, ?, ?, ?)
         ON CONFLICT(site_id) DO UPDATE SET require_approval = excluded.require_approval,
            updated_at = excluded.updated_at, updated_by = excluded.updated_by",
    )
    .bind(site_id)
    .bind(required)
    .bind(now_ms())
    .bind(actor)
    .execute(conn)
    .await?;
    Ok(())
}

/// Whether taking this page off the site needs approval too: it is live, and
/// approval binds it.
pub async fn guards_live_page(conn: &mut SqliteConnection, page_id: &str) -> Result<bool, DbError> {
    let row: Option<(String, bool, bool)> = sqlx::query_as(
        "SELECT site_id, published_at IS NOT NULL,
                EXISTS (SELECT 1 FROM page_approvals WHERE page_id = pages.id)
         FROM pages WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(page_id)
    .fetch_optional(&mut *conn)
    .await?;
    let (site, live, enrolled) = row.ok_or(DbError::NotFound)?;
    Ok(live && (enrolled || required(conn, &site).await?))
}

/// Sites whose visitors would miss this media file: a published page, a
/// published item or the appearance shows it.
pub async fn sites_showing_media(
    conn: &mut SqliteConnection,
    media_id: &str,
) -> Result<Vec<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT site_id FROM pages WHERE published_at IS NOT NULL AND deleted_at IS NULL
            AND (instr(ifnull(published_tree_json, ''), ?1) > 0
                 OR instr(ifnull(published_seo_json, ''), ?1) > 0)
         UNION SELECT c.site_id FROM items i JOIN collections c ON c.id = i.collection_id
            WHERE i.status = 'published' AND instr(i.data_json, ?1) > 0
         UNION SELECT site_id FROM site_appearance WHERE instr(document, ?1) > 0",
    )
    .bind(media_id)
    .fetch_all(conn)
    .await?)
}

/// [`DbError::ApprovalRequired`] unless this draft may be published as it is.
/// Call it under the write lock that also publishes or schedules.
pub async fn check(conn: &mut SqliteConnection, page_id: &str) -> Result<(), DbError> {
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT status, revision FROM page_approvals WHERE page_id = ?")
            .bind(page_id)
            .fetch_optional(&mut *conn)
            .await?;
    let page = pages::get_in(conn, page_id)
        .await?
        .ok_or(DbError::NotFound)?;
    let allowed = match row {
        Some((status, approved)) => status == "approved" && approved == revision(&page),
        None => !required(conn, &page.site_id).await?,
    };
    if allowed {
        Ok(())
    } else {
        Err(DbError::ApprovalRequired)
    }
}

/// Remember that `user` changed this draft: whoever is on the list cannot
/// approve it. Writes that name their author ([`pages::update_by`]) do this on
/// their own. Call it for a page that was just created.
pub async fn note_editor(
    conn: &mut SqliteConnection,
    page_id: &str,
    user: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO page_draft_editors (page_id, user_id, edited_at)
         SELECT p.id, u.id, ? FROM pages p JOIN users u ON u.id = ? WHERE p.id = ?
         ON CONFLICT(page_id, user_id) DO UPDATE SET edited_at = excluded.edited_at",
    )
    .bind(now_ms())
    .bind(user)
    .bind(page_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Whether `user` changed the draft since it was last approved or published.
pub async fn edited_by(
    conn: &mut SqliteConnection,
    page_id: &str,
    user: &str,
) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM page_draft_editors WHERE page_id = ? AND user_id = ?)",
    )
    .bind(page_id)
    .bind(user)
    .fetch_one(conn)
    .await?)
}

/// The person who changed the draft most recently.
pub async fn last_editor(
    conn: &mut SqliteConnection,
    page_id: &str,
) -> Result<Option<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT user_id FROM page_draft_editors WHERE page_id = ?
         ORDER BY edited_at DESC, user_id LIMIT 1",
    )
    .bind(page_id)
    .fetch_optional(conn)
    .await?)
}

/// The draft was approved or published: the next edit starts a new round.
pub async fn settle(conn: &mut SqliteConnection, page_id: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM page_draft_editors WHERE page_id = ?")
        .bind(page_id)
        .execute(conn)
        .await?;
    Ok(())
}

/// One step of a page's review. `page_approvals` keeps only the current state.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Step {
    pub action: String,
    pub actor_name: Option<String>,
    pub note: String,
    pub revision: String,
    pub at: i64,
}

pub async fn log_step(
    conn: &mut SqliteConnection,
    page_id: &str,
    action: &str,
    actor: &str,
    note: &str,
    revision: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO page_review_history (page_id, action, actor_id, note, revision, at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(page_id)
    .bind(action)
    .bind(actor)
    .bind(note)
    .bind(revision)
    .bind(now_ms())
    .execute(conn)
    .await?;
    Ok(())
}

/// Newest first.
pub async fn history(
    conn: &mut SqliteConnection,
    page_id: &str,
    limit: i64,
) -> Result<Vec<Step>, DbError> {
    Ok(sqlx::query_as(
        "SELECT h.action, coalesce(u.display_name, u.name) AS actor_name, h.note, h.revision, h.at
         FROM page_review_history h LEFT JOIN users u ON u.id = h.actor_id
         WHERE h.page_id = ? ORDER BY h.id DESC LIMIT ?",
    )
    .bind(page_id)
    .bind(limit)
    .fetch_all(conn)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{self, NewChange};
    use crate::revisions::Base;
    use crate::{published, schedules, test_pool, versions};
    use gesso_core::changes::{ChangeSource, ChangeStatus, Op};
    use sqlx::SqlitePool;

    const S: &str = "01HSTVD10AAAAAAAAAAAAAAAAA";
    const ANN: &str = "01HSTVD10ANNAAAAAAAAAAAAAA";
    const BEN: &str = "01HSTVD10BENAAAAAAAAAAAAAA";

    async fn seed() -> (SqlitePool, Page) {
        let pool = test_pool().await;
        sqlx::raw_sql(
            "INSERT INTO sites (id, name, domain, created_at) VALUES ('01HSTVD10AAAAAAAAAAAAAAAAA', 'S', '', 0);
             INSERT INTO users (id, name, role, created_at)
                VALUES ('01HSTVD10ANNAAAAAAAAAAAAAA', 'ann', 'editor', 0),
                       ('01HSTVD10BENAAAAAAAAAAAAAA', 'ben', 'editor', 0);",
        )
        .execute(&pool)
        .await
        .unwrap();
        let page = pages::create(
            &pool,
            Page {
                id: gesso_core::content::new_id(),
                site_id: S.into(),
                slug: "about".into(),
                title: "About".into(),
                tree: pages::sample_tree(),
                seo: serde_json::Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        (pool, page)
    }

    async fn approve(pool: &SqlitePool, page: &str) {
        let page = pages::get(pool, page).await.unwrap().unwrap();
        sqlx::query(
            "INSERT INTO page_approvals (page_id, status, revision, submitted_by, note)
             VALUES (?, 'approved', ?, '01HSTVD10ANNAAAAAAAAAAAAAA', '')
             ON CONFLICT(page_id) DO UPDATE SET status = 'approved', revision = excluded.revision",
        )
        .bind(&page.id)
        .bind(revision(&page))
        .execute(pool)
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn the_site_policy_binds_pages_nobody_sent_for_review() {
        let (pool, page) = seed().await;
        published::publish_page(&pool, &page.id).await.unwrap();
        let mut conn = pool.acquire().await.unwrap();
        assert!(!guards_live_page(&mut conn, &page.id).await.unwrap());
        set_required(&mut conn, S, true, ANN).await.unwrap();
        assert!(guards_live_page(&mut conn, &page.id).await.unwrap());
        drop(conn);
        assert!(matches!(
            published::publish_page(&pool, &page.id).await,
            Err(DbError::ApprovalRequired)
        ));
        approve(&pool, &page.id).await;
        published::publish_page(&pool, &page.id).await.unwrap();
    }

    #[tokio::test]
    async fn an_approval_covers_only_the_draft_it_was_given_for() {
        let (pool, page) = seed().await;
        approve(&pool, &page.id).await;
        // A writer that got around the trigger still cannot publish.
        sqlx::raw_sql("DROP TRIGGER page_approvals_invalidate")
            .execute(&pool)
            .await
            .unwrap();
        let mut changed = page.clone();
        changed.title = "Changed".into();
        pages::update(&pool, &changed).await.unwrap();
        assert!(matches!(
            published::publish_page(&pool, &page.id).await,
            Err(DbError::ApprovalRequired)
        ));
        let mut tx = crate::begin_immediate(&pool).await.unwrap();
        assert!(matches!(
            schedules::set_in(&mut tx, &page.id, ANN, "2099-01-01T00:00:00.000Z", 1).await,
            Err(DbError::ApprovalRequired)
        ));
    }

    #[tokio::test]
    async fn everyone_who_touched_the_draft_is_remembered_until_it_is_published() {
        let (pool, page) = seed().await;
        let change = |by: &'static str, keep| NewChange {
            site_id: S,
            page_id: &page.id,
            source: ChangeSource::User,
            patch: vec![Op::Set {
                id: page.tree.children[0].id.clone(),
                prop: "text".into(),
                value: json!(by),
            }],
            created_by: Some(by),
            ip: None,
            keep,
        };
        let editors = || async {
            sqlx::query_scalar::<_, String>(
                "SELECT user_id FROM page_draft_editors ORDER BY user_id",
            )
            .fetch_all(&pool)
            .await
            .unwrap()
        };
        // A proposal alone changes nothing. Its author counts once it is kept.
        let proposed = changes::record(&pool, change(ANN, false)).await.unwrap();
        assert!(editors().await.is_empty());
        changes::transition(
            &pool,
            S,
            &page.id,
            &proposed.id,
            ChangeStatus::Kept,
            Some(BEN),
            None,
        )
        .await
        .unwrap();
        assert_eq!(editors().await, [ANN, BEN]);
        published::publish_page(&pool, &page.id).await.unwrap();
        assert!(editors().await.is_empty());

        let version = versions::save_named(
            &pool,
            versions::NewNamed {
                site_id: S,
                page_id: &page.id,
                name: "v",
                author_id: Some(ANN),
                ip: None,
            },
        )
        .await
        .unwrap();
        changes::record(&pool, change(BEN, true)).await.unwrap();
        published::publish_page(&pool, &page.id).await.unwrap();
        versions::restore_page(
            &pool,
            S,
            &page.id,
            &version.id,
            Base::default(),
            Some(ANN),
            None,
        )
        .await
        .unwrap();
        assert_eq!(editors().await, [ANN]);
    }
}
