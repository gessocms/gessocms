//! Telling a person that an app was connected or a key was made with their
//! account: by mail, and in the bell of the editor. Both exist because the
//! person may not have been the one who did it.

use super::clients::source;
use super::words;
use crate::http::AppState;
use crate::mail::{self, About, Mail};
use gesso_core::scopes::Scopes;
use gesso_db::connections::{Level, Made};
use gesso_db::DbError;

/// Queue the mail. The connection stands whether or not that works.
pub(super) async fn connected(state: &AppState, made: &Made) {
    if let Err(error) = queue(state, made).await {
        tracing::warn!(%error, "could not queue the mail about a new connection");
    }
}

/// The same for a key of the API.
pub(crate) async fn api_key_made(state: &AppState, made: &Made, scopes: &Scopes) {
    let scopes = scopes.text().replace(' ', ", ");
    let mail = words::api_key_mail(&made.name, &scopes, &state.origin);
    if let Err(error) = queue_with(state, made, mail).await {
        tracing::warn!(%error, "could not queue the mail about a new API key");
    }
}

async fn queue(state: &AppState, made: &Made) -> Result<(), DbError> {
    let level = Level::parse(&made.level).unwrap_or(Level::Look);
    let mail = match made.client_id.as_str() {
        "" => words::key_mail(&made.name, level, &state.origin),
        id => words::app_mail(&made.name, &source(id), &made.host, level, &state.origin),
    };
    queue_with(state, made, mail).await
}

async fn queue_with(
    state: &AppState,
    made: &Made,
    (subject, body): (String, String),
) -> Result<(), DbError> {
    let site: Option<String> = sqlx::query_scalar(
        "SELECT c.site_id FROM ai_connections c
         JOIN site_mail m ON m.site_id = c.site_id AND m.enabled = 1 WHERE c.id = ?",
    )
    .bind(&made.id)
    .fetch_optional(&state.pool)
    .await?;
    let Some(site) = site else {
        return Ok(());
    };
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let mail = Mail {
        site: &site,
        to: &made.user_id,
        about: About::Account,
        subject: &subject,
        body: &body,
    };
    mail::queue_in(&mut tx, mail).await?;
    tx.commit().await?;
    Ok(())
}
