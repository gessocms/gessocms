//! Every write on the word of a session asks whether it is as it was. These
//! are the ones behind a password, a passkey or a code. The others are tried
//! over HTTP, in `asked_tests` of the server.

use crate::account::{self, NewKey};
use crate::connections::Apps;
use crate::sessions::{self, Asked, SessionUser};
use crate::users::{create_password_owner_if_empty, NewPasswordAccount};
use crate::{now_ms, passwords, two_factor, DbError};
use gesso_core::roles::Role;
use sqlx::SqlitePool;

const ME: &str = "u1";
const TOKEN: [u8; 32] = [1; 32];
const WRITES: usize = 11;

fn key(id: &str) -> NewKey<'_> {
    NewKey {
        id,
        label: "",
        public_key: &[4; 65],
        count: 0,
    }
}

/// The `n`th of them. All but its question is right.
async fn write(pool: &SqlitePool, n: usize, me: &SessionUser) -> Result<(), DbError> {
    let by = Asked::By(me);
    let (now, stay) = (now_ms(), Apps::Stay);
    match n {
        0 => two_factor::begin(pool, by, ME, &[2; 12], &[0; 40], now)
            .await
            .map(drop),
        1 => two_factor::enable(pool, by, ME, &[1; 12], &TOKEN, 5, &[], stay, now)
            .await
            .map(drop),
        2 => two_factor::replace_codes(pool, by, ME, &[[9; 32]])
            .await
            .map(drop),
        3 => two_factor::remove(pool, by, ME).await,
        4 => two_factor::set_required_roles(pool, by, &[Role::Editor]).await,
        5 => account::add(pool, by, ME, &TOKEN, "one", key("two"))
            .await
            .map(drop),
        6 => account::add_first(pool, by, ME, &TOKEN, key("two"))
            .await
            .map(drop),
        7 => account::remove(pool, by, ME, &TOKEN, "one", "two", stay)
            .await
            .map(drop),
        8 => account::remove_last_with_password(pool, by, ME, &TOKEN, "one", stay)
            .await
            .map(drop),
        9 => passwords::configure(pool, by, ME, &TOKEN, Some(("h", &[3; 32])), stay)
            .await
            .map(drop),
        10 => passwords::create_reset(pool, by, ME, &[5; 32], true, now, now + 1000).await,
        _ => unreachable!(),
    }
}

async fn pool() -> SqlitePool {
    let pool = crate::test_pool().await;
    let ann = NewPasswordAccount {
        id: ME,
        name: "Ann",
        email: "ann@example.com",
        role: Role::Owner,
        password_hash: "h",
        recovery_hash: &[1; 32],
        now: 1,
    };
    create_password_owner_if_empty(&pool, &ann, None)
        .await
        .unwrap();
    let now = now_ms();
    sessions::create(&pool, &TOKEN, ME, now, now + 600_000)
        .await
        .unwrap();
    let begun = two_factor::begin(&pool, Asked::Here, ME, &[1; 12], &[0; 40], now);
    assert!(begun.await.unwrap());
    pool
}

#[tokio::test]
async fn a_session_that_changed_writes_nothing() {
    for (what, wanted) in [
        ("DELETE FROM sessions", "SessionEnded"),
        ("DELETE FROM users", "SessionEnded"),
        ("UPDATE sessions SET expires_at = 1", "SessionEnded"),
        (
            "UPDATE sessions SET created_at = 1, seen_at = 1",
            "SessionEnded",
        ),
        ("UPDATE users SET role = 'editor'", "SessionChanged"),
        ("UPDATE sessions SET strong = 1", "SessionChanged"),
        (
            "INSERT INTO meta (key, value) VALUES ('two_factor_roles', 'owner')",
            "SessionWeak",
        ),
    ] {
        for n in 0..WRITES {
            let pool = pool().await;
            let me = sessions::lookup(&pool, &TOKEN, now_ms())
                .await
                .unwrap()
                .unwrap();
            sqlx::query(what).execute(&pool).await.unwrap();
            let refused = write(&pool, n, &me).await.unwrap_err();
            assert_eq!(format!("{refused:?}"), wanted, "write {n} after {what}");
        }
    }
    // The same without anything in between.
    for n in 0..WRITES {
        let pool = pool().await;
        let me = sessions::lookup(&pool, &TOKEN, now_ms())
            .await
            .unwrap()
            .unwrap();
        write(&pool, n, &me).await.unwrap();
    }
}

#[tokio::test]
async fn a_weak_session_can_still_get_its_second_step() {
    let pool = pool().await;
    two_factor::set_required_roles(&pool, Asked::Here, &[Role::Owner])
        .await
        .unwrap();
    let me = sessions::lookup(&pool, &TOKEN, now_ms())
        .await
        .unwrap()
        .unwrap();
    assert!(me.needs_two_factor);
    write(&pool, 1, &me).await.unwrap();
    let me = sessions::lookup(&pool, &TOKEN, now_ms())
        .await
        .unwrap()
        .unwrap();
    assert!(me.strong);
}

/// An app acts for a person without a session, and makes no other way in.
#[tokio::test]
async fn without_a_session_nothing_is_written() {
    let pool = pool().await;
    let mut me = sessions::lookup(&pool, &TOKEN, now_ms())
        .await
        .unwrap()
        .unwrap();
    me.session = None;
    let refused = write(&pool, 10, &me).await.unwrap_err();
    assert!(matches!(refused, DbError::SessionEnded));
}
