//! One AI key for a team. An owner shares it with chosen roles, off until they
//! turn it on, with a limit of questions for each person and for everybody. A
//! person's own key comes first and has nothing to do with this one.
//!
//! The key is an opaque blob here, as in [`crate::ai`].

use crate::ai::{Credential, Use};
use crate::own_roles::OwnRole;
use crate::sessions::{Asked, SessionUser};
use crate::users::Audit;
use crate::{audit, now_ms, DbError};
use gesso_core::roles::Role;
use serde::Serialize;
use sqlx::{FromRow, SqliteConnection, SqlitePool};

/// Months of use that are kept.
const MONTHS: i64 = 12;
/// Most questions a month that a limit can allow.
pub const MOST: i64 = 1_000_000;

/// Who may use the key, and how much.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Terms {
    pub on: bool,
    /// Names of the roles that every site has, and ids of its own ones.
    pub roles: Vec<String>,
    /// Questions a month, for one person and for everybody together.
    pub each: i64,
    pub all: i64,
}

#[derive(Debug)]
pub struct Team {
    pub key: Credential,
    pub terms: Terms,
}

impl Team {
    /// Whether somebody with this role may use it.
    pub fn is_open_for(&self, role: Role, own: Option<&OwnRole>) -> bool {
        let name = match (role, own) {
            (Role::Custom, Some(own)) => own.id.as_str(),
            (Role::Custom, None) => return false,
            _ => role.as_str(),
        };
        self.terms.on && self.terms.roles.iter().any(|open| open == name)
    }
}

#[derive(FromRow)]
struct Row {
    provider: String,
    model: String,
    base_url: Option<String>,
    nonce: Option<Vec<u8>>,
    ciphertext: Option<Vec<u8>>,
    hint: String,
    is_on: bool,
    roles: String,
    each_month: i64,
    all_month: i64,
}

pub async fn get(pool: &SqlitePool) -> Result<Option<Team>, DbError> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT provider, model, base_url, nonce, ciphertext, hint, is_on, roles,
                each_month, all_month
         FROM ai_team",
    )
    .fetch_optional(pool)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some(Team {
        terms: Terms {
            on: row.is_on,
            roles: serde_json::from_str(&row.roles)?,
            each: row.each_month,
            all: row.all_month,
        },
        key: Credential {
            provider: row.provider,
            model: row.model,
            base_url: row.base_url,
            nonce: row.nonce,
            ciphertext: row.ciphertext,
            hint: row.hint,
        },
    }))
}

/// The key of the team, for somebody who may use it.
pub async fn open_for(pool: &SqlitePool, user: &SessionUser) -> Result<Option<Team>, DbError> {
    let team = get(pool).await?;
    Ok(team.filter(|team| team.is_open_for(user.role, user.own.as_ref())))
}

fn refused(field: &'static str, message: &str) -> DbError {
    DbError::Refused {
        field,
        message: message.to_owned(),
    }
}

/// Only roles that are there. Returns what the audit log calls them.
async fn check_in(conn: &mut SqliteConnection, terms: &mut Terms) -> Result<String, DbError> {
    for limit in [terms.each, terms.all] {
        if !(1..=MOST).contains(&limit) {
            return Err(refused("limits", "Choose limits between 1 and 1000000."));
        }
    }
    if terms.each > terms.all {
        return Err(refused(
            "limits",
            "The limit for one person cannot be higher than the one for everybody.",
        ));
    }
    let own: Vec<(String, String)> = sqlx::query_as("SELECT id, name FROM roles")
        .fetch_all(conn)
        .await?;
    let name = |id: &String| match Role::ALL.into_iter().find(|role| role.as_str() == id) {
        Some(role) => Some(role.as_str().to_owned()),
        None => own.iter().find(|own| own.0 == *id).map(|own| own.1.clone()),
    };
    // One that was deleted meanwhile is no reason to refuse the rest.
    terms.roles.retain(|id| name(id).is_some());
    terms.roles.sort_unstable();
    terms.roles.dedup();
    if terms.on && terms.roles.is_empty() {
        return Err(refused("roles", "Choose who may use the key."));
    }
    let names: Vec<String> = terms.roles.iter().filter_map(name).collect();
    Ok(names.join(", "))
}

/// Store the key with who may use it. Only owners get this far.
pub async fn save(
    pool: &SqlitePool,
    asked: Asked<'_>,
    team: &mut Team,
    by: Audit<'_>,
) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    let names = check_in(&mut tx, &mut team.terms).await?;
    let Team { key, terms } = team;
    sqlx::query(
        "INSERT OR REPLACE INTO ai_team (id, provider, model, base_url, nonce, ciphertext, hint,
             is_on, roles, each_month, all_month, updated_at)
         VALUES (1, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&key.provider)
    .bind(&key.model)
    .bind(&key.base_url)
    .bind(&key.nonce)
    .bind(&key.ciphertext)
    .bind(&key.hint)
    .bind(terms.on)
    .bind(serde_json::to_string(&terms.roles)?)
    .bind(terms.each)
    .bind(terms.all)
    .bind(now_ms())
    .execute(&mut *tx)
    .await?;
    let detail = match terms.on {
        true => format!(
            "{}, on for {names}, {} questions a month each and {} for all",
            key.provider, terms.each, terms.all
        ),
        false => format!("{}, off", key.provider),
    };
    audit::record(
        &mut *tx,
        "ai_team_save",
        by.actor,
        None,
        by.ip,
        Some(&detail),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Forget the key. What was used of it stays counted.
pub async fn remove(pool: &SqlitePool, asked: Asked<'_>, by: Audit<'_>) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    let gone = sqlx::query("DELETE FROM ai_team").execute(&mut *tx).await?;
    if gone.rows_affected() > 0 {
        audit::record(&mut *tx, "ai_team_delete", by.actor, None, by.ip, None).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Which limit is used up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Full {
    Each,
    All,
}

/// Take one question from the limits before it is asked, so that several at
/// once cannot go past them.
pub async fn take_in(
    conn: &mut SqliteConnection,
    user_id: &str,
    terms: &Terms,
) -> Result<Option<Full>, DbError> {
    let (own, all): (i64, i64) = sqlx::query_as(
        "SELECT coalesce(sum(iif(user_id = ?, asked, 0)), 0), coalesce(sum(asked), 0)
         FROM ai_team_use WHERE month = strftime('%Y-%m', 'now')",
    )
    .bind(user_id)
    .fetch_one(&mut *conn)
    .await?;
    if own >= terms.each {
        return Ok(Some(Full::Each));
    }
    if all >= terms.all {
        return Ok(Some(Full::All));
    }
    let one = Use {
        asked: 1,
        ..Use::default()
    };
    use_in(conn, user_id, one).await?;
    Ok(None)
}

/// Add to what a person used of it this month, and say what it is now.
pub async fn use_in(conn: &mut SqliteConnection, user_id: &str, add: Use) -> Result<Use, DbError> {
    let (asked, read, written) = sqlx::query_as(
        "INSERT INTO ai_team_use (month, user_id, asked, read, written)
         VALUES (strftime('%Y-%m', 'now'), ?, max(?, 0), ?, ?)
         ON CONFLICT (month, user_id) DO UPDATE SET
             asked = max(asked + ?2, 0), read = read + ?3, written = written + ?4
         RETURNING asked, read, written",
    )
    .bind(user_id)
    .bind(add.asked)
    .bind(add.read)
    .bind(add.written)
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query(
        "DELETE FROM ai_team_use WHERE month NOT IN (
             SELECT DISTINCT month FROM ai_team_use ORDER BY month DESC LIMIT ?)",
    )
    .bind(MONTHS)
    .execute(conn)
    .await?;
    Ok(Use {
        asked,
        read,
        written,
    })
}

/// What one person used of it this month.
#[derive(Debug, PartialEq, Eq, Serialize, FromRow)]
pub struct Share {
    pub id: String,
    /// `None` for somebody who left.
    pub name: Option<String>,
    pub asked: i64,
    pub read: i64,
    pub written: i64,
}

/// Everybody who used it this month, whoever asked the most first.
pub async fn shares(pool: &SqlitePool) -> Result<Vec<Share>, DbError> {
    Ok(sqlx::query_as(
        "SELECT t.user_id AS id, coalesce(u.display_name, u.name) AS name, t.asked, t.read, t.written
         FROM ai_team_use t LEFT JOIN users u ON u.id = t.user_id
         WHERE t.month = strftime('%Y-%m', 'now') AND t.asked > 0
         ORDER BY t.asked DESC, t.user_id",
    )
    .fetch_all(pool)
    .await?)
}

/// How much one person used of it this month.
pub async fn asked(pool: &SqlitePool, user_id: &str) -> Result<i64, DbError> {
    let found: Option<i64> = sqlx::query_scalar(
        "SELECT asked FROM ai_team_use WHERE user_id = ? AND month = strftime('%Y-%m', 'now')",
    )
    .bind(user_id)
    .fetch_optional(pool)
    .await?;
    Ok(found.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_pool;
    use gesso_core::reach::Reach;
    use gesso_core::roles::Permissions;

    fn team(on: bool, roles: &[&str]) -> Team {
        Team {
            key: Credential {
                provider: "openai".into(),
                model: "m".into(),
                base_url: None,
                nonce: Some(vec![1]),
                ciphertext: Some(vec![2]),
                hint: "1234".into(),
            },
            terms: Terms {
                on,
                roles: roles.iter().map(|role| (*role).to_owned()).collect(),
                each: 2,
                all: 3,
            },
        }
    }

    #[tokio::test]
    async fn the_limits_hold_for_each_and_for_all() {
        let pool = test_pool().await;
        let mut conn = pool.acquire().await.unwrap();
        let terms = team(true, &["editor"]).terms;
        for (person, full) in [
            ("a", None),
            ("a", None),
            ("a", Some(Full::Each)),
            ("b", None),
            ("b", Some(Full::All)),
        ] {
            assert_eq!(take_in(&mut conn, person, &terms).await.unwrap(), full);
        }
        // One that never reached the provider is given back.
        let back = Use {
            asked: -1,
            read: 0,
            written: 0,
        };
        assert_eq!(use_in(&mut conn, "b", back).await.unwrap().asked, 0);
        assert_eq!(take_in(&mut conn, "b", &terms).await.unwrap(), None);
        // Another month begins with nothing.
        sqlx::query("UPDATE ai_team_use SET month = '2001-01'")
            .execute(&mut *conn)
            .await
            .unwrap();
        assert_eq!(take_in(&mut conn, "a", &terms).await.unwrap(), None);
    }

    #[test]
    fn it_is_for_chosen_roles_while_it_is_on() {
        let on = team(true, &["editor", "r1"]);
        let own = |id: &str| OwnRole {
            id: id.into(),
            name: String::new(),
            holds: Permissions::default(),
            reach: Reach::Everywhere,
        };
        assert!(on.is_open_for(Role::Editor, None) && !on.is_open_for(Role::Owner, None));
        assert!(on.is_open_for(Role::Custom, Some(&own("r1"))));
        assert!(!on.is_open_for(Role::Custom, Some(&own("r2"))));
        assert!(!on.is_open_for(Role::Custom, None));
        assert!(!team(false, &["editor"]).is_open_for(Role::Editor, None));
    }

    #[tokio::test]
    async fn what_makes_no_sense_is_not_stored() {
        let pool = test_pool().await;
        let mut conn = pool.acquire().await.unwrap();
        for (on, roles, each, all, fine) in [
            (true, &["editor"][..], 1, 1, true),
            (true, &[], 1, 1, false),
            (true, &["gone"], 1, 1, false),
            (false, &[], 1, 1, true),
            (false, &[], 0, 1, false),
            (false, &[], 2, 1, false),
            (false, &[], 1, MOST + 1, false),
        ] {
            let mut terms = team(on, roles).terms;
            (terms.each, terms.all) = (each, all);
            let said = check_in(&mut conn, &mut terms).await;
            assert_eq!(said.is_ok(), fine, "{roles:?} {each} {all}");
        }
    }
}
