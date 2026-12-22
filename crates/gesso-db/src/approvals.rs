//! Who has to agree before a change reaches visitors.
//!
//! A page or item is bound by approval when its site requires it, or once
//! somebody sends it for review. An approval names the exact draft it covers:
//! [`check`] compares the stored digest with the draft being published, so an
//! approval cannot be carried over to other content.

use crate::targets::{self, Doc};
use crate::{now_ms, DbError};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use gesso_core::content::{Item, Page, Target};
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

/// [`revision`] of an item.
pub fn item_revision(item: &Item) -> String {
    digest(&json!([
        item.collection_id,
        item.slug,
        item.seo,
        item.data,
        item.updated_at
    ]))
}

pub fn doc_revision(doc: &Doc) -> String {
    match doc {
        Doc::Page(page) => revision(page),
        Doc::Item { item, .. } => item_revision(item),
    }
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

/// Whether taking this off the site needs approval too: it is live, and
/// approval binds it.
pub async fn guards_live(conn: &mut SqliteConnection, target: &Target) -> Result<bool, DbError> {
    let info = targets::info_in(conn, target)
        .await?
        .filter(|i| !i.deleted)
        .ok_or(DbError::NotFound)?;
    Ok(info.published && (enrolled(conn, target).await? || required(conn, &info.site_id).await?))
}

/// Whether this page or item was ever sent for review.
async fn enrolled(conn: &mut SqliteConnection, target: &Target) -> Result<bool, DbError> {
    Ok(
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM approvals WHERE target_id = ?)")
            .bind(&target.id)
            .fetch_one(conn)
            .await?,
    )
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
            WHERE i.published_at IS NOT NULL AND i.deleted_at IS NULL
              AND (instr(i.published_data_json, ?1) > 0 OR instr(i.published_seo_json, ?1) > 0)
         UNION SELECT site_id FROM site_appearance WHERE instr(document, ?1) > 0",
    )
    .bind(media_id)
    .fetch_all(conn)
    .await?)
}

/// [`DbError::ApprovalRequired`] unless this draft may be published as it is.
/// Call it under the write lock that also publishes or schedules.
pub async fn check(conn: &mut SqliteConnection, target: &Target) -> Result<(), DbError> {
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT status, revision FROM approvals WHERE target_id = ?")
            .bind(&target.id)
            .fetch_optional(&mut *conn)
            .await?;
    let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
    let allowed = match row {
        Some((status, approved)) => status == "approved" && approved == doc_revision(&doc),
        None => !required(conn, doc.site_id()).await?,
    };
    if allowed {
        Ok(())
    } else {
        Err(DbError::ApprovalRequired)
    }
}

/// Review and schedule of a draft, before a write that changes how it is
/// stored but not what it says.
pub(crate) struct Held {
    status: String,
    scheduled: bool,
}

/// `None` when nothing is attached to the draft as it is now.
pub(crate) async fn hold_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<Held>, DbError> {
    let scheduled: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM schedules WHERE target_id = ? AND status = 'pending')",
    )
    .bind(&target.id)
    .fetch_one(&mut *conn)
    .await?;
    let row: Option<(String, String)> =
        sqlx::query_as("SELECT status, revision FROM approvals WHERE target_id = ?")
            .bind(&target.id)
            .fetch_optional(&mut *conn)
            .await?;
    let status = match (row, Doc::get_in(conn, target).await?) {
        (Some((status, seen)), Some(doc)) if seen == doc_revision(&doc) => status,
        _ => String::new(),
    };
    Ok((scheduled || !status.is_empty()).then_some(Held { status, scheduled }))
}

/// Attach what [`hold_in`] found to the draft as it is stored now.
pub(crate) async fn keep_in(
    conn: &mut SqliteConnection,
    target: &Target,
    held: Option<Held>,
) -> Result<(), DbError> {
    let (Some(held), Some(doc)) = (held, Doc::get_in(conn, target).await?) else {
        return Ok(());
    };
    if !held.status.is_empty() {
        sqlx::query("UPDATE approvals SET status = ?, revision = ? WHERE target_id = ?")
            .bind(held.status)
            .bind(doc_revision(&doc))
            .bind(&target.id)
            .execute(&mut *conn)
            .await?;
    }
    if held.scheduled {
        sqlx::query("UPDATE schedules SET status = 'pending' WHERE target_id = ?")
            .bind(&target.id)
            .execute(conn)
            .await?;
    }
    Ok(())
}

/// Remember that `user` changed this draft: whoever is on the list cannot
/// approve it. Writes that name their author do this on their own. Call it for
/// a page that was just created.
pub async fn note_editor(
    conn: &mut SqliteConnection,
    target: &Target,
    user: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO draft_editors (target_kind, target_id, user_id, edited_at)
         SELECT ?, ?, id, ? FROM users WHERE id = ?
         ON CONFLICT(target_id, user_id) DO UPDATE SET edited_at = excluded.edited_at",
    )
    .bind(target.kind.as_str())
    .bind(&target.id)
    .bind(now_ms())
    .bind(user)
    .execute(conn)
    .await?;
    Ok(())
}

/// Whether `user` changed the draft since it was last approved or published.
pub async fn edited_by(
    conn: &mut SqliteConnection,
    target: &Target,
    user: &str,
) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM draft_editors WHERE target_id = ? AND user_id = ?)",
    )
    .bind(&target.id)
    .bind(user)
    .fetch_one(conn)
    .await?)
}

/// The person who changed the draft most recently.
pub async fn last_editor(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT user_id FROM draft_editors WHERE target_id = ?
         ORDER BY edited_at DESC, user_id LIMIT 1",
    )
    .bind(&target.id)
    .fetch_optional(conn)
    .await?)
}

/// The draft was approved or published: the next edit starts a new round.
pub async fn settle(conn: &mut SqliteConnection, target: &Target) -> Result<(), DbError> {
    sqlx::query("DELETE FROM draft_editors WHERE target_id = ?")
        .bind(&target.id)
        .execute(conn)
        .await?;
    Ok(())
}

/// One step of a review. `approvals` keeps only the current state.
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
    target: &Target,
    action: &str,
    actor: &str,
    note: &str,
    revision: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO review_history (target_kind, target_id, action, actor_id, note, revision, at)
         VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(target.kind.as_str())
    .bind(&target.id)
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
    target: &Target,
    limit: i64,
) -> Result<Vec<Step>, DbError> {
    Ok(sqlx::query_as(
        "SELECT h.action, coalesce(u.display_name, u.name) AS actor_name, h.note, h.revision, h.at
         FROM review_history h LEFT JOIN users u ON u.id = h.actor_id
         WHERE h.target_id = ? ORDER BY h.id DESC LIMIT ?",
    )
    .bind(&target.id)
    .bind(limit)
    .fetch_all(conn)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{self, NewChange};
    use crate::pages;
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
            "INSERT INTO approvals (target_kind, target_id, status, revision, submitted_by, note)
             VALUES ('page', ?, 'approved', ?, '01HSTVD10ANNAAAAAAAAAAAAAA', '')
             ON CONFLICT(target_id) DO UPDATE SET status = 'approved', revision = excluded.revision",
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
        assert!(!guards_live(&mut conn, &Target::page(&page.id))
            .await
            .unwrap());
        set_required(&mut conn, S, true, ANN).await.unwrap();
        assert!(guards_live(&mut conn, &Target::page(&page.id))
            .await
            .unwrap());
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
        sqlx::raw_sql("DROP TRIGGER pages_unapprove")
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
            schedules::set_in(
                &mut tx,
                &Target::page(&page.id),
                ANN,
                "2099-01-01T00:00:00.000Z",
                1
            )
            .await,
            Err(DbError::ApprovalRequired)
        ));
    }

    #[tokio::test]
    async fn everyone_who_touched_the_draft_is_remembered_until_it_is_published() {
        let (pool, page) = seed().await;
        let target = Target::page(&page.id);
        let change = |by: &'static str, keep| NewChange {
            site_id: S,
            target: &target,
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
            sqlx::query_scalar::<_, String>("SELECT user_id FROM draft_editors ORDER BY user_id")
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
            &Target::page(&page.id),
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
                target: &Target::page(&page.id),
                name: "v",
                author_id: Some(ANN),
                ip: None,
            },
        )
        .await
        .unwrap();
        changes::record(&pool, change(BEN, true)).await.unwrap();
        published::publish_page(&pool, &page.id).await.unwrap();
        versions::restore(
            &pool,
            S,
            &Target::page(&page.id),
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
