//! AI key status and prompt proposals.
//!
//! A prompt stores a change of [`crate::suggest`]. Nothing is written to
//! the page until the editor calls the change-log keep endpoint.

use super::crypto::{self, Sealed};
use super::prompt::{self, Said};
use super::provider::{self, model_ok, normalize_base_url, Call, Provider, CATALOG};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::suggest::change::{self, Edits, Who, MAX_NOTE};
use crate::suggest::names::Names;
use crate::suggest::outline::View;
use crate::suggest::read::{self, Read};
use crate::suggest::refs::Refs;
use crate::suggest::refusal::{Code, Problem, Refusal};
use crate::suggest::{address, told};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::changes::Patch;
use gesso_core::content::{validate_id, Page, Target};
use gesso_core::roles::Permission;
use gesso_db::ai::{self, Credential, NewCredential, NewPrompt};
use gesso_db::changes::Change;
use gesso_db::sessions::Asked;
use gesso_db::targets::Doc;
use gesso_db::{change_sets, pages, revisions, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use zeroize::{Zeroize, Zeroizing};

const KEY_BODY: usize = 2048;
const PROMPT_BODY: usize = 8 * 1024;
const NO_KEY_HINT: &str = "none";
/// Most edits in one answer.
const MAX_EDITS: i64 = 100;
/// What the activity list calls the AI of the editor.
const APP: &str = "AI";
const NO_EDITS: &str = "The AI answered something that is no edit. Nothing was changed.";
const NOTHING_TO_DO: &str = "The AI found nothing to change.";
const DID_NOT_FIT: &str = "The answer of the AI does not fit. Nothing was changed.";
const ONLY_THIS_PAGE: &str = "It may only change the blocks of the page that is open.";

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

/// The page as an outline, and what is selected on it with its styles.
async fn question(
    state: &AppState,
    user: &AuthUser,
    target: &Target,
    body: &CreatePrompt,
) -> Result<Question, Problem> {
    // One moment of the site, whatever people do meanwhile.
    let mut tx = state.pool.begin().await?;
    let doc = Doc::get_in(&mut tx, target).await?;
    let doc = doc.ok_or(DbError::NotFound)?;
    let mut names = Names::load(&mut tx, doc.site_id()).await?;
    let address = address::of(&mut tx, &doc).await?;
    let revision = revisions::current_in(&mut tx, target).await?;
    let design = user.can(Permission::Design);
    let read = |at, view| Read {
        at,
        view,
        live: false,
    };
    let page = read::read(&mut tx, &mut names, read(&address, View::Outline)).await?;
    let selection = body.selection.as_deref().filter(|id| !id.is_empty());
    let selected = selection
        .and_then(|id| gesso_core::changes::find(&doc.node(), id).map(|_| id))
        .map(|id| format!("{address}#{}", Refs::of(&doc.node()).short(id)));
    let selected = match &selected {
        Some(at) => Some(read::read(&mut tx, &mut names, read(at, View::Design)).await?),
        None => None,
    };
    let collections = told::collections(&names.schema);
    let asked = prompt::user(body.prompt.trim(), &page, selected.as_deref(), &collections);
    Ok(Question {
        system: prompt::system(design),
        user: asked,
        rev: Map::from_iter([(address, revision.into())]),
    })
}

/// A question for the model.
struct Question {
    system: &'static str,
    user: String,
    /// What was read, for [`Edits::rev`].
    rev: Map<String, Value>,
}

/// The edits that a model answered with, as a change that waits.
async fn suggest(
    conn: &mut SqliteConnection,
    who: Who<'_>,
    page: &Page,
    rev: &Map<String, Value>,
    said: &Said,
    asked: &str,
) -> Result<Change, Problem> {
    let only_blocks = || Refusal::new(Code::ValueRefused, ONLY_THIS_PAGE);
    let note = said.note.as_deref().map(str::trim);
    let note = note.filter(|note| !note.is_empty()).unwrap_or(asked);
    let note: String = note.chars().take(MAX_NOTE).collect();
    let edits = Edits {
        edits: &said.edits,
        rev: Some(rev),
        note: &note,
        change: None,
        most: MAX_EDITS,
    };
    let done = change::edit(conn, &page.site_id, who, edits).await?;
    // The panel shows the page that is open, and keeps what it shows.
    let here = done.docs.iter().all(|doc| doc.target.id == page.id);
    let parts = change_sets::parts_in(conn, &done.set.id).await?;
    if !here || !parts.is_empty() {
        return Err(only_blocks().into());
    }
    let edits = change_sets::edits_in(conn, &done.set.id).await?;
    Ok(edits.into_iter().next().ok_or_else(only_blocks)?)
}

async fn create_prompt(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site_id, page_id)): Path<(String, String)>,
    Wire(body): Wire<CreatePrompt>,
) -> Res<(StatusCode, Json<ProposalBody>)> {
    let me = user.0.user_id.as_str();
    if !state.ai_limit.allow(me) {
        return Err(ApiError::rate_limited().into());
    }
    let page = require_page(&state.pool, &site_id, &page_id).await?;
    let stored = ai::get_credential(&state.pool, me)
        .await?
        .ok_or_else(|| Fail::from(ApiError::unprocessable("add an API key first")))?;
    let provider = Provider::parse(&stored.provider).ok_or_else(ApiError::internal)?;
    // Before anything is read: a wrong secret is said first.
    let key = Zeroizing::new(open_key(&state, me, provider, &stored)?);
    let target = Target::page(&page_id);
    let question = question(&state, &user, &target, &body).await;
    let question = question.map_err(broken)?;
    if gesso_db::changes::proposed_cap_reached(&state.pool, &site_id, &target).await? {
        return Err(ApiError::unprocessable(PROPOSAL_CAP_MESSAGE).into());
    }
    let answer = provider::complete(Call {
        person: me,
        provider,
        key: &key,
        model: &stored.model,
        base_url: stored.base_url.as_deref(),
        system: question.system,
        user: &question.user,
        test_base: state.ai_test.as_ref(),
        allow_local: state.allow_local_ai,
    })
    .await;
    drop(key);
    let answer = answer.map_err(provider_fail)?;
    let said = prompt::read(&answer).ok_or_else(|| ApiError::unprocessable(NO_EDITS))?;
    if said.edits.is_empty() {
        return Err(ApiError::unprocessable(NOTHING_TO_DO).into());
    }
    let ip = ip.to_string();
    let who = Who {
        user: &user,
        app: APP,
        connection: None,
        ip: Some(&ip),
    };
    let asked = body.prompt.trim();
    let mut tx = user.begin(&state.pool).await?;
    let change = suggest(&mut tx, who, &page, &question.rev, &said, asked).await;
    let change = change.map_err(broken)?;
    let new = NewPrompt {
        user_id: me,
        site_id: &site_id,
        page_id: &page_id,
        body: asked,
        ip: Some(&ip),
    };
    let saved = ai::save_prompt_in(&mut tx, new).await?;
    tx.commit().await.map_err(DbError::from)?;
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

/// What was wrong with the edits of a model, for the person who asked.
fn broken(problem: Problem) -> Fail {
    match problem {
        Problem::Refused(refusal) => Fail::Body(
            StatusCode::UNPROCESSABLE_ENTITY,
            Box::new(json!({
                "error": "validation",
                "code": refusal.code.as_str(),
                "message": format!("{DID_NOT_FIT} {}", refusal.plain()),
            })),
        ),
        Problem::Broken(error) => error.into(),
    }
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
