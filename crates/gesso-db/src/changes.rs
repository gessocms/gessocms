//! Page change log: patches with inverses, `source` and `status`.

use crate::pages;
use crate::{begin_immediate, clamp_limit, now_ms, DbError};
use gesso_core::changes::{apply_to_content, ChangeSource, ChangeStatus, Patch, MAX_OPS};
use gesso_core::content::{new_id, ValidationError};
use sqlx::{SqliteConnection, SqlitePool};
use std::str::FromStr;

/// Hard cap on one keyset page of history.
pub const LIST_MAX: i64 = 200;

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
}

/// Validate `patch` against the current page tree, store it as `proposed`.
pub async fn record(pool: &SqlitePool, new: NewChange<'_>) -> Result<Change, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let out = record_in(&mut tx, new).await?;
    tx.commit().await?;
    Ok(out)
}

async fn record_in(conn: &mut SqliteConnection, new: NewChange<'_>) -> Result<Change, DbError> {
    check_patch(&new.patch)?;
    let page = pages::get_in_site(conn, new.site_id, new.page_id)
        .await?
        .ok_or(DbError::NotFound)?;
    let (next_tree, inverse) = apply_to_content(&page.tree, &new.patch)
        .map_err(|_| DbError::Validation(ValidationError::TooLong("patch")))?;
    let mut preview = page.clone();
    preview.tree = next_tree;
    preview.validate()?;
    insert_change(conn, new, inverse).await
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
               created_by, created_at AS "created_at!", updated_at AS "updated_at!"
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
) -> Result<Change, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let out = transition_in(&mut tx, site_id, page_id, id, to).await?;
    tx.commit().await?;
    Ok(out)
}

async fn transition_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    page_id: &str,
    id: &str,
    to: ChangeStatus,
) -> Result<Change, DbError> {
    let change = get_in(conn, site_id, page_id, id)
        .await?
        .ok_or(DbError::NotFound)?;
    if !change.status.can_transition(to) {
        return Err(DbError::Conflict);
    }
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
            &change.inverse
        };
        let (tree, _) = apply_to_content(&page.tree, ops)
            .map_err(|_| DbError::Validation(ValidationError::TooLong("patch")))?;
        page.tree = tree;
        pages::update_in(conn, &page).await?;
    }
    let now = now_ms();
    let status = to.as_str();
    sqlx::query!(
        r#"UPDATE changes SET status = ?, updated_at = ? WHERE id = ? AND page_id = ? AND site_id = ?"#,
        status,
        now,
        id,
        page_id,
        site_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(Change {
        status: to,
        updated_at: now,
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
    use gesso_core::content::{new_id, Page, Site};
    use serde_json::{json, Map};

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
            },
        )
        .await
        .unwrap();
        assert_eq!(change.status, ChangeStatus::Proposed);
        let still = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(still.tree.children[0].text, original);

        let kept = transition(&pool, &site_id, &page.id, &change.id, ChangeStatus::Kept)
            .await
            .unwrap();
        assert_eq!(kept.status, ChangeStatus::Kept);
        let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(after.tree.children[0].text.as_deref(), Some("Hi"));

        transition(&pool, &site_id, &page.id, &change.id, ChangeStatus::Undone)
            .await
            .unwrap();
        let undone = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(undone.tree.children[0].text, original);

        let err = transition(&pool, &site_id, &page.id, &change.id, ChangeStatus::Kept)
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::Conflict));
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
            },
        )
        .await
        .unwrap();
        transition(&pool, &site_id, &page.id, &change.id, ChangeStatus::Undone)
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
            },
        )
        .await
        .unwrap();
        let a = transition(&pool, &site_id, &page.id, &change.id, ChangeStatus::Kept);
        let b = transition(&pool, &site_id, &page.id, &change.id, ChangeStatus::Kept);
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
}
