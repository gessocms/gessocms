//! Sign-in with OpenID Connect: the authorization code flow with PKCE.
//!
//! - `token`: the checks of an ID token. No input, output or clock.
//! - `provider`: what is asked of the provider over the network.
//! - `rules`: which account and role an answer leads to.
//!
//! Nothing is kept in memory between two sign-ins. The provider's keys are
//! fetched for each, so a key it has withdrawn is never trusted again and a
//! new one works at once.

pub(super) mod provider;
pub(super) mod rules;
pub(super) mod token;
