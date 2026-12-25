//! HTTP layer for GessoCMS. `main.rs` only parses flags and calls [`serve`].

// Release builds forbid unsafe outright. Test builds only deny it, so the
// counting allocator in `media::memtest` can opt in for memory measurements.
#![cfg_attr(not(test), forbid(unsafe_code))]
#![cfg_attr(test, deny(unsafe_code))]

pub mod ai;
mod alarm;
pub mod api_rest;
mod appearance;
#[cfg(test)]
mod asked_tests;
mod audit;
pub mod auth;
pub mod backup;
#[cfg(test)]
mod busy_tests;
pub mod cli;
mod collaboration;
pub mod config;
mod connect;
pub mod content;
#[cfg(test)]
mod cost_tests;
mod dashboard;
pub mod datadir;
mod demo;
pub mod deploy;
#[cfg(test)]
mod design_tests;
pub mod editor_assets;
pub mod extensions;
mod field_indexes;
mod forms;
#[cfg(test)]
mod governance_tests;
pub mod graphql;
mod home;
pub mod http;
pub mod import;
mod mail;
mod manage;
pub mod media;
mod metrics;
mod notify;
mod outbound;
mod policy;
pub mod publish;
pub mod render;
mod reviews;
mod room;
mod samples;
mod secretbox;
mod seo;
mod share;
pub mod site;
mod start;
pub mod startup;
mod subject;
mod suggest;
mod template_files;
pub mod templates;
#[cfg(test)]
mod testkit;
#[cfg(test)]
mod usage_tests;
pub mod versions;
pub mod webhooks;

pub use config::Config;
pub use http::{app, AppState};

/// Run the subcommand, or serve when there is none.
pub async fn run(mut config: Config) -> Result<(), Box<dyn std::error::Error>> {
    match config.command.take() {
        Some(config::Command::Publish(args)) => publish::run_cli(&config, args).await,
        Some(config::Command::Backup(args)) => backup::run_cli(&config, args).await,
        Some(config::Command::Restore(args)) => backup::restore::run_cli(&config, args).await,
        Some(config::Command::ResetOwner(args)) => auth::reset_owner(&config, args).await,
        Some(config::Command::Mcp(args)) => connect::run_cli(args).await,
        Some(config::Command::Content(args)) => cli::content(args).await,
        Some(config::Command::Schema(args)) => cli::schema(args).await,
        Some(config::Command::Media(args)) => cli::media(args).await,
        Some(config::Command::Types(args)) => cli::types(args).await,
        None => serve(config).await,
    }
}

/// Claim the data directory, bring the database up to date, make sure the
/// public site is there, and serve until SIGINT or SIGTERM.
pub async fn serve(mut config: Config) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(problem) = config.auth_problem() {
        return Err(problem.into());
    }
    if config.demo {
        return demo::serve(config).await;
    }
    if let Some(raw) = &config.ai_test_base_url {
        if let Err(problem) = ai::parse_test_base(raw) {
            return Err(problem.into());
        }
    }
    if let Some(raw) = &config.webfont_test_base_url {
        if let Err(problem) = ai::parse_test_base(raw) {
            return Err(problem.into());
        }
    }
    let _data = startup::claim_data_dir(&config)?;
    // Taking the port before the database is upgraded means that a wrong
    // --addr changes nothing. Connections wait until `http::serve`.
    let listener = http::listen(config.addr).await?;
    publish::managed::check_folder(&config)?;
    let keys = secretbox::load(&config)?;
    let pool = startup::open_database(&config).await?;
    if secretbox::migrate(&pool, &keys).await?.plain > 0 {
        startup::warn_about_copies(&config);
    }
    config.secret = Some(keys.current);
    appearance::make_parts(&pool).await?;
    startup::remember_origin(&config, &pool).await;
    let state = AppState::new(&config, pool);
    publish::start(&state).await;
    startup::greet_first_owner(&config, &state).await;
    let (up, is_up) = tokio::sync::oneshot::channel();
    let router = http::app_with_state(state.clone());
    let result = tokio::select! {
        result = http::serve(listener, router, up) => result,
        () = async {
            // Work that could take the server down must not keep it from
            // answering at all.
            let _ = is_up.await;
            background(state.clone()).await;
        } => unreachable!("background work must run until shutdown"),
    };
    import::jobs::pause(&state).await;
    result
}

/// Work that runs beside the server until it stops.
async fn background(state: AppState) {
    tokio::join!(
        work_inside(state.clone()),
        mail::run(state.clone()),
        deploy::run(state)
    );
}

/// The part of it that needs nobody else, which is all a demo does.
async fn work_inside(state: AppState) {
    tokio::join!(
        publish::schedule::run(state.clone()),
        forms::run_retention(state.clone()),
        import::jobs::run(state),
    );
}
