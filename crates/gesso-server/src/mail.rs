//! The site's own mail: its server settings, a stored outbox with retries, and
//! what each person wants to receive.

use crate::ai::egress::{Feature, ResolverFor};
use crate::auth::AuthUser;
use crate::forms::mail::{MailError, Mailer};
use crate::forms::settings::{Secrets, Settings, SettingsPatch};
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::roles::Permission;
use gesso_db::{audit, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{SqliteConnection, SqlitePool};
use std::time::Duration;

/// How soon a queued mail is noticed.
const POLL: Duration = Duration::from_secs(5);
/// Nobody else takes a mail that is being sent for this long.
const LEASE_MS: i64 = 180_000;
const SEND_TIMEOUT: Duration = Duration::from_secs(90);
/// Wait before each retry, about nine hours in all.
const RETRY_AFTER_SECS: [i64; 5] = [60, 300, 1800, 7200, 21_600];
/// When a mail is tried whose server could not be looked up yet.
const NOT_ASKED_MS: i64 = 5_000;
/// Mail that could not be sent is listed for this long.
const KEEP_FAILED_MS: i64 = 30 * 86_400_000;
/// Most mails that may wait for one site.
const MAX_WAITING: i64 = 2000;

/// Site settings, under the editor guard.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site}/mail", get(read).put(save))
        .route("/sites/{site}/mail/test", post(test))
}

/// A person's own choices, for anyone signed in.
pub(crate) fn preference_routes() -> Router<AppState> {
    Router::new().route(
        "/notifications/preferences",
        get(preferences).put(save_preferences),
    )
}

async fn load(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<Option<(bool, Settings)>, DbError> {
    let row: Option<(bool, String)> =
        sqlx::query_as("SELECT enabled, settings FROM site_mail WHERE site_id = ?")
            .bind(site)
            .fetch_optional(conn)
            .await?;
    row.map(|(enabled, settings)| Ok((enabled, serde_json::from_str(&settings)?)))
        .transpose()
}

async fn require_site(conn: &mut SqliteConnection, site: &str) -> Res<()> {
    gesso_db::sites::get_in(conn, site)
        .await?
        .map(|_| ())
        .ok_or_else(|| ApiError::not_found().into())
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct Failure {
    recipient: String,
    subject: String,
    error: Option<String>,
    created_at: i64,
}

async fn view(conn: &mut SqliteConnection, site: &str) -> Res<Json<Value>> {
    let (enabled, settings) = load(conn, site).await?.unwrap_or_default();
    let waiting: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM mail_outbox WHERE site_id = ? AND status = 'pending'",
    )
    .bind(site)
    .fetch_one(&mut *conn)
    .await
    .map_err(DbError::from)?;
    let failures: Vec<Failure> = sqlx::query_as(
        "SELECT recipient, subject, error, created_at FROM mail_outbox
         WHERE site_id = ? AND status = 'failed' ORDER BY id DESC LIMIT 20",
    )
    .bind(site)
    .fetch_all(conn)
    .await
    .map_err(DbError::from)?;
    Ok(Json(json!({
        "enabled": enabled,
        "from": settings.notify_from,
        "resendConfigured": !settings.resend_api_key.is_empty(),
        "smtpHost": settings.smtp_host,
        "smtpPort": settings.smtp_port,
        "smtpUsername": settings.smtp_username,
        "smtpConfigured": !settings.smtp_password.is_empty(),
        "waiting": waiting,
        "failures": failures,
    })))
}

async fn read(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    require_site(&mut conn, &site).await?;
    view(&mut conn, &site).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Change {
    enabled: Option<bool>,
    from: Option<String>,
    resend_api_key: Option<String>,
    smtp_host: Option<String>,
    smtp_port: Option<u16>,
    smtp_username: Option<String>,
    smtp_password: Option<String>,
    #[serde(default)]
    clear_resend_api_key: bool,
    #[serde(default)]
    clear_smtp_password: bool,
}

impl WireBody for Change {
    const MAX_BYTES: usize = 8 * 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(change): Wire<Change>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    require_site(&mut tx, &site).await?;
    let (was_enabled, current) = load(&mut tx, &site).await?.unwrap_or_default();
    let next = current.merge(
        SettingsPatch {
            notify_from: change.from,
            resend_api_key: change.resend_api_key,
            smtp_host: change.smtp_host,
            smtp_port: change.smtp_port,
            smtp_username: change.smtp_username,
            smtp_password: change.smtp_password,
            clear_resend_api_key: change.clear_resend_api_key,
            clear_smtp_password: change.clear_smtp_password,
            ..SettingsPatch::default()
        },
        &Secrets::site(state.secret.as_ref(), &site),
    )?;
    let enabled = change.enabled.unwrap_or(was_enabled);
    if enabled && !next.has_mail_server() {
        return Err(Fail::field(
            "smtpHost",
            "Enter a mail server or a Resend key.",
        ));
    }
    if enabled && next.notify_from.is_empty() {
        return Err(Fail::field("from", "Enter the address mail is sent from."));
    }
    sqlx::query(
        "INSERT INTO site_mail (site_id, enabled, settings, updated_at) VALUES (?, ?, ?, ?)
         ON CONFLICT(site_id) DO UPDATE SET enabled = excluded.enabled,
            settings = excluded.settings, updated_at = excluded.updated_at",
    )
    .bind(&site)
    .bind(enabled)
    .bind(serde_json::to_string(&next).map_err(DbError::from)?)
    .bind(gesso_db::now_ms())
    .execute(&mut *tx)
    .await
    .map_err(DbError::from)?;
    if !enabled {
        sqlx::query("DELETE FROM mail_outbox WHERE site_id = ? AND status = 'pending'")
            .bind(&site)
            .execute(&mut *tx)
            .await
            .map_err(DbError::from)?;
    }
    let mut changed = current.changed(&next).replace("notifyFrom", "from");
    if enabled != was_enabled {
        let state = if enabled { "enabled" } else { "disabled" };
        changed = match changed.as_str() {
            "" => state.to_owned(),
            names => format!("{state}, {names}"),
        };
    }
    if !changed.is_empty() {
        audit::record(
            &mut *tx,
            "site.mail",
            Some(&user.0.user_id),
            Some(&site),
            Some(&ip.to_string()),
            Some(&changed),
        )
        .await?;
    }
    let saved = view(&mut tx, &site).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(saved)
}

/// Send one mail to the person who asks, now, and say how it went.
async fn test(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    require_site(&mut conn, &site).await?;
    let settings = load(&mut conn, &site).await?.unwrap_or_default().1;
    drop(conn);
    let Some(address) = gesso_db::account::email(&state.pool, &user.0.user_id).await? else {
        return Err(ApiError::unprocessable("Your account has no email address.").into());
    };
    let sent = tokio::time::timeout(
        Duration::from_secs(25),
        deliver(
            &state,
            &ResolverFor::person(Feature::Mail, &user.0.user_id),
            &site,
            &settings,
            &address,
            "Test mail from GessoCMS",
            "Mail from this site works.\n",
        ),
    )
    .await
    .unwrap_or(Err(MailError::Network));
    Ok(Json(match sent {
        Ok(()) => json!({ "sent": true, "to": address }),
        Err(err) => json!({ "sent": false, "to": address, "error": err.to_string() }),
    }))
}

async fn deliver(
    state: &AppState,
    names: &ResolverFor,
    site: &str,
    settings: &Settings,
    to: &str,
    subject: &str,
    text: &str,
) -> Result<(), MailError> {
    match Mailer::open(settings, &Secrets::site(state.secret.as_ref(), site))? {
        Some(mailer) => mailer.send(names, to, subject, text).await,
        None => Err(MailError::Config),
    }
}

/// Add a mail to the outbox. A site that already has too much waiting drops it.
pub(crate) async fn queue_in(
    conn: &mut SqliteConnection,
    site: &str,
    to: &str,
    subject: &str,
    body: &str,
) -> Result<(), DbError> {
    let now = gesso_db::now_ms();
    let subject: String = subject.chars().filter(|c| !c.is_control()).collect();
    sqlx::query(
        "INSERT INTO mail_outbox (site_id, recipient, subject, body, next_attempt_at, created_at)
         SELECT ?1, ?2, ?3, ?4, ?5, ?5
         WHERE (SELECT count(*) FROM mail_outbox WHERE site_id = ?1 AND status = 'pending') < ?6",
    )
    .bind(site)
    .bind(to)
    .bind(subject.chars().take(200).collect::<String>())
    .bind(body)
    .bind(now)
    .bind(MAX_WAITING)
    .execute(conn)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct Queued {
    id: i64,
    site_id: String,
    recipient: String,
    subject: String,
    body: String,
    attempts: i64,
}

async fn claim(pool: &SqlitePool, now: i64) -> Result<Option<Queued>, DbError> {
    let next: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM mail_outbox WHERE status = 'pending' AND next_attempt_at <= ?
         ORDER BY next_attempt_at, id LIMIT 1",
    )
    .bind(now)
    .fetch_optional(pool)
    .await?;
    let Some(id) = next else { return Ok(None) };
    Ok(sqlx::query_as(
        "UPDATE mail_outbox SET attempts = attempts + 1, next_attempt_at = ?
         WHERE id = ? AND status = 'pending' AND next_attempt_at <= ?
         RETURNING id, site_id, recipient, subject, body, attempts",
    )
    .bind(now + LEASE_MS)
    .bind(id)
    .bind(now)
    .fetch_optional(&mut *gesso_db::turn(pool).await?)
    .await?)
}

/// Send the outbox until the process stops.
pub(crate) async fn run(state: AppState) {
    let mut ticks = tokio::time::interval(POLL);
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        if let Err(error) = send_due(&state, gesso_db::now_ms()).await {
            tracing::error!(%error, "sending queued mail failed");
        }
    }
}

pub(crate) async fn send_due(state: &AppState, now: i64) -> Result<(), DbError> {
    sqlx::query("DELETE FROM mail_outbox WHERE status = 'failed' AND created_at < ?")
        .bind(now - KEEP_FAILED_MS)
        .execute(&mut *gesso_db::turn(&state.pool).await?)
        .await?;
    let names = ResolverFor::feature(Feature::Mail);
    while let Some(mail) = claim(&state.pool, now).await? {
        let mut conn = state.pool.acquire().await?;
        let settings = load(&mut conn, &mail.site_id).await?;
        drop(conn);
        let sent = match settings {
            Some((true, settings)) => tokio::time::timeout(
                SEND_TIMEOUT,
                deliver(
                    state,
                    &names,
                    &mail.site_id,
                    &settings,
                    &mail.recipient,
                    &mail.subject,
                    &mail.body,
                ),
            )
            .await
            .unwrap_or(Err(MailError::Network)),
            _ => Err(MailError::Config),
        };
        let Err(err) = sent else {
            sqlx::query("DELETE FROM mail_outbox WHERE id = ?")
                .bind(mail.id)
                .execute(&mut *gesso_db::turn(&state.pool).await?)
                .await?;
            continue;
        };
        if matches!(err, MailError::Busy) {
            sqlx::query(
                "UPDATE mail_outbox SET attempts = attempts - 1, next_attempt_at = ? WHERE id = ?",
            )
            .bind(now + NOT_ASKED_MS)
            .bind(mail.id)
            .execute(&mut *gesso_db::turn(&state.pool).await?)
            .await?;
            continue;
        }
        tracing::warn!(error = %err, site_id = %mail.site_id, "notification mail failed");
        let retry = match err {
            MailError::Network | MailError::Smtp(_) => usize::try_from(mail.attempts - 1)
                .ok()
                .and_then(|done| RETRY_AFTER_SECS.get(done)),
            // Trying again cannot fix the settings.
            _ => None,
        };
        sqlx::query(
            "UPDATE mail_outbox SET status = ?, error = ?, next_attempt_at = ? WHERE id = ?",
        )
        .bind(if retry.is_some() { "pending" } else { "failed" })
        .bind(err.to_string())
        .bind(now + retry.copied().unwrap_or_default() * 1000)
        .bind(mail.id)
        .execute(&mut *gesso_db::turn(&state.pool).await?)
        .await?;
    }
    Ok(())
}

#[derive(Serialize, Deserialize, sqlx::FromRow)]
#[serde(deny_unknown_fields)]
struct Preferences {
    mentions: bool,
    comments: bool,
    reviews: bool,
    schedules: bool,
    forms: bool,
}

impl WireBody for Preferences {
    const MAX_BYTES: usize = 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn preferences(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<Json<Value>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let saved: Option<Preferences> = sqlx::query_as(
        "SELECT mentions, comments, reviews, schedules, forms FROM notification_preferences
         WHERE user_id = ?",
    )
    .bind(&user.0.user_id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(DbError::from)?;
    // Same defaults as `notify::Topic::wanted`.
    let preferences = saved.unwrap_or(Preferences {
        mentions: true,
        comments: true,
        reviews: true,
        schedules: true,
        forms: false,
    });
    let mail: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM site_mail WHERE enabled = 1)")
            .fetch_one(&mut *conn)
            .await
            .map_err(DbError::from)?;
    drop(conn);
    let email = gesso_db::account::email(&state.pool, &user.0.user_id).await?;
    Ok(Json(json!({
        "preferences": preferences,
        "email": email,
        "mailEnabled": mail,
        "canReceiveForms": user.can(Permission::ManageSettings),
    })))
}

async fn save_preferences(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Wire(wanted): Wire<Preferences>,
) -> Res<Json<Value>> {
    sqlx::query(
        "INSERT INTO notification_preferences
            (user_id, mentions, comments, reviews, schedules, forms) VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(user_id) DO UPDATE SET mentions = excluded.mentions,
            comments = excluded.comments, reviews = excluded.reviews,
            schedules = excluded.schedules, forms = excluded.forms",
    )
    .bind(&user.0.user_id)
    .bind(wanted.mentions)
    .bind(wanted.comments)
    .bind(wanted.reviews)
    .bind(wanted.schedules)
    .bind(wanted.forms)
    .execute(&mut *gesso_db::turn(&state.pool).await?)
    .await
    .map_err(DbError::from)?;
    preferences(State(state), Extension(user)).await
}
