//! Page change log: patches with inverses, `source` and `status`.

use crate::pages;
use crate::{audit, begin_immediate, clamp_limit, now_ms, DbError};
use gesso_core::changes::{
    apply_inverse_to_editor_page, apply_to_editor_page, ChangeError, ChangeSource, ChangeStatus,
    Op, Patch, MAX_OPS,
};
use gesso_core::content::{new_id, Node, Page, ValidationError};
use serde_json::{Map, Value};
use sqlx::{SqliteConnection, SqlitePool};
use std::str::FromStr;

/// Hard cap on one keyset page of history.
pub const LIST_MAX: i64 = 200;
/// Open `proposed` rows kept per page.
pub const MAX_PROPOSED_PER_PAGE: i64 = 200;
/// Total change rows (any status) kept per page.
pub const MAX_CHANGES_PER_PAGE: i64 = 400;

#[derive(Debug)]
pub struct Change {
    pub id: String,
    pub page_id: String,
    pub site_id: String,
    pub source: ChangeSource,
    pub status: ChangeStatus,
    pub patch: Patch,
    pub inverse: Patch,
    pub created_by: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub kept_seq: Option<i64>,
}

#[derive(Debug)]
pub struct ChangeSummary {
    pub id: String,
    pub page_id: String,
    pub site_id: String,
    pub source: ChangeSource,
    pub status: ChangeStatus,
    pub created_by: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

struct ChangeRow {
    id: String,
    page_id: String,
    site_id: String,
    source: String,
    status: String,
    patch_json: String,
    inverse_json: String,
    created_by: Option<String>,
    created_at: i64,
    updated_at: i64,
    kept_seq: Option<i64>,
}

struct ChangeSummaryRow {
    id: String,
    page_id: String,
    site_id: String,
    source: String,
    status: String,
    created_by: Option<String>,
    created_at: i64,
    updated_at: i64,
}

fn map_source(s: &str) -> Result<ChangeSource, DbError> {
    ChangeSource::from_str(s)
        .map_err(|_| DbError::Validation(ValidationError::InvalidChangeSource(s.into())))
}

fn map_status(s: &str) -> Result<ChangeStatus, DbError> {
    ChangeStatus::from_str(s)
        .map_err(|_| DbError::Validation(ValidationError::InvalidChangeStatus(s.into())))
}

fn to_change(row: ChangeRow) -> Result<Change, DbError> {
    Ok(Change {
        id: row.id,
        page_id: row.page_id,
        site_id: row.site_id,
        source: map_source(&row.source)?,
        status: map_status(&row.status)?,
        patch: serde_json::from_str(&row.patch_json)?,
        inverse: serde_json::from_str(&row.inverse_json)?,
        created_by: row.created_by,
        created_at: row.created_at,
        updated_at: row.updated_at,
        kept_seq: row.kept_seq,
    })
}

fn to_summary(row: ChangeSummaryRow) -> Result<ChangeSummary, DbError> {
    Ok(ChangeSummary {
        id: row.id,
        page_id: row.page_id,
        site_id: row.site_id,
        source: map_source(&row.source)?,
        status: map_status(&row.status)?,
        created_by: row.created_by,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

fn patch_err(_: ChangeError) -> DbError {
    DbError::Validation(ValidationError::TooLong("patch"))
}

/// Apply `ops` and dry-run the inverse on the result. A change whose inverse
/// fails structure checks could never be undone (and would block undo of every
/// earlier kept change), so refuse it. Size caps do not apply to the inverse.
fn apply_undoable(page: &Page, ops: &[Op]) -> Result<(Node, Map<String, Value>, Patch), DbError> {
    let (tree, seo, inverse) =
        apply_to_editor_page(&page.id, &page.tree, &page.seo, ops).map_err(patch_err)?;
    apply_inverse_to_editor_page(&page.id, &tree, &seo, &inverse).map_err(patch_err)?;
    Ok((tree, seo, inverse))
}

fn check_patch(patch: &Patch) -> Result<(), DbError> {
    if patch.is_empty() || patch.len() > MAX_OPS {
        return Err(DbError::Validation(ValidationError::TooLong("patch")));
    }
    Ok(())
}

pub struct NewChange<'a> {
    pub site_id: &'a str,
    pub page_id: &'a str,
    pub source: ChangeSource,
    pub patch: Patch,
    pub created_by: Option<&'a str>,
    pub ip: Option<&'a str>,
    pub keep: bool,
}

/// True when another `proposed` row would be rejected. Callers that pay for
/// a provider request check this first; `record` enforces the same cap.
pub async fn proposed_cap_reached(
    pool: &SqlitePool,
    site_id: &str,
    page_id: &str,
) -> Result<bool, DbError> {
    let mut conn = pool.acquire().await?;
    let n = count_status(&mut conn, site_id, page_id, "proposed").await?;
    Ok(n >= MAX_PROPOSED_PER_PAGE)
}

/// Validate `patch` against the current page tree, store it as `proposed`.
pub async fn record(pool: &SqlitePool, new: NewChange<'_>) -> Result<Change, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let keep = new.keep && new.source == ChangeSource::User;
    let site_id = new.site_id;
    let page_id = new.page_id;
    let actor = new.created_by;
    let ip = new.ip;
    let mut out = record_in(&mut tx, new).await?;
    if keep {
        out = transition_in(
            &mut tx,
            site_id,
            page_id,
            &out.id,
            ChangeStatus::Kept,
            actor,
            ip,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(out)
}

pub(crate) async fn record_in(
    conn: &mut SqliteConnection,
    new: NewChange<'_>,
) -> Result<Change, DbError> {
    check_patch(&new.patch)?;
    let page = pages::get_in_site(conn, new.site_id, new.page_id)
        .await?
        .ok_or(DbError::NotFound)?;
    cap_page(conn, new.site_id, new.page_id).await?;
    let (next_tree, next_seo, inverse) = apply_undoable(&page, &new.patch)?;
    let mut preview = page.clone();
    preview.tree = next_tree;
    preview.seo = next_seo;
    preview.validate()?;
    let ip = new.ip;
    let change = insert_change(conn, new, inverse).await?;
    audit::record(
        &mut *conn,
        "change_record",
        change.created_by.as_deref(),
        Some(&change.page_id),
        ip,
        Some(&change.id),
    )
    .await?;
    Ok(change)
}

async fn count_status(
    conn: &mut SqliteConnection,
    site_id: &str,
    page_id: &str,
    status: &str,
) -> Result<i64, DbError> {
    let row = sqlx::query!(
        r#"SELECT COUNT(*) AS "n!: i64" FROM changes WHERE page_id = ? AND site_id = ? AND status = ?"#,
        page_id,
        site_id,
        status
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(row.n)
}

async fn count_all(
    conn: &mut SqliteConnection,
    site_id: &str,
    page_id: &str,
) -> Result<i64, DbError> {
    let row = sqlx::query!(
        r#"SELECT COUNT(*) AS "n!: i64" FROM changes WHERE page_id = ? AND site_id = ?"#,
        page_id,
        site_id
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(row.n)
}

async fn prune_status(
    conn: &mut SqliteConnection,
    site_id: &str,
    page_id: &str,
    status: &str,
    n: i64,
) -> Result<u64, DbError> {
    if n <= 0 {
        return Ok(0);
    }
    let res = if status == "kept" {
        sqlx::query!(
            r#"
            DELETE FROM changes WHERE id IN (
                SELECT id FROM changes
                WHERE page_id = ? AND site_id = ? AND status = 'kept'
                ORDER BY kept_seq ASC, id ASC
                LIMIT ?
            )
            "#,
            page_id,
            site_id,
            n
        )
        .execute(&mut *conn)
        .await?
    } else {
        sqlx::query!(
            r#"
            DELETE FROM changes WHERE id IN (
                SELECT id FROM changes
                WHERE page_id = ? AND site_id = ? AND status = ?
                ORDER BY created_at ASC, id ASC
                LIMIT ?
            )
            "#,
            page_id,
            site_id,
            status,
            n
        )
        .execute(&mut *conn)
        .await?
    };
    Ok(res.rows_affected())
}

async fn cap_page(
    conn: &mut SqliteConnection,
    site_id: &str,
    page_id: &str,
) -> Result<(), DbError> {
    let proposed = count_status(conn, site_id, page_id, "proposed").await?;
    if proposed >= MAX_PROPOSED_PER_PAGE {
        return Err(DbError::Validation(ValidationError::TooLong("changes")));
    }
    let total = count_all(conn, site_id, page_id).await?;
    let overflow = total - MAX_CHANGES_PER_PAGE + 1;
    if overflow > 0 {
        let dropped = prune_status(conn, site_id, page_id, "undone", overflow).await?;
        let still = overflow - dropped as i64;
        if still > 0 {
            prune_status(conn, site_id, page_id, "kept", still).await?;
        }
    }
    let total = count_all(conn, site_id, page_id).await?;
    if total >= MAX_CHANGES_PER_PAGE {
        return Err(DbError::Validation(ValidationError::TooLong("changes")));
    }
    Ok(())
}

async fn insert_change(
    conn: &mut SqliteConnection,
    new: NewChange<'_>,
    inverse: Patch,
) -> Result<Change, DbError> {
    let now = now_ms();
    let change = Change {
        id: new_id(),
        page_id: new.page_id.to_owned(),
        site_id: new.site_id.to_owned(),
        source: new.source,
        status: ChangeStatus::Proposed,
        patch: new.patch,
        inverse,
        created_by: new.created_by.map(str::to_owned),
        created_at: now,
        updated_at: now,
        kept_seq: None,
    };
    let source = change.source.as_str();
    let status = change.status.as_str();
    let patch_json = serde_json::to_string(&change.patch)?;
    let inverse_json = serde_json::to_string(&change.inverse)?;
    let created_by = change.created_by.as_deref();
    sqlx::query!(
        r#"
        INSERT INTO changes (
            id, page_id, site_id, source, status, patch_json, inverse_json,
            created_by, created_at, updated_at
        )
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        "#,
        change.id,
        change.page_id,
        change.site_id,
        source,
        status,
        patch_json,
        inverse_json,
        created_by,
        change.created_at,
        change.updated_at
    )
    .execute(&mut *conn)
    .await?;
    Ok(change)
}

pub async fn get_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    page_id: &str,
    id: &str,
) -> Result<Option<Change>, DbError> {
    let row = sqlx::query_as!(
        ChangeRow,
        r#"
        SELECT id AS "id!", page_id AS "page_id!", site_id AS "site_id!",
               source AS "source!", status AS "status!",
               patch_json AS "patch_json!", inverse_json AS "inverse_json!",
               created_by, created_at AS "created_at!", updated_at AS "updated_at!",
               kept_seq
        FROM changes
        WHERE id = ? AND page_id = ? AND site_id = ?
        "#,
        id,
        page_id,
        site_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    row.map(to_change).transpose()
}

pub async fn get(
    pool: &SqlitePool,
    site_id: &str,
    page_id: &str,
    id: &str,
) -> Result<Option<Change>, DbError> {
    let mut conn = pool.acquire().await?;
    get_in(&mut conn, site_id, page_id, id).await
}

/// Newest first. `after` is the last seen change id on this page.
pub async fn list(
    pool: &SqlitePool,
    site_id: &str,
    page_id: &str,
    after: Option<&str>,
    limit: i64,
) -> Result<Vec<ChangeSummary>, DbError> {
    let limit = clamp_limit(limit).min(LIST_MAX);
    let rows = sqlx::query_as!(
        ChangeSummaryRow,
        r#"
        SELECT id AS "id!", page_id AS "page_id!", site_id AS "site_id!",
               source AS "source!", status AS "status!",
               created_by, created_at AS "created_at!", updated_at AS "updated_at!"
        FROM changes
        WHERE page_id = ? AND site_id = ?
          AND (
            ? IS NULL OR (created_at, id) < (
                SELECT created_at, id FROM changes
                WHERE id = ? AND page_id = ? AND site_id = ?
            )
          )
        ORDER BY created_at DESC, id DESC
        LIMIT ?
        "#,
        page_id,
        site_id,
        after,
        after,
        page_id,
        site_id,
        limit
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(to_summary).collect()
}

/// `proposed → kept` (apply patch), `proposed → undone`, `kept → undone` (apply inverse).
pub async fn transition(
    pool: &SqlitePool,
    site_id: &str,
    page_id: &str,
    id: &str,
    to: ChangeStatus,
    actor: Option<&str>,
    ip: Option<&str>,
) -> Result<Change, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let out = transition_in(&mut tx, site_id, page_id, id, to, actor, ip).await?;
    tx.commit().await?;
    Ok(out)
}

/// Mark open proposed/kept rows undone without applying inverses (version restore).
pub async fn supersede_open(
    conn: &mut SqliteConnection,
    site_id: &str,
    page_id: &str,
) -> Result<(), DbError> {
    let now = now_ms();
    sqlx::query!(
        r#"
        UPDATE changes SET status = 'undone', updated_at = ?
        WHERE page_id = ? AND site_id = ? AND status IN ('proposed', 'kept')
        "#,
        now,
        page_id,
        site_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn next_kept_seq(
    conn: &mut SqliteConnection,
    site_id: &str,
    page_id: &str,
) -> Result<i64, DbError> {
    let row = sqlx::query!(
        r#"SELECT COALESCE(MAX(kept_seq), 0) AS "n!: i64" FROM changes WHERE page_id = ? AND site_id = ?"#,
        page_id,
        site_id
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(row.n + 1)
}

async fn later_kept_exists(
    conn: &mut SqliteConnection,
    site_id: &str,
    page_id: &str,
    kept_seq: i64,
) -> Result<bool, DbError> {
    let row = sqlx::query!(
        r#"
        SELECT id AS "id!" FROM changes
        WHERE page_id = ? AND site_id = ? AND status = 'kept'
          AND kept_seq > ?
        LIMIT 1
        "#,
        page_id,
        site_id,
        kept_seq
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.is_some())
}

async fn transition_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    page_id: &str,
    id: &str,
    to: ChangeStatus,
    actor: Option<&str>,
    ip: Option<&str>,
) -> Result<Change, DbError> {
    let change = get_in(conn, site_id, page_id, id)
        .await?
        .ok_or(DbError::NotFound)?;
    if !change.status.can_transition(to) {
        return Err(DbError::Conflict);
    }
    if to == ChangeStatus::Undone && change.status == ChangeStatus::Kept {
        let seq = change.kept_seq.ok_or(DbError::Conflict)?;
        if later_kept_exists(conn, site_id, page_id, seq).await? {
            return Err(DbError::Conflict);
        }
    }
    let mut inverse = change.inverse.clone();
    if matches!(
        (change.status, to),
        (ChangeStatus::Proposed, ChangeStatus::Kept) | (ChangeStatus::Kept, ChangeStatus::Undone)
    ) {
        let mut page = pages::get_in_site(conn, site_id, page_id)
            .await?
            .ok_or(DbError::NotFound)?;
        let ops = if to == ChangeStatus::Kept {
            &change.patch
        } else {
            &inverse
        };
        let (tree, seo, next_inverse) = if to == ChangeStatus::Kept {
            apply_undoable(&page, ops)?
        } else {
            apply_inverse_to_editor_page(&page.id, &page.tree, &page.seo, ops).map_err(patch_err)?
        };
        page.tree = tree;
        page.seo = seo;
        pages::update_in(conn, &page).await?;
        if let Some(actor) = actor {
            crate::approvals::note_editor(conn, page_id, actor).await?;
        }
        if to == ChangeStatus::Kept {
            inverse = next_inverse;
            // Keeping someone's proposal makes both of them its authors.
            if let Some(author) = &change.created_by {
                crate::approvals::note_editor(conn, page_id, author).await?;
            }
        }
    }
    let now = now_ms();
    let status = to.as_str();
    let inverse_json = serde_json::to_string(&inverse)?;
    let kept_seq = if to == ChangeStatus::Kept {
        Some(next_kept_seq(conn, site_id, page_id).await?)
    } else {
        change.kept_seq
    };
    sqlx::query!(
        r#"UPDATE changes SET status = ?, inverse_json = ?, updated_at = ?, kept_seq = ? WHERE id = ? AND page_id = ? AND site_id = ?"#,
        status,
        inverse_json,
        now,
        kept_seq,
        id,
        page_id,
        site_id
    )
    .execute(&mut *conn)
    .await?;
    let event = if to == ChangeStatus::Kept {
        "change_keep"
    } else {
        "change_undo"
    };
    audit::record(&mut *conn, event, actor, Some(page_id), ip, Some(id)).await?;
    Ok(Change {
        status: to,
        inverse,
        updated_at: now,
        kept_seq,
        ..change
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::sample_tree;
    use crate::sites;
    use crate::test_pool;
    use gesso_core::changes::Op;
    use gesso_core::content::{new_id, Node, Page, Site};
    use serde_json::{json, Map};
    use std::collections::BTreeMap;

    async fn seed(pool: &SqlitePool) -> (String, Page) {
        let site = sites::create(
            pool,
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
            pool,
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
        (site.id, page)
    }

    fn set_text(id: &str, text: &str) -> Patch {
        vec![Op::Set {
            id: id.into(),
            prop: "text".into(),
            value: json!(text),
        }]
    }

    #[tokio::test]
    async fn insert_under_editor_page_root_is_kept() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let mut props = BTreeMap::new();
        props.insert("text".into(), json!("Paragraph"));
        let node = gesso_core::changes::Node {
            id: new_id(),
            kind: "text".into(),
            props,
            style: BTreeMap::new(),
            content: None,
            children: vec![],
        };
        let original = page.tree.clone();
        let change = record(
            &pool,
            NewChange {
                site_id: &site_id,
                page_id: &page.id,
                source: ChangeSource::User,
                patch: vec![Op::Insert {
                    parent: page.id.clone(),
                    index: 1,
                    node,
                }],
                created_by: None,
                ip: None,
                keep: true,
            },
        )
        .await
        .unwrap();
        let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(after.tree.kind, "page");
        assert_eq!(after.tree.id, page.id);
        assert_eq!(after.tree.children.len(), 2);
        assert_eq!(after.tree.children[1].kind, "text");
        assert_eq!(after.tree.children[1].text.as_deref(), Some("Paragraph"));
        undo(&pool, &site_id, &page.id, &change.id).await;
        let undone = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(undone.tree, original);
    }

    #[tokio::test]
    async fn record_keep_undo_round_trip() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let original = page.tree.children[0].text.clone();

        let change = record(
            &pool,
            NewChange {
                site_id: &site_id,
                page_id: &page.id,
                source: ChangeSource::User,
                patch: set_text(&heading, "Hi"),
                created_by: None,
                ip: None,
                keep: false,
            },
        )
        .await
        .unwrap();
        assert_eq!(change.status, ChangeStatus::Proposed);
        let still = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(still.tree.children[0].text, original);

        let kept = transition(
            &pool,
            &site_id,
            &page.id,
            &change.id,
            ChangeStatus::Kept,
            None,
            None,
        )
        .await
        .unwrap();
        assert_eq!(kept.status, ChangeStatus::Kept);
        let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(after.tree.children[0].text.as_deref(), Some("Hi"));

        transition(
            &pool,
            &site_id,
            &page.id,
            &change.id,
            ChangeStatus::Undone,
            None,
            None,
        )
        .await
        .unwrap();
        let undone = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(undone.tree.children[0].text, original);

        let err = transition(
            &pool,
            &site_id,
            &page.id,
            &change.id,
            ChangeStatus::Kept,
            None,
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DbError::Conflict));
    }

    fn leaf(kind: &str, text: &str) -> Node {
        Node {
            id: new_id(),
            kind: kind.into(),
            style: Map::new(),
            text: Some(text.into()),
            binding: None,
            children: vec![],
        }
    }

    /// Appends a section of 35 x 2 KB children (~70 KB, over the patch weight).
    async fn seed_big_section(pool: &SqlitePool) -> (String, Page, String) {
        let (site_id, mut page) = seed(pool).await;
        let mut section = leaf("section", "");
        section.text = None;
        section.children = (0..35).map(|_| leaf("text", &"x".repeat(2048))).collect();
        let id = section.id.clone();
        page.tree.children.push(section);
        let page = pages::update(pool, &page).await.unwrap();
        (site_id, page, id)
    }

    async fn undo(pool: &SqlitePool, site_id: &str, page_id: &str, id: &str) {
        transition(pool, site_id, page_id, id, ChangeStatus::Undone, None, None)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn delete_section_over_patch_weight_keep_and_undo() {
        let pool = test_pool().await;
        let (site_id, page, section) = seed_big_section(&pool).await;
        let change = record(
            &pool,
            NewChange {
                site_id: &site_id,
                page_id: &page.id,
                source: ChangeSource::User,
                patch: vec![Op::Remove { id: section }],
                created_by: None,
                ip: None,
                keep: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(change.status, ChangeStatus::Kept);
        let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(after.tree.children.len(), 1);
        undo(&pool, &site_id, &page.id, &change.id).await;
        let restored = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(restored.tree, page.tree);
    }

    #[tokio::test]
    async fn ai_proposal_deleting_big_section_keep_and_undo() {
        let pool = test_pool().await;
        let (site_id, page, section) = seed_big_section(&pool).await;
        let change = record(
            &pool,
            NewChange {
                site_id: &site_id,
                page_id: &page.id,
                source: ChangeSource::Ai,
                patch: vec![Op::Remove { id: section }],
                created_by: None,
                ip: None,
                keep: false,
            },
        )
        .await
        .unwrap();
        assert_eq!(change.status, ChangeStatus::Proposed);
        keep(&pool, &site_id, &page.id, &change.id).await;
        let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(after.tree.children.len(), 1);
        undo(&pool, &site_id, &page.id, &change.id).await;
        let restored = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(restored.tree, page.tree);
    }

    #[tokio::test]
    async fn long_text_node_replace_and_delete_undo() {
        let pool = test_pool().await;
        let (site_id, mut page) = seed(&pool).await;
        // Over the 32 KB patch string cap, still a valid page.
        page.tree.children[0].text = Some("x".repeat(40 * 1024));
        let page = pages::update(&pool, &page).await.unwrap();
        let heading = page.tree.children[0].id.clone();
        for patch in [
            set_text(&heading, "short"),
            vec![Op::Remove {
                id: heading.clone(),
            }],
        ] {
            let change = record(
                &pool,
                NewChange {
                    site_id: &site_id,
                    page_id: &page.id,
                    source: ChangeSource::User,
                    patch,
                    created_by: None,
                    ip: None,
                    keep: true,
                },
            )
            .await
            .unwrap();
            let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
            assert_ne!(after.tree, page.tree);
            undo(&pool, &site_id, &page.id, &change.id).await;
            let restored = pages::get(&pool, &page.id).await.unwrap().unwrap();
            assert_eq!(restored.tree, page.tree);
        }
    }

    #[tokio::test]
    async fn kept_change_whose_undo_fails_structure_checks_is_refused() {
        let pool = test_pool().await;
        let (site_id, mut page) = seed(&pool).await;
        // The page accepts any kind, but patches only insert token kinds, so
        // the inverse of deleting this section could never be applied.
        let mut section = leaf("section", "");
        section.text = None;
        section.children = vec![leaf("two words", "hi")];
        let id = section.id.clone();
        page.tree.children.push(section);
        let page = pages::update(&pool, &page).await.unwrap();
        let err = record(
            &pool,
            NewChange {
                site_id: &site_id,
                page_id: &page.id,
                source: ChangeSource::User,
                patch: vec![Op::Remove { id }],
                created_by: None,
                ip: None,
                keep: true,
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DbError::Validation(_)));
        let still = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(still.tree, page.tree);
    }

    #[tokio::test]
    async fn proposed_undo_does_not_touch_the_page() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let change = record(
            &pool,
            NewChange {
                site_id: &site_id,
                page_id: &page.id,
                source: ChangeSource::Ai,
                patch: set_text(&heading, "Nope"),
                created_by: None,
                ip: None,
                keep: false,
            },
        )
        .await
        .unwrap();
        transition(
            &pool,
            &site_id,
            &page.id,
            &change.id,
            ChangeStatus::Undone,
            None,
            None,
        )
        .await
        .unwrap();
        let still = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(still.tree, page.tree);
    }

    #[tokio::test]
    async fn list_is_newest_first_with_keyset() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let mut ids = Vec::new();
        for text in ["a", "b", "c"] {
            let c = record(
                &pool,
                NewChange {
                    site_id: &site_id,
                    page_id: &page.id,
                    source: ChangeSource::User,
                    patch: set_text(&heading, text),
                    created_by: None,
                    ip: None,
                    keep: false,
                },
            )
            .await
            .unwrap();
            ids.push(c.id);
        }
        let first = list(&pool, &site_id, &page.id, None, 2).await.unwrap();
        assert_eq!(first.len(), 2);
        let rest = list(&pool, &site_id, &page.id, Some(&first[1].id), 2)
            .await
            .unwrap();
        assert_eq!(rest.len(), 1);
        let got: Vec<&str> = first
            .iter()
            .chain(rest.iter())
            .map(|c| c.id.as_str())
            .collect();
        let mut expected: Vec<&str> = ids.iter().map(String::as_str).collect();
        expected.sort_unstable();
        let mut sorted = got.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, expected);
        assert_ne!(got[0], got[1]);
        assert_ne!(got[1], got[2]);
        let ordered = first
            .iter()
            .chain(rest.iter())
            .map(|c| (c.created_at, c.id.as_str()))
            .collect::<Vec<_>>();
        assert!(ordered.windows(2).all(|w| w[0] >= w[1]));
    }

    #[tokio::test]
    async fn record_rejects_a_patch_that_does_not_apply() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let err = record(
            &pool,
            NewChange {
                site_id: &site_id,
                page_id: &page.id,
                source: ChangeSource::User,
                patch: set_text("missing", "x"),
                created_by: None,
                ip: None,
                keep: false,
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DbError::Validation(_)));
    }

    #[tokio::test]
    async fn cross_page_get_is_none() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let change = record(
            &pool,
            NewChange {
                site_id: &site_id,
                page_id: &page.id,
                source: ChangeSource::User,
                patch: set_text(&heading, "Hi"),
                created_by: None,
                ip: None,
                keep: false,
            },
        )
        .await
        .unwrap();
        let other = pages::create(
            &pool,
            Page {
                id: new_id(),
                site_id: site_id.clone(),
                slug: "other".into(),
                title: "Other".into(),
                tree: sample_tree(),
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        assert!(get(&pool, &site_id, &other.id, &change.id)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn concurrent_keep_one_wins() {
        let path = std::env::temp_dir().join(format!("gesso-chg-{}.db", new_id()));
        let url = format!("sqlite://{}", path.display());
        let pool = crate::connect(&url).await.unwrap();
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let change = record(
            &pool,
            NewChange {
                site_id: &site_id,
                page_id: &page.id,
                source: ChangeSource::User,
                patch: set_text(&heading, "Hi"),
                created_by: None,
                ip: None,
                keep: false,
            },
        )
        .await
        .unwrap();
        let a = transition(
            &pool,
            &site_id,
            &page.id,
            &change.id,
            ChangeStatus::Kept,
            None,
            None,
        );
        let b = transition(
            &pool,
            &site_id,
            &page.id,
            &change.id,
            ChangeStatus::Kept,
            None,
            None,
        );
        let (ra, rb) = tokio::join!(a, b);
        let wins = [&ra, &rb].iter().filter(|r| r.is_ok()).count();
        let conflicts = [&ra, &rb]
            .iter()
            .filter(|r| matches!(r, Err(DbError::Conflict)))
            .count();
        assert_eq!(wins, 1);
        assert_eq!(conflicts, 1);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    async fn rec(pool: &SqlitePool, site_id: &str, page_id: &str, patch: Patch) -> Change {
        record(
            pool,
            NewChange {
                site_id,
                page_id,
                source: ChangeSource::User,
                patch,
                created_by: None,
                ip: Some("10.0.0.1"),
                keep: false,
            },
        )
        .await
        .unwrap()
    }

    async fn keep(pool: &SqlitePool, site_id: &str, page_id: &str, id: &str) -> Change {
        transition(
            pool,
            site_id,
            page_id,
            id,
            ChangeStatus::Kept,
            Some("actor"),
            Some("10.0.0.1"),
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn out_of_order_undo_is_conflict_and_leaves_later_edit() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let a = rec(&pool, &site_id, &page.id, set_text(&heading, "A")).await;
        keep(&pool, &site_id, &page.id, &a.id).await;
        let b = rec(&pool, &site_id, &page.id, set_text(&heading, "B")).await;
        keep(&pool, &site_id, &page.id, &b.id).await;
        let err = transition(
            &pool,
            &site_id,
            &page.id,
            &a.id,
            ChangeStatus::Undone,
            None,
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DbError::Conflict));
        let still = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(still.tree.children[0].text.as_deref(), Some("B"));
    }

    #[tokio::test]
    async fn forty_same_ms_keeps_undo_in_reverse() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let mut ids = Vec::new();
        for i in 0..40 {
            let c = rec(
                &pool,
                &site_id,
                &page.id,
                set_text(&heading, &format!("t{i}")),
            )
            .await;
            keep(&pool, &site_id, &page.id, &c.id).await;
            ids.push(c.id);
        }
        sqlx::query("UPDATE changes SET created_at = 1 WHERE page_id = ?")
            .bind(&page.id)
            .execute(&pool)
            .await
            .unwrap();
        for id in ids.iter().rev() {
            transition(
                &pool,
                &site_id,
                &page.id,
                id,
                ChangeStatus::Undone,
                None,
                None,
            )
            .await
            .unwrap();
        }
        let back = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(back.tree.children[0].text, page.tree.children[0].text);
    }

    #[tokio::test]
    async fn undo_follows_keep_order_not_record_order() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let a = rec(&pool, &site_id, &page.id, set_text(&heading, "A")).await;
        let b = rec(&pool, &site_id, &page.id, set_text(&heading, "B")).await;
        keep(&pool, &site_id, &page.id, &b.id).await;
        keep(&pool, &site_id, &page.id, &a.id).await;
        let err = transition(
            &pool,
            &site_id,
            &page.id,
            &b.id,
            ChangeStatus::Undone,
            None,
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DbError::Conflict));
        let still = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(still.tree.children[0].text.as_deref(), Some("A"));
    }

    #[tokio::test]
    async fn record_with_keep_applies_immediately() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let change = record(
            &pool,
            NewChange {
                site_id: &site_id,
                page_id: &page.id,
                source: ChangeSource::User,
                patch: set_text(&heading, "Hi"),
                created_by: None,
                ip: None,
                keep: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(change.status, ChangeStatus::Kept);
        assert_eq!(change.kept_seq, Some(1));
        let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(after.tree.children[0].text.as_deref(), Some("Hi"));
    }

    #[tokio::test]
    async fn href_and_level_round_trip_on_keep() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let a = rec(
            &pool,
            &site_id,
            &page.id,
            vec![Op::Set {
                id: heading.clone(),
                prop: "level".into(),
                value: json!(2),
            }],
        )
        .await;
        keep(&pool, &site_id, &page.id, &a.id).await;
        let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
        let extras = gesso_core::changes::extras_from_seo(&after.seo);
        assert_eq!(extras[&heading]["level"], json!(2));

        let btn = new_id();
        let insert = rec(
            &pool,
            &site_id,
            &page.id,
            vec![Op::Insert {
                parent: after.tree.id.clone(),
                index: 1,
                node: gesso_core::changes::Node {
                    id: btn.clone(),
                    kind: "button".into(),
                    props: [
                        ("label".into(), json!("Go")),
                        ("href".into(), json!("https://example.com")),
                    ]
                    .into_iter()
                    .collect(),
                    style: Default::default(),
                    content: None,
                    children: vec![],
                },
            }],
        )
        .await;
        keep(&pool, &site_id, &page.id, &insert.id).await;
        let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
        let extras = gesso_core::changes::extras_from_seo(&after.seo);
        assert_eq!(extras[&btn]["href"], json!("https://example.com"));
    }

    #[tokio::test]
    async fn proposed_cap_rejects_and_undone_rows_are_pruned() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        for i in 0..MAX_PROPOSED_PER_PAGE {
            rec(
                &pool,
                &site_id,
                &page.id,
                set_text(&heading, &format!("p{i}")),
            )
            .await;
        }
        let err = record(
            &pool,
            NewChange {
                site_id: &site_id,
                page_id: &page.id,
                source: ChangeSource::User,
                patch: set_text(&heading, "overflow"),
                created_by: None,
                ip: None,
                keep: false,
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(
            err,
            DbError::Validation(ValidationError::TooLong("changes"))
        ));

        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        for i in 0..MAX_CHANGES_PER_PAGE {
            let c = rec(
                &pool,
                &site_id,
                &page.id,
                set_text(&heading, &format!("u{i}")),
            )
            .await;
            keep(&pool, &site_id, &page.id, &c.id).await;
            transition(
                &pool,
                &site_id,
                &page.id,
                &c.id,
                ChangeStatus::Undone,
                None,
                None,
            )
            .await
            .unwrap();
        }
        rec(&pool, &site_id, &page.id, set_text(&heading, "fits")).await;
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM changes WHERE page_id = ?")
            .bind(&page.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(n <= MAX_CHANGES_PER_PAGE);
    }

    #[tokio::test]
    async fn prune_keeps_latest_kept_seq_not_oldest_created() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let a = rec(&pool, &site_id, &page.id, set_text(&heading, "A")).await;
        for i in 0..(MAX_CHANGES_PER_PAGE - 1) {
            let c = rec(
                &pool,
                &site_id,
                &page.id,
                set_text(&heading, &format!("k{i}")),
            )
            .await;
            keep(&pool, &site_id, &page.id, &c.id).await;
        }
        keep(&pool, &site_id, &page.id, &a.id).await;
        let extra = rec(&pool, &site_id, &page.id, set_text(&heading, "newest")).await;
        keep(&pool, &site_id, &page.id, &extra.id).await;
        assert!(get(&pool, &site_id, &page.id, &a.id)
            .await
            .unwrap()
            .is_some());
        transition(
            &pool,
            &site_id,
            &page.id,
            &extra.id,
            ChangeStatus::Undone,
            None,
            None,
        )
        .await
        .unwrap();
        let after_newest = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(after_newest.tree.children[0].text.as_deref(), Some("A"));
        transition(
            &pool,
            &site_id,
            &page.id,
            &a.id,
            ChangeStatus::Undone,
            None,
            None,
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn record_writes_audit_with_ip() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        rec(&pool, &site_id, &page.id, set_text(&heading, "Hi")).await;
        let log = crate::audit::recent(&pool, 10).await.unwrap();
        assert!(log
            .iter()
            .any(|e| e.event == "change_record" && e.ip.as_deref() == Some("10.0.0.1")));
    }
}
