//! `gesso --playground`: one locked-down site for the public playground.
//!
//! Off by default. Isolation is the process (one container). Uploads, custom
//! code, mail, webhooks, deploy, AI and people settings are refused. The
//! starter's pictures stay in the library so swapping an image still works.

mod front;
mod markup;
#[cfg(test)]
mod tests;

use crate::config::Config;
use crate::demo::{self, Kind, Seed};
use crate::http::{self, AppState};
use crate::startup;
use axum::middleware;
use axum::Router;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

const MIB: u64 = 1024 * 1024;
const MAX_DB: u64 = 16 * MIB;
pub(crate) const MAX_PAGES: i64 = 40;
pub(crate) const MAX_BODY: usize = 1024 * 1024;
const IDLE_MS: i64 = 60 * 60 * 1000;
const LASTS_MS: i64 = 2 * 60 * 60 * 1000;

pub(crate) struct Playground {
    pub(crate) state: AppState,
    pub(crate) owner: String,
    pub(crate) page: String,
    last: AtomicI64,
    until: i64,
    _lock: crate::datadir::DataLock,
}

impl Playground {
    fn touch(&self) {
        self.last.store(gesso_db::now_ms(), Ordering::Relaxed);
    }

    pub(crate) fn left_ms(&self) -> i64 {
        let now = gesso_db::now_ms();
        let idle = self.last.load(Ordering::Relaxed) + IDLE_MS;
        (self.until.min(idle) - now).max(0)
    }

    fn over(&self) -> bool {
        self.left_ms() == 0
    }
}

fn tighten_rates(config: &mut Config) {
    config.rate_limit_burst = config.rate_limit_burst.min(40);
    config.rate_limit_refill_per_sec = config.rate_limit_refill_per_sec.min(8);
    config.site_limits.site_rate_limit_burst = config.site_limits.site_rate_limit_burst.min(40);
    config.site_limits.site_rate_limit_refill_per_sec =
        config.site_limits.site_rate_limit_refill_per_sec.min(8);
}

fn seed_for(config: &Config) -> Result<Seed, Box<dyn std::error::Error>> {
    let template = crate::templates::load(&config.playground_starter, None)
        .map_err(|e| format!("unknown starter {:?}: {e:?}", config.playground_starter))?;
    Ok(Seed {
        starter: template.id,
        title: template.name,
        first_page: "prices".into(),
        as_guest: false,
    })
}

async fn ensure_site(
    state: &AppState,
    seed: &Seed,
) -> Result<(String, String), Box<dyn std::error::Error>> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM pages")
        .fetch_one(&state.pool)
        .await?;
    if n > 0 {
        let owner: String = sqlx::query_scalar("SELECT id FROM users ORDER BY rowid LIMIT 1")
            .fetch_one(&state.pool)
            .await?;
        let first: Option<String> = sqlx::query_scalar("SELECT id FROM pages WHERE slug = ?")
            .bind(&seed.first_page)
            .fetch_optional(&state.pool)
            .await?;
        let first = match first {
            Some(id) => id,
            None => {
                sqlx::query_scalar("SELECT id FROM pages ORDER BY rowid LIMIT 1")
                    .fetch_one(&state.pool)
                    .await?
            }
        };
        return Ok((owner, first));
    }
    demo::furnish_with(state, seed)
        .await
        .map_err(|e| e.to_string().into())
}

async fn ready(
    config: Config,
    lock: crate::datadir::DataLock,
) -> Result<Arc<Playground>, Box<dyn std::error::Error>> {
    let seed = seed_for(&config)?;
    let state = crate::make_ready(config).await?;
    gesso_db::open::limit(&state.pool, MAX_DB).await?;
    let (owner, page) = ensure_site(&state, &seed).await?;
    let now = gesso_db::now_ms();
    Ok(Arc::new(Playground {
        state,
        owner,
        page,
        last: AtomicI64::new(now),
        until: now + LASTS_MS,
        _lock: lock,
    }))
}

fn router(pg: Arc<Playground>) -> Router {
    http::app_with_state(pg.state.clone())
        .layer(middleware::from_fn_with_state(
            Kind::Playground,
            demo::check,
        ))
        .layer(middleware::from_fn_with_state(pg, front::gate))
        .layer(middleware::from_fn(http::security_headers))
}

pub(crate) async fn start(
    config: Config,
) -> Result<(Arc<Playground>, Router), Box<dyn std::error::Error>> {
    let lock = startup::claim_data_dir(&config)?;
    let pg = ready(config, lock).await?;
    let routes = router(pg.clone());
    Ok((pg, routes))
}

/// For tests: the site, without a port.
#[cfg(test)]
pub(crate) async fn boot(
    config: Config,
) -> Result<(Arc<Playground>, Router), Box<dyn std::error::Error>> {
    start(config).await
}

pub(crate) async fn serve(mut config: Config) -> Result<(), Box<dyn std::error::Error>> {
    if let Some(problem) = config.auth_problem() {
        return Err(problem.into());
    }
    crate::outbound::shut();
    crate::addons::program::forbid();
    tighten_rates(&mut config);
    let listener = http::listen(config.addr).await?;
    let origin = config.origin.clone();
    let (pg, routes) = start(config).await?;
    let _work = tokio::spawn(crate::work_inside(pg.state.clone()));
    tracing::info!(
        "this is a playground: open {origin}  (resets after idle, gone after two hours)"
    );
    let (up, _) = tokio::sync::oneshot::channel();
    tokio::select! {
        result = http::serve(
            &listener,
            routes,
            &pg.state.leaving,
            up,
        ) => result,
        () = until_over(pg.clone()) => {
            tracing::info!("playground sandbox ended");
            Ok(())
        }
    }
}

async fn until_over(pg: Arc<Playground>) {
    loop {
        tokio::time::sleep(Duration::from_secs(5)).await;
        if pg.over() {
            return;
        }
    }
}
