//! One key for the team: an owner stores it, chooses who may use it, and sees
//! who used how much. Nobody reads the key again, not even an owner, and a
//! person's own key comes first.

use super::provider::Provider;
use super::routes::{
    catalog_wire, prepare_save, try_key, ProviderWire, SaveKey, TestResult, KEY_BODY,
};
use crate::auth::AuthUser;
use crate::http::wire::{Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::State;
use axum::{Extension, Json};
use gesso_core::roles::{Access, Permission, Role};
use gesso_db::ai::Credential;
use gesso_db::ai_team::{self, Share, Team, Terms};
use gesso_db::own_roles;
use gesso_db::sessions::{Asked, SessionUser};
use gesso_db::users::Audit;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use zeroize::Zeroize;

/// Whose the key is, for the seal around it. No person has this id.
pub(super) const WHOSE: &str = "team";

/// The key of the team, as somebody sees it who may use it.
#[derive(Serialize)]
pub(super) struct Shared {
    /// `None` for a provider that this version does not know.
    provider: Option<&'static str>,
    model: String,
    /// Questions this month, and how many there can be.
    asked: i64,
    each: i64,
}

pub(super) async fn shared_with(state: &AppState, user: &SessionUser) -> Res<Option<Shared>> {
    if !user.access().can(Permission::Edit) {
        return Ok(None);
    }
    let Some(team) = ai_team::open_for(&state.pool, user).await? else {
        return Ok(None);
    };
    Ok(Some(Shared {
        provider: Provider::parse(&team.key.provider).map(Provider::as_str),
        model: team.key.model,
        asked: ai_team::asked(&state.pool, &user.user_id).await?,
        each: team.terms.each,
    }))
}

#[derive(Serialize)]
struct Stored {
    provider: String,
    model: String,
    base_url: Option<String>,
    has_key: bool,
    /// The last characters of the key.
    hint: String,
    on: bool,
    roles: Vec<String>,
    each: i64,
    all: i64,
}

impl From<Team> for Stored {
    fn from(team: Team) -> Self {
        Self {
            provider: team.key.provider,
            model: team.key.model,
            base_url: team.key.base_url,
            has_key: team.key.ciphertext.is_some(),
            hint: team.key.hint,
            on: team.terms.on,
            roles: team.terms.roles,
            each: team.terms.each,
            all: team.terms.all,
        }
    }
}

#[derive(Serialize)]
pub(super) struct Status {
    team: Option<Stored>,
    /// The roles that can edit, which are those that can have it.
    roles: Vec<Value>,
    used: Vec<Share>,
    providers: Vec<ProviderWire>,
    allow_local_ai: bool,
}

async fn status(state: &AppState) -> Res<Json<Status>> {
    let built_in = Role::ALL
        .into_iter()
        .filter(|role| Access::of(*role, false).can(Permission::Edit))
        .map(|role| json!({ "id": role }));
    let own = own_roles::list(&state.pool).await?;
    let own = own
        .iter()
        .filter(|role| role.access().can(Permission::Edit))
        .map(|role| json!({ "id": role.id, "name": role.is.name }));
    Ok(Json(Status {
        team: ai_team::get(&state.pool).await?.map(Stored::from),
        roles: built_in.chain(own).collect(),
        used: ai_team::shares(&state.pool).await?,
        providers: catalog_wire(),
        allow_local_ai: state.allow_local_ai,
    }))
}

pub(super) async fn read(State(state): State<AppState>) -> Res<Json<Status>> {
    status(&state).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SaveTeam {
    provider: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    base_url: String,
    on: bool,
    roles: Vec<String>,
    each: i64,
    all: i64,
}

impl WireBody for SaveTeam {
    const MAX_BYTES: usize = KEY_BODY + 16 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn stored(state: &AppState) -> Res<Option<Credential>> {
    Ok(ai_team::get(&state.pool).await?.map(|team| team.key))
}

pub(super) async fn save(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<SaveTeam>,
) -> Res<Json<Status>> {
    let mut wanted = SaveKey {
        provider: body.provider,
        key: body.key,
        model: body.model,
        base_url: body.base_url,
    };
    wanted.check()?;
    let mut prepared = prepare_save(&state, WHOSE, &wanted, stored(&state).await?)?;
    wanted.key.zeroize();
    let (sealed, hint) = prepared.sealed(&state, WHOSE)?;
    prepared.key.zeroize();
    let mut team = Team {
        key: Credential {
            provider: prepared.provider.as_str().to_owned(),
            model: prepared.model,
            base_url: prepared.base_url,
            nonce: sealed.as_ref().map(|sealed| sealed.nonce.to_vec()),
            ciphertext: sealed.as_ref().map(|sealed| sealed.ciphertext.clone()),
            hint,
        },
        terms: Terms {
            on: body.on,
            roles: body.roles,
            each: body.each,
            all: body.all,
        },
    };
    let ip = ip.to_string();
    let by = Audit {
        actor: Some(&user.user_id),
        ip: Some(&ip),
    };
    ai_team::save(&state.pool, Asked::By(&user), &mut team, by).await?;
    status(&state).await
}

pub(super) async fn remove(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
) -> Res<Json<Status>> {
    let ip = ip.to_string();
    let by = Audit {
        actor: Some(&user.user_id),
        ip: Some(&ip),
    };
    ai_team::remove(&state.pool, Asked::By(&user), by).await?;
    status(&state).await
}

pub(super) async fn test(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    Wire(mut body): Wire<SaveKey>,
) -> Res<Json<TestResult>> {
    // What is behind the guard for writes asks for owners once more here.
    if user.role != Role::Owner {
        return Err(ApiError::not_allowed().into());
    }
    let prepared = prepare_save(&state, WHOSE, &body, stored(&state).await?)?;
    body.key.zeroize();
    try_key(&state, &user.user_id, prepared).await
}
