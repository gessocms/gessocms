//! First-party extensions marketplace: catalog, install, enable, config.
//!
//! Routes sit behind the editor session guard and CSRF/Origin check.
//! Signed-in users may list the catalog; only owners may install or configure.

mod routes;
#[cfg(test)]
mod tests;

pub use routes::{router, runtime_for_site};
