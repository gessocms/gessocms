//! HTTP layer for GessoCMS. [`program`] is the command, which parses flags and calls [`serve`].

// Release builds forbid unsafe outright. Test builds only deny it, so the
// counting allocator in `media::memtest` can opt in for memory measurements.
#![cfg_attr(not(test), forbid(unsafe_code))]
#![cfg_attr(test, deny(unsafe_code))]

mod addons;
pub mod ai;
mod alarm;
pub mod api_rest;
mod appearance;
#[cfg(test)]
mod asked_tests;
mod audit;
pub mod auth;
pub mod backup;
mod brand;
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
mod host;
pub mod http;
pub mod import;
mod installations;
mod locations;
mod logs;
mod mail;
mod manage;
pub mod media;
mod metrics;
mod notify;
mod outbound;
mod playground;
mod policy;
pub mod program;
mod promote;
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
mod stream;
mod subject;
mod suggest;
mod takeout;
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
    if config.no_addon_programs || config.sandbox() {
        addons::program::forbid();
    }
    match config.command.take() {
        Some(config::Command::Publish(args)) => publish::run_cli(&config, args).await,
        Some(config::Command::Backup(args)) => backup::run_cli(&config, args).await,
        Some(config::Command::Export(args)) => takeout::run_cli(&config, args).await,
        Some(config::Command::Restore(args)) => backup::restore::run_cli(&config, args).await,
        Some(config::Command::ResetOwner(args)) => auth::reset_owner(&config, args).await,
        Some(config::Command::Erase(args)) => backup::erase::run_cli(&config, &args),
        Some(config::Command::Switch(args)) => host::switch::run_cli(&config, args).await,
        Some(config::Command::Mcp(args)) => connect::run_cli(args).await,
        Some(config::Command::Content(args)) => cli::content(args).await,
        Some(config::Command::Schema(args)) => cli::schema(args).await,
        Some(config::Command::Media(args)) => cli::media(args).await,
        Some(config::Command::Promote(args)) => cli::promote(args).await,
        Some(config::Command::Types(args)) => cli::types(args).await,
        Some(config::Command::Addon(args)) => addons::run_cli(&args),
        Some(config::Command::Join(args)) => brand::run_cli(&mut config, args).await,
        Some(config::Command::Import(args)) => import::jobs::run_cli(&mut config, args).await,
        None => serve(config).await,
    }
}

/// Claim the data directory, bring the database up to date, make sure a public
/// site is there, and serve until SIGINT or SIGTERM.
pub async fn serve(mut config: Config) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(problem) = config.auth_problem() {
        return Err(problem.into());
    }
    if config.demo {
        return demo::serve(config).await;
    }
    if config.playground {
        return playground::serve(config).await;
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
    let mut installed = None;
    loop {
        let state = match start(&mut config, installed.take()).await {
            Ok(state) => state,
            Err(error) => match host::full::wait(&config, &listener, error).await? {
                true => continue,
                false => return Ok(()),
            },
        };
        let Some(next) = serve_once(&config, state, &listener).await? else {
            return Ok(());
        };
        (config.handed, installed) = host::leave::carry_out(&config, next).await;
        config
            .ensure_data_dirs()
            .map_err(|e| startup::Problem::new(startup::plain(&e)))?;
    }
}

/// Get everything ready that answers need. If that fails with a site that was
/// just put in place, the server goes back to what it had before.
async fn start(
    config: &mut Config,
    installed: Option<backup::restore::Installed>,
) -> Result<AppState, Box<dyn std::error::Error>> {
    let Some(installed) = installed else {
        return make_ready(config.clone()).await;
    };
    // The folder of the public site has what was here before.
    publish::forget(config)?;
    let error = match make_ready(config.clone()).await {
        Ok(state) => return Ok(state),
        Err(error) => startup::one_line(&*error),
    };
    config.handed = host::leave::take_back(config, installed, &error).await?;
    config.ensure_data_dirs()?;
    make_ready(config.clone()).await
}

pub(crate) async fn make_ready(mut config: Config) -> Result<AppState, Box<dyn std::error::Error>> {
    publish::managed::check_folder(&config)?;
    let keys = secretbox::load(&config)?;
    let pool = startup::open_database(&config).await?;
    startup::warn_about_the_clock(&config, &pool).await;
    let made = async {
        if secretbox::migrate(&pool, &keys).await?.plain > 0 {
            startup::warn_about_copies(&config);
        }
        config.secret = Some(keys.current);
        startup::unless_full(appearance::make_parts(&pool).await)?;
        if let Err(error) = gesso_db::menus::refresh_all(&pool).await {
            tracing::warn!(%error, "could not lead the menus to the addresses of today");
        }
        startup::remember_origin(&config, &pool).await;
        startup::unless_full(mail::note_server(&config, &pool).await)?;
        let state = AppState::new(&config, pool.clone());
        state.switch.load(&state.pool).await?;
        Ok(state)
    };
    let made = made.await;
    if made.is_err() {
        pool.close().await;
    }
    made
}

/// From the first answer to the last. What to do before the next time, if
/// there is one.
async fn serve_once(
    config: &Config,
    state: AppState,
    listener: &tokio::net::TcpListener,
) -> Result<Option<host::leave::Next>, Box<dyn std::error::Error>> {
    deploy::recover(&state).await;
    publish::prepare(&state).await;
    startup::greet_first_owner(config, &state).await;
    let (up, is_up) = tokio::sync::oneshot::channel();
    let front = http::Front::with_pages(http::app_with_state(state.clone()), &state);
    let result = tokio::select! {
        result = http::serve(listener, front, &state.leaving, up) => result,
        () = async {
            // Work that could take the server down must not keep it from
            // answering at all.
            let _ = is_up.await;
            // What is planned for now does not wait for the look at the site, but
            // nobody sends it elsewhere before that.
            let look = async {
                publish::start(&state).await;
                deploy::run(state.clone()).await;
            };
            tokio::join!(look, background(state.clone()));
        } => unreachable!("background work must run until shutdown"),
    };
    import::jobs::pause(&state).await;
    result?;
    let next = state.leaving.take();
    if next.is_some() {
        host::leave::close(&state).await;
    }
    Ok(next)
}

/// Work that runs beside the server until it stops.
async fn background(state: AppState) {
    tokio::join!(
        work_inside(state.clone()),
        forms::run_retention(state.clone()),
        import::jobs::run(state.clone()),
        mail::run(state.clone()),
        host::chores::run(state.clone()),
        backup::nightly::run(state.clone()),
        addons::hooks::run(state.clone()),
        brand::run(state)
    );
}

/// The part of it that a copy of the demo has as well: dates to publish on.
async fn work_inside(state: AppState) {
    publish::schedule::run(state).await;
}
