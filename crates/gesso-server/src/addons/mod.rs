//! Add-ons that somebody brings to a site: blocks, and programs that an owner
//! allowed something. An add-on is one file. It comes from the computer of the
//! person or, when they ask for it, from an address whose SHA-256 they have.
//! Nothing here asks another computer by itself.
//!
//! The built-in ones are in [`crate::extensions`].

pub(crate) mod hooks;
mod pack;
mod page;
pub(crate) mod program;
#[cfg(test)]
mod program_tests;
mod routes;
mod source;
#[cfg(test)]
mod tests;

pub(crate) use pack::run_cli;
pub use pack::PackArgs;
pub(crate) use routes::router;
pub use source::Hosts;
