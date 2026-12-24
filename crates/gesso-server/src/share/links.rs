//! Making, listing and withdrawing links in the editor.

use super::ROOT;
use crate::auth::{hash_for_link, hash_secret, new_secret, AuthUser};
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::subject::Subject;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use axum::{Extension, Json, Router};
use gesso_core::content::{validate_id, Target, TargetKind};
use gesso_core::roles::Permission;
use gesso_db::links::{self, Link, NewLink};
use gesso_db::{drafts, now_ms, DbError};
use serde::Deserialize;
use serde_json::{json, Value};

const DAY_MS: i64 = 86_400_000;
const MAX_DAYS: i64 = 90;
/// Shorter ones are guessed, longer ones only cost time to hash.
const PASSWORD: std::ops::RangeInclusive<usize> = 8..=200;

pub(crate) fn router() -> Router<AppState> {
    let either = Router::new().route("/{target}/preview-links", get(of_target).post(for_target));
    Router::new()
        .nest("/pages", either.clone())
        .nest("/items", either)
        .route("/sites/{site}/preview-links", get(of_site).post(for_site))
        .route("/preview-links/{link}", delete(withdraw))
}

/// Never holds the address: nobody can read it again after it was made.
fn view(link: &Link, user: &AuthUser) -> Value {
    json!({
        "id": link.id,
        "whole": link.target.is_none(),
        "password": link.password_hash.is_some(),
        "comments": link.comments,
        "by": link.creator,
        "createdAt": link.created_at,
        "expiresAt": link.expires_at,
        "works": link.works(now_ms()),
        "mayWithdraw": may_withdraw(link, user),
    })
}

fn may_withdraw(link: &Link, user: &AuthUser) -> bool {
    link.created_by == user.0.user_id || user.can(Permission::Publish)
}

async fn of_target(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Subject(target): Subject,
) -> Res<Json<Value>> {
    user.require(Permission::Edit)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let facts = crate::subject::Facts::of(&mut conn, &target).await?;
    let shows = drafts::path_of(&mut conn, &target).await?.is_some();
    let all = links::list_in(&mut conn, &facts.site).await?;
    // Those of the whole site show this draft too.
    let of = |link: &&Link| link.target.as_ref().is_none_or(|t| *t == target);
    let all: Vec<Value> = all.iter().filter(of).map(|l| view(l, &user)).collect();
    Ok(Json(json!({
        "links": all,
        "hasPage": shows,
        "maySite": user.can(Permission::Publish),
    })))
}

async fn of_site(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    user.require(Permission::Edit)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let all = links::list_in(&mut conn, &site).await?;
    let mut out = Vec::with_capacity(all.len());
    for link in &all {
        let mut link_view = view(link, &user);
        if let Some(target) = &link.target {
            let about = crate::subject::Facts::of(&mut conn, target).await?;
            link_view["about"] = json!({
                "type": target.kind.as_str(), "id": target.id, "title": about.title,
            });
        }
        out.push(link_view);
    }
    Ok(Json(json!({
        "links": out,
        "maySite": user.can(Permission::Publish),
    })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wish {
    /// How many days it works.
    days: i64,
    password: Option<String>,
    #[serde(default)]
    comments: bool,
}

impl WireBody for Wish {
    const MAX_BYTES: usize = 4 * 1024;

    fn validate(&self) -> Res<()> {
        if !(1..=MAX_DAYS).contains(&self.days) {
            return Err(Fail::field(
                "days",
                format!("Choose between 1 and {MAX_DAYS} days."),
            ));
        }
        let fits = |p: &String| PASSWORD.contains(&p.chars().count()) && !p.trim().is_empty();
        if !self.password.as_ref().is_none_or(fits) {
            let (least, most) = PASSWORD.into_inner();
            return Err(Fail::field(
                "password",
                format!("Use a password of {least} to {most} characters."),
            ));
        }
        Ok(())
    }
}

async fn for_target(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Subject(target): Subject,
    Wire(wish): Wire<Wish>,
) -> Result<Response, Response> {
    make(&state, &user, ip, Shows::Draft(target), wish).await
}

async fn for_site(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(wish): Wire<Wish>,
) -> Result<Response, Response> {
    make(&state, &user, ip, Shows::Site(site), wish).await
}

enum Shows {
    Draft(Target),
    Site(String),
}

async fn make(
    state: &AppState,
    user: &AuthUser,
    ip: std::net::IpAddr,
    shows: Shows,
    wish: Wish,
) -> Result<Response, Response> {
    let target = match &shows {
        Shows::Draft(target) => Some(target),
        Shows::Site(_) => None,
    };
    let allowed = user.require(links::needs(target));
    allowed.map_err(IntoResponse::into_response)?;
    // Before the database is taken: this is slow on purpose.
    let password_hash = match wish.password {
        Some(password) => Some(hash_for_link(password).await?),
        None => None,
    };
    let made = store(
        state,
        user,
        ip,
        &shows,
        password_hash,
        wish.days,
        wish.comments,
    )
    .await;
    made.map(IntoResponse::into_response)
        .map_err(IntoResponse::into_response)
}

async fn store(
    state: &AppState,
    user: &AuthUser,
    ip: std::net::IpAddr,
    shows: &Shows,
    password_hash: Option<String>,
    days: i64,
    comments: bool,
) -> Res<(StatusCode, Json<Value>)> {
    let secret = new_secret().map_err(|_| ApiError::internal())?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let (site, target) = match shows {
        Shows::Site(site) => {
            validate_id(site).map_err(|_| ApiError::not_found())?;
            gesso_db::sites::get_in(&mut tx, site)
                .await?
                .ok_or_else(ApiError::not_found)?;
            (site.clone(), None)
        }
        Shows::Draft(target) => {
            let (_, facts) = crate::subject::Facts::draft(&mut tx, target).await?;
            if drafts::path_of(&mut tx, target).await?.is_none() {
                return Err(ApiError::conflict(match target.kind {
                    TargetKind::Page => {
                        "This is the design of items. Share one of the items instead."
                    }
                    TargetKind::Item => "Items of this collection have no pages of their own.",
                })
                .into());
            }
            (facts.site, Some(target))
        }
    };
    let (hash, ip) = (hash_secret(&secret), ip.to_string());
    let made = links::create_in(
        &mut tx,
        NewLink {
            token_hash: &hash,
            site_id: &site,
            target,
            password_hash: password_hash.as_deref(),
            comments,
            created_by: &user.0.user_id,
            expires_at: now_ms() + days * DAY_MS,
            ip: Some(&ip),
        },
    );
    let link = match made.await {
        Err(DbError::Conflict) => {
            let why = "There are too many links already. Withdraw some first.";
            return Err(ApiError::conflict(why).into());
        }
        made => made?,
    };
    tx.commit().await.map_err(DbError::from)?;
    let mut answer = view(&link, user);
    answer["url"] = json!(format!("{}{ROOT}/{secret}/", state.origin));
    Ok((StatusCode::CREATED, Json(answer)))
}

async fn withdraw(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let link = links::get_in(&mut tx, &id).await?;
    let link = link.ok_or_else(ApiError::not_found)?;
    if !may_withdraw(&link, &user) {
        return Err(ApiError::forbidden("not allowed").into());
    }
    let ip = ip.to_string();
    links::delete_in(&mut tx, &link, &user.0.user_id, Some(&ip)).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}
