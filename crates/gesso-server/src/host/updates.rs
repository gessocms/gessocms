//! Whether there is a newer Gesso, and whether it closes a security hole.
//!
//! Off until an owner switches it on. Then this server asks one address for the
//! list of releases, once a day, and that is all it does: nothing is loaded or
//! installed. The request says nothing about the site or this version. Nothing
//! that the answer says is shown to anybody but numbers of versions, and no
//! address in it is followed or passed on, so a false answer can at most send
//! somebody to our own page about updating.

use crate::ai::egress::{Feature, LiveDial, ResolverFor};
use crate::auth::AuthUser;
use crate::deploy::http::{send_with, HostPolicy};
use crate::http::wire::{Res, Wire, WireBody};
use crate::http::{AppState, ClientIp};
use crate::import::migrate::releases;
use axum::extract::State;
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::roles::{Permission, Role};
use gesso_db::{audit, meta, now_ms, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{Executor, Sqlite, SqlitePool};
use std::time::Duration;

/// What is asked, and what people can put into a feed reader instead. GitHub
/// writes it for the repository that Cargo.toml names.
pub(crate) const FEED: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases.atom");
pub(crate) const HOSTS: &[&str] = &["github.com"];
/// `meta` key, there only while the check is on.
const KEY: &str = "updates";
const DAY_MS: i64 = 24 * 3_600_000;
const CLOCK_MS: i64 = 5 * 60_000;
const TIMEOUT: Duration = Duration::from_secs(20);

/// The three numbers of a version. Those with more behind them are for trying
/// out, and nobody is told about them.
type Version = [u32; 3];

fn version(text: &str) -> Option<Version> {
    let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
    let mut next = || {
        let part = parts.next()?;
        let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| part.parse().ok()).flatten()
    };
    let found = [next()?, next()?, next()?];
    parts.next().is_none().then_some(found)
}

fn written(version: Version) -> String {
    version.map(|n| n.to_string()).join(".")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Problem {
    /// Nothing is at the address.
    Missing,
    Unreachable,
    /// Something else than a list of releases answered.
    Unreadable,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Known {
    tried_at: i64,
    /// When the list was read last. The two versions are from then.
    read_at: Option<i64>,
    newest: Option<Version>,
    /// The newest one that closes a hole.
    secure: Option<Version>,
    problem: Option<Problem>,
}

/// What a person or a monitor is told.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct News {
    /// The newest version, when it is newer than the one that runs.
    pub newer: Option<String>,
    /// One that is newer than this closes a hole.
    pub security: bool,
    pub read_at: Option<i64>,
}

impl Known {
    fn news(&self, here: Version) -> News {
        let ahead = |version: Option<Version>| version.filter(|v| *v > here);
        News {
            newer: ahead(self.newest).map(written),
            security: ahead(self.secure).is_some(),
            read_at: self.read_at,
        }
    }
}

fn here() -> Version {
    // A version that is not a plain one is before the release of that name.
    let plain = gesso_core::VERSION.split(['-', '+']).next();
    plain.and_then(version).unwrap_or_default()
}

/// The setting as it is stored, and read. One that cannot be read is new.
async fn stored<'e, E>(db: E) -> Result<Option<(String, Known)>, DbError>
where
    E: Executor<'e, Database = Sqlite>,
{
    let text: Option<String> = sqlx::query_scalar("SELECT value FROM meta WHERE key = ?")
        .bind(KEY)
        .fetch_optional(db)
        .await?;
    Ok(text.map(|text| {
        let known = serde_json::from_str(&text).unwrap_or_default();
        (text, known)
    }))
}

/// `None` while the check is off.
pub(crate) async fn news<'e, E>(db: E) -> Result<Option<News>, DbError>
where
    E: Executor<'e, Database = Sqlite>,
{
    Ok(stored(db).await?.map(|(_, known)| known.news(here())))
}

/// Ask when a day is over. When it is time again.
pub(crate) async fn once(state: &AppState, now: i64) -> Result<Option<i64>, DbError> {
    let Some((text, known)) = stored(&state.pool).await? else {
        return Ok(None);
    };
    let due = known.tried_at + DAY_MS;
    // Further ahead than this, the clock has been set back since.
    if due > now && known.tried_at <= now + CLOCK_MS {
        return Ok(Some(due));
    }
    // Written before anybody is asked, so that a server which stops in between
    // and starts again does not ask each time.
    let mine = Known {
        tried_at: now,
        ..known
    };
    if let Some(mine_text) = replace(&state.pool, &text, &mine).await? {
        let state = state.clone();
        // Whoever waits for the other chores does not wait for GitHub.
        tokio::spawn(async move {
            if let Err(error) = ask(&state, mine_text, mine).await {
                tracing::error!(%error, "what the check for updates found was not stored");
            }
        });
    }
    Ok(Some(now + DAY_MS))
}

/// Store `next` if nobody has changed the setting or switched it off since.
async fn replace(pool: &SqlitePool, was: &str, next: &Known) -> Result<Option<String>, DbError> {
    let text = serde_json::to_string(next)?;
    let mut tx = gesso_db::begin_immediate(pool).await?;
    let done = sqlx::query("UPDATE meta SET value = ? WHERE key = ? AND value = ?")
        .bind(&text)
        .bind(KEY)
        .bind(was)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((done.rows_affected() == 1).then_some(text))
}

async fn ask(state: &AppState, text: String, mut known: Known) -> Result<(), DbError> {
    match list(state).await {
        Ok(list) => {
            known.problem = None;
            known.read_at = Some(now_ms());
            known.newest = list.iter().map(|(version, _)| *version).max();
            let secure = list.iter().filter(|(_, closes_a_hole)| *closes_a_hole);
            known.secure = secure.map(|(version, _)| *version).max();
        }
        Err(problem) => known.problem = Some(problem),
    }
    let news = known.news(here());
    if let Some(version) = &news.newer {
        tracing::warn!(version, security = news.security, "a newer Gesso is out");
    }
    replace(&state.pool, &text, &known).await?;
    Ok(())
}

/// The releases that are not for trying out, and whether each closes a hole.
async fn list(state: &AppState) -> Result<Vec<(Version, bool)>, Problem> {
    let stand_in = state.config.host.updates_test_url.as_deref();
    let headers = [
        ("Accept", "application/atom+xml"),
        // Not which version: that would tell who has not updated.
        ("User-Agent", "Gesso"),
    ];
    let resolver = ResolverFor::feature(Feature::Updates);
    let reply = send_with(
        stand_in.unwrap_or(FEED),
        "GET",
        &headers,
        b"",
        HostPolicy::Pin(HOSTS),
        stand_in.is_some(),
        &resolver,
        &LiveDial,
    );
    let reply = tokio::time::timeout(TIMEOUT, reply).await;
    match reply {
        Ok(Ok(reply)) if reply.status == 200 => {
            let found = releases(&reply.body).map_err(|_| Problem::Unreadable)?;
            let plain = found.into_iter();
            Ok(plain
                .filter_map(|(name, security)| Some((version(&name)?, security)))
                .collect())
        }
        Ok(Ok(reply)) if reply.status == 404 => Err(Problem::Missing),
        Ok(Ok(_)) => Err(Problem::Unreadable),
        Ok(Err(_)) | Err(_) => Err(Problem::Unreachable),
    }
}

// ------------------------------------------------------------- for the owners

pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/updates", get(show).put(save))
}

async fn view(pool: &SqlitePool, user: &AuthUser) -> Res<Json<Value>> {
    let known = stored(pool).await?.map(|(_, known)| known);
    Ok(Json(json!({
        "on": known.is_some(),
        "maySwitch": user.0.role == Role::Owner,
        "feed": FEED,
        "version": gesso_core::VERSION,
        "newest": known.as_ref().and_then(|k| k.newest).map(written),
        "problem": known.as_ref().and_then(|k| k.problem),
        "news": known.map(|k| k.news(here())),
    })))
}

async fn show(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    view(&state.pool, &user).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Wanted {
    on: bool,
}

impl WireBody for Wanted {
    const MAX_BYTES: usize = 64;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// Whoever switches it on gets the first answer right away.
async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(wanted): Wire<Wanted>,
) -> Res<Json<Value>> {
    let mut tx = user.begin(&state.pool).await?;
    let was: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM meta WHERE key = ?)")
        .bind(KEY)
        .fetch_one(&mut *tx)
        .await
        .map_err(DbError::from)?;
    if was == wanted.on {
        drop(tx);
        return view(&state.pool, &user).await;
    }
    let first = Known {
        tried_at: now_ms(),
        ..Known::default()
    };
    let text = serde_json::to_string(&first).map_err(DbError::from)?;
    meta::set(&mut *tx, KEY, wanted.on.then_some(&text)).await?;
    audit::record(
        &mut *tx,
        "updates.check",
        Some(&user.0.user_id),
        None,
        Some(&ip.to_string()),
        Some(if wanted.on { "on" } else { "off" }),
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    if wanted.on {
        ask(&state, text, first).await?;
    }
    view(&state.pool, &user).await
}
