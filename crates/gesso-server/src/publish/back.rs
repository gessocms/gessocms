//! `POST /pages/{id}/put-back`, the same for items: the version that was public
//! before the last publish goes online again. The draft stays as it is.

use super::{address_of, live_event, owe, require_publisher};
use crate::auth::AuthUser;
use crate::http::wire::{parse_fail, Fail, Res};
use crate::http::{AppState, ClientIp};
use crate::subject::{Facts, Subject};
use crate::webhooks::Event;
use axum::extract::State;
use axum::http::StatusCode;
use axum::{Extension, Json};
use gesso_db::schedules::Again;
use gesso_db::{audit, deploy, items, published, standing, versions, webhooks, DbError};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Body {
    /// The published version that should leave the site, as the answer to a
    /// publish names it. If another one is live by now, nothing happens.
    version: Option<String>,
}

pub(super) async fn put_back(
    State(state): State<AppState>,
    user: Option<Extension<AuthUser>>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    body: axum::body::Bytes,
) -> Res<Json<Value>> {
    let user = require_publisher(user)?;
    let body: Body = if body.is_empty() {
        Body::default()
    } else {
        serde_json::from_slice(&body).map_err(|_| parse_fail())?
    };
    let actor = user.0.user_id.as_str();
    let mut tx = user.begin(&state.pool).await?;
    let before = items::get_in(&mut tx, &target.id).await?;
    let done = published::put_back_in(&mut tx, &target, Some(actor)).await;
    let done = done.map_err(|err| match err {
        // Not the address of the draft, which a field could mark.
        DbError::Address(found) => Fail::Body(
            StatusCode::CONFLICT,
            Box::new(json!({
                "error": "address_taken",
                "message": format!(
                    "The old version cannot go back online. {}", found.message()
                ),
                "inTheWay": found,
            })),
        ),
        err => err.into(),
    })?;
    if body.version.is_some_and(|version| version != done.left) {
        return Err(Fail::Body(
            StatusCode::CONFLICT,
            Box::new(json!({
                "error": "published_since",
                "message": "Something newer was published in the meantime. Look at the page again.",
            })),
        ));
    }
    audit::record(
        &mut *tx,
        &target.event("put_back"),
        Some(actor),
        Some(&target.id),
        Some(&ip.to_string()),
        None,
    )
    .await?;
    let about = Facts::of(&mut tx, &target).await?;
    let (called_off, told) = webhooks::call_off_in(&mut tx, &done.left).await?;
    // Nobody heard of what left the site, so there is nothing to correct.
    if called_off == 0 || told > 0 {
        let event = live_event(&mut tx, &about, before.as_ref()).await?;
        crate::webhooks::queue_in(&mut tx, &event).await?;
    }
    // The plan that this publish had ended.
    let plan = match done.plan {
        Some(Again::Planned(publish_at)) => {
            let more = json!({ "publishAt": publish_at });
            let event = Event::Named {
                name: "schedule.created",
                data: about.data_with(more),
            };
            crate::webhooks::queue_in(&mut tx, &event).await?;
            Some(json!({ "publishAt": publish_at, "again": true }))
        }
        Some(Again::Over(publish_at)) => Some(json!({ "publishAt": publish_at, "again": false })),
        None => None,
    };
    let since = versions::live_since(&mut tx, &done.left).await?;
    let left = told > 0 || deploy::sent_since(&mut tx, since).await?;
    let standing = standing::of(&mut tx, &target).await?;
    let owed = owe(&state);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(&state);
    let (exported, error) = owed.pay_and_tell().await;
    let (path, url) = address_of(&state, &about).await?;
    let open = super::to_open(&state, path.clone(), url.clone()).await?;
    Ok(Json(json!({
        "id": target.id,
        "title": about.title,
        "version": done.now,
        "standing": standing,
        // The plan that had ended: there again, or over by now.
        "plan": plan,
        // Others have the version that left: webhooks, or a host.
        "noticesLeft": left,
        "staticExport": exported,
        "error": error,
        "path": path,
        "url": url,
        "open": open,
    })))
}
