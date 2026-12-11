//! HTTP layer for GessoCMS. `main.rs` only parses flags and calls [`serve`].

// Release builds forbid unsafe outright. Test builds only deny it, so the
// counting allocator in `media::memtest` can opt in for memory measurements.
#![cfg_attr(not(test), forbid(unsafe_code))]
#![cfg_attr(test, deny(unsafe_code))]

pub mod auth;
pub mod config;
pub mod content;
pub mod editor_assets;
pub mod http;
pub mod import;
pub mod media;
pub mod templates;
pub mod versions;

pub use config::Config;
pub use http::{app, AppState};

/// Bind, create the data dir and database, and serve until SIGINT or SIGTERM.
pub async fn serve(config: Config) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(problem) = config.auth_problem() {
        return Err(problem.into());
    }
    config.ensure_data_dirs()?;
    let db_url = config.database_url();
    let addr = config.addr;
    let pool = gesso_db::connect(&db_url).await?;
    http::bind(addr, app(&config, pool)).await
}
