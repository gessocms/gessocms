//! The keys of this API in the editor: making one and looking at them. Ending
//! one is the same as disconnecting an app, `DELETE /connect/{id}`.

use super::{BASE, KEY};
use crate::auth::{hash_secret, new_secret, AuthUser};
use crate::connect::{self, words};
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::roles::Permission;
use gesso_core::scopes::{Scope, Scopes};
use gesso_db::api_keys::{self, NewApiKey, MAX_COLLECTIONS};
use gesso_db::sessions::Asked;
use gesso_db::{collections, connections, sites, DbError};
use serde::Deserialize;
use serde_json::{json, Value};

pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/api-keys", get(list).post(make))
}

async fn site(state: &AppState) -> Res<Option<String>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    Ok(sites::first_id_in(&mut conn).await?)
}

async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<Json<Value>> {
    let everybody = user.can(Permission::ManageTeam);
    let keys = api_keys::list(&state.pool, &user.0.user_id, everybody).await?;
    let some = match site(&state).await? {
        Some(site) => collections::list(&state.pool, &site).await?,
        None => Vec::new(),
    };
    let some = some.iter().map(|c| json!({ "id": c.id, "name": c.name }));
    let scopes = Scope::ALL.map(|scope| {
        json!({
            "scope": scope,
            "allowed": scope.needs().is_none_or(|needed| user.can(needed)),
            "fitsCollections": scope.fits_collections(),
        })
    });
    Ok(Json(json!({
        "address": format!("{}{BASE}", state.origin),
        "scopes": scopes,
        "collections": some.collect::<Vec<_>>(),
        "keys": keys,
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewKey {
    name: String,
    scopes: Vec<Scope>,
    /// The only collections it is for. `null` for the whole site.
    collections: Option<Vec<String>>,
    /// Days until it ends. `null` for a key that stays.
    days: Option<i64>,
}

impl WireBody for NewKey {
    const MAX_BYTES: usize = 8 * 1024;
    fn validate(&self) -> Res<()> {
        connect::check_key(&self.name, self.days)?;
        if self.scopes.is_empty() {
            return Err(Fail::field("scopes", words::keys::SCOPES));
        }
        let Some(only) = &self.collections else {
            return Ok(());
        };
        if only.is_empty() || only.len() > MAX_COLLECTIONS {
            return Err(Fail::field("collections", words::keys::COLLECTIONS));
        }
        match self.scopes.iter().all(|scope| scope.fits_collections()) {
            true => Ok(()),
            false => Err(Fail::field("scopes", words::keys::WHOLE_SITE)),
        }
    }
}

/// The only answer that ever holds the key.
async fn make(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<NewKey>,
) -> Res<(StatusCode, Json<Value>)> {
    let more = |scope: &Scope| scope.needs().is_some_and(|needed| !user.can(needed));
    if body.scopes.iter().any(more) {
        return Err(Fail::field("scopes", words::keys::NOT_YOURS));
    }
    let site = site(&state).await?.ok_or_else(ApiError::not_found)?;
    if let Some(only) = &body.collections {
        let all = collections::list(&state.pool, &site).await?;
        if only.iter().any(|id| !all.iter().any(|c| c.id == *id)) {
            return Err(Fail::field("collections", words::keys::GONE));
        }
    }
    let key = format!("{KEY}{}", new_secret().map_err(|_| ApiError::internal())?);
    let scopes = Scopes::new(body.scopes);
    let now = gesso_db::now_ms();
    let new = NewApiKey {
        site_id: &site,
        user_id: &user.0.user_id,
        name: &connect::plain_name(&body.name),
        scopes: &scopes,
        collections: body.collections.as_deref(),
        strong: user.0.strong,
        token_hash: &hash_secret(&key),
        expires_at: body.days.map(|days| now + days * 24 * 60 * 60 * 1000),
    };
    let ip = ip.to_string();
    let made = api_keys::add(&state.pool, Asked::By(&user.0), &new, Some(&ip), now).await?;
    let made = made.ok_or_else(|| Fail::field("name", words::full(connections::MAX_PER_PERSON)))?;
    connect::api_key_made(&state, &made, &scopes).await;
    let made = json!({ "id": made.id, "key": key });
    Ok((StatusCode::CREATED, Json(made)))
}
