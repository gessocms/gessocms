//! Bring-your-own-key AI proposals.
//!
//! The editor sends a prompt. This module calls the configured provider through
//! the egress allowlist and hands the edits it returns to [`crate::suggest`],
//! the service that connected apps use too. What comes out is a change that
//! waits for the person: the page is unchanged until keep.

pub(crate) mod crypto;
pub(crate) mod egress;
mod limit;
pub(crate) mod names;
mod prompt;
mod provider;
mod routes;

#[cfg(test)]
mod tests;

pub use egress::{parse_test_base, TestBase};
pub use limit::AiLimiter;
pub use routes::{prompt_router, router};
