//! Collections and their fields.

use super::content::{collection, knows};
use super::{camel, snake, Answer, Ctx};
use crate::http::wire::Res;
use crate::http::ApiError;
use axum::http::Method;
use gesso_db::{collections, DbError};
use serde_json::{json, Value};

/// A collection as the editor answers with it, without what belongs to its
/// screens.
fn out(body: Value) -> Value {
    let mut body = camel(body);
    if let Some(body) = body.as_object_mut() {
        body.remove("siteId");
        body.remove("templatePageId");
    }
    body
}

async fn id(ctx: &Ctx) -> Res<String> {
    let mut conn = ctx.state.pool.acquire().await.map_err(DbError::from)?;
    Ok(collection(ctx, &mut conn).await?.id)
}

async fn now(ctx: &Ctx, id: &str) -> Res<Answer> {
    let path = format!("/collections/{id}");
    Ok(Answer::of(out(ctx.call(Method::GET, &path, None).await?)))
}

pub(super) async fn list(ctx: Ctx) -> Res<Answer> {
    let path = format!("/sites/{}/collections", ctx.site());
    let mut body = ctx.call(Method::GET, &path, None).await?;
    let all = match body["collections"].take() {
        Value::Array(all) => all,
        _ => Vec::new(),
    };
    let mine = |c: &Value| c["id"].as_str().is_some_and(|id| knows(&ctx, id));
    Ok(Answer::of(all.into_iter().filter(mine).map(out).collect()))
}

pub(super) async fn read(ctx: Ctx) -> Res<Answer> {
    let id = id(&ctx).await?;
    now(&ctx, &id).await
}

pub(super) async fn create(ctx: Ctx) -> Res<Answer> {
    let path = format!("/sites/{}/collections", ctx.site());
    let body = snake(Value::Object(ctx.body.clone()));
    let made = ctx.call(Method::POST, &path, Some(body)).await?;
    Ok(Answer::of(out(made)).made())
}

pub(super) async fn change(ctx: Ctx) -> Res<Answer> {
    let id = id(&ctx).await?;
    let body = snake(Value::Object(ctx.body.clone()));
    let path = format!("/collections/{id}");
    let done = ctx.call(Method::PATCH, &path, Some(body)).await?;
    Ok(Answer::of(out(done)))
}

pub(super) async fn delete(ctx: Ctx) -> Res<Answer> {
    let id = id(&ctx).await?;
    ctx.call(Method::DELETE, &format!("/collections/{id}"), None)
        .await?;
    Ok(Answer::nothing())
}

pub(super) async fn add_field(ctx: Ctx) -> Res<Answer> {
    let id = id(&ctx).await?;
    let path = format!("/collections/{id}/fields");
    let body = snake(Value::Object(ctx.body.clone()));
    let made = ctx.call(Method::POST, &path, Some(body)).await?;
    Ok(Answer::of(camel(made)).made())
}

/// The field in the address, by its id or key.
async fn field(ctx: &Ctx) -> Res<String> {
    let id = id(ctx).await?;
    let mut conn = ctx.state.pool.acquire().await.map_err(DbError::from)?;
    let name = ctx.param("field");
    let fields = collections::list_fields_on(&mut conn, &id).await?;
    let by_id = fields.iter().find(|field| field.id == name);
    let found = by_id.or_else(|| fields.iter().find(|field| field.key == name));
    let found = found.ok_or_else(ApiError::not_found)?;
    Ok(format!("/fields/{}", found.id))
}

pub(super) async fn change_field(ctx: Ctx) -> Res<Answer> {
    let path = field(&ctx).await?;
    let body = snake(Value::Object(ctx.body.clone()));
    let done = ctx.call(Method::PATCH, &path, Some(body)).await?;
    Ok(Answer::of(camel(done)))
}

pub(super) async fn delete_field(ctx: Ctx) -> Res<Answer> {
    let path = field(&ctx).await?;
    ctx.call(Method::DELETE, &path, None).await?;
    Ok(Answer::nothing())
}

/// The names of collections a key is for, for whoever asks what it may do.
pub(super) async fn names(ctx: &Ctx) -> Res<Value> {
    let Some(only) = &ctx.key.collections else {
        return Ok(Value::Null);
    };
    let all = collections::list(&ctx.state.pool, ctx.site()).await?;
    let mine = all.iter().filter(|c| only.contains(&c.id));
    Ok(mine.map(|c| json!(c.slug)).collect())
}
