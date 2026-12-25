//! AI key status and prompt proposals.
//!
//! A prompt stores `source = ai`, `status = proposed`. Nothing is written to
//! the page until the editor calls the change-log keep endpoint.

use super::crypto::{self, Sealed};
use super::prompt::{self, PromptError};
use super::provider::{self, model_ok, normalize_base_url, Call, Provider, CATALOG};
use super::validate::{self, ProposalError};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::changes::{ChangeSource, Patch};
use gesso_core::content::{validate_id, Page, Schema, Target};
use gesso_core::design::Design;
use gesso_db::ai::{self, Credential, NewCredential, NewPrompt};
use gesso_db::changes::NewChange;
use gesso_db::sessions::Asked;
use gesso_db::Right;
use gesso_db::{pages, DbError};
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

const KEY_BODY: usize = 2048;
const PROMPT_BODY: usize = 8 * 1024;
const NO_KEY_HINT: &str = "none";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/ai/key", get(get_key).put(put_key).delete(delete_key))
        .route(
            "/sites/{site_id}/pages/{page_id}/ai/prompts",
            get(list_prompts),
        )
}

/// POST `/ai/prompts` and test-connection. Mounted on their own so they can
/// outlive the 30s request limit.
pub fn prompt_router() -> Router<AppState> {
    Router::new().route("/ai/key/test", post(test_key)).route(
        "/sites/{site_id}/pages/{page_id}/ai/prompts",
        post(create_prompt),
    )
}

pub(crate) const PROPOSAL_CAP_MESSAGE: &str = "Too many pending AI proposals on this page. Keep or undo existing proposals before prompting again.";

#[derive(Serialize)]
struct ModelOut {
    id: &'static str,
    label: &'static str,
}

#[derive(Serialize)]
struct ProviderWire {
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
}

fn catalog_wire() -> Vec<ProviderWire> {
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
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveKey {
    provider: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    base_url: String,
}

impl WireBody for SaveKey {
    const MAX_BYTES: usize = KEY_BODY;
    fn validate(&self) -> Res<()> {
        if Provider::parse(&self.provider).is_none() {
            return Err(Fail::field("provider", "invalid provider"));
        }
        if !self.key.is_empty() && !crypto::key_ok(&self.key) {
            return Err(Fail::field("key", "invalid key"));
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreatePrompt {
    prompt: String,
    #[serde(default)]
    selection: Option<String>,
}

impl WireBody for CreatePrompt {
    const MAX_BYTES: usize = PROMPT_BODY;
    fn validate(&self) -> Res<()> {
        let prompt = self.prompt.trim();
        if prompt.is_empty() {
            return Err(Fail::field("prompt", "required"));
        }
        if prompt.len() > prompt::MAX_INSTRUCTION {
            return Err(Fail::field("prompt", "too long"));
        }
        if let Some(id) = &self.selection {
            if !id.is_empty() && !token_ok(id) {
                return Err(Fail::field("selection", "invalid id"));
            }
        }
        Ok(())
    }
}

fn token_ok(id: &str) -> bool {
    let b = id.as_bytes();
    (1..=64).contains(&b.len())
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || *c == b'-' || *c == b'_')
}

fn check_id(id: &str) -> Res<()> {
    validate_id(id).map_err(|_| Fail::from(ApiError::bad_request("invalid id")))
}

async fn require_page(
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

struct Prepared {
    provider: Provider,
    model: String,
    base_url: Option<String>,
    key: String,
}

async fn prepare_save(
    state: &AppState,
    user_id: &str,
    body: &SaveKey,
    allow_reuse: bool,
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
    } else if allow_reuse {
        if let Some(stored) = ai::get_credential(&state.pool, user_id).await? {
            if stored.provider == provider.as_str()
                && stored.base_url.as_deref() == base_url.as_deref()
            {
                open_key(state, user_id, provider, &stored)?
            } else if provider == Provider::Custom {
                String::new()
            } else {
                return Err(Fail::field("key", "invalid key"));
            }
        } else if provider == Provider::Custom {
            String::new()
        } else {
            return Err(Fail::field("key", "invalid key"));
        }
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

fn open_key(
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
    Ok(Json(match row {
        Some(row) => status_of(&state, &row, true),
        None => empty_status(&state, true),
    }))
}

async fn put_key(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(mut body): Wire<SaveKey>,
) -> Res<Json<KeyStatus>> {
    let prepared = prepare_save(&state, &user.user_id, &body, true).await?;
    let mut sealed = None;
    let hint;
    if prepared.key.is_empty() {
        hint = NO_KEY_HINT.to_owned();
    } else {
        let secret = secret_of(&state)?;
        sealed = Some(
            crypto::seal(
                secret,
                &user.user_id,
                prepared.provider.as_str(),
                &prepared.key,
            )
            .map_err(|_| ApiError::internal())?,
        );
        hint = crypto::hint(&prepared.key);
    }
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
struct TestResult {
    ok: bool,
}

async fn test_key(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    Wire(mut body): Wire<SaveKey>,
) -> Res<Json<TestResult>> {
    let mut prepared = prepare_save(&state, &user.user_id, &body, true).await?;
    body.key.zeroize();
    let result = provider::ping(Call {
        person: &user.user_id,
        provider: prepared.provider,
        key: &prepared.key,
        model: &prepared.model,
        base_url: prepared.base_url.as_deref(),
        system: "Reply with the single word ok.",
        user: "ping",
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

#[derive(Serialize)]
struct ChangeItem {
    id: String,
    source: &'static str,
    status: &'static str,
    patch: Patch,
}

#[derive(Serialize)]
struct ProposalBody {
    prompt: PromptItem,
    change: ChangeItem,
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

/// What bindings can name, the collection when the page is an item template, and
/// the design of the site.
async fn known(
    pool: &sqlx::SqlitePool,
    page: &Page,
) -> Result<(Schema, Option<String>, Design), DbError> {
    let mut conn = pool.acquire().await?;
    let schema = gesso_db::bindings::schema_in(&mut conn, &page.site_id).await?;
    let template = gesso_db::bindings::template_of(&mut conn, &page.id).await?;
    let frame = crate::appearance::load_in(&mut conn, &page.site_id).await?;
    Ok((schema, template, frame.into_design()))
}

async fn create_prompt(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site_id, page_id)): Path<(String, String)>,
    Wire(body): Wire<CreatePrompt>,
) -> Res<(StatusCode, Json<ProposalBody>)> {
    if !state.ai_limit.allow(&user.user_id) {
        return Err(ApiError::rate_limited().into());
    }
    let page = require_page(&state.pool, &site_id, &page_id).await?;
    let stored = ai::get_credential(&state.pool, &user.user_id)
        .await?
        .ok_or_else(|| Fail::from(ApiError::unprocessable("add an API key first")))?;
    let provider = Provider::parse(&stored.provider).ok_or_else(ApiError::internal)?;
    let mut key = open_key(&state, &user.user_id, provider, &stored)?;
    let selection = body.selection.as_deref().filter(|s| !s.is_empty());
    let tree = gesso_core::changes::editor_page_tree(&page.id, &page.tree, &page.seo);
    let (schema, template, design) = match known(&state.pool, &page).await {
        Ok(known) => known,
        Err(err) => {
            key.zeroize();
            return Err(err.into());
        }
    };
    let built = match prompt::build(&tree, selection, &schema.collections, &design, &body.prompt) {
        Ok(built) => built,
        Err(err) => {
            key.zeroize();
            return Err(prompt_fail(err));
        }
    };
    let target = Target::page(&page_id);
    let at_cap = match gesso_db::changes::proposed_cap_reached(&state.pool, &site_id, &target).await
    {
        Ok(full) => full,
        Err(err) => {
            key.zeroize();
            return Err(err.into());
        }
    };
    if at_cap {
        key.zeroize();
        return Err(ApiError::unprocessable(PROPOSAL_CAP_MESSAGE).into());
    }
    let model_text = match provider::complete(Call {
        person: &user.user_id,
        provider,
        key: &key,
        model: &stored.model,
        base_url: stored.base_url.as_deref(),
        system: &built.system,
        user: &built.user,
        test_base: state.ai_test.as_ref(),
        allow_local: state.allow_local_ai,
    })
    .await
    {
        Ok(text) => {
            key.zeroize();
            text
        }
        Err(err) => {
            key.zeroize();
            return Err(provider_fail(err));
        }
    };
    let patch = match validate::parse_and_check(&page, &schema, template.as_deref(), &model_text) {
        Ok(patch) => patch,
        Err(err) => return Err(proposal_fail(err)),
    };
    let ip = ip.to_string();
    let instruction = body.prompt.trim();
    let (change, saved) = ai::save_proposal(
        &state.pool,
        Asked::By(&user),
        NewChange {
            site_id: &site_id,
            target: &target,
            source: ChangeSource::Ai,
            patch,
            built: &[],
            created_by: Some(&user.user_id),
            ip: Some(&ip),
            keep: false,
            right: Right::of(user.access()),
        },
        NewPrompt {
            user_id: &user.user_id,
            site_id: &site_id,
            page_id: &page_id,
            body: instruction,
            ip: Some(&ip),
        },
    )
    .await?;
    if change.source != ChangeSource::Ai
        || change.status != gesso_core::changes::ChangeStatus::Proposed
    {
        return Err(ApiError::internal().into());
    }
    Ok((
        StatusCode::CREATED,
        Json(ProposalBody {
            prompt: PromptItem {
                id: saved.id,
                body: saved.body,
                created_at: saved.created_at,
            },
            change: ChangeItem {
                id: change.id,
                source: change.source.as_str(),
                status: change.status.as_str(),
                patch: change.patch,
            },
        }),
    ))
}

fn provider_fail(err: provider::ProviderError) -> Fail {
    match err {
        provider::ProviderError::RejectedKey => ApiError::unprocessable(err.message()).into(),
        provider::ProviderError::RateLimited => ApiError::too_many(err.message()).into(),
        provider::ProviderError::LocalBlocked
        | provider::ProviderError::NotHttps
        | provider::ProviderError::Host
        | provider::ProviderError::Blocked => ApiError::unprocessable(err.message()).into(),
        provider::ProviderError::Timeout => ApiError::unprocessable(err.message()).into(),
        provider::ProviderError::Dns => ApiError::unprocessable(err.message()).into(),
        provider::ProviderError::Busy => ApiError::unprocessable(err.message()).into(),
        provider::ProviderError::Failed => ApiError::bad_gateway().into(),
    }
}

fn prompt_fail(err: PromptError) -> Fail {
    match err {
        PromptError::Empty => Fail::field("prompt", "required"),
        PromptError::TooLong => Fail::field("prompt", "too long"),
        PromptError::PageTooLarge => ApiError::unprocessable("page is too large").into(),
    }
}

fn proposal_fail(err: ProposalError) -> Fail {
    ApiError::unprocessable(err.message()).into()
}
