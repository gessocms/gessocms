//! The key of a person: what it is, whether it works, and what was used of it.

use super::ask;
use super::crypto::{self, Sealed};
use super::provider::{self, model_ok, normalize_base_url, Call, Provider, Turn, CATALOG};
use super::team::{self, Shared};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use gesso_core::content::validate_id;
use gesso_db::ai::{self, Credential, NewCredential};
use gesso_db::pages;
use gesso_db::sessions::Asked;
use serde::{Deserialize, Serialize};
use serde_json::json;
use zeroize::Zeroize;

pub(super) const KEY_BODY: usize = 2048;
const NO_KEY_HINT: &str = "none";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/ai/key", get(get_key).put(put_key).delete(delete_key))
        .route(
            "/sites/{site_id}/pages/{page_id}/ai/prompts",
            get(list_prompts),
        )
        .route("/sites/{site_id}/ai/drafts/{change}", delete(ask::discard))
}

/// The key of the team. Only owners get here.
pub fn team_router() -> Router<AppState> {
    Router::new().route(
        "/ai/team",
        get(team::read).put(team::save).delete(team::remove),
    )
}

/// Whatever waits for a provider. Mounted on their own so they can outlive the
/// 30s request limit.
pub fn prompt_router() -> Router<AppState> {
    Router::new()
        .route("/ai/key/test", post(test_key))
        .route("/ai/team/test", post(team::test))
        .route("/sites/{site_id}/ai/ask", post(ask::ask))
}

pub(crate) const PROPOSAL_CAP_MESSAGE: &str =
    "Too many AI suggestions wait on this page. Keep or undo them before you ask again.";

#[derive(Serialize)]
pub(super) struct ModelOut {
    id: &'static str,
    label: &'static str,
}

#[derive(Serialize)]
pub(super) struct ProviderWire {
    id: &'static str,
    label: &'static str,
    default_model: &'static str,
    models: Vec<ModelOut>,
}

#[derive(Serialize)]
struct KeyStatus {
    configured: bool,
    has_key: bool,
    allow_local_ai: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    base_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    providers: Option<Vec<ProviderWire>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    used: Option<UsedWire>,
    /// Whether this person sets up the key of the team.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    owner: bool,
    /// The key that the team shares with this person.
    #[serde(skip_serializing_if = "Option::is_none")]
    team: Option<Shared>,
}

/// What was used of the key this month.
#[derive(Serialize)]
struct UsedWire {
    asked: i64,
    read: i64,
    written: i64,
}

pub(super) fn catalog_wire() -> Vec<ProviderWire> {
    CATALOG
        .iter()
        .map(|p| ProviderWire {
            id: p.id,
            label: p.label,
            default_model: p.default_model,
            models: p
                .models
                .iter()
                .map(|m| ModelOut {
                    id: m.id,
                    label: m.label,
                })
                .collect(),
        })
        .collect()
}

fn empty_status(state: &AppState, with_catalog: bool) -> KeyStatus {
    KeyStatus {
        configured: false,
        has_key: false,
        allow_local_ai: state.allow_local_ai,
        provider: None,
        model: None,
        base_url: None,
        hint: None,
        providers: with_catalog.then(catalog_wire),
        used: None,
        owner: false,
        team: None,
    }
}

fn status_of(state: &AppState, row: &Credential, with_catalog: bool) -> KeyStatus {
    let provider = Provider::parse(&row.provider).map(Provider::as_str);
    let has_key = row.ciphertext.is_some();
    KeyStatus {
        configured: true,
        has_key,
        allow_local_ai: state.allow_local_ai,
        provider,
        model: Some(row.model.clone()),
        base_url: row.base_url.clone(),
        hint: Some(row.hint.clone()),
        providers: with_catalog.then(catalog_wire),
        used: None,
        owner: false,
        team: None,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SaveKey {
    pub provider: String,
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub base_url: String,
}

impl WireBody for SaveKey {
    const MAX_BYTES: usize = KEY_BODY;
    fn validate(&self) -> Res<()> {
        self.check()
    }
}

impl SaveKey {
    pub(super) fn check(&self) -> Res<()> {
        if Provider::parse(&self.provider).is_none() {
            return Err(Fail::field("provider", "invalid provider"));
        }
        if !self.key.is_empty() && !crypto::key_ok(&self.key) {
            return Err(Fail::field("key", "invalid key"));
        }
        Ok(())
    }
}

pub(super) fn token_ok(id: &str) -> bool {
    let b = id.as_bytes();
    (1..=64).contains(&b.len())
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b'-' || *c == b'_')
}

pub(super) fn check_id(id: &str) -> Res<()> {
    validate_id(id).map_err(|_| Fail::from(ApiError::bad_request("invalid id")))
}

pub(super) async fn require_page(
    pool: &sqlx::SqlitePool,
    site_id: &str,
    page_id: &str,
) -> Res<gesso_core::content::Page> {
    check_id(site_id)?;
    check_id(page_id)?;
    let page = pages::get(pool, page_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if page.site_id != site_id {
        return Err(ApiError::not_found().into());
    }
    Ok(page)
}

fn secret_of(state: &AppState) -> Res<&str> {
    state
        .secret
        .as_ref()
        .and_then(|s| s.expose())
        .filter(|s| s.len() >= 16)
        .ok_or_else(|| ApiError::unavailable("server secret is not configured").into())
}

fn resolved_model(provider: Provider, raw: &str) -> Res<String> {
    let model = raw.trim();
    if model.is_empty() {
        if provider == Provider::Custom {
            return Err(Fail::field("model", "required"));
        }
        return Ok(provider.default_model().to_owned());
    }
    if !model_ok(provider, model) {
        return Err(Fail::field("model", "invalid model"));
    }
    Ok(model.to_owned())
}

fn resolved_base_url(provider: Provider, raw: &str) -> Res<Option<String>> {
    let raw = raw.trim();
    if provider == Provider::Custom {
        if raw.is_empty() {
            return Err(Fail::field("base_url", "required"));
        }
        return Ok(Some(
            normalize_base_url(raw).map_err(|msg| Fail::field("base_url", msg))?,
        ));
    }
    if !raw.is_empty() {
        return Err(Fail::field("base_url", "not allowed for this provider"));
    }
    Ok(None)
}

pub(super) struct Prepared {
    pub provider: Provider,
    pub model: String,
    pub base_url: Option<String>,
    pub key: String,
}

impl Prepared {
    /// The key as it is stored, bound to whose it is, and its last characters.
    pub(super) fn sealed(&self, state: &AppState, whose: &str) -> Res<(Option<Sealed>, String)> {
        if self.key.is_empty() {
            return Ok((None, NO_KEY_HINT.to_owned()));
        }
        let sealed = crypto::seal(secret_of(state)?, whose, self.provider.as_str(), &self.key);
        let sealed = sealed.map_err(|_| ApiError::internal())?;
        Ok((Some(sealed), crypto::hint(&self.key)))
    }
}

/// `stored`: what `whose` has already. The key in it stays when none is sent,
/// and never goes to another provider or address.
pub(super) fn prepare_save(
    state: &AppState,
    whose: &str,
    body: &SaveKey,
    stored: Option<Credential>,
) -> Res<Prepared> {
    let provider = Provider::parse(&body.provider)
        .ok_or_else(|| Fail::field("provider", "invalid provider"))?;
    let model = resolved_model(provider, &body.model)?;
    let base_url = resolved_base_url(provider, &body.base_url)?;
    let presented = body.key.trim();
    let key = if !presented.is_empty() {
        if !crypto::key_ok(presented) {
            return Err(Fail::field("key", "invalid key"));
        }
        presented.to_owned()
    } else if let Some(stored) =
        stored.filter(|stored| stored.provider == provider.as_str() && stored.base_url == base_url)
    {
        open_key(state, whose, provider, &stored)?
    } else if provider == Provider::Custom {
        String::new()
    } else {
        return Err(Fail::field("key", "invalid key"));
    };
    if provider != Provider::Custom && key.is_empty() {
        return Err(Fail::field("key", "invalid key"));
    }
    Ok(Prepared {
        provider,
        model,
        base_url,
        key,
    })
}

pub(super) fn open_key(
    state: &AppState,
    user_id: &str,
    provider: Provider,
    stored: &Credential,
) -> Res<String> {
    match (&stored.nonce, &stored.ciphertext) {
        (Some(nonce), Some(ciphertext)) => {
            let secret = secret_of(state)?;
            let sealed = Sealed {
                nonce: nonce
                    .as_slice()
                    .try_into()
                    .map_err(|_| ApiError::internal())?,
                ciphertext: ciphertext.clone(),
            };
            crypto::open(secret, user_id, provider.as_str(), &sealed)
                .map_err(|_| ApiError::unprocessable("Re-enter your API key.").into())
        }
        (None, None) if provider == Provider::Custom => Ok(String::new()),
        _ => Err(ApiError::unprocessable("Re-enter your API key.").into()),
    }
}

async fn get_key(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
) -> Res<Json<KeyStatus>> {
    let row = ai::get_credential(&state.pool, &user.user_id).await?;
    let mut status = match row {
        Some(row) => status_of(&state, &row, true),
        None => empty_status(&state, true),
    };
    let ai::Use {
        asked,
        read,
        written,
    } = ai::used(&state.pool, &user.user_id).await?;
    status.used = (asked > 0).then_some(UsedWire {
        asked,
        read,
        written,
    });
    status.owner = user.role == gesso_core::roles::Role::Owner;
    status.team = team::shared_with(&state, &user).await?;
    Ok(Json(status))
}

async fn put_key(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(mut body): Wire<SaveKey>,
) -> Res<Json<KeyStatus>> {
    let stored = ai::get_credential(&state.pool, &user.user_id).await?;
    let prepared = prepare_save(&state, &user.user_id, &body, stored)?;
    let (sealed, hint) = prepared.sealed(&state, &user.user_id)?;
    body.key.zeroize();
    let ip = ip.to_string();
    let (nonce, ciphertext) = match &sealed {
        Some(s) => (Some(s.nonce.as_slice()), Some(s.ciphertext.as_slice())),
        None => (None, None),
    };
    ai::upsert_credential(
        &state.pool,
        Asked::By(&user),
        NewCredential {
            user_id: &user.user_id,
            provider: prepared.provider.as_str(),
            model: &prepared.model,
            base_url: prepared.base_url.as_deref(),
            nonce,
            ciphertext,
            hint: &hint,
            ip: Some(&ip),
        },
    )
    .await?;
    Ok(Json(KeyStatus {
        configured: true,
        has_key: sealed.is_some(),
        allow_local_ai: state.allow_local_ai,
        provider: Some(prepared.provider.as_str()),
        model: Some(prepared.model),
        base_url: prepared.base_url,
        hint: Some(hint),
        providers: None,
        used: None,
        owner: false,
        team: None,
    }))
}

async fn delete_key(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
) -> Res<Json<KeyStatus>> {
    let ip = ip.to_string();
    ai::delete_credential(&state.pool, Asked::By(&user), &user.user_id, Some(&ip)).await?;
    Ok(Json(empty_status(&state, false)))
}

#[derive(Serialize)]
pub(super) struct TestResult {
    ok: bool,
}

async fn test_key(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    Wire(mut body): Wire<SaveKey>,
) -> Res<Json<TestResult>> {
    let stored = ai::get_credential(&state.pool, &user.user_id).await?;
    let prepared = prepare_save(&state, &user.user_id, &body, stored)?;
    body.key.zeroize();
    try_key(&state, &user.user_id, prepared).await
}

/// Whether the provider answers with this key.
pub(super) async fn try_key(
    state: &AppState,
    person: &str,
    mut prepared: Prepared,
) -> Res<Json<TestResult>> {
    let result = provider::ping(Call {
        person,
        provider: prepared.provider,
        key: &prepared.key,
        model: &prepared.model,
        base_url: prepared.base_url.as_deref(),
        system: "Reply with the single word ok.",
        turns: &[Turn::Asked("ping".to_owned())],
        picture: None,
        json: false,
        test_base: state.ai_test.as_ref(),
        allow_local: state.allow_local_ai,
    })
    .await;
    prepared.key.zeroize();
    result.map_err(provider_fail)?;
    Ok(Json(TestResult { ok: true }))
}

#[derive(Serialize)]
struct PromptItem {
    id: String,
    body: String,
    created_at: i64,
}

#[derive(Serialize)]
struct PromptList {
    prompts: Vec<PromptItem>,
}

async fn list_prompts(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    Path((site_id, page_id)): Path<(String, String)>,
) -> Res<Json<PromptList>> {
    require_page(&state.pool, &site_id, &page_id).await?;
    let prompts = ai::list_prompts(&state.pool, &user.user_id, &site_id, &page_id).await?;
    Ok(Json(PromptList {
        prompts: prompts
            .into_iter()
            .map(|p| PromptItem {
                id: p.id,
                body: p.body,
                created_at: p.created_at,
            })
            .collect(),
    }))
}

/// A key or an endpoint that does not work, said about the test of it.
fn provider_fail(err: provider::ProviderError) -> Fail {
    let status = match err {
        provider::ProviderError::RateLimited => StatusCode::TOO_MANY_REQUESTS,
        provider::ProviderError::Failed => StatusCode::BAD_GATEWAY,
        _ => StatusCode::UNPROCESSABLE_ENTITY,
    };
    let body = json!({ "error": "provider", "code": err.code(), "message": err.message() });
    Fail::Body(status, Box::new(body))
}
