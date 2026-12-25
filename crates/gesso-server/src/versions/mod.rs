//! Authenticated editor API for the page change log and named versions.

mod routes;

#[cfg(test)]
mod some_tests;
#[cfg(test)]
mod tests;

pub(crate) use routes::check_user;
pub use routes::router;
