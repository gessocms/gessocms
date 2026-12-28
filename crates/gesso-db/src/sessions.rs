//! Sessions and single-use WebAuthn challenges.
//!
//! Callers pass SHA-256 hashes; plaintext tokens never reach the database.

use crate::connections::Apps;
use crate::lifetimes::Lifetimes;
use crate::own_roles::{self, OwnRole, Rights};
use crate::users::parse_role;
use crate::{api_keys, audit, DbError};
use gesso_core::reach::Reach;
use gesso_core::roles::{Access, Permission, Role};
use gesso_core::scopes::Scopes;
use sqlx::SqlitePool;

/// What finds a session again. Nothing prints it.
#[derive(Clone, PartialEq, Eq)]
pub struct Token(Way);

#[derive(Clone, PartialEq, Eq)]
enum Way {
    /// The hash of a cookie.
    Cookie(Vec<u8>),
    /// A key for the API, by its id, and how far it goes.
    Key(String, Scopes),
}

impl Token {
    pub(crate) fn key(id: String, scopes: Scopes) -> Self {
        Self(Way::Key(id, scopes))
    }
}

impl std::fmt::Debug for Token {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Token")
    }
}

/// The signed-in user behind a session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionUser {
    /// `None` for an AI app or key, which acts for somebody without one.
    pub session: Option<Token>,
    pub user_id: String,
    pub name: String,
    pub role: Role,
    /// An editor who may change the design.
    pub design: bool,
    /// An editor who may read what visitors sent.
    pub messages: bool,
    /// The role, when it is one of the site's own.
    pub own: Option<OwnRole>,
    /// Signed in with a passkey, with a password and a second step, or with a
    /// provider that confirmed one. Whatever this session makes is as strong.
    pub strong: bool,
    /// The role requires that, and this session was started without it. Such
    /// a session may only get one, see [`crate::sso::stronger`].
    pub needs_two_factor: bool,
    /// When the visit of somebody from support ends, see [`crate::support`].
    pub visits_until: Option<i64>,
}

impl SessionUser {
    pub fn rights(&self) -> Rights {
        Rights {
            role: self.role,
            design: self.design,
            messages: self.messages,
            own: self.own.clone(),
        }
    }

    pub fn access(&self) -> Access {
        self.rights().access()
    }

    /// Whether this person may do this, in the way they are here: a key for
    /// the API only passes on what its scopes open.
    pub fn can(&self, permission: Permission) -> bool {
        let open = match &self.session {
            Some(Token(Way::Key(_, scopes))) => scopes.open(permission),
            _ => true,
        };
        open && self.access().can(permission)
    }

    /// Where on the site they work.
    pub fn reach(&self) -> Reach {
        self.rights().reach()
    }

    /// The key for the API that acts for them, if one does.
    pub fn key_id(&self) -> Option<&str> {
        match &self.session {
            Some(Token(Way::Key(id, _))) => Some(id),
            _ => None,
        }
    }
}

/// On whose word a write gives somebody a way in, or sends what is here to
/// another place.
///
/// Between the check at the door and the write lies time: a password is
/// hashed, an address is looked up, others write first. Somebody can be signed
/// out, removed or given another role meanwhile. So such a write asks again,
/// in its own transaction. After it, whatever ends access finds what it made.
#[derive(Debug, Clone, Copy)]
pub enum Asked<'a> {
    /// A command of whoever runs the server. There is no session.
    Here,
    By(&'a SessionUser),
}

impl Asked<'_> {
    /// A transaction that only this session can write in.
    pub async fn begin(self, pool: &SqlitePool) -> Result<crate::Tx, DbError> {
        let mut tx = crate::begin_immediate(pool).await?;
        self.still_in(&mut tx).await?;
        Ok(tx)
    }

    /// Refuses unless everything is as it was when the request came in, so
    /// that what was allowed then is allowed now.
    pub async fn still_in(self, tx: &mut crate::Tx) -> Result<(), DbError> {
        self.check(&mut **tx).await
    }

    /// Refuses when somebody would give more than they have, or take it from
    /// somebody who has more.
    pub fn may_give(self, rights: &Rights) -> Result<(), DbError> {
        let Self::By(me) = self else {
            return Ok(());
        };
        let allowed = me.access().may_give(rights.access()) && me.reach().covers(&rights.reach());
        allowed.then_some(()).ok_or(DbError::MoreThanOwn)
    }

    /// The same question outside a transaction, for what comes before one.
    pub async fn check(self, db: impl sqlx::SqliteExecutor<'_>) -> Result<(), DbError> {
        let Self::By(then) = self else {
            return Ok(());
        };
        let token = then.session.as_ref().ok_or(DbError::SessionEnded)?;
        let now = match &token.0 {
            Way::Cookie(hash) => find(db, hash, crate::now_ms()).await?.map(|found| found.0),
            Way::Key(id, _) => api_keys::person(db, id, crate::now_ms()).await?,
        };
        let now = now.ok_or(DbError::SessionEnded)?;
        if now.needs_two_factor && !then.needs_two_factor {
            return Err(DbError::SessionWeak);
        }
        let of = |user: &SessionUser| {
            let weak = user.needs_two_factor;
            (user.user_id.clone(), user.rights(), user.strong, weak)
        };
        if of(&now) == of(then) {
            Ok(())
        } else {
            Err(DbError::SessionChanged)
        }
    }
}

pub async fn create(
    pool: &SqlitePool,
    token_hash: &[u8],
    user_id: &str,
    now: i64,
    expires_at: i64,
) -> Result<(), DbError> {
    sqlx::query!(
        "INSERT INTO sessions (token_hash, user_id, created_at, expires_at) VALUES (?, ?, ?, ?)",
        token_hash,
        user_id,
        now,
        expires_at
    )
    .execute(&mut *crate::turn(pool).await?)
    .await?;
    Ok(())
}

pub async fn lookup(
    pool: &SqlitePool,
    token_hash: &[u8],
    now: i64,
) -> Result<Option<SessionUser>, DbError> {
    Ok(find(pool, token_hash, now).await?.map(|(user, _)| user))
}

/// What [`find`] reads about a session and whose it is.
#[derive(sqlx::FromRow)]
struct Found {
    id: String,
    name: String,
    role: String,
    design: bool,
    messages: bool,
    visits_until: Option<i64>,
    role_id: Option<String>,
    role_name: Option<String>,
    holds: Option<String>,
    places: Option<String>,
    strong: bool,
    seen: i64,
    idle: Option<String>,
    policy: Option<String>,
}

/// Hot path: one indexed query joining the user. Expired sessions miss, and
/// those nobody used for too long. Also says whether it is time to [`touch`].
pub async fn find(
    db: impl sqlx::SqliteExecutor<'_>,
    token_hash: &[u8],
    now: i64,
) -> Result<Option<(SessionUser, bool)>, DbError> {
    let row: Option<Found> = sqlx::query_as(
        "SELECT u.id, u.name, u.role, r.design, r.messages, u.visits_until,
                r.role_id, r.role_name, r.holds, r.places, s.strong,
                COALESCE(s.seen_at, s.created_at) AS seen,
                (SELECT value FROM meta WHERE key = 'session_idle_ms') AS idle,
                (SELECT value FROM meta WHERE key = 'two_factor_roles') AS policy
         FROM sessions s JOIN users u ON u.id = s.user_id
              JOIN person_rights r ON r.user_id = u.id
         WHERE s.token_hash = ?1 AND s.expires_at > ?2
           AND (u.visits_until IS NULL OR u.visits_until > ?2)",
    )
    .bind(token_hash)
    .bind(now)
    .fetch_optional(db)
    .await?;
    Ok(row.and_then(|r| {
        let role = parse_role(&r.role)?;
        let limits = Lifetimes::with_idle(r.idle);
        if r.seen <= limits.unused_since(now) {
            return None;
        }
        let user = SessionUser {
            session: Some(Token(Way::Cookie(token_hash.to_vec()))),
            user_id: r.id,
            name: r.name,
            role,
            design: r.design,
            messages: r.messages,
            own: own_roles::own_role(
                r.role_id,
                r.role_name,
                r.holds.as_deref(),
                r.places.as_deref(),
            ),
            strong: r.strong,
            visits_until: r.visits_until,
            needs_two_factor: !r.strong && crate::two_factor::covers(r.policy.as_deref(), role),
        };
        Some((user, now - r.seen >= limits.grain()))
    }))
}

/// Note that a person used this session just now.
pub async fn touch(pool: &SqlitePool, token_hash: &[u8], now: i64) -> Result<(), DbError> {
    sqlx::query("UPDATE sessions SET seen_at = ?1 WHERE token_hash = ?2 AND expires_at > ?1")
        .bind(now)
        .bind(token_hash)
        .execute(&mut *crate::turn(pool).await?)
        .await?;
    Ok(())
}

pub async fn revoke_others(
    pool: &SqlitePool,
    asked: Asked<'_>,
    id: &str,
    current: &[u8],
    apps: Apps<'_>,
) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    sqlx::query!(
        "DELETE FROM sessions WHERE user_id=? AND token_hash<>?",
        id,
        current
    )
    .execute(&mut *tx)
    .await?;
    apps.apply_in(&mut tx, id).await?;
    tx.commit().await?;
    Ok(())
}

pub async fn revoke(pool: &SqlitePool, token_hash: &[u8]) -> Result<(), DbError> {
    sqlx::query!("DELETE FROM sessions WHERE token_hash = ?", token_hash)
        .execute(&mut *crate::turn(pool).await?)
        .await?;
    Ok(())
}

/// Returns how many there were.
pub async fn revoke_all_for_user(
    pool: &SqlitePool,
    asked: Asked<'_>,
    user_id: &str,
    apps: Apps<'_>,
) -> Result<u64, DbError> {
    let mut tx = asked.begin(pool).await?;
    let ended = revoke_all_in(&mut tx, user_id, apps).await?;
    tx.commit().await?;
    Ok(ended)
}

async fn revoke_all_in(tx: &mut crate::Tx, user_id: &str, apps: Apps<'_>) -> Result<u64, DbError> {
    let ended = sqlx::query!("DELETE FROM sessions WHERE user_id = ?", user_id)
        .execute(&mut **tx)
        .await?
        .rows_affected();
    apps.apply_in(tx, user_id).await?;
    Ok(ended)
}

/// An owner ends every session of a member, their AI apps and keys, and the
/// reset links they made. Returns how many sessions there were.
pub async fn end_for_member(
    pool: &SqlitePool,
    owner: &SessionUser,
    member: &str,
    ip: Option<&str>,
) -> Result<u64, DbError> {
    let mut tx = Asked::By(owner).begin(pool).await?;
    if let Some(rights) = own_roles::rights_in(&mut tx, member).await? {
        Asked::By(owner).may_give(&rights)?;
    }
    let me = owner.user_id.as_str();
    let ended = revoke_all_in(&mut tx, member, Apps::EndBy(me, ip)).await?;
    let event = "session_ended_by_owner";
    audit::record(&mut *tx, event, Some(me), Some(member), ip, None).await?;
    tx.commit().await?;
    Ok(ended)
}

/// Sessions that still work, for operational metrics.
pub async fn count_unexpired(pool: &SqlitePool, now: i64) -> Result<i64, DbError> {
    let used = crate::lifetimes::get(pool).await?.unused_since(now);
    Ok(sqlx::query_scalar!(
        r#"SELECT COUNT(*) AS "n!: i64" FROM sessions
           WHERE expires_at > ? AND COALESCE(seen_at, created_at) > ?"#,
        now,
        used
    )
    .fetch_one(pool)
    .await?)
}

/// Drop sessions that have ended, expired challenges and resets, used or
/// expired invites, and browsers nobody signed in with for a year.
pub async fn purge_expired(pool: &SqlitePool, now: i64) -> Result<(), DbError> {
    let used = crate::lifetimes::get(pool).await?.unused_since(now);
    let mut tx = crate::begin_immediate(pool).await?;
    sqlx::query!(
        "DELETE FROM sessions WHERE expires_at <= ? OR COALESCE(seen_at, created_at) <= ?",
        now,
        used
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM browsers WHERE last_at <= ?")
        .bind(now - crate::browsers::REMEMBERED_MS)
        .execute(&mut *tx)
        .await?;
    sqlx::query!("DELETE FROM challenges WHERE expires_at <= ?", now)
        .execute(&mut *tx)
        .await?;
    sqlx::query!("DELETE FROM password_resets WHERE expires_at <= ?", now)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM reset_mails WHERE expires_at <= ?")
        .bind(now)
        .execute(&mut *tx)
        .await?;
    sqlx::query!(
        "DELETE FROM invites WHERE expires_at <= ? OR used_at IS NOT NULL",
        now
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Limits on pending (unexpired) challenges.
#[derive(Debug, Clone, Copy)]
pub struct ChallengeCaps {
    /// Most one caller may hold; past it the request is refused.
    pub per_ip: i64,
    /// Most the table may hold; past it the oldest are evicted, so a flood
    /// from one client cannot stop everyone else from signing in. Those of
    /// callers that are [`KNOWN`] go last.
    pub global: i64,
}

/// How the names of callers begin that are more than an address: a browser an
/// account signed in with before, or a link made for one person.
pub const KNOWN: &str = "known:";

/// Store a challenge for the caller `ip`. Returns `false` (stored
/// nothing) if that one already holds `caps.per_ip` unexpired
/// challenges. If the table then exceeds `caps.global`, the oldest
/// challenges are dropped. All of it runs in one transaction.
#[allow(clippy::too_many_arguments)]
pub async fn put_challenge(
    pool: &SqlitePool,
    challenge_hash: &[u8],
    kind: &str,
    payload: &str,
    ip: &str,
    now: i64,
    expires_at: i64,
    caps: ChallengeCaps,
) -> Result<bool, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    sqlx::query!("DELETE FROM challenges WHERE expires_at <= ?", now)
        .execute(&mut *tx)
        .await?;
    let res = sqlx::query!(
        "INSERT INTO challenges (challenge_hash, kind, payload, ip, expires_at)
         SELECT ?, ?, ?, ?, ? WHERE (SELECT COUNT(*) FROM challenges WHERE ip = ?) < ?",
        challenge_hash,
        kind,
        payload,
        ip,
        expires_at,
        ip,
        caps.per_ip
    )
    .execute(&mut *tx)
    .await?;
    if res.rows_affected() != 1 {
        tx.rollback().await?;
        return Ok(false);
    }
    sqlx::query!(
        "DELETE FROM challenges WHERE challenge_hash IN (
             SELECT challenge_hash FROM challenges
             ORDER BY ip LIKE 'known:%', expires_at, rowid
             LIMIT MAX(0, (SELECT COUNT(*) FROM challenges) - ?))",
        caps.global
    )
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(true)
}

/// Atomically consume a challenge: returns `(kind, payload)` once, `None`
/// if it is unknown, already used or expired.
pub async fn take_challenge(
    pool: &SqlitePool,
    challenge_hash: &[u8],
    now: i64,
) -> Result<Option<(String, String)>, DbError> {
    let row = sqlx::query!(
        r#"DELETE FROM challenges WHERE challenge_hash = ? AND expires_at > ?
           RETURNING kind AS "kind!", payload AS "payload!""#,
        challenge_hash,
        now
    )
    .fetch_optional(&mut *crate::turn(pool).await?)
    .await?;
    Ok(row.map(|r| (r.kind, r.payload)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::users::{create_owner_if_empty, NewAccount};

    async fn pool_with_user() -> SqlitePool {
        let pool = crate::test_pool().await;
        let a = NewAccount {
            id: "u1",
            name: "Ann",
            role: Role::Editor,
            credential_id: "c1",
            public_key: &[4u8; 65],
            sign_count: 0,
            now: 1,
        };
        create_owner_if_empty(&pool, &a, None).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn session_lifecycle() {
        let pool = pool_with_user().await;
        let h = [1u8; 32];
        create(&pool, &h, "u1", 10, 100).await.unwrap();
        let u = lookup(&pool, &h, 50).await.unwrap().unwrap();
        assert_eq!(u.user_id, "u1");
        assert_eq!(u.role, Role::Editor);
        assert!(lookup(&pool, &h, 100).await.unwrap().is_none());
        assert!(lookup(&pool, &[2u8; 32], 50).await.unwrap().is_none());
        revoke(&pool, &h).await.unwrap();
        assert!(lookup(&pool, &h, 50).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_session_nobody_uses_ends_and_use_keeps_it() {
        let pool = pool_with_user().await;
        let idle = Lifetimes::default().idle;
        let (used, left) = ([1u8; 32], [2u8; 32]);
        for h in [&used, &left] {
            create(&pool, h, "u1", 0, 10 * idle).await.unwrap();
        }
        let due = |found: Option<(SessionUser, bool)>| found.unwrap().1;
        assert!(!due(find(&pool, &used, 1000).await.unwrap()));
        assert!(due(find(&pool, &used, idle - 1).await.unwrap()));
        touch(&pool, &used, idle - 1).await.unwrap();
        assert!(!due(find(&pool, &used, idle).await.unwrap()));
        assert!(lookup(&pool, &left, idle).await.unwrap().is_none());
        assert_eq!(count_unexpired(&pool, idle).await.unwrap(), 1);
        purge_expired(&pool, idle).await.unwrap();
        // Use does not extend it past its end, and nothing revives one.
        touch(&pool, &left, idle).await.unwrap();
        assert!(lookup(&pool, &left, 1).await.unwrap().is_none());
        touch(&pool, &used, 10 * idle - 1).await.unwrap();
        assert!(lookup(&pool, &used, 10 * idle).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn new_limits_hold_for_sessions_that_exist() {
        let pool = pool_with_user().await;
        const HOUR: i64 = 3_600_000;
        let (me, old, young) = ([1u8; 32], [2u8; 32], [3u8; 32]);
        for (h, at) in [(&me, 0), (&old, 0), (&young, 9 * HOUR)] {
            create(&pool, h, "u1", at, at + 100 * HOUR).await.unwrap();
        }
        let short = Lifetimes {
            idle: 2 * HOUR,
            longest: 8 * HOUR,
        };
        crate::lifetimes::set(&pool, Asked::Here, short, &me, "u1", None, 10 * HOUR)
            .await
            .unwrap();
        let works = async |h: &[u8], at: i64| lookup(&pool, h, at).await.unwrap().is_some();
        assert!(works(&me, 11 * HOUR).await, "whoever asked stays signed in");
        assert!(!works(&old, 10 * HOUR + 1).await);
        assert!(works(&young, 10 * HOUR + 1).await);
        assert!(!works(&young, 11 * HOUR + 1).await);
        touch(&pool, &me, 17 * HOUR).await.unwrap();
        assert!(works(&me, 18 * HOUR - 1).await);
        assert!(!works(&me, 18 * HOUR).await, "and no longer than others");
        // Longer limits are for later sign-ins.
        crate::lifetimes::set(
            &pool,
            Asked::Here,
            Lifetimes::default(),
            &old,
            "u1",
            None,
            11 * HOUR,
        )
        .await
        .unwrap();
        touch(&pool, &young, 16 * HOUR).await.unwrap();
        assert!(!works(&young, 17 * HOUR).await);
    }

    const CAPS: ChallengeCaps = ChallengeCaps {
        per_ip: 10,
        global: 100,
    };

    async fn put(pool: &SqlitePool, n: u8, ip: &str, now: i64, caps: ChallengeCaps) -> bool {
        put_challenge(pool, &[n; 32], "login", "{}", ip, now, now + 100, caps)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn challenges_are_single_use_and_expire() {
        let pool = crate::test_pool().await;
        let h = [9u8; 32];
        assert!(
            put_challenge(&pool, &h, "login", "{}", "1.1.1.1", 0, 100, CAPS)
                .await
                .unwrap()
        );
        assert_eq!(
            take_challenge(&pool, &h, 50).await.unwrap(),
            Some(("login".into(), "{}".into()))
        );
        assert_eq!(take_challenge(&pool, &h, 50).await.unwrap(), None);
        assert!(
            put_challenge(&pool, &h, "login", "{}", "1.1.1.1", 0, 100, CAPS)
                .await
                .unwrap()
        );
        assert_eq!(take_challenge(&pool, &h, 100).await.unwrap(), None);
    }

    #[tokio::test]
    async fn per_ip_cap_refuses_one_client_but_not_another() {
        let pool = crate::test_pool().await;
        let caps = ChallengeCaps {
            per_ip: 5,
            global: 1000,
        };
        for n in 0..5 {
            assert!(put(&pool, n, "1.1.1.1", 0, caps).await);
        }
        assert!(!put(&pool, 5, "1.1.1.1", 0, caps).await);
        // A different address is unaffected.
        assert!(put(&pool, 6, "2.2.2.2", 0, caps).await);
        // Once the first client's challenges expire there is room again.
        assert!(put(&pool, 7, "1.1.1.1", 200, caps).await);
    }

    #[tokio::test]
    async fn global_cap_evicts_the_oldest_instead_of_refusing() {
        let pool = crate::test_pool().await;
        let caps = ChallengeCaps {
            per_ip: 5,
            global: 3,
        };
        for (n, ip) in [(1u8, "1.1.1.1"), (2, "2.2.2.2"), (3, "3.3.3.3")] {
            assert!(put(&pool, n, ip, i64::from(n), caps).await);
        }
        // The table is full; a new client still gets a challenge and the
        // oldest one (1) is evicted.
        assert!(put(&pool, 4, "4.4.4.4", 4, caps).await);
        assert_eq!(take_challenge(&pool, &[1u8; 32], 5).await.unwrap(), None);
        for n in 2..=4u8 {
            assert!(take_challenge(&pool, &[n; 32], 5).await.unwrap().is_some());
        }
    }

    #[tokio::test]
    async fn refused_requests_do_not_evict_anything() {
        let pool = crate::test_pool().await;
        let caps = ChallengeCaps {
            per_ip: 1,
            global: 2,
        };
        assert!(put(&pool, 1, "1.1.1.1", 1, caps).await);
        assert!(put(&pool, 2, "2.2.2.2", 2, caps).await);
        assert!(!put(&pool, 3, "2.2.2.2", 3, caps).await);
        assert!(take_challenge(&pool, &[1u8; 32], 4)
            .await
            .unwrap()
            .is_some());
        assert!(take_challenge(&pool, &[2u8; 32], 4)
            .await
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn removing_a_user_drops_their_sessions() {
        let pool = pool_with_user().await;
        let h = [1u8; 32];
        create(&pool, &h, "u1", 10, 100).await.unwrap();
        sqlx::query("DELETE FROM users WHERE id = 'u1'")
            .execute(&pool)
            .await
            .unwrap();
        assert!(lookup(&pool, &h, 50).await.unwrap().is_none());
    }
}
