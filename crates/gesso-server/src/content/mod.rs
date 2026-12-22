//! Authenticated editor REST for sites, pages, collections and items.
//!
//! Public read APIs live elsewhere (#12). These routes sit behind the editor
//! session guard: 401 when signed out, 403 when a viewer writes.

mod editor_routes;
pub(crate) mod live;
pub(crate) mod pages;

pub use editor_routes::router;
pub(crate) use editor_routes::{pages_using, CreateItem, PatchItem};
