//! What visitors sent, across all forms of a site, and who has read it.

use super::{decode, SUBMISSION_BATCH};
use crate::auth::AuthUser;
use crate::http::wire::{Res, Wire, WireBody};
use crate::http::{ApiError, AppState};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use gesso_core::content::validate_id;
use gesso_core::roles::Permission;
use gesso_db::DbError;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::{AssertSqlSafe, SqliteConnection};

/// Nobody counts more new messages than this.
const MOST: i64 = 100;
/// Most messages one request may mark.
const MAX_IDS: usize = 500;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Asked {
    before: Option<i64>,
    /// Only what came in through this form.
    form: Option<String>,
}

/// The newest messages of every form or of one, a batch at a time.
pub(super) async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
    Query(asked): Query<Asked>,
) -> Res<Json<Value>> {
    user.require(Permission::Messages)?;
    validate_id(&site).map_err(|_| ApiError::not_found())?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    // Read backwards from the newest: over all of them, or over those of the form.
    let by_form = match asked.form {
        Some(_) => "forms f CROSS JOIN form_submissions s ON s.form_id = f.id AND f.id = ?5",
        None => "form_submissions s CROSS JOIN forms f ON f.id = s.form_id",
    };
    let rows: Vec<(i64, String, i64, String, bool)> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT s.id, s.form_id, s.created_at, s.answers,
                s.id <= coalesce((SELECT submission_id FROM messages_seen
                                  WHERE user_id = ?1 AND site_id = ?2), 0)
                OR EXISTS (SELECT 1 FROM messages_read r
                           WHERE r.submission_id = s.id AND r.user_id = ?1)
         FROM {by_form}
         WHERE f.site_id = ?2 AND s.id < ?3 ORDER BY s.id DESC LIMIT ?4",
    )))
    .bind(&user.0.user_id)
    .bind(&site)
    .bind(asked.before.unwrap_or(i64::MAX))
    .bind(SUBMISSION_BATCH as i64 + 1)
    .bind(asked.form)
    .fetch_all(&mut *conn)
    .await
    .map_err(DbError::from)?;
    let mail = crate::notify::form_mail(&mut conn, &site, &user.0.user_id).await?;
    let unread = unread(&mut conn, &site, &user).await?;
    let next = (rows.len() > SUBMISSION_BATCH).then(|| rows[SUBMISSION_BATCH - 1].0);
    let messages = rows
        .into_iter()
        .take(SUBMISSION_BATCH)
        .map(|(id, form, at, answers, read)| {
            let answers = decode::<Vec<String>>(&answers)?;
            Ok(json!({ "id": id, "form": form, "createdAt": at, "answers": answers, "read": read }))
        })
        .collect::<Result<Vec<_>, DbError>>()?;
    Ok(Json(
        json!({ "messages": messages, "nextBefore": next, "unread": unread, "mail": mail }),
    ))
}

/// How many messages this person has not read, up to [`MOST`].
pub(crate) async fn unread(
    conn: &mut SqliteConnection,
    site: &str,
    user: &AuthUser,
) -> Result<i64, DbError> {
    if !user.can(Permission::Messages) {
        return Ok(0);
    }
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM (
             SELECT 1 FROM forms f JOIN form_submissions s ON s.form_id = f.id
             WHERE f.site_id = ?2
               AND s.id > coalesce((SELECT submission_id FROM messages_seen
                                    WHERE user_id = ?1 AND site_id = ?2), 0)
               AND NOT EXISTS (SELECT 1 FROM messages_read r
                               WHERE r.submission_id = s.id AND r.user_id = ?1)
             LIMIT ?3)",
    )
    .bind(&user.0.user_id)
    .bind(site)
    .bind(MOST)
    .fetch_one(conn)
    .await?)
}

/// `{"ids": [1, 2]}`, or `{"upTo": 2}` for that one and every older one.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Read {
    #[serde(default)]
    ids: Vec<i64>,
    #[serde(default, rename = "upTo")]
    up_to: Option<i64>,
}

impl WireBody for Read {
    const MAX_BYTES: usize = 16 * 1024;

    fn validate(&self) -> Res<()> {
        if self.up_to.is_some() != self.ids.is_empty() || self.ids.len() > MAX_IDS {
            return Err(ApiError::bad_request("Say which messages were read.").into());
        }
        Ok(())
    }
}

pub(super) async fn read(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
    Wire(body): Wire<Read>,
) -> Res<StatusCode> {
    user.require(Permission::Messages)?;
    validate_id(&site).map_err(|_| ApiError::not_found())?;
    let person = &user.0.user_id;
    let mut tx = user.begin(&state.pool).await?;
    sqlx::query(
        "INSERT OR IGNORE INTO messages_read (submission_id, user_id)
         SELECT s.id, ?1 FROM form_submissions s JOIN forms f ON f.id = s.form_id
         WHERE f.site_id = ?2 AND s.id IN (SELECT value FROM json_each(?3))",
    )
    .bind(person)
    .bind(&site)
    .bind(json!(body.ids).to_string())
    .execute(&mut *tx)
    .await
    .map_err(DbError::from)?;
    // Up to the oldest one that is still new, one number says it all. Each form is
    // asked for its own: together, that goes through all messages there are.
    sqlx::query(
        "INSERT INTO messages_seen (user_id, site_id, submission_id)
         SELECT ?1, ?2, id FROM (
             SELECT coalesce(
                 (SELECT min((SELECT s.id FROM form_submissions s
                              WHERE s.form_id = f.id AND s.id > seen.id
                                AND NOT EXISTS (SELECT 1 FROM messages_read r
                                                WHERE r.submission_id = s.id AND r.user_id = ?1)
                              ORDER BY s.id LIMIT 1)) - 1
                  FROM forms f WHERE f.site_id = ?2),
                 (SELECT max((SELECT max(s.id) FROM form_submissions s WHERE s.form_id = f.id))
                  FROM forms f WHERE f.site_id = ?2)) AS id
             FROM (SELECT max(coalesce((SELECT submission_id FROM messages_seen
                                        WHERE user_id = ?1 AND site_id = ?2), 0), ?3) AS id) seen)
         WHERE id IS NOT NULL
         ON CONFLICT (user_id, site_id) DO UPDATE SET submission_id = excluded.submission_id
         WHERE excluded.submission_id > submission_id",
    )
    .bind(person)
    .bind(&site)
    .bind(body.up_to.unwrap_or(0))
    .execute(&mut *tx)
    .await
    .map_err(DbError::from)?;
    sqlx::query(
        "DELETE FROM messages_read WHERE user_id = ?1 AND submission_id <= (
             SELECT submission_id FROM messages_seen WHERE user_id = ?1 AND site_id = ?2)
           AND EXISTS (SELECT 1 FROM form_submissions s JOIN forms f ON f.id = s.form_id
                       WHERE s.id = submission_id AND f.site_id = ?2)",
    )
    .bind(person)
    .bind(&site)
    .execute(&mut *tx)
    .await
    .map_err(DbError::from)?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}
