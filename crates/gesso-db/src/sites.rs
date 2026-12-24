//! Site aggregate.

use crate::{now_ms, parse_object, DbError};
use gesso_core::content::Site;
use gesso_core::zone::Zone;
use sqlx::{SqliteConnection, SqlitePool};

struct SiteRow {
    id: String,
    name: String,
    domain: String,
    settings_json: String,
    created_at: i64,
}

fn to_site(row: SiteRow) -> Result<Site, DbError> {
    Ok(Site {
        id: row.id,
        name: row.name,
        domain: row.domain,
        settings: parse_object(&row.settings_json, "settings_json")?,
        created_at: row.created_at,
    })
}

pub async fn create(pool: &SqlitePool, site: Site) -> Result<Site, DbError> {
    let mut conn = crate::turn(pool).await?;
    create_in(&mut conn, site).await
}

pub async fn create_in(conn: &mut SqliteConnection, mut site: Site) -> Result<Site, DbError> {
    site.validate()?;
    if site.created_at == 0 {
        site.created_at = now_ms();
    }
    let settings_json = serde_json::to_string(&site.settings)?;
    sqlx::query!(
        r#"
        INSERT INTO sites (id, name, domain, settings_json, created_at)
        VALUES (?, ?, ?, ?, ?)
        "#,
        site.id,
        site.name,
        site.domain,
        settings_json,
        site.created_at
    )
    .execute(&mut *conn)
    .await?;
    Ok(site)
}

pub async fn first_id_in(conn: &mut SqliteConnection) -> Result<Option<String>, DbError> {
    let id = sqlx::query_scalar!(
        r#"SELECT id AS "id!" FROM sites ORDER BY created_at ASC, id ASC LIMIT 1"#
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(id)
}

/// Name of the site that was made first, the one the editor opens.
pub async fn first_name(pool: &SqlitePool) -> Result<Option<String>, DbError> {
    let name = sqlx::query_scalar!(
        r#"SELECT name AS "name!" FROM sites ORDER BY created_at ASC, id ASC LIMIT 1"#
    )
    .fetch_optional(pool)
    .await?;
    Ok(name)
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Option<Site>, DbError> {
    let mut conn = pool.acquire().await?;
    get_in(&mut conn, id).await
}

pub async fn get_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Site>, DbError> {
    let row = sqlx::query_as!(
        SiteRow,
        r#"
        SELECT id AS "id!", name AS "name!", domain AS "domain!",
               settings_json AS "settings_json!", created_at AS "created_at!"
        FROM sites
        WHERE id = ?
        "#,
        id
    )
    .fetch_optional(&mut *conn)
    .await?;
    row.map(to_site).transpose()
}

/// The zone that visitors read days and times in.
pub async fn zone_in(conn: &mut SqliteConnection, id: &str) -> Result<Zone, DbError> {
    let site = get_in(conn, id).await?;
    Ok(site.as_ref().map_or_else(Zone::default, Site::time_zone))
}

pub async fn list(pool: &SqlitePool) -> Result<Vec<Site>, DbError> {
    let rows = sqlx::query_as!(
        SiteRow,
        r#"
        SELECT id AS "id!", name AS "name!", domain AS "domain!",
               settings_json AS "settings_json!", created_at AS "created_at!"
        FROM sites
        ORDER BY created_at ASC, id ASC
        "#
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(to_site).collect()
}

pub async fn update(pool: &SqlitePool, site: &Site) -> Result<Site, DbError> {
    site.validate()?;
    let settings_json = serde_json::to_string(&site.settings)?;
    let row = sqlx::query_as!(
        SiteRow,
        r#"
        UPDATE sites
        SET name = ?, domain = ?, settings_json = ?
        WHERE id = ?
        RETURNING id AS "id!", name AS "name!", domain AS "domain!",
                  settings_json AS "settings_json!", created_at AS "created_at!"
        "#,
        site.name,
        site.domain,
        settings_json,
        site.id
    )
    .fetch_optional(&mut *crate::turn(pool).await?)
    .await?;
    to_site(row.ok_or(DbError::NotFound)?)
}

/// Write a site that was read in the same transaction.
pub async fn save_in(conn: &mut SqliteConnection, site: &Site) -> Result<(), DbError> {
    site.validate()?;
    let settings_json = serde_json::to_string(&site.settings)?;
    sqlx::query("UPDATE sites SET name = ?, domain = ?, settings_json = ? WHERE id = ?")
        .bind(&site.name)
        .bind(&site.domain)
        .bind(&settings_json)
        .bind(&site.id)
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    let res = sqlx::query!("DELETE FROM sites WHERE id = ?", id)
        .execute(&mut *crate::turn(pool).await?)
        .await?;
    if res.rows_affected() == 0 {
        Err(DbError::NotFound)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_pool;
    use gesso_core::content::new_id;
    use serde_json::{json, Map};

    fn sample() -> Site {
        Site {
            id: new_id(),
            name: "Acme".into(),
            domain: "acme.test".into(),
            settings: Map::new(),
            created_at: 0,
        }
    }

    #[tokio::test]
    async fn site_crud() {
        let pool = test_pool().await;
        let created = create(&pool, sample()).await.unwrap();
        let got = get(&pool, &created.id).await.unwrap().unwrap();
        assert_eq!(got.name, "Acme");
        assert_eq!(got.domain, "acme.test");
        assert!(got.created_at > 0);

        let mut updated = got.clone();
        updated.name = "Acme Inc".into();
        updated.settings.insert("locale".into(), json!("en"));
        let saved = update(&pool, &updated).await.unwrap();
        assert_eq!(saved.name, "Acme Inc");
        assert_eq!(saved.settings.get("locale").unwrap(), "en");

        let mut next = saved;
        next.settings.insert("lang".into(), json!("pt-BR"));
        let mut conn = pool.acquire().await.unwrap();
        save_in(&mut conn, &next).await.unwrap();
        drop(conn);
        assert_eq!(get(&pool, &created.id).await.unwrap().unwrap(), next);

        assert_eq!(list(&pool).await.unwrap().len(), 1);
        let later = Site {
            name: "Second".into(),
            created_at: created.created_at + 1,
            ..sample()
        };
        create(&pool, later.clone()).await.unwrap();
        assert_eq!(first_name(&pool).await.unwrap().unwrap(), "Acme Inc");
        delete(&pool, &later.id).await.unwrap();
        delete(&pool, &created.id).await.unwrap();
        assert!(get(&pool, &created.id).await.unwrap().is_none());
        assert!(matches!(
            delete(&pool, &created.id).await,
            Err(DbError::NotFound)
        ));
    }

    #[tokio::test]
    async fn site_rejects_empty_name() {
        let pool = test_pool().await;
        let mut site = sample();
        site.name = "  ".into();
        assert!(create(&pool, site).await.is_err());
    }

    #[tokio::test]
    async fn site_rejects_bad_domain() {
        let pool = test_pool().await;
        let mut site = sample();
        site.domain = "http://acme.test".into();
        assert!(create(&pool, site).await.is_err());
    }
}
