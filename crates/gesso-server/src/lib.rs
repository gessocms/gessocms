//! HTTP layer for GessoCMS. `main.rs` only parses flags and calls [`serve`].

// Release builds forbid unsafe outright. Test builds only deny it, so the
// counting allocator in `media::memtest` can opt in for memory measurements.
#![cfg_attr(not(test), forbid(unsafe_code))]
#![cfg_attr(test, deny(unsafe_code))]

pub mod ai;
pub mod api_rest;
mod appearance;
mod audit;
pub mod auth;
pub mod backup;
mod collaboration;
pub mod config;
pub mod content;
mod dashboard;
pub mod deploy;
pub mod editor_assets;
pub mod extensions;
mod forms;
#[cfg(test)]
mod governance_tests;
pub mod graphql;
pub mod http;
pub mod import;
mod mail;
pub mod media;
mod metrics;
mod notify;
mod policy;
pub mod publish;
pub mod render;
mod reviews;
mod secretbox;
mod seo;
pub mod site;
pub mod templates;
#[cfg(test)]
mod testkit;
pub mod versions;
pub mod webhooks;

pub use config::Config;
pub use http::{app, AppState};

/// Run the subcommand, or serve when there is none.
pub async fn run(mut config: Config) -> Result<(), Box<dyn std::error::Error>> {
    match config.command.take() {
        Some(config::Command::Publish(args)) => publish::run_cli(&config, args).await,
        Some(config::Command::Backup(args)) => backup::run_cli(&config, args).await,
        Some(config::Command::Restore(args)) => backup::run_restore(&config, args),
        None => serve(config).await,
    }
}

/// Bind, create the data dir and database, and serve until SIGINT or SIGTERM.
pub async fn serve(mut config: Config) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(problem) = config.auth_problem() {
        return Err(problem.into());
    }
    if let Some(raw) = &config.ai_test_base_url {
        if let Err(problem) = ai::parse_test_base(raw) {
            return Err(problem.into());
        }
    }
    if let Some(secret) = config.secret.as_ref().and_then(|s| s.expose()) {
        if secret.len() < 16 {
            return Err("GESSO_SECRET must be at least 16 characters".into());
        }
    }
    config.ensure_data_dirs()?;
    let db_url = config.database_url();
    let addr = config.addr;
    let pool = gesso_db::connect(&db_url).await?;
    let keys = secretbox::load(&config)?;
    secretbox::migrate(&pool, &keys).await?;
    config.secret = Some(keys.current);
    let state = AppState::new(&config, pool);
    tokio::select! {
        result = http::bind(addr, http::app_with_state(state.clone())) => result,
        () = background(state) => unreachable!("background work must run until shutdown"),
    }
}

/// Work that runs beside the server until it stops.
async fn background(state: AppState) {
    tokio::join!(
        publish::schedule::run(state.clone()),
        forms::run_retention(state.clone()),
        mail::run(state),
    );
}
