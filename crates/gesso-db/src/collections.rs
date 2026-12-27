//! Collections and their fields.
//!
//! A change to the schema carries the content along: a renamed field keeps its
//! values in every draft, live version, saved version and page that shows it,
//! and a field that changes its type converts them.

use crate::addresses::InTheWay;
use crate::own_roles::Within;
use crate::pending::{self, Text};
use crate::revisions::Author;
use crate::targets::Doc;
use crate::{approvals, begin_immediate, bindings, items, menus, redirects, DbError};
use gesso_core::changes::Op;
use gesso_core::content::address;
use gesso_core::content::value::{self, Data};
use gesso_core::content::{
    Collection, Field, FieldOptions, FieldType, Item, Target, ValidationError,
};
use gesso_core::merge;
use gesso_core::reach::Reach;
use serde::Serialize;
use serde_json::json;
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::{HashMap, HashSet};
use std::str::FromStr;

/// Hard cap so a site cannot grow an unbounded collection list.
pub const MAX_PER_SITE: i64 = 100;
/// Hard cap so a collection cannot grow an unbounded field list.
pub const MAX_PER_COLLECTION: i64 = 64;
/// Most values named when a conversion would lose some.
const MAX_LOST: usize = 20;
/// Items in memory at once while all of a collection change.
const PART: i64 = 200;

macro_rules! collection {
    ($rest:literal) => {
        concat!(
            "SELECT id, site_id, name, slug, route, template_page_id, title_field,
                    singular_name, description, settings_json FROM collections ",
            $rest
        )
    };
}

#[derive(sqlx::FromRow)]
struct CollectionRow {
    id: String,
    site_id: String,
    name: String,
    slug: String,
    route: Option<String>,
    template_page_id: Option<String>,
    title_field: Option<String>,
    singular_name: String,
    description: String,
    settings_json: String,
}

fn to_collection(row: CollectionRow) -> Result<Collection, DbError> {
    Ok(Collection {
        id: row.id,
        site_id: row.site_id,
        name: row.name,
        slug: row.slug,
        route: row.route,
        template_page_id: row.template_page_id,
        title_field: row.title_field,
        singular_name: row.singular_name,
        description: row.description,
        settings: serde_json::from_str(&row.settings_json)?,
    })
}

macro_rules! field {
    ($rest:literal) => {
        concat!(
            "SELECT id, collection_id, name, key, type AS field_type, required, position, help,
                    options_json FROM fields ",
            $rest
        )
    };
}

#[derive(sqlx::FromRow)]
struct FieldRow {
    id: String,
    collection_id: String,
    name: String,
    key: String,
    field_type: String,
    required: bool,
    position: i64,
    help: String,
    options_json: String,
}

fn to_field(row: FieldRow) -> Result<Field, DbError> {
    let options: FieldOptions = serde_json::from_str(&row.options_json)?;
    Ok(Field {
        id: row.id,
        collection_id: row.collection_id,
        name: row.name,
        key: row.key,
        field_type: FieldType::from_str(&row.field_type)?,
        required: row.required,
        position: row.position,
        help: row.help,
        options,
    })
}

pub async fn create(pool: &SqlitePool, collection: Collection) -> Result<Collection, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let out = create_in(&mut tx, collection).await?;
    tx.commit().await?;
    Ok(out)
}

pub async fn create_in(
    conn: &mut SqliteConnection,
    collection: Collection,
) -> Result<Collection, DbError> {
    collection.validate()?;
    if let Some(route) = &collection.route {
        check_route(conn, &collection, route).await?;
    }
    redirects::move_feed_in(conn, &collection.site_id, None, collection.feed_route()).await?;
    sqlx::query(
        "INSERT INTO collections (id, site_id, name, slug, route, template_page_id, title_field,
                                  singular_name, description, settings_json, position)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10,
                 (SELECT iif(max(position) > 0, max(position) + 1, 0) FROM collections
                  WHERE site_id = ?2))",
    )
    .bind(&collection.id)
    .bind(&collection.site_id)
    .bind(&collection.name)
    .bind(&collection.slug)
    .bind(&collection.route)
    .bind(&collection.template_page_id)
    .bind(&collection.title_field)
    .bind(&collection.singular_name)
    .bind(&collection.description)
    .bind(serde_json::to_string(&collection.settings)?)
    .execute(conn)
    .await?;
    Ok(collection)
}

pub async fn count_in(conn: &mut SqliteConnection, site_id: &str) -> Result<i64, DbError> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM collections WHERE site_id = ?")
            .bind(site_id)
            .fetch_one(conn)
            .await?,
    )
}

/// How many items each collection of a site holds outside the trash, and how
/// many of them are live. Collections without items are left out.
pub async fn item_counts_in(
    conn: &mut SqliteConnection,
    site_id: &str,
) -> Result<HashMap<String, (i64, i64)>, DbError> {
    let rows: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT i.collection_id, count(*), sum(i.published_at IS NOT NULL)
         FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE c.site_id = ? AND i.deleted_at IS NULL GROUP BY i.collection_id",
    )
    .bind(site_id)
    .fetch_all(conn)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, n, live)| (id, (n, live)))
        .collect())
}

/// The same for a part of the site, by the ids of collections.
pub async fn counts_within(
    conn: &mut SqliteConnection,
    site_id: &str,
    reach: &Reach,
) -> Result<HashMap<String, (i64, i64)>, DbError> {
    if !reach.is_limited() {
        return item_counts_in(conn, site_id).await;
    }
    let rows: Vec<(String, i64, i64)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT i.collection_id, count(*), sum(i.published_at IS NOT NULL)
         FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE c.site_id = ? AND i.deleted_at IS NULL AND {} GROUP BY i.collection_id",
        reach.items("i")
    )))
    .bind(site_id)
    .fetch_all(conn)
    .await?;
    let counts = rows.into_iter().map(|(id, n, live)| (id, (n, live)));
    Ok(counts.collect())
}

pub async fn slugs_in(conn: &mut SqliteConnection, site_id: &str) -> Result<Vec<String>, DbError> {
    Ok(
        sqlx::query_scalar("SELECT slug FROM collections WHERE site_id = ?")
            .bind(site_id)
            .fetch_all(conn)
            .await?,
    )
}

/// Create a collection and its Title field in one transaction. Refuses a
/// create that would take the site past [`MAX_PER_SITE`].
pub async fn create_with_title(
    pool: &SqlitePool,
    collection: Collection,
    title: Field,
) -> Result<(Collection, Field), DbError> {
    create_with_fields(pool, &collection, std::slice::from_ref(&title)).await?;
    Ok((collection, title))
}

/// Create a collection with all its fields at once.
pub async fn create_with_fields(
    pool: &SqlitePool,
    collection: &Collection,
    fields: &[Field],
) -> Result<(), DbError> {
    let mut tx = begin_immediate(pool).await?;
    create_with_fields_in(&mut tx, collection, fields).await?;
    tx.commit().await?;
    Ok(())
}

/// [`create_with_fields`] in the caller's transaction.
pub async fn create_with_fields_in(
    conn: &mut SqliteConnection,
    collection: &Collection,
    fields: &[Field],
) -> Result<(), DbError> {
    if count_in(conn, &collection.site_id).await? >= MAX_PER_SITE {
        return Err(DbError::Validation(ValidationError::TooLong("collections")));
    }
    check_settings(collection, fields)?;
    create_in(conn, collection.clone()).await?;
    for field in fields {
        if field.collection_id != collection.id {
            return Err(DbError::NotFound);
        }
        create_field_in(conn, field.clone()).await?;
    }
    Ok(())
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Option<Collection>, DbError> {
    let mut conn = pool.acquire().await?;
    get_in(&mut conn, id).await
}

pub async fn get_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Collection>, DbError> {
    let row: Option<CollectionRow> = sqlx::query_as(collection!("WHERE id = ?"))
        .bind(id)
        .fetch_optional(conn)
        .await?;
    row.map(to_collection).transpose()
}

pub async fn by_slug_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    slug: &str,
) -> Result<Option<Collection>, DbError> {
    let row: Option<CollectionRow> = sqlx::query_as(collection!("WHERE site_id = ? AND slug = ?"))
        .bind(site_id)
        .bind(slug)
        .fetch_optional(conn)
        .await?;
    row.map(to_collection).transpose()
}

pub async fn list(pool: &SqlitePool, site_id: &str) -> Result<Vec<Collection>, DbError> {
    let mut conn = pool.acquire().await?;
    list_in(&mut conn, site_id).await
}

/// In the order people gave them, and by slug where nobody did.
pub async fn list_in(
    conn: &mut SqliteConnection,
    site_id: &str,
) -> Result<Vec<Collection>, DbError> {
    let rows: Vec<CollectionRow> =
        sqlx::query_as(collection!("WHERE site_id = ? ORDER BY position, slug, id"))
            .bind(site_id)
            .fetch_all(conn)
            .await?;
    rows.into_iter().map(to_collection).collect()
}

/// Put the collections of a site in this order. Every one has to be named.
pub async fn order_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    ids: &[String],
) -> Result<(), DbError> {
    let stored: HashSet<String> = list_in(conn, site_id)
        .await?
        .into_iter()
        .map(|c| c.id)
        .collect();
    check_order(&stored, ids)?;
    for (position, id) in (1_i64..).zip(ids) {
        sqlx::query("UPDATE collections SET position = ? WHERE id = ?")
            .bind(position)
            .bind(id)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

fn check_order(stored: &HashSet<String>, ids: &[String]) -> Result<(), DbError> {
    let named: HashSet<&String> = ids.iter().collect();
    if named.len() == ids.len()
        && ids.len() == stored.len()
        && ids.iter().all(|i| stored.contains(i))
    {
        return Ok(());
    }
    Err(DbError::Refused {
        field: "ids",
        message: "Name every entry once. The list may have changed since you opened it.".into(),
    })
}

fn check_settings(collection: &Collection, fields: &[Field]) -> Result<(), DbError> {
    collection
        .check_fields(fields)
        .map_err(|(field, message)| DbError::Refused { field, message })
}

pub async fn update(pool: &SqlitePool, collection: &Collection) -> Result<Collection, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let out = update_in(&mut tx, collection).await?;
    tx.commit().await?;
    Ok(out)
}

/// Store name, route, template and settings. The slug stays: pages and fields
/// name the collection by it. A new route leaves redirects from the old
/// address of every live item.
pub async fn update_in(
    conn: &mut SqliteConnection,
    next: &Collection,
) -> Result<Collection, DbError> {
    let stored = get_in(conn, &next.id).await?.ok_or(DbError::NotFound)?;
    let next = Collection {
        site_id: stored.site_id.clone(),
        slug: stored.slug.clone(),
        ..next.clone()
    };
    next.validate()?;
    check_settings(&next, &list_fields_on(conn, &next.id).await?)?;
    if let Some(page) = &next.template_page_id {
        let fits: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pages WHERE id = ? AND page_kind = 'item_template'
                            AND collection_id = ? AND deleted_at IS NULL)",
        )
        .bind(page)
        .bind(&next.id)
        .fetch_one(&mut *conn)
        .await?;
        if !fits {
            return Err(DbError::Refused {
                field: "template_page_id",
                message: "This is not a template of this collection.".into(),
            });
        }
    }
    if next.route != stored.route {
        if let Some(route) = &next.route {
            check_route(conn, &next, route).await?;
        }
        move_items(conn, &stored, &next).await?;
    }
    if next.feed_route() != stored.feed_route() {
        // Runs while the collection still has its old route.
        let left = stored.feed_route().filter(|_| next.route != stored.route);
        redirects::move_feed_in(conn, &next.site_id, left, next.feed_route()).await?;
    }
    sqlx::query(
        "UPDATE collections SET name = ?, route = ?, template_page_id = ?, title_field = ?,
             singular_name = ?, description = ?, settings_json = ? WHERE id = ?",
    )
    .bind(&next.name)
    .bind(&next.route)
    .bind(&next.template_page_id)
    .bind(&next.title_field)
    .bind(&next.singular_name)
    .bind(&next.description)
    .bind(serde_json::to_string(&next.settings)?)
    .bind(&next.id)
    .execute(&mut *conn)
    .await?;
    if next.route != stored.route {
        menus::refresh_in(conn, &next.site_id).await?;
    }
    Ok(next)
}

/// Refuse a route when another collection has it, or something is at the
/// address one of the items would get.
async fn check_route(
    conn: &mut SqliteConnection,
    collection: &Collection,
    route: &str,
) -> Result<(), DbError> {
    let taken = |kind, id: Option<String>, title: String, path: &str, trashed| {
        Err(DbError::Address(Box::new(InTheWay {
            kind,
            id,
            title,
            path: address::url_path(path),
            trashed,
        })))
    };
    if let Some(name) = address::served_name(route) {
        return taken("reserved", None, name.to_owned(), route, false);
    }
    let other: Option<(String, String)> = sqlx::query_as(
        "SELECT id, name FROM collections WHERE site_id = ? AND route = ? AND id <> ?",
    )
    .bind(&collection.site_id)
    .bind(route)
    .bind(&collection.id)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some((id, name)) = other {
        return taken("collection", Some(id), name, route, false);
    }
    let slugs: Vec<String> = sqlx::query_scalar(
        "SELECT slug FROM items WHERE collection_id = ?1
         UNION SELECT published_slug FROM items
               WHERE collection_id = ?1 AND published_at IS NOT NULL",
    )
    .bind(&collection.id)
    .fetch_all(&mut *conn)
    .await?;
    let slugs: HashSet<String> = slugs.into_iter().collect();
    for slug in &slugs {
        let path = format!("{route}/{slug}");
        if let Some(name) = address::reserved_name(&path) {
            return taken("reserved", None, name.to_owned(), &path, false);
        }
        if path.len() > address::MAX_PATH_LEN {
            return Err(DbError::Refused {
                field: "route",
                message: format!("The address of \"{slug}\" would be too long."),
            });
        }
    }
    let prefix = format!("{route}/");
    let near: Vec<(String, String, String, String, bool)> = sqlx::query_as(
        "WITH at(kind, id, title, path, trashed) AS (
            SELECT 'page', id, title, slug, deleted_at IS NOT NULL FROM pages
            WHERE site_id = ?1 AND page_kind = 'page'
            UNION ALL
            SELECT 'page', id, title, published_slug, 0 FROM pages
            WHERE site_id = ?1 AND page_kind = 'page' AND published_at IS NOT NULL
            UNION ALL
            SELECT 'redirect', p.id, p.title, a.value, p.deleted_at IS NOT NULL
            FROM pages p, json_each(p.seo_json, '$.gesso_redirects') a WHERE p.site_id = ?1
            UNION ALL
            SELECT 'redirect', p.id, p.title, a.value, 0
            FROM pages p, json_each(p.published_seo_json, '$.gesso_redirects') a
            WHERE p.site_id = ?1)
         SELECT kind, id, title, path, trashed FROM at WHERE substr(path, 1, length(?2)) = ?2",
    )
    .bind(&collection.site_id)
    .bind(&prefix)
    .fetch_all(conn)
    .await?;
    for (kind, id, title, path, trashed) in near {
        if slugs.contains(&path[prefix.len()..]) {
            let kind = if kind == "page" { "page" } else { "redirect" };
            return taken(kind, Some(id), title, &path, trashed);
        }
    }
    Ok(())
}

/// Lead the old address of every live item to the new one.
async fn move_items(
    conn: &mut SqliteConnection,
    from: &Collection,
    to: &Collection,
) -> Result<(), DbError> {
    if let Some(route) = &to.route {
        redirects::claim_items_in(conn, &from.site_id, &from.id, route).await?;
    }
    if let Some(route) = &from.route {
        redirects::add_items_in(conn, &from.site_id, &from.id, route).await?;
    }
    Ok(())
}

/// Change the name only.
pub async fn rename(pool: &SqlitePool, id: &str, name: &str) -> Result<Collection, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let mut collection = get_in(&mut tx, id).await?.ok_or(DbError::NotFound)?;
    collection.name = name.to_owned();
    let out = update_in(&mut tx, &collection).await?;
    tx.commit().await?;
    Ok(out)
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    let mut conn = crate::turn(pool).await?;
    delete_in(&mut conn, id).await
}

pub async fn delete_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    // Nobody should hear of its items after they are gone.
    sqlx::query(
        "DELETE FROM webhook_deliveries
         WHERE status = 'pending' AND attempts = 0 AND held_for IN
             (SELECT v.id FROM versions v JOIN items i ON i.id = v.target_id
              WHERE v.target_kind = 'item' AND i.collection_id = ?)",
    )
    .bind(id)
    .execute(&mut *conn)
    .await?;
    let owners: Vec<String> = sqlx::query_scalar(
        "SELECT DISTINCT w.owner FROM location_where w JOIN items i ON i.id = w.owner
         WHERE i.collection_id = ?",
    )
    .bind(id)
    .fetch_all(&mut *conn)
    .await?;
    for location in &owners {
        crate::locations::close_in(conn, location).await?;
    }
    let done = sqlx::query("DELETE FROM collections WHERE id = ?")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    match done.rows_affected() {
        0 => Err(DbError::NotFound),
        _ => crate::field_indexes::tidy_in(conn).await,
    }
}

pub async fn create_field(pool: &SqlitePool, field: Field) -> Result<Field, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let out = create_field_in(&mut tx, field).await?;
    tx.commit().await?;
    Ok(out)
}

/// Add a field. Items do not get a value for it: what is live stays as it is,
/// and a required field is asked for when an item is published next.
pub async fn create_field_in(conn: &mut SqliteConnection, field: Field) -> Result<Field, DbError> {
    field.validate()?;
    if list_fields_on(conn, &field.collection_id).await?.len() as i64 >= MAX_PER_COLLECTION {
        return Err(DbError::Validation(ValidationError::TooLong("fields")));
    }
    check_ref(conn, &field).await?;
    sqlx::query(
        "INSERT INTO fields (id, collection_id, name, key, type, required, position, help,
                             options_json)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&field.id)
    .bind(&field.collection_id)
    .bind(&field.name)
    .bind(&field.key)
    .bind(field.field_type.as_str())
    .bind(field.required)
    .bind(field.position)
    .bind(&field.help)
    .bind(serde_json::to_string(&field.options)?)
    .execute(&mut *conn)
    .await?;
    if field.field_type == FieldType::Text {
        // The first text field names the items until somebody chooses.
        sqlx::query("UPDATE collections SET title_field = ? WHERE id = ? AND title_field IS NULL")
            .bind(&field.key)
            .bind(&field.collection_id)
            .execute(conn)
            .await?;
    }
    Ok(field)
}

/// References have to point into a collection of the same site.
async fn check_ref(conn: &mut SqliteConnection, field: &Field) -> Result<(), DbError> {
    let subs = field.options.fields.iter();
    let wanted = subs
        .filter(|s| s.field_type.refers())
        .filter_map(|s| s.options.collection.as_deref())
        .chain(field.refers_to());
    for slug in wanted.collect::<HashSet<_>>() {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM collections WHERE slug = ? AND site_id =
                (SELECT site_id FROM collections WHERE id = ?))",
        )
        .bind(slug)
        .bind(&field.collection_id)
        .fetch_one(&mut *conn)
        .await?;
        if !exists {
            return Err(DbError::Refused {
                field: "options.collection",
                message: format!("There is no collection \"{slug}\"."),
            });
        }
    }
    Ok(())
}

/// Names of the fields that point into this collection, from other ones.
pub async fn fields_into(
    conn: &mut SqliteConnection,
    collection: &Collection,
) -> Result<Vec<Field>, DbError> {
    let mut out = list_site_fields_in(conn, &collection.site_id).await?;
    let into = |options: &FieldOptions| options.collection.as_ref() == Some(&collection.slug);
    out.retain(|f| {
        f.collection_id != collection.id
            && (into(&f.options) || f.options.fields.iter().any(|s| into(&s.options)))
    });
    Ok(out)
}

pub async fn get_field(pool: &SqlitePool, id: &str) -> Result<Option<Field>, DbError> {
    let mut conn = pool.acquire().await?;
    get_field_in(&mut conn, id).await
}

pub async fn get_field_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Field>, DbError> {
    let row: Option<FieldRow> = sqlx::query_as(field!("WHERE id = ?"))
        .bind(id)
        .fetch_optional(conn)
        .await?;
    row.map(to_field).transpose()
}

pub async fn list_fields(pool: &SqlitePool, collection_id: &str) -> Result<Vec<Field>, DbError> {
    let mut conn = pool.acquire().await?;
    list_fields_on(&mut conn, collection_id).await
}

/// All fields of every collection on a site, ordered for grouping by collection.
pub async fn list_fields_for_site(pool: &SqlitePool, site_id: &str) -> Result<Vec<Field>, DbError> {
    let mut conn = pool.acquire().await?;
    list_site_fields_in(&mut conn, site_id).await
}

pub async fn list_site_fields_in(
    conn: &mut SqliteConnection,
    site_id: &str,
) -> Result<Vec<Field>, DbError> {
    let rows: Vec<FieldRow> = sqlx::query_as(field!(
        "WHERE collection_id IN (SELECT id FROM collections WHERE site_id = ?)
         ORDER BY collection_id, position, id"
    ))
    .bind(site_id)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(to_field).collect()
}

pub async fn list_fields_on(
    conn: &mut SqliteConnection,
    collection_id: &str,
) -> Result<Vec<Field>, DbError> {
    let rows: Vec<FieldRow> =
        sqlx::query_as(field!("WHERE collection_id = ? ORDER BY position, id"))
            .bind(collection_id)
            .fetch_all(conn)
            .await?;
    rows.into_iter().map(to_field).collect()
}

/// Put the fields of a collection in this order. Every one has to be named.
pub async fn order_fields_in(
    conn: &mut SqliteConnection,
    collection_id: &str,
    ids: &[String],
) -> Result<(), DbError> {
    let stored: HashSet<String> = list_fields_on(conn, collection_id)
        .await?
        .into_iter()
        .map(|f| f.id)
        .collect();
    check_order(&stored, ids)?;
    for (position, id) in (0_i64..).zip(ids) {
        sqlx::query("UPDATE fields SET position = ? WHERE id = ?")
            .bind(position)
            .bind(id)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

pub async fn update_field(pool: &SqlitePool, field: &Field) -> Result<Field, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let out = update_field_in(&mut tx, field, false).await?;
    tx.commit().await?;
    Ok(out)
}

/// Read, change and write one field under the write lock, so two people who
/// change different settings of it both keep their change.
pub async fn modify_field<E>(
    pool: &SqlitePool,
    id: &str,
    accept_loss: bool,
    change: impl FnOnce(&mut Field) -> Result<(), E>,
) -> Result<Result<Field, E>, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let mut field = get_field_in(&mut tx, id).await?.ok_or(DbError::NotFound)?;
    if let Err(e) = change(&mut field) {
        return Ok(Err(e));
    }
    let out = update_field_in(&mut tx, &field, accept_loss).await?;
    tx.commit().await?;
    Ok(Ok(out))
}

/// What a change of a field does to the values there are.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversion {
    /// Values that change their form, in drafts and live versions.
    pub converted: usize,
    /// Of those, how many lose something or everything.
    pub lost: usize,
    /// The first of them.
    pub examples: Vec<Lost>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Lost {
    pub item_id: String,
    pub title: String,
    /// The value now, shortened.
    pub value: String,
}

/// Work out what [`update_field_in`] would do to the values, and do nothing.
pub async fn conversion_in(
    conn: &mut SqliteConnection,
    next: &Field,
) -> Result<Conversion, DbError> {
    let stored = get_field_in(conn, &next.id)
        .await?
        .ok_or(DbError::NotFound)?;
    convert_items(conn, &stored, next, false).await
}

/// The next items of a collection by slug, after the last one of the part
/// before. A large collection does not fit into memory.
async fn items_after(
    conn: &mut SqliteConnection,
    collection_id: &str,
    after: &str,
) -> Result<Vec<Item>, DbError> {
    let rows: Vec<items::ItemRow> = sqlx::query_as(items::columns!(
        "SELECT",
        "FROM items i WHERE i.collection_id = ? AND i.slug > ? ORDER BY i.slug LIMIT ?"
    ))
    .bind(collection_id)
    .bind(after)
    .bind(PART)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(items::to_item).collect()
}

/// The next items by id that have a value for `key`, in their draft or live.
/// The small tables beside the items know that of all but those in the trash,
/// so nobody reads the long texts of the others.
async fn holders_after(
    conn: &mut SqliteConnection,
    collection_id: &str,
    key: &str,
    after: &str,
) -> Result<Vec<Item>, DbError> {
    let rows: Vec<items::ItemRow> = sqlx::query_as(items::columns!(
        "WITH held AS (
             SELECT item_id FROM draft_items
             WHERE collection_id = ?1 AND item_id > ?2 AND short_json -> ?3 IS NOT NULL
             UNION SELECT item_id FROM live_items
             WHERE collection_id = ?1 AND item_id > ?2 AND short_json -> ?3 IS NOT NULL
             UNION SELECT id FROM items
             WHERE collection_id = ?1 AND id > ?2 AND deleted_at IS NOT NULL
                   AND iif(json_valid(data_json), data_json, '{}') -> ?3 IS NOT NULL
             ORDER BY 1 LIMIT ?4)
         SELECT",
        "FROM items i WHERE i.id IN (SELECT item_id FROM held) ORDER BY i.id"
    ))
    .bind(collection_id)
    .bind(after)
    .bind(key)
    .bind(PART)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(items::to_item).collect()
}

/// Change the next items that have a value for `key`, in their draft and live,
/// and say how many. 0 when there are no more after `after`, which is moved on.
async fn rewrite_part(
    conn: &mut SqliteConnection,
    collection_id: &str,
    key: &str,
    after: &mut String,
    change: impl Fn(&mut Data),
) -> Result<usize, DbError> {
    let part = holders_after(conn, collection_id, key, after).await?;
    let Some(last) = part.last() else {
        return Ok(0);
    };
    after.clone_from(&last.id);
    let changed = part.len();
    let next = part.into_iter().map(|item| {
        let mut next = item.clone();
        change(&mut next.data);
        if let Some(live) = &mut next.live {
            change(&mut live.data);
        }
        Rewrite { item, next }
    });
    rewrite_items(conn, next.collect()).await?;
    Ok(changed)
}

/// Take the values of a field from the next items that have one, and say how
/// many. 0 when there are no more after `after`, which is moved on. A field with many values
/// is emptied in pieces like this before [`delete_field_in`], so that others
/// can write in between.
pub async fn empty_field_part_in(
    conn: &mut SqliteConnection,
    field: &Field,
    after: &mut String,
) -> Result<usize, DbError> {
    let without = |data: &mut Data| {
        data.remove(&field.key);
    };
    rewrite_part(conn, &field.collection_id, &field.key, after, without).await
}

async fn convert_items(
    conn: &mut SqliteConnection,
    from: &Field,
    to: &Field,
    write: bool,
) -> Result<Conversion, DbError> {
    let mut out = Conversion::default();
    if !value::reshapes(from, to) {
        return Ok(out);
    }
    let allowed = from.field_type == to.field_type
        || value::conversions(from.field_type).contains(&to.field_type);
    let collection = get_in(conn, &from.collection_id)
        .await?
        .ok_or(DbError::NotFound)?;
    let zone = crate::sites::zone_in(conn, &collection.site_id).await?;
    let mut after = String::new();
    loop {
        let part = items_after(conn, &from.collection_id, &after).await?;
        let Some(last) = part.last() else {
            return Ok(out);
        };
        after.clone_from(&last.slug);
        let mut changed = Vec::new();
        for item in part {
            let mut hits = 0;
            let mut convert = |data: &Data| {
                let mut next = data.clone();
                let Some(old) = next.remove(&from.key) else {
                    return next;
                };
                let done = value::convert(from, to, &old, &zone);
                hits += 1;
                out.converted += 1;
                if done.lost {
                    out.lost += 1;
                    if out.examples.len() < MAX_LOST {
                        out.examples.push(Lost {
                            item_id: item.id.clone(),
                            title: item.title(&collection),
                            value: shorten(&old),
                        });
                    }
                }
                if let Some(value) = done.value {
                    next.insert(from.key.clone(), value);
                }
                next
            };
            let draft = convert(&item.data);
            // What is live is mostly what the draft says. Count it once.
            let live = match &item.live {
                Some(live) if live.data.get(&from.key) == item.data.get(&from.key) => {
                    let mut data = live.data.clone();
                    match draft.get(&from.key) {
                        Some(value) => data.insert(from.key.clone(), value.clone()),
                        None => data.remove(&from.key),
                    };
                    Some(data)
                }
                Some(live) => Some(convert(&live.data)),
                None => None,
            };
            if hits > 0 && !allowed {
                return Err(DbError::SchemaInUse);
            }
            if write && hits > 0 {
                let mut next = item.clone();
                next.data = draft;
                if let (Some(old), Some(data)) = (&mut next.live, live) {
                    old.data = data;
                }
                changed.push(Rewrite { item, next });
            }
        }
        rewrite_items(conn, changed).await?;
    }
}

fn shorten(value: &serde_json::Value) -> String {
    let text = value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned);
    match text.char_indices().nth(80) {
        Some((at, _)) => format!("{}...", &text[..at]),
        None => text,
    }
}

/// An item, and as it is after a change of the schema or of the time zone.
pub(crate) struct Rewrite {
    pub item: Item,
    pub next: Item,
}

/// Store the values, settings and dates of items after such a change. Nobody
/// edited the content, so their reviews and schedules stay. Everybody else waits for the
/// whole collection, so an item takes as few statements as it can.
pub(crate) async fn rewrite_items(
    conn: &mut SqliteConnection,
    all: Vec<Rewrite>,
) -> Result<(), DbError> {
    if all.is_empty() {
        return Ok(());
    }
    let ids: Vec<&str> = all.iter().map(|r| r.item.id.as_str()).collect();
    let attached: Vec<String> = sqlx::query_scalar(
        "WITH ids AS (SELECT value AS id FROM json_each(?))
         SELECT target_id FROM approvals WHERE target_id IN (SELECT id FROM ids)
         UNION SELECT target_id FROM schedules
         WHERE status = 'pending' AND target_id IN (SELECT id FROM ids)",
    )
    .bind(serde_json::to_string(&ids)?)
    .fetch_all(&mut *conn)
    .await?;
    let open = pending::open_in(conn, &ids).await?;
    let (mut rows, mut notes, mut kept) = (Vec::new(), Vec::new(), Vec::new());
    let mut texts = Vec::new();
    for Rewrite { item, next } in all {
        let edited =
            (&next.data, &next.seo) != (&item.data, &item.seo) && item.deleted_at.is_none();
        let live = next.live.as_ref();
        rows.push(json!([
            item.id,
            serde_json::to_string(&next.data)?,
            live.map(|l| serde_json::to_string(&l.data)).transpose()?,
            edited,
            serde_json::to_string(&next.seo)?,
            live.map(|l| serde_json::to_string(&l.seo)).transpose()?,
            next.first_published_at,
            live.map(|l| l.published_at),
        ]));
        if !edited {
            continue;
        }
        if attached.contains(&item.id) {
            let target = Target::item(&item.id);
            let held = approvals::hold_in(conn, &target).await?;
            kept.push((target, held));
        }
        let before = Text::of_item(&item);
        let touched = serde_json::to_string(&merge::diff(&before.node, &next.node()))?;
        if open.contains(&next.id) {
            texts.push((before, next.clone()));
        }
        // A trigger counts the write.
        notes.push(json!([next.id, next.revision + 1, touched]));
    }
    sqlx::query(
        "UPDATE items SET data_json = v.value ->> 1,
             published_data_json = coalesce(v.value ->> 2, published_data_json),
             seo_json = v.value ->> 4,
             published_seo_json = coalesce(v.value ->> 5, published_seo_json),
             first_published_at = v.value ->> 6,
             published_at = coalesce(v.value ->> 7, published_at),
             updated_at = iif(v.value ->> 3, ?, updated_at)
         FROM json_each(?) v WHERE items.id = v.value ->> 0",
    )
    .bind(crate::now_ms())
    .bind(serde_json::to_string(&rows)?)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "UPDATE edits SET touched = v.value ->> 2 FROM json_each(?) v
         WHERE target_id = v.value ->> 0 AND revision = v.value ->> 1",
    )
    .bind(serde_json::to_string(&notes)?)
    .execute(&mut *conn)
    .await?;
    for (before, next) in texts {
        let (target, after) = (Target::item(&next.id), Text::of_item(&next));
        let nobody = Author::default();
        pending::note_in(conn, &target, (&before, &after), next.revision + 1, &nobody).await?;
    }
    for (target, held) in kept {
        approvals::keep_in(conn, &target, held).await?;
    }
    Ok(())
}

/// Store a changed field and bring every item in line with it. A new key
/// renames the values wherever they are. A new type converts them, and when
/// that would lose something it needs `accept_loss`, or it is
/// [`DbError::Loss`].
pub async fn update_field_in(
    conn: &mut SqliteConnection,
    field: &Field,
    accept_loss: bool,
) -> Result<Field, DbError> {
    let stored = get_field_in(conn, &field.id)
        .await?
        .ok_or(DbError::NotFound)?;
    let field = Field {
        collection_id: stored.collection_id.clone(),
        ..field.clone()
    };
    field.validate()?;
    check_ref(conn, &field).await?;
    let mut collection = get_in(conn, &stored.collection_id)
        .await?
        .ok_or(DbError::NotFound)?;
    let names_items = collection.title_field.as_ref() == Some(&stored.key);
    let text = matches!(field.field_type, FieldType::Text | FieldType::LongText);
    if names_items && (!text || (stored.required && !field.required)) {
        return Err(DbError::ProtectedField);
    }
    let conversion = convert_items(conn, &stored, &field, false).await?;
    if conversion.lost > 0 && !accept_loss {
        return Err(DbError::Loss(Box::new(conversion)));
    }
    if conversion.converted > 0 {
        convert_items(conn, &stored, &field, true).await?;
    }
    sqlx::query(
        "UPDATE fields SET name = ?, key = ?, type = ?, required = ?, position = ?, help = ?,
             options_json = ? WHERE id = ?",
    )
    .bind(&field.name)
    .bind(&field.key)
    .bind(field.field_type.as_str())
    .bind(field.required)
    .bind(field.position)
    .bind(&field.help)
    .bind(serde_json::to_string(&field.options)?)
    .bind(&field.id)
    .execute(&mut *conn)
    .await?;
    if stored.key != field.key {
        rename_key(conn, &mut collection, &stored.key, &field.key).await?;
        crate::field_indexes::tidy_in(conn).await?;
    }
    Ok(field)
}

/// Move the values of a field to its new key.
async fn rename_key(
    conn: &mut SqliteConnection,
    collection: &mut Collection,
    from: &str,
    to: &str,
) -> Result<(), DbError> {
    let id = collection.id.clone();
    let moved = |data: &mut Data| {
        if let Some(value) = data.remove(from) {
            data.insert(to.to_owned(), value);
        }
    };
    pending::field_renamed_in(conn, &id, from, to).await?;
    let mut after = String::new();
    while rewrite_part(conn, &id, from, &mut after, moved).await? > 0 {}
    let (old, new) = (format!("$.data.{from}"), format!("$.data.{to}"));
    sqlx::query(
        "UPDATE versions SET snapshot_json = json_remove(
             json_set(snapshot_json, ?2, json(snapshot_json -> ?1)), ?1)
         WHERE target_kind = 'item' AND json_type(snapshot_json, ?1) IS NOT NULL
           AND target_id IN (SELECT id FROM items WHERE collection_id = ?3)",
    )
    .bind(old)
    .bind(new)
    .bind(&id)
    .execute(&mut *conn)
    .await?;
    for (table, column, at) in [
        ("schedules", "snapshot_json", "$.data"),
        ("versions", "plan_json", "$.snapshot.data"),
    ] {
        let sql = format!(
            "UPDATE {table} SET {column} = json_remove(json_set({column}, ?2, json({column} -> ?1)), ?1)
             WHERE json_type({column}, ?1) IS NOT NULL
               AND target_id IN (SELECT id FROM items WHERE collection_id = ?3)"
        );
        sqlx::query(sqlx::AssertSqlSafe(sql))
            .bind(format!("{at}.{from}"))
            .bind(format!("{at}.{to}"))
            .bind(&id)
            .execute(&mut *conn)
            .await?;
    }
    sqlx::query(
        "UPDATE comment_threads SET node_id = ?
         WHERE target_kind = 'item' AND node_id = ?
           AND target_id IN (SELECT id FROM items WHERE collection_id = ?)",
    )
    .bind(to)
    .bind(from)
    .bind(&id)
    .execute(&mut *conn)
    .await?;
    rename_in_changes(conn, &id, from, to).await?;
    if collection.field_renamed(from, Some(to)) {
        write_settings(conn, collection).await?;
    }
    let (site, slug) = (&collection.site_id, &collection.slug);
    bindings::rename_field_in(conn, site, slug, from, to, &Author::default()).await
}

/// Changes that can still be undone or kept have to name the field as it is
/// called now.
async fn rename_in_changes(
    conn: &mut SqliteConnection,
    collection_id: &str,
    from: &str,
    to: &str,
) -> Result<(), DbError> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT id, patch_json, inverse_json FROM changes
         WHERE target_kind = 'item' AND instr(patch_json || inverse_json, ?1) > 0
           AND target_id IN (SELECT id FROM items WHERE collection_id = ?2)",
    )
    .bind(format!("\"{from}\""))
    .bind(collection_id)
    .fetch_all(&mut *conn)
    .await?;
    let renamed = |raw: &str| -> Result<String, DbError> {
        let mut ops: Vec<Op> = serde_json::from_str(raw)?;
        for op in &mut ops {
            if let Op::Set { prop, .. } | Op::Unset { prop, .. } = op {
                if prop == from {
                    *prop = to.to_owned();
                }
            }
        }
        Ok(serde_json::to_string(&ops)?)
    };
    for (id, patch, inverse) in rows {
        sqlx::query("UPDATE changes SET patch_json = ?, inverse_json = ? WHERE id = ?")
            .bind(renamed(&patch)?)
            .bind(renamed(&inverse)?)
            .bind(id)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

async fn write_settings(
    conn: &mut SqliteConnection,
    collection: &Collection,
) -> Result<(), DbError> {
    sqlx::query("UPDATE collections SET title_field = ?, settings_json = ? WHERE id = ?")
        .bind(&collection.title_field)
        .bind(serde_json::to_string(&collection.settings)?)
        .bind(&collection.id)
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn delete_field(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    let mut tx = begin_immediate(pool).await?;
    delete_field_in(&mut tx, id).await?;
    tx.commit().await?;
    Ok(())
}

/// Remove a field and its values, also from what is live. Pages that show it
/// keep their connection and show nothing there.
pub async fn delete_field_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    let field = forget_field_in(conn, id).await?;
    let mut after = String::new();
    while empty_field_part_in(conn, &field, &mut after).await? > 0 {}
    Ok(())
}

/// Remove a field and leave the values. The transaction does not end like this:
/// it says whether [`delete_field_in`] would be allowed, and is undone.
pub async fn forget_field_in(conn: &mut SqliteConnection, id: &str) -> Result<Field, DbError> {
    let stored = get_field_in(conn, id).await?.ok_or(DbError::NotFound)?;
    let mut collection = get_in(conn, &stored.collection_id)
        .await?
        .ok_or(DbError::NotFound)?;
    if collection.title_field.as_ref() == Some(&stored.key) {
        return Err(DbError::ProtectedField);
    }
    sqlx::query("DELETE FROM fields WHERE id = ?")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    crate::field_indexes::tidy_in(conn).await?;
    if collection.field_renamed(&stored.key, None) {
        write_settings(conn, &collection).await?;
    }
    Ok(stored)
}

/// The template of a collection, if it has one that can still be edited.
pub async fn template_in(
    conn: &mut SqliteConnection,
    collection: &Collection,
) -> Result<Option<Doc>, DbError> {
    match &collection.template_page_id {
        Some(id) => Doc::get_in(conn, &Target::page(id)).await,
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions::Asked;
    use crate::sites;
    use crate::test_pool;
    use crate::Right;
    use gesso_core::content::{new_id, ItemStatus, Site};
    use serde_json::Map;

    async fn seed_site(pool: &SqlitePool) -> Site {
        sites::create(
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
        .unwrap()
    }

    fn sample_collection(site_id: String) -> Collection {
        Collection {
            id: new_id(),
            site_id,
            name: "Posts".into(),
            slug: "posts".into(),
            ..Collection::default()
        }
    }

    fn sample_field(collection_id: String, key: &str, position: i64) -> Field {
        Field {
            id: new_id(),
            collection_id,
            name: key.into(),
            key: key.into(),
            field_type: FieldType::Text,
            required: true,
            position,
            ..Field::default()
        }
    }

    #[tokio::test]
    async fn collection_and_field_crud() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let created = create(&pool, sample_collection(site.id.clone()))
            .await
            .unwrap();
        assert_eq!(
            get(&pool, &created.id).await.unwrap().unwrap().slug,
            "posts"
        );

        let mut renamed = created.clone();
        renamed.name = "Blog".into();
        assert_eq!(update(&pool, &renamed).await.unwrap().name, "Blog");

        let title = create_field(&pool, sample_field(created.id.clone(), "title", 0))
            .await
            .unwrap();
        let body = create_field(&pool, sample_field(created.id.clone(), "body", 1))
            .await
            .unwrap();
        let fields = list_fields(&pool, &created.id).await.unwrap();
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[0].key, "title");
        assert_eq!(fields[1].key, "body");

        let mut body = body;
        body.required = false;
        body.field_type = FieldType::RichText;
        let saved = update_field(&pool, &body).await.unwrap();
        assert!(!saved.required);
        assert_eq!(saved.field_type, FieldType::RichText);

        delete_field(&pool, &body.id).await.unwrap();
        assert_eq!(list_fields(&pool, &created.id).await.unwrap().len(), 1);
        assert_eq!(
            list_fields(&pool, &created.id).await.unwrap()[0].id,
            title.id
        );

        assert_eq!(list(&pool, &site.id).await.unwrap().len(), 1);
        delete(&pool, &created.id).await.unwrap();
        assert!(get(&pool, &created.id).await.unwrap().is_none());
        assert!(get_field(&pool, &body.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn collection_rejects_bad_slug() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let mut c = sample_collection(site.id);
        c.slug = "Posts".into();
        assert!(create(&pool, c).await.is_err());
    }

    /// A live item, and a draft that was changed after it went live.
    async fn posts(pool: &SqlitePool) -> (Collection, Field, Item) {
        let site = seed_site(pool).await;
        let collection = sample_collection(site.id);
        let title = sample_field(collection.id.clone(), "title", 0);
        let (collection, _) = create_with_title(pool, collection, title).await.unwrap();
        let rank = Field {
            required: false,
            ..sample_field(collection.id.clone(), "rank", 1)
        };
        let rank = create_field(pool, rank).await.unwrap();
        let item = Item {
            id: new_id(),
            collection_id: collection.id.clone(),
            slug: "hello".into(),
            data: data(&[("title", json!("Hi")), ("rank", json!("12"))]),
            status: ItemStatus::Published,
            ..Item::default()
        };
        let mut item = items::create(pool, item).await.unwrap();
        item.data.insert("rank".into(), json!("about 13"));
        let mut tx = begin_immediate(pool).await.unwrap();
        items::update_by(&mut tx, &item, &Author::default())
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let collection = get(pool, &collection.id).await.unwrap().unwrap();
        (collection, rank, item)
    }

    fn data(pairs: &[(&str, serde_json::Value)]) -> Data {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect()
    }

    #[tokio::test]
    async fn a_new_type_converts_drafts_and_live_values_or_names_what_is_lost() {
        let pool = test_pool().await;
        let (collection, rank, item) = posts(&pool).await;
        let number = Field {
            field_type: FieldType::Number,
            ..rank.clone()
        };
        let Err(DbError::Loss(report)) = update_field(&pool, &number).await else {
            panic!("the draft says \"about 13\"");
        };
        assert_eq!((report.converted, report.lost), (2, 1));
        assert_eq!(report.examples[0].value, "about 13");
        assert_eq!(report.examples[0].title, "Hi");
        // Nothing was written.
        let same = items::get(&pool, &item.id).await.unwrap().unwrap();
        assert_eq!(same.data["rank"], "about 13");

        let set = |f: &mut Field| {
            f.field_type = FieldType::Number;
            Ok::<_, ()>(())
        };
        modify_field(&pool, &rank.id, true, set)
            .await
            .unwrap()
            .unwrap();
        let item = items::get(&pool, &item.id).await.unwrap().unwrap();
        assert_eq!(item.data.get("rank"), None);
        assert_eq!(item.live.unwrap().data["rank"], 12);

        let image = Field {
            field_type: FieldType::Image,
            ..rank
        };
        assert!(matches!(
            update_field(&pool, &image).await,
            Err(DbError::SchemaInUse)
        ));
        let title = list_fields(&pool, &collection.id).await.unwrap().remove(0);
        let rich = Field {
            field_type: FieldType::RichText,
            ..title
        };
        assert!(matches!(
            update_field(&pool, &rich).await,
            Err(DbError::ProtectedField)
        ));
    }

    #[tokio::test]
    async fn a_new_key_takes_everything_along() {
        use gesso_core::content::{Binding, Node, Page};
        let pool = test_pool().await;
        let (collection, _, item) = posts(&pool).await;
        let target = Target::item(&item.id);
        let version = crate::versions::save_named(
            &pool,
            Asked::Here,
            crate::versions::NewNamed {
                site_id: &collection.site_id,
                target: &target,
                name: "Before",
                author_id: None,
                ip: None,
            },
        )
        .await
        .unwrap();
        let change = crate::changes::record(
            &pool,
            Asked::Here,
            crate::changes::NewChange {
                site_id: &collection.site_id,
                target: &target,
                source: gesso_core::changes::ChangeSource::User,
                patch: vec![Op::Set {
                    id: item.id.clone(),
                    prop: "title".into(),
                    value: json!("Hello"),
                }],
                created_by: None,
                ip: None,
                keep: true,
                built: &[],
                right: Right::Design,
            },
        )
        .await
        .unwrap();
        let mut tree = crate::pages::sample_tree();
        tree.children = vec![Node {
            id: new_id(),
            kind: "collection-list".into(),
            style: Map::new(),
            text: None,
            binding: Some(
                serde_json::from_value::<Binding>(json!({
                    "collection": "posts",
                    "list": { "sort": [{ "field": "title", "dir": "asc" }] },
                }))
                .unwrap(),
            ),
            children: vec![Node {
                id: new_id(),
                kind: "heading".into(),
                style: Map::new(),
                text: None,
                binding: Some(
                    serde_json::from_value(json!({ "collection": "posts", "field": "title" }))
                        .unwrap(),
                ),
                children: vec![],
            }],
        }];
        let page = crate::pages::create(
            &pool,
            Page {
                id: new_id(),
                site_id: collection.site_id.clone(),
                slug: "blog".into(),
                title: "Blog".into(),
                tree,
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        crate::published::publish_page(&pool, &page.id)
            .await
            .unwrap();

        let title = list_fields(&pool, &collection.id).await.unwrap().remove(0);
        let named = Field {
            key: "headline".into(),
            ..title
        };
        update_field(&pool, &named).await.unwrap();

        let collection = get(&pool, &collection.id).await.unwrap().unwrap();
        assert_eq!(collection.title_field.as_deref(), Some("headline"));
        let item = items::get(&pool, &item.id).await.unwrap().unwrap();
        assert_eq!(item.data["headline"], "Hello");
        assert_eq!(item.live.as_ref().unwrap().data["headline"], "Hi");
        assert!(!item.data.contains_key("title"));
        let raw: (String, String) =
            sqlx::query_as("SELECT tree_json, published_tree_json FROM pages WHERE id = ?")
                .bind(&page.id)
                .fetch_one(&pool)
                .await
                .unwrap();
        for tree in [raw.0, raw.1] {
            assert!(!tree.contains("title"), "{tree}");
            assert_eq!(tree.matches("headline").count(), 2, "{tree}");
        }
        // Undo and restore still know the value.
        let (site, none) = (&collection.site_id, None);
        let undone = gesso_core::changes::ChangeStatus::Undone;
        crate::changes::transition(&pool, site, &target, &change.id, undone, none, none)
            .await
            .unwrap();
        let item = items::get(&pool, &item.id).await.unwrap().unwrap();
        assert_eq!(item.data["headline"], "Hi");
        let base = crate::revisions::Base::default();
        crate::versions::restore(
            &pool,
            Asked::Here,
            site,
            &target,
            &version.id,
            base,
            none,
            none,
        )
        .await
        .unwrap();
        let item = items::get(&pool, &item.id).await.unwrap().unwrap();
        assert_eq!(item.data["headline"], "Hi");
        assert_eq!(item.data["rank"], "about 13");
    }

    #[tokio::test]
    async fn a_schema_change_keeps_reviews_and_schedules() {
        let pool = test_pool().await;
        let (_, rank, item) = posts(&pool).await;
        sqlx::query(
            "INSERT INTO schedules (target_kind, target_id, publish_at, due_at)
             VALUES ('item', ?, '2099-01-01T00:00:00Z', 9)",
        )
        .bind(&item.id)
        .execute(&pool)
        .await
        .unwrap();
        let named = Field {
            key: "place".into(),
            ..rank
        };
        update_field(&pool, &named).await.unwrap();
        delete_field(&pool, &named.id).await.unwrap();
        let state = crate::schedules::status(&pool, &Target::item(&item.id)).await;
        assert_eq!(state.unwrap().unwrap().1, "pending");
    }

    #[tokio::test]
    async fn a_new_route_redirects_from_the_old_one_and_says_what_is_in_the_way() {
        use gesso_core::content::Page;
        let pool = test_pool().await;
        let (mut collection, _, item) = posts(&pool).await;
        let site = collection.site_id.clone();
        let page = |slug: &str| Page {
            id: new_id(),
            site_id: site.clone(),
            slug: slug.into(),
            title: format!("Page {slug}"),
            tree: crate::pages::sample_tree(),
            seo: Map::new(),
            updated_at: 0,
        };
        crate::pages::create(&pool, page("news/hello"))
            .await
            .unwrap();
        crate::pages::create(&pool, page("blog")).await.unwrap();
        collection.route = Some("news".into());
        let err = update(&pool, &collection).await.unwrap_err();
        assert_eq!(
            err.to_string(),
            "/news/hello/ is already the address of the page \"Page news/hello\"."
        );
        collection.route = Some("media".into());
        assert!(matches!(
            update(&pool, &collection).await,
            Err(DbError::Address(way)) if way.kind == "reserved"
        ));
        collection.route = Some("blog".into());
        update(&pool, &collection).await.unwrap();
        // And the other way round.
        let err = crate::pages::create(&pool, page("blog/hello")).await;
        assert_eq!(
            err.unwrap_err().to_string(),
            "/blog/hello/ is already the address of the item \"Hi\"."
        );

        let mut tx = begin_immediate(&pool).await.unwrap();
        let template =
            crate::pages::create_template_in(&mut tx, &collection.id, page("x"), Right::Design)
                .await
                .unwrap();
        tx.commit().await.unwrap();
        crate::published::publish_page(&pool, &template.id)
            .await
            .unwrap();
        let mut collection = get(&pool, &collection.id).await.unwrap().unwrap();
        assert_eq!(collection.template_page_id.as_ref(), Some(&template.id));
        collection.route = Some("articles".into());
        update(&pool, &collection).await.unwrap();
        assert_eq!(
            redirects::resolve(&pool, &site, "blog/hello")
                .await
                .unwrap(),
            Some("articles/hello".into())
        );
        let mut conn = pool.acquire().await.unwrap();
        let live = items::live_path_in(&mut conn, &Target::item(&item.id)).await;
        assert_eq!(live.unwrap().as_deref(), Some("articles/hello"));
    }

    /// Readers subscribed to the feed once, wherever the collection goes.
    #[tokio::test]
    async fn an_old_feed_follows_its_collection() {
        let pool = test_pool().await;
        let (mut blog, _, _) = posts(&pool).await;
        let site = blog.site_id.clone();
        let to = async |source: &str| redirects::resolve(&pool, &site, source).await.unwrap();
        blog.route = Some("blog".into());
        update(&pool, &blog).await.unwrap();
        let mut conn = pool.acquire().await.unwrap();
        for (source, there) in [("feed", "blog/feed.xml"), ("none", "gone/feed.xml")] {
            let done = redirects::add_feed_in(&mut conn, &site, source, there).await;
            assert_eq!(done.unwrap(), source == "feed");
        }
        drop(conn);
        blog.settings.feed = true;
        let moved = |route: Option<&str>| Collection {
            route: route.map(str::to_owned),
            ..blog.clone()
        };
        update(&pool, &moved(Some("blog"))).await.unwrap();
        for route in ["news", "articles"] {
            update(&pool, &moved(Some(route))).await.unwrap();
        }
        for (old, new) in [
            ("feed", "articles/feed.xml"),
            ("blog/feed.xml", "articles/feed.xml"),
            ("blog/feed.json", "articles/feed.json"),
            ("news/feed.xml", "articles/feed.xml"),
        ] {
            assert_eq!(to(old).await.as_deref(), Some(new), "{old}");
        }
        // Back again, what is at the address counts.
        update(&pool, &moved(Some("blog"))).await.unwrap();
        assert_eq!(to("blog/feed.xml").await, None);
        assert_eq!(
            to("articles/feed.json").await.as_deref(),
            Some("blog/feed.json")
        );
        // Without pages there is no feed. It is found again later.
        update(&pool, &moved(None)).await.unwrap();
        assert_eq!(to("feed").await, None);
        update(&pool, &moved(Some("press"))).await.unwrap();
        assert_eq!(to("blog/feed.xml").await.as_deref(), Some("press/feed.xml"));

        // Another collection takes the old address, with a feed of its own.
        let mut other = Collection {
            id: new_id(),
            site_id: site.clone(),
            name: "Other".into(),
            slug: "other".into(),
            route: Some("blog".into()),
            ..Collection::default()
        };
        create(&pool, other.clone()).await.unwrap();
        assert_eq!(to("blog/feed.xml").await.as_deref(), Some("press/feed.xml"));
        other.settings.feed = true;
        update(&pool, &other).await.unwrap();
        assert_eq!(to("blog/feed.xml").await, None);

        delete(&pool, &blog.id).await.unwrap();
        let left = redirects::list_for_site(&pool, &site).await.unwrap();
        assert!(left.is_empty(), "{left:?}");
    }

    #[tokio::test]
    async fn old_links_work_after_a_new_route_whatever_lays_the_items_out() {
        use gesso_core::content::Page;
        let pool = test_pool().await;
        let (collection, _, _) = posts(&pool).await;
        let site = collection.site_id.clone();
        let move_to = |route: &str| {
            let (pool, id, route) = (pool.clone(), collection.id.clone(), route.to_owned());
            async move {
                let mut collection = get(&pool, &id).await.unwrap().unwrap();
                collection.route = Some(route);
                update(&pool, &collection).await.unwrap()
            }
        };
        // The built-in layout.
        move_to("one").await;
        let collection = move_to("two").await;
        assert_eq!(collection.template_page_id, None);
        // A template that nobody has published yet.
        let page = Page {
            id: new_id(),
            site_id: site.clone(),
            slug: "x".into(),
            title: "Post".into(),
            tree: crate::pages::sample_tree(),
            seo: Map::new(),
            updated_at: 0,
        };
        let mut tx = begin_immediate(&pool).await.unwrap();
        crate::pages::create_template_in(&mut tx, &collection.id, page, Right::Design)
            .await
            .unwrap();
        tx.commit().await.unwrap();
        let collection = move_to("three").await;
        assert!(collection.template_page_id.is_some());
        for old in ["one/hello", "two/hello"] {
            let to = redirects::resolve(&pool, &site, old).await.unwrap();
            assert_eq!(to.as_deref(), Some("three/hello"), "{old}");
        }
    }

    #[tokio::test]
    async fn collections_and_fields_are_put_in_order_by_hand() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let mut ids = Vec::new();
        for slug in ["a", "b", "c"] {
            let c = Collection {
                slug: slug.into(),
                ..sample_collection(site.id.clone())
            };
            ids.push(create(&pool, c).await.unwrap().id);
        }
        let order = [ids[2].clone(), ids[0].clone(), ids[1].clone()];
        let mut conn = pool.acquire().await.unwrap();
        order_in(&mut conn, &site.id, &order).await.unwrap();
        assert!(order_in(&mut conn, &site.id, &order[..2]).await.is_err());
        drop(conn);
        let d = Collection {
            slug: "0".into(),
            ..sample_collection(site.id.clone())
        };
        create(&pool, d).await.unwrap();
        let slugs: Vec<_> = list(&pool, &site.id).await.unwrap();
        let slugs: Vec<_> = slugs.iter().map(|c| c.slug.as_str()).collect();
        assert_eq!(slugs, ["c", "a", "b", "0"]);

        for (i, key) in ["one", "two"].into_iter().enumerate() {
            create_field(&pool, sample_field(ids[0].clone(), key, i as i64))
                .await
                .unwrap();
        }
        let fields = list_fields(&pool, &ids[0]).await.unwrap();
        let order = [fields[1].id.clone(), fields[0].id.clone()];
        let mut conn = pool.acquire().await.unwrap();
        order_fields_in(&mut conn, &ids[0], &order).await.unwrap();
        let fields = list_fields_on(&mut conn, &ids[0]).await.unwrap();
        assert_eq!((&*fields[0].key, &*fields[1].key), ("two", "one"));
    }

    #[tokio::test]
    async fn delete_field_strips_item_data() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let collection = create(&pool, sample_collection(site.id)).await.unwrap();
        let title = create_field(&pool, sample_field(collection.id.clone(), "title", 0))
            .await
            .unwrap();
        let extra = create_field(&pool, sample_field(collection.id.clone(), "extra", 1))
            .await
            .unwrap();
        let mut extra = extra;
        extra.required = false;
        update_field(&pool, &extra).await.unwrap();
        let mut data = Map::new();
        data.insert("title".into(), serde_json::json!("Hi"));
        data.insert("extra".into(), serde_json::json!("x"));
        let item = crate::items::create(
            &pool,
            gesso_core::content::Item {
                id: new_id(),
                collection_id: collection.id,
                slug: "hello".into(),
                data,
                status: gesso_core::content::ItemStatus::Draft,
                updated_at: 0,
                ..gesso_core::content::Item::default()
            },
        )
        .await
        .unwrap();
        delete_field(&pool, &extra.id).await.unwrap();
        let got = crate::items::get(&pool, &item.id).await.unwrap().unwrap();
        assert!(got.data.get("extra").is_none());
        assert_eq!(got.data.get("title").unwrap(), "Hi");
        let _ = title;
    }

    #[tokio::test]
    async fn create_with_title_is_one_write_and_lists_fields_for_site() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let collection = sample_collection(site.id.clone());
        let title = sample_field(collection.id.clone(), "title", 0);
        let (created, field) = create_with_title(&pool, collection, title).await.unwrap();
        assert_eq!(field.key, "title");
        let fields = list_fields_for_site(&pool, &site.id).await.unwrap();
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].collection_id, created.id);
    }

    #[tokio::test]
    async fn create_with_title_refuses_past_site_cap() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        for i in 0..MAX_PER_SITE {
            let collection = Collection {
                id: new_id(),
                site_id: site.id.clone(),
                name: format!("C{i}"),
                slug: format!("c{i}"),
                ..Collection::default()
            };
            let title = sample_field(collection.id.clone(), "title", 0);
            create_with_title(&pool, collection, title).await.unwrap();
        }
        let extra = sample_collection(site.id);
        let title = sample_field(extra.id.clone(), "title", 0);
        assert!(matches!(
            create_with_title(&pool, extra, title).await,
            Err(DbError::Validation(ValidationError::TooLong("collections")))
        ));
    }

    #[tokio::test]
    async fn create_field_refuses_past_collection_cap() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let collection = create(&pool, sample_collection(site.id)).await.unwrap();
        for i in 0..MAX_PER_COLLECTION {
            create_field(
                &pool,
                sample_field(collection.id.clone(), &format!("f{i}"), i),
            )
            .await
            .unwrap();
        }
        assert!(matches!(
            create_field(
                &pool,
                sample_field(collection.id, "overflow", MAX_PER_COLLECTION)
            )
            .await,
            Err(DbError::Validation(ValidationError::TooLong("fields")))
        ));
    }

    #[tokio::test]
    async fn the_title_field_stays_a_required_text() {
        let pool = test_pool().await;
        let site = seed_site(&pool).await;
        let collection = sample_collection(site.id);
        let title = sample_field(collection.id.clone(), "title", 0);
        let (_, title) = create_with_title(&pool, collection, title).await.unwrap();
        assert!(matches!(
            delete_field(&pool, &title.id).await,
            Err(DbError::ProtectedField)
        ));
        let optional = Field {
            required: false,
            ..title.clone()
        };
        assert!(matches!(
            update_field(&pool, &optional).await,
            Err(DbError::ProtectedField)
        ));
        let named = Field {
            name: "Headline".into(),
            ..title
        };
        assert_eq!(update_field(&pool, &named).await.unwrap().name, "Headline");
    }

    #[tokio::test]
    async fn a_required_field_is_asked_for_at_the_next_publish() {
        let pool = test_pool().await;
        let (collection, _, item) = posts(&pool).await;
        let subtitle = sample_field(collection.id.clone(), "subtitle", 2);
        create_field(&pool, subtitle).await.unwrap();
        let still = items::get(&pool, &item.id).await.unwrap().unwrap();
        assert!(still.live.is_some());
        let Err(DbError::Validation(ValidationError::Item(problems))) =
            crate::published::publish_item(&pool, &item.id).await
        else {
            panic!("the subtitle is missing");
        };
        assert_eq!(
            (&*problems[0].field, problems[0].code),
            ("subtitle", "required")
        );
    }

    /// A change of the schema goes through a large collection in parts, and
    /// leaves no item out.
    #[tokio::test]
    async fn every_item_of_a_large_collection_follows_the_schema() {
        use crate::items::tests::{field, posts};
        let text = |key| field(key, FieldType::Text, json!({}));
        let posts = posts(vec![text("title"), text("body")]).await;
        let id = &posts.collection.id;
        let n = PART * 2 + 50;
        sqlx::query(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?1)
             INSERT INTO items (id, collection_id, slug, data_json, created_at, updated_at,
                 deleted_at, published_slug, published_data_json, published_seo_json, published_at,
                 first_published_at)
             SELECT 'i' || i, ?2, 'p' || i, '{\"body\":\"B\",\"title\":\"T\"}', 1, 1,
                 iif(i % 3 = 0, 1, NULL), iif(i % 3 = 1, 'p' || i, NULL),
                 iif(i % 3 = 1, '{\"body\":\"L\",\"title\":\"T\"}', NULL),
                 iif(i % 3 = 1, '{}', NULL), iif(i % 3 = 1, 1, NULL), iif(i % 3 = 1, 1, NULL)
             FROM n",
        )
        .bind(n)
        .bind(id)
        .execute(&posts.pool)
        .await
        .unwrap();
        let count = async |sql: &'static str| -> i64 {
            sqlx::query_scalar(sql)
                .fetch_one(&posts.pool)
                .await
                .unwrap()
        };
        let mut body = posts.fields[1].clone();
        body.key = "text".into();
        update_field(&posts.pool, &body).await.unwrap();
        let drafts = "SELECT count(*) FROM items
             WHERE data_json = '{\"text\":\"B\",\"title\":\"T\"}' AND revision = 2";
        assert_eq!(count(drafts).await, n);
        let live = "SELECT count(*) FROM items
             WHERE published_data_json = '{\"text\":\"L\",\"title\":\"T\"}'";
        assert_eq!(count(live).await, (n + 2) / 3);
        // Whoever has one of them open learns which values moved.
        let touched = "SELECT count(*) FROM edits WHERE revision = 2 AND touched =
             '{\"fields\":[[\"' || target_id || '\",\"body\"],[\"' || target_id || '\",\"text\"]]}'";
        assert_eq!(count(touched).await, n - n / 3);

        body.field_type = FieldType::Number;
        let changed = update_field(&posts.pool, &body).await;
        assert!(matches!(changed, Err(DbError::Loss(lost)) if lost.lost as i64 == n + (n + 2) / 3));
        delete_field(&posts.pool, &body.id).await.unwrap();
        let left = "SELECT count(*) FROM items WHERE instr(data_json, 'text') > 0
             OR instr(ifnull(published_data_json, ''), 'text') > 0";
        assert_eq!(count(left).await, 0);

        let mut moved = posts.collection.clone();
        for route in ["blog", "news", "blog"] {
            moved.route = Some(route.into());
            moved = update(&posts.pool, &moved).await.unwrap();
        }
        let old = "SELECT count(*) FROM redirects WHERE source = 'news/' ||
             (SELECT published_slug FROM items WHERE id = target_id)";
        assert_eq!(count(old).await, (n + 2) / 3);
        assert_eq!(count("SELECT count(*) FROM redirects").await, (n + 2) / 3);
    }
}
