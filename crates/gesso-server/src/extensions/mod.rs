//! First-party extensions marketplace: catalog, install, enable, config.
//!
//! Routes sit behind the editor session guard and CSRF/Origin check.
//! Signed-in users may list the catalog; only owners may install or configure.

mod routes;
#[cfg(test)]
mod tests;

pub use routes::{router, runtime_for_site};

/// Whether one of the built-in ones has this id.
pub(crate) fn is_built_in(id: &str) -> bool {
    gesso_render::manifest(id).is_some()
}
