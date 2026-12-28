//! A whole site as it would be if every draft went live now, in the shapes a
//! build reads. For people who may see drafts, never for visitors. The shared
//! parts of a page stand in it as drafts too.

use crate::published::{self, LiveRow, PublishedItem, PublishedPage, PublishedRow};
use crate::{parts, DbError};
use futures_util::stream::BoxStream;
use gesso_core::content::{Target, TargetKind};
use gesso_core::languages;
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

/// The draft of every template in use, by [`published::design_key`].
pub async fn template_rows(
    pool: &SqlitePool,
    site_id: &str,
) -> Result<Vec<(String, PublishedRow)>, DbError> {
    let mut conn = pool.acquire().await?;
    let designs = published::designs_in(&mut conn, site_id, true).await?;
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT v.value ->> 1 AS collection, p.id, p.site_id, p.slug, p.title, p.tree_json,
                p.seo_json, p.updated_at
         FROM json_each(?) v CROSS JOIN pages p ON p.id = v.value ->> 0
         WHERE p.deleted_at IS NULL ORDER BY 1",
    )
    .bind(serde_json::to_string(&designs)?)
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

/// Items as they would be once published, with the date they have or would have.
macro_rules! draft_items {
    (from $from:literal) => {
        concat!(
            "SELECT i.id, i.collection_id, i.slug AS published_slug,
                    i.data_json AS published_data_json, i.seo_json AS published_seo_json,
                    i.updated_at AS published_at,
                    coalesce(unixepoch(json_extract(i.seo_json, '$.published_at')) * 1000,
                             i.first_published_at, i.updated_at) AS first_published_at,
                    i.position, coalesce(u.display_name, u.name) AS author
             FROM ",
            $from
        )
    };
}
pub(crate) use draft_items;

/// The draft of every item of a collection, by slug.
pub fn item_rows<'c>(
    conn: &'c mut SqliteConnection,
    collection_id: &'c str,
) -> BoxStream<'c, Result<LiveRow, sqlx::Error>> {
    sqlx::query_as(concat!(
        draft_items!(from "items i LEFT JOIN users u ON u.id = i.created_by"),
        " WHERE i.collection_id = ? AND i.deleted_at IS NULL ORDER BY i.slug"
    ))
    .bind(collection_id)
    .fetch(conn)
}

/// The draft of one item in the shape of a live one, and its collection.
pub async fn item_in(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<Option<(String, PublishedItem)>, DbError> {
    let row: Option<LiveRow> = sqlx::query_as(concat!(
        draft_items!(from "items i LEFT JOIN users u ON u.id = i.created_by"),
        " WHERE i.id = ? AND i.deleted_at IS NULL"
    ))
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else { return Ok(None) };
    let of = sqlx::query_scalar("SELECT collection_id FROM items WHERE id = ?");
    let of = of.bind(id).fetch_one(conn).await?;
    Ok(Some((of, row.parse()?)))
}

/// The draft of one page in the shape of a live one, with the drafts of its
/// shared parts in place.
pub async fn page_in(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<Option<PublishedPage>, DbError> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT NULL AS collection, id, site_id, slug, title, tree_json, seo_json,
                coalesce(published_at, updated_at) AS updated_at
         FROM pages WHERE id = ? AND page_kind = 'page' AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some(row) = row else { return Ok(None) };
    let mut page = row.parts().1.parse()?;
    parts::place_one(conn, &mut page, parts::Version::Draft).await?;
    Ok(Some(page))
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
    let found = match found {
        None => sqlx::query_scalar(
            "SELECT i.id FROM json_each(?2) v
             CROSS JOIN collections c ON c.site_id = ?1 AND c.route = v.value ->> 0
             CROSS JOIN items i ON i.collection_id = c.id AND i.slug = v.value ->> 1
             WHERE i.deleted_at IS NULL ORDER BY v.key LIMIT 1",
        )
        .bind(site_id)
        .bind(serde_json::to_string(&languages::places(path))?)
        .fetch_optional(conn)
        .await?
        .map(|id| (TargetKind::Item, id)),
        found => found,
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

/// A draft with a page of its own.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Waiting {
    pub title: String,
    /// Without the outer slashes.
    pub path: String,
}

/// The drafts that visitors do not see yet, or see an older version of, the
/// last edited first.
pub async fn waiting_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    most: i64,
) -> Result<Vec<Waiting>, DbError> {
    let sql = format!(
        "WITH targets AS ({})
         SELECT t.title, coalesce(p.slug, {}) AS path FROM targets t
         LEFT JOIN pages p ON t.kind = 'page' AND p.id = t.id AND p.page_kind = 'page'
         LEFT JOIN items i ON t.kind = 'item' AND i.id = t.id
         LEFT JOIN collections c ON c.id = i.collection_id AND c.route IS NOT NULL
         WHERE t.site_id = ?1 AND t.deleted_at IS NULL AND (p.id IS NOT NULL OR c.id IS NOT NULL)
         ORDER BY t.updated_at DESC, t.id LIMIT ?2",
        crate::targets::targets(crate::standing::WAITING),
        crate::item_path!("c.route", "i.slug"),
    );
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(site_id)
        .bind(most)
        .fetch_all(conn)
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
            concat!(
                "SELECT ",
                crate::item_path!("c.route", "i.slug"),
                " FROM items i JOIN collections c ON c.id = i.collection_id
                 WHERE i.id = ? AND i.deleted_at IS NULL AND c.route IS NOT NULL"
            )
        }
    };
    Ok(sqlx::query_scalar(sql)
        .bind(&target.id)
        .fetch_optional(conn)
        .await?)
}
