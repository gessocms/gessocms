//! Collection items: the draft an editor works on, beside the live version.
//!
//! Every write to a draft goes through [`update_by`], so values are checked,
//! rich text is clean in storage, and the revision, its author and what was
//! touched are recorded. Publishing is in [`crate::published`].

use crate::addresses::{self, InTheWay};
use crate::collections::{self, list_fields_on};
use crate::pending::{self, Text};
use crate::revisions::{self, Author};
use crate::stop::Watch;
use crate::{
    begin_immediate, brand, clamp_limit, meant, menus, now_ms, parse_object, published, redirects,
    versions, DbError, MAX_PAGE_BYTES,
};
use futures_util::TryStreamExt;
use gesso_core::content::address::Numbers;
use gesso_core::content::value::{self, Data, Link};
use gesso_core::content::{
    check_seo, Collection, Field, FieldType, Item, ItemStatus, LiveItem, Problem, Shape, Target,
    TargetKind, ValidationError,
};
use serde_json::{json, Value};
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::{HashMap, HashSet};

macro_rules! columns {
    ($prefix:literal, $($rest:tt)*) => {
        concat!(
            $prefix,
            " i.id, i.collection_id, i.slug, i.data_json, i.seo_json, i.position, i.revision,
              i.created_at, i.created_by, i.updated_at, i.deleted_at, i.published_slug,
              i.published_data_json, i.published_seo_json, i.published_at, i.first_published_at ",
            $($rest)*
        )
    };
}
pub(crate) use columns;

#[derive(sqlx::FromRow)]
pub(crate) struct ItemRow {
    id: String,
    collection_id: String,
    slug: String,
    data_json: String,
    seo_json: String,
    position: i64,
    revision: i64,
    created_at: i64,
    created_by: Option<String>,
    updated_at: i64,
    deleted_at: Option<i64>,
    published_slug: Option<String>,
    published_data_json: Option<String>,
    published_seo_json: Option<String>,
    published_at: Option<i64>,
    first_published_at: Option<i64>,
}

impl ItemRow {
    /// Bytes of content.
    pub(crate) fn len(&self) -> usize {
        let live = self.published_data_json.as_ref().map_or(0, String::len);
        self.data_json.len() + live
    }

    /// Forget what the live version says.
    pub(crate) fn leave_live(&mut self) {
        for json in [&mut self.published_data_json, &mut self.published_seo_json] {
            if json.is_some() {
                *json = Some("{}".into());
            }
        }
    }

    /// Forget the fields that `keep` does not want.
    pub(crate) fn keep(&mut self, keep: &dyn Fn(&str) -> bool) -> Result<(), DbError> {
        let kept = |json: &str| {
            let data = crate::parse_some(json, "data_json", keep)?;
            Ok::<_, DbError>(Value::Object(data).to_string())
        };
        self.data_json = kept(&self.data_json)?;
        if let Some(live) = &mut self.published_data_json {
            *live = kept(live)?;
        }
        Ok(())
    }
}

/// The items with these ids, by id. Also those in the trash.
pub(crate) async fn some_in(
    conn: &mut SqliteConnection,
    ids: &[String],
) -> Result<Vec<Item>, DbError> {
    let rows: Vec<ItemRow> = sqlx::query_as(columns!(
        "SELECT",
        "FROM items i WHERE i.id IN (SELECT value FROM json_each(?)) ORDER BY i.id"
    ))
    .bind(serde_json::to_string(ids)?)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(to_item).collect()
}

pub(crate) fn to_item(row: ItemRow) -> Result<Item, DbError> {
    let live = match (row.published_at, row.published_slug) {
        (Some(published_at), Some(slug)) => Some(Box::new(LiveItem {
            slug,
            data: parse_object(
                row.published_data_json.as_deref().unwrap_or_default(),
                "published_data_json",
            )?,
            seo: parse_object(
                row.published_seo_json.as_deref().unwrap_or_default(),
                "published_seo_json",
            )?,
            published_at,
            first_published_at: row.first_published_at.unwrap_or(published_at),
        })),
        _ => None,
    };
    Ok(Item {
        id: row.id,
        collection_id: row.collection_id,
        slug: row.slug,
        data: parse_object(&row.data_json, "data_json")?,
        seo: parse_object(&row.seo_json, "seo_json")?,
        status: if live.is_some() {
            ItemStatus::Published
        } else {
            ItemStatus::Draft
        },
        updated_at: row.updated_at,
        position: row.position,
        revision: row.revision,
        created_at: row.created_at,
        created_by: row.created_by,
        deleted_at: row.deleted_at,
        first_published_at: row.first_published_at,
        live,
    })
}

/// Bring the values into their stored form. Rich text that did not change is
/// left alone: older content may hold markup that pages never showed, and
/// saving a title must not remove it.
fn normalize(item: &mut Item, fields: &[Field], stored: Option<&Item>) {
    fn clean(value: &mut Value) {
        if let Value::String(html) = value {
            *html = gesso_render::sanitize_rich_text(html);
        }
    }
    value::tidy(fields, &mut item.data);
    item.seo.retain(|_, v| {
        !matches!(v, Value::Null | Value::Bool(false)) && v.as_str().is_none_or(|s| !s.is_empty())
    });
    for f in fields {
        let before = stored.and_then(|s| s.data.get(&f.key));
        let Some(now) = item.data.get_mut(&f.key).filter(|v| before != Some(&**v)) else {
            continue;
        };
        match f.field_type {
            FieldType::RichText => clean(now),
            FieldType::Repeater => {
                for row in now.as_array_mut().into_iter().flatten() {
                    for sub in &f.options.fields {
                        if sub.field_type == FieldType::RichText {
                            if let Some(html) = row.get_mut(&sub.key) {
                                clean(html);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Whether this draft could be stored: known fields, values of the right kind,
/// references to items that exist.
pub async fn check_in(conn: &mut SqliteConnection, item: &Item) -> Result<(), DbError> {
    let fields = list_fields_on(conn, &item.collection_id).await?;
    item.validate(&fields)?;
    let stored = get_in(conn, &item.id).await?;
    check_new_links(conn, &fields, item, stored.as_ref()).await
}

/// Only references that were not there before: one that broke meanwhile must
/// not stop an edit to another field.
async fn check_new_links(
    conn: &mut SqliteConnection,
    fields: &[Field],
    item: &Item,
    stored: Option<&Item>,
) -> Result<(), DbError> {
    let old: Vec<&str> = stored.map_or_else(Vec::new, |s| {
        let links = value::references(fields, &s.data).into_iter();
        links.map(|l| l.id).collect()
    });
    let mut links = value::references(fields, &item.data);
    links.retain(|l| !old.contains(&l.id));
    let problems = broken_links(conn, &item.collection_id, &links).await?;
    if problems.is_empty() {
        Ok(())
    } else {
        Err(DbError::Validation(ValidationError::Item(problems)))
    }
}

async fn broken_links(
    conn: &mut SqliteConnection,
    collection_id: &str,
    links: &[Link<'_>],
) -> Result<Vec<Problem>, DbError> {
    let mut known: HashMap<&str, Option<(String, String)>> = HashMap::new();
    let mut out = Vec::new();
    for link in links {
        if !known.contains_key(link.id) {
            let found = sqlx::query_as(
                "SELECT c.slug, c.name FROM items i JOIN collections c ON c.id = i.collection_id
                 WHERE i.id = ? AND i.deleted_at IS NULL
                   AND c.site_id = (SELECT site_id FROM collections WHERE id = ?)",
            )
            .bind(link.id)
            .bind(collection_id)
            .fetch_optional(&mut *conn)
            .await?;
            known.insert(link.id, found);
        }
        let message = match (&known[link.id], link.collection) {
            (None, _) => "This points at an item that no longer exists.".to_owned(),
            (Some((slug, name)), Some(wanted)) if slug != wanted => {
                format!("This points at an item of \"{name}\", which does not belong here.")
            }
            _ => continue,
        };
        out.push(Problem::new(
            link.field.clone(),
            "missing_reference",
            message,
        ));
    }
    Ok(out)
}

/// Everything that keeps this draft from being published, by field.
pub async fn problems_in(
    conn: &mut SqliteConnection,
    item: &Item,
) -> Result<Vec<Problem>, DbError> {
    let fields = list_fields_on(conn, &item.collection_id).await?;
    let mut out = value::check_item(&fields, &item.data);
    out.extend(check_seo(&item.seo));
    let links = value::references(&fields, &item.data);
    out.extend(broken_links(conn, &item.collection_id, &links).await?);
    let images = value::images(&fields, &item.data);
    for file in value::files(&fields, &item.data) {
        let kind: Option<String> = sqlx::query_scalar("SELECT kind FROM media WHERE id = ?")
            .bind(file.id)
            .fetch_optional(&mut *conn)
            .await?;
        let (code, message) = match kind.as_deref() {
            None => (
                "missing_media",
                "This file is no longer in the media library.",
            ),
            Some(kind) if kind != "image" && images.contains(&file) => {
                ("wrong_media", "This has to be an image.")
            }
            Some(_) => continue,
        };
        out.push(Problem::new(file.field, code, message));
    }
    for f in fields.iter().filter(|f| f.options.unique) {
        let Some(value) = item
            .data
            .get(&f.key)
            .filter(|v| !value::is_empty(f.field_type, v))
        else {
            continue;
        };
        let taken: Option<String> = sqlx::query_scalar(
            "SELECT published_slug FROM items
             WHERE collection_id = ?1 AND id <> ?2 AND published_at IS NOT NULL
               AND json_extract(published_data_json, ?3) = json_extract(?4, '$') LIMIT 1",
        )
        .bind(&item.collection_id)
        .bind(&item.id)
        .bind(format!("$.{}", f.key))
        .bind(value.to_string())
        .fetch_optional(&mut *conn)
        .await?;
        if let Some(slug) = taken {
            let message = format!("The published item \"{slug}\" already has this value.");
            out.push(Problem::new(&f.key, "duplicate", message));
        }
    }
    Ok(out)
}

/// What keeps an item from having this slug: another item of the collection,
/// or anything at the address it would get.
pub async fn slug_in_the_way(
    conn: &mut SqliteConnection,
    collection: &Collection,
    slug: &str,
    but: Option<&Target>,
) -> Result<Option<InTheWay>, DbError> {
    if let Some(path) = collection.path_of(slug) {
        return addresses::in_the_way(conn, &collection.site_id, &path, but).await;
    }
    let holder: Option<(String, bool)> = sqlx::query_as(
        "SELECT id, deleted_at IS NOT NULL FROM items WHERE collection_id = ?1 AND id <> ?3
         AND (slug = ?2 OR (published_at IS NOT NULL AND published_slug = ?2)) LIMIT 1",
    )
    .bind(&collection.id)
    .bind(slug)
    .bind(but.map_or("", |t| &t.id))
    .fetch_optional(&mut *conn)
    .await?;
    Ok(holder.map(|(id, trashed)| InTheWay {
        kind: "item",
        id: Some(id),
        title: slug.to_owned(),
        path: String::new(),
        trashed,
    }))
}

/// Refuse a slug that is in use. An item in the trash of the same collection
/// gives its slug up and takes a number, so an item can be deleted and made
/// again.
pub(crate) async fn check_slug(
    conn: &mut SqliteConnection,
    collection: &Collection,
    slug: &str,
    but: Option<&Target>,
) -> Result<(), DbError> {
    let Some(found) = slug_in_the_way(conn, collection, slug, but).await? else {
        if let Some(path) = collection.path_of(slug) {
            meant::given_away_in(conn, &collection.site_id, &path, but).await?;
        }
        return Ok(());
    };
    if found.kind == "item" && found.trashed {
        let holder: Option<String> = sqlx::query_scalar(
            "SELECT id FROM items WHERE collection_id = ? AND slug = ? AND deleted_at IS NOT NULL",
        )
        .bind(&collection.id)
        .bind(slug)
        .fetch_optional(&mut *conn)
        .await?;
        if let Some(id) = holder {
            let other = free_slug_in(conn, collection, slug).await?;
            sqlx::query("UPDATE items SET slug = ? WHERE id = ?")
                .bind(other)
                .bind(id)
                .execute(&mut *conn)
                .await?;
            return match slug_in_the_way(conn, collection, slug, but).await? {
                Some(found) => Err(DbError::Address(Box::new(found))),
                None => Ok(()),
            };
        }
    }
    Err(DbError::Address(Box::new(found)))
}

/// The slug in the draft of an item, in the trash or not.
pub async fn slug_of_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<String>, DbError> {
    let sql = "SELECT slug FROM items WHERE id = ?";
    Ok(sqlx::query_scalar(sql)
        .bind(id)
        .fetch_optional(conn)
        .await?)
}

/// `base`, or `base-2` and so on: a slug an item of this collection can have.
pub async fn free_slug_in(
    conn: &mut SqliteConnection,
    collection: &Collection,
    base: &str,
) -> Result<String, DbError> {
    let mut numbers = Numbers::default();
    while let Some(slug) = numbers.next(base) {
        let found = slug_in_the_way(conn, collection, &slug, None).await?;
        numbers.tried(found.is_none());
    }
    let found = numbers.found(base);
    found.ok_or_else(|| crate::addresses::none_free(base))
}

/// Whether a page or an item has this id, in the trash or not.
pub async fn id_taken_in(conn: &mut SqliteConnection, id: &str) -> Result<bool, DbError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM items WHERE id = ?1 UNION ALL
                              SELECT 1 FROM pages WHERE id = ?1)";
    Ok(sqlx::query_scalar(sql).bind(id).fetch_one(conn).await?)
}

pub async fn create(pool: &SqlitePool, item: Item) -> Result<Item, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let out = create_in(&mut tx, item).await?;
    tx.commit().await?;
    Ok(out)
}

/// Store a new item. With the status `Published` it goes live at once; `live`
/// may then say since when. The caller has checked that this is allowed.
pub async fn create_in(conn: &mut SqliteConnection, mut item: Item) -> Result<Item, DbError> {
    let collection = collections::get_in(conn, &item.collection_id)
        .await?
        .ok_or(DbError::NotFound)?;
    let fields = list_fields_on(conn, &item.collection_id).await?;
    normalize(&mut item, &fields, None);
    item.validate(&fields)?;
    check_new_links(conn, &fields, &item, None).await?;
    check_slug(conn, &collection, &item.slug, None).await?;
    let now = now_ms();
    if item.updated_at == 0 {
        item.updated_at = now;
    }
    if item.created_at == 0 {
        item.created_at = item.updated_at;
    }
    sqlx::query(
        "INSERT INTO items (id, collection_id, slug, data_json, seo_json, position, created_at,
                            created_by, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5,
                 (SELECT coalesce(max(position), 0) + 1 FROM items WHERE collection_id = ?2),
                 ?6, ?7, ?8)",
    )
    .bind(&item.id)
    .bind(&item.collection_id)
    .bind(&item.slug)
    .bind(serde_json::to_string(&item.data)?)
    .bind(serde_json::to_string(&item.seo)?)
    .bind(item.created_at)
    .bind(&item.created_by)
    .bind(item.updated_at)
    .execute(&mut *conn)
    .await?;
    let target = Target::item(&item.id);
    let online = (item.status == ItemStatus::Published).then_some(match &item.live {
        Some(live) => (live.published_at, live.first_published_at),
        None => (item.updated_at, item.updated_at),
    });
    let made = item.created_by.iter().map(|user| pending::Who {
        user_id: user.clone(),
        edits: 1,
        // What visitors have from the start was not written after it.
        at: online.map_or(now, |(at, _)| at),
        ..pending::Who::default()
    });
    pending::made_in(conn, &target, made.collect()).await?;
    if let Some(user) = &item.created_by {
        crate::approvals::note_editor(conn, &Target::item(&item.id), user).await?;
    }
    if let Some((at, first)) = online {
        published::put_item_live(conn, &item, at, first).await?;
    }
    get_in(conn, &item.id).await?.ok_or(DbError::NotFound)
}

pub async fn get(pool: &SqlitePool, id: &str) -> Result<Option<Item>, DbError> {
    let mut conn = pool.acquire().await?;
    get_in(&mut conn, id).await
}

/// `None` for an item in the trash.
pub async fn get_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Item>, DbError> {
    let item = get_any_in(conn, id).await?;
    Ok(item.filter(|i| i.deleted_at.is_none()))
}

/// Also finds items in the trash.
pub async fn get_any_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Item>, DbError> {
    let row: Option<ItemRow> = sqlx::query_as(columns!("SELECT", "FROM items i WHERE i.id = ?"))
        .bind(id)
        .fetch_optional(conn)
        .await?;
    row.map(to_item).transpose()
}

/// Mark an item as one that came with a starter, until somebody edits it.
pub async fn mark_sample_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE items SET sample = 1 WHERE id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// An item to show a template with: the newest one online, else the newest. One
/// in the language of the template comes first, whose folder is in `path`.
pub async fn sample_in(
    conn: &mut SqliteConnection,
    collection_id: &str,
    path: &str,
) -> Result<Option<String>, DbError> {
    let folder = match path.split_once('/') {
        Some((folder, _)) => format!("{folder}/"),
        None => String::new(),
    };
    // By date an index has the first one. Only without one online in the
    // language are all of them compared.
    let online: Option<String> = sqlx::query_scalar(
        "SELECT id FROM items INDEXED BY items_first_published_idx
         WHERE collection_id = ?1 AND deleted_at IS NULL AND published_at IS NOT NULL
           AND CASE WHEN ?2 = '' THEN instr(slug, '/') = 0
                    ELSE substr(slug, 1, length(?2)) = ?2 END
         ORDER BY first_published_at DESC, updated_at DESC, id LIMIT 1",
    )
    .bind(collection_id)
    .bind(&folder)
    .fetch_optional(&mut *conn)
    .await?;
    if online.is_some() {
        return Ok(online);
    }
    Ok(sqlx::query_scalar(
        "SELECT id FROM items WHERE collection_id = ?1 AND deleted_at IS NULL
         ORDER BY CASE WHEN ?2 = '' THEN instr(slug, '/') > 0
                       ELSE substr(slug, 1, length(?2)) <> ?2 END,
                  published_at IS NULL, first_published_at DESC, updated_at DESC, id LIMIT 1",
    )
    .bind(collection_id)
    .bind(folder)
    .fetch_optional(conn)
    .await?)
}

pub async fn list(
    pool: &SqlitePool,
    collection_id: &str,
    status: Option<ItemStatus>,
    after_slug: Option<&str>,
    limit: i64,
) -> Result<(Vec<Item>, bool), DbError> {
    // Item slugs are never empty, so "" means "from the start". `slug > ?`
    // seeks the unique index instead of reading every earlier row.
    let limit = clamp_limit(limit);
    let mut rows = sqlx::query_as::<_, ItemRow>(columns!(
        "SELECT",
        "FROM items i
         WHERE i.collection_id = ?1 AND i.slug > ?2 AND i.deleted_at IS NULL
           AND (?3 IS NULL OR i.status = ?3)
         ORDER BY i.slug LIMIT ?4"
    ))
    .bind(collection_id)
    .bind(after_slug.unwrap_or(""))
    .bind(status.map(ItemStatus::as_str))
    .bind(limit + 1)
    .fetch(pool);
    let mut out = Vec::new();
    let mut bytes = 0;
    while let Some(row) = rows.try_next().await? {
        if out.len() as i64 == limit || bytes > MAX_PAGE_BYTES {
            return Ok((out, true));
        }
        bytes += row.len();
        out.push(to_item(row)?);
    }
    Ok((out, false))
}

/// Store a whole item as older API clients send it: the draft, and what
/// `status` says about the live version. An item that stays published goes
/// live with the new content.
pub async fn update(pool: &SqlitePool, item: Item) -> Result<Item, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let status = item.status;
    let out = update_by(&mut tx, &item, &Author::default()).await?;
    let target = Target::item(&out.id);
    match (status, out.status) {
        (ItemStatus::Published, _) => {
            published::publish_in(&mut tx, &target, published::Approval::Bypassed, None).await?;
        }
        (ItemStatus::Draft, ItemStatus::Published) => {
            published::unpublish_in(&mut tx, &target).await?;
        }
        _ => {}
    }
    let out = get_in(&mut tx, &out.id).await?.ok_or(DbError::NotFound)?;
    tx.commit().await?;
    Ok(out)
}

/// Replace the draft and record who did it. The live version stays. `item`
/// must have been read on `conn` in the same transaction.
pub async fn update_by(
    conn: &mut SqliteConnection,
    item: &Item,
    by: &Author<'_>,
) -> Result<Item, DbError> {
    let (stored, next) = checked_in(conn, item).await?;
    if let Some(user) = by.user {
        crate::locations::check_own_in(conn, &stored, &next, user).await?;
    }
    if (&next.slug, &next.data, &next.seo) != (&stored.slug, &stored.data, &stored.seo) {
        let (times, target) = ((stored.updated_at, now_ms()), Target::item(&stored.id));
        versions::hourly_in(conn, &target, times, || snapshot(&stored)).await?;
    }
    write_in(conn, &stored, next, by).await
}

/// Content of a saved version.
pub(crate) fn snapshot(item: &Item) -> Value {
    json!({ "slug": item.slug, "data": item.data, "seo": item.seo })
}

/// The stored item, and it with the content of `item`, ready to be written.
async fn checked_in(conn: &mut SqliteConnection, item: &Item) -> Result<(Item, Item), DbError> {
    let stored = get_in(conn, &item.id).await?.ok_or(DbError::NotFound)?;
    let fields = list_fields_on(conn, &stored.collection_id).await?;
    let mut next = Item {
        slug: item.slug.clone(),
        data: item.data.clone(),
        seo: item.seo.clone(),
        ..stored.clone()
    };
    normalize(&mut next, &fields, Some(&stored));
    next.validate(&fields)?;
    check_new_links(conn, &fields, &next, Some(&stored)).await?;
    if next.slug != stored.slug {
        let collection = collections::get_in(conn, &stored.collection_id)
            .await?
            .ok_or(DbError::NotFound)?;
        let own = Target::item(&stored.id);
        check_slug(conn, &collection, &next.slug, Some(&own)).await?;
        let site = &collection.site_id;
        crate::translations::check_move_in(conn, site, &stored.id, &next.slug).await?;
    }
    crate::locations::check_pages_in(conn, Some(&stored), &next).await?;
    Ok((stored, next))
}

/// [`update_by`] for an item that is still being brought in from somewhere
/// else: the time of its last change there stays.
pub async fn complete_in(
    conn: &mut SqliteConnection,
    item: &Item,
    by: &Author<'_>,
) -> Result<Item, DbError> {
    let (stored, next) = checked_in(conn, item).await?;
    let mut out = write_in(conn, &stored, next, by).await?;
    // Never older than what visitors see, or its changes would not be noticed.
    let live = out.live.as_ref().map_or(0, |live| live.published_at);
    out.updated_at = item.updated_at.max(live);
    sqlx::query("UPDATE items SET updated_at = ? WHERE id = ?")
        .bind(out.updated_at)
        .bind(&item.id)
        .execute(conn)
        .await?;
    Ok(out)
}

/// The write itself, for callers that already checked the values.
pub(crate) async fn write_in(
    conn: &mut SqliteConnection,
    stored: &Item,
    next: Item,
    by: &Author<'_>,
) -> Result<Item, DbError> {
    if (&next.slug, &next.data, &next.seo) == (&stored.slug, &stored.data, &stored.seo) {
        return Ok(stored.clone());
    }
    // What visitors see is written again letter by letter, so that both compare
    // equal in SQL.
    let live = next.live.as_ref();
    let same = live.is_some_and(|l| (&l.data, &l.seo) == (&next.data, &next.seo));
    sqlx::query(match same {
        true => {
            "UPDATE items SET slug = ?1, data_json = published_data_json,
                 seo_json = published_seo_json, updated_at = ?4, sample = 0
             WHERE id = ?5 AND deleted_at IS NULL"
        }
        false => {
            "UPDATE items SET slug = ?1, data_json = ?2, seo_json = ?3, updated_at = ?4, sample = 0
             WHERE id = ?5 AND deleted_at IS NULL"
        }
    })
    .bind(&next.slug)
    .bind(serde_json::to_string(&next.data)?)
    .bind(serde_json::to_string(&next.seo)?)
    .bind(now_ms())
    .bind(&next.id)
    .execute(&mut *conn)
    .await?;
    if next.slug != stored.slug {
        let (from, to) = (&stored.slug, Some(&*next.slug));
        follow_in(conn, &next.collection_id, from, to).await?;
    }
    let target = Target::item(&next.id);
    let before = (stored.revision, Text::of_item(stored));
    revisions::sign_in(conn, &target, before, &Text::of_item(&next), by).await?;
    get_in(conn, &next.id).await?.ok_or(DbError::NotFound)
}

/// Move an item to the trash and take it off the site. Returns the schedule
/// this cancelled, so that the person who set it can be told.
pub async fn trash_in(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<Option<crate::schedules::Cancelled>, DbError> {
    published::keep_address_in(conn, &Target::item(id)).await?;
    crate::pending::unpublished_in(conn, &Target::item(id)).await?;
    let done = sqlx::query(
        "UPDATE items SET deleted_at = ?, published_slug = NULL, published_data_json = NULL,
             published_seo_json = NULL, published_at = NULL
         WHERE id = ? AND deleted_at IS NULL",
    )
    .bind(now_ms())
    .bind(id)
    .execute(&mut *conn)
    .await?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    crate::webhooks::call_off_all_in(conn, &Target::item(id)).await?;
    crate::schedules::cancel_in(conn, &Target::item(id)).await
}

/// Bring an item back from the trash as a draft.
pub async fn restore_in(conn: &mut SqliteConnection, id: &str) -> Result<Item, DbError> {
    let done =
        sqlx::query("UPDATE items SET deleted_at = NULL WHERE id = ? AND deleted_at IS NOT NULL")
            .bind(id)
            .execute(&mut *conn)
            .await?;
    if done.rows_affected() == 0 {
        return Err(DbError::NotFound);
    }
    get_in(conn, id).await?.ok_or(DbError::NotFound)
}

/// Remove an item for good. Only from the trash.
pub async fn purge_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    let was: Option<(String, String)> =
        sqlx::query_as("SELECT collection_id, slug FROM items WHERE id = ?")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?;
    let old = redirects::sources_of(conn, &Target::item(id)).await?;
    crate::locations::close_in(conn, id).await?;
    let done = sqlx::query("DELETE FROM items WHERE id = ? AND deleted_at IS NOT NULL")
        .bind(id)
        .execute(&mut *conn)
        .await?;
    let Some((collection, slug)) = was.filter(|_| done.rows_affected() > 0) else {
        return Err(DbError::NotFound);
    };
    follow_in(conn, &collection, &slug, None).await?;
    if let Some(collection) = collections::get_in(conn, &collection).await? {
        for path in old {
            menus::follow_in(conn, &collection.site_id, &path, None).await?;
        }
    }
    Ok(())
}

/// Take what the menu says about an item along.
async fn follow_in(
    conn: &mut SqliteConnection,
    collection: &str,
    from: &str,
    to: Option<&str>,
) -> Result<(), DbError> {
    let Some(collection) = collections::get_in(conn, collection).await? else {
        return Ok(());
    };
    let Some(from) = collection.path_of(from) else {
        return Ok(());
    };
    let to = to.and_then(|to| collection.path_of(to));
    menus::follow_in(conn, &collection.site_id, &from, to.as_deref()).await?;
    Ok(())
}

pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    let mut conn = crate::turn(pool).await?;
    delete_in(&mut conn, id).await
}

/// Remove an item for good, whether or not it is in the trash.
pub async fn delete_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    crate::locations::close_in(conn, id).await?;
    let done = sqlx::query("DELETE FROM items WHERE id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    match done.rows_affected() {
        0 => Err(DbError::NotFound),
        _ => Ok(()),
    }
}

/// Items whose text holds the bound id somewhere, in the collections that
/// [`pointing`] names.
macro_rules! mentions {
    () => {
        "FROM items i WHERE i.id <> ?1 AND i.deleted_at IS NULL
           AND i.collection_id IN (SELECT value FROM json_each(?2))
           AND (instr(i.data_json, ?1) > 0 OR instr(ifnull(i.published_data_json, ''), ?1) > 0)
         ORDER BY i.collection_id, i.slug"
    };
}

/// An item that points at another one.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Referrer {
    pub id: String,
    pub collection_id: String,
    pub collection: String,
    pub title: String,
    /// Where: a field key, or `steps[2].author` inside a repeater.
    pub field: String,
    /// The published version points there too.
    pub live: bool,
}

/// The collections with a field that takes items of the one that `id` is in,
/// as JSON. Mostly there are none, and then no item has to be read.
async fn pointing(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<Option<(Vec<Shape>, String)>, DbError> {
    let own: Option<(String, String)> = sqlx::query_as(
        "SELECT c.site_id, c.slug FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE i.id = ?",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((site, slug)) = own else {
        return Ok(None);
    };
    let mut schema = published::site_schema_in(conn, &site).await?;
    let points = |field: &Field| {
        let mut subs = field.options.fields.iter();
        field.refers_to() == Some(&slug)
            || subs.any(|s| s.field_type.refers() && s.options.collection.as_deref() == Some(&slug))
    };
    schema.retain(|shape| shape.fields.iter().any(points));
    if schema.is_empty() {
        return Ok(None);
    }
    let ids: Vec<&str> = schema.iter().map(|s| s.collection.id.as_str()).collect();
    let ids = serde_json::to_string(&ids)?;
    Ok(Some((schema, ids)))
}

/// Items that point at `id`, in their draft or live. Those in the trash are
/// left out.
pub async fn referrers_in(conn: &mut SqliteConnection, id: &str) -> Result<Vec<Referrer>, DbError> {
    let Some((schema, within)) = pointing(conn, id).await? else {
        return Ok(Vec::new());
    };
    let watch = Watch::over(conn).await?;
    let mut out = Vec::new();
    // A tag can be on ten thousand articles. One after the other, and without
    // their texts.
    let mut rows = sqlx::query_as::<_, ItemRow>(columns!("SELECT", mentions!()))
        .bind(id)
        .bind(within)
        .fetch(&mut *conn);
    while let Some(mut row) = rows.try_next().await? {
        let own = |shape: &&Shape| shape.collection.id == row.collection_id;
        let Some(Shape { collection, fields }) = schema.iter().find(own) else {
            continue;
        };
        row.keep(&|key| {
            let points = |f: &Field| f.field_type.refers() || f.field_type == FieldType::Repeater;
            collection.title_field.as_deref() == Some(key)
                || fields.iter().any(|f| f.key == key && points(f))
        })?;
        let item = to_item(row)?;
        let at = |data: &Data| {
            let links = value::references(fields, data).into_iter();
            links.filter(|l| l.id == id).map(|l| l.field).next()
        };
        let live = item.live.as_ref().and_then(|l| at(&l.data));
        if let Some(field) = at(&item.data).or_else(|| live.clone()) {
            out.push(Referrer {
                title: item.title(collection),
                collection: collection.slug.clone(),
                live: live.is_some(),
                id: item.id,
                collection_id: item.collection_id,
                field,
            });
        }
    }
    drop(rows);
    watch.done(conn).await?;
    Ok(out)
}

/// Take every reference to `id` out of other items: out of the drafts, signed
/// by `by`, and out of what is live.
pub async fn detach_in(
    conn: &mut SqliteConnection,
    id: &str,
    by: &Author<'_>,
) -> Result<usize, DbError> {
    let Some((_, within)) = pointing(conn, id).await? else {
        return Ok(0);
    };
    let mut changed = 0;
    let ids: Vec<String> = sqlx::query_scalar(concat!("SELECT i.id ", mentions!()))
        .bind(id)
        .bind(within)
        .fetch_all(&mut *conn)
        .await?;
    for other in ids {
        let Some(item) = get_in(conn, &other).await? else {
            continue;
        };
        let fields = list_fields_on(conn, &item.collection_id).await?;
        let mut hit = false;
        if let Some(mut live) = item.live.clone() {
            if value::detach(&fields, &mut live.data, id) {
                sqlx::query("UPDATE items SET published_data_json = ? WHERE id = ?")
                    .bind(serde_json::to_string(&live.data)?)
                    .bind(&item.id)
                    .execute(&mut *conn)
                    .await?;
                hit = true;
            }
        }
        let mut next = item.clone();
        if value::detach(&fields, &mut next.data, id) {
            write_in(conn, &item, next, by).await?;
            hit = true;
        }
        changed += usize::from(hit);
    }
    Ok(changed)
}

/// Put these items, in this order, right behind the item `after`, or in front
/// of all others. The rest keep the order they had. Ids of other collections
/// are refused, and so is another order of what head office keeps as it is.
/// Nothing else gives stored items another place, except head office itself.
///
/// Everybody who saves waits for this, so it writes as few items as it can.
pub async fn order_in(
    conn: &mut SqliteConnection,
    collection_id: &str,
    ids: &[String],
    after: Option<&str>,
) -> Result<(), DbError> {
    let asked: Vec<&str> = ids.iter().map(String::as_str).chain(after).collect();
    let mut moved: Vec<i64> = sqlx::query_scalar(
        "SELECT i.rowid FROM json_each(?) v CROSS JOIN items i ON i.id = v.value
         WHERE i.collection_id = ? ORDER BY v.key",
    )
    .bind(serde_json::to_string(&asked)?)
    .bind(collection_id)
    .fetch_all(&mut *conn)
    .await?;
    let named: HashSet<i64> = moved.iter().copied().collect();
    // Unknown, named twice, or behind itself.
    if named.len() != asked.len() {
        return Err(DbError::NotFound);
    }
    let after = after.and_then(|_| moved.pop());
    let mut stored = numbers_in(conn, collection_id, false).await?;
    if stored.windows(2).any(|two| two[0].1 == two[1].1) {
        stored = numbers_in(conn, collection_id, true).await?;
    }
    let numbers: HashMap<i64, i64> = stored.iter().copied().collect();
    let moving: HashSet<i64> = moved.iter().copied().collect();
    let mut order: Vec<i64> = stored.iter().map(|(row, _)| *row).collect();
    order.retain(|row| !moving.contains(row));
    let at = after.and_then(|after| order.iter().position(|row| *row == after));
    let at = at.map_or(0, |at| at + 1);
    order.splice(at..at, moved);
    let had = stored.iter().map(|(row, _)| *row);
    brand::home::check_order_in(conn, collection_id, had, &order).await?;
    let had: Vec<i64> = order.iter().map(|row| numbers[row]).collect();
    let new: Vec<(i64, i64)> = renumber(&had)
        .into_iter()
        .map(|(at, number)| (order[at], number))
        .collect();
    sqlx::query(
        "UPDATE items SET position = v.value ->> 1 FROM json_each(?) v
         WHERE items.rowid = v.value ->> 0",
    )
    .bind(serde_json::to_string(&new)?)
    .execute(conn)
    .await?;
    Ok(())
}

/// The rows of a collection with their positions, in order. An index has all of
/// it, but not what comes first of `equal` positions: that reads every item.
async fn numbers_in(
    conn: &mut SqliteConnection,
    collection_id: &str,
    equal: bool,
) -> Result<Vec<(i64, i64)>, DbError> {
    let sql = if equal {
        "SELECT rowid, position FROM items WHERE collection_id = ? ORDER BY position, slug"
    } else {
        "SELECT rowid, position FROM items WHERE collection_id = ? ORDER BY position"
    };
    let rows = sqlx::query_as(sql).bind(collection_id).fetch_all(conn);
    Ok(rows.await?)
}

/// `had` are the positions of items in the order that they shall have. Says
/// which of them need another one, so that each is higher than the one before.
/// They are as few as possible, unless more of them make room for later.
fn renumber(had: &[i64]) -> Vec<(usize, i64)> {
    /// Room that is left at both ends, for what is put in between later.
    const GAP: i64 = 1 << 10;
    /// So many items are written soon, and need no room for later.
    const FEW: usize = 100;
    /// Up to here a position is exact in JSON and in every browser.
    const MOST: i64 = 1 << 53;
    // Two items can keep their positions if there is one for each between them:
    // if the position less the place does not go down. What keeps is the
    // longest row of those. `ends[n]` is the best end of a row of n + 1.
    let slack: Vec<i64> = (0..)
        .zip(had)
        .map(|(at, had)| had.saturating_sub(at))
        .collect();
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = vec![None; had.len()];
    for at in (0..had.len()).filter(|at| (-MOST..=MOST).contains(&had[*at])) {
        let long = ends.partition_point(|end| slack[*end] <= slack[at]);
        before[at] = long.checked_sub(1).map(|long| ends[long]);
        match ends.get_mut(long) {
            Some(end) => *end = at,
            None => ends.push(at),
        }
    }
    let mut keep: Vec<usize> =
        std::iter::successors(ends.last().copied(), |at| before[*at]).collect();
    keep.reverse();
    // Many that are put close together between two that keep would be written
    // again the next time. There is always room towards an end, so all up to the
    // nearer one get another position too, if that is not much more.
    let many = keep.windows(2).map(|two| (two[0], two[1]));
    let many = many
        .filter(|(low, high)| high - low > FEW && had[*high] - had[*low] < 2 * (high - low) as i64);
    if let Some((low, high)) = many.max_by_key(|(low, high)| high - low) {
        let behind = had.len() - high;
        if low.min(behind) <= 2 * (high - low) {
            match low < behind {
                true => keep.retain(|at| *at >= high),
                false => keep.retain(|at| *at <= low),
            }
        }
    }
    let mut out = Vec::with_capacity(had.len() - keep.len());
    let mut from = 0;
    let mut low = None;
    for end in keep.into_iter().map(Some).chain([None]) {
        let to = end.unwrap_or(had.len());
        let high = end.map(|end| had[end]);
        let many = (to - from) as i64;
        let (start, step) = match (low, high) {
            (Some(low), Some(high)) => (low, (high - low) / (many + 1)),
            (None, Some(high)) => (high - GAP * (many + 1), GAP),
            (low, None) => (low.unwrap_or(0), GAP),
        };
        out.extend((from..to).zip(1..).map(|(at, n)| (at, start + step * n)));
        (from, low) = (to + 1, high);
    }
    if out.iter().any(|(_, new)| !(-MOST..=MOST).contains(new)) {
        out = (0..had.len()).zip(1..).collect();
    }
    out.retain(|(at, new)| had[*at] != *new);
    out
}

/// The path of the live version, if its collection has item pages.
pub async fn live_path_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<String>, DbError> {
    let sql = match target.kind {
        TargetKind::Page => {
            "SELECT published_slug FROM pages
             WHERE id = ? AND published_at IS NOT NULL AND deleted_at IS NULL
               AND page_kind = 'page'"
        }
        TargetKind::Item => {
            concat!(
                "SELECT ",
                crate::item_path!("c.route", "i.published_slug"),
                " FROM items i JOIN collections c ON c.id = i.collection_id
                 WHERE i.id = ? AND i.published_at IS NOT NULL AND i.deleted_at IS NULL"
            )
        }
    };
    let path: Option<Option<String>> = sqlx::query_scalar(sql)
        .bind(&target.id)
        .fetch_optional(conn)
        .await?;
    Ok(path.flatten())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{sites, test_pool};
    use gesso_core::content::{new_id, Site};
    use serde_json::{json, Map};

    /// A site with one collection of these fields.
    pub(crate) struct Posts {
        pub pool: SqlitePool,
        pub collection: Collection,
        pub fields: Vec<Field>,
    }

    pub(crate) fn field(key: &str, field_type: FieldType, options: Value) -> Field {
        Field {
            id: new_id(),
            name: key.into(),
            key: key.into(),
            field_type,
            options: serde_json::from_value(options).unwrap(),
            ..Field::default()
        }
    }

    pub(crate) async fn posts(fields: Vec<Field>) -> Posts {
        let pool = test_pool().await;
        let site = Site {
            id: new_id(),
            name: "Acme".into(),
            domain: "acme.test".into(),
            settings: Map::new(),
            created_at: 0,
        };
        let site = sites::create(&pool, site).await.unwrap();
        add_collection(&pool, &site.id, "posts", fields).await
    }

    async fn add_collection(
        pool: &SqlitePool,
        site: &str,
        slug: &str,
        mut fields: Vec<Field>,
    ) -> Posts {
        let collection = Collection {
            id: new_id(),
            site_id: site.into(),
            name: slug.into(),
            slug: slug.into(),
            ..Collection::default()
        };
        for (i, f) in fields.iter_mut().enumerate() {
            f.collection_id = collection.id.clone();
            f.position = i as i64;
        }
        collections::create_with_fields(pool, &collection, &fields)
            .await
            .unwrap();
        let collection = collections::get(pool, &collection.id).await;
        Posts {
            pool: pool.clone(),
            collection: collection.unwrap().unwrap(),
            fields,
        }
    }

    impl Posts {
        pub(crate) async fn try_add(
            &self,
            slug: &str,
            status: ItemStatus,
            data: Value,
        ) -> Result<Item, DbError> {
            let item = Item {
                id: new_id(),
                collection_id: self.collection.id.clone(),
                slug: slug.into(),
                data: data.as_object().unwrap().clone(),
                status,
                ..Item::default()
            };
            create(&self.pool, item).await
        }

        pub(crate) async fn add(&self, slug: &str, status: ItemStatus, data: Value) -> Item {
            self.try_add(slug, status, data).await.unwrap()
        }

        pub(crate) async fn get(&self, slug: &str) -> Item {
            let all = list(&self.pool, &self.collection.id, None, None, 200).await;
            let found = all.unwrap().0.into_iter().find(|i| i.slug == slug);
            found.unwrap()
        }

        pub(crate) async fn save(&self, item: &Item) -> Item {
            let mut tx = begin_immediate(&self.pool).await.unwrap();
            let saved = update_by(&mut tx, item, &Author::default()).await.unwrap();
            tx.commit().await.unwrap();
            saved
        }
    }

    async fn simple() -> Posts {
        posts(vec![
            field("title", FieldType::Text, json!({})),
            field("body", FieldType::RichText, json!({})),
        ])
        .await
    }

    fn problems(err: DbError) -> Vec<(String, &'static str)> {
        match err {
            DbError::Validation(ValidationError::Item(list)) => {
                list.into_iter().map(|p| (p.field, p.code)).collect()
            }
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn an_edit_waits_for_a_publish_and_counts_a_revision() {
        let posts = simple().await;
        let item = posts
            .add("a", ItemStatus::Published, json!({ "title": "A" }))
            .await;
        assert_eq!(item.revision, 1);
        let mut edit = item.clone();
        edit.data.insert("title".into(), json!("B"));
        edit.slug = "b".into();
        edit.seo.insert("title".into(), json!("Search me"));
        let saved = posts.save(&edit).await;
        assert_eq!(saved.revision, 2);
        assert!(saved.has_unpublished_edits());
        let mut conn = posts.pool.acquire().await.unwrap();
        let live = published::all_items(&mut conn, &posts.collection.id).await;
        drop(conn);
        let live = live.unwrap();
        assert_eq!((&*live[0].slug, &live[0].data["title"]), ("a", &json!("A")));
        // Saving the same again is not an edit.
        assert_eq!(posts.save(&saved).await.revision, 2);

        let done = published::publish_item(&posts.pool, &item.id)
            .await
            .unwrap();
        assert!(!done.has_unpublished_edits());
        let first = item.live.unwrap().first_published_at;
        assert_eq!(done.live.unwrap().first_published_at, first);
    }

    #[tokio::test]
    async fn rich_text_is_clean_in_storage_and_an_untouched_one_stays() {
        let posts = simple().await;
        let data = json!({ "title": "A", "body": "<p>x</p><script>alert(1)</script>" });
        let item = posts.add("a", ItemStatus::Draft, data).await;
        assert_eq!(item.data["body"], "<p>x</p>");
        // Markup from before the rules changed is only cleaned with an edit.
        sqlx::query("UPDATE items SET data_json = ? WHERE id = ?")
            .bind(r#"{"body":"<p class=\"old\">x</p>","title":"A"}"#)
            .bind(&item.id)
            .execute(&posts.pool)
            .await
            .unwrap();
        let mut item = posts.get("a").await;
        item.data.insert("title".into(), json!("B"));
        assert_eq!(
            posts.save(&item).await.data["body"],
            "<p class=\"old\">x</p>"
        );
    }

    #[tokio::test]
    async fn publishing_names_every_problem_at_once() {
        let authors = posts(vec![field("title", FieldType::Text, json!({}))]).await;
        let mut title = field(
            "title",
            FieldType::Text,
            json!({ "min": 3, "unique": true }),
        );
        title.required = true;
        let fields = vec![
            title,
            field("mail", FieldType::Email, json!({})),
            field("cover", FieldType::Image, json!({})),
            field("by", FieldType::Reference, json!({ "collection": "posts" })),
        ];
        let site = authors.collection.site_id.clone();
        let books = add_collection(&authors.pool, &site, "books", fields).await;
        let ann = authors
            .add("ann", ItemStatus::Draft, json!({ "title": "Ann" }))
            .await;
        let first = json!({ "title": "Same", "by": ann.id });
        books.add("one", ItemStatus::Published, first).await;
        let second = json!({
            "title": "Same", "mail": "nobody", "cover": "a".repeat(64), "by": ann.id,
        });
        let second = books.add("two", ItemStatus::Draft, second).await;
        let mut tx = begin_immediate(&books.pool).await.unwrap();
        delete_in(&mut tx, &ann.id).await.unwrap();
        tx.commit().await.unwrap();
        let err = published::publish_item(&books.pool, &second.id).await;
        assert_eq!(
            problems(err.unwrap_err()),
            [
                ("mail".into(), "format"),
                ("by".into(), "missing_reference"),
                ("cover".into(), "missing_media"),
                ("title".into(), "duplicate"),
            ]
        );
        // Another file cannot stand in for an image.
        let film = "b".repeat(64);
        let new = crate::media::NewMedia {
            id: &film,
            kind: "video",
            mime: "video/mp4",
            ext: "mp4",
            bytes: 1,
            width: 0,
            height: 0,
            duration_ms: None,
            original_name: "film.mp4",
            alt: "",
            uploaded_by: None,
            variants: &[],
        };
        crate::media::insert(&books.pool, &new).await.unwrap();
        let wrong = json!({ "title": "Film", "cover": film });
        let wrong = books.add("film", ItemStatus::Draft, wrong).await;
        let err = published::publish_item(&books.pool, &wrong.id).await;
        let found = problems(err.unwrap_err());
        assert!(
            found.contains(&("cover".into(), "wrong_media")),
            "{found:?}"
        );
        // A draft may be unfinished, but not nonsense.
        books.add("three", ItemStatus::Draft, json!({})).await;
        let err = books
            .try_add("four", ItemStatus::Draft, json!({ "title": 4, "x": 1 }))
            .await;
        assert_eq!(
            problems(err.unwrap_err()),
            [("x".into(), "unknown"), ("title".into(), "type")]
        );
        // A new link has to lead somewhere, and to the right collection.
        let one = books.get("one").await;
        let mut two = books.get("two").await;
        two.data.insert("by".into(), json!(one.id));
        let mut tx = begin_immediate(&books.pool).await.unwrap();
        let err = update_by(&mut tx, &two, &Author::default()).await;
        assert_eq!(
            problems(err.unwrap_err()),
            [("by".into(), "missing_reference")]
        );
    }

    #[tokio::test]
    async fn what_others_point_at_is_found_and_can_be_detached() {
        let people = posts(vec![field("title", FieldType::Text, json!({}))]).await;
        let site = people.collection.site_id.clone();
        let refs = json!({ "collection": "posts" });
        let row = json!([
            { "key": "who", "name": "Who", "type": "ref", "options": { "collection": "posts" } },
            { "key": "role", "name": "Role", "type": "text" },
        ]);
        let fields = vec![
            field("title", FieldType::Text, json!({})),
            field("by", FieldType::Reference, refs.clone()),
            field("with", FieldType::MultiRef, refs),
            field("cast", FieldType::Repeater, json!({ "fields": row })),
        ];
        let films = add_collection(&people.pool, &site, "films", fields).await;
        let ann = people
            .add("ann", ItemStatus::Draft, json!({ "title": "Ann" }))
            .await;
        let bo = people.add("bo", ItemStatus::Draft, json!({})).await;
        let data = json!({
            "title": "Film", "by": ann.id, "with": [bo.id, ann.id],
            "cast": [{ "who": ann.id, "role": "Lead" }],
        });
        films.add("film", ItemStatus::Published, data).await;
        let mut film = films.get("film").await;
        film.data.remove("by");
        let film = films.save(&film).await;

        let mut tx = begin_immediate(&people.pool).await.unwrap();
        let users = referrers_in(&mut tx, &ann.id).await.unwrap();
        assert_eq!(users.len(), 1);
        assert_eq!((&*users[0].title, users[0].live), ("Film", true));
        let n = detach_in(&mut tx, &ann.id, &Author::default()).await;
        assert_eq!(n.unwrap(), 1);
        assert!(referrers_in(&mut tx, &ann.id).await.unwrap().is_empty());
        tx.commit().await.unwrap();
        let film = get(&people.pool, &film.id).await.unwrap().unwrap();
        for data in [&film.data, &film.live.as_ref().unwrap().data] {
            assert_eq!(data.get("by"), None);
            assert_eq!(data["with"], json!([bo.id]));
            assert_eq!(data["cast"], json!([{ "role": "Lead" }]));
        }
    }

    #[tokio::test]
    async fn the_trash_takes_an_item_off_the_site_and_gives_it_back_as_a_draft() {
        let posts = simple().await;
        let item = posts
            .add("a", ItemStatus::Published, json!({ "title": "A" }))
            .await;
        let mut tx = begin_immediate(&posts.pool).await.unwrap();
        assert!(matches!(
            purge_in(&mut tx, &item.id).await,
            Err(DbError::NotFound)
        ));
        trash_in(&mut tx, &item.id).await.unwrap();
        assert!(get_in(&mut tx, &item.id).await.unwrap().is_none());
        tx.commit().await.unwrap();
        // A new item can have its address. What is in the trash steps aside.
        let new = posts.add("a", ItemStatus::Draft, json!({})).await;
        assert_eq!(new.slug, "a");
        let mut tx = begin_immediate(&posts.pool).await.unwrap();
        let back = restore_in(&mut tx, &item.id).await.unwrap();
        assert!(back.live.is_none() && back.data["title"] == "A");
        assert_eq!(back.slug, "a-2");
        trash_in(&mut tx, &item.id).await.unwrap();
        purge_in(&mut tx, &item.id).await.unwrap();
        assert!(get_any_in(&mut tx, &item.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_schedule_publishes_an_item_or_says_why_not() {
        let mut title = field("title", FieldType::Text, json!({}));
        title.required = true;
        let posts = posts(vec![title]).await;
        let user = gesso_core::content::new_id();
        sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES (?, 'U', 'owner', 0)")
            .bind(&user)
            .execute(&posts.pool)
            .await
            .unwrap();
        let good = posts
            .add("good", ItemStatus::Draft, json!({ "title": "Good" }))
            .await;
        let bad = posts.add("bad", ItemStatus::Draft, json!({})).await;
        let mut conn = posts.pool.acquire().await.unwrap();
        for item in [&good, &bad] {
            let target = Target::item(&item.id);
            crate::schedules::set_in(&mut conn, &target, &user, "2020-01-01T00:00:00Z", 5)
                .await
                .unwrap();
        }
        drop(conn);
        crate::schedules::run_due(&posts.pool, 10, || ())
            .await
            .unwrap();
        assert!(posts.get("good").await.live.is_some());
        assert!(posts.get("bad").await.live.is_none());
        let kept: Vec<String> = sqlx::query_scalar("SELECT target_id FROM versions")
            .fetch_all(&posts.pool)
            .await
            .unwrap();
        assert_eq!(
            kept,
            std::slice::from_ref(&good.id),
            "what went live is in the history"
        );
        let ended = crate::schedules::unreported(&posts.pool).await.unwrap();
        let bad = ended.iter().find(|o| o.target.id == bad.id).unwrap();
        assert_eq!(bad.status, "failed");
        assert_eq!(
            bad.reason.as_deref(),
            Some("some of its fields need attention")
        );
        assert_eq!(ended.len(), 2);
    }

    #[tokio::test]
    async fn items_are_put_in_order_by_hand() {
        let posts = simple().await;
        let mut ids = Vec::new();
        for slug in ["a", "b", "c", "d"] {
            ids.push(posts.add(slug, ItemStatus::Draft, json!({})).await.id);
        }
        let mut tx = begin_immediate(&posts.pool).await.unwrap();
        let first = [ids[2].clone(), ids[0].clone()];
        let collection = &posts.collection.id;
        order_in(&mut tx, collection, &first, None).await.unwrap();
        let moved = [ids[3].clone()];
        order_in(&mut tx, collection, &moved, Some(&ids[0]))
            .await
            .unwrap();
        for (bad, after) in [
            ([new_id()], None),
            ([ids[1].clone()], Some(new_id())),
            // Behind itself.
            ([ids[1].clone()], Some(ids[1].clone())),
        ] {
            assert!(order_in(&mut tx, collection, &bad, after.as_deref())
                .await
                .is_err());
        }
        tx.commit().await.unwrap();
        let (mut all, _) = list(&posts.pool, &posts.collection.id, None, None, 9)
            .await
            .unwrap();
        all.sort_by_key(|i| i.position);
        let slugs: Vec<_> = all.iter().map(|i| i.slug.as_str()).collect();
        assert_eq!(slugs, ["c", "a", "d", "b"]);
        assert!(all.iter().all(|i| i.revision == 1), "order is not content");
    }

    /// The same numbers at each run.
    fn dice(seed: u64) -> impl FnMut(usize) -> usize {
        let mut now = seed;
        move |sides| {
            now ^= now << 13;
            now ^= now >> 7;
            now ^= now << 17;
            (now % sides as u64) as usize
        }
    }

    /// Gives `had` its new positions, and says how many are new.
    fn numbered(had: &mut [i64]) -> usize {
        let new = renumber(had);
        for (at, number) in &new {
            assert_ne!(had[*at], *number);
            had[*at] = *number;
        }
        assert!(had.windows(2).all(|two| two[0] < two[1]), "{had:?}");
        new.len()
    }

    #[test]
    fn few_positions_change_and_all_stay_apart() {
        let mut dice = dice(5);
        for _ in 0..5_000 {
            let (n, span) = (dice(8), [3, 8, 20, 3_000][dice(4)]);
            let some = (0..n).map(|_| dice(span) as i64 - span as i64 / 2);
            let mut had: Vec<i64> = some.collect();
            // The most that can stay, found by trying all of them.
            let most = (0..1_u32 << n)
                .filter_map(|which| {
                    let stay: Vec<usize> = (0..n).filter(|at| which >> at & 1 == 1).collect();
                    let fits =
                        |two: &[usize]| had[two[1]] - had[two[0]] >= (two[1] - two[0]) as i64;
                    stay.windows(2).all(fits).then_some(stay.len())
                })
                .max();
            assert_eq!(numbered(&mut had), n - most.unwrap());
        }
        // Many moves to the same place, from the end and from anywhere.
        for place in [0, 1, 20, 250, 500, 999] {
            for from_end in [true, false] {
                let mut had: Vec<i64> = (1..=1_000).collect();
                let mut written = 0;
                for _ in 0..1_500 {
                    let from = if from_end { 999 } else { dice(1_000) };
                    let moved = had.remove(from);
                    had.insert(place, moved);
                    written += numbered(&mut had);
                }
                // Far from both ends, room has to be made now and then. With 1,
                // 2, 3 and so on it is up to 1,000 each time.
                let most = if [250, 500].contains(&place) { 150 } else { 5 };
                assert!(written <= 1_500 * most, "{place}, {from_end}: {written}");
                assert!(had[0] > -(1 << 23) && had[999] < 1 << 23, "{place}");
            }
        }
        // Nothing gets higher or lower than what a browser can count.
        const MOST: i64 = 1 << 53;
        for (mut had, want) in [
            (vec![], vec![]),
            (vec![i64::MAX, i64::MIN, 0], vec![-2_048, -1_024, 0]),
            (vec![5, MOST], vec![5, MOST]),
            (vec![7, 3, -MOST], vec![1, 2, 3]),
        ] {
            numbered(&mut had);
            assert_eq!(had, want);
        }
    }

    /// How it was done before: 1, 2, 3 and so on, for all of them.
    async fn number_all_in(
        conn: &mut SqliteConnection,
        collection: &str,
        ids: &[String],
        after: Option<&str>,
    ) {
        let sql = "SELECT id FROM items WHERE collection_id = ? ORDER BY position, slug";
        let all = sqlx::query_scalar(sql).bind(collection);
        let mut all: Vec<String> = all.fetch_all(&mut *conn).await.unwrap();
        all.retain(|id| !ids.contains(id));
        let at = after.map_or(0, |after| {
            1 + all.iter().position(|id| *id == after).unwrap()
        });
        all.splice(at..at, ids.iter().cloned());
        for (at, id) in (1_i64..).zip(all) {
            let sql = "UPDATE items SET position = ? WHERE id = ?";
            let set = sqlx::query(sql).bind(at).bind(id);
            set.execute(&mut *conn).await.unwrap();
        }
    }

    /// Slugs with their positions, by position and then by `equal`.
    async fn placed(pool: &SqlitePool, table: &str, id: &str, equal: &str) -> Vec<(String, i64)> {
        let sql = format!(
            "SELECT slug, position FROM {table} WHERE collection_id = ? ORDER BY position, {equal}"
        );
        let rows = sqlx::query_as(sqlx::AssertSqlSafe(sql)).bind(id);
        rows.fetch_all(pool).await.unwrap()
    }

    /// Two collections in which the same things happen. In one, every move
    /// numbers all items anew.
    #[tokio::test]
    async fn moves_give_the_order_that_numbering_all_anew_gives() {
        use crate::published::{list_items, ItemCursor, ItemKey, ItemQuery, ItemSort};
        let new = simple().await;
        let site = &new.collection.site_id;
        let old = add_collection(&new.pool, site, "old", vec![]).await;
        let (pool, both) = (&new.pool, [&new.collection.id, &old.collection.id]);
        let mut dice = dice(11);
        // The ids of the same item in both.
        let mut all: Vec<[String; 2]> = Vec::new();
        let mut moves = 0;
        for turn in 0..600 {
            let what = if all.len() < 12 { 0 } else { dice(12) };
            let some = dice(all.len().max(1));
            let mut tx = begin_immediate(pool).await.unwrap();
            match what {
                0 if all.len() < 40 => {
                    // Not in the order of the alphabet, which decides about
                    // equal positions.
                    let slug = format!("s{:03}", turn * 7 % 601);
                    let status = [ItemStatus::Draft, ItemStatus::Published][dice(2)];
                    let mut made = Vec::new();
                    for collection in both {
                        let item = Item {
                            id: new_id(),
                            collection_id: collection.clone(),
                            slug: slug.clone(),
                            status,
                            ..Item::default()
                        };
                        made.push(create_in(&mut tx, item).await.unwrap().id);
                    }
                    all.push(made.try_into().unwrap());
                }
                1 => {
                    for id in all.swap_remove(some) {
                        delete_in(&mut tx, &id).await.unwrap();
                    }
                }
                2 => {
                    for id in &all[some] {
                        let sql = "UPDATE items SET deleted_at = iif(deleted_at, NULL, 1),
                                       published_at = NULL WHERE id = ?";
                        sqlx::query(sql).bind(id).execute(&mut *tx).await.unwrap();
                    }
                }
                // As many as three at the same position.
                3 => {
                    let others = [dice(all.len()), dice(all.len())];
                    for (which, like) in all[some].iter().enumerate() {
                        for other in others {
                            let sql = "UPDATE items SET position =
                                (SELECT position FROM items WHERE id = ?) WHERE id = ?";
                            let set = sqlx::query(sql).bind(like).bind(&all[other][which]);
                            set.execute(&mut *tx).await.unwrap();
                        }
                    }
                }
                _ => {
                    let mut left: Vec<usize> = (0..all.len()).collect();
                    let many = 1 + dice(3) * dice(3);
                    let moved: Vec<usize> = (0..many)
                        .map(|_| left.swap_remove(dice(left.len())))
                        .collect();
                    let after = (dice(4) > 0).then(|| left[dice(left.len())]);
                    let named = |which: usize| -> (Vec<String>, Option<&str>) {
                        let ids = moved.iter().map(|at| all[*at][which].clone());
                        (ids.collect(), after.map(|at| all[at][which].as_str()))
                    };
                    let (ids, after) = named(0);
                    order_in(&mut tx, both[0], &ids, after).await.unwrap();
                    let (ids, after) = named(1);
                    number_all_in(&mut tx, both[1], &ids, after).await;
                    moves += 1;
                }
            }
            tx.commit().await.unwrap();
            let slugs = |rows: Vec<(String, i64)>| -> Vec<String> {
                rows.into_iter().map(|(slug, _)| slug).collect()
            };
            let (is, was) = (
                placed(pool, "items", both[0], "slug").await,
                placed(pool, "items", both[1], "slug").await,
            );
            if what > 3 {
                assert!(is.windows(2).all(|two| two[0].1 < two[1].1), "{is:?}");
            }
            // What visitors and previews have is in tables of their own.
            for (table, own) in [
                ("live_items", "published_at IS NOT NULL"),
                ("draft_items", "deleted_at IS NULL"),
            ] {
                let sql = format!(
                    "SELECT count(*) FROM items i LEFT JOIN {table} o
                         ON o.collection_id = i.collection_id AND o.item_id = i.id
                     WHERE i.{own} AND o.position IS NOT i.position"
                );
                let sql = sqlx::AssertSqlSafe(sql);
                let astray: i64 = sqlx::query_scalar(sql).fetch_one(pool).await.unwrap();
                assert_eq!(astray, 0, "{table}");
            }
            assert_eq!(slugs(is), slugs(was), "turn {turn}: {what}");
            if what <= 3 {
                continue;
            }
            // Page by page, as programs read it, in both directions.
            for desc in [false, true] {
                let mut read = [Vec::new(), Vec::new()];
                for (collection, read) in both.iter().zip(&mut read) {
                    let mut after = None;
                    loop {
                        let key = ItemKey::Position;
                        let query = ItemQuery {
                            sort: ItemSort { key, desc },
                            after: after.take(),
                            limit: 5,
                            ..ItemQuery::default()
                        };
                        let page = list_items(pool, collection, &query).await.unwrap();
                        read.extend(page.items.iter().map(|item| item.slug.clone()));
                        match page.items.last() {
                            Some(last) if page.more => {
                                after = Some(ItemCursor {
                                    value: key.of(last),
                                    last: key.unique(last).to_owned(),
                                });
                            }
                            _ => break,
                        }
                    }
                }
                assert_eq!(read[0], read[1], "turn {turn}");
            }
        }
        assert!(moves > 300, "{moves}");
    }

    /// Everybody who saves waits for a move.
    #[tokio::test]
    async fn putting_one_first_writes_one_item() {
        let posts = simple().await;
        let id = &posts.collection.id;
        sqlx::query(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 500)
             INSERT INTO items (id, collection_id, slug, data_json, position, created_at, updated_at)
             SELECT 'item' || i, ?, 'p' || i, '{}', i, 1, 1 FROM n",
        )
        .bind(id)
        .execute(&posts.pool)
        .await
        .unwrap();
        for (moved, after, most) in [
            ("item300", None, 1),
            ("item400", None, 1),
            // Last, right behind the first, and a few places on.
            ("item200", Some("item500"), 1),
            ("item100", Some("item400"), 1),
            ("item250", Some("item253"), 4),
        ] {
            let before = placed(&posts.pool, "items", id, "slug").await;
            let mut tx = begin_immediate(&posts.pool).await.unwrap();
            order_in(&mut tx, id, &[moved.to_owned()], after)
                .await
                .unwrap();
            tx.commit().await.unwrap();
            let now = placed(&posts.pool, "items", id, "slug").await;
            let had: HashSet<_> = before.into_iter().collect();
            let written = now.iter().filter(|one| !had.contains(one)).count();
            assert!((1..=most).contains(&written), "{moved}: {written}");
            let at = |id: &str| {
                let slug = id.replace("item", "p");
                now.iter().position(|(one, _)| *one == slug).unwrap()
            };
            assert_eq!(at(moved), after.map_or(0, |after| at(after) + 1));
        }
        let ask = "EXPLAIN QUERY PLAN
            SELECT rowid, position FROM items WHERE collection_id = ? ORDER BY position";
        let plan: Vec<(i64, i64, i64, String)> = sqlx::query_as(ask)
            .bind(id)
            .fetch_all(&posts.pool)
            .await
            .unwrap();
        assert!(
            plan.len() == 1 && plan[0].3.contains("COVERING"),
            "{plan:?}"
        );
    }

    #[tokio::test]
    async fn a_template_is_shown_with_the_newest_that_is_online_in_its_language() {
        let posts = posts(Vec::new()).await;
        let mut ids = HashMap::new();
        for (slug, status, day) in [
            ("old", ItemStatus::Published, 10),
            ("new", ItemStatus::Published, 30),
            ("same", ItemStatus::Published, 30),
            ("draft", ItemStatus::Draft, 90),
            ("pt/old", ItemStatus::Published, 5),
            ("pt/draft", ItemStatus::Draft, 95),
            ("de/draft", ItemStatus::Draft, 99),
        ] {
            let id = posts.add(slug, status, json!({})).await.id;
            let set = "UPDATE items SET updated_at = ?2, first_published_at = iif(published_at IS NULL, NULL, ?2)
                       WHERE id = ?1";
            let set = sqlx::query(set).bind(&id).bind(day);
            set.execute(&posts.pool).await.unwrap();
            ids.insert(id, slug);
        }
        // Of two from the same day, the one that was changed last.
        sqlx::query("UPDATE items SET updated_at = 40 WHERE slug = 'new'")
            .execute(&posts.pool)
            .await
            .unwrap();
        let shown = async |path: &str| {
            let mut conn = posts.pool.acquire().await.unwrap();
            let id = sample_in(&mut conn, &posts.collection.id, path).await;
            ids[&id.unwrap().unwrap()]
        };
        assert_eq!(shown("").await, "new");
        assert_eq!(shown("blog").await, "new");
        assert_eq!(shown("pt/blog").await, "pt/old");
        // A draft in the language comes before what is online in another.
        assert_eq!(shown("de/blog").await, "de/draft");
        assert_eq!(shown("fr/blog").await, "new");
    }
}
