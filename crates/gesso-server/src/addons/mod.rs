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
/// Whether the program of an add-on can run here, if it has one.
fn program_of(addon: &gesso_render::addon::Addon) -> Result<(), String> {
    let Some(program) = &addon.program else {
        return Ok(());
    };
    let wasm = program.bytes().map_err(|why| why.to_string())?;
    let functions: Vec<&str> = program.uses.iter().map(|what| what.function()).collect();
    let read = program::Machine::read(&wasm, &functions);
    read.map(drop).map_err(|why| why.to_string())
}

#[cfg(test)]
pub(crate) mod program_tests;
mod routes;
mod source;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use pack::run_cli;
pub use pack::PackArgs;
pub(crate) use routes::router;
pub use source::Hosts;
