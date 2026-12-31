//! Accounts of `gesso --demo`. Nobody knows a password for them: a session is
//! the only way in, and it ends with the demo site.

use super::session;
use crate::config::Secret;
use axum::http::HeaderMap;
use gesso_core::content::new_id;
use gesso_core::roles::{Access, Role};
use gesso_db::own_roles::Given;
use gesso_db::sessions::Asked;
use gesso_db::users::{self, NewPasswordAccount};
use gesso_db::DbError;
use sqlx::SqlitePool;

/// A well-formed hash that no password has: its digest is all zeros.
const NO_PASSWORD: &str = "$argon2id$v=19$m=19456,t=2,p=1$Z2Vzc28tZGVtby1ndWVzdA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn secret() -> Result<(String, [u8; 32]), DbError> {
    let token = session::new_token().map_err(|e| sqlx::Error::Io(std::io::Error::other(e)))?;
    let hash = session::hash_token(&token);
    Ok((token, hash))
}

/// A new key for what one demo site encrypts.
pub(crate) fn demo_key() -> Result<Secret, DbError> {
    Ok(Secret::new(secret()?.0))
}

/// The owner that every site needs. Returns its ID.
pub(crate) async fn demo_owner(pool: &SqlitePool) -> Result<String, DbError> {
    let id = new_id();
    let account = NewPasswordAccount {
        id: &id,
        name: "Demo",
        email: "owner@demo.invalid",
        role: Role::Owner,
        password_hash: NO_PASSWORD,
        recovery_hash: &secret()?.1,
        now: gesso_db::now_ms(),
    };
    users::create_password_owner_if_empty(pool, &account, None).await?;
    Ok(id)
}

/// The account that a visitor has in their copy. Not the owner: whoever tries
/// the demo should not find screens for things that are switched off.
pub(crate) async fn demo_guest(pool: &SqlitePool, owner: &str) -> Result<String, DbError> {
    let now = gesso_db::now_ms();
    let until = now + 60_000;
    let (_, invite) = secret()?;
    // The process itself asks, not somebody with a session.
    let by = Asked::Here;
    // Trying the design is half of the visit.
    let access = Given::plain(Access::of(Role::Editor, true));
    users::create_invite(pool, by, &invite, access, None, owner, now, until, None).await?;
    let id = new_id();
    let account = NewPasswordAccount {
        id: &id,
        name: "Guest",
        email: "guest@demo.invalid",
        role: Role::Editor,
        password_hash: NO_PASSWORD,
        recovery_hash: &secret()?.1,
        now,
    };
    users::create_from_invite_with_password(pool, &invite, account, None).await?;
    Ok(id)
}

/// The value of a `Set-Cookie` header that lasts this long, and the hash of
/// the session it is for.
pub(crate) fn demo_ticket(lifetime_ms: i64) -> Result<(String, [u8; 32]), DbError> {
    let (token, hash) = secret()?;
    Ok((session::set_cookie(&token, lifetime_ms), hash))
}

/// Let the session `hash` stand for `user` until `until`.
pub(crate) async fn demo_session(
    pool: &SqlitePool,
    hash: &[u8; 32],
    user: &str,
    until: i64,
) -> Result<(), DbError> {
    gesso_db::sessions::create(pool, hash, user, gesso_db::now_ms(), until).await
}

/// The hash of the session a request names. It may have ended.
pub(crate) fn demo_pass(headers: &HeaderMap) -> Option<[u8; 32]> {
    session::token_from_headers(headers).map(session::hash_token)
}

#[cfg(test)]
mod tests {
    use super::NO_PASSWORD;
    use argon2::password_hash::phc::PasswordHash;
    use argon2::PasswordVerifier;

    #[test]
    fn the_hash_is_readable_and_opens_to_nothing() {
        let hash = PasswordHash::new(NO_PASSWORD).unwrap();
        for guess in ["", "demo", "password", "gesso-demo-guest"] {
            assert!(argon2::Argon2::default()
                .verify_password(guess.as_bytes(), &hash)
                .is_err());
        }
    }
}
