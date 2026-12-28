//! Editor CRUD for outbound webhooks. CSRF is applied by the HTTP layer;
//! management is owner-only.

use super::address::{self, Address};
use super::crypto::{self, Sealed};
use super::ssrf;
use super::EVENTS;
use crate::ai::names::BUSY;
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::secretbox::Purpose;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::content::validate_id;
use gesso_core::roles::Permission;
use gesso_db::sessions::Asked;
use gesso_db::webhooks::{self, Format, PatchWebhook};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const BODY_LIMIT: usize = 8 * 1024;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/webhooks", get(list).post(create))
        .route("/webhooks/events", get(event_names))
        .route("/webhooks/{id}", get(get_one).patch(patch).delete(delete))
        .route("/webhooks/{id}/deliveries", get(deliveries))
        .route("/webhooks/{id}/deliveries/{delivery_id}", get(one_delivery))
        .route(
            "/webhooks/{id}/deliveries/{delivery_id}/redeliver",
            axum::routing::post(redeliver),
        )
        .route("/webhooks/{id}/test", axum::routing::post(test_delivery))
}

fn require_owner(user: &AuthUser) -> Res<()> {
    Ok(user.require(Permission::ManageSettings)?)
}

/// The event that brings what visitors wrote with a form.
const MESSAGE: &str = "form.submitted";

/// Whoever has messages sent somewhere has to be allowed to read them.
fn may_have(user: &AuthUser, events: &[String]) -> Res<()> {
    match events.iter().any(|event| event == MESSAGE) {
        true => Ok(user.require(Permission::Messages)?),
        false => Ok(()),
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
    /// The host and the end of the address.
    url: String,
    events: Vec<String>,
    format: Format,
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
    /// When a waiting delivery is tried next.
    next_attempt_at: Option<i64>,
    /// Whether the same body can be sent again.
    can_redeliver: bool,
    /// Set on a delivery that repeats an earlier one.
    redelivery_of: Option<String>,
}

#[derive(Serialize)]
struct DeliveriesBody {
    deliveries: Vec<DeliveryOut>,
}

#[derive(Serialize)]
struct DeliveryDetail {
    #[serde(flatten)]
    delivery: DeliveryOut,
    /// The body as sent, or `null` when it is no longer kept, or has a message
    /// that this person may not read.
    payload: serde_json::Value,
}

#[derive(Serialize)]
struct EventsBody {
    events: &'static [&'static str],
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateBody {
    url: String,
    events: Vec<String>,
    #[serde(default)]
    format: Format,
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
    format: Option<Format>,
    #[serde(default)]
    enabled: Option<bool>,
    #[serde(default, rename = "rotateSecret", alias = "rotate_secret")]
    rotate_secret: Option<bool>,
}

impl WireBody for PatchBody {
    const MAX_BYTES: usize = BODY_LIMIT;
    fn validate(&self) -> Res<()> {
        if self.url.is_none()
            && self.events.is_none()
            && self.format.is_none()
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

fn sealed_address(state: &AppState, server: &str, id: &str, raw: &str) -> Res<Address> {
    if address::is_shortened(raw) {
        return Err(Fail::field("url", "Enter the whole address"));
    }
    let url = ssrf::parse_url(raw, state.webhook_test_allow_loopback)
        .map_err(|_| Fail::field("url", "url is not allowed"))?;
    Ok(Address::seal(server, Purpose::Webhook, id, &url).map_err(|_| ApiError::internal())?)
}

fn to_out(hook: &gesso_db::webhooks::Webhook, secret: Option<String>) -> Res<WebhookOut> {
    let events: Vec<String> =
        serde_json::from_str(&hook.events).map_err(|_| ApiError::internal())?;
    Ok(WebhookOut {
        id: hook.id.clone(),
        url: hook.url.clone(),
        events,
        format: hook.format,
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
    require_owner(&user)?;
    let hooks = webhooks::list(&state.pool).await?;
    let mut out = Vec::with_capacity(hooks.len());
    for hook in &hooks {
        out.push(to_out(hook, None)?);
    }
    Ok(Json(ListBody { webhooks: out }))
}

async fn event_names(Extension(user): Extension<AuthUser>) -> Res<Json<EventsBody>> {
    require_owner(&user)?;
    Ok(Json(EventsBody { events: EVENTS }))
}

async fn get_one(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Res<Json<WebhookOut>> {
    require_owner(&user)?;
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
    require_owner(&user)?;
    may_have(&user, &body.events)?;
    let server = secret_of(&state)?;
    let events = serde_json::to_string(&body.events).map_err(|_| ApiError::internal())?;
    let secret = match body.secret {
        Some(s) => s,
        None => crypto::generate().map_err(|_| ApiError::internal())?,
    };
    let id = gesso_core::content::new_id();
    let address = sealed_address(&state, server, &id, &body.url)?;
    let sealed = crypto::seal(server, &id, &secret).map_err(|_| ApiError::internal())?;
    let ip = ip.to_string();
    let hook = webhooks::insert(
        &state.pool,
        Asked::By(&user.0),
        gesso_db::webhooks::NewWebhook {
            id: &id,
            url: &address.shown,
            address: &address.sealed,
            events: &events,
            format: body.format,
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
    require_owner(&user)?;
    check_id(&id)?;
    let server = secret_of(&state)?;
    let hook = webhooks::get(&state.pool, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    // Sending back what was shown leaves the address alone.
    let moved = body.url.as_deref().filter(|raw| *raw != hook.url);
    let had: Vec<String> = serde_json::from_str(&hook.events).unwrap_or_default();
    let has = body.events.as_ref().unwrap_or(&had);
    if moved.is_some() || !had.iter().any(|event| event == MESSAGE) {
        may_have(&user, has)?;
    }
    let address = moved
        .map(|raw| sealed_address(&state, server, &id, raw))
        .transpose()?;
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
        Asked::By(&user.0),
        &id,
        PatchWebhook {
            address: address
                .as_ref()
                .map(|a| (a.shown.as_str(), a.sealed.as_str())),
            events: events.as_deref(),
            format: body.format,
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
    require_owner(&user)?;
    check_id(&id)?;
    let ip = ip.to_string();
    webhooks::delete(
        &state.pool,
        Asked::By(&user.0),
        &id,
        Some(&user.0.user_id),
        Some(&ip),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn deliveries(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Res<Json<DeliveriesBody>> {
    require_owner(&user)?;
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
    let finished = d.status != "pending";
    DeliveryOut {
        id: d.id,
        event: d.event,
        status: d.status,
        response_code: d.response_code,
        error: d.error,
        attempts: d.attempts,
        created_at: d.created_at,
        completed_at: d.completed_at,
        next_attempt_at: d.next_attempt_at,
        can_redeliver: finished && d.payload.is_some(),
        redelivery_of: d.redelivery_of,
    }
}

async fn one_delivery(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((id, delivery)): Path<(String, String)>,
) -> Res<Json<DeliveryDetail>> {
    require_owner(&user)?;
    check_id(&id)?;
    check_id(&delivery)?;
    let mut row = webhooks::delivery(&state.pool, &id, &delivery)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let hidden = row.event == MESSAGE && !user.can(Permission::Messages);
    let payload: serde_json::Value = row
        .payload
        .as_deref()
        .filter(|_| !hidden)
        .and_then(|body| serde_json::from_str(body).ok())
        .unwrap_or_default();
    if payload.is_null() {
        row.payload = None;
    }
    Ok(Json(DeliveryDetail {
        delivery: to_delivery(row),
        payload,
    }))
}

/// Send a finished delivery again, with the same body and retries.
async fn redeliver(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((id, delivery)): Path<(String, String)>,
) -> Res<(StatusCode, Json<DeliveryOut>)> {
    require_owner(&user)?;
    check_id(&id)?;
    check_id(&delivery)?;
    let ip = ip.to_string();
    let row = webhooks::redeliver(
        &state.pool,
        Asked::By(&user.0),
        &id,
        &delivery,
        &user.0.user_id,
        Some(&ip),
    )
    .await
    .map_err(|e| match e {
        gesso_db::DbError::Conflict => ApiError::conflict("this delivery is still waiting"),
        other => other.into(),
    })?;
    super::wake(&state);
    Ok((StatusCode::ACCEPTED, Json(to_delivery(row))))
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
    require_owner(&user)?;
    check_id(&id)?;
    secret_of(&state)?;
    let hook = webhooks::get(&state.pool, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let row = super::deliver::deliver_test(&state, &user.0.user_id, &hook)
        .await
        .map_err(|err| {
            tracing::warn!(error = %err, webhook_id = %id, "webhook test delivery failed");
            match err {
                super::deliver::DeliverError::Ssrf(_) => Fail::field("url", "url is not allowed"),
                super::deliver::DeliverError::Crypto => {
                    ApiError::unavailable("server secret is not configured").into()
                }
                super::deliver::DeliverError::Busy => ApiError::database_busy().into(),
                super::deliver::DeliverError::NotAsked => ApiError::unavailable(BUSY).into(),
                _ => ApiError::bad_gateway().into(),
            }
        })?;
    Ok(Json(to_delivery(row)))
}
