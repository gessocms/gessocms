//! Bring-your-own-key AI proposals.
//!
//! The editor sends a question. This module calls the configured provider
//! through the egress allowlist and hands on what it writes. Edits and new
//! drafts go through [`crate::suggest`], the service that connected apps use
//! too: a page is unchanged until the person keeps them. Words go back to the
//! editor, where the person puts them in.

mod ask;
pub(crate) mod crypto;
pub(crate) mod egress;
mod limit;
pub(crate) mod names;
mod prompt;
mod provider;
mod routes;
pub(crate) mod team;

#[cfg(test)]
mod ask_tests;
#[cfg(test)]
mod tests;

pub use egress::{parse_test_base, TestBase};
pub use limit::AiLimiter;
pub use routes::{prompt_router, router, team_router};
