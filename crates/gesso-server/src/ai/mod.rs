//! Bring-your-own-key AI proposals.
//!
//! The editor sends a prompt. This module calls the configured provider through
//! the egress allowlist, validates the returned change list, and stores it as
//! `source = ai`, `status = proposed`. The page is unchanged until keep.

pub(crate) mod crypto;
pub(crate) mod egress;
mod limit;
pub(crate) mod names;
mod prompt;
mod provider;
mod routes;
mod validate;

#[cfg(test)]
mod tests;

pub use egress::{parse_test_base, TestBase};
pub use limit::AiLimiter;
pub use routes::{prompt_router, router};
