//! Who has to agree before a change reaches visitors.
//!
//! A page or item is bound by approval when its site requires it, or once
//! somebody sends it for review, until what was approved is published. An
//! approval names the exact draft it covers: [`check`] compares the stored
//! digest with the draft being published, so an approval cannot be carried over
//! to other content.

use crate::own_roles::{self, Rights};
use crate::targets::{self, Doc};
use crate::{now_ms, DbError};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use gesso_core::content::{Item, Page, Target};
use gesso_core::roles::Permission;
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

/// Ids of pages and items whose draft is what visitors see.
macro_rules! unchanged {
    () => {
        "(SELECT id FROM pages WHERE published_at IS NOT NULL
            AND (slug, title, tree_json, seo_json) IS
                (published_slug, published_title, published_tree_json, published_seo_json)
          UNION ALL
          SELECT id FROM items WHERE published_at IS NOT NULL
            AND (slug, data_json, seo_json) IS
                (published_slug, published_data_json, published_seo_json))"
    };
}

/// Whether somebody is asked to look at this draft, or agreed to it and it is
/// not live yet. Any write to the draft would undo that.
pub async fn is_open(conn: &mut SqliteConnection, target: &Target) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT EXISTS (SELECT 1 FROM approvals WHERE target_id = ?1 AND (status = 'in_review'
             OR (status = 'approved' AND target_id NOT IN ",
        unchanged!(),
        ")))"
    ))
    .bind(&target.id)
    .fetch_one(conn)
    .await?)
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
    .execute(&mut *conn)
    .await?;
    if !required {
        // Reviews that only the setting asked for, and that are over. What was
        // approved and is not live yet keeps its approval, in case the setting
        // comes back.
        sqlx::query(concat!(
            "DELETE FROM approvals WHERE target_id IN
               (SELECT id FROM pages WHERE site_id = ?1 AND published_at IS NOT NULL
                UNION ALL
                SELECT i.id FROM items i JOIN collections c ON c.id = i.collection_id
                WHERE c.site_id = ?1 AND i.published_at IS NOT NULL)
             AND (status = 'draft' OR (status = 'approved' AND target_id IN ",
            unchanged!(),
            "))"
        ))
        .bind(site_id)
        .execute(conn)
        .await?;
    }
    Ok(())
}

/// Whether taking this off the site needs approval too: it is live, and
/// approval binds it.
pub async fn guards_live(conn: &mut SqliteConnection, target: &Target) -> Result<bool, DbError> {
    let info = targets::info_in(conn, target)
        .await?
        .filter(|i| !i.deleted)
        .ok_or(DbError::NotFound)?;
    Ok(info.published && binds(conn, target, &info.site_id).await?)
}

/// Whether somebody has to agree before this page or item changes on the site.
pub async fn binds(
    conn: &mut SqliteConnection,
    target: &Target,
    site_id: &str,
) -> Result<bool, DbError> {
    let sent = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM approvals WHERE target_id = ?)")
        .bind(&target.id)
        .fetch_one(&mut *conn)
        .await?;
    Ok(sent || required(conn, site_id).await?)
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
    // A plan that holds an older text than the draft keeps that.
    let scheduled: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM schedules WHERE target_id = ?1 AND status = 'pending'
             AND revision = (SELECT revision FROM pages WHERE id = ?1 UNION ALL
                             SELECT revision FROM items WHERE id = ?1))",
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
        crate::schedules::respell_in(conn, target, &doc).await?;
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

/// The draft went live. When that was with the approval it needed, a review that
/// one person asked for is over: the next draft needs none, unless the site
/// requires it.
pub(crate) async fn published(
    conn: &mut SqliteConnection,
    target: &Target,
    site_id: &str,
    approved: bool,
) -> Result<(), DbError> {
    if approved && !required(conn, site_id).await? {
        sqlx::query("DELETE FROM approvals WHERE target_id = ?")
            .bind(&target.id)
            .execute(&mut *conn)
            .await?;
    }
    crate::pending::settle_in(conn, target).await?;
    forget_look_in(conn, target).await?;
    settle(conn, target).await
}

/// Somebody who was asked for a review, or could be.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, sqlx::FromRow)]
pub struct Reviewer {
    pub id: String,
    pub name: String,
}

/// Everybody who may approve on all of the site, by name.
pub async fn reviewers_in(conn: &mut SqliteConnection) -> Result<Vec<Reviewer>, DbError> {
    let approve = Some(Permission::Approve);
    let all = own_roles::holding_in(conn, approve, own_roles::About::Site).await?;
    Ok(sqlx::query_as(
        "SELECT id, coalesce(display_name, name) AS name FROM users
         WHERE id IN (SELECT value FROM json_each(?)) ORDER BY 2, id LIMIT 200",
    )
    .bind(serde_json::to_string(&all)?)
    .fetch_all(conn)
    .await?)
}

/// Everybody who wrote in the draft since it was approved or published last.
pub async fn editors_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Vec<String>, DbError> {
    let sql = "SELECT user_id FROM draft_editors WHERE target_id = ?";
    Ok(sqlx::query_scalar(sql)
        .bind(&target.id)
        .fetch_all(conn)
        .await?)
}

/// Whom somebody asked, by name. `about` is a page, an item or a release.
pub async fn asked_in(conn: &mut SqliteConnection, about: &str) -> Result<Vec<Reviewer>, DbError> {
    Ok(sqlx::query_as(
        "SELECT u.id, coalesce(u.display_name, u.name) AS name
         FROM asked_reviewers a JOIN users u ON u.id = a.user_id WHERE a.about = ?
         ORDER BY name, u.id",
    )
    .bind(about)
    .fetch_all(conn)
    .await?)
}

/// Ask these people, and nobody else any more.
pub async fn ask_in(
    conn: &mut SqliteConnection,
    about: &str,
    people: &[String],
) -> Result<(), DbError> {
    sqlx::query("DELETE FROM asked_reviewers WHERE about = ?")
        .bind(about)
        .execute(&mut *conn)
        .await?;
    sqlx::query(
        "INSERT OR IGNORE INTO asked_reviewers (about, user_id)
         SELECT ?, id FROM users WHERE id IN (SELECT value FROM json_each(?))",
    )
    .bind(about)
    .bind(serde_json::to_string(people)?)
    .execute(conn)
    .await?;
    Ok(())
}

/// Nobody waits for somebody who may do no more than this from now on and
/// cannot approve it with that. When nobody else was asked, everybody is.
pub(crate) async fn excuse_in(
    conn: &mut SqliteConnection,
    user: &str,
    rights: Option<&Rights>,
) -> Result<(), DbError> {
    let sql = "SELECT about, EXISTS (SELECT 1 FROM releases WHERE id = about)
         FROM asked_reviewers WHERE user_id = ?";
    let asked: Vec<(String, bool)> = sqlx::query_as(sql).bind(user).fetch_all(&mut *conn).await?;
    let rights = rights.filter(|rights| rights.can(Permission::Approve));
    let still = match rights {
        Some(rights) => {
            let reach = rights.reach();
            // A release is about all of the site.
            let some = asked.iter().filter(|(_, all)| !*all || !reach.is_limited());
            let some: Vec<String> = some.map(|(about, _)| about.clone()).collect();
            own_roles::within_in(conn, &reach, &some).await?
        }
        None => Default::default(),
    };
    for (about, _) in asked.iter().filter(|(about, _)| !still.contains(about)) {
        sqlx::query("DELETE FROM asked_reviewers WHERE about = ? AND user_id = ?")
            .bind(about)
            .bind(user)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// Remember what the draft says now, which somebody has just approved.
pub async fn remember_in(
    conn: &mut SqliteConnection,
    target: &Target,
    by: &str,
) -> Result<(), DbError> {
    let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
    sqlx::query(
        "INSERT INTO approved_drafts (target_id, snapshot_json, by, at) VALUES (?, ?, ?, ?)
         ON CONFLICT(target_id) DO UPDATE SET snapshot_json = excluded.snapshot_json,
             by = excluded.by, at = excluded.at",
    )
    .bind(&target.id)
    .bind(doc.snapshot().to_string())
    .bind(by)
    .bind(now_ms())
    .execute(&mut *conn)
    .await?;
    forget_look_in(conn, target).await
}

/// Remember what the draft says now, for which somebody has just asked for
/// changes, so that the next round can show what is new.
pub async fn look_in(
    conn: &mut SqliteConnection,
    target: &Target,
    by: &str,
    note: &str,
) -> Result<(), DbError> {
    let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
    sqlx::query(
        "INSERT INTO looked_drafts (target_id, snapshot_json, by, note, at) VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(target_id) DO UPDATE SET snapshot_json = excluded.snapshot_json,
             by = excluded.by, note = excluded.note, at = excluded.at",
    )
    .bind(&target.id)
    .bind(doc.snapshot().to_string())
    .bind(by)
    .bind(note)
    .bind(now_ms())
    .execute(conn)
    .await?;
    Ok(())
}

async fn forget_look_in(conn: &mut SqliteConnection, target: &Target) -> Result<(), DbError> {
    sqlx::query("DELETE FROM looked_drafts WHERE target_id = ?")
        .bind(&target.id)
        .execute(conn)
        .await?;
    Ok(())
}

/// What the draft said when somebody decided about it, by whom and when.
#[derive(Debug, Clone, PartialEq)]
pub struct Decided {
    pub doc: Doc,
    /// The id of the person, and their name.
    pub by: Option<(String, String)>,
    /// What they asked for. Empty for an approval.
    pub note: String,
    pub at: i64,
}

/// What was approved last.
pub async fn approved_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<Decided>, DbError> {
    let sql = "SELECT d.snapshot_json, u.id, coalesce(u.display_name, u.name), '', d.at
         FROM approved_drafts d LEFT JOIN users u ON u.id = d.by WHERE d.target_id = ?";
    decided_in(conn, target, sql).await
}

/// What a reviewer saw who asked for changes, unless it was approved or went
/// online since.
pub async fn looked_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<Decided>, DbError> {
    let sql = "SELECT d.snapshot_json, u.id, coalesce(u.display_name, u.name), d.note, d.at
         FROM looked_drafts d LEFT JOIN users u ON u.id = d.by WHERE d.target_id = ?";
    decided_in(conn, target, sql).await
}

async fn decided_in(
    conn: &mut SqliteConnection,
    target: &Target,
    sql: &'static str,
) -> Result<Option<Decided>, DbError> {
    type Row = (String, Option<String>, Option<String>, String, i64);
    let row: Option<Row> = sqlx::query_as(sql)
        .bind(&target.id)
        .fetch_optional(&mut *conn)
        .await?;
    let Some((snapshot, id, name, note, at)) = row else {
        return Ok(None);
    };
    let by = id.zip(name);
    let Some(mut doc) = Doc::get_in(conn, target).await? else {
        return Ok(None);
    };
    match doc.load_in(conn, serde_json::from_str(&snapshot)?).await {
        Ok(()) => Ok(Some(Decided { doc, by, note, at })),
        Err(err @ (DbError::Sqlx(_) | DbError::Busy)) => Err(err),
        // It was written under other rules, so there is nothing to compare.
        Err(_) => Ok(None),
    }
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
    use crate::revisions::{Author, Base};
    use crate::sessions::Asked;
    use crate::Right;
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

    async fn edit(pool: &SqlitePool, id: &str, title: &str, by: &str) {
        let mut page = pages::get(pool, id).await.unwrap().unwrap();
        page.title = title.into();
        let mut tx = crate::begin_immediate(pool).await.unwrap();
        pages::update_by(&mut tx, &page, &Author::user(by), Right::Design)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }

    async fn schedule(pool: &SqlitePool, id: &str) {
        let mut tx = crate::begin_immediate(pool).await.unwrap();
        let (target, at) = (Target::page(id), "2099-01-01T00:00:00.000Z");
        schedules::set_in(&mut tx, &target, ANN, at, 1)
            .await
            .unwrap();
        tx.commit().await.unwrap();
    }

    async fn plan(pool: &SqlitePool, id: &str) -> String {
        let plan = schedules::status(pool, &Target::page(id)).await;
        plan.unwrap().unwrap().1
    }

    async fn live(pool: &SqlitePool, id: &str) -> String {
        sqlx::query_scalar("SELECT coalesce(published_title, '') FROM pages WHERE id = ?")
            .bind(id)
            .fetch_one(pool)
            .await
            .unwrap()
    }

    /// What was planned goes online, without anything that was written later.
    #[tokio::test]
    async fn a_schedule_holds_the_text_that_was_planned() {
        let (pool, page) = seed().await;
        let id = page.id.as_str();
        schedule(&pool, id).await;
        edit(&pool, id, "A typo less", ANN).await;
        edit(&pool, id, "Two less", ANN).await;
        edit(&pool, id, "Something else", BEN).await;
        edit(&pool, id, "Something else.", ANN).await;
        // Nor what nobody signed.
        sqlx::query("UPDATE pages SET title = 'By hand' WHERE id = ?")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(plan(&pool, id).await, "pending");
        schedules::run_due(&pool, 2, || ()).await.unwrap();
        assert_eq!(plan(&pool, id).await, "published");
        assert_eq!(live(&pool, id).await, "About");
        let page = pages::get(&pool, id).await.unwrap().unwrap();
        assert_eq!(page.title, "By hand", "the draft stays");
        let mut conn = pool.acquire().await.unwrap();
        let target = Target::page(id);
        let waits = crate::pending::authors_in(&mut conn, &target)
            .await
            .unwrap();
        drop(conn);
        assert!(waits.iter().any(|who| who.user_id == BEN), "{waits:?}");

        edit(&pool, id, "The newest draft", ANN).await;
        schedule(&pool, id).await;
        schedules::run_due(&pool, 2, || ()).await.unwrap();
        assert_eq!(live(&pool, id).await, "The newest draft");
    }

    #[tokio::test]
    async fn an_edit_does_not_bring_back_a_schedule_that_is_over() {
        let (pool, page) = seed().await;
        let id = page.id.as_str();
        schedule(&pool, id).await;
        // Sent for review, and its time comes before anybody has looked.
        let mut conn = pool.acquire().await.unwrap();
        sqlx::query(
            "INSERT INTO approvals (target_kind, target_id, status, revision, note)
             VALUES ('page', ?, 'in_review', 'r', '')",
        )
        .bind(id)
        .execute(&mut *conn)
        .await
        .unwrap();
        drop(conn);
        schedules::run_due(&pool, 2, || ()).await.unwrap();
        assert_eq!(plan(&pool, id).await, "stale");
        // The review is withdrawn. An edit is only an edit then: its time has
        // passed, and the page would go live at once.
        sqlx::query("DELETE FROM approvals")
            .execute(&pool)
            .await
            .unwrap();
        edit(&pool, id, "A typo less", ANN).await;
        assert_eq!(plan(&pool, id).await, "stale");
    }

    #[tokio::test]
    async fn a_schedule_past_an_approval_does_not_carry_later_edits_past_it() {
        let (pool, page) = seed().await;
        let (id, target) = (page.id.as_str(), Target::page(&page.id));
        let mut conn = pool.acquire().await.unwrap();
        set_required(&mut conn, S, true, ANN).await.unwrap();
        let at = "2099-01-01T00:00:00.000Z";
        schedules::set_bypassed_in(&mut conn, &target, ANN, at, 1)
            .await
            .unwrap();
        set_required(&mut conn, S, false, ANN).await.unwrap();
        sqlx::query("UPDATE users SET role = 'owner' WHERE id = ?")
            .bind(ANN)
            .execute(&mut *conn)
            .await
            .unwrap();
        drop(conn);
        edit(&pool, id, "Nobody looked at this", ANN).await;
        assert_eq!(plan(&pool, id).await, "pending");
        let mut conn = pool.acquire().await.unwrap();
        set_required(&mut conn, S, true, ANN).await.unwrap();
        drop(conn);
        schedules::run_due(&pool, 2, || ()).await.unwrap();
        assert_eq!(plan(&pool, id).await, "published");
        assert_eq!(live(&pool, id).await, "About");
    }

    #[tokio::test]
    async fn an_approval_outlives_the_setting_until_it_is_used() {
        let (pool, page) = seed().await;
        let id = page.id.as_str();
        published::publish_page(&pool, id).await.unwrap();
        let set = async |on| {
            let mut conn = pool.acquire().await.unwrap();
            set_required(&mut conn, S, on, ANN).await.unwrap();
        };
        set(true).await;
        edit(&pool, id, "Approved, not live yet", ANN).await;
        approve(&pool, id).await;
        set(false).await;
        set(true).await;
        published::publish_page(&pool, id)
            .await
            .expect("it was approved");
        // Live now, so that round is over.
        set(false).await;
        let mut conn = pool.acquire().await.unwrap();
        assert!(!guards_live(&mut conn, &Target::page(id)).await.unwrap());
    }

    #[tokio::test]
    async fn a_schedule_leaves_out_edits_that_need_approval() {
        let (pool, page) = seed().await;
        let id = page.id.as_str();
        // One review of this page.
        approve(&pool, id).await;
        schedule(&pool, id).await;
        edit(&pool, id, "Changed after the review", ANN).await;
        schedules::run_due(&pool, 2, || ()).await.unwrap();
        assert_eq!(live(&pool, id).await, "About", "what was approved");
        // Or the setting of the site.
        let mut conn = pool.acquire().await.unwrap();
        set_required(&mut conn, S, true, ANN).await.unwrap();
        drop(conn);
        approve(&pool, id).await;
        schedule(&pool, id).await;
        edit(&pool, id, "Changed again", ANN).await;
        schedules::run_due(&pool, 2, || ()).await.unwrap();
        assert_eq!(live(&pool, id).await, "Changed after the review");
    }

    /// Nobody had to agree when it was planned, and then somebody has to.
    #[tokio::test]
    async fn an_older_plan_needs_an_approval_too() {
        let (pool, page) = seed().await;
        let id = page.id.as_str();
        schedule(&pool, id).await;
        edit(&pool, id, "Something else", BEN).await;
        let mut conn = pool.acquire().await.unwrap();
        set_required(&mut conn, S, true, ANN).await.unwrap();
        drop(conn);
        approve(&pool, id).await;
        schedules::run_due(&pool, 2, || ()).await.unwrap();
        assert_eq!(
            plan(&pool, id).await,
            "stale",
            "that was about another text"
        );
        assert_eq!(live(&pool, id).await, "");
    }

    #[tokio::test]
    async fn a_review_somebody_asked_for_is_over_when_its_version_is_live() {
        let (pool, page) = seed().await;
        let id = page.id.as_str();
        approve(&pool, id).await;
        // Skipping the review does not end it.
        let mut conn = pool.acquire().await.unwrap();
        let target = Target::page(id);
        published::publish_in(&mut conn, &target, published::Approval::Bypassed, None)
            .await
            .unwrap();
        assert!(guards_live(&mut conn, &target).await.unwrap());
        drop(conn);
        published::publish_page(&pool, id).await.unwrap();
        edit(&pool, id, "A typo less", ANN).await;
        published::publish_page(&pool, id).await.unwrap();

        // The setting of the site asks every time.
        let mut conn = pool.acquire().await.unwrap();
        set_required(&mut conn, S, true, ANN).await.unwrap();
        drop(conn);
        approve(&pool, id).await;
        published::publish_page(&pool, id).await.unwrap();
        published::publish_page(&pool, id)
            .await
            .expect("the same version again");
        edit(&pool, id, "Changed", ANN).await;
        assert!(matches!(
            published::publish_page(&pool, id).await,
            Err(DbError::ApprovalRequired)
        ));
        // Without it, what was only reviewed because of it is free again.
        let mut conn = pool.acquire().await.unwrap();
        set_required(&mut conn, S, false, ANN).await.unwrap();
        drop(conn);
        published::publish_page(&pool, id).await.unwrap();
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
            built: &[],
            right: Right::Design,
        };
        let editors = || async {
            sqlx::query_scalar::<_, String>("SELECT user_id FROM draft_editors ORDER BY user_id")
                .fetch_all(&pool)
                .await
                .unwrap()
        };
        // A proposal alone changes nothing. Its author counts once it is kept.
        let proposed = changes::record(&pool, Asked::Here, change(ANN, false))
            .await
            .unwrap();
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
            Asked::Here,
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
        changes::record(&pool, Asked::Here, change(BEN, true))
            .await
            .unwrap();
        published::publish_page(&pool, &page.id).await.unwrap();
        versions::restore(
            &pool,
            Asked::Here,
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
