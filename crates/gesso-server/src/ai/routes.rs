//! AI key status and prompt proposals.
//!
//! A prompt stores `source = ai`, `status = proposed`. Nothing is written to
//! the page until the editor calls the change-log keep endpoint.

use super::crypto::{self, Sealed};
use super::prompt::{self, PromptError};
use super::provider::{self, Provider};
use super::validate::{self, ProposalError};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::changes::{ChangeSource, Patch};
use gesso_core::content::validate_id;
use gesso_db::ai::{self, NewCredential, NewPrompt};
use gesso_db::changes::NewChange;
use gesso_db::pages;
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

const KEY_BODY: usize = 1024;
const PROMPT_BODY: usize = 8 * 1024;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/ai/key", get(get_key).put(put_key).delete(delete_key))
        .route(
            "/sites/{site_id}/pages/{page_id}/ai/prompts",
            get(list_prompts),
        )
}

/// POST `/ai/prompts`. Mounted on its own so it can outlive the 30s request limit.
pub fn prompt_router() -> Router<AppState> {
    Router::new().route(
        "/sites/{site_id}/pages/{page_id}/ai/prompts",
        post(create_prompt),
    )
}

pub(crate) const PROPOSAL_CAP_MESSAGE: &str = "Too many pending AI proposals on this page. Keep or undo existing proposals before prompting again.";

#[derive(Serialize)]
struct KeyStatus {
    configured: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    provider: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveKey {
    provider: String,
    key: String,
}

impl WireBody for SaveKey {
    const MAX_BYTES: usize = KEY_BODY;
    fn validate(&self) -> Res<()> {
        if Provider::parse(&self.provider).is_none() {
            return Err(Fail::field("provider", "invalid provider"));
        }
        if !crypto::key_ok(&self.key) {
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

async fn get_key(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
) -> Res<Json<KeyStatus>> {
    let row = ai::get_credential(&state.pool, &user.user_id).await?;
    Ok(Json(match row {
        Some(row) => KeyStatus {
            configured: true,
            provider: Provider::parse(&row.provider).map(Provider::as_str),
            hint: Some(row.hint),
        },
        None => KeyStatus {
            configured: false,
            provider: None,
            hint: None,
        },
    }))
}

async fn put_key(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(mut body): Wire<SaveKey>,
) -> Res<Json<KeyStatus>> {
    let secret = secret_of(&state)?;
    let provider = Provider::parse(&body.provider)
        .ok_or_else(|| Fail::field("provider", "invalid provider"))?;
    let sealed = crypto::seal(secret, &user.user_id, provider.as_str(), &body.key)
        .map_err(|_| ApiError::internal())?;
    let hint = crypto::hint(&body.key);
    body.key.zeroize();
    let ip = ip.to_string();
    ai::upsert_credential(
        &state.pool,
        NewCredential {
            user_id: &user.user_id,
            provider: provider.as_str(),
            nonce: &sealed.nonce,
            ciphertext: &sealed.ciphertext,
            hint: &hint,
            ip: Some(&ip),
        },
    )
    .await?;
    Ok(Json(KeyStatus {
        configured: true,
        provider: Some(provider.as_str()),
        hint: Some(hint),
    }))
}

async fn delete_key(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
) -> Res<Json<KeyStatus>> {
    let ip = ip.to_string();
    ai::delete_credential(&state.pool, &user.user_id, Some(&ip)).await?;
    Ok(Json(KeyStatus {
        configured: false,
        provider: None,
        hint: None,
    }))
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
    let secret = secret_of(&state)?;
    let stored = ai::get_credential(&state.pool, &user.user_id)
        .await?
        .ok_or_else(|| Fail::from(ApiError::unprocessable("add an API key first")))?;
    let provider = Provider::parse(&stored.provider).ok_or_else(ApiError::internal)?;
    let sealed = Sealed {
        nonce: stored
            .nonce
            .as_slice()
            .try_into()
            .map_err(|_| ApiError::internal())?,
        ciphertext: stored.ciphertext,
    };
    let mut key = crypto::open(secret, &user.user_id, provider.as_str(), &sealed)
        .map_err(|_| ApiError::unprocessable("Re-enter your API key."))?;
    let selection = body.selection.as_deref().filter(|s| !s.is_empty());
    let tree = gesso_core::changes::editor_page_tree(&page.id, &page.tree, &page.seo);
    let built = match prompt::build(&tree, selection, &body.prompt) {
        Ok(built) => built,
        Err(err) => {
            key.zeroize();
            return Err(prompt_fail(err));
        }
    };
    let at_cap =
        match gesso_db::changes::proposed_cap_reached(&state.pool, &site_id, &page_id).await {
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
    let model_text = match provider::complete(
        provider,
        &key,
        &built.system,
        &built.user,
        state.ai_test.as_ref(),
    )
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
    let patch = match validate::parse_and_check(&page, &model_text) {
        Ok(patch) => patch,
        Err(err) => return Err(proposal_fail(err)),
    };
    let ip = ip.to_string();
    let instruction = body.prompt.trim();
    let (change, saved) = ai::save_proposal(
        &state.pool,
        NewChange {
            site_id: &site_id,
            page_id: &page_id,
            source: ChangeSource::Ai,
            patch,
            created_by: Some(&user.user_id),
            ip: Some(&ip),
            keep: false,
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
        provider::ProviderError::RejectedKey => {
            ApiError::unprocessable("The provider rejected your API key.").into()
        }
        provider::ProviderError::RateLimited => {
            ApiError::too_many("The provider is rate limiting requests. Try again shortly.").into()
        }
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
