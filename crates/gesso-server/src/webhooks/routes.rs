//! Editor CRUD for outbound webhooks. CSRF is applied by the HTTP layer;
//! these handlers also require an owner or editor.

use super::crypto::{self, Sealed};
use super::ssrf;
use super::EVENTS;
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::content::validate_id;
use gesso_core::roles::Role;
use gesso_db::webhooks::{self, PatchWebhook};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const BODY_LIMIT: usize = 8 * 1024;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/webhooks", get(list).post(create))
        .route("/webhooks/{id}", get(get_one).patch(patch).delete(delete))
        .route("/webhooks/{id}/deliveries", get(deliveries))
        .route("/webhooks/{id}/test", axum::routing::post(test_delivery))
}

fn require_editor(user: &AuthUser) -> Res<()> {
    if matches!(user.0.role, Role::Owner | Role::Editor) {
        Ok(())
    } else {
        Err(ApiError::forbidden("not allowed").into())
    }
}

fn check_id(id: &str) -> Res<()> {
    validate_id(id).map_err(|_| Fail::from(ApiError::not_found()))
}

fn secret_of(state: &AppState) -> Res<&str> {
    state
        .secret
        .as_ref()
        .and_then(|s| s.expose())
        .filter(|s| s.len() >= 16)
        .ok_or_else(|| ApiError::unavailable("server secret is not configured").into())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WebhookOut {
    id: String,
    url: String,
    events: Vec<String>,
    enabled: bool,
    created_at: i64,
    updated_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    secret: Option<String>,
}

#[derive(Serialize)]
struct ListBody {
    webhooks: Vec<WebhookOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeliveryOut {
    id: String,
    event: String,
    status: String,
    response_code: Option<i64>,
    error: Option<String>,
    attempts: i64,
    created_at: i64,
    completed_at: Option<i64>,
}

#[derive(Serialize)]
struct DeliveriesBody {
    deliveries: Vec<DeliveryOut>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateBody {
    url: String,
    events: Vec<String>,
    #[serde(default)]
    secret: Option<String>,
    #[serde(default)]
    enabled: Option<bool>,
}

impl WireBody for CreateBody {
    const MAX_BYTES: usize = BODY_LIMIT;
    fn validate(&self) -> Res<()> {
        validate_events(&self.events)?;
        if let Some(secret) = &self.secret {
            if !crypto::secret_ok(secret) {
                return Err(Fail::field("secret", "invalid secret"));
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchBody {
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    events: Option<Vec<String>>,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default)]
    rotate_secret: Option<bool>,
}

impl WireBody for PatchBody {
    const MAX_BYTES: usize = BODY_LIMIT;
    fn validate(&self) -> Res<()> {
        if self.url.is_none()
            && self.events.is_none()
            && self.enabled.is_none()
            && self.rotate_secret != Some(true)
        {
            return Err(ApiError::bad_request("empty patch").into());
        }
        if let Some(events) = &self.events {
            validate_events(events)?;
        }
        Ok(())
    }
}

fn validate_events(events: &[String]) -> Res<()> {
    if events.is_empty() || events.len() > EVENTS.len() {
        return Err(Fail::field("events", "invalid events"));
    }
    let mut seen = HashSet::new();
    for event in events {
        if !EVENTS.contains(&event.as_str()) || !seen.insert(event.as_str()) {
            return Err(Fail::field("events", "invalid events"));
        }
    }
    Ok(())
}

fn parse_url(state: &AppState, raw: &str) -> Res<String> {
    let url = ssrf::parse_url(raw, state.webhook_test_allow_loopback)
        .map_err(|_| Fail::field("url", "url is not allowed"))?;
    Ok(url.as_str().to_owned())
}

fn to_out(hook: &gesso_db::webhooks::Webhook, secret: Option<String>) -> Res<WebhookOut> {
    let events: Vec<String> =
        serde_json::from_str(&hook.events).map_err(|_| ApiError::internal())?;
    Ok(WebhookOut {
        id: hook.id.clone(),
        url: hook.url.clone(),
        events,
        enabled: hook.enabled,
        created_at: hook.created_at,
        updated_at: hook.updated_at,
        secret,
    })
}

async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<Json<ListBody>> {
    require_editor(&user)?;
    let hooks = webhooks::list(&state.pool).await?;
    let mut out = Vec::with_capacity(hooks.len());
    for hook in &hooks {
        out.push(to_out(hook, None)?);
    }
    Ok(Json(ListBody { webhooks: out }))
}

async fn get_one(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Res<Json<WebhookOut>> {
    require_editor(&user)?;
    check_id(&id)?;
    let hook = webhooks::get(&state.pool, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(to_out(&hook, None)?))
}

async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<CreateBody>,
) -> Res<(StatusCode, Json<WebhookOut>)> {
    require_editor(&user)?;
    let server = secret_of(&state)?;
    let url = parse_url(&state, &body.url)?;
    let events = serde_json::to_string(&body.events).map_err(|_| ApiError::internal())?;
    let secret = match body.secret {
        Some(s) => s,
        None => crypto::generate().map_err(|_| ApiError::internal())?,
    };
    let id = gesso_core::content::new_id();
    let sealed = crypto::seal(server, &id, &secret).map_err(|_| ApiError::internal())?;
    let ip = ip.to_string();
    let hook = webhooks::insert(
        &state.pool,
        gesso_db::webhooks::NewWebhook {
            id: &id,
            url: &url,
            events: &events,
            nonce: &sealed.nonce,
            ciphertext: &sealed.ciphertext,
            enabled: body.enabled.unwrap_or(true),
            actor: Some(&user.0.user_id),
            ip: Some(&ip),
        },
    )
    .await
    .map_err(|e| match e {
        gesso_db::DbError::Conflict => ApiError::conflict("too many webhooks"),
        other => other.into(),
    })?;
    Ok((StatusCode::CREATED, Json(to_out(&hook, Some(secret))?)))
}

async fn patch(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(body): Wire<PatchBody>,
) -> Res<Json<WebhookOut>> {
    require_editor(&user)?;
    check_id(&id)?;
    let server = secret_of(&state)?;
    let url = match body.url.as_deref() {
        Some(raw) => Some(parse_url(&state, raw)?),
        None => None,
    };
    let events = match body.events.as_ref() {
        Some(ev) => Some(serde_json::to_string(ev).map_err(|_| ApiError::internal())?),
        None => None,
    };
    let mut new_secret = None;
    let mut sealed: Option<Sealed> = None;
    if body.rotate_secret == Some(true) {
        let secret = crypto::generate().map_err(|_| ApiError::internal())?;
        sealed = Some(crypto::seal(server, &id, &secret).map_err(|_| ApiError::internal())?);
        new_secret = Some(secret);
    }
    let ip = ip.to_string();
    let hook = webhooks::update(
        &state.pool,
        &id,
        PatchWebhook {
            url: url.as_deref(),
            events: events.as_deref(),
            nonce: sealed.as_ref().map(|s| s.nonce.as_slice()),
            ciphertext: sealed.as_ref().map(|s| s.ciphertext.as_slice()),
            enabled: body.enabled,
            actor: Some(&user.0.user_id),
            ip: Some(&ip),
        },
    )
    .await?;
    Ok(Json(to_out(&hook, new_secret)?))
}

async fn delete(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    require_editor(&user)?;
    check_id(&id)?;
    let ip = ip.to_string();
    webhooks::delete(&state.pool, &id, Some(&user.0.user_id), Some(&ip)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn deliveries(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Res<Json<DeliveriesBody>> {
    require_editor(&user)?;
    check_id(&id)?;
    webhooks::get(&state.pool, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let rows = webhooks::list_deliveries(&state.pool, &id).await?;
    Ok(Json(DeliveriesBody {
        deliveries: rows.into_iter().map(to_delivery).collect(),
    }))
}

fn to_delivery(d: gesso_db::webhooks::Delivery) -> DeliveryOut {
    DeliveryOut {
        id: d.id,
        event: d.event,
        status: d.status,
        response_code: d.response_code,
        error: d.error,
        attempts: d.attempts,
        created_at: d.created_at,
        completed_at: d.completed_at,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TestBody {}

impl WireBody for TestBody {
    const MAX_BYTES: usize = 256;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn test_delivery(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
    Wire(_body): Wire<TestBody>,
) -> Res<Json<DeliveryOut>> {
    require_editor(&user)?;
    check_id(&id)?;
    secret_of(&state)?;
    let hook = webhooks::get(&state.pool, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let row = super::deliver::deliver_test(&state, &hook)
        .await
        .map_err(|err| {
            tracing::warn!(error = %err, webhook_id = %id, "webhook test delivery failed");
            match err {
                super::deliver::DeliverError::Ssrf(_) => Fail::field("url", "url is not allowed"),
                super::deliver::DeliverError::Crypto => {
                    ApiError::unavailable("server secret is not configured").into()
                }
                _ => ApiError::bad_gateway().into(),
            }
        })?;
    Ok(Json(to_delivery(row)))
}
