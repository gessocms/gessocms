//! Other installations that this team looks after, such as those of the
//! clients of an agency: the list, how each of them is, and one sign-in.
//!
//! What each side trusts the other with is kept small:
//! - This side holds an API key of the other that can only read how it is. The
//!   other side made it, sees when it was used, and ends it.
//! - The other side believes this one only about who somebody is, as it would
//!   any identity provider ([`sign_in`]). Whether they have an account there
//!   and what they may do is decided there.
//! - Nothing here can change anything there, and no password is shared.
//!
//! Nothing runs by itself: the others are asked while somebody looks.

mod sign_in;
#[cfg(test)]
mod tests;
mod words;

pub(crate) use sign_in::{public_router, AUTHORIZE, TOKEN};

use crate::ai::egress::{Feature, ResolverFor};
use crate::auth::{read_elsewhere, AuthUser, Elsewhere};
use crate::config::Secret;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::manage::{BASE, KEY as KEY_START};
use crate::secretbox::{open_parts, seal_parts, Purpose};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Extension, Json, Router};
use gesso_core::content::validate_id;
use gesso_core::names;
use gesso_core::roles::Role;
use gesso_db::installations::{self as db, Installation};
use gesso_db::DbError;
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use zeroize::Zeroizing;

const MAX_NAME: usize = 64;
const MAX_PEOPLE: usize = 200;
/// The only thing the key may open.
const SCOPE: &str = "site:read";

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/installations", get(list).post(add))
        .route("/installations/{id}", patch(change).delete(remove))
        .route("/installations/{id}/state", get(look))
        .route(
            "/installations/{id}/sign-in",
            post(sign_in::turn_on).delete(sign_in::turn_off),
        )
        .route("/connect/visit", post(sign_in::visit))
}

fn is_owner(user: &AuthUser) -> bool {
    user.0.role == Role::Owner
}

/// Whether the menu has a line for it.
pub(crate) async fn shown_in(
    conn: &mut SqliteConnection,
    user: &AuthUser,
) -> Result<bool, DbError> {
    db::any_for(conn, &user.0.user_id, is_owner(user)).await
}

async fn one_in(conn: &mut SqliteConnection, id: &str) -> Res<Installation> {
    validate_id(id).map_err(|_| ApiError::not_found())?;
    let one = db::get_in(conn, id).await?;
    Ok(one.ok_or_else(ApiError::not_found)?)
}

// ---- The list ----------------------------------------------------------------

async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<Json<Value>> {
    let manages = is_owner(&user);
    let mut conn = state.pool.begin().await.map_err(DbError::from)?;
    let person = (!manages).then_some(user.0.user_id.as_str());
    let all = db::list_in(&mut conn, person).await?;
    let (people, team) = match manages {
        true => (
            db::people_in(&mut conn).await?,
            db::team_in(&mut conn).await?,
        ),
        false => Default::default(),
    };
    let me = &user.0.user_id;
    let view = |one: &Installation| {
        let who: Vec<&str> = people
            .iter()
            .filter(|(id, _)| *id == one.id)
            .map(|(_, user)| user.as_str())
            .collect();
        let listed = !manages || who.contains(&me.as_str());
        let mut said = json!({
            "id": one.id, "name": one.name, "url": one.url,
            "asks": one.ciphertext.is_some(),
            "signIn": one.sign_in && listed,
        });
        if manages {
            said["people"] = json!(who);
            said["signInOn"] = json!(one.sign_in);
        }
        said
    };
    let all: Vec<Value> = all.iter().map(view).collect();
    let mut said = json!({ "installations": all, "manages": manages });
    if manages {
        let team = team
            .iter()
            .map(|(id, name)| json!({ "id": id, "name": name }));
        said["team"] = team.collect();
    }
    Ok(Json(said))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct New {
    name: String,
    url: String,
    #[serde(default)]
    key: Option<String>,
}

impl WireBody for New {
    const MAX_BYTES: usize = 4 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

fn clean(name: &str) -> Res<String> {
    let name = names::clean(name).filter(|name| name.chars().count() <= MAX_NAME);
    name.ok_or_else(|| Fail::field("name", words::NAME))
}

/// On this computer or in its own network, by what the address says.
fn nearby(url: &url::Url) -> bool {
    match url.host() {
        Some(url::Host::Domain(name)) => name == "localhost" || name.ends_with(".localhost"),
        Some(url::Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unique_local(),
        None => false,
    }
}

/// The origin of what somebody pasted, which is often the address of a page in
/// the editor.
fn origin(state: &AppState, raw: &str) -> Res<String> {
    let wrong = || Fail::field("url", words::ADDRESS);
    let url = url::Url::parse(raw.trim()).map_err(|_| wrong())?;
    let plain = url.scheme() == "http";
    let local = plain && state.config.allow_local_sso;
    if plain && !local && nearby(&url) {
        return Err(Fail::field("url", words::LOCAL));
    }
    if !(url.scheme() == "https" || local) || url.host_str().is_none() || raw.len() > 512 {
        return Err(wrong());
    }
    let origin = url.origin().ascii_serialization();
    if origin == state.origin {
        return Err(Fail::field("url", words::OWN));
    }
    Ok(origin)
}

/// The key is good and opens nothing else. A key that can do more would be a
/// way from here into the other installation.
async fn check_key(state: &AppState, url: &str, key: &str) -> Res<()> {
    let no = |why: &'static str| Fail::field("key", why);
    let fits =
        key.starts_with(KEY_START) && key.len() <= 200 && key.bytes().all(|b| b.is_ascii_graphic());
    if !fits {
        return Err(no(words::KEY));
    }
    let said = ask(state, url, "", key).await;
    let said = said.map_err(|why| match why {
        words::KEY_REFUSED => no(why),
        why => Fail::field("url", why),
    })?;
    match said["scopes"].as_array().map(Vec::as_slice) {
        Some([only]) if only == SCOPE => Ok(()),
        Some(_) => Err(no(words::KEY_MORE)),
        None => Err(Fail::field("url", words::OTHER)),
    }
}

fn server_secret(state: &AppState) -> Result<&str, ApiError> {
    let secret = state.secret.as_ref().and_then(Secret::expose);
    secret.ok_or_else(ApiError::internal)
}

fn sealed(state: &AppState, id: &str, key: &str) -> Res<([u8; 12], Vec<u8>)> {
    let secret = server_secret(state)?;
    let sealed = seal_parts(secret, Purpose::Sites, id.as_bytes(), key.as_bytes());
    Ok(sealed.map_err(|_| ApiError::internal())?)
}

async fn add(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<New>,
) -> Res<(StatusCode, Json<Value>)> {
    let name = clean(&body.name)?;
    let url = origin(&state, &body.url)?;
    let key = body
        .key
        .as_deref()
        .map(str::trim)
        .filter(|key| !key.is_empty());
    if let Some(key) = key {
        check_key(&state, &url, key).await?;
    }
    let ip = ip.to_string();
    let mut tx = user.begin(&state.pool).await?;
    let made = db::add_in(&mut tx, (&name, &url), (&user.0.user_id, &ip)).await;
    let id = made.map_err(|why| match why {
        DbError::Conflict => Fail::field("url", words::THERE),
        why => why.into(),
    })?;
    if let Some(key) = key {
        let (nonce, text) = sealed(&state, &id, key)?;
        db::set_key_in(&mut tx, &id, Some((&nonce, &text))).await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id }))))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    name: Option<String>,
    /// Everybody who may see it. Replaces who could before.
    people: Option<Vec<String>>,
    /// Empty to forget the one that is there.
    key: Option<String>,
}

impl WireBody for Change {
    const MAX_BYTES: usize = 32 * 1024;
    fn validate(&self) -> Res<()> {
        match self
            .people
            .as_ref()
            .is_some_and(|all| all.len() > MAX_PEOPLE)
        {
            true => Err(ApiError::unprocessable("Too many people.").into()),
            false => Ok(()),
        }
    }
}

async fn change(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Wire(body): Wire<Change>,
) -> Res<StatusCode> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let before = one_in(&mut conn, &id).await?;
    drop(conn);
    let name = body.name.as_deref().map(clean).transpose()?;
    let key = body.key.as_deref().map(str::trim);
    // Asks the other side, so before anything is locked.
    if let Some(key) = key.filter(|key| !key.is_empty()) {
        check_key(&state, &before.url, key).await?;
    }
    let mut tx = user.begin(&state.pool).await?;
    let one = one_in(&mut tx, &id).await?;
    let mut what = Vec::new();
    if let Some(key) = key {
        let fresh = match key {
            "" => None,
            key => Some(sealed(&state, &id, key)?),
        };
        let parts = fresh.as_ref().map(|(nonce, text)| (&nonce[..], &text[..]));
        db::set_key_in(&mut tx, &id, parts).await?;
        what.push("key");
    }
    if let Some(people) = &body.people {
        db::set_people_in(&mut tx, &id, people).await?;
        what.push("people");
    }
    if name.as_ref().is_some_and(|name| *name != one.name) {
        what.push("name");
    }
    let name = name.unwrap_or(one.name);
    let ip = ip.to_string();
    let detail = format!("{name}: {}", what.join(", "));
    db::changed_in(&mut tx, &id, &name, (&user.0.user_id, &ip), &detail).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<StatusCode> {
    let mut tx = user.begin(&state.pool).await?;
    let one = one_in(&mut tx, &id).await?;
    db::remove_in(&mut tx, &one, (&user.0.user_id, &ip.to_string())).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- How it is ----------------------------------------------------------------

/// Ask the other installation, with the key that reads. What went wrong is in
/// words for people.
async fn ask(state: &AppState, url: &str, path: &str, key: &str) -> Result<Value, &'static str> {
    let names = ResolverFor::feature(Feature::Sites);
    let url = format!("{url}{BASE}{path}");
    let token = Zeroizing::new(format!("Bearer {key}"));
    match read_elsewhere(&url, &names, state.config.allow_local_sso, &token).await {
        Ok(body) => match serde_json::from_slice::<Value>(&body) {
            Ok(mut said) if said["data"].is_object() => Ok(said["data"].take()),
            _ => Err(words::OTHER),
        },
        Err(Elsewhere::Refused) => Err(words::KEY_REFUSED),
        Err(Elsewhere::Local) => Err(words::LOCAL),
        Err(Elsewhere::Late) => Err(words::LATE),
        Err(Elsewhere::Silent) => Err(words::SILENT),
        Err(Elsewhere::Busy) => Err(crate::ai::names::BUSY),
        Err(Elsewhere::Other) => Err(words::OTHER),
    }
}

/// How one of them is right now. Nothing of it is kept.
async fn look(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let one = one_in(&mut conn, &id).await?;
    // It is not there for whoever may not see it.
    if !is_owner(&user) && !db::may_see(&mut conn, &id, &user.0.user_id).await? {
        return Err(ApiError::not_found().into());
    }
    drop(conn);
    let (Some(nonce), Some(text)) = (&one.nonce, &one.ciphertext) else {
        return Err(ApiError::not_found().into());
    };
    let problem = |why: &str| Ok(Json(json!({ "problem": why })));
    let secret = server_secret(&state)?;
    let key = open_parts(secret, Purpose::Sites, id.as_bytes(), nonce, text).ok();
    let Some(key) = key.as_ref().and_then(|key| std::str::from_utf8(key).ok()) else {
        return problem(words::SEALED);
    };
    let said = match ask(&state, &one.url, "/status", key).await {
        Ok(said) => said,
        Err(why) => return problem(why),
    };
    // Only what is known here is passed on: the other side writes it.
    let word = |name: &str| {
        let text = said[name].as_str()?;
        let plain = |c: char| c.is_ascii_alphanumeric() || "._+-".contains(c);
        (text.len() <= 40 && text.chars().all(plain)).then_some(text)
    };
    Ok(Json(json!({
        "version": word("version"),
        "publish": word("state"),
        "publishedAt": said["lastPublishedAt"].as_i64(),
        "backupAt": said["lastBackupAt"].as_i64(),
        "waiting": said["waitingReviews"].as_u64(),
        "own": env!("CARGO_PKG_VERSION"),
    })))
}
