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
