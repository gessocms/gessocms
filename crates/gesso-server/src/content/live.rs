//! Writes to collection items and schema that also record who did it and tell
//! the webhooks, all in the caller's transaction. The editor routes and an
//! approved review request share them.

use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res};
use crate::webhooks::{queue_in, Event, ItemAction};
use gesso_core::content::{Collection, Item};
use gesso_db::usage::{self, Target};
use gesso_db::{audit, collections, items, DbError};
use serde_json::{json, Value};
use sqlx::SqliteConnection;

/// Who writes, and from where.
#[derive(Clone, Copy)]
pub(crate) struct Actor<'a> {
    pub user: &'a str,
    pub ip: Option<&'a str>,
}

impl<'a> Actor<'a> {
    pub fn of(user: &'a AuthUser, ip: &'a str) -> Self {
        Self {
            user: &user.0.user_id,
            ip: Some(ip),
        }
    }
}

/// Names of the fields that differ, plus `slug` and `status`.
fn changed(before: Option<&Item>, after: &Item) -> Vec<String> {
    let Some(before) = before else {
        return after.data.keys().cloned().collect();
    };
    let mut names: Vec<String> = after
        .data
        .iter()
        .filter(|(key, value)| before.data.get(*key) != Some(value))
        .map(|(key, _)| key.clone())
        .chain(
            before
                .data
                .keys()
                .filter(|key| !after.data.contains_key(*key))
                .cloned(),
        )
        .collect();
    if before.slug != after.slug {
        names.push("slug".into());
    }
    if before.status != after.status {
        names.push("status".into());
    }
    names.sort();
    names
}

async fn site_of(conn: &mut SqliteConnection, collection: &str) -> Result<String, DbError> {
    collections::get_in(conn, collection)
        .await?
        .map(|c| c.site_id)
        .ok_or(DbError::NotFound)
}

async fn tell(
    conn: &mut SqliteConnection,
    action: ItemAction,
    item: &Item,
    changed: Vec<String>,
) -> Result<(), DbError> {
    let site_id = site_of(conn, &item.collection_id).await?;
    let event = Event::ItemChanged {
        action,
        id: item.id.clone(),
        collection_id: item.collection_id.clone(),
        site_id,
        slug: item.slug.clone(),
        status: item.status.as_str().into(),
        changed,
    };
    queue_in(conn, &event).await
}

pub(crate) async fn create_item(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    item: Item,
) -> Result<Item, DbError> {
    let item = items::create_in(conn, item).await?;
    audit::record(
        &mut *conn,
        "item.create",
        Some(actor.user),
        Some(&item.id),
        actor.ip,
        Some(item.status.as_str()),
    )
    .await?;
    tell(conn, ItemAction::Created, &item, changed(None, &item)).await?;
    Ok(item)
}

pub(crate) async fn update_item(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    item: Item,
) -> Result<Item, DbError> {
    let before = items::get_in(conn, &item.id)
        .await?
        .ok_or(DbError::NotFound)?;
    let saved = items::update_in(conn, item).await?;
    let names = changed(Some(&before), &saved);
    let detail = if before.status == saved.status {
        names.join(", ")
    } else {
        format!(
            "{} to {}; {}",
            before.status.as_str(),
            saved.status.as_str(),
            names.join(", ")
        )
    };
    audit::record(
        &mut *conn,
        "item.update",
        Some(actor.user),
        Some(&saved.id),
        actor.ip,
        Some(&detail),
    )
    .await?;
    tell(conn, ItemAction::Updated, &saved, names).await?;
    Ok(saved)
}

pub(crate) async fn delete_item(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    item: &Item,
) -> Result<(), DbError> {
    // Recorded first, while the item can still be named.
    audit::record(
        &mut *conn,
        "item.delete",
        Some(actor.user),
        Some(&item.id),
        actor.ip,
        Some(item.status.as_str()),
    )
    .await?;
    tell(conn, ItemAction::Deleted, item, Vec::new()).await?;
    items::delete_in(conn, &item.id).await
}

/// Refuse to delete a collection that something still lists.
pub(crate) async fn check_unused(conn: &mut SqliteConnection, collection: &Collection) -> Res<()> {
    let target = Target::Collection {
        site: &collection.site_id,
        slug: &collection.slug,
    };
    let used = usage::find(conn, target).await?;
    if used.is_empty() {
        return Ok(());
    }
    let places = used.summary();
    let message = format!("This collection is still used in {places}. Remove it there first.");
    Err(Fail::in_use(message, &used))
}

/// Whether the collection holds anything visitors can see.
pub(crate) async fn has_live_items(
    conn: &mut SqliteConnection,
    collection: &str,
) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM items WHERE collection_id = ? AND status = 'published')",
    )
    .bind(collection)
    .fetch_one(conn)
    .await?)
}

pub(crate) async fn delete_collection(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    id: &str,
) -> Result<(), DbError> {
    let items: i64 = sqlx::query_scalar("SELECT count(*) FROM items WHERE collection_id = ?")
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    audit::record(
        &mut *conn,
        "collection.delete",
        Some(actor.user),
        Some(id),
        actor.ip,
        Some(&format!("{items} items")),
    )
    .await?;
    collections::delete_in(conn, id).await
}

pub(crate) async fn delete_field(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    id: &str,
) -> Result<(), DbError> {
    let field = collections::get_field_in(conn, id)
        .await?
        .ok_or(DbError::NotFound)?;
    collections::delete_field_in(conn, id).await?;
    audit::record(
        &mut *conn,
        "field.delete",
        Some(actor.user),
        Some(&field.collection_id),
        actor.ip,
        Some(&field.key),
    )
    .await
}

/// The parts of an item that a review compares.
pub(crate) fn snapshot(item: &Item) -> Value {
    json!({
        "collectionId": item.collection_id,
        "slug": item.slug,
        "status": item.status.as_str(),
        "data": item.data,
    })
}
