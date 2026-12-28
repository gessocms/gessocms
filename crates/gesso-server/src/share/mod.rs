//! Links that show a draft to people without an account.
//!
//! - `links`: making, listing and withdrawing them in the editor.
//! - `guest`: the pages behind a link.
//! - `talk`: comments of guests.
//! - `news`: how the team hears about those.
//! - `words`: every sentence that a guest reads.
//!
//! The address holds 256 random bits and only their hash is stored. Each
//! request looks the link up again: whether it has ended, and whether the person
//! who made it may still share what it shows. Nothing is kept in memory and
//! nothing runs in between.

mod guest;
mod links;
pub(crate) mod news;
mod talk;
#[cfg(test)]
mod tests;
mod words;

pub(crate) use guest::public_router;
pub(crate) use links::router;

/// Where the links are. No page can have this address: its names have no `_`.
const ROOT: &str = "/_preview";

/// What somebody gets who shows the secret of a link.
pub(crate) enum Behind {
    Shown(Box<gesso_db::links::Link>),
    /// It has a password, which only the pages behind it ask for.
    Locked,
    /// Unknown, run out, withdrawn, or its maker may not share this any more.
    Ended,
}

pub(crate) async fn behind(
    conn: &mut sqlx::SqliteConnection,
    secret: &str,
) -> Result<Behind, crate::http::ApiError> {
    match guest::find(conn, secret).await {
        Ok(link) if link.password_hash.is_some() => Ok(Behind::Locked),
        Ok(link) => Ok(Behind::Shown(Box::new(link))),
        Err(guest::Refused::Failed) => Err(crate::http::ApiError::internal()),
        Err(_) => Ok(Behind::Ended),
    }
}

/// Everything behind a link, for whoever has it.
pub(crate) fn is_path(path: &str) -> bool {
    path.strip_prefix(ROOT)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// Where the password of a link is sent, by a form that shows the answer.
pub(crate) fn is_unlock(path: &str) -> bool {
    is_path(path) && path.ends_with("/_open")
}
