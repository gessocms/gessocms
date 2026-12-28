//! Keys for the API: what a program of somebody may do on the site.
//!
//! Each is a row beside the connections of AI apps, see [`crate::connections`].
//! So it ends with them when its person is removed or chooses a new password,
//! and stops while it lacks a second step that the role asks for now.

use crate::connections::{is_stopped, make_room_in, Made};
use crate::own_roles::{rights_columns, Rights, RightsRow};
use crate::sessions::{Asked, SessionUser, Token};
use crate::{audit, DbError};
use gesso_core::content::new_id;
use gesso_core::scopes::Scopes;
use serde::Serialize;
use sqlx::{SqliteConnection, SqliteExecutor, SqlitePool};

/// Most keys of all people one answer lists.
const MOST_LISTED: i64 = 500;
/// Most collections a key can be limited to.
pub const MAX_COLLECTIONS: usize = 50;

/// The key behind a request, with its person as they are now.
#[derive(Debug, Clone)]
pub struct ApiKey {
    pub id: String,
    pub name: String,
    pub site_id: String,
    pub scopes: Scopes,
    /// The only ones it may touch, by id. `None` is all of them.
    pub collections: Option<Vec<String>>,
    pub last_used_at: Option<i64>,
    pub user: SessionUser,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: String,
    name: String,
    site_id: String,
    scopes: String,
    collections: Option<String>,
    last_used_at: Option<i64>,
    user_id: String,
    user_name: String,
    #[sqlx(flatten)]
    rights: RightsRow,
    strong: bool,
    policy: Option<String>,
}

macro_rules! working {
    ($what:literal) => {
        concat!(
            "SELECT c.id, c.name, c.site_id, c.scopes, c.collections_json AS collections,
                    c.last_used_at, u.id AS user_id, u.name AS user_name, c.strong, ",
            rights_columns!(),
            ", (SELECT value FROM meta WHERE key = 'two_factor_roles') AS policy
             FROM ai_connections c JOIN users u ON u.id = c.user_id
                  JOIN person_rights r ON r.user_id = u.id
             WHERE c.scopes IS NOT NULL AND (c.expires_at IS NULL OR c.expires_at > ?2) AND ",
            $what
        )
    };
}

fn to_key(row: Row) -> Option<ApiKey> {
    let rights = Rights::from(row.rights);
    let role = rights.role;
    if is_stopped(row.strong, row.policy.as_deref(), role) {
        return None;
    }
    let scopes = Scopes::read(&row.scopes);
    // One that cannot be read must not turn into all collections.
    let collections = row
        .collections
        .map(|ids| serde_json::from_str(&ids).unwrap_or_default());
    Some(ApiKey {
        user: SessionUser {
            session: Some(Token::key(row.id.clone(), scopes.clone())),
            user_id: row.user_id,
            name: row.user_name,
            role,
            design: rights.design,
            messages: rights.messages,
            own: rights.own,
            strong: row.strong,
            needs_two_factor: false,
            // A visitor from support cannot make one.
            visits_until: None,
        },
        id: row.id,
        name: row.name,
        site_id: row.site_id,
        scopes,
        collections,
        last_used_at: row.last_used_at,
    })
}

/// Hot path: one indexed query. Keys that ended or are stopped miss.
pub async fn lookup(
    pool: &SqlitePool,
    token_hash: &[u8],
    now: i64,
) -> Result<Option<ApiKey>, DbError> {
    let row: Option<Row> = sqlx::query_as(working!("c.token_hash = ?1"))
        .bind(token_hash)
        .bind(now)
        .fetch_optional(pool)
        .await?;
    Ok(row.and_then(to_key))
}

/// Who a key acts for now, asked in the transaction of a write.
pub(crate) async fn person(
    db: impl SqliteExecutor<'_>,
    id: &str,
    now: i64,
) -> Result<Option<SessionUser>, DbError> {
    let row: Option<Row> = sqlx::query_as(working!("c.id = ?1"))
        .bind(id)
        .bind(now)
        .fetch_optional(db)
        .await?;
    Ok(row.and_then(to_key).map(|key| key.user))
}

pub struct NewApiKey<'a> {
    pub site_id: &'a str,
    pub user_id: &'a str,
    pub name: &'a str,
    pub scopes: &'a Scopes,
    pub collections: Option<&'a [String]>,
    pub strong: bool,
    pub token_hash: &'a [u8],
    pub expires_at: Option<i64>,
}

/// `None` when the person has [`crate::connections::MAX_PER_PERSON`] keys and
/// apps.
pub async fn add(
    pool: &SqlitePool,
    asked: Asked<'_>,
    key: &NewApiKey<'_>,
    ip: Option<&str>,
    now: i64,
) -> Result<Option<Made>, DbError> {
    let mut tx = asked.begin(pool).await?;
    if !make_room_in(&mut tx, key.user_id, now).await? {
        return Ok(None);
    }
    let id = new_id();
    let collections = key.collections.map(serde_json::to_string).transpose()?;
    // The level says nothing here: `/mcp` does not take these.
    sqlx::query(
        "INSERT INTO ai_connections (id, site_id, user_id, kind, name, level, strong, token_hash,
           expires_at, created_at, scopes, collections_json)
         VALUES (?, ?, ?, 'key', ?, 'look', ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(key.site_id)
    .bind(key.user_id)
    .bind(key.name)
    .bind(key.strong)
    .bind(key.token_hash)
    .bind(key.expires_at)
    .bind(now)
    .bind(key.scopes.text())
    .bind(collections)
    .execute(&mut *tx)
    .await?;
    let mut detail = format!("{}: {}", key.name, key.scopes.text());
    if let Some(ids) = key.collections {
        let some = audit::counted(ids.len(), "collection");
        detail.push_str(&format!(" ({some} only)"));
    }
    let actor = Some(key.user_id);
    audit::record(
        &mut *tx,
        "api_key.create",
        actor,
        Some(&id),
        ip,
        Some(&detail),
    )
    .await?;
    tx.commit().await?;
    Ok(Some(Made {
        id,
        user_id: key.user_id.to_owned(),
        name: key.name.to_owned(),
        client_id: String::new(),
        host: String::new(),
        level: "look".to_owned(),
    }))
}

/// One line of the list.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub person: String,
    pub mine: bool,
    /// What it was given. The person may have less by now.
    pub scopes: Vec<gesso_core::scopes::Scope>,
    /// Of those, what their person may not do any more.
    pub without: Vec<gesso_core::scopes::Scope>,
    /// Names of the only collections it may touch. One that was deleted is
    /// left out.
    pub collections: Option<Vec<String>>,
    pub created_at: i64,
    pub last_used_at: Option<i64>,
    pub ends_at: Option<i64>,
    /// It does not work until its person confirms it with a second step.
    pub stopped: bool,
}

#[derive(sqlx::FromRow)]
struct ListedRow {
    id: String,
    name: String,
    person: String,
    user_id: String,
    #[sqlx(flatten)]
    rights: RightsRow,
    strong: bool,
    policy: Option<String>,
    scopes: String,
    collections: Option<String>,
    created_at: i64,
    last_used_at: Option<i64>,
    ends_at: Option<i64>,
}

/// The keys of one person, or with `everybody` those of all, their own first.
/// Those that ended a short time ago are among them, to say so.
pub async fn list(pool: &SqlitePool, me: &str, everybody: bool) -> Result<Vec<Listed>, DbError> {
    let rows: Vec<ListedRow> = sqlx::query_as(concat!(
        "SELECT c.id, c.name, coalesce(u.display_name, u.name) AS person, c.user_id, ",
        rights_columns!(),
        ", c.strong, c.scopes, c.created_at, c.last_used_at,
                (SELECT value FROM meta WHERE key = 'two_factor_roles') AS policy,
                iif(c.collections_json IS NULL, NULL,
                    (SELECT json_group_array(k.name) FROM json_each(c.collections_json) j
                     JOIN collections k ON k.id = j.value)) AS collections,
                c.expires_at AS ends_at
         FROM ai_connections c JOIN users u ON u.id = c.user_id
              JOIN person_rights r ON r.user_id = u.id
         WHERE c.scopes IS NOT NULL AND (?2 OR c.user_id = ?1)
         ORDER BY c.user_id <> ?1, c.created_at DESC, c.id DESC LIMIT ?3"
    ))
    .bind(me)
    .bind(everybody)
    .bind(MOST_LISTED)
    .fetch_all(pool)
    .await?;
    let line = |row: ListedRow| {
        let person = Rights::from(row.rights);
        let scopes = Scopes::read(&row.scopes);
        let lost = |scope: &gesso_core::scopes::Scope| {
            scope.needs().is_some_and(|needed| !person.can(needed))
        };
        Listed {
            mine: row.user_id == me,
            stopped: is_stopped(row.strong, row.policy.as_deref(), person.role),
            without: scopes.iter().filter(lost).collect(),
            scopes: scopes.iter().collect(),
            collections: (row.collections).map(|c| serde_json::from_str(&c).unwrap_or_default()),
            id: row.id,
            name: row.name,
            person: row.person,
            created_at: row.created_at,
            last_used_at: row.last_used_at,
            ends_at: row.ends_at,
        }
    };
    Ok(rows.into_iter().map(line).collect())
}

/// A call that somebody named, so that it happens once.
pub struct Call<'a> {
    pub key: &'a str,
    pub name: &'a str,
    pub request_hash: &'a [u8],
}

/// How long the answer to a named call is kept.
const KEPT_FOR: i64 = 24 * 60 * 60 * 1000;
/// Most named calls of one key at a time. The oldest go first.
const MOST_CALLS: i64 = 10_000;
/// Most bytes of answers that are kept for one key. The oldest go first. That
/// the call was carried out is still known.
const MOST_KEPT: i64 = 4 * 1024 * 1024;
/// Rows that go in one transaction.
const AT_ONCE: i64 = 1000;

/// What is known about a named call.
#[derive(Debug, PartialEq, Eq)]
pub enum Before {
    /// Nothing. It is noted now, and the caller carries it out.
    New,
    /// It was carried out. The answer is missing when it was too long.
    Done(u16, Option<String>),
    /// Somebody began it at that time, and there is no answer.
    Begun(i64),
    /// The same name stood for something else.
    Other,
}

impl Call<'_> {
    pub async fn begin(&self, pool: &SqlitePool, now: i64) -> Result<Before, DbError> {
        let mut tx = crate::begin_immediate(pool).await?;
        type Kept = (Vec<u8>, i64, Option<i64>, Option<String>);
        let found: Option<Kept> = sqlx::query_as(
            "SELECT request_hash, created_at, status, answer FROM api_calls
             WHERE connection_id = ? AND name = ? AND created_at > ?",
        )
        .bind(self.key)
        .bind(self.name)
        .bind(now - KEPT_FOR)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some((hash, at, status, answer)) = found {
            return Ok(match status {
                _ if hash != self.request_hash => Before::Other,
                Some(status) => Before::Done(u16::try_from(status).unwrap_or(500), answer),
                None => Before::Begun(at),
            });
        }
        self.tidy(&mut tx, now).await?;
        sqlx::query(
            "INSERT INTO api_calls (connection_id, name, request_hash, created_at)
             VALUES (?, ?, ?, ?)",
        )
        .bind(self.key)
        .bind(self.name)
        .bind(self.request_hash)
        .bind(now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Before::New)
    }

    async fn tidy(&self, conn: &mut SqliteConnection, now: i64) -> Result<(), DbError> {
        sqlx::query("DELETE FROM api_calls WHERE created_at <= ?")
            .bind(now - KEPT_FOR)
            .execute(&mut *conn)
            .await?;
        sqlx::query(
            "DELETE FROM api_calls WHERE connection_id = ?1 AND name IN
               (SELECT name FROM api_calls WHERE connection_id = ?1
                ORDER BY created_at DESC, name LIMIT -1 OFFSET ?2)",
        )
        .bind(self.key)
        .bind(MOST_CALLS - 1)
        .execute(&mut *conn)
        .await?;
        sqlx::query(
            "UPDATE api_calls SET answer = NULL WHERE connection_id = ?1 AND name IN
               (SELECT name FROM
                  (SELECT name, sum(octet_length(answer)) OVER
                       (ORDER BY created_at DESC, name ROWS UNBOUNDED PRECEDING) AS kept
                   FROM api_calls WHERE connection_id = ?1 AND answer IS NOT NULL)
                WHERE kept > ?2)",
        )
        .bind(self.key)
        .bind(MOST_KEPT)
        .execute(conn)
        .await?;
        Ok(())
    }

    /// Keep the answer.
    pub async fn done(
        &self,
        pool: &SqlitePool,
        status: u16,
        answer: Option<&str>,
    ) -> Result<(), DbError> {
        sqlx::query(
            "UPDATE api_calls SET status = ?, answer = ? WHERE connection_id = ? AND name = ?",
        )
        .bind(status)
        .bind(answer)
        .bind(self.key)
        .bind(self.name)
        .execute(&mut *crate::turn(pool).await?)
        .await?;
        Ok(())
    }

    /// It was refused and changed nothing, so it can be tried again.
    pub async fn forget(&self, pool: &SqlitePool) -> Result<(), DbError> {
        sqlx::query("DELETE FROM api_calls WHERE connection_id = ? AND name = ?")
            .bind(self.key)
            .bind(self.name)
            .execute(&mut *crate::turn(pool).await?)
            .await?;
        Ok(())
    }
}

/// Forget calls that are older than a day, some at a time. False when none was.
pub async fn forget_old_in(conn: &mut SqliteConnection, now: i64) -> Result<bool, DbError> {
    let gone = sqlx::query(
        "DELETE FROM api_calls WHERE (connection_id, name) IN
           (SELECT connection_id, name FROM api_calls WHERE created_at <= ? LIMIT ?)",
    )
    .bind(now - KEPT_FOR)
    .bind(AT_ONCE)
    .execute(conn)
    .await?;
    Ok(gone.rows_affected() > 0)
}

/// Whether any call is known, and whether one of them is older than a day.
pub async fn known_calls(pool: &SqlitePool, now: i64) -> Result<(bool, bool), DbError> {
    let oldest: Option<i64> = sqlx::query_scalar("SELECT min(created_at) FROM api_calls")
        .fetch_one(pool)
        .await?;
    let old = oldest.is_some_and(|at| at <= now - KEPT_FOR);
    Ok((oldest.is_some(), old))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::{self, Apps};
    use crate::sessions;
    use gesso_core::roles::Permission;
    use gesso_core::scopes::Scope;

    const HASH: [u8; 32] = [7; 32];

    async fn pool() -> SqlitePool {
        let pool = crate::test_pool().await;
        for sql in [
            "INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', 's.test', 0)",
            "INSERT INTO users (id, name, role, may_design, created_at) VALUES ('u', 'Uma', 'editor', 1, 0)",
        ] {
            sqlx::query(sql).execute(&pool).await.unwrap();
        }
        pool
    }

    async fn made(pool: &SqlitePool, scopes: &[Scope], ends: Option<i64>) -> String {
        let new = NewApiKey {
            site_id: "s",
            user_id: "u",
            name: "Build",
            scopes: &Scopes::new(scopes.iter().copied()),
            collections: None,
            strong: false,
            token_hash: &HASH,
            expires_at: ends,
        };
        let made = add(pool, Asked::Here, &new, None, 1).await.unwrap();
        made.unwrap().id
    }

    #[tokio::test]
    async fn a_key_gives_the_part_of_its_person_that_was_chosen() {
        let pool = pool().await;
        let id = made(&pool, &[Scope::ContentWrite], None).await;
        let key = lookup(&pool, &HASH, 5).await.unwrap().unwrap();
        assert_eq!((key.id.as_str(), key.user.key_id()), (&*id, Some(&*id)));
        assert!(key.user.can(Permission::Edit) && key.user.access().can(Permission::Publish));
        assert!(!key.user.can(Permission::Publish));
        Asked::By(&key.user).check(&pool).await.unwrap();

        // The person can do less now. What came in before that is refused.
        let less = "UPDATE users SET role = 'viewer'";
        sqlx::query(less).execute(&pool).await.unwrap();
        let refused = Asked::By(&key.user).check(&pool).await.unwrap_err();
        assert!(matches!(refused, DbError::SessionChanged));
        let key = lookup(&pool, &HASH, 5).await.unwrap().unwrap();
        assert!(!key.user.can(Permission::Edit));
        let listed = list(&pool, "u", false).await.unwrap();
        assert_eq!(listed[0].without, [Scope::ContentWrite]);
    }

    #[tokio::test]
    async fn it_ends_with_time_with_its_person_and_with_a_new_password() {
        let pool = pool().await;
        made(&pool, &[Scope::ContentRead], Some(100)).await;
        assert!(lookup(&pool, &HASH, 99).await.unwrap().is_some());
        assert!(lookup(&pool, &HASH, 100).await.unwrap().is_none());
        let key = lookup(&pool, &HASH, 99).await.unwrap().unwrap();
        let refused = Asked::By(&key.user).check(&pool).await.unwrap_err();
        assert!(matches!(refused, DbError::SessionEnded));

        sessions::revoke_others(&pool, Asked::Here, "u", &[1; 32], Apps::End(None))
            .await
            .unwrap();
        assert!(lookup(&pool, &HASH, 99).await.unwrap().is_none());
        let log = audit::recent(&pool, 5).await.unwrap();
        let events: Vec<&str> = log.iter().map(|row| row.event.as_str()).collect();
        assert_eq!(events, ["api_key.end", "api_key.create"]);
        assert_eq!(log[1].detail.as_deref(), Some("Build: content:read"));
    }

    #[tokio::test]
    async fn it_waits_for_the_second_step_that_a_role_needs() {
        let pool = pool().await;
        made(&pool, &[Scope::ContentRead], None).await;
        let editors = [gesso_core::roles::Role::Editor];
        crate::two_factor::set_required_roles(&pool, Asked::Here, &editors)
            .await
            .unwrap();
        assert!(lookup(&pool, &HASH, 5).await.unwrap().is_none());
        assert!(list(&pool, "u", false).await.unwrap()[0].stopped);
    }

    #[tokio::test]
    async fn it_is_not_a_key_for_ai_apps() {
        let pool = pool().await;
        made(&pool, &[Scope::ContentRead], None).await;
        assert!(connections::lookup(&pool, &HASH, 5)
            .await
            .unwrap()
            .is_none());
        assert!(connections::of_person(&pool, "u", 5)
            .await
            .unwrap()
            .is_empty());
        let mut conn = pool.acquire().await.unwrap();
        let notices = connections::notices(&mut conn, "u").await.unwrap();
        assert_eq!(notices[0].kind, "api");
    }

    #[tokio::test]
    async fn a_named_call_happens_once_and_is_forgotten_after_a_day() {
        let pool = pool().await;
        let key = made(&pool, &[Scope::ContentWrite], None).await;
        let call = Call {
            key: &key,
            name: "one",
            request_hash: &[1],
        };
        assert_eq!(call.begin(&pool, 10).await.unwrap(), Before::New);
        assert_eq!(call.begin(&pool, 11).await.unwrap(), Before::Begun(10));
        call.done(&pool, 201, Some("{}")).await.unwrap();
        let done = Before::Done(201, Some("{}".into()));
        assert_eq!(call.begin(&pool, 12).await.unwrap(), done);
        let other = Call {
            request_hash: &[2],
            ..call
        };
        assert_eq!(other.begin(&pool, 13).await.unwrap(), Before::Other);
        assert_eq!(
            other.begin(&pool, 10 + KEPT_FOR).await.unwrap(),
            Before::New
        );
        other.forget(&pool).await.unwrap();
        let left: i64 = sqlx::query_scalar("SELECT count(*) FROM api_calls")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(left, 0);
    }

    #[tokio::test]
    async fn answers_are_kept_up_to_a_size_and_the_calls_are_still_known() {
        let pool = pool().await;
        let key = made(&pool, &[Scope::ContentWrite], None).await;
        let names: Vec<String> = (0..12).map(|n| format!("call {n}")).collect();
        let call = |name| Call {
            key: &key,
            name,
            request_hash: &[1],
        };
        let half = "é".repeat(256 * 1024);
        for (at, name) in names.iter().enumerate() {
            let begun = call(name).begin(&pool, 10 + at as i64).await.unwrap();
            assert_eq!(begun, Before::New);
            call(name).done(&pool, 200, Some(&half)).await.unwrap();
        }
        let kept: i64 = sqlx::query_scalar("SELECT sum(octet_length(answer)) FROM api_calls")
            .fetch_one(&pool)
            .await
            .unwrap();
        // The last one came after the look at what is there.
        assert_eq!(kept, MOST_KEPT + half.len() as i64);
        let first = call(&names[0]).begin(&pool, 30).await.unwrap();
        assert_eq!(first, Before::Done(200, None));
        let last = call(&names[11]).begin(&pool, 30).await.unwrap();
        assert_eq!(last, Before::Done(200, Some(half)));
    }

    #[tokio::test]
    async fn the_log_names_the_key_beside_its_person() {
        let pool = pool().await;
        let edit = || async {
            let mut conn = pool.acquire().await.unwrap();
            audit::record_edit(&mut conn, Some("u"), "p", None)
                .await
                .unwrap();
        };
        edit().await;
        audit::through("Build", edit()).await;
        audit::through("Build", edit()).await;
        let log = audit::recent(&pool, 5).await.unwrap();
        let rows: Vec<_> = log
            .iter()
            .map(|row| (row.via.as_deref(), row.edits))
            .collect();
        assert_eq!(rows, [(Some("Build"), 2), (None, 1)]);
    }
}
