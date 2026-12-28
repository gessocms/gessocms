//! Making, listing and withdrawing links in the editor.

use super::guest::address;
use super::ROOT;
use crate::auth::{hash_for_link, hash_secret, new_secret, AuthUser};
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::subject::Subject;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use axum::{Extension, Json, Router};
use gesso_core::content::{validate_id, Target, TargetKind};
use gesso_core::names;
use gesso_core::roles::Permission;
use gesso_db::links::{self, Link, NewLink};
use gesso_db::sessions::Asked;
use gesso_db::{drafts, now_ms, own_roles, DbError};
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
        .route("/sites/{site}/preview-address", get(front).put(set_front))
        .route("/preview-links/{link}", delete(withdraw))
}

/// Never holds the address: nobody can read it again after it was made. `talks`
/// is how many conversations guests began through it.
fn view(link: &Link, talks: i64, user: &AuthUser) -> Value {
    json!({
        "id": link.id,
        "whole": link.target.is_none(),
        "password": link.password_hash.is_some(),
        "comments": link.comments,
        "talks": talks,
        "note": link.note,
        "by": link.creator,
        "createdAt": link.created_at,
        "expiresAt": link.expires_at,
        "works": link.works(now_ms()),
        "mayWithdraw": may_withdraw(link, user),
        "mayDeleteTalks": user.can(Permission::Publish),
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
    let front = links::front_in(&mut conn, &facts.site).await?;
    let shows = front.is_some() || drafts::path_of(&mut conn, &target).await?.is_some();
    // Those of the whole site show this draft too.
    let all = links::list_in(&mut conn, &facts.site, Some(&target)).await?;
    let talks = links::talks_by_link(&mut conn, &facts.site).await?;
    let talks = |link: &Link| talks.get(&link.id).copied().unwrap_or_default();
    let all: Vec<Value> = all.iter().map(|l| view(l, talks(l), &user)).collect();
    Ok(Json(json!({
        "links": all,
        "hasPage": shows,
        "maySite": user.can(Permission::Publish) && !user.0.reach().is_limited(),
    })))
}

async fn of_site(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    user.require(Permission::Edit)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let mut all = links::list_in(&mut conn, &site, None).await?;
    let front = links::front_in(&mut conn, &site).await?;
    let reach = user.0.reach();
    if reach.is_limited() {
        let about = |link: &Link| link.target.as_ref().map(|target| target.id.clone());
        let ids: Vec<String> = all.iter().filter_map(about).collect();
        let own = own_roles::within_in(&mut conn, &reach, &ids).await?;
        all.retain(|link| about(link).is_some_and(|id| own.contains(&id)));
    }
    let talks = links::talks_by_link(&mut conn, &site).await?;
    let mut out = Vec::with_capacity(all.len());
    for link in &all {
        let talks = talks.get(&link.id).copied().unwrap_or_default();
        let mut link_view = view(link, talks, &user);
        if let Some(target) = &link.target {
            let about = crate::subject::Facts::of(&mut conn, target).await?;
            // In the trash, or its collection has no pages any more. It works
            // again when the draft has an address again.
            let gone = drafts::path_of(&mut conn, target).await?.is_none();
            let hidden = gone && (front.is_none() || !is_there(&mut conn, target).await?);
            link_view["hidden"] = json!(hidden);
            link_view["about"] = json!({
                "type": target.kind.as_str(), "id": target.id, "title": about.title,
            });
        }
        out.push(link_view);
    }
    Ok(Json(json!({
        "links": out,
        "maySite": user.can(Permission::Publish) && !user.0.reach().is_limited(),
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
    /// Who it is for.
    note: Option<String>,
    /// For a link to the whole site: the id of the draft that it opens at.
    from: Option<String>,
}

const MAX_NOTE: usize = 80;

impl Wish {
    fn note(&self) -> Option<String> {
        names::clean(self.note.as_deref()?)
    }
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
        if self.note().is_some_and(|n| n.chars().count() > MAX_NOTE) {
            return Err(Fail::field(
                "note",
                format!("Use {MAX_NOTE} characters at most."),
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
    let mut wish = wish;
    let from = wish.from.take();
    make(&state, &user, ip, Shows::Site(site, from), wish).await
}

enum Shows {
    Draft(Target),
    /// The whole site, opened at this draft.
    Site(String, Option<String>),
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
        Shows::Site(..) => None,
    };
    let allowed = user.require(links::needs(target));
    allowed.map_err(IntoResponse::into_response)?;
    let note = wish.note();
    // Before the database is taken: this is slow on purpose.
    let password_hash = match wish.password {
        Some(password) => Some(hash_for_link(state, &user.0.user_id, password).await?),
        None => None,
    };
    let new = New {
        password_hash,
        days: wish.days,
        comments: wish.comments,
        note,
    };
    let made = store(state, user, ip, &shows, new).await;
    made.map(IntoResponse::into_response)
        .map_err(IntoResponse::into_response)
}

struct New {
    password_hash: Option<String>,
    days: i64,
    comments: bool,
    note: Option<String>,
}

async fn store(
    state: &AppState,
    user: &AuthUser,
    ip: std::net::IpAddr,
    shows: &Shows,
    new: New,
) -> Res<(StatusCode, Json<Value>)> {
    let secret = new_secret().map_err(|_| ApiError::internal())?;
    let mut tx = user.begin(&state.pool).await?;
    let mut first = String::new();
    // Whether Gesso itself has a page for it.
    let mut own = true;
    let front;
    let (site, target) = match shows {
        Shows::Site(site, from) => {
            validate_id(site).map_err(|_| ApiError::not_found())?;
            gesso_db::sites::get_in(&mut tx, site)
                .await?
                .ok_or_else(ApiError::not_found)?;
            if let Some(from) = from {
                first = path_in(&mut tx, site, from).await?.unwrap_or_default();
            }
            front = links::front_in(&mut tx, site).await?;
            (site.clone(), None)
        }
        Shows::Draft(target) => {
            let (_, facts) = crate::subject::Facts::draft(&mut tx, target).await?;
            front = links::front_in(&mut tx, &facts.site).await?;
            let path = drafts::path_of(&mut tx, target).await?;
            own = path.is_some();
            first = path.unwrap_or_default();
            if !own && (front.is_none() || target.kind == TargetKind::Page) {
                return Err(ApiError::conflict(match target.kind {
                    TargetKind::Page => {
                        "This is the layout of posts. Share one of the posts instead."
                    }
                    TargetKind::Item => "This content type has no pages of its own.",
                })
                .into());
            }
            (facts.site, Some(target))
        }
    };
    let (hash, ip) = (hash_secret(&secret), ip.to_string());
    let made = links::create_in(
        &mut tx,
        Asked::By(&user.0),
        NewLink {
            token_hash: &hash,
            site_id: &site,
            target,
            password_hash: new.password_hash.as_deref(),
            comments: new.comments,
            note: new.note.as_deref(),
            created_by: &user.0.user_id,
            expires_at: now_ms() + new.days * DAY_MS,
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
    let mut answer = view(&link, 0, user);
    let whole = matches!(shows, Shows::Site(..));
    if own {
        let at = if whole { &*first } else { "" };
        let url = address(&format!("{}{ROOT}/{secret}", state.origin), at);
        answer["url"] = json!(url);
    }
    // A password is asked for by the pages of Gesso only.
    if let Some(front) = front.filter(|_| link.password_hash.is_none()) {
        answer["front"] = json!(front_url(&front, &secret, own.then_some(&*first)));
    }
    Ok((StatusCode::CREATED, Json(answer)))
}

/// Whether the draft is not in the trash.
async fn is_there(conn: &mut sqlx::SqliteConnection, target: &Target) -> Result<bool, DbError> {
    let about = gesso_db::targets::info_in(conn, target).await?;
    Ok(about.is_some_and(|about| !about.deleted))
}

// ---- A front end of the site's own ----------------------------------------

/// The address with the link behind it. `path` is where the draft would be.
fn front_url(address: &str, secret: &str, path: Option<&str>) -> String {
    let Ok(mut url) = url::Url::parse(address) else {
        return String::new();
    };
    url.query_pairs_mut().append_pair("token", secret);
    if let Some(path) = path {
        url.query_pairs_mut().append_pair("path", path);
    }
    url.into()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FrontWish {
    /// `null` when drafts are only shown by Gesso.
    address: Option<String>,
}

impl FrontWish {
    fn address(&self) -> Option<&str> {
        let address = self.address.as_deref()?.trim();
        (!address.is_empty()).then_some(address)
    }
}

impl WireBody for FrontWish {
    const MAX_BYTES: usize = 4 * 1024;

    fn validate(&self) -> Res<()> {
        let Some(address) = self.address() else {
            return Ok(());
        };
        let bad = |why: &'static str| Err(Fail::field("address", why));
        let url = match url::Url::parse(address) {
            Ok(url) if address.len() <= 500 => url,
            _ => return bad("Write the whole address, like https://www.example.com/preview."),
        };
        let here = match url.host() {
            Some(url::Host::Domain(name)) => name == "localhost",
            Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
            Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        };
        // Whoever reads the address can see the draft.
        if url.scheme() != "https" && !(url.scheme() == "http" && here) {
            return bad("Use an address that begins with https.");
        }
        if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
            return bad("Leave out names, passwords and what is behind a #.");
        }
        let taken = |name: &str| name == "token" || name == "path";
        if url.query_pairs().any(|(name, _)| taken(&name)) {
            return bad("Leave out token and path. Gesso adds them to each link.");
        }
        Ok(())
    }
}

async fn front(State(state): State<AppState>, Path(site): Path<String>) -> Res<Json<Value>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let address = links::front_in(&mut conn, &site).await?;
    Ok(Json(json!({ "address": address })))
}

async fn set_front(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(wish): Wire<FrontWish>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    let mut tx = user.begin(&state.pool).await?;
    let found = gesso_db::sites::get_in(&mut tx, &site).await?;
    found.ok_or_else(ApiError::not_found)?;
    let address = wish.address();
    if links::front_in(&mut tx, &site).await?.as_deref() != address {
        let who = (user.0.user_id.as_str(), Some(&*ip.to_string()));
        links::set_front_in(&mut tx, &site, address, who).await?;
        tx.commit().await.map_err(DbError::from)?;
    }
    Ok(Json(json!({ "address": address })))
}

/// Where this draft of the site is, if it has a page.
async fn path_in(
    conn: &mut sqlx::SqliteConnection,
    site: &str,
    id: &str,
) -> Result<Option<String>, DbError> {
    let Some(target) = gesso_db::targets::find_in(conn, id).await? else {
        return Ok(None);
    };
    let about = gesso_db::targets::info_in(conn, &target).await?;
    match about.filter(|about| about.site_id == site) {
        Some(_) => drafts::path_of(conn, &target).await,
        None => Ok(None),
    }
}

#[derive(Deserialize)]
struct Along {
    /// Also delete the conversations that guests began through it.
    #[serde(default)]
    comments: bool,
}

async fn withdraw(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Query(along): Query<Along>,
) -> Res<StatusCode> {
    let mut tx = user.begin(&state.pool).await?;
    let link = links::get_in(&mut tx, &id).await?;
    let link = link.ok_or_else(ApiError::not_found)?;
    let reach = user.0.reach();
    let inside = match &link.target {
        Some(target) => own_roles::has_in(&mut tx, &reach, target).await?,
        None => !reach.is_limited(),
    };
    if !inside {
        return Err(ApiError::outside().into());
    }
    if !may_withdraw(&link, &user) {
        let why = "Only who made this link and people who can publish can withdraw it.";
        return Err(ApiError::forbidden(why).into());
    }
    if along.comments {
        user.require(Permission::Publish)?;
    }
    let ip = ip.to_string();
    links::delete_in(&mut tx, &link, along.comments, &user.0.user_id, Some(&ip)).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}
