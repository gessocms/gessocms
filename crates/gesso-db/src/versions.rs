//! Version snapshots of pages and items. Snapshots are immutable.

use crate::changes::SaveError;
use crate::revisions::{self, Author, Base, Clash};
use crate::targets::Doc;
use crate::{audit, begin_immediate, clamp_limit, now_ms, DbError};
use gesso_core::content::{new_id, Target, TargetKind, ValidationError, Version, VersionSummary};
use serde_json::Value;
use sqlx::{SqliteConnection, SqlitePool};
use std::str::FromStr;

/// Named snapshots kept per page or item (unnamed #2 rows count too).
pub const MAX_PER_TARGET: i64 = 50;
/// How many states of an item are kept by themselves.
const MAX_KEPT: i64 = 20;

struct VersionRow {
    id: String,
    site_id: String,
    target_kind: String,
    target_id: String,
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
        name: row.name,
        author_id: row.author_id,
        author_name: row.author_name,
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
    let author_id = version.author_id.as_deref();
    sqlx::query!(
        r#"
        INSERT INTO versions (id, site_id, target_kind, target_id, name, snapshot_json, author_id, created_at)
        VALUES (?, ?, ?, ?, ?, ?, ?, ?)
        "#,
        version.id,
        version.site_id,
        target_kind,
        version.target_id,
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
               target_id AS "target_id!", name AS "name!", snapshot_json AS "snapshot_json!",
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
               target_id AS "target_id!", name AS "name!", snapshot_json AS "snapshot_json!",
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
    let limit = clamp_limit(limit);
    let kind = target.kind.as_str();
    let rows = sqlx::query_as!(
        VersionSummaryRow,
        r#"
        SELECT v.id AS "id!", v.site_id AS "site_id!", v.target_kind AS "target_kind!",
               v.target_id AS "target_id!", v.name AS "name!", v.author_id,
               coalesce(u.display_name, u.name) AS "author_name?: String",
               v.created_at AS "created_at!"
        FROM versions v LEFT JOIN users u ON u.id = v.author_id
        WHERE v.site_id = ? AND v.target_kind = ? AND v.target_id = ?
        ORDER BY v.created_at DESC, v.id DESC
        LIMIT ?
        "#,
        site_id,
        kind,
        target.id,
        limit
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(to_summary).collect()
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
pub async fn delete_for(
    pool: &SqlitePool,
    site_id: &str,
    target: &Target,
    version_id: &str,
    actor: Option<&str>,
    ip: Option<&str>,
) -> Result<(), DbError> {
    let mut tx = begin_immediate(pool).await?;
    let version = get_for(&mut tx, site_id, target, version_id)
        .await?
        .ok_or(DbError::NotFound)?;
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
pub async fn save_named(pool: &SqlitePool, new: NewNamed<'_>) -> Result<Version, DbError> {
    let mut tx = begin_immediate(pool).await?;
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
    let count = sqlx::query!(
        r#"SELECT COUNT(*) AS "n!: i64" FROM versions WHERE target_id = ?"#,
        new.target.id
    )
    .fetch_one(&mut *conn)
    .await?;
    // What was kept by itself makes room for what somebody asks to keep.
    if count.n >= MAX_PER_TARGET && drop_kept(conn, new.target, None).await? == 0 {
        return Err(DbError::Validation(ValidationError::TooLong("versions")));
    }
    let version = Version {
        id: new_id(),
        site_id: new.site_id.to_owned(),
        target_kind: new.target.kind,
        target_id: new.target.id.clone(),
        name: name.to_owned(),
        snapshot: doc.snapshot(),
        author_id: new.author_id.map(str::to_owned),
        created_at: now_ms(),
    };
    version.validate()?;
    insert(conn, &version).await?;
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

/// Name of the versions that are kept before many items change at once.
pub const BEFORE_BULK: &str = "Before a bulk change";
/// Name of the draft of an item that a restored version took the place of.
const BEFORE_RESTORE: &str = "Before a restore";

/// Remember a state by itself, so that it can be compared and brought back
/// after later edits: what was just published, without a name, or what a bulk
/// change or a restore is about to replace. Only the latest ones stay. Nothing is added when
/// the last version holds the same.
pub async fn keep_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
    author_id: Option<&str>,
    name: &str,
) -> Result<(), DbError> {
    let doc = Doc::get_in_site(conn, site_id, target)
        .await?
        .ok_or(DbError::NotFound)?;
    let snapshot = doc.snapshot();
    let last: Option<String> = sqlx::query_scalar(
        "SELECT snapshot_json FROM versions WHERE target_kind = ? AND target_id = ?
         ORDER BY created_at DESC, id DESC LIMIT 1",
    )
    .bind(target.kind.as_str())
    .bind(&target.id)
    .fetch_optional(&mut *conn)
    .await?;
    if last
        .is_some_and(|last| serde_json::from_str(&last).is_ok_and(|last: Value| last == snapshot))
    {
        return Ok(());
    }
    drop_kept(conn, target, Some(MAX_KEPT - 1)).await?;
    let count: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM versions WHERE target_kind = ? AND target_id = ?")
            .bind(target.kind.as_str())
            .bind(&target.id)
            .fetch_one(&mut *conn)
            .await?;
    if count >= MAX_PER_TARGET {
        return Ok(());
    }
    let version = Version {
        id: new_id(),
        site_id: site_id.to_owned(),
        target_kind: target.kind,
        target_id: target.id.clone(),
        name: name.to_owned(),
        snapshot,
        author_id: author_id.map(str::to_owned),
        created_at: now_ms(),
    };
    version.validate()?;
    insert(conn, &version).await
}

/// Delete all but the latest `keep` versions that were kept by themselves, or
/// only the oldest one. Returns how many went.
async fn drop_kept(
    conn: &mut SqliteConnection,
    target: &Target,
    keep: Option<i64>,
) -> Result<u64, DbError> {
    let gone = sqlx::query(
        "WITH kept AS (
            SELECT id, created_at FROM versions
            WHERE target_kind = 'item' AND ?1 = 'item' AND target_id = ?2 AND name IN ('', ?4, ?5))
         DELETE FROM versions WHERE id IN (
            SELECT id FROM kept ORDER BY created_at DESC, id DESC
            LIMIT -1 OFFSET COALESCE(?3, MAX(0, (SELECT COUNT(*) FROM kept) - 1)))",
    )
    .bind(target.kind.as_str())
    .bind(&target.id)
    .bind(keep)
    .bind(BEFORE_BULK)
    .bind(BEFORE_RESTORE)
    .execute(&mut *conn)
    .await?;
    Ok(gone.rows_affected())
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

/// Write a stored snapshot back onto the draft after checking it again.
/// This replaces everything, so it is refused when someone else has written
/// after the state in `base`.
pub async fn restore(
    pool: &SqlitePool,
    site_id: &str,
    target: &Target,
    version_id: &str,
    base: Base<'_>,
    actor: Option<&str>,
    ip: Option<&str>,
) -> Result<Doc, SaveError> {
    let mut tx = begin_immediate(pool).await?;
    let seen = Base {
        revision: base.accept.or(base.revision),
        ..base
    };
    if revisions::behind_in(&mut tx, target, &seen).await? {
        let head = revisions::head_in(&mut tx, target).await?;
        return Err(SaveError::Clash(Clash {
            overlaps: Vec::new(),
            differences: Vec::new(),
            by: head.name,
            by_user: head.user,
        }));
    }
    let version = get_for(&mut tx, site_id, target, version_id)
        .await?
        .ok_or(DbError::NotFound)?;
    let mut doc = Doc::get_in_site(&mut tx, site_id, target)
        .await?
        .ok_or(DbError::NotFound)?;
    if matches!(doc, Doc::Item { .. }) {
        // Edits that were never published are nowhere else.
        keep_in(&mut tx, site_id, target, actor, BEFORE_RESTORE).await?;
    }
    doc.load_in(&mut tx, version.snapshot).await?;
    let by = Author {
        user: actor,
        client: base.client,
        ..Author::default()
    };
    let saved = doc.update_in(&mut tx, &by).await?;
    crate::changes::supersede_kept(&mut tx, site_id, target).await?;
    audit::record(
        &mut *tx,
        "version_restore",
        actor,
        Some(&target.id),
        ip,
        Some(&version.name),
    )
    .await?;
    tx.commit().await?;
    Ok(saved)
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

        let restored = restore(
            &pool,
            &site.id,
            &Target::page(&page.id),
            &saved.id,
            Base::default(),
            None,
            Some("127.0.0.1"),
        )
        .await
        .unwrap();
        let Doc::Page(restored) = restored else {
            panic!("a page stays a page");
        };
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
        let ra = restore(&pool, &site.id, &target, &a.id, Base::default(), None, None);
        let rb = restore(&pool, &site.id, &target, &a.id, Base::default(), None, None);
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
