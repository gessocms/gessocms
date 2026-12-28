//! Which entry stands for the account of whoever writes: their own author. New
//! items name it where they ask who wrote them, and anybody can change that.

use super::editor_routes::check_id;
use crate::auth::{AuthUser, Part};
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp, Turn};
use crate::notify;
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::content::{Collection, Field, Target};
use gesso_core::reach::Reach;
use gesso_db::listing::{self, Choice};
use gesso_db::{audit, collections, own_roles, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use std::collections::BTreeMap;

/// Keys of fields that name who wrote something, as starters, imports and
/// people call them.
const WRITERS: [&str; 8] = [
    "author",
    "authors",
    "autor",
    "autora",
    "autores",
    "byline",
    "writer",
    "written_by",
];

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/collections/{id}/own", get(read).put(save))
}

#[derive(Serialize)]
pub(crate) struct Own {
    /// The content type that the field points into.
    collection: String,
    /// The entry of this account there, if it has one.
    pub item: Option<Choice>,
}

/// For each field of this content type that names a writer, the entry that
/// stands for whoever asks.
async fn read(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    Part(reach): Part,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    check_id(&id)?;
    let mut tx = state.pool.begin().await.map_err(DbError::from)?;
    let collection = collections::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let name = notify::name_of(&mut tx, &user.user_id).await?;
    let name = name.unwrap_or_default();
    let fields = fields_in(&mut tx, &collection, &user.user_id, &name, &reach).await?;
    let fields: BTreeMap<_, _> = fields.into_iter().map(|(f, own)| (f.key, own)).collect();
    Ok(Json(json!({ "name": name, "fields": fields })))
}

/// The fields of a content type that name a writer, each with the entry that
/// stands for this account.
pub(crate) async fn fields_in(
    conn: &mut SqliteConnection,
    collection: &Collection,
    user: &str,
    name: &str,
    reach: &Reach,
) -> Result<Vec<(Field, Own)>, DbError> {
    let mut fields = Vec::new();
    for field in collections::list_fields_on(conn, &collection.id).await? {
        if !field.field_type.refers() || !WRITERS.contains(&field.key.as_str()) {
            continue;
        }
        let Some(slug) = field.options.collection.as_deref() else {
            continue;
        };
        let people = collections::by_slug_in(conn, &collection.site_id, slug).await?;
        let Some(people) = people else { continue };
        let item = own_in(conn, &people.id, &people.site_id, user, name, reach).await?;
        let collection = people.id;
        fields.push((field, Own { collection, item }));
    }
    Ok(fields)
}

/// The entry that was chosen, or the only one with the name of the account.
async fn own_in(
    conn: &mut SqliteConnection,
    collection: &str,
    site: &str,
    user: &str,
    name: &str,
    reach: &Reach,
) -> Result<Option<Choice>, DbError> {
    let chosen: Option<String> = sqlx::query_scalar(
        "SELECT o.item_id FROM own_entries o JOIN items i ON i.id = o.item_id
         WHERE o.user_id = ? AND o.collection_id = ? AND i.collection_id = o.collection_id
           AND i.deleted_at IS NULL",
    )
    .bind(user)
    .bind(collection)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(id) = chosen {
        return Ok(listing::choices_in(conn, site, &[id], reach).await?.pop());
    }
    let name = name.trim().to_lowercase();
    if name.is_empty() {
        return Ok(None);
    }
    let (found, _) = listing::pick_in(conn, collection, &name, None, 20, reach).await?;
    let mut same = found
        .into_iter()
        .filter(|one| one.title.trim().to_lowercase() == name);
    let first = same.next();
    Ok(first.filter(|_| same.next().is_none()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mine {
    /// Nothing: no entry stands for this account any more.
    item: Option<String>,
}

impl WireBody for Mine {
    const MAX_BYTES: usize = 1024;

    fn validate(&self) -> Res<()> {
        self.item.as_deref().map_or(Ok(()), check_id)
    }
}

/// Choose the entry of this content type that stands for whoever asks.
async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Part(reach): Part,
    _turn: Turn,
    Path(id): Path<String>,
    Wire(input): Wire<Mine>,
) -> Res<Json<Value>> {
    check_id(&id)?;
    let mut tx = user.begin(&state.pool).await?;
    let collection = collections::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let me = &user.0.user_id;
    let mut own = None;
    if let Some(item) = input.item {
        let target = Target::item(&item);
        let found = listing::choices_in(&mut tx, &collection.site_id, &[item], &reach).await?;
        if found.is_empty() && !own_roles::has_in(&mut tx, &reach, &target).await? {
            return Err(ApiError::outside().into());
        }
        let there = |one: &Choice| one.collection_id == id && one.state != "trashed";
        let found = found.into_iter().find(there);
        let found = found.ok_or_else(|| Fail::field("item", "Choose something that is there."))?;
        sqlx::query(
            "INSERT INTO own_entries (user_id, collection_id, item_id) VALUES (?, ?, ?)
             ON CONFLICT (user_id, collection_id) DO UPDATE SET item_id = excluded.item_id",
        )
        .bind(me)
        .bind(&id)
        .bind(&found.id)
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?;
        own = Some(found);
    } else {
        sqlx::query("DELETE FROM own_entries WHERE user_id = ? AND collection_id = ?")
            .bind(me)
            .bind(&id)
            .execute(&mut *tx)
            .await
            .map_err(DbError::from)?;
    }
    let ip = ip.to_string();
    let chosen = own.as_ref().map(|one| one.id.as_str());
    audit::record(
        &mut *tx,
        "profile_author",
        Some(me),
        chosen,
        Some(&ip),
        None,
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(json!({ "item": own })))
}
