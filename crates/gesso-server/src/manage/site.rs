//! What belongs to the site as a whole: forms and their messages, the menu,
//! old addresses, and how publishing goes.

use super::{camel, changed, parameter, schema, Answer, Ctx};
use crate::http::wire::{Fail, Res};
use crate::http::ApiError;
use crate::policy::Bypass;
use axum::http::{Method, StatusCode};
use gesso_core::content::address::{url_path, Source};
use gesso_core::content::validate_id;
use gesso_core::scopes::Scope;
use gesso_db::redirects::{self, Redirect};
use gesso_db::{addresses, audit, sites, DbError};
use serde_json::{json, Value};

/// Whose key this is, and what it may do now.
pub(super) async fn whoami(ctx: Ctx) -> Res<Answer> {
    let site = sites::get(&ctx.state.pool, ctx.site()).await?;
    let site = site.ok_or_else(ApiError::not_found)?;
    let mut conn = ctx.state.pool.acquire().await.map_err(DbError::from)?;
    let url = crate::publish::address_of_site(&ctx.state, &mut conn, &site.id).await?;
    drop(conn);
    let may = |scope: &Scope| scope.needs().is_none_or(|needed| ctx.key.user.can(needed));
    let scopes: Vec<Scope> = ctx.key.scopes.iter().filter(may).collect();
    Ok(Answer::of(json!({
        "key": ctx.key.name,
        "person": ctx.key.user.name,
        "scopes": scopes,
        // The only ones it is for, or `null` for all.
        "collections": schema::names(&ctx).await?,
        "site": { "id": site.id, "name": site.name, "url": url },
        "version": env!("CARGO_PKG_VERSION"),
    })))
}

pub(super) async fn forms(ctx: Ctx) -> Res<Answer> {
    let path = format!("/sites/{}/forms", ctx.site());
    let mut said = ctx.call(Method::GET, &path, None).await?;
    let all = match said["forms"].take() {
        Value::Array(all) => all,
        _ => Vec::new(),
    };
    let line = |form: Value| {
        json!({
            "id": form["id"], "title": form["title"], "active": form["active"],
            "fields": camel(form["fields"].clone()),
        })
    };
    Ok(Answer::of(all.into_iter().map(line).collect()))
}

pub(super) async fn messages(ctx: Ctx) -> Res<Answer> {
    let form = ctx.param("form");
    validate_id(form).map_err(|_| ApiError::not_found())?;
    let mine: Option<i64> = sqlx::query_scalar("SELECT 1 FROM forms WHERE id = ? AND site_id = ?")
        .bind(form)
        .bind(ctx.site())
        .fetch_optional(&ctx.state.pool)
        .await
        .map_err(DbError::from)?;
    mine.ok_or_else(ApiError::not_found)?;
    let mut path = format!("/sites/{}/messages?form={form}", ctx.site());
    if let Some(cursor) = ctx.asks("cursor") {
        let before: i64 = (cursor.parse())
            .map_err(|_| parameter("cursor", "This is not from an answer of this list."))?;
        path.push_str(&format!("&before={before}"));
    }
    let mut said = ctx.call(Method::GET, &path, None).await?;
    let all = match said["messages"].take() {
        Value::Array(all) => all,
        _ => Vec::new(),
    };
    let line = |one: &Value| json!({ "id": one["id"], "createdAt": one["createdAt"], "answers": one["answers"] });
    let next = said["nextBefore"].as_i64().map(|n| n.to_string());
    Ok(Answer::whole(json!({
        "data": all.iter().map(line).collect::<Vec<_>>(),
        "page": { "nextCursor": next },
    })))
}

fn menu_of(said: Value) -> Answer {
    let revision = said["revision"].as_i64();
    Answer::of(json!({ "links": said["links"], "revision": revision })).at(revision)
}

pub(super) async fn menu(ctx: Ctx) -> Res<Answer> {
    let path = format!("/sites/{}/menu", ctx.site());
    Ok(menu_of(ctx.call(Method::GET, &path, None).await?))
}

pub(super) async fn set_menu(ctx: Ctx) -> Res<Answer> {
    ctx.settle(|ctx| Box::pin(set_menu_now(ctx))).await
}

async fn set_menu_now(ctx: &Ctx) -> Res<Answer> {
    let path = format!("/sites/{}/menu", ctx.site());
    let now = ctx.call(Method::GET, &path, None).await?;
    let revision = now["revision"].as_i64().unwrap_or_default();
    ctx.check_seen(revision)?;
    let body = json!({ "revision": revision, "links": ctx.body.get("links") });
    match ctx.call(Method::PUT, &path, Some(body)).await {
        Ok(said) => Ok(menu_of(said)),
        // Somebody was faster by a moment.
        Err(Fail::Body(StatusCode::CONFLICT, body)) if body["error"] == "conflict" => {
            let now = ctx.call(Method::GET, &path, None).await?;
            match now["revision"].as_i64().unwrap_or_default() {
                now if now == revision => Err(Fail::Body(StatusCode::CONFLICT, body)),
                now => Err(changed(Some(now))),
            }
        }
        Err(fail) => Err(fail),
    }
}

fn redirect_of(one: &Redirect) -> Value {
    json!({
        "id": one.id,
        "from": format!("/{}", one.source.trim_start_matches('/')),
        // Nowhere while the page is not online.
        "to": one.to.as_deref().map(url_path),
        "target": one.target.as_ref().map(|t| json!({ "type": t.kind.as_str(), "id": t.id })),
        "createdAt": one.created_at,
    })
}

pub(super) async fn redirects(ctx: Ctx) -> Res<Answer> {
    let limit = ctx.limit()?;
    let all = redirects::list_for_site(&ctx.state.pool, ctx.site()).await?;
    let total = all.len();
    let after = ctx.asks("cursor");
    let rest = all
        .into_iter()
        .filter(|one| after.is_none_or(|after| one.id.as_str() > after));
    let mut rest: Vec<Redirect> = rest.collect();
    rest.sort_by(|a, b| a.id.cmp(&b.id));
    let more = rest.len() as i64 > limit;
    rest.truncate(limit as usize);
    let next = rest.last().filter(|_| more).map(|one| one.id.clone());
    let data = rest.iter().map(redirect_of).collect();
    Ok(Answer::part(data, limit, next, i64::try_from(total).ok()))
}

pub(super) async fn add_redirect(ctx: Ctx) -> Res<Answer> {
    let needed = |key: &'static str| Fail::field(key, "This is missing.");
    let from = ctx.text("from")?.ok_or_else(|| needed("from"))?;
    let to = ctx.text("to")?.ok_or_else(|| needed("to"))?;
    let source = Source::parse(from)
        .map_err(|why| Fail::field("from", format!("This address cannot be used: {why}.")))?;
    let (state, site, user) = (&ctx.state, ctx.site().to_owned(), ctx.user());
    let mut tx = user.begin(&state.pool).await?;
    let target = match validate_id(to) {
        Ok(()) => gesso_db::targets::find_in(&mut tx, to).await?,
        Err(_) => {
            let path = Source::parse(to).ok();
            let path = path.as_ref().and_then(Source::hides);
            match path {
                Some(path) => addresses::at(&mut tx, &site, path).await?,
                None => None,
            }
        }
    };
    let info = match &target {
        Some(target) => gesso_db::targets::info_in(&mut tx, target).await?,
        None => None,
    };
    let mine = info.is_some_and(|info| info.site_id == site && !info.deleted);
    let target = target.filter(|_| mine).ok_or_else(|| {
        Fail::field(
            "to",
            "There is no page or item of this site at that address.",
        )
    })?;
    if let Some(way) = addresses::source_in_the_way(&mut tx, &site, &source, &target).await? {
        return Err(DbError::Address(Box::new(way)).into());
    }
    let (name, event) = (source.text(), "redirect.create");
    let known = redirects::to_in(&mut tx, &site, &target.id).await?;
    let fresh = !known.contains(&name);
    if fresh {
        let bypass = Bypass::default();
        bypass.live(&mut tx, &user, &site, &site, event).await?;
        redirects::add_in(&mut tx, &site, &name, &target).await?;
        let detail = format!("/{} to {to}", name.trim_start_matches('/'));
        let me = Some(user.0.user_id.as_str());
        audit::record(
            &mut *tx,
            event,
            me,
            Some(&site),
            Some(&ctx.ip),
            Some(&detail),
        )
        .await?;
    }
    let owed = crate::publish::owe_if(state, fresh);
    tx.commit().await.map_err(DbError::from)?;
    owed.pay().await;
    let made = redirects::get(&state.pool, &site, &name).await?;
    let made = made.ok_or_else(ApiError::not_found)?;
    let answer = Answer::of(redirect_of(&made));
    Ok(if fresh { answer.made() } else { answer })
}

pub(super) async fn delete_redirect(ctx: Ctx) -> Res<Answer> {
    let (state, site, user) = (&ctx.state, ctx.site().to_owned(), ctx.user());
    let id = ctx.param("redirect");
    let mut tx = user.begin(&state.pool).await?;
    let found: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT source, target_id FROM redirects WHERE site_id = ? AND id = ?")
            .bind(&site)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await
            .map_err(DbError::from)?;
    let (source, target) = found.ok_or_else(ApiError::not_found)?;
    let target = target.ok_or_else(|| {
        ApiError::conflict("This one belongs to a feed, and ends with its collection.")
    })?;
    let event = "redirect.delete";
    let bypass = Bypass::default();
    bypass.live(&mut tx, &user, &site, &site, event).await?;
    redirects::delete_in(&mut tx, &site, &source, &target).await?;
    let detail = format!("/{}", source.trim_start_matches('/'));
    let me = Some(user.0.user_id.as_str());
    audit::record(
        &mut *tx,
        event,
        me,
        Some(&site),
        Some(&ctx.ip),
        Some(&detail),
    )
    .await?;
    let owed = crate::publish::owe(state);
    tx.commit().await.map_err(DbError::from)?;
    owed.pay().await;
    Ok(Answer::nothing())
}

pub(super) async fn status(ctx: Ctx) -> Res<Answer> {
    let mut said = ctx.call(Method::GET, "/publish/status", None).await?;
    // For whoever looks after several installations.
    let mut conn = ctx.state.pool.acquire().await.map_err(DbError::from)?;
    let (published, waiting) = gesso_db::installations::standing_in(&mut conn).await?;
    drop(conn);
    said["version"] = json!(env!("CARGO_PKG_VERSION"));
    said["lastPublishedAt"] = json!(published);
    said["lastBackupAt"] = json!(crate::host::health::last_backup(&ctx.state).await?);
    said["waitingReviews"] = json!(waiting);
    Ok(Answer::of(said))
}
