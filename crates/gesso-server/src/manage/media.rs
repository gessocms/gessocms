//! The files of the media library.

use super::{parameter, Answer, Ctx};
use crate::http::wire::Res;
use crate::http::ApiError;
use axum::http::{header, Method, StatusCode};
use gesso_core::content::validate_media_id;
use serde_json::{json, Value};

/// A file as the library shows it, with a whole address for whoever is not on
/// this host.
fn out(ctx: &Ctx, mut file: Value) -> Value {
    let whole = |src: &Value| match src.as_str() {
        Some(path) if path.starts_with('/') => json!(format!("{}{path}", ctx.state.origin)),
        _ => src.clone(),
    };
    file["url"] = whole(&file["src"]);
    file
}

fn path(ctx: &Ctx) -> Res<String> {
    let id = ctx.param("file");
    validate_media_id(id).map_err(|_| ApiError::not_found())?;
    Ok(format!("/media/{id}"))
}

pub(super) async fn list(ctx: Ctx) -> Res<Answer> {
    let limit = ctx.limit()?;
    let path = {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        query.append_pair("limit", &limit.to_string());
        for (name, asked) in [("before", "cursor"), ("q", "q"), ("kind", "kind")] {
            if let Some(value) = ctx.asks(asked) {
                query.append_pair(name, value);
            }
        }
        format!("/media?{}", query.finish())
    };
    let mut body = ctx.call(Method::GET, &path, None).await.map_err(|_| {
        let name = if ctx.asks("cursor").is_some() {
            "cursor"
        } else {
            "kind"
        };
        parameter(name, "This list does not know that value.")
    })?;
    let next = body["next"].as_str().map(str::to_owned);
    let all = match body["items"].take() {
        Value::Array(all) => all,
        _ => Vec::new(),
    };
    let all = all.into_iter().map(|file| out(&ctx, file)).collect();
    Ok(Answer::part(all, limit, next, None))
}

pub(super) async fn read(ctx: Ctx) -> Res<Answer> {
    let file = ctx.call(Method::GET, &path(&ctx)?, None).await?;
    Ok(Answer::of(out(&ctx, file)))
}

pub(super) async fn upload(mut ctx: Ctx) -> Res<Answer> {
    let sent = ctx.file.get_mut().ok().and_then(Option::take);
    let sent = sent.ok_or_else(ApiError::internal)?;
    let (parts, body) = sent.into_parts();
    let mut request = ctx.request(Method::POST, "/media");
    // The upload looks at both before it reads anything.
    for name in [header::CONTENT_TYPE, header::CONTENT_LENGTH] {
        if let Some(value) = parts.headers.get(&name) {
            request = request.header(name, value);
        }
    }
    let request = request.body(body).map_err(|_| ApiError::internal())?;
    let (status, file) = ctx.send(request).await?;
    let answer = Answer::of(out(&ctx, file));
    // The same bytes were there before.
    Ok(match status {
        StatusCode::CREATED => answer.made(),
        _ => answer,
    })
}

pub(super) async fn change(ctx: Ctx) -> Res<Answer> {
    let path = path(&ctx)?;
    let body = Value::Object(ctx.body.clone());
    ctx.call(Method::PATCH, &path, Some(body)).await?;
    read(ctx).await
}

pub(super) async fn delete(ctx: Ctx) -> Res<Answer> {
    ctx.call(Method::DELETE, &path(&ctx)?, None).await?;
    Ok(Answer::nothing())
}
