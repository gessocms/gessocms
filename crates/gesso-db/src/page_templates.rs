//! Pages that somebody saved to start others from. What one uses counts as in
//! use, and a field or a type that gets another name is followed in it, so that
//! it still works when it is wanted.

use crate::rights::{Because, Right};
use crate::{pages, DbError};
use gesso_core::content::{new_id, Node, Page};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::SqliteConnection;

/// Saved pages a site can have.
pub const MAX: i64 = 100;

/// What a new page takes over. The rest belongs to the address the first one
/// had: its search texts, its old addresses, whether it is hidden.
const KEPT: &str = "import";

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct PageTemplate {
    pub id: String,
    pub name: String,
    pub created_at: i64,
}

#[derive(Serialize, Deserialize)]
struct Snapshot {
    tree: Node,
    seo: Map<String, Value>,
}

pub async fn list_in(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<Vec<PageTemplate>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, name, created_at FROM page_templates WHERE site_id = ?
         ORDER BY name COLLATE NOCASE, id",
    )
    .bind(site)
    .fetch_all(conn)
    .await?)
}

/// Save the draft of `page` under `name`.
pub async fn save_in(
    conn: &mut SqliteConnection,
    page: &Page,
    name: &str,
    user: &str,
) -> Result<PageTemplate, DbError> {
    let refused = |message: String| {
        let field = "name";
        Err(DbError::Refused { field, message })
    };
    let (have, taken): (i64, bool) = sqlx::query_as(
        "SELECT count(*), ifnull(max(name = ?2 COLLATE NOCASE), 0)
         FROM page_templates WHERE site_id = ?1",
    )
    .bind(&page.site_id)
    .bind(name)
    .fetch_one(&mut *conn)
    .await?;
    if taken {
        return refused(format!("There is a template called “{name}” already."));
    }
    if have >= MAX {
        return refused(format!("A site can have {MAX} saved templates."));
    }
    let mut seo = page.seo.clone();
    seo.retain(|key, _| key == KEPT);
    let tree = page.tree.clone();
    let made = PageTemplate {
        id: new_id(),
        name: name.to_owned(),
        created_at: crate::now_ms(),
    };
    sqlx::query(
        "INSERT INTO page_templates (id, site_id, name, snapshot_json, created_by, created_at)
         VALUES (?, ?, ?, ?, ?, ?)",
    )
    .bind(&made.id)
    .bind(&page.site_id)
    .bind(name)
    .bind(serde_json::to_string(&Snapshot { tree, seo })?)
    .bind(user)
    .bind(made.created_at)
    .execute(conn)
    .await?;
    Ok(made)
}

/// A new draft page of `site` that looks like the template.
pub async fn page_in(
    conn: &mut SqliteConnection,
    site: &str,
    template: &str,
    (title, slug): (String, String),
) -> Result<Page, DbError> {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT snapshot_json FROM page_templates WHERE id = ? AND site_id = ?")
            .bind(template)
            .bind(site)
            .fetch_optional(&mut *conn)
            .await?;
    let Snapshot { tree, seo } = serde_json::from_str(&raw.ok_or(DbError::NotFound)?)?;
    let page = Page {
        id: new_id(),
        site_id: site.to_owned(),
        slug,
        title,
        tree,
        seo,
        updated_at: 0,
    };
    // Somebody who may design saved it like this.
    let right = Right::Allowed(Because::ServerMade);
    pages::create_in(conn, page.with_new_ids(), right).await
}

pub async fn delete_in(
    conn: &mut SqliteConnection,
    site: &str,
    template: &str,
) -> Result<(), DbError> {
    let gone = sqlx::query("DELETE FROM page_templates WHERE id = ? AND site_id = ?")
        .bind(template)
        .bind(site)
        .execute(conn)
        .await?;
    match gone.rows_affected() {
        0 => Err(DbError::NotFound),
        _ => Ok(()),
    }
}
