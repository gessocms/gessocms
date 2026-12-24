//! What happens once a sign-in succeeded: the cookies, and a notice when the
//! browser is new to the account.
//!
//! A browser is told apart by a random key in a cookie of its own, not by its
//! `User-Agent`, which anyone can copy. The key opens nothing.

use super::session::{self, hash_token, new_token};
use crate::http::AppState;
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::response::Response;
use gesso_db::browsers::{self, Arrival};
use gesso_db::lifetimes::Lifetimes;
use gesso_db::DbError;
use std::net::IpAddr;

pub(super) const BROWSER: &str = "__Host-gesso_browser";

/// How a session was started. Stored with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Method {
    Password,
    Passkey,
    Sso,
}

impl Method {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::Passkey => "passkey",
            Self::Sso => "sso",
        }
    }
}

/// The cookies of a new session.
pub(super) struct Cookies(Vec<String>);

impl Cookies {
    pub(super) fn set(&self, mut res: Response) -> Response {
        for cookie in &self.0 {
            if let Ok(value) = HeaderValue::from_str(cookie) {
                res.headers_mut().append(header::SET_COOKIE, value);
            }
        }
        res
    }
}

/// Note where a session was started, and return its cookies. The session
/// exists already: a failure here must not undo a sign-in.
pub(super) async fn arrive(
    state: &AppState,
    user: &str,
    token: &str,
    method: Method,
    limits: Lifetimes,
    from: (IpAddr, &HeaderMap),
) -> Cookies {
    let (ip, headers) = from;
    let mut cookies = vec![session::set_cookie(token, limits.longest)];
    let known = session::cookie(headers, BROWSER).map(str::to_owned);
    let Some(key) = known.or_else(|| new_token().ok()) else {
        return Cookies(cookies);
    };
    let label = super::handlers::device_label(headers);
    let now = gesso_db::now_ms();
    let arrival = Arrival {
        user,
        session: &hash_token(token),
        browser: &hash_token(&key),
        label: &label,
        method: method.as_str(),
        now,
    };
    match browsers::arrive(&state.pool, &arrival).await {
        Ok(false) => {}
        Ok(true) => {
            if let Err(error) = tell(state, user, &label, ip).await {
                tracing::error!(%error, "could not send the notice of a new device");
            }
        }
        Err(error) => tracing::error!(%error, "could not note where a session was started"),
    }
    // Also when it is known: the browser starts counting its age anew.
    cookies.push(format!(
        "{BROWSER}={key}; Path=/; Max-Age={}; Secure; HttpOnly; SameSite=Lax",
        browsers::REMEMBERED_MS / 1000
    ));
    Cookies(cookies)
}

/// Record a sign-in from a new browser, and mail the person when this server
/// can send mail. There is no switch to turn this one off.
async fn tell(state: &AppState, user: &str, label: &str, ip: IpAddr) -> Result<(), DbError> {
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let ip = ip.to_string();
    gesso_db::audit::record(
        &mut *tx,
        "login_new_browser",
        Some(user),
        None,
        Some(&ip),
        Some(label),
    )
    .await?;
    let to: Option<(String, String)> = sqlx::query_as(
        "SELECT u.email, m.site_id FROM users u
         JOIN (SELECT site_id FROM site_mail WHERE enabled = 1 ORDER BY site_id LIMIT 1) m
         WHERE u.id = ? AND u.email IS NOT NULL",
    )
    .bind(user)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((address, site)) = to {
        let body = format!(
            "Your account was used in a browser that is new to it: {label}, from {ip}.\n\n\
             If that was you, there is nothing to do.\n\n\
             If not, open the editor, sign out everywhere and choose a new password. \
             Both are under Account:\n{}/editor/\n",
            state.origin
        );
        crate::mail::queue_in(
            &mut tx,
            &site,
            &address,
            "New sign-in to your account",
            &body,
            crate::mail::Cause::Team,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(())
}
