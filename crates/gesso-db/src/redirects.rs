//! 301 redirects from an old published slug to a new one.

use crate::{map_db_err, now_ms, DbError};
use gesso_core::content::{new_id, validate_id, validate_slug};
use sqlx::{SqliteConnection, SqlitePool};

const MAX_HOPS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redirect {
    pub id: String,
    pub site_id: String,
    pub from_slug: String,
    pub to_slug: String,
    pub page_id: String,
    pub created_at: i64,
}

struct RedirectRow {
    id: String,
    site_id: String,
    from_slug: String,
    to_slug: String,
    page_id: String,
    created_at: i64,
}

fn to_redirect(row: RedirectRow) -> Redirect {
    Redirect {
        id: row.id,
        site_id: row.site_id,
        from_slug: row.from_slug,
        to_slug: row.to_slug,
        page_id: row.page_id,
        created_at: row.created_at,
    }
}

fn check_slugs(from: &str, to: &str) -> Result<(), DbError> {
    validate_slug(from, true)?;
    validate_slug(to, true)?;
    Ok(())
}

/// Insert or replace a redirect. No-ops when `from_slug == to_slug`.
/// Existing hops that pointed at `from_slug` are retargeted to `to_slug`.
pub async fn upsert(
    pool: &SqlitePool,
    site_id: &str,
    from_slug: &str,
    to_slug: &str,
    page_id: &str,
) -> Result<Option<Redirect>, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let hop = upsert_in(&mut tx, site_id, from_slug, to_slug, page_id).await?;
    tx.commit().await?;
    Ok(hop)
}

/// Same as [`upsert`], on an open write transaction (publish, scheduled publish).
pub(crate) async fn upsert_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    from_slug: &str,
    to_slug: &str,
    page_id: &str,
) -> Result<Option<Redirect>, DbError> {
    validate_id(site_id)?;
    validate_id(page_id)?;
    check_slugs(from_slug, to_slug)?;
    if from_slug == to_slug {
        sqlx::query!(
            "DELETE FROM page_redirects WHERE site_id = ? AND from_slug = ?",
            site_id,
            from_slug
        )
        .execute(&mut *conn)
        .await
        .map_err(map_db_err)?;
        return Ok(None);
    }
    sqlx::query!(
        "UPDATE page_redirects SET to_slug = ? WHERE site_id = ? AND to_slug = ?",
        to_slug,
        site_id,
        from_slug
    )
    .execute(&mut *conn)
    .await
    .map_err(map_db_err)?;
    sqlx::query!(
        "DELETE FROM page_redirects WHERE site_id = ? AND from_slug = ?",
        site_id,
        from_slug
    )
    .execute(&mut *conn)
    .await
    .map_err(map_db_err)?;
    // A hop that now points at itself after retargeting is a no-op.
    sqlx::query!(
        "DELETE FROM page_redirects WHERE site_id = ? AND from_slug = to_slug",
        site_id
    )
    .execute(&mut *conn)
    .await
    .map_err(map_db_err)?;
    let id = new_id();
    let now = now_ms();
    sqlx::query!(
        r#"
        INSERT INTO page_redirects (id, site_id, from_slug, to_slug, page_id, created_at)
        VALUES (?, ?, ?, ?, ?, ?)
        "#,
        id,
        site_id,
        from_slug,
        to_slug,
        page_id,
        now
    )
    .execute(&mut *conn)
    .await
    .map_err(map_db_err)?;
    Ok(Some(Redirect {
        id,
        site_id: site_id.to_owned(),
        from_slug: from_slug.to_owned(),
        to_slug: to_slug.to_owned(),
        page_id: page_id.to_owned(),
        created_at: now,
    }))
}

/// Drop every hop that belonged to this page (used when the page is trashed).
pub async fn delete_for_page(pool: &SqlitePool, page_id: &str) -> Result<(), DbError> {
    let mut conn = pool.acquire().await?;
    delete_for_page_in(&mut conn, page_id).await
}

pub async fn delete_for_page_in(conn: &mut SqliteConnection, page_id: &str) -> Result<(), DbError> {
    validate_id(page_id)?;
    sqlx::query!("DELETE FROM page_redirects WHERE page_id = ?", page_id)
        .execute(conn)
        .await
        .map_err(map_db_err)?;
    Ok(())
}

/// The page now lives at `slug`, so a redirect from that slug is stale.
pub async fn claim_slug(pool: &SqlitePool, site_id: &str, slug: &str) -> Result<(), DbError> {
    let mut conn = pool.acquire().await?;
    claim_slug_in(&mut conn, site_id, slug).await
}

pub(crate) async fn claim_slug_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    slug: &str,
) -> Result<(), DbError> {
    sqlx::query!(
        "DELETE FROM page_redirects WHERE site_id = ? AND from_slug = ?",
        site_id,
        slug
    )
    .execute(&mut *conn)
    .await
    .map_err(map_db_err)?;
    Ok(())
}

pub async fn get(
    pool: &SqlitePool,
    site_id: &str,
    from_slug: &str,
) -> Result<Option<Redirect>, DbError> {
    let row = sqlx::query_as!(
        RedirectRow,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", from_slug AS "from_slug!",
               to_slug AS "to_slug!", page_id AS "page_id!", created_at AS "created_at!"
        FROM page_redirects
        WHERE site_id = ? AND from_slug = ?
        "#,
        site_id,
        from_slug
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(to_redirect))
}

pub async fn list_for_site(pool: &SqlitePool, site_id: &str) -> Result<Vec<Redirect>, DbError> {
    let rows = sqlx::query_as!(
        RedirectRow,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", from_slug AS "from_slug!",
               to_slug AS "to_slug!", page_id AS "page_id!", created_at AS "created_at!"
        FROM page_redirects
        WHERE site_id = ?
        ORDER BY from_slug ASC
        "#,
        site_id
    )
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(to_redirect).collect())
}

/// Follow hops to a final slug. `None` on a cycle or a missing start.
pub async fn resolve(
    pool: &SqlitePool,
    site_id: &str,
    from_slug: &str,
) -> Result<Option<String>, DbError> {
    let mut current = from_slug.to_owned();
    let mut seen = std::collections::HashSet::new();
    for _ in 0..MAX_HOPS {
        if !seen.insert(current.clone()) {
            return Ok(None);
        }
        match get(pool, site_id, &current).await? {
            Some(hop) => current = hop.to_slug,
            None => {
                return Ok(if current == from_slug {
                    None
                } else {
                    Some(current)
                });
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{pages, sites, test_pool};
    use gesso_core::content::{Node, Page, Site};
    use serde_json::Map;

    async fn seed(pool: &sqlx::SqlitePool) -> (String, String) {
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
                slug: "about".into(),
                title: "About".into(),
                tree: Node {
                    id: new_id(),
                    kind: "root".into(),
                    style: Map::new(),
                    text: None,
                    binding: None,
                    children: vec![],
                },
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        (site.id, page.id)
    }

    #[tokio::test]
    async fn upsert_replaces_and_collapses_hops() {
        let pool = test_pool().await;
        let (site, page) = seed(&pool).await;
        upsert(&pool, &site, "about", "team", &page).await.unwrap();
        upsert(&pool, &site, "team", "people", &page).await.unwrap();
        let hops = list_for_site(&pool, &site).await.unwrap();
        assert!(hops
            .iter()
            .any(|r| r.from_slug == "about" && r.to_slug == "people"));
        assert!(hops
            .iter()
            .any(|r| r.from_slug == "team" && r.to_slug == "people"));
        assert_eq!(
            resolve(&pool, &site, "about").await.unwrap().as_deref(),
            Some("people")
        );
        claim_slug(&pool, &site, "people").await.unwrap();
        // from people is gone; about and team still point at people.
        assert!(get(&pool, &site, "people").await.unwrap().is_none());
        assert_eq!(
            resolve(&pool, &site, "about").await.unwrap().as_deref(),
            Some("people")
        );
    }

    #[tokio::test]
    async fn same_from_and_to_deletes() {
        let pool = test_pool().await;
        let (site, page) = seed(&pool).await;
        upsert(&pool, &site, "about", "team", &page).await.unwrap();
        assert!(upsert(&pool, &site, "about", "about", &page)
            .await
            .unwrap()
            .is_none());
        assert!(get(&pool, &site, "about").await.unwrap().is_none());
    }
}
