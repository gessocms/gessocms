//! Site forms and their public submission pages.
use crate::auth::AuthUser;
use crate::http::wire::{Res, Wire, WireBody};
use crate::http::{ApiError, AppState};
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Form, Json, Router};
use gesso_core::{content::new_id, roles::Role};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

// Allow twelve full textarea answers even when UTF-8 is percent-encoded.
const BODY_LIMIT: usize = 160 * 1024;
const MAX_FIELDS: usize = 12;
const MAX_FORMS: i64 = 100;
const MAX_SUBMISSIONS: i64 = 10_000;
const SUBMISSION_BATCH: usize = 25;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site_id}/forms", get(list).post(create))
        .route(
            "/sites/{site_id}/forms/{form_id}",
            axum::routing::patch(update),
        )
        .route(
            "/sites/{site_id}/forms/{form_id}/submissions",
            get(submissions),
        )
}

pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/forms/{form_id}", get(hosted).post(submit))
        .layer(DefaultBodyLimit::max(BODY_LIMIT))
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Text,
    Email,
    Textarea,
}

impl Kind {
    fn limit(self) -> usize {
        match self {
            Self::Text => 500,
            Self::Email => 254,
            Self::Textarea => 1000,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Field {
    label: String,
    kind: Kind,
    required: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Draft {
    title: String,
    fields: Vec<Field>,
}

impl WireBody for Draft {
    const MAX_BYTES: usize = 32 * 1024;

    fn validate(&self) -> Res<()> {
        let title = self.title.trim();
        if title.is_empty() || title.chars().count() > 100 {
            return Err(ApiError::bad_request("Enter a form name of up to 100 characters.").into());
        }
        if !(1..=MAX_FIELDS).contains(&self.fields.len()) {
            return Err(ApiError::bad_request("Add between 1 and 12 fields.").into());
        }
        for field in &self.fields {
            let label = field.label.trim();
            if label.is_empty() || label.chars().count() > 80 {
                return Err(ApiError::bad_request(
                    "Each field needs a label of up to 80 characters.",
                )
                .into());
            }
        }
        Ok(())
    }
}

fn decode<T: serde::de::DeserializeOwned>(stored: &str) -> Result<T, gesso_db::DbError> {
    serde_json::from_str(stored).map_err(gesso_db::DbError::Json)
}

async fn list(State(state): State<AppState>, Path(site): Path<String>) -> Res<Json<Value>> {
    gesso_db::sites::get(&state.pool, &site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let rows: Vec<(String, String, String, bool)> = sqlx::query_as(
        "SELECT id, title, fields, active FROM forms WHERE site_id = ?
         ORDER BY created_at DESC, id DESC LIMIT ?",
    )
    .bind(site)
    .bind(MAX_FORMS)
    .fetch_all(&state.pool)
    .await
    .map_err(gesso_db::DbError::from)?;
    let mut forms = Vec::with_capacity(rows.len());
    for (id, title, fields, active) in rows {
        forms.push(json!({ "id": id, "title": title, "active": active, "fields": decode::<Vec<Field>>(&fields)? }));
    }
    Ok(Json(json!({ "forms": forms })))
}

async fn create(
    State(state): State<AppState>,
    Path(site): Path<String>,
    Wire(mut body): Wire<Draft>,
) -> Res<(StatusCode, Json<Value>)> {
    body.title = body.title.trim().to_owned();
    for field in &mut body.fields {
        field.label = field.label.trim().to_owned();
    }
    gesso_db::sites::get(&state.pool, &site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let id = new_id();
    let changed = sqlx::query(
        "INSERT INTO forms (id, site_id, title, fields, created_at)
         SELECT ?, ?, ?, ?, ? WHERE (SELECT count(*) FROM forms WHERE site_id = ?) < ?",
    )
    .bind(&id)
    .bind(&site)
    .bind(&body.title)
    .bind(json!(body.fields).to_string())
    .bind(gesso_db::now_ms())
    .bind(site)
    .bind(MAX_FORMS)
    .execute(&state.pool)
    .await
    .map_err(gesso_db::DbError::from)?;
    if changed.rows_affected() == 0 {
        return Err(ApiError::bad_request("This site has reached its limit of 100 forms.").into());
    }
    Ok((
        StatusCode::CREATED,
        Json(json!({ "id": id, "title": body.title, "active": true, "fields": body.fields })),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Update {
    active: bool,
}

impl WireBody for Update {
    const MAX_BYTES: usize = 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn update(
    State(state): State<AppState>,
    Path((site, form)): Path<(String, String)>,
    Wire(body): Wire<Update>,
) -> Res<StatusCode> {
    let result = sqlx::query("UPDATE forms SET active = ? WHERE id = ? AND site_id = ?")
        .bind(body.active)
        .bind(form)
        .bind(site)
        .execute(&state.pool)
        .await
        .map_err(gesso_db::DbError::from)?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found().into());
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
    before: Option<i64>,
}

async fn submissions(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    Path((site, form)): Path<(String, String)>,
    Query(cursor): Query<Cursor>,
) -> Res<Json<Value>> {
    if user.role != Role::Owner {
        return Err(ApiError::forbidden("owner required").into());
    }
    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM forms WHERE id = ? AND site_id = ?)")
            .bind(&form)
            .bind(site)
            .fetch_one(&state.pool)
            .await
            .map_err(gesso_db::DbError::from)?;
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
    .map_err(gesso_db::DbError::from)?;
    let next = (rows.len() > SUBMISSION_BATCH).then(|| rows[SUBMISSION_BATCH - 1].0);
    let mut entries = Vec::new();
    for (id, at, answers) in rows.into_iter().take(SUBMISSION_BATCH) {
        entries.push(
            json!({ "id": id, "createdAt": at, "answers": decode::<Vec<String>>(&answers)? }),
        );
    }
    Ok(Json(json!({ "submissions": entries, "nextBefore": next })))
}

async fn active_form(state: &AppState, id: &str) -> Res<(String, Vec<Field>)> {
    let (title, fields): (String, String) =
        sqlx::query_as("SELECT title, fields FROM forms WHERE id = ? AND active = 1")
            .bind(id)
            .fetch_optional(&state.pool)
            .await
            .map_err(gesso_db::DbError::from)?
            .ok_or_else(ApiError::not_found)?;
    Ok((title, decode(&fields)?))
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn public_page(status: StatusCode, title: &str, body: String) -> Response {
    let title = escape(title);
    let html = format!(
        r#"<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>{title}</title>
        <style>body{{font:1rem/1.5 system-ui;margin:0;color:#202124;background:#f6f6f4}}main{{max-width:36rem;margin:5vh auto;padding:clamp(1rem,4vw,2rem);box-sizing:border-box;background:white;border:1px solid #ddd;border-radius:1rem}}label,input,textarea{{display:block;width:100%;box-sizing:border-box}}label{{margin:1rem 0}}input,textarea,button{{font:inherit;padding:.65rem;border:1px solid #777;border-radius:.4rem}}button{{background:#202124;color:white;cursor:pointer}}h1,label{{overflow-wrap:anywhere}}</style>
        <main><h1>{title}</h1>{body}</main></html>"#
    );
    (
        status,
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        Html(html),
    ).into_response()
}

fn render_form(
    title: &str,
    fields: &[Field],
    values: &BTreeMap<String, String>,
    error: Option<&str>,
) -> Response {
    use std::fmt::Write as _;
    let mut body = String::new();
    if let Some(error) = error {
        let _ = write!(body, "<p role=\"alert\">{}</p>", escape(error));
    }
    body.push_str("<form method=\"post\">");
    for (index, field) in fields.iter().enumerate() {
        let name = format!("field{index}");
        let value = values.get(&name).map_or_else(String::new, |value| {
            escape(&value.chars().take(field.kind.limit()).collect::<String>())
        });
        let required = if field.required { " required" } else { "" };
        let label = escape(&field.label);
        let max = field.kind.limit();
        let _ = write!(body, "<label>{label}");
        match field.kind {
            Kind::Textarea => {
                let _ = write!(
                    body,
                    r#"<textarea name="{name}" rows="5" maxlength="{max}"{required}>{value}</textarea>"#
                );
            }
            Kind::Text | Kind::Email => {
                let kind = if matches!(field.kind, Kind::Email) {
                    "email"
                } else {
                    "text"
                };
                let _ = write!(
                    body,
                    r#"<input name="{name}" type="{kind}" value="{value}" maxlength="{max}"{required}>"#
                );
            }
        }
        body.push_str("</label>");
    }
    body.push_str("<button type=\"submit\">Submit</button></form>");
    public_page(
        if error.is_some() {
            StatusCode::UNPROCESSABLE_ENTITY
        } else {
            StatusCode::OK
        },
        title,
        body,
    )
}

async fn hosted(State(state): State<AppState>, Path(id): Path<String>) -> Res<Response> {
    let (title, fields) = active_form(&state, &id).await?;
    Ok(render_form(&title, &fields, &BTreeMap::new(), None))
}

fn valid_email(value: &str) -> bool {
    value.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty()
            && !domain.is_empty()
            && !domain.contains('@')
            && !value.chars().any(|c| c.is_whitespace() || c.is_control())
    })
}

fn validate_answers(
    fields: &[Field],
    values: &BTreeMap<String, String>,
) -> Result<Vec<String>, String> {
    let mut answers = Vec::with_capacity(fields.len());
    let mut matched = 0;
    for (index, field) in fields.iter().enumerate() {
        let value = values.get(&format!("field{index}"));
        matched += usize::from(value.is_some());
        let value = value.map_or("", |value| value.trim());
        if value.chars().count() > field.kind.limit() {
            return Err(format!("{} is too long.", field.label));
        }
        if field.required && value.is_empty() {
            return Err(format!("{} is required.", field.label));
        }
        if matches!(field.kind, Kind::Email) && !value.is_empty() && !valid_email(value) {
            return Err(format!("Enter a valid email address for {}.", field.label));
        }
        answers.push(value.to_owned());
    }
    if matched != values.len() {
        return Err("The submission included an unknown field.".into());
    }
    Ok(answers)
}

async fn submit(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Form(values): Form<BTreeMap<String, String>>,
) -> Res<Response> {
    if !headers.contains_key(header::ORIGIN) {
        return Err(ApiError::forbidden("origin required").into());
    }
    let (title, fields) = active_form(&state, &id).await?;
    let answers = match validate_answers(&fields, &values) {
        Ok(answers) => answers,
        Err(error) => return Ok(render_form(&title, &fields, &values, Some(&error))),
    };
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let active: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM forms WHERE id = ? AND active = 1)")
            .bind(&id)
            .fetch_one(&mut *tx)
            .await
            .map_err(gesso_db::DbError::from)?;
    if !active {
        return Err(ApiError::not_found().into());
    }
    evict_oldest(&mut tx, &id, MAX_SUBMISSIONS).await?;
    let result = sqlx::query(
        "INSERT INTO form_submissions (form_id, answers, created_at)
         SELECT id, ?, ? FROM forms WHERE id = ? AND active = 1",
    )
    .bind(json!(answers).to_string())
    .bind(gesso_db::now_ms())
    .bind(&id)
    .execute(&mut *tx)
    .await
    .map_err(gesso_db::DbError::from)?;
    if result.rows_affected() == 0 {
        return Err(ApiError::not_found().into());
    }
    tx.commit().await.map_err(gesso_db::DbError::from)?;
    crate::webhooks::emit(
        &state,
        crate::webhooks::Event::FormSubmitted {
            form_id: id,
            data: json!(answers),
        },
    );
    Ok(public_page(
        StatusCode::OK,
        "Thank you",
        "<p>Your response was submitted.</p>".into(),
    ))
}

/// Drop the oldest rows so a new insert stays at `cap`. Callers hold a
/// `BEGIN IMMEDIATE` transaction so concurrent posts cannot overrun it.
async fn evict_oldest(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    form_id: &str,
    cap: i64,
) -> Result<(), gesso_db::DbError> {
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM form_submissions WHERE form_id = ?")
        .bind(form_id)
        .fetch_one(&mut **tx)
        .await?;
    let extra = count.saturating_sub(cap.saturating_sub(1));
    if extra == 0 {
        return Ok(());
    }
    sqlx::query(
        "DELETE FROM form_submissions WHERE id IN (
            SELECT id FROM form_submissions WHERE form_id = ?
            ORDER BY created_at ASC, id ASC LIMIT ?
         )",
    )
    .bind(form_id)
    .bind(extra)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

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
        assert!(String::from_utf8_lossy(&html).contains("&lt;Test&gt;"));

        let post = |body| {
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

    #[test]
    fn escapes_hosted_text_and_attributes() {
        assert_eq!(escape("\"<script> & '"), "&quot;&lt;script&gt; &amp; &#39;");
    }

    #[tokio::test]
    async fn evict_oldest_keeps_the_newest_rows() {
        let pool = crate::http::test_pool().await;
        sqlx::query("INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'Site', '', 0)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO forms (id, site_id, title, fields, created_at) VALUES ('f', 's', 'T', '[]', 0)",
        )
        .execute(&pool)
        .await
        .unwrap();
        for created_at in 1..=3 {
            sqlx::query(
                "INSERT INTO form_submissions (form_id, answers, created_at) VALUES ('f', ?, ?)",
            )
            .bind(format!("[\"{created_at}\"]"))
            .bind(created_at)
            .execute(&pool)
            .await
            .unwrap();
        }
        let mut tx = gesso_db::begin_immediate(&pool).await.unwrap();
        evict_oldest(&mut tx, "f", 3).await.unwrap();
        sqlx::query(
            "INSERT INTO form_submissions (form_id, answers, created_at) VALUES ('f', '[\"4\"]', 4)",
        )
        .execute(&mut *tx)
        .await
        .unwrap();
        tx.commit().await.unwrap();
        let stored: Vec<String> =
            sqlx::query_scalar("SELECT answers FROM form_submissions ORDER BY created_at, id")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert_eq!(stored, [r#"["2"]"#, r#"["3"]"#, r#"["4"]"#]);
    }

    #[test]
    fn validates_required_email_and_rejects_unknown_fields() {
        let fields = [Field {
            label: "Email".into(),
            kind: Kind::Email,
            required: true,
        }];
        let mut values = BTreeMap::new();
        assert!(validate_answers(&fields, &values).is_err());
        values.insert("field0".into(), "not an address".into());
        assert!(validate_answers(&fields, &values).is_err());
        values.insert("field0".into(), " person@example.org ".into());
        assert_eq!(
            validate_answers(&fields, &values).unwrap(),
            ["person@example.org"]
        );
        values.insert("extra".into(), "unexpected".into());
        assert!(validate_answers(&fields, &values).is_err());
    }
}
