//! Published content: the only reads the public API and `gesso publish` use.
//!
//! Every query here is scoped to published rows: pages with a published
//! snapshot (`published_at IS NOT NULL`, see `0007_publish.sql`) and items with
//! `status = 'published'`. Drafts never leave this module.
//!
//! Item listing with filters is the one dynamic query. Its SQL text is built
//! only from static fragments chosen by enums; every caller value, including
//! the JSON path of the filtered field, is a bound parameter. Field keys are
//! validated again here as defence in depth.

use crate::changes::SaveError;
use crate::revisions::{self, Clash};
use crate::{map_db_err, now_ms, parse_object, DbError};
use gesso_core::content::{validate_field_key, validate_slug, FieldType};
use serde_json::{Map, Value};
use sqlx::{QueryBuilder, Row, Sqlite, SqliteConnection, SqlitePool};
use std::str::FromStr;

/// Hard cap on one page of public results.
pub const MAX_PAGE_SIZE: i64 = 100;
/// Most filters one list query may carry.
pub const MAX_FILTERS: usize = 8;
/// Most bytes in one filter value.
pub const MAX_FILTER_VALUE_LEN: usize = 256;

/// A page's published snapshot.
#[derive(Debug, Clone, PartialEq)]
pub struct PublishedPage {
    pub id: String,
    pub site_id: String,
    pub slug: String,
    pub title: String,
    /// Layout tree as stored (a JSON object). Kept raw so editor props
    /// (`props`, `content`) and core fields (`text`, `binding`) both reach
    /// the renderer.
    pub tree: Value,
    pub seo: Map<String, Value>,
    pub published_at: i64,
}

/// Listing row without the tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublishedPageSummary {
    pub slug: String,
    pub title: String,
    pub published_at: i64,
}

/// A published item. No status, no collection id: only what is public.
#[derive(Debug, Clone, PartialEq)]
pub struct PublishedItem {
    pub id: String,
    pub slug: String,
    pub data: Map<String, Value>,
    pub updated_at: i64,
}

/// One field in the public schema of a collection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaField {
    pub key: String,
    pub name: String,
    pub field_type: FieldType,
    pub required: bool,
}

/// A collection and its fields, ordered by position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaCollection {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub fields: Vec<SchemaField>,
}

/// A published page as stored. Publishing compares this text to find the pages
/// that changed, and parses only those.
#[derive(Debug, Clone)]
pub struct PublishedRow {
    pub id: String,
    pub site_id: String,
    pub slug: String,
    pub title: String,
    pub tree_json: String,
    pub seo_json: String,
    pub published_at: i64,
}

impl PublishedRow {
    pub fn parse(&self) -> Result<PublishedPage, DbError> {
        to_published(self.clone())
    }
}

fn to_published(row: PublishedRow) -> Result<PublishedPage, DbError> {
    Ok(PublishedPage {
        id: row.id,
        site_id: row.site_id,
        slug: row.slug,
        title: row.title,
        tree: match serde_json::from_str(&row.tree_json)? {
            tree @ Value::Object(_) => tree,
            _ => return Err(DbError::NotAnObject("published_tree_json")),
        },
        seo: parse_object(&row.seo_json, "published_seo_json")?,
        published_at: row.published_at,
    })
}

/// Snapshot the page's current draft as its published version.
///
/// One `UPDATE` copies slug, title, tree and seo, so a concurrent edit cannot
/// produce a half-published page. Fails with [`DbError::Conflict`] if another
/// published page of the same site already uses the slug.
pub async fn publish_page(pool: &SqlitePool, page_id: &str) -> Result<PublishedPage, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let page = publish_page_in(&mut tx, page_id, Approval::Required).await?;
    crate::schedules::cancel_in(&mut tx, page_id).await?;
    tx.commit().await?;
    Ok(page)
}

/// Refuse to go on unless the draft is still at `seen`: nothing goes live that
/// the person who pressed Publish has not had on screen.
pub async fn check_seen(
    conn: &mut SqliteConnection,
    page_id: &str,
    seen: i64,
) -> Result<(), SaveError> {
    let head = revisions::head_in(conn, page_id).await?;
    if head.revision == seen {
        return Ok(());
    }
    Err(SaveError::Clash(Clash {
        overlaps: Vec::new(),
        by: head.name,
        by_user: head.user,
    }))
}

/// Whether a publish has to satisfy the approval rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Approval {
    Required,
    /// An owner skipped the rules. The caller records who and why.
    Bypassed,
}

/// [`publish_page`] in the caller's transaction, without touching schedules.
pub async fn publish_page_in(
    conn: &mut SqliteConnection,
    page_id: &str,
    approval: Approval,
) -> Result<PublishedPage, DbError> {
    if approval == Approval::Required {
        crate::approvals::check(conn, page_id).await?;
    }
    // Reserve both published paths and redirect sources in the same transaction
    // as the snapshot, including pages created after an alias was saved.
    let collision:bool=sqlx::query_scalar(
        "WITH incoming AS (
          SELECT id,site_id,slug,seo_json FROM pages WHERE id=?
        ), paths AS (
          SELECT slug AS path FROM incoming UNION ALL
          SELECT value FROM incoming,json_each(incoming.seo_json,'$.gesso_redirects')
        ), others AS (
          SELECT p.published_slug,p.published_seo_json FROM pages p JOIN incoming i
          ON p.site_id=i.site_id WHERE p.id<>i.id AND p.published_at IS NOT NULL
        )
        SELECT EXISTS(SELECT path FROM paths GROUP BY path HAVING count(*)>1)
          OR EXISTS(SELECT published_slug FROM others WHERE published_slug IN (SELECT path FROM paths))
          OR EXISTS(SELECT 1 FROM others,json_each(others.published_seo_json,'$.gesso_redirects')
                    WHERE value IN (SELECT path FROM paths))")
        .bind(page_id).fetch_one(&mut *conn).await?;
    if collision {
        return Err(DbError::Conflict);
    }
    let prior = sqlx::query!(
        r#"SELECT published_slug FROM pages WHERE id = ? AND deleted_at IS NULL"#,
        page_id
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(DbError::NotFound)?;
    let now = now_ms();
    let row = sqlx::query_as!(
        PublishedRow,
        r#"
        UPDATE pages
        SET published_slug = slug, published_title = title,
            published_tree_json = tree_json, published_seo_json = seo_json,
            published_at = ?
        WHERE id = ? AND deleted_at IS NULL
        RETURNING id AS "id!", site_id AS "site_id!", published_slug AS "slug!",
                  published_title AS "title!", published_tree_json AS "tree_json!",
                  published_seo_json AS "seo_json!", published_at AS "published_at!"
        "#,
        now,
        page_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    let page = to_published(row.ok_or(DbError::NotFound)?)?;
    if let Some(from) = prior.published_slug {
        if from != page.slug {
            crate::redirects::upsert_in(conn, &page.site_id, &from, &page.slug, page_id).await?;
        }
    }
    crate::redirects::claim_slug_in(conn, &page.site_id, &page.slug).await?;
    crate::approvals::settle(conn, page_id).await?;
    Ok(page)
}

/// Remove the published snapshot. The draft is untouched.
pub async fn unpublish_page(pool: &SqlitePool, page_id: &str) -> Result<(), DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    unpublish_page_in(&mut tx, page_id).await?;
    tx.commit().await?;
    Ok(())
}

/// [`unpublish_page`] in the caller's transaction. Returns the schedule this
/// cancelled, so that the person who set it can be told.
pub async fn unpublish_page_in(
    conn: &mut SqliteConnection,
    page_id: &str,
) -> Result<Option<crate::schedules::Cancelled>, DbError> {
    let res = sqlx::query!(
        r#"
        UPDATE pages
        SET published_slug = NULL, published_title = NULL, published_tree_json = NULL,
            published_seo_json = NULL, published_at = NULL
        WHERE id = ?
        "#,
        page_id
    )
    .execute(&mut *conn)
    .await?;
    if res.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    crate::schedules::cancel_in(conn, page_id).await
}

/// When this page was published, or `None` if it is missing or still a draft.
pub async fn page_published_at(pool: &SqlitePool, page_id: &str) -> Result<Option<i64>, DbError> {
    let row = sqlx::query!(
        r#"SELECT published_at FROM pages WHERE id = ? AND deleted_at IS NULL"#,
        page_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|r| r.published_at))
}

/// Live published slug for this page, if it has a snapshot.
pub async fn page_published_slug(
    pool: &SqlitePool,
    page_id: &str,
) -> Result<Option<String>, DbError> {
    let row = sqlx::query!(
        r#"SELECT published_slug FROM pages WHERE id = ? AND deleted_at IS NULL"#,
        page_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.and_then(|r| r.published_slug))
}

/// Whether any page of any site is published.
pub async fn any(pool: &SqlitePool) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar!(
        r#"SELECT EXISTS(SELECT 1 FROM pages WHERE published_at IS NOT NULL
               AND deleted_at IS NULL) AS "any!: bool""#
    )
    .fetch_one(pool)
    .await?)
}

/// Every published page of a site, ordered by slug, for `gesso publish`.
pub async fn list_rows(pool: &SqlitePool, site_id: &str) -> Result<Vec<PublishedRow>, DbError> {
    Ok(sqlx::query_as!(
        PublishedRow,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", published_slug AS "slug!",
               published_title AS "title!", published_tree_json AS "tree_json!",
               published_seo_json AS "seo_json!", published_at AS "published_at!"
        FROM pages
        WHERE site_id = ? AND published_at IS NOT NULL AND deleted_at IS NULL
        ORDER BY published_slug ASC, id ASC
        "#,
        site_id
    )
    .fetch_all(pool)
    .await?)
}

/// One published page by its published slug (`""` is the home page).
pub async fn page_by_slug(
    pool: &SqlitePool,
    site_id: &str,
    slug: &str,
) -> Result<Option<PublishedPage>, DbError> {
    let row = sqlx::query_as!(
        PublishedRow,
        r#"
        SELECT id AS "id!", site_id AS "site_id!", published_slug AS "slug!",
               published_title AS "title!", published_tree_json AS "tree_json!",
               published_seo_json AS "seo_json!", published_at AS "published_at!"
        FROM pages
        WHERE site_id = ? AND published_slug = ? AND published_at IS NOT NULL AND deleted_at IS NULL
        "#,
        site_id,
        slug
    )
    .fetch_optional(pool)
    .await?;
    row.map(to_published).transpose()
}

/// The published version of one page, whatever its address is.
pub async fn page_in(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<Option<PublishedPage>, DbError> {
    let row: Option<(String, String, String, String, String, i64)> = sqlx::query_as(
        "SELECT site_id, published_slug, published_title, published_tree_json, published_seo_json, published_at
         FROM pages WHERE id = ? AND published_at IS NOT NULL AND deleted_at IS NULL",
    )
    .bind(id)
    .fetch_optional(conn)
    .await?;
    row.map(
        |(site_id, slug, title, tree_json, seo_json, published_at)| {
            to_published(PublishedRow {
                id: id.to_owned(),
                site_id,
                slug,
                title,
                tree_json,
                seo_json,
                published_at,
            })
        },
    )
    .transpose()
}

/// Published pages after `after_slug`, ordered by slug. `limit` is capped at
/// [`MAX_PAGE_SIZE`]; ask for one more than you show to detect a next page.
pub async fn list_page_summaries(
    pool: &SqlitePool,
    site_id: &str,
    after_slug: Option<&str>,
    limit: i64,
) -> Result<Vec<PublishedPageSummary>, DbError> {
    let limit = limit.clamp(1, MAX_PAGE_SIZE + 1);
    // Separate queries keep `published_slug > ?` sargable, so a cursor seeks
    // the index instead of reading every earlier page. The home page's slug is
    // "", so the first page cannot use a "" cursor.
    let rows = match after_slug {
        Some(after_slug) => {
            sqlx::query_as!(
                PublishedPageSummary,
                r#"
                SELECT published_slug AS "slug!", published_title AS "title!",
                       published_at AS "published_at!"
                FROM pages
                WHERE site_id = ? AND published_at IS NOT NULL AND deleted_at IS NULL AND published_slug > ?
                ORDER BY published_slug ASC
                LIMIT ?
                "#,
                site_id,
                after_slug,
                limit
            )
            .fetch_all(pool)
            .await?
        }
        None => {
            sqlx::query_as!(
                PublishedPageSummary,
                r#"
                SELECT published_slug AS "slug!", published_title AS "title!",
                       published_at AS "published_at!"
                FROM pages
                WHERE site_id = ? AND published_at IS NOT NULL AND deleted_at IS NULL
                ORDER BY published_slug ASC
                LIMIT ?
                "#,
                site_id,
                limit
            )
            .fetch_all(pool)
            .await?
        }
    };
    Ok(rows)
}

/// Collections and fields of a site in one query, ordered by collection slug
/// then field position. Field definitions are schema, not content: they are
/// public so clients can build queries.
pub async fn site_schema(
    pool: &SqlitePool,
    site_id: &str,
) -> Result<Vec<SchemaCollection>, DbError> {
    let rows = sqlx::query!(
        r#"
        SELECT c.id AS "cid!", c.slug AS "cslug!", c.name AS "cname!",
               f.key AS "key?", f.name AS "fname?", f.type AS "ftype?", f.required AS "required?"
        FROM collections c
        LEFT JOIN fields f ON f.collection_id = c.id
        WHERE c.site_id = ?
        ORDER BY c.slug ASC, c.id ASC, f.position ASC, f.id ASC
        "#,
        site_id
    )
    .fetch_all(pool)
    .await?;
    let mut out: Vec<SchemaCollection> = Vec::new();
    for row in rows {
        if out.last().is_none_or(|c| c.id != row.cid) {
            out.push(SchemaCollection {
                id: row.cid.clone(),
                slug: row.cslug.clone(),
                name: row.cname.clone(),
                fields: Vec::new(),
            });
        }
        if let (Some(key), Some(name), Some(ftype), Some(required)) =
            (row.key, row.fname, row.ftype, row.required)
        {
            let field_type = FieldType::from_str(&ftype)?;
            if let Some(c) = out.last_mut() {
                c.fields.push(SchemaField {
                    key,
                    name,
                    field_type,
                    required: required != 0,
                });
            }
        }
    }
    Ok(out)
}

/// All published items of one collection, ordered by slug, at most `cap`.
/// Used to expand collection-list nodes at publish time (one query per
/// referenced collection, never per item).
pub async fn all_items(
    pool: &SqlitePool,
    collection_id: &str,
    cap: i64,
) -> Result<Vec<PublishedItem>, DbError> {
    let cap = cap.max(0);
    let rows = sqlx::query!(
        r#"
        SELECT id AS "id!", slug AS "slug!", data_json AS "data_json!", updated_at AS "updated_at!"
        FROM items
        WHERE collection_id = ? AND status = 'published'
        ORDER BY slug ASC
        LIMIT ?
        "#,
        collection_id,
        cap
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(|r| {
            Ok(PublishedItem {
                id: r.id,
                slug: r.slug,
                data: parse_object(&r.data_json, "data_json")?,
                updated_at: r.updated_at,
            })
        })
        .collect()
}

/// One published item by slug.
pub async fn item_by_slug(
    pool: &SqlitePool,
    collection_id: &str,
    slug: &str,
) -> Result<Option<PublishedItem>, DbError> {
    let row = sqlx::query!(
        r#"
        SELECT id AS "id!", slug AS "slug!", data_json AS "data_json!", updated_at AS "updated_at!"
        FROM items
        WHERE collection_id = ? AND slug = ? AND status = 'published'
        "#,
        collection_id,
        slug
    )
    .fetch_optional(pool)
    .await?;
    row.map(|r| {
        Ok(PublishedItem {
            id: r.id,
            slug: r.slug,
            data: parse_object(&r.data_json, "data_json")?,
            updated_at: r.updated_at,
        })
    })
    .transpose()
}

/// Comparison in an item filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterOp {
    Eq,
    Ne,
    Lt,
    Lte,
    Gt,
    Gte,
    /// Case-insensitive substring (text fields only).
    Contains,
}

impl FilterOp {
    /// Static SQL for `<lhs> OP ?`. Never built from input.
    fn sql(self) -> &'static str {
        match self {
            Self::Eq => " = ",
            Self::Ne => " IS NOT ",
            Self::Lt => " < ",
            Self::Lte => " <= ",
            Self::Gt => " > ",
            Self::Gte => " >= ",
            Self::Contains => "",
        }
    }
}

/// A typed filter operand.
#[derive(Debug, Clone, PartialEq)]
pub enum FilterValue {
    Text(String),
    Number(f64),
    Bool(bool),
}

/// `data[field] OP value`. Callers check `field` against the collection schema.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemFilter {
    pub field: String,
    pub op: FilterOp,
    pub value: FilterValue,
}

/// Sort orders. Keyset pagination uses the same columns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ItemSort {
    #[default]
    SlugAsc,
    SlugDesc,
    UpdatedAsc,
    UpdatedDesc,
}

/// Position after which a page starts: the last row of the previous page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemCursor {
    pub slug: String,
    pub updated_at: i64,
}

/// One page of published items.
#[derive(Debug, Clone, Default)]
pub struct ItemQuery {
    pub filters: Vec<ItemFilter>,
    pub sort: ItemSort,
    pub after: Option<ItemCursor>,
    /// Rows to fetch, clamped to `1..=MAX_PAGE_SIZE + 1` (the extra row tells
    /// the caller whether there is a next page).
    pub limit: i64,
}

/// Published items of one collection matching `query`.
pub async fn list_items(
    pool: &SqlitePool,
    collection_id: &str,
    query: &ItemQuery,
) -> Result<Vec<PublishedItem>, DbError> {
    let mut qb = build_list_query(collection_id, query)?;
    let rows = qb.build().fetch_all(pool).await.map_err(map_db_err)?;
    rows.into_iter()
        .map(|row| {
            let data_json: String = row.try_get("data_json")?;
            Ok(PublishedItem {
                id: row.try_get("id")?,
                slug: row.try_get("slug")?,
                data: parse_object(&data_json, "data_json")?,
                updated_at: row.try_get("updated_at")?,
            })
        })
        .collect()
}

fn build_list_query(
    collection_id: &str,
    query: &ItemQuery,
) -> Result<QueryBuilder<Sqlite>, DbError> {
    if query.filters.len() > MAX_FILTERS {
        return Err(DbError::Validation(
            gesso_core::content::ValidationError::TooLong("filters"),
        ));
    }
    let mut qb = QueryBuilder::<Sqlite>::new(
        "SELECT id, slug, data_json, updated_at FROM items WHERE status = 'published' AND collection_id = ",
    );
    qb.push_bind(collection_id);
    for f in &query.filters {
        validate_field_key(&f.field)?;
        if let FilterValue::Text(s) = &f.value {
            if s.len() > MAX_FILTER_VALUE_LEN {
                return Err(DbError::Validation(
                    gesso_core::content::ValidationError::TooLong("filter"),
                ));
            }
        }
        // Path is bound, not interpolated: `$."key"`.
        let path = format!("$.\"{}\"", f.field);
        qb.push(" AND ");
        if f.op == FilterOp::Contains {
            let FilterValue::Text(needle) = &f.value else {
                return Err(DbError::Validation(
                    gesso_core::content::ValidationError::ItemData("contains needs text"),
                ));
            };
            qb.push("instr(lower(json_extract(data_json, ");
            qb.push_bind(path);
            qb.push(")), lower(");
            qb.push_bind(needle.as_str());
            qb.push(")) > 0");
            continue;
        }
        qb.push("json_extract(data_json, ");
        qb.push_bind(path);
        qb.push(")");
        qb.push(f.op.sql());
        match &f.value {
            FilterValue::Text(s) => qb.push_bind(s.as_str()),
            FilterValue::Number(n) => qb.push_bind(*n),
            // JSON true/false extract as 1/0.
            FilterValue::Bool(b) => qb.push_bind(i64::from(*b)),
        };
    }
    if let Some(after) = &query.after {
        validate_slug(&after.slug, false)?;
        match query.sort {
            ItemSort::SlugAsc => {
                qb.push(" AND slug > ").push_bind(after.slug.as_str());
            }
            ItemSort::SlugDesc => {
                qb.push(" AND slug < ").push_bind(after.slug.as_str());
            }
            ItemSort::UpdatedAsc => {
                qb.push(" AND (updated_at > ")
                    .push_bind(after.updated_at)
                    .push(" OR (updated_at = ")
                    .push_bind(after.updated_at)
                    .push(" AND slug > ")
                    .push_bind(after.slug.as_str())
                    .push("))");
            }
            ItemSort::UpdatedDesc => {
                qb.push(" AND (updated_at < ")
                    .push_bind(after.updated_at)
                    .push(" OR (updated_at = ")
                    .push_bind(after.updated_at)
                    .push(" AND slug < ")
                    .push_bind(after.slug.as_str())
                    .push("))");
            }
        }
    }
    qb.push(match query.sort {
        ItemSort::SlugAsc => " ORDER BY slug ASC",
        ItemSort::SlugDesc => " ORDER BY slug DESC",
        ItemSort::UpdatedAsc => " ORDER BY updated_at ASC, slug ASC",
        ItemSort::UpdatedDesc => " ORDER BY updated_at DESC, slug DESC",
    });
    qb.push(" LIMIT ")
        .push_bind(query.limit.clamp(1, MAX_PAGE_SIZE + 1));
    Ok(qb)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collections::{self, create_field};
    use crate::pages::{self, sample_tree};
    use crate::{items, sites, test_pool};
    use gesso_core::content::{new_id, Collection, Field, Item, ItemStatus, Page, Site};
    use serde_json::json;

    async fn seed(pool: &SqlitePool) -> (Site, Collection) {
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
        let c = collections::create(
            pool,
            Collection {
                id: new_id(),
                site_id: site.id.clone(),
                name: "Posts".into(),
                slug: "posts".into(),
            },
        )
        .await
        .unwrap();
        for (i, (key, ty)) in [
            ("title", FieldType::Text),
            ("rank", FieldType::Number),
            ("live", FieldType::Bool),
        ]
        .into_iter()
        .enumerate()
        {
            create_field(
                pool,
                Field {
                    id: new_id(),
                    collection_id: c.id.clone(),
                    name: key.into(),
                    key: key.into(),
                    field_type: ty,
                    required: false,
                    position: i as i64,
                },
            )
            .await
            .unwrap();
        }
        (site, c)
    }

    async fn item(pool: &SqlitePool, c: &Collection, slug: &str, rank: i64, status: ItemStatus) {
        let mut data = Map::new();
        data.insert("title".into(), json!(format!("Post {slug}")));
        data.insert("rank".into(), json!(rank));
        data.insert("live".into(), json!(rank % 2 == 0));
        items::create(
            pool,
            Item {
                id: new_id(),
                collection_id: c.id.clone(),
                slug: slug.into(),
                data,
                status,
                updated_at: 0,
            },
        )
        .await
        .unwrap();
    }

    fn slugs(items: &[PublishedItem]) -> Vec<&str> {
        items.iter().map(|i| i.slug.as_str()).collect()
    }

    #[tokio::test]
    async fn drafts_are_never_listed() {
        let pool = test_pool().await;
        let (_, c) = seed(&pool).await;
        item(&pool, &c, "a", 1, ItemStatus::Published).await;
        item(&pool, &c, "b", 2, ItemStatus::Draft).await;
        item(&pool, &c, "c", 3, ItemStatus::Published).await;
        let q = ItemQuery {
            limit: 50,
            ..ItemQuery::default()
        };
        assert_eq!(
            slugs(&list_items(&pool, &c.id, &q).await.unwrap()),
            ["a", "c"]
        );
        assert_eq!(
            slugs(&all_items(&pool, &c.id, 100).await.unwrap()),
            ["a", "c"]
        );
        assert!(item_by_slug(&pool, &c.id, "b").await.unwrap().is_none());
        // A cursor or filter that points straight at the draft still skips it.
        let q = ItemQuery {
            after: Some(ItemCursor {
                slug: "a".into(),
                updated_at: 0,
            }),
            filters: vec![ItemFilter {
                field: "rank".into(),
                op: FilterOp::Eq,
                value: FilterValue::Number(2.0),
            }],
            limit: 50,
            ..ItemQuery::default()
        };
        assert!(list_items(&pool, &c.id, &q).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn filters_sort_and_keyset_pages() {
        let pool = test_pool().await;
        let (_, c) = seed(&pool).await;
        for (i, s) in ["a", "b", "c", "d", "e"].iter().enumerate() {
            item(&pool, &c, s, i as i64, ItemStatus::Published).await;
        }
        let q = ItemQuery {
            filters: vec![ItemFilter {
                field: "rank".into(),
                op: FilterOp::Gte,
                value: FilterValue::Number(2.0),
            }],
            sort: ItemSort::SlugDesc,
            after: None,
            limit: 2,
        };
        let page = list_items(&pool, &c.id, &q).await.unwrap();
        assert_eq!(slugs(&page), ["e", "d"]);
        let q2 = ItemQuery {
            after: Some(ItemCursor {
                slug: "d".into(),
                updated_at: page[1].updated_at,
            }),
            ..q.clone()
        };
        assert_eq!(slugs(&list_items(&pool, &c.id, &q2).await.unwrap()), ["c"]);

        let q = ItemQuery {
            filters: vec![
                ItemFilter {
                    field: "title".into(),
                    op: FilterOp::Contains,
                    value: FilterValue::Text("POST B".into()),
                },
                ItemFilter {
                    field: "live".into(),
                    op: FilterOp::Eq,
                    value: FilterValue::Bool(false),
                },
            ],
            limit: 10,
            ..ItemQuery::default()
        };
        assert_eq!(slugs(&list_items(&pool, &c.id, &q).await.unwrap()), ["b"]);
    }

    #[tokio::test]
    async fn filter_values_and_keys_are_not_sql() {
        let pool = test_pool().await;
        let (_, c) = seed(&pool).await;
        item(&pool, &c, "a", 1, ItemStatus::Published).await;
        item(&pool, &c, "b", 2, ItemStatus::Draft).await;
        let q = ItemQuery {
            filters: vec![ItemFilter {
                field: "title".into(),
                op: FilterOp::Eq,
                value: FilterValue::Text("x' OR status = 'draft' --".into()),
            }],
            limit: 10,
            ..ItemQuery::default()
        };
        assert!(list_items(&pool, &c.id, &q).await.unwrap().is_empty());
        let q = ItemQuery {
            filters: vec![ItemFilter {
                field: "title\") OR 1=1 --".into(),
                op: FilterOp::Eq,
                value: FilterValue::Text("x".into()),
            }],
            limit: 10,
            ..ItemQuery::default()
        };
        assert!(matches!(
            list_items(&pool, &c.id, &q).await,
            Err(DbError::Validation(_))
        ));
        let q = ItemQuery {
            after: Some(ItemCursor {
                slug: "' OR 1=1".into(),
                updated_at: 0,
            }),
            limit: 10,
            ..ItemQuery::default()
        };
        assert!(list_items(&pool, &c.id, &q).await.is_err());
    }

    #[tokio::test]
    async fn publishing_snapshots_the_draft() {
        let pool = test_pool().await;
        let (site, _) = seed(&pool).await;
        let page = pages::create(
            &pool,
            Page {
                id: new_id(),
                site_id: site.id.clone(),
                slug: "about".into(),
                title: "About".into(),
                tree: sample_tree(),
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        assert!(list_rows(&pool, &site.id).await.unwrap().is_empty());
        publish_page(&pool, &page.id).await.unwrap();

        let mut draft = page.clone();
        draft.title = "Secret draft title".into();
        draft.slug = "renamed".into();
        pages::update(&pool, &draft).await.unwrap();

        let live = page_by_slug(&pool, &site.id, "about")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(live.title, "About");
        assert!(page_by_slug(&pool, &site.id, "renamed")
            .await
            .unwrap()
            .is_none());
        let summaries = list_page_summaries(&pool, &site.id, None, 10)
            .await
            .unwrap();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].title, "About");

        unpublish_page(&pool, &page.id).await.unwrap();
        assert!(list_rows(&pool, &site.id).await.unwrap().is_empty());
        assert!(matches!(
            unpublish_page(&pool, &new_id()).await,
            Err(DbError::NotFound)
        ));
    }

    #[tokio::test]
    async fn published_slugs_stay_unique() {
        let pool = test_pool().await;
        let (site, _) = seed(&pool).await;
        let mk = |slug: &str| Page {
            id: new_id(),
            site_id: site.id.clone(),
            slug: slug.into(),
            title: "T".into(),
            tree: sample_tree(),
            seo: Map::new(),
            updated_at: 0,
        };
        let a = pages::create(&pool, mk("about")).await.unwrap();
        publish_page(&pool, &a.id).await.unwrap();
        let mut moved = a.clone();
        moved.slug = "old".into();
        pages::update(&pool, &moved).await.unwrap();
        let b = pages::create(&pool, mk("about")).await.unwrap();
        assert!(matches!(
            publish_page(&pool, &b.id).await,
            Err(DbError::Conflict)
        ));
    }

    #[tokio::test]
    async fn every_sort_order_is_served_by_an_index() {
        let pool = test_pool().await;
        let (_, c) = seed(&pool).await;
        for (i, s) in ["a", "b", "c"].iter().enumerate() {
            item(&pool, &c, s, i as i64, ItemStatus::Published).await;
        }
        for sort in [
            ItemSort::SlugAsc,
            ItemSort::SlugDesc,
            ItemSort::UpdatedAsc,
            ItemSort::UpdatedDesc,
        ] {
            for after in [
                None,
                Some(ItemCursor {
                    slug: "b".into(),
                    updated_at: 5,
                }),
            ] {
                let q = ItemQuery {
                    sort,
                    after: after.clone(),
                    limit: 101,
                    ..ItemQuery::default()
                };
                let sql = build_list_query(&c.id, &q).unwrap().into_string();
                let explain = format!("EXPLAIN QUERY PLAN {sql}");
                // The builder's own SQL (static fragments only), prefixed.
                let mut query = sqlx::query(sqlx::AssertSqlSafe(explain)).bind(&c.id);
                if let Some(a) = &after {
                    if matches!(sort, ItemSort::UpdatedAsc | ItemSort::UpdatedDesc) {
                        query = query.bind(a.updated_at).bind(a.updated_at);
                    }
                    query = query.bind(&a.slug);
                }
                let rows = query.bind(101_i64).fetch_all(&pool).await.unwrap();
                let plan: Vec<String> = rows
                    .iter()
                    .map(|r| r.try_get::<String, _>("detail").unwrap())
                    .collect();
                let plan = plan.join(" | ");
                let want = match sort {
                    ItemSort::SlugAsc | ItemSort::SlugDesc => "items_collection_status_slug_idx",
                    _ => "items_collection_status_updated_idx",
                };
                assert!(plan.contains(want), "{sort:?} {after:?}: {plan}");
                assert!(!plan.contains("TEMP B-TREE"), "{sort:?} {after:?}: {plan}");
            }
        }
    }

    #[tokio::test]
    async fn schema_lists_collections_with_fields_in_order() {
        let pool = test_pool().await;
        let (site, _) = seed(&pool).await;
        collections::create(
            &pool,
            Collection {
                id: new_id(),
                site_id: site.id.clone(),
                name: "Empty".into(),
                slug: "empty".into(),
            },
        )
        .await
        .unwrap();
        let schema = site_schema(&pool, &site.id).await.unwrap();
        assert_eq!(schema.len(), 2);
        assert_eq!(schema[0].slug, "empty");
        assert!(schema[0].fields.is_empty());
        let keys: Vec<_> = schema[1].fields.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(keys, ["title", "rank", "live"]);
    }
}
