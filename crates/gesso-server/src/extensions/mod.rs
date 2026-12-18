//! First-party extensions marketplace: catalog, install, enable, config.
//!
//! Routes sit behind the editor session guard and CSRF/Origin check.
//! Viewers may read; owners and editors may configure.

mod routes;
#[cfg(test)]
mod tests;

pub use routes::{router, runtime_for_site};
