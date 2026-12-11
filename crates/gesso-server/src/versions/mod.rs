//! Authenticated editor API for the page change log and named versions.

mod routes;

#[cfg(test)]
mod tests;

pub use routes::router;
