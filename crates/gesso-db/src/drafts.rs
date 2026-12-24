//! A whole site as it would be if every draft went live now, in the shapes a
//! build reads. For people who may see drafts, never for visitors. The shared
//! parts of a page stand in it as drafts too.

use crate::published::{LiveRow, PublishedRow};
use crate::{parts, DbError};
use futures_util::stream::BoxStream;
use gesso_core::content::{Target, TargetKind};
use sqlx::{SqliteConnection, SqlitePool};

#[derive(sqlx::FromRow)]
struct Row {
    collection: Option<String>,
    id: String,
    site_id: String,
    slug: String,
    title: String,
    tree_json: String,
    seo_json: String,
    updated_at: i64,
}

impl Row {
    fn parts(self) -> (Option<String>, PublishedRow) {
        let row = PublishedRow {
            id: self.id,
            site_id: self.site_id,
            slug: self.slug,
            title: self.title,
            tree_json: self.tree_json,
            seo_json: self.seo_json,
            published_at: self.updated_at,
        };
        (self.collection, row)
    }
}

/// The draft of every page, by address. Not those in the trash.
pub async fn page_rows(pool: &SqlitePool, site_id: &str) -> Result<Vec<PublishedRow>, DbError> {
    let mut conn = pool.acquire().await?;
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT NULL AS collection, id, site_id, slug, title, tree_json, seo_json, updated_at
         FROM pages WHERE site_id = ? AND page_kind = 'page' AND deleted_at IS NULL
         ORDER BY slug, id",
    )
    .bind(site_id)
    .fetch_all(&mut *conn)
    .await?;
    let mut rows: Vec<PublishedRow> = rows.into_iter().map(|row| row.parts().1).collect();
    parts::place_in(&mut conn, site_id, rows.iter_mut(), parts::Version::Draft).await?;
    Ok(rows)
}

/// The draft of every template in use, with the id of its collection.
pub async fn template_rows(
    pool: &SqlitePool,
    site_id: &str,
) -> Result<Vec<(String, PublishedRow)>, DbError> {
    let mut conn = pool.acquire().await?;
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT c.id AS collection, p.id, p.site_id, p.slug, p.title, p.tree_json, p.seo_json,
                p.updated_at
         FROM collections c JOIN pages p ON p.id = c.template_page_id
         WHERE c.site_id = ? AND p.deleted_at IS NULL ORDER BY c.id",
    )
    .bind(site_id)
    .fetch_all(&mut *conn)
    .await?;
    let rows = rows.into_iter().map(Row::parts);
    let mut rows: Vec<(String, PublishedRow)> = rows
        .filter_map(|(collection, row)| Some((collection?, row)))
        .collect();
    let each = rows.iter_mut().map(|(_, row)| row);
    parts::place_in(&mut conn, site_id, each, parts::Version::Draft).await?;
    Ok(rows)
}

/// The draft of every item of a collection, by slug, with the date it has or
/// would have.
pub fn item_rows<'c>(
    conn: &'c mut SqliteConnection,
    collection_id: &'c str,
) -> BoxStream<'c, Result<LiveRow, sqlx::Error>> {
    sqlx::query_as(
        "SELECT i.id, i.slug AS published_slug, i.data_json AS published_data_json,
                i.seo_json AS published_seo_json, i.updated_at AS published_at,
                coalesce(unixepoch(json_extract(i.seo_json, '$.published_at')) * 1000,
                         i.first_published_at, i.updated_at) AS first_published_at,
                i.position, coalesce(u.display_name, u.name) AS author
         FROM items i LEFT JOIN users u ON u.id = i.created_by
         WHERE i.collection_id = ? AND i.deleted_at IS NULL ORDER BY i.slug",
    )
    .bind(collection_id)
    .fetch(conn)
}

/// The page or item whose draft is at `path`, without the outer slashes. A page
/// comes before an item, as on the site.
pub async fn at(
    conn: &mut SqliteConnection,
    site_id: &str,
    path: &str,
) -> Result<Option<Target>, DbError> {
    let page: Option<String> = sqlx::query_scalar(
        "SELECT id FROM pages WHERE site_id = ? AND slug = ? AND page_kind = 'page'
         AND deleted_at IS NULL",
    )
    .bind(site_id)
    .bind(path)
    .fetch_optional(&mut *conn)
    .await?;
    let found = page.map(|id| (TargetKind::Page, id));
    let found = match (found, path.rsplit_once('/')) {
        (None, Some((route, slug))) => sqlx::query_scalar(
            "SELECT i.id FROM collections c JOIN items i ON i.collection_id = c.id
             WHERE c.site_id = ? AND c.route = ? AND i.slug = ? AND i.deleted_at IS NULL",
        )
        .bind(site_id)
        .bind(route)
        .bind(slug)
        .fetch_optional(conn)
        .await?
        .map(|id| (TargetKind::Item, id)),
        (found, _) => found,
    };
    Ok(found.map(|(kind, id)| Target { kind, id }))
}

/// Address of the front page, or of the first page while there is none.
pub async fn front(conn: &mut SqliteConnection, site_id: &str) -> Result<Option<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT slug FROM pages WHERE site_id = ? AND page_kind = 'page' AND deleted_at IS NULL
         ORDER BY slug LIMIT 1",
    )
    .bind(site_id)
    .fetch_optional(conn)
    .await?)
}

/// Where the draft would be on the site, without the outer slashes. `None` for
/// what has no page of its own and what is in the trash.
pub async fn path_of(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<String>, DbError> {
    let sql = match target.kind {
        TargetKind::Page => {
            "SELECT slug FROM pages WHERE id = ? AND page_kind = 'page' AND deleted_at IS NULL"
        }
        TargetKind::Item => {
            "SELECT c.route || '/' || i.slug FROM items i JOIN collections c ON c.id = i.collection_id
             WHERE i.id = ? AND i.deleted_at IS NULL AND c.route IS NOT NULL"
        }
    };
    Ok(sqlx::query_scalar(sql)
        .bind(&target.id)
        .fetch_optional(conn)
        .await?)
}
