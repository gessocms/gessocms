//! The roles that a site makes for itself. Owners write them, and whoever
//! manages the team sees which there are.

use super::{Res, Wire, WireBody, ROLE_BYTES};
use crate::auth::guard::AuthUser;
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Path, State};
use axum::{Extension, Json};
use gesso_core::reach::{Place, MAX_PLACES};
use gesso_core::roles::{Access, Permission, Role};
use gesso_db::own_roles::{self, NewRole};
use gesso_db::sessions::{Asked, SessionUser};
use gesso_db::users::Audit;
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::IpAddr;

/// A permission as the screen needs it to offer only what makes sense.
fn permission(one: Permission) -> Value {
    json!({ "name": one, "needs": one.needs(), "wholeSite": one.is_for_the_whole_site() })
}

/// Every role there is with what it may do, and whether this person may give
/// it. Places are checked when it is given.
pub(super) async fn list(
    State(state): State<AppState>,
    Extension(AuthUser(me)): Extension<AuthUser>,
) -> Res<Json<Value>> {
    let mine = me.access();
    let own = own_roles::list(&state.pool).await?;
    let own: Vec<Value> = own
        .iter()
        .map(|role| {
            let mut out = json!(role);
            out["mayGive"] = json!(mine.may_give(role.access()));
            out
        })
        .collect();
    let built_in: Vec<Value> = Role::ALL
        .into_iter()
        .map(|role| {
            let access = Access::of(role, false);
            json!({ "role": role, "holds": access.permissions(),
                    "mayGive": mine.may_give(access),
                    "mayGiveDesign": mine.may_give(Access::of(role, true)),
                    "mayGiveMessages": mine.may_give(access.reading_messages(true)) })
        })
        .collect();
    let all: Vec<Value> = Permission::ALL.into_iter().map(permission).collect();
    Ok(Json(
        json!({ "roles": own, "builtIn": built_in, "permissions": all }),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Places {
    places: Vec<Place>,
}

impl WireBody for Places {
    const MAX_BYTES: usize = ROLE_BYTES;
    fn validate(&self) -> Res<()> {
        match self.places.len() > MAX_PLACES {
            true => Err(ApiError::unprocessable("Choose at most 200 places.").into()),
            false => Ok(()),
        }
    }
}

/// What people call these places. It changes nothing: the list is a body
/// because it can be long.
pub(super) async fn names(
    State(state): State<AppState>,
    Wire(body): Wire<Places>,
) -> Res<Json<Value>> {
    let names = own_roles::names_of(&state.pool, &body.places).await?;
    Ok(Json(json!({ "names": names })))
}

impl WireBody for NewRole {
    const MAX_BYTES: usize = ROLE_BYTES;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn save(
    state: &AppState,
    me: &SessionUser,
    ip: IpAddr,
    id: Option<&str>,
    role: NewRole,
) -> Res<Json<Value>> {
    let ip = ip.to_string();
    let by = Audit {
        actor: Some(&me.user_id),
        ip: Some(&ip),
    };
    let saved = own_roles::save(&state.pool, Asked::By(me), id, role, by).await?;
    Ok(Json(json!(saved)))
}

pub(super) async fn create(
    State(state): State<AppState>,
    Extension(AuthUser(me)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(role): Wire<NewRole>,
) -> Res<Json<Value>> {
    save(&state, &me, ip, None, role).await
}

pub(super) async fn change(
    State(state): State<AppState>,
    Extension(AuthUser(me)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(role): Wire<NewRole>,
) -> Res<Json<Value>> {
    save(&state, &me, ip, Some(&id), role).await
}

pub(super) async fn remove(
    State(state): State<AppState>,
    Extension(AuthUser(me)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let ip = ip.to_string();
    let by = Audit {
        actor: Some(&me.user_id),
        ip: Some(&ip),
    };
    own_roles::remove(&state.pool, Asked::By(&me), &id, by).await?;
    Ok(Json(json!({ "ok": true })))
}
