//! A picture that a change takes from another site, for whoever asks to see it.
//!
//! Its address can carry words that were read on this site, so nothing asks
//! for it on its own: not when it is suggested and not when somebody looks at
//! the review. A person reads the address in full and presses a button. The
//! server asks then, through the guard of every other download, and hands the
//! bytes on, so that the browser of the person never calls there.

use super::review::{found, pictures_in, At};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp, Turn};
use crate::import::migrate::fetch_now;
use crate::media::sniff::{family, Family, Kind};
use axum::extract::{Path, State};
use axum::http::{header, HeaderName, HeaderValue};
use axum::Extension;
use gesso_core::content::new_id;
use gesso_core::roles::Permission;
use gesso_db::{audit, DbError};
use serde::Deserialize;
use std::path::PathBuf;

/// Larger ones are better looked at after they were kept.
const MAX: u64 = 10 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Wanted {
    url: String,
}

impl WireBody for Wanted {
    const MAX_BYTES: usize = 64 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// Gone when the answer is sent, whatever happened.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) async fn load(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    _turn: Turn,
    Path(at): Path<At>,
    Wire(Wanted { url }): Wire<Wanted>,
) -> Res<([(HeaderName, HeaderValue); 2], Vec<u8>)> {
    user.require(Permission::Edit)?;
    let mut tx = user.begin(&state.pool).await?;
    let set = found(&mut tx, &at).await?;
    // Only what is in the change: this is no way to have the server call
    // addresses of one's own.
    if !pictures_in(&mut tx, &set).await?.contains(&url) {
        return Err(ApiError::not_found().into());
    }
    let host = url::Url::parse(&url).ok();
    let host = host.as_ref().and_then(url::Url::host_str);
    let who = Some(user.0.user_id.as_str());
    let ip = ip.to_string();
    audit::record(
        &mut *tx,
        "change.picture",
        who,
        Some(&set.id),
        Some(&ip),
        host,
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;

    let loopback = state.config.import_test_allow_loopback;
    let folder = Folder(state.media.spool_dir.join(format!("look-{}", new_id())));
    // Two slashes and no scheme mean the scheme of the page.
    let from = match url.starts_with("//") {
        true => format!("https:{url}"),
        false => url,
    };
    let got = fetch_now(&from, &folder.0, MAX, loopback).await;
    let path = got.map_err(|why| Fail::field("url", why.to_string()))?;
    let bytes = tokio::fs::read(path).await.map_err(|error| {
        tracing::error!(%error, "a picture was not there after it was loaded");
        ApiError::internal()
    })?;
    // A drawing can hold more than a drawing, so it waits until it is kept.
    let kind = match family(&bytes) {
        Some(Family::Image(kind)) if kind != Kind::Svg => kind,
        _ => {
            return Err(Fail::field(
                "url",
                "This address does not lead to a picture.",
            ))
        }
    };
    let headers = [
        (header::CONTENT_TYPE, HeaderValue::from_static(kind.mime())),
        (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
    ];
    Ok((headers, bytes))
}
