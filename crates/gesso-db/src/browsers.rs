//! Browsers an account signed in with, so that a new one is noticed.

use crate::connections::Apps;
use crate::sessions::Asked;
use crate::{begin_immediate, DbError};
use sqlx::SqlitePool;

/// Browsers remembered for one account.
const MOST: i64 = 30;
/// As long as a cookie may live.
pub const REMEMBERED_MS: i64 = 400 * 86_400_000;
/// An account this young is on its first sign-in, not on a new browser.
const FIRST_SIGN_IN_MS: i64 = 10 * 60_000;

/// One sign-in that just succeeded.
pub struct Arrival<'a> {
    pub user: &'a str,
    /// Hash of the new session's token.
    pub session: &'a [u8],
    /// Hash of the key in the browser's cookie.
    pub browser: &'a [u8],
    pub label: &'a str,
    pub method: &'a str,
    pub now: i64,
}

/// Note how and where a session was started. Returns whether this browser is
/// new to an account that has been used before.
pub async fn arrive(pool: &SqlitePool, a: &Arrival<'_>) -> Result<bool, DbError> {
    let mut tx = begin_immediate(pool).await?;
    let known: Option<String> = sqlx::query_scalar(
        "UPDATE browsers SET last_at = ?, label = ? WHERE user_id = ? AND key_hash = ?
         RETURNING id",
    )
    .bind(a.now)
    .bind(a.label)
    .bind(a.user)
    .bind(a.browser)
    .fetch_optional(&mut *tx)
    .await?;
    let (id, new) = match known {
        Some(id) => (id, false),
        None => {
            let (id, new): (String, bool) = sqlx::query_as(
                "INSERT INTO browsers (user_id, key_hash, label, first_at, last_at, open)
                 SELECT id, ?1, ?2, ?3, ?3,
                     created_at < ?3 - ?4 OR EXISTS (SELECT 1 FROM browsers WHERE user_id = ?5)
                 FROM users WHERE id = ?5
                 RETURNING id, open",
            )
            .bind(a.browser)
            .bind(a.label)
            .bind(a.now)
            .bind(FIRST_SIGN_IN_MS)
            .bind(a.user)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(DbError::NotFound)?;
            // Those nobody answered for go first: a flood of sign-ins must
            // not push out the browsers of the person.
            sqlx::query(
                "DELETE FROM browsers WHERE id IN (SELECT id FROM browsers
                 WHERE user_id = ?1 AND id <> ?2 ORDER BY open, last_at DESC LIMIT -1 OFFSET ?3)",
            )
            .bind(a.user)
            .bind(&id)
            .bind(MOST - 1)
            .execute(&mut *tx)
            .await?;
            (id, new)
        }
    };
    sqlx::query("UPDATE sessions SET browser_id = ?, method = ? WHERE token_hash = ?")
        .bind(&id)
        .bind(a.method)
        .bind(a.session)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(new)
}

/// Whether somebody signed in with this browser before: `user`, or anybody.
pub async fn is_known(
    pool: &SqlitePool,
    browser: &[u8],
    user: Option<&str>,
) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM browsers
             WHERE key_hash = ?1 AND (?2 IS NULL OR user_id = ?2))",
    )
    .bind(browser)
    .bind(user)
    .fetch_one(pool)
    .await?)
}

#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Stranger {
    pub id: String,
    pub label: String,
    pub first_at: i64,
}

/// New browsers the person behind `session` has not answered for. Only a
/// session of a browser that was there before may answer, or whoever signed
/// in with a stolen password would.
const STRANGERS: &str = "FROM browsers b WHERE b.user_id = ?1 AND b.open = 1
    AND EXISTS (SELECT 1 FROM sessions s LEFT JOIN browsers mine ON mine.id = s.browser_id
        WHERE s.token_hash = ?2 AND s.user_id = ?1 AND s.browser_id IS NOT b.id
          AND min(s.created_at, COALESCE(mine.first_at, s.created_at)) < b.first_at)";

pub async fn strangers(
    pool: &SqlitePool,
    user: &str,
    session: &[u8],
) -> Result<Vec<Stranger>, DbError> {
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT b.id, b.label, b.first_at {STRANGERS} ORDER BY b.first_at DESC LIMIT 5"
    )))
    .bind(user)
    .bind(session)
    .fetch_all(pool)
    .await?)
}

/// The person's answer about a new browser: it was them, or its sessions end
/// and it is forgotten. Then `apps` says what happens to the AI apps and keys
/// of the account, because whoever it was could have made one. `false` when
/// there is nothing to answer.
pub async fn answer(
    pool: &SqlitePool,
    asked: Asked<'_>,
    user: &str,
    session: &[u8],
    browser: &str,
    mine: bool,
    apps: Apps<'_>,
) -> Result<bool, DbError> {
    let mut tx = asked.begin(pool).await?;
    let open: Option<String> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT b.id {STRANGERS} AND b.id = ?3"
    )))
    .bind(user)
    .bind(session)
    .bind(browser)
    .fetch_optional(&mut *tx)
    .await?;
    if open.is_none() {
        return Ok(false);
    }
    let then: &[&'static str] = if mine {
        &["UPDATE browsers SET open = 0 WHERE id = ?"]
    } else {
        &[
            "DELETE FROM sessions WHERE browser_id = ?",
            "DELETE FROM browsers WHERE id = ?",
        ]
    };
    for sql in then {
        sqlx::query(*sql).bind(browser).execute(&mut *tx).await?;
    }
    if !mine {
        apps.apply_in(&mut tx, user).await?;
    }
    tx.commit().await?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sessions;

    const LATER: i64 = 100_000_000;

    async fn pool() -> SqlitePool {
        let pool = crate::test_pool().await;
        sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES ('u', 'Ann', 'owner', 1), ('v', 'Bo', 'editor', 1)")
            .execute(&pool)
            .await
            .unwrap();
        pool
    }

    async fn sign_in(pool: &SqlitePool, session: u8, browser: u8, now: i64) -> bool {
        sessions::create(pool, &[session; 32], "u", now, now + LATER)
            .await
            .unwrap();
        arrive(
            pool,
            &Arrival {
                user: "u",
                session: &[session; 32],
                browser: &[browser; 32],
                label: "Chrome on Mac",
                method: "password",
                now,
            },
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn only_a_browser_that_was_not_there_before_is_new() {
        let pool = pool().await;
        assert!(!sign_in(&pool, 1, 1, 10).await, "the first sign-in");
        assert!(!sign_in(&pool, 2, 1, 20).await, "the same browser");
        assert!(sign_in(&pool, 3, 2, 30).await, "another one");
        assert!(!sign_in(&pool, 4, 2, 40).await, "known by now");
    }

    #[tokio::test]
    async fn an_account_from_before_is_told_about_its_first_browser() {
        let pool = pool().await;
        assert!(sign_in(&pool, 1, 1, LATER).await);
    }

    #[tokio::test]
    async fn a_new_browser_cannot_answer_for_itself() {
        let pool = pool().await;
        sign_in(&pool, 1, 1, 10).await;
        sign_in(&pool, 2, 2, 20).await;
        assert!(strangers(&pool, "u", &[2; 32]).await.unwrap().is_empty());
        let seen = strangers(&pool, "u", &[1; 32]).await.unwrap();
        assert_eq!(seen.len(), 1);
        let id = &seen[0].id;
        assert!(
            !answer(&pool, Asked::Here, "u", &[2; 32], id, true, Apps::Stay)
                .await
                .unwrap()
        );
        assert!(
            !answer(&pool, Asked::Here, "v", &[1; 32], id, true, Apps::Stay)
                .await
                .unwrap()
        );
        // Not even with a second sign-in, or from a browser that came later.
        sign_in(&pool, 3, 2, 30).await;
        sign_in(&pool, 4, 3, 40).await;
        assert!(
            !answer(&pool, Asked::Here, "u", &[3; 32], id, false, Apps::Stay)
                .await
                .unwrap()
        );
        assert!(
            !answer(&pool, Asked::Here, "u", &[4; 32], id, false, Apps::Stay)
                .await
                .unwrap()
        );
        // The known browser still can, also when it signs in again.
        sign_in(&pool, 5, 1, 50).await;
        assert!(
            answer(&pool, Asked::Here, "u", &[5; 32], id, false, Apps::Stay)
                .await
                .unwrap()
        );
        for (session, stays) in [(1, true), (2, false), (3, false), (4, true)] {
            let there = sessions::lookup(&pool, &[session; 32], 60).await.unwrap();
            assert_eq!(there.is_some(), stays, "{session}");
        }
        // Forgotten, so the next sign-in there is noticed again.
        assert!(sign_in(&pool, 6, 2, 60).await);
    }

    #[tokio::test]
    async fn saying_it_was_me_ends_the_question() {
        let pool = pool().await;
        sign_in(&pool, 1, 1, 10).await;
        sign_in(&pool, 2, 2, 20).await;
        let id = strangers(&pool, "u", &[1; 32]).await.unwrap()[0].id.clone();
        assert!(
            answer(&pool, Asked::Here, "u", &[1; 32], &id, true, Apps::Stay)
                .await
                .unwrap()
        );
        assert!(strangers(&pool, "u", &[1; 32]).await.unwrap().is_empty());
        assert!(
            !answer(&pool, Asked::Here, "u", &[1; 32], &id, false, Apps::Stay)
                .await
                .unwrap()
        );
        assert!(sessions::lookup(&pool, &[2; 32], 60)
            .await
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn a_flood_of_sign_ins_does_not_push_out_the_known_browser() {
        let pool = pool().await;
        sign_in(&pool, 1, 1, 10).await;
        for n in 2..=60 {
            sign_in(&pool, n, n, i64::from(n) * 10).await;
        }
        let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM browsers")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(kept, MOST);
        assert!(!sign_in(&pool, 100, 1, 1000).await);
        assert!(!strangers(&pool, "u", &[100; 32]).await.unwrap().is_empty());
    }
}
