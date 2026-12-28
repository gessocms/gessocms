//! What `gesso promote` asks both installations.

use super::{Answer, Ctx};
use crate::http::wire::Res;
use crate::http::ApiError;
use axum::http::Method;
use gesso_core::content::validate_id;
use serde_json::{json, Value};

pub(super) async fn manifest(ctx: Ctx) -> Res<Answer> {
    let path = format!("/sites/{}/promotion", ctx.site());
    Ok(Answer::of(ctx.call(Method::GET, &path, None).await?))
}

pub(super) async fn read(ctx: Ctx) -> Res<Answer> {
    let (kind, id) = (ctx.param("kind"), ctx.param("thing"));
    validate_id(id).map_err(|_| ApiError::not_found())?;
    if !["page", "part", "layout", "form"].contains(&kind) {
        return Err(ApiError::not_found().into());
    }
    let live = match ctx.asks("live") {
        None | Some("false") => false,
        Some("true") => true,
        Some(_) => return Err(super::parameter("live", "Use true or false.")),
    };
    let path = format!("/sites/{}/promotion/{kind}/{id}?live={live}", ctx.site());
    Ok(Answer::of(ctx.call(Method::GET, &path, None).await?))
}

/// Of a release, what whoever publishes it has to know.
fn release_of(said: &Value) -> Value {
    json!({ "id": said["id"], "name": said["name"], "state": said["state"], "review": said["review"] })
}

pub(super) async fn send(ctx: Ctx) -> Res<Answer> {
    let path = format!("/sites/{}/promotions", ctx.site());
    let body = Value::Object(ctx.body.clone());
    let said = ctx.call(Method::POST, &path, Some(body)).await?;
    let held = said["release"]["entries"].as_array();
    let seen = held.into_iter().flatten();
    let seen: Vec<Value> = seen
        .map(|one| json!({ "id": one["id"], "seen": one["seen"] }))
        .collect();
    let waits = said["release"]["entries"].as_array().into_iter().flatten();
    let waits = waits.filter(|one| one["needsApproval"] == true).count();
    let made = said["entries"].as_array().into_iter().flatten();
    let made = made.map(|one| {
        json!({ "id": one["id"], "kind": one["kind"], "title": one["title"], "made": one["made"] })
    });
    let check = said["check"] == true;
    let answer = Answer::of(json!({
        // Nothing was stored, so there is nothing to publish or to take back.
        "id": if check { Value::Null } else { said["id"].clone() },
        "release": if check { Value::Null } else { release_of(&said["release"]) },
        "changed": made.collect::<Vec<_>>(),
        "seen": if check { Vec::new() } else { seen },
        // Entries that somebody has to approve before they can go online.
        "waitForApproval": waits,
    }));
    Ok(if check { answer } else { answer.made() })
}

fn path(ctx: &Ctx, step: &str) -> Res<String> {
    let id = ctx.param("promotion");
    validate_id(id).map_err(|_| ApiError::not_found())?;
    Ok(format!("/promotions/{id}/{step}"))
}

pub(super) async fn publish(ctx: Ctx) -> Res<Answer> {
    let body = json!({ "seen": ctx.body.get("seen") });
    let path = path(&ctx, "publish")?;
    let said = ctx.call(Method::POST, &path, Some(body)).await?;
    Ok(Answer::of(json!({
        "release": release_of(&said),
        // How the static site is: `ok`, `building`, `failed` or `no_site`.
        "site": said["staticExport"],
        "siteError": said["error"],
    })))
}

pub(super) async fn undo(ctx: Ctx) -> Res<Answer> {
    let said = ctx.call(Method::POST, &path(&ctx, "undo")?, None).await?;
    Ok(Answer::of(json!({
        // Forms stay, since somebody may have answered them.
        "stay": said["stay"],
    })))
}
