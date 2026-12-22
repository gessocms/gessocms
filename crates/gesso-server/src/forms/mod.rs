//! Site forms and their public submission pages.
pub(crate) mod csv;
mod fields;
pub(crate) mod mail;
mod protect;
pub(crate) mod settings;
mod turnstile;

use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::wire::{Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::policy::Bypass;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Form, Json, Router};
use fields::{validate_answers, Field, Kind, MAX_FIELDS};
use gesso_core::{content::new_id, roles::Permission};
use gesso_db::{audit, DbError};
use protect::{
    allowed_origins, honeypot_filled, origin_allowed, request_origin, reserved_field, HONEYPOT,
    TURNSTILE_FIELD,
};
use serde::Deserialize;
use serde_json::{json, Value};
use settings::{Secrets, Settings, SettingsPatch};
use std::collections::BTreeMap;
use std::net::IpAddr;

// Allow thirty full textarea answers even when UTF-8 is percent-encoded.
const BODY_LIMIT: usize = 320 * 1024;
const MAX_FORMS: i64 = 100;
const SUBMISSION_BATCH: usize = 25;
const CSV_BATCH: i64 = 500;
/// Most submissions one bulk delete may name.
const MAX_BULK_DELETE: usize = 500;
/// Rows one retention statement removes, so a sweep never holds the write lock
/// for long.
const SWEEP_BATCH: i64 = 1000;
const DAY_MS: i64 = 86_400_000;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site_id}/forms", get(list).post(create))
        .route(
            "/sites/{site_id}/forms/{form_id}",
            axum::routing::patch(update).delete(remove),
        )
        .route(
            "/sites/{site_id}/forms/{form_id}/submissions",
            get(submissions),
        )
        .route(
            "/sites/{site_id}/forms/{form_id}/submissions/delete",
            post(remove_submissions),
        )
        .route(
            "/sites/{site_id}/forms/{form_id}/submissions/{submission_id}",
            delete(remove_submission),
        )
        .route(
            "/sites/{site_id}/forms/{form_id}/submissions.csv",
            get(export_csv_nested),
        )
        .route("/forms/{form_id}/submissions.csv", get(export_csv))
}

pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/forms/{form_id}", get(hosted).post(submit))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Draft {
    title: String,
    fields: Vec<Field>,
    #[serde(default)]
    settings: Option<SettingsPatch>,
}

impl Draft {
    fn tidy(&mut self) {
        self.title = self.title.trim().to_owned();
        for field in &mut self.fields {
            field.label = field.label.trim().to_owned();
            for option in &mut field.options {
                *option = option.trim().to_owned();
            }
        }
    }

    /// The new form for a review request, which a reviewer reads. Settings hold
    /// passwords, so an owner adds them afterwards.
    pub(crate) fn proposed(mut self) -> Res<(String, Value)> {
        if self.settings.is_some() {
            return Err(ApiError::unprocessable(
                "Ask for the form first. An owner adds its settings afterwards.",
            )
            .into());
        }
        self.tidy();
        let form = json!({ "title": self.title, "fields": self.fields, "open": true });
        Ok((self.title, form))
    }
}

impl WireBody for Draft {
    const MAX_BYTES: usize = 96 * 1024;

    fn validate(&self) -> Res<()> {
        let title = self.title.trim();
        if title.is_empty() || title.chars().count() > 100 {
            return Err(ApiError::bad_request("Enter a form name of up to 100 characters.").into());
        }
        if !(1..=MAX_FIELDS).contains(&self.fields.len()) {
            return Err(ApiError::bad_request("Add between 1 and 30 fields.").into());
        }
        for field in &self.fields {
            if let Err(message) = field.validate_definition() {
                return Err(ApiError::bad_request(message).into());
            }
        }
        Ok(())
    }
}

fn decode<T: serde::de::DeserializeOwned>(stored: &str) -> Result<T, DbError> {
    serde_json::from_str(stored).map_err(DbError::Json)
}

/// Mail, Turnstile and origin settings are shown only to people who manage them.
fn form_json(
    id: &str,
    title: &str,
    active: bool,
    fields: &[Field],
    settings: Option<&Settings>,
) -> Value {
    json!({
        "id": id,
        "title": title,
        "active": active,
        "fields": fields,
        "settings": settings.map(Settings::public),
    })
}

async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    gesso_db::sites::get(&state.pool, &site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let rows: Vec<(String, String, String, bool, String)> = sqlx::query_as(
        "SELECT id, title, fields, active, settings FROM forms WHERE site_id = ?
         ORDER BY created_at DESC, id DESC LIMIT ?",
    )
    .bind(site)
    .bind(MAX_FORMS)
    .fetch_all(&state.pool)
    .await
    .map_err(DbError::from)?;
    let manage = user.can(Permission::ManageSettings);
    let mut forms = Vec::with_capacity(rows.len());
    for (id, title, fields, active, settings) in rows {
        let fields = decode::<Vec<Field>>(&fields)?;
        let settings = decode::<Settings>(&settings)?;
        forms.push(form_json(
            &id,
            &title,
            active,
            &fields,
            manage.then_some(&settings),
        ));
    }
    Ok(Json(json!({ "forms": forms })))
}

/// Add a form, open for responses. `form` is `(id, title, fields)`.
async fn insert(
    conn: &mut sqlx::SqliteConnection,
    actor: Actor<'_>,
    site: &str,
    (id, title, fields): (&str, &str, &[Field]),
    settings: &Settings,
) -> Res<()> {
    let changed = sqlx::query(
        "INSERT INTO forms (id, site_id, title, fields, settings, created_at)
         SELECT ?, ?, ?, ?, ?, ? WHERE (SELECT count(*) FROM forms WHERE site_id = ?) < ?",
    )
    .bind(id)
    .bind(site)
    .bind(title)
    .bind(json!(fields).to_string())
    .bind(json!(settings).to_string())
    .bind(gesso_db::now_ms())
    .bind(site)
    .bind(MAX_FORMS)
    .execute(&mut *conn)
    .await
    .map_err(DbError::from)?;
    if changed.rows_affected() == 0 {
        return Err(ApiError::bad_request("This site has reached its limit of 100 forms.").into());
    }
    log(conn, "form.create", actor, id, None).await?;
    Ok(())
}

/// Add the form of an approved request. `form` is what [`Draft::proposed`] made.
pub(crate) async fn create_proposed(
    conn: &mut sqlx::SqliteConnection,
    actor: Actor<'_>,
    site: &str,
    id: &str,
    form: &Value,
) -> Res<()> {
    let title = form["title"].as_str().unwrap_or_default();
    let fields: Vec<Field> =
        serde_json::from_value(form["fields"].clone()).map_err(DbError::from)?;
    let form = (id, title, fields.as_slice());
    insert(conn, actor, site, form, &Settings::default()).await
}

/// A form as visitors meet it. `None` when the site has no such form.
pub(crate) async fn shown(
    conn: &mut sqlx::SqliteConnection,
    site: &str,
    form: &str,
) -> Result<Option<Value>, DbError> {
    let row: Option<(String, String, bool, String)> = sqlx::query_as(
        "SELECT title, fields, active, settings FROM forms WHERE id = ? AND site_id = ?",
    )
    .bind(form)
    .bind(site)
    .fetch_optional(conn)
    .await?;
    row.map(|(title, fields, active, settings)| {
        Ok(json!({
            "title": title, "fields": decode::<Value>(&fields)?, "open": active,
            "botCheck": decode::<Settings>(&settings)?.turnstile_enabled(),
        }))
    })
    .transpose()
}

/// Start or stop accepting responses.
pub(crate) async fn set_open(
    conn: &mut sqlx::SqliteConnection,
    actor: Actor<'_>,
    form: &str,
    open: bool,
) -> Result<(), DbError> {
    sqlx::query("UPDATE forms SET active = ? WHERE id = ?")
        .bind(open)
        .bind(form)
        .execute(&mut *conn)
        .await?;
    let event = if open { "form.open" } else { "form.close" };
    log(conn, event, actor, form, None).await
}

async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(site): Path<String>,
    Wire(mut body): Wire<Draft>,
) -> Res<(StatusCode, Json<Value>)> {
    // A form accepts public responses as soon as it exists.
    user.require(Permission::Publish)?;
    if body.settings.is_some() {
        user.require(Permission::ManageSettings)?;
    }
    body.tidy();
    let id = new_id();
    let settings = Settings::default()
        .merge(
            body.settings.unwrap_or_default(),
            &Secrets::form(state.secret.as_ref(), &id),
        )
        .map_err(ApiError::from)?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    gesso_db::sites::get_in(&mut tx, &site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let ip = ip.to_string();
    let form = (id.as_str(), body.title.as_str(), body.fields.as_slice());
    insert(&mut tx, Actor::of(&user, &ip), &site, form, &settings).await?;
    // Second, so that the reason is recorded with the form's name.
    bypass
        .live(&mut tx, &user, &site, &id, "form.create")
        .await?;
    tx.commit().await.map_err(DbError::from)?;
    let shown = user.can(Permission::ManageSettings).then_some(&settings);
    Ok((
        StatusCode::CREATED,
        Json(form_json(&id, &body.title, true, &body.fields, shown)),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    #[serde(default)]
    active: Option<bool>,
    #[serde(default)]
    settings: Option<SettingsPatch>,
}

impl WireBody for Update {
    const MAX_BYTES: usize = 16 * 1024;

    fn validate(&self) -> Res<()> {
        if self.active.is_none() && self.settings.is_none() {
            return Err(ApiError::bad_request("empty patch").into());
        }
        Ok(())
    }
}

async fn update(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path((site, form)): Path<(String, String)>,
    Wire(body): Wire<Update>,
) -> Res<StatusCode> {
    user.require(Permission::Publish)?;
    if body.settings.is_some() {
        user.require(Permission::ManageSettings)?;
    }
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let row: Option<(bool, String)> =
        sqlx::query_as("SELECT active, settings FROM forms WHERE id = ? AND site_id = ?")
            .bind(&form)
            .bind(&site)
            .fetch_optional(&mut *tx)
            .await
            .map_err(DbError::from)?;
    let Some((was_active, stored)) = row else {
        return Err(ApiError::not_found().into());
    };
    let before = decode::<Settings>(&stored)?;
    let ip = ip.to_string();
    if let Some(patch) = body.settings {
        let next = before
            .merge(patch, &Secrets::form(state.secret.as_ref(), &form))
            .map_err(ApiError::from)?;
        let changed = before.changed(&next);
        if !changed.is_empty() {
            if was_active && !before.looks_like(&next) {
                bypass
                    .live(&mut tx, &user, &site, &form, "form.settings")
                    .await?;
            }
            sqlx::query("UPDATE forms SET settings = ? WHERE id = ?")
                .bind(json!(next).to_string())
                .bind(&form)
                .execute(&mut *tx)
                .await
                .map_err(DbError::from)?;
            let actor = Actor::of(&user, &ip);
            log(&mut tx, "form.settings", actor, &form, Some(&changed)).await?;
        }
    }
    if let Some(active) = body.active.filter(|active| *active != was_active) {
        let action = if active { "form.open" } else { "form.close" };
        bypass.live(&mut tx, &user, &site, &form, action).await?;
        set_open(&mut tx, Actor::of(&user, &ip), &form, active).await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn log(
    conn: &mut sqlx::SqliteConnection,
    event: &str,
    actor: Actor<'_>,
    form: &str,
    detail: Option<&str>,
) -> Result<(), DbError> {
    audit::record(conn, event, Some(actor.user), Some(form), actor.ip, detail).await
}

/// Erase on disk as well: a freed page otherwise keeps its old text.
async fn begin_erase(
    state: &AppState,
) -> Result<sqlx::Transaction<'static, sqlx::Sqlite>, DbError> {
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    sqlx::query("PRAGMA secure_delete = ON")
        .execute(&mut *tx)
        .await?;
    Ok(tx)
}

async fn require_form(conn: &mut sqlx::SqliteConnection, site: &str, form: &str) -> Res<()> {
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM forms WHERE id = ? AND site_id = ?)")
            .bind(form)
            .bind(site)
            .fetch_one(conn)
            .await
            .map_err(DbError::from)?;
    if exists {
        Ok(())
    } else {
        Err(ApiError::not_found().into())
    }
}

/// Delete a form with every response to it.
async fn remove(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path((site, form)): Path<(String, String)>,
) -> Res<StatusCode> {
    user.require(Permission::ManageSettings)?;
    let mut tx = begin_erase(&state).await?;
    let before = shown(&mut tx, &site, &form)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if before["open"] == true {
        bypass
            .live(&mut tx, &user, &site, &form, "form.delete")
            .await?;
    }
    let gone = sqlx::query("DELETE FROM form_submissions WHERE form_id = ?")
        .bind(&form)
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?
        .rows_affected();
    gesso_db::webhooks::forget_deleted_submissions(&mut tx).await?;
    let (detail, ip) = (format!("{gone} responses"), ip.to_string());
    let actor = Actor::of(&user, &ip);
    log(&mut tx, "form.delete", actor, &form, Some(&detail)).await?;
    sqlx::query("DELETE FROM forms WHERE id = ?")
        .bind(&form)
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove_submission(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site, form, submission)): Path<(String, String, i64)>,
) -> Res<StatusCode> {
    user.require(Permission::ManageSettings)?;
    if erase(
        &state,
        &user,
        ip,
        (&site, &form),
        &Erase::Ids(vec![submission]),
    )
    .await?
        == 0
    {
        return Err(ApiError::not_found().into());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// `{"ids": [1, 2]}` or `{"all": true}`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BulkDelete {
    #[serde(default)]
    ids: Vec<i64>,
    #[serde(default)]
    all: bool,
}

impl WireBody for BulkDelete {
    const MAX_BYTES: usize = 16 * 1024;

    fn validate(&self) -> Res<()> {
        if self.all != self.ids.is_empty() {
            return Err(ApiError::bad_request("Choose the responses to delete.").into());
        }
        if self.ids.len() > MAX_BULK_DELETE {
            return Err(ApiError::bad_request("Delete up to 500 responses at a time.").into());
        }
        Ok(())
    }
}

async fn remove_submissions(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site, form)): Path<(String, String)>,
    Wire(body): Wire<BulkDelete>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    let which = if body.all {
        Erase::All
    } else {
        Erase::Ids(body.ids)
    };
    let deleted = erase(&state, &user, ip, (&site, &form), &which).await?;
    Ok(Json(json!({ "deleted": deleted })))
}

enum Erase {
    Ids(Vec<i64>),
    All,
}

async fn erase(
    state: &AppState,
    user: &AuthUser,
    ip: IpAddr,
    (site, form): (&str, &str),
    which: &Erase,
) -> Res<u64> {
    let mut tx = begin_erase(state).await?;
    require_form(&mut tx, site, form).await?;
    let query = match which {
        Erase::All => sqlx::query("DELETE FROM form_submissions WHERE form_id = ?").bind(form),
        Erase::Ids(ids) => sqlx::query(
            "DELETE FROM form_submissions
             WHERE form_id = ? AND id IN (SELECT value FROM json_each(?))",
        )
        .bind(form)
        .bind(json!(ids).to_string()),
    };
    let deleted = query
        .execute(&mut *tx)
        .await
        .map_err(DbError::from)?
        .rows_affected();
    if deleted > 0 {
        gesso_db::webhooks::forget_deleted_submissions(&mut tx).await?;
        let detail = match which {
            Erase::All => format!("all {deleted} responses"),
            Erase::Ids(ids) if ids.len() == 1 => format!("response {}", ids[0]),
            Erase::Ids(_) => format!("{deleted} responses"),
        };
        let event = "form.submissions.delete";
        let ip = ip.to_string();
        let actor = Actor::of(user, &ip);
        log(&mut tx, event, actor, form, Some(&detail)).await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    Ok(deleted)
}

/// Apply retention periods at start and then every hour.
pub(crate) async fn run_retention(state: AppState) {
    let mut ticks = tokio::time::interval(std::time::Duration::from_secs(3600));
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticks.tick().await;
        if let Err(error) = sweep(&state, gesso_db::now_ms()).await {
            tracing::error!(%error, "deleting expired form responses failed");
        }
    }
}

/// Delete responses past their form's retention period.
async fn sweep(state: &AppState, now: i64) -> Result<(), DbError> {
    let forms: Vec<(String, i64)> = sqlx::query_as(
        "SELECT id, json_extract(settings, '$.retentionDays') FROM forms
         WHERE json_extract(settings, '$.retentionDays') > 0",
    )
    .fetch_all(&state.pool)
    .await?;
    for (form, days) in forms {
        let cutoff = now - days.saturating_mul(DAY_MS);
        loop {
            let mut tx = begin_erase(state).await?;
            let gone = sqlx::query(
                "DELETE FROM form_submissions WHERE id IN (
                    SELECT id FROM form_submissions WHERE form_id = ? AND created_at < ? LIMIT ?)",
            )
            .bind(&form)
            .bind(cutoff)
            .bind(SWEEP_BATCH)
            .execute(&mut *tx)
            .await?
            .rows_affected();
            if gone > 0 {
                gesso_db::webhooks::forget_deleted_submissions(&mut tx).await?;
                let detail = format!("{gone} responses older than {days} days");
                audit::record(
                    &mut *tx,
                    "form.submissions.expire",
                    None,
                    Some(&form),
                    None,
                    Some(&detail),
                )
                .await?;
            }
            tx.commit().await?;
            if gone < SWEEP_BATCH as u64 {
                break;
            }
        }
    }
    Ok(())
}

/// Seal form and site mail secrets stored by an older version. See
/// [`crate::secretbox::migrate`].
pub(crate) async fn migrate_secrets(
    conn: &mut sqlx::SqliteConnection,
    keys: &crate::secretbox::Keyring,
    tally: &mut crate::secretbox::Tally,
) -> Result<(), DbError> {
    let forms: Vec<(String, String)> = sqlx::query_as("SELECT id, settings FROM forms")
        .fetch_all(&mut *conn)
        .await?;
    for (id, stored) in forms {
        let mut settings = decode::<Settings>(&stored)?;
        if settings.refresh(keys, &Secrets::form(None, &id), tally) {
            sqlx::query("UPDATE forms SET settings = ? WHERE id = ?")
                .bind(json!(settings).to_string())
                .bind(&id)
                .execute(&mut *conn)
                .await?;
        }
    }
    let sites: Vec<(String, String)> = sqlx::query_as("SELECT site_id, settings FROM site_mail")
        .fetch_all(&mut *conn)
        .await?;
    for (id, stored) in sites {
        let mut settings = decode::<Settings>(&stored)?;
        if settings.refresh(keys, &Secrets::site(None, &id), tally) {
            sqlx::query("UPDATE site_mail SET settings = ? WHERE site_id = ?")
                .bind(json!(settings).to_string())
                .bind(&id)
                .execute(&mut *conn)
                .await?;
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    before: Option<i64>,
}

async fn submissions(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path((site, form)): Path<(String, String)>,
    Query(cursor): Query<Cursor>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM forms WHERE id = ? AND site_id = ?)")
            .bind(&form)
            .bind(site)
            .fetch_one(&state.pool)
            .await
            .map_err(DbError::from)?;
    if !exists {
        return Err(ApiError::not_found().into());
    }
    let rows: Vec<(i64, i64, String)> = sqlx::query_as(
        "SELECT id, created_at, answers FROM form_submissions
         WHERE form_id = ? AND id < ? ORDER BY id DESC LIMIT ?",
    )
    .bind(form)
    .bind(cursor.before.unwrap_or(i64::MAX))
    .bind(SUBMISSION_BATCH as i64 + 1)
    .fetch_all(&state.pool)
    .await
    .map_err(DbError::from)?;
    let next = (rows.len() > SUBMISSION_BATCH).then(|| rows[SUBMISSION_BATCH - 1].0);
    let mut entries = Vec::new();
    for (id, at, answers) in rows.into_iter().take(SUBMISSION_BATCH) {
        entries.push(
            json!({ "id": id, "createdAt": at, "answers": decode::<Vec<String>>(&answers)? }),
        );
    }
    Ok(Json(json!({ "submissions": entries, "nextBefore": next })))
}

async fn form_for_export(
    state: &AppState,
    form_id: &str,
    site_id: Option<&str>,
) -> Res<(Vec<Field>, String)> {
    let row: Option<(String, String)> = if let Some(site) = site_id {
        sqlx::query_as("SELECT fields, site_id FROM forms WHERE id = ? AND site_id = ?")
            .bind(form_id)
            .bind(site)
            .fetch_optional(&state.pool)
            .await
            .map_err(DbError::from)?
    } else {
        sqlx::query_as("SELECT fields, site_id FROM forms WHERE id = ?")
            .bind(form_id)
            .fetch_optional(&state.pool)
            .await
            .map_err(DbError::from)?
    };
    let (fields, _) = row.ok_or_else(ApiError::not_found)?;
    Ok((decode(&fields)?, form_id.to_owned()))
}

async fn write_csv(state: &AppState, form_id: &str, fields: &[Field]) -> Res<Response> {
    let mut out = csv::header_row(fields);
    let mut before = i64::MAX;
    loop {
        let rows: Vec<(i64, i64, String)> = sqlx::query_as(
            "SELECT id, created_at, answers FROM form_submissions
             WHERE form_id = ? AND id < ? ORDER BY id DESC LIMIT ?",
        )
        .bind(form_id)
        .bind(before)
        .bind(CSV_BATCH)
        .fetch_all(&state.pool)
        .await
        .map_err(DbError::from)?;
        if rows.is_empty() {
            break;
        }
        before = rows.last().map_or(0, |row| row.0);
        for (_, created_at, answers) in rows {
            let answers = decode::<Vec<String>>(&answers)?;
            out.push_str(&csv::data_row(created_at, &answers));
        }
    }
    let filename = format!("attachment; filename=\"form-{form_id}-submissions.csv\"");
    Ok((
        StatusCode::OK,
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/csv; charset=utf-8"),
            ),
            (
                header::CONTENT_DISPOSITION,
                HeaderValue::from_str(&filename).unwrap_or_else(|_| {
                    HeaderValue::from_static("attachment; filename=\"submissions.csv\"")
                }),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
        ],
        out,
    )
        .into_response())
}

async fn export_csv(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(form): Path<String>,
) -> Res<Response> {
    export(&state, &user, ip, &form, None).await
}

async fn export(
    state: &AppState,
    user: &AuthUser,
    ip: IpAddr,
    form: &str,
    site: Option<&str>,
) -> Res<Response> {
    user.require(Permission::ManageSettings)?;
    let (fields, id) = form_for_export(state, form, site).await?;
    let csv = write_csv(state, &id, &fields).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let ip = ip.to_string();
    let actor = Actor::of(user, &ip);
    log(&mut conn, "form.export", actor, &id, None).await?;
    Ok(csv)
}

async fn export_csv_nested(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path((site, form)): Path<(String, String)>,
) -> Res<Response> {
    export(&state, &user, ip, &form, Some(&site)).await
}

struct ActiveForm {
    title: String,
    fields: Vec<Field>,
    settings: Settings,
    site_id: String,
    site_domain: String,
}

async fn load_active(state: &AppState, id: &str) -> Res<ActiveForm> {
    let row: Option<(String, String, String, String, String)> = sqlx::query_as(
        "SELECT f.title, f.fields, f.settings, f.site_id, s.domain
         FROM forms f JOIN sites s ON s.id = f.site_id
         WHERE f.id = ? AND f.active = 1",
    )
    .bind(id)
    .fetch_optional(&state.pool)
    .await
    .map_err(DbError::from)?;
    let (title, fields, settings, site_id, site_domain) = row.ok_or_else(ApiError::not_found)?;
    Ok(ActiveForm {
        title,
        fields: decode(&fields)?,
        settings: decode(&settings)?,
        site_id,
        site_domain,
    })
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn public_page(status: StatusCode, title: &str, extra_csp: &str, body: String) -> Response {
    let title = escape(title);
    let csp = format!(
        "default-src 'none'; style-src 'unsafe-inline'; {extra_csp}form-action 'self'; base-uri 'none'; frame-ancestors 'none'"
    );
    let html = format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>{title}</title>
        <style>body{{font:1rem/1.5 system-ui;margin:0;color:#202124;background:#f6f6f4}}main{{max-width:36rem;margin:5vh auto;padding:clamp(1rem,4vw,2rem);box-sizing:border-box;background:white;border:1px solid #ddd;border-radius:1rem}}label,input,textarea,select{{display:block;width:100%;box-sizing:border-box}}label{{margin:1rem 0}}input,textarea,select,button{{font:inherit;padding:.65rem;border:1px solid #777;border-radius:.4rem}}input[type=checkbox]{{width:auto;display:inline-block;margin-right:.4rem}}button{{background:#202124;color:white;cursor:pointer}}h1,label{{overflow-wrap:anywhere}}.hp{{position:absolute;left:-10000px;top:auto;width:1px;height:1px;overflow:hidden}}</style>
        <main><h1>{title}</h1>{body}</main></html>"#
    );
    (
        status,
        [
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_str(&csp)
                    .unwrap_or_else(|_| HeaderValue::from_static("default-src 'none'")),
            ),
            (
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            ),
        ],
        Html(html),
    )
        .into_response()
}

fn turnstile_csp(enabled: bool) -> &'static str {
    if enabled {
        "script-src https://challenges.cloudflare.com; frame-src https://challenges.cloudflare.com; connect-src https://challenges.cloudflare.com; "
    } else {
        ""
    }
}

fn render_form(
    title: &str,
    fields: &[Field],
    settings: &Settings,
    values: &BTreeMap<String, String>,
    error: Option<&str>,
) -> Response {
    use std::fmt::Write as _;
    let mut body = String::new();
    if let Some(error) = error {
        let _ = write!(body, "<p role=\"alert\">{}</p>", escape(error));
    }
    if settings.turnstile_enabled() {
        body.push_str(
            r#"<script src="https://challenges.cloudflare.com/turnstile/v0/api.js" async defer></script>"#,
        );
    }
    body.push_str("<form method=\"post\">");
    let _ = write!(
        body,
        r#"<div class="hp" aria-hidden="true"><label>Leave blank<input type="text" name="{HONEYPOT}" tabindex="-1" autocomplete="off"></label></div>"#
    );
    for (index, field) in fields.iter().enumerate() {
        let name = format!("field{index}");
        let value = values.get(&name).map_or_else(String::new, |value| {
            escape(&value.chars().take(field.kind.limit()).collect::<String>())
        });
        let required = if field.required { " required" } else { "" };
        let label = escape(&field.label);
        let max = field.kind.limit();
        match field.kind {
            Kind::Checkbox => {
                let checked = if value == "yes" { " checked" } else { "" };
                let _ = write!(
                    body,
                    r#"<label><input name="{name}" type="checkbox" value="yes"{required}{checked}>{label}</label>"#
                );
            }
            Kind::Select => {
                let _ = write!(body, "<label>{label}<select name=\"{name}\"{required}>");
                if !field.required {
                    body.push_str(r#"<option value=""></option>"#);
                }
                for option in &field.options {
                    let option = option.trim();
                    let selected = if value == option { " selected" } else { "" };
                    let _ = write!(
                        body,
                        r#"<option value="{}"{selected}>{}</option>"#,
                        escape(option),
                        escape(option)
                    );
                }
                body.push_str("</select></label>");
            }
            Kind::Textarea => {
                let _ = write!(
                    body,
                    r#"<label>{label}<textarea name="{name}" rows="5" maxlength="{max}"{required}>{value}</textarea></label>"#
                );
            }
            Kind::Text | Kind::Email | Kind::Tel | Kind::Url | Kind::Number => {
                let kind = match field.kind {
                    Kind::Email => "email",
                    Kind::Tel => "tel",
                    Kind::Url => "url",
                    Kind::Number => "number",
                    _ => "text",
                };
                let _ = write!(
                    body,
                    r#"<label>{label}<input name="{name}" type="{kind}" value="{value}" maxlength="{max}"{required}></label>"#
                );
            }
        }
    }
    if settings.turnstile_enabled() {
        let key = escape(settings.turnstile_site_key.trim());
        let _ = write!(
            body,
            r#"<div class="cf-turnstile" data-sitekey="{key}"></div>"#
        );
    }
    body.push_str("<button type=\"submit\">Submit</button></form>");
    public_page(
        if error.is_some() {
            StatusCode::UNPROCESSABLE_ENTITY
        } else {
            StatusCode::OK
        },
        title,
        turnstile_csp(settings.turnstile_enabled()),
        body,
    )
}

async fn hosted(State(state): State<AppState>, Path(id): Path<String>) -> Res<Response> {
    let form = load_active(&state, &id).await?;
    Ok(render_form(
        &form.title,
        &form.fields,
        &form.settings,
        &BTreeMap::new(),
        None,
    ))
}

fn thanks() -> Response {
    public_page(
        StatusCode::OK,
        "Thank you",
        "",
        "<p>Your response was submitted.</p>".into(),
    )
}

fn strip_reserved(values: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    values
        .iter()
        .filter(|(key, _)| !reserved_field(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

async fn submit(
    State(state): State<AppState>,
    Path(id): Path<String>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Form(values): Form<BTreeMap<String, String>>,
) -> Res<Response> {
    let origin = request_origin(&headers).map_err(ApiError::forbidden)?;
    let form = load_active(&state, &id).await?;
    let host = headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok());
    let allowed = allowed_origins(
        &state.origin,
        host,
        &form.site_domain,
        &form.settings.allowed_origins,
    );
    if !origin_allowed(&origin, &allowed) {
        return Err(ApiError::forbidden("origin required").into());
    }
    if honeypot_filled(&values) {
        return Ok(thanks());
    }
    if !state.form_limiter.allow(ip, &id) {
        return Ok(public_page(
            StatusCode::TOO_MANY_REQUESTS,
            &form.title,
            "",
            "<p role=\"alert\">Please try again shortly.</p>".into(),
        ));
    }
    if form.settings.turnstile_enabled() {
        let token = values.get(TURNSTILE_FIELD).map_or("", String::as_str);
        // A secret that cannot be opened refuses the post, like a failed check.
        let secret = Secrets::form(state.secret.as_ref(), &id)
            .open("turnstileSecret", &form.settings.turnstile_secret)
            .unwrap_or_else(|_| {
                tracing::error!(form_id = %id, "the saved Turnstile secret cannot be opened");
                String::new()
            });
        match turnstile::verify(&secret, token, Some(&ip.to_string())).await {
            Ok(true) => {}
            _ => {
                return Ok(render_form(
                    &form.title,
                    &form.fields,
                    &form.settings,
                    &values,
                    Some("Please complete the verification."),
                ));
            }
        }
    }
    let answers = match validate_answers(&form.fields, &strip_reserved(&values)) {
        Ok(answers) => answers,
        Err(error) => {
            return Ok(render_form(
                &form.title,
                &form.fields,
                &form.settings,
                &values,
                Some(&error),
            ))
        }
    };
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let active: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM forms WHERE id = ? AND active = 1)")
            .bind(&id)
            .fetch_one(&mut *tx)
            .await
            .map_err(DbError::from)?;
    if !active {
        return Err(ApiError::not_found().into());
    }
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM form_submissions WHERE form_id = ?")
        .bind(&id)
        .fetch_one(&mut *tx)
        .await
        .map_err(DbError::from)?;
    let cap = form.settings.cap();
    if count >= cap {
        let first = mark_cap_alert(&mut tx, &id, &form.site_id, ip).await?;
        tx.commit().await.map_err(DbError::from)?;
        if first {
            let text = format!(
                "The form \"{}\" is full and is not accepting new responses.\n",
                form.title
            );
            tracing::warn!(site_id = %form.site_id, "form submission cap reached");
            notify(
                &state,
                &id,
                &form.settings,
                format!("{} is full", form.title),
                text,
            );
        }
        return Ok(public_page(
            StatusCode::INSUFFICIENT_STORAGE,
            &form.title,
            "",
            "<p role=\"alert\">This form is not accepting new responses.</p>".into(),
        ));
    }
    let submission: Option<i64> = sqlx::query_scalar(
        "INSERT INTO form_submissions (form_id, answers, created_at)
         SELECT id, ?, ? FROM forms WHERE id = ? AND active = 1 RETURNING id",
    )
    .bind(json!(answers).to_string())
    .bind(gesso_db::now_ms())
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(DbError::from)?;
    let submission_id = submission.ok_or_else(ApiError::not_found)?;
    let fields: Vec<Value> = form
        .fields
        .iter()
        .zip(&answers)
        .map(|(field, answer)| json!({ "label": field.label, "value": answer }))
        .collect();
    let event = crate::webhooks::Event::FormSubmitted {
        form_id: id.clone(),
        site_id: form.site_id.clone(),
        title: form.title.clone(),
        submission_id,
        data: json!(answers),
        fields: json!(fields),
    };
    crate::webhooks::queue_in(&mut tx, &event).await?;
    crate::notify::form_response(&mut tx, &state, &form.site_id, &form.title).await?;
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    let (subject, text) = mail::build_body(&form.title, &form.fields, &answers);
    notify(&state, &id, &form.settings, subject, text);
    Ok(thanks())
}

async fn mark_cap_alert(
    tx: &mut sqlx::Transaction<'static, sqlx::Sqlite>,
    form_id: &str,
    site_id: &str,
    ip: IpAddr,
) -> Res<bool> {
    let already: bool = sqlx::query_scalar(
        "SELECT EXISTS (
            SELECT 1 FROM audit_log
            WHERE event = 'form_cap_reached' AND subject = ?
              AND at >= COALESCE(
                  (SELECT MAX(created_at) FROM form_submissions WHERE form_id = ?),
                  0
              )
         )",
    )
    .bind(form_id)
    .bind(form_id)
    .fetch_one(&mut **tx)
    .await
    .map_err(DbError::from)?;
    if already {
        return Ok(false);
    }
    let ip = ip.to_string();
    audit::record(
        &mut **tx,
        "form_cap_reached",
        None,
        Some(form_id),
        Some(&ip),
        Some(site_id),
    )
    .await?;
    Ok(true)
}

/// Mail this form's own notification address in the background.
fn notify(state: &AppState, form: &str, settings: &Settings, subject: String, text: String) {
    if !settings.notifies() {
        return;
    }
    let mailer = mail::Mailer::open(settings, &Secrets::form(state.secret.as_ref(), form));
    let to = settings.notify_email.trim().to_owned();
    tokio::spawn(async move {
        let sent = match mailer {
            Ok(Some(mailer)) => mailer.send(&to, &subject, &text).await,
            Ok(None) => return,
            Err(err) => Err(err),
        };
        if let Err(err) = sent {
            tracing::warn!(error = %err, "form notification failed");
        }
    });
}

#[cfg(test)]
mod admin_tests;
#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn hosted_form_stores_valid_anonymous_submissions_until_closed() {
        use axum::{body::Body, http::Request};
        use tower::ServiceExt;

        let pool = crate::http::test_pool().await;
        let site = new_id();
        let id = new_id();
        sqlx::query("INSERT INTO sites (id, name, domain, created_at) VALUES (?, 'Site', '', 0)")
            .bind(&site)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO forms (id, site_id, title, fields, created_at) VALUES (?, ?, ?, ?, 0)",
        )
        .bind(&id)
        .bind(site)
        .bind("<Test>")
        .bind(r#"[{"label":"Email","kind":"email","required":true}]"#)
        .execute(&pool)
        .await
        .unwrap();

        let app = crate::http::app(&crate::config::test_config(), pool.clone());
        let path = format!("/forms/{id}");
        let get = app
            .clone()
            .oneshot(Request::get(&path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(get.status(), StatusCode::OK);
        assert_eq!(get.headers()[header::REFERRER_POLICY], "same-origin");
        let html = axum::body::to_bytes(get.into_body(), BODY_LIMIT)
            .await
            .unwrap();
        let page = String::from_utf8_lossy(&html);
        assert!(page.contains("&lt;Test&gt;"));
        assert!(page.contains(HONEYPOT));

        let post = |body: &'static str| {
            Request::post(&path)
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .header(header::ORIGIN, "http://localhost:4848")
                .header(header::HOST, "localhost:4848")
                .body(Body::from(body))
                .unwrap()
        };
        let invalid = app.clone().oneshot(post("field0=invalid")).await.unwrap();
        assert_eq!(invalid.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let valid = app
            .clone()
            .oneshot(post("field0=person%40example.org"))
            .await
            .unwrap();
        assert_eq!(valid.status(), StatusCode::OK);
        sqlx::query("UPDATE forms SET active = 0 WHERE id = ?")
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        let closed = app
            .oneshot(post("field0=person%40example.org"))
            .await
            .unwrap();
        assert_eq!(closed.status(), StatusCode::NOT_FOUND);
        let stored: Vec<String> = sqlx::query_scalar("SELECT answers FROM form_submissions")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(stored, [r#"["person@example.org"]"#]);
    }

    #[tokio::test]
    async fn hosted_form_post_requires_origin() {
        use axum::{body::Body, http::Request};
        use tower::ServiceExt;

        let pool = crate::http::test_pool().await;
        sqlx::query("INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'Site', '', 0)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO forms (id, site_id, title, fields, created_at) VALUES ('f', 's', 'T', ?, 0)",
        )
        .bind(r#"[{"label":"Name","kind":"text","required":false}]"#)
        .execute(&pool)
        .await
        .unwrap();
        let app = crate::http::app(&crate::config::test_config(), pool);
        let res = app
            .oneshot(
                Request::post("/forms/f")
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .body(Body::from("field0=ok"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn hosted_form_accepts_referer_and_rejects_foreign_origins() {
        use axum::{body::Body, http::Request};
        use tower::ServiceExt;

        let pool = crate::http::test_pool().await;
        sqlx::query(
            "INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'Site', 'studio.example', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO forms (id, site_id, title, fields, created_at) VALUES ('f', 's', 'T', ?, 0)",
        )
        .bind(r#"[{"label":"Name","kind":"text","required":false}]"#)
        .execute(&pool)
        .await
        .unwrap();
        let app = crate::http::app(&crate::config::test_config(), pool.clone());
        let referer = app
            .clone()
            .oneshot(
                Request::post("/forms/f")
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .header(header::REFERER, "https://studio.example/contact")
                    .header(header::HOST, "localhost:4848")
                    .body(Body::from("field0=ok"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(referer.status(), StatusCode::OK);
        let foreign = app
            .oneshot(
                Request::post("/forms/f")
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .header(header::ORIGIN, "https://evil.test")
                    .header(header::HOST, "localhost:4848")
                    .body(Body::from("field0=ok"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(foreign.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn honeypot_is_accepted_without_storing() {
        use axum::{body::Body, http::Request};
        use tower::ServiceExt;

        let pool = crate::http::test_pool().await;
        sqlx::query("INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'Site', '', 0)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO forms (id, site_id, title, fields, created_at) VALUES ('f', 's', 'T', ?, 0)",
        )
        .bind(r#"[{"label":"Name","kind":"text","required":false}]"#)
        .execute(&pool)
        .await
        .unwrap();
        let app = crate::http::app(&crate::config::test_config(), pool.clone());
        let res = app
            .oneshot(
                Request::post("/forms/f")
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .header(header::ORIGIN, "http://localhost:4848")
                    .header(header::HOST, "localhost:4848")
                    .body(Body::from("field0=ok&_gotcha=http://spam.test"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM form_submissions")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0);
    }

    #[tokio::test]
    async fn submission_cap_rejects_instead_of_deleting() {
        use axum::{body::Body, http::Request};
        use tower::ServiceExt;

        let pool = crate::http::test_pool().await;
        sqlx::query("INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'Site', '', 0)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO forms (id, site_id, title, fields, settings, created_at)
             VALUES ('f', 's', 'T', ?, ?, 0)",
        )
        .bind(r#"[{"label":"Name","kind":"text","required":false}]"#)
        .bind(r#"{"maxSubmissions":2}"#)
        .execute(&pool)
        .await
        .unwrap();
        for created_at in 1..=2 {
            sqlx::query(
                "INSERT INTO form_submissions (form_id, answers, created_at) VALUES ('f', ?, ?)",
            )
            .bind(format!("[\"{created_at}\"]"))
            .bind(created_at)
            .execute(&pool)
            .await
            .unwrap();
        }
        let app = crate::http::app(&crate::config::test_config(), pool.clone());
        let res = app
            .oneshot(
                Request::post("/forms/f")
                    .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                    .header(header::ORIGIN, "http://localhost:4848")
                    .header(header::HOST, "localhost:4848")
                    .body(Body::from("field0=new"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::INSUFFICIENT_STORAGE);
        let stored: Vec<String> =
            sqlx::query_scalar("SELECT answers FROM form_submissions ORDER BY created_at, id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(stored, [r#"["1"]"#, r#"["2"]"#]);
    }

    #[tokio::test]
    async fn submission_cap_alerts_once_for_repeated_rejections() {
        use axum::{body::Body, http::Request};
        use tower::ServiceExt;

        let pool = crate::http::test_pool().await;
        sqlx::query("INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'Site', '', 0)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO forms (id, site_id, title, fields, settings, created_at)
             VALUES ('f', 's', 'T', ?, ?, 0)",
        )
        .bind(r#"[{"label":"Name","kind":"text","required":false}]"#)
        .bind(r#"{"maxSubmissions":1}"#)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO form_submissions (form_id, answers, created_at) VALUES ('f', '[\"a\"]', 1)")
            .execute(&pool)
            .await
            .unwrap();
        let app = crate::http::app(&crate::config::test_config(), pool.clone());
        let post = || {
            Request::post("/forms/f")
                .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
                .header(header::ORIGIN, "http://localhost:4848")
                .header(header::HOST, "localhost:4848")
                .body(Body::from("field0=new"))
                .unwrap()
        };
        for _ in 0..2 {
            let res = app.clone().oneshot(post()).await.unwrap();
            assert_eq!(res.status(), StatusCode::INSUFFICIENT_STORAGE);
        }
        let alerts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM audit_log WHERE event = 'form_cap_reached' AND subject = 'f'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(alerts, 1);
    }

    #[test]
    fn escapes_hosted_text_and_attributes() {
        assert_eq!(escape("\"<script> & '"), "&quot;&lt;script&gt; &amp; &#39;");
    }

    #[tokio::test]
    async fn owner_can_export_csv_with_formula_escaping() {
        use axum::{body::Body, http::Request};
        use tower::ServiceExt;

        let pool = crate::http::test_pool().await;
        sqlx::query("INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'Site', '', 0)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO forms (id, site_id, title, fields, created_at) VALUES ('f', 's', 'T', ?, 0)",
        )
        .bind(r#"[{"label":"Name","kind":"text","required":false}]"#)
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO form_submissions (form_id, answers, created_at) VALUES ('f', ?, 1)",
        )
        .bind(r#"["=1+1"]"#)
        .execute(&pool)
        .await
        .unwrap();
        let owner = crate::auth::test_session(&pool, "olive", "owner").await;
        let viewer = crate::auth::test_session(&pool, "vi", "viewer").await;
        let app = crate::http::app(&crate::config::test_config(), pool);
        let denied = app
            .clone()
            .oneshot(
                Request::get("/api/editor/forms/f/submissions.csv")
                    .header(header::COOKIE, viewer)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(denied.status(), StatusCode::FORBIDDEN);
        let csv = app
            .oneshot(
                Request::get("/api/editor/forms/f/submissions.csv")
                    .header(header::COOKIE, owner)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(csv.status(), StatusCode::OK);
        assert_eq!(
            csv.headers()[header::CONTENT_TYPE],
            "text/csv; charset=utf-8"
        );
        let body = axum::body::to_bytes(csv.into_body(), 1024).await.unwrap();
        let text = String::from_utf8_lossy(&body);
        assert!(text.starts_with("Submitted,Name\n"));
        assert!(text.contains("'=1+1"));
    }
}
