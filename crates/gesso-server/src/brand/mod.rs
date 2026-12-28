//! One brand, many websites: a head office shares parts of its site with the
//! websites of its locations, wherever they run.
//!
//! [`office`] is head office in the editor, [`home`] a location in the editor.
//! [`door`] is what each side says to the other over the network, [`take`] is
//! how a location takes over what came, and [`worker`] sends the news. Nothing
//! polls: head office tells its locations when something is new, and they
//! fetch it. All of it is behind the extension "Brand network", which is off
//! until somebody turns it on.

mod door;
mod home;
mod join;
mod news;
mod notes;
mod office;
mod preview;
mod sign;
mod take;
#[cfg(test)]
mod tests;
pub(crate) mod thing;
mod worker;

pub(crate) use door::public_router;
pub(crate) use join::{run_cli, JoinArgs};
pub(crate) use sign::{new_keys, sign_plain};
pub(crate) use worker::run;

use crate::ai::egress::{self, EgressError, Policy, ResolverFor};
use crate::config::Secret;
use crate::http::wire::{Fail, Res};
use crate::http::{ApiError, AppState};
use crate::secretbox::{self, Purpose};
use axum::Router;
use gesso_core::values::Values;
use gesso_db::brand::{Rules, Sharing};
use gesso_db::DbError;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;

pub(crate) use office::planned_in;

pub(crate) const EXTENSION: &str = "brand";
/// Where websites of a brand talk to each other.
pub(crate) const BASE: &str = "/api/brand";
/// Locations that are told at the same moment.
pub(crate) const MAX_PARALLEL: usize = 16;
const CALL: Duration = Duration::from_secs(90);

pub(crate) fn is_path(path: &str) -> bool {
    path.strip_prefix(BASE)
        .is_some_and(|rest| rest.starts_with('/'))
}

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .merge(office::router())
        .merge(home::router())
        .merge(preview::router())
}

/// Why something did not work, for people.
#[derive(Debug)]
pub(crate) enum Trouble {
    Said(String),
    /// The other side answered with this status.
    Refused(u16, String),
    /// Nobody answered.
    Silent(String),
    Db(DbError),
}

impl From<DbError> for Trouble {
    fn from(error: DbError) -> Self {
        Self::Db(error)
    }
}

impl Trouble {
    pub(crate) fn text(&self) -> String {
        match self {
            Self::Said(text) | Self::Refused(_, text) | Self::Silent(text) => text.clone(),
            Self::Db(DbError::Refused { message, .. }) => message.clone(),
            Self::Db(DbError::Address(taken)) => taken.message(),
            Self::Db(DbError::Conflict) => "Its address is in use here.".to_owned(),
            Self::Db(DbError::Busy) => "The database is busy.".to_owned(),
            Self::Db(DbError::Validation(why)) => {
                format!("This version of Gesso cannot store it: {why}.")
            }
            Self::Db(error) => {
                tracing::error!(?error, "brand network");
                "It could not be stored.".to_owned()
            }
        }
    }
}

impl From<Trouble> for Fail {
    fn from(trouble: Trouble) -> Self {
        match trouble {
            Trouble::Db(error) => error.into(),
            other => Fail::Body(
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                Box::new(serde_json::json!({ "error": "brand", "message": other.text() })),
            ),
        }
    }
}

/// What a location has of the brand, as head office writes it for this one
/// location and signs it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct List {
    pub gesso: u8,
    pub brand: String,
    pub name: String,
    pub location: String,
    /// Rises with every list, so an old one is known.
    pub seq: i64,
    /// What the location asked with, so an answer fits one question.
    pub ask: String,
    /// The last of the news that is in it.
    pub news: i64,
    /// Without a click at the location.
    pub own_updates: bool,
    /// It switches services on and off without asking.
    pub trusted: bool,
    pub main_language: String,
    #[serde(default)]
    pub languages: Vec<String>,
    pub values: Values,
    pub things: Vec<Listed>,
    /// Entries that exist and are not at this location.
    #[serde(default)]
    pub offered: Vec<Offered>,
    /// What head office agreed to, by the hash of what it read.
    #[serde(default)]
    pub approved: BTreeMap<String, String>,
    /// What head office has of the places of this location, by hash.
    #[serde(default)]
    pub added: BTreeMap<String, String>,
    #[serde(default)]
    pub requests: Vec<Asked>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Listed {
    pub id: String,
    pub kind: String,
    pub hash: String,
    #[serde(default, skip_serializing_if = "is_fixed")]
    pub sharing: Sharing,
    #[serde(default, skip_serializing_if = "is_plain")]
    pub rules: Rules,
    /// Number of the last change that puts what a location wrote aside.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub replaces: i64,
    /// The same for what is not free any more. What still is stays.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub narrows: i64,
}

fn is_fixed(sharing: &Sharing) -> bool {
    *sharing == Sharing::Fixed
}
fn is_plain(rules: &Rules) -> bool {
    *rules == Rules::default()
}
fn is_zero(n: &i64) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Offered {
    pub id: String,
    pub title: String,
    /// The content type.
    pub of: String,
}

/// A request of this location and what became of it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Asked {
    pub id: String,
    pub kind: String,
    pub thing: String,
    pub title: String,
    pub reason: String,
    pub day: Option<String>,
    pub state: String,
    pub answer: String,
    pub created_at: i64,
}

fn seal(secret: Option<&Secret>, context: &str, plain: &str) -> Result<String, Trouble> {
    let server = secret.and_then(Secret::expose);
    let sealed =
        server.and_then(|server| secretbox::seal(server, Purpose::Brand, context, plain).ok());
    sealed.ok_or_else(|| Trouble::Said("The key could not be stored.".into()))
}

fn unseal(secret: Option<&Secret>, context: &str, sealed: &str) -> Result<String, Trouble> {
    let server = secret.and_then(Secret::expose);
    let plain =
        server.and_then(|server| secretbox::open(server, Purpose::Brand, context, sealed).ok());
    plain.filter(|plain| !plain.is_empty()).ok_or_else(|| {
        Trouble::Said("The connection has to be made again, because the key of this server is another one now.".into())
    })
}

/// Sealed values of this module are written anew with the current key of the
/// server.
pub(crate) async fn reseal(
    conn: &mut sqlx::SqliteConnection,
    keys: &secretbox::Keyring,
    tally: &mut secretbox::Tally,
) -> Result<(), DbError> {
    for (brand, sealed) in gesso_db::brand::office::sealed_in(conn).await? {
        if let Some(fresh) = keys.refresh(Purpose::Brand, &brand, &sealed, tally) {
            gesso_db::brand::office::reseal_in(conn, &brand, &fresh).await?;
        }
    }
    for (site, sealed) in gesso_db::brand::home::sealed_in(conn).await? {
        if let Some(fresh) = keys.refresh(Purpose::Brand, &site, &sealed, tally) {
            gesso_db::brand::home::reseal_in(conn, &site, &fresh).await?;
        }
    }
    Ok(())
}

/// Whether this website takes part, on whichever side.
pub(crate) async fn is_on(conn: &mut sqlx::SqliteConnection, site: &str) -> Result<bool, DbError> {
    let row = gesso_db::extensions::get(conn, site, EXTENSION).await?;
    Ok(row.is_some_and(|row| row.enabled))
}

/// Which side of a brand this website is, for the menu.
#[derive(Debug, Serialize)]
pub(crate) struct Side {
    /// `office`, `home`, or nothing until somebody says.
    side: &'static str,
    /// Requests that wait for an answer of head office.
    requests: i64,
    /// Those of them about what a location wrote.
    content: i64,
}

pub(crate) async fn side_in(
    conn: &mut sqlx::SqliteConnection,
    site: &str,
) -> Result<Option<Side>, DbError> {
    if !is_on(conn, site).await? {
        return Ok(None);
    }
    let (office, home): (bool, bool) = sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM brand_offices WHERE site_id = ?1),
                EXISTS (SELECT 1 FROM brand_homes WHERE site_id = ?1)",
    )
    .bind(site)
    .fetch_one(&mut *conn)
    .await?;
    let (requests, content) = match office {
        true => gesso_db::brand::office::open_requests_in(conn, site).await?,
        false => (0, 0),
    };
    let side = match (office, home) {
        (true, _) => "office",
        (_, true) => "home",
        _ => "",
    };
    Ok(Some(Side {
        side,
        requests,
        content,
    }))
}

/// Somebody opened the editor. A location that has not heard of head office for
/// an hour asks again, also after it gave up.
pub(crate) async fn opened(state: &AppState, site: &str) -> Result<(), DbError> {
    let mut conn = state.pool.acquire().await?;
    let old = gesso_db::brand::home::is_old_in(&mut conn, site).await?;
    drop(conn);
    if old {
        let mut tx = crate::host::switch::turn(state).await?;
        gesso_db::brand::home::ask_at_in(&mut tx, site, Some(gesso_db::now_ms())).await?;
        tx.commit().await?;
    }
    Ok(())
}

async fn need_on(conn: &mut sqlx::SqliteConnection, site: &str) -> Res<()> {
    match is_on(conn, site).await? {
        true => Ok(()),
        false => Err(ApiError::not_found().into()),
    }
}

/// Ask a website of the same brand. Its address was checked and pinned by
/// [`egress`], and no redirect is followed: the secret would go along.
async fn call(
    state: &AppState,
    address: &str,
    path: &str,
    token: Option<&str>,
    body: &Value,
    max: usize,
) -> Result<Vec<u8>, Trouble> {
    let work = async {
        let mut answer = open(state, address, path, token, body).await?.up_to(max);
        let mut all = Vec::new();
        while let Some(piece) = answer.next().await.map_err(|why| silent(address, &why))? {
            all.extend_from_slice(&piece);
        }
        if answer.status == 200 {
            return Ok(all);
        }
        let said: Value = serde_json::from_slice(&all).unwrap_or_default();
        let said = said["message"].as_str().unwrap_or_default();
        Err(Trouble::Refused(
            answer.status,
            match said {
                "" => format!("{} answered with status {}.", host(address), answer.status),
                said => said.chars().take(300).collect(),
            },
        ))
    };
    let late = || Trouble::Silent(format!("{} did not answer in time.", host(address)));
    tokio::time::timeout(CALL, work)
        .await
        .unwrap_or_else(|_| Err(late()))
}

async fn open(
    state: &AppState,
    address: &str,
    path: &str,
    token: Option<&str>,
    body: &Value,
) -> Result<egress::Arriving, Trouble> {
    let url = format!("{}{BASE}/{path}", address.trim_end_matches('/'));
    let auth = token.map(|token| format!("Bearer {token}"));
    let headers: Vec<(&str, &str)> = auth.iter().map(|auth| ("Authorization", &**auth)).collect();
    let policy = Policy::Custom {
        allow_local: state.config.brand_local,
    };
    let names = ResolverFor::feature(egress::Feature::Brand);
    let body = body.to_string();
    egress::open(&url, "", &headers, body.as_bytes(), &policy, &names)
        .await
        .map_err(|why| silent(address, &why))
}

fn host(address: &str) -> String {
    let url = url::Url::parse(address).ok();
    url.and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_else(|| address.chars().take(80).collect())
}

fn silent(address: &str, why: &EgressError) -> Trouble {
    let host = host(address);
    Trouble::Silent(match why {
        EgressError::Dns => format!("There is no website at {host}."),
        EgressError::Blocked | EgressError::NotHttps | EgressError::Host => format!(
            "{host} is not a public address with https. Start both websites with --brand-local if they are in one network."
        ),
        EgressError::Timeout => format!("{host} did not answer in time."),
        EgressError::Redirect => {
            format!("{host} leads somewhere else. Use the address it leads to.")
        }
        EgressError::Busy => crate::ai::names::BUSY.to_owned(),
        _ => format!("{host} does not answer."),
    })
}
