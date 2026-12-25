//! The programs of add-ons: which of them may run, for what, and how that went.

use super::{get_in, list_in, Installed};
use crate::{now_ms, DbError};
use gesso_render::addon::{problem_with, Addon, Program, Use};
use serde_json::{Map, Value};
use sqlx::SqliteConnection;
use std::collections::BTreeSet;

/// What an owner decided about the program of an add-on, and how it did.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    pub is_on: bool,
    /// Also what this version of the add-on does not ask for.
    pub allowed: BTreeSet<Use>,
    pub settings: Map<String, Value>,
    pub decided_by: Option<String>,
    pub next_run: Option<i64>,
    pub last_run: Option<i64>,
    pub problem: Option<String>,
    pub problem_at: Option<i64>,
}

/// One that is on.
#[derive(Debug, Clone)]
pub struct Active {
    pub installed: Installed,
    pub state: State,
}

impl Active {
    fn program(&self) -> Option<&Program> {
        self.installed.addon.program.as_ref()
    }

    /// Whether it asks for this and was allowed it.
    #[must_use]
    pub fn may(&self, what: Use) -> bool {
        let asks = |program: &Program| program.uses.contains(&what);
        self.program().is_some_and(asks) && self.state.allowed.contains(&what)
    }

    /// Every setting it has: what somebody chose where that still fits, and
    /// what it starts with elsewhere.
    #[must_use]
    pub fn settings(&self) -> Map<String, Value> {
        let all = self.program().map(|program| &program.settings);
        let chosen = &self.state.settings;
        let one = |setting: &gesso_render::addon::Setting| {
            let value = setting.of(chosen.get(&setting.id)).clone();
            (setting.id.clone(), value)
        };
        all.into_iter().flatten().map(one).collect()
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    is_on: bool,
    allowed: String,
    settings: String,
    decided_by: Option<String>,
    next_run: Option<i64>,
    last_run: Option<i64>,
    problem: Option<String>,
    problem_at: Option<i64>,
}

pub async fn state_in(
    conn: &mut SqliteConnection,
    site: &str,
    addon: &str,
) -> Result<State, DbError> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT is_on, allowed, settings, decided_by, next_run, last_run, problem, problem_at
         FROM addon_programs WHERE site_id = ? AND addon_id = ?",
    )
    .bind(site)
    .bind(addon)
    .fetch_optional(conn)
    .await?;
    let Some(row) = row else {
        return Ok(State::default());
    };
    let allowed: Vec<String> = serde_json::from_str(&row.allowed).unwrap_or_default();
    Ok(State {
        is_on: row.is_on,
        allowed: allowed.iter().filter_map(|name| Use::parse(name)).collect(),
        settings: serde_json::from_str(&row.settings).unwrap_or_default(),
        decided_by: row.decided_by,
        next_run: row.next_run,
        last_run: row.last_run,
        problem: row.problem,
        problem_at: row.problem_at,
    })
}

/// Those that are on, by the ids of their add-ons. Nothing but one short
/// question for a site without any.
pub async fn active_in(conn: &mut SqliteConnection, site: &str) -> Result<Vec<Active>, DbError> {
    let any: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM addon_programs WHERE site_id = ? AND is_on = 1)",
    )
    .bind(site)
    .fetch_one(&mut *conn)
    .await?;
    let mut out = Vec::new();
    if !any {
        return Ok(out);
    }
    for installed in list_in(conn, site).await? {
        if installed.addon.program.is_none() {
            continue;
        }
        let state = state_in(conn, site, &installed.addon.id).await?;
        if state.is_on {
            out.push(Active { installed, state });
        }
    }
    Ok(out)
}

/// Turn a program on or off, with what it may do and its settings.
pub async fn set_in(
    conn: &mut SqliteConnection,
    site: &str,
    addon: &Addon,
    is_on: bool,
    allowed: &BTreeSet<Use>,
    settings: &Map<String, Value>,
    by: Option<&str>,
) -> Result<State, DbError> {
    let program = addon.program.as_ref().ok_or(DbError::NotFound)?;
    if let Some(what) = allowed.iter().find(|what| !program.uses.contains(what)) {
        return Err(DbError::Refused {
            field: "allowed",
            message: format!("This add-on does not ask for \"{}\".", what.as_str()),
        });
    }
    let before = state_in(conn, site, &addon.id).await?;
    if let Some(message) = problem_with(&program.settings, settings, &before.settings) {
        return Err(DbError::Refused {
            field: "settings",
            message,
        });
    }
    let runs = is_on && allowed.contains(&Use::Schedule);
    let every = program.every.filter(|_| runs);
    // Turning it on again does not make it run more often.
    let next = every.map(|every| {
        let last = before.last_run.map(|last| last + every.milliseconds());
        last.unwrap_or_default().max(now_ms())
    });
    let names: Vec<&str> = allowed.iter().map(|what| what.as_str()).collect();
    sqlx::query(
        "INSERT INTO addon_programs (site_id, addon_id, is_on, allowed, settings, decided_by, next_run)
         VALUES (?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT DO UPDATE SET is_on = excluded.is_on, allowed = excluded.allowed,
           settings = excluded.settings, decided_by = excluded.decided_by, next_run = excluded.next_run,
           problem = NULL, problem_at = NULL",
    )
    .bind(site)
    .bind(&addon.id)
    .bind(is_on)
    .bind(serde_json::to_string(&names)?)
    .bind(serde_json::to_string(settings)?)
    .bind(by)
    .bind(next)
    .execute(&mut *conn)
    .await?;
    state_in(conn, site, &addon.id).await
}

/// After another version of an add-on came into use: what was allowed stays
/// allowed, and nothing new is.
pub(super) async fn moved_in(
    conn: &mut SqliteConnection,
    site: &str,
    addon: &Addon,
) -> Result<(), DbError> {
    let state = state_in(conn, site, &addon.id).await?;
    let program = addon.program.as_ref();
    let runs = state.is_on && state.allowed.contains(&Use::Schedule);
    let every = program.and_then(|program| program.every).filter(|_| runs);
    let next = every.map(|_| state.next_run.unwrap_or_else(now_ms));
    sqlx::query(
        "UPDATE addon_programs SET is_on = is_on AND ?, next_run = ?, problem = NULL, problem_at = NULL
         WHERE site_id = ? AND addon_id = ?",
    )
    .bind(program.is_some())
    .bind(next)
    .bind(site)
    .bind(&addon.id)
    .execute(conn)
    .await?;
    Ok(())
}

/// How it went, for the screen of add-ons. `None` once it works. Writes only if
/// that is news.
pub async fn went_in(
    conn: &mut SqliteConnection,
    site: &str,
    addon: &str,
    problem: Option<&str>,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE addon_programs SET problem = ?1, problem_at = iif(?1 IS NULL, NULL, ?2)
         WHERE site_id = ?3 AND addon_id = ?4 AND problem IS NOT ?1",
    )
    .bind(problem)
    .bind(now_ms())
    .bind(site)
    .bind(addon)
    .execute(conn)
    .await?;
    Ok(())
}

/// When the next one runs by itself. `None` while none does.
pub async fn next_run(conn: &mut SqliteConnection) -> Result<Option<i64>, DbError> {
    let next =
        sqlx::query_scalar("SELECT min(next_run) FROM addon_programs WHERE next_run IS NOT NULL");
    Ok(next.fetch_one(conn).await?)
}

/// Take the turn of one that is due, so that it runs once however it ends.
/// Answers with its site and its add-on.
pub async fn take_due(
    conn: &mut SqliteConnection,
    now: i64,
) -> Result<Option<(String, String)>, DbError> {
    let due: Option<(String, String)> = sqlx::query_as(
        "SELECT site_id, addon_id FROM addon_programs
         WHERE next_run IS NOT NULL AND next_run <= ? ORDER BY next_run LIMIT 1",
    )
    .bind(now)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((site, addon)) = due else {
        return Ok(None);
    };
    let installed = get_in(conn, &site, &addon).await?;
    let every = installed.and_then(|one| one.addon.program.as_ref()?.every);
    let next = every.map(|every| now + every.milliseconds());
    sqlx::query(
        "UPDATE addon_programs SET next_run = ?, last_run = ? WHERE site_id = ? AND addon_id = ?",
    )
    .bind(next)
    .bind(now)
    .bind(&site)
    .bind(&addon)
    .execute(conn)
    .await?;
    Ok(Some((site, addon)))
}
