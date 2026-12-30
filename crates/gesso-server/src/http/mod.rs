//! Shared HTTP layer: router, errors, tracing, security, rate limits.
//!
//! Feature modules merge routes into [`editor_api_router`]. Keep `AppState`
//! and [`app`] additive so #18 and #21 can add fields without rewriting this.

pub(crate) mod content;
pub(crate) mod encoding;
mod error;
pub(crate) mod gate;
mod heavy;
mod listen;
mod places;
mod prom;
pub(crate) mod range;
pub(crate) mod rate_limit;
mod safari;
mod security;
mod trace;
pub(crate) mod wire;

pub use error::{ApiError, ErrorBody};
pub(crate) use gate::Source;
pub(crate) use heavy::Turn;
pub(crate) use listen::{listen, serve, shutdown_signal, Front};
pub(crate) use rate_limit::{ip_behind, ip_of, visit_counts, ClientIp};
pub use rate_limit::{FormLimiter, RateLimiter, SiteLimits};
pub(crate) use security::{add as add_headers, headers as security_headers, origin_allowed};
pub(crate) use security::{
    canvas_policy, editor_policy, is_loopback_host, origin_host, permissions,
};
pub(crate) use trace::answered as log_answer;

use crate::config::Config;
use axum::extract::{DefaultBodyLimit, Request};
use axum::http::{Method, StatusCode};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;
use tower_http::timeout::TimeoutLayer;

/// Every route except an AI prompt. A prompt waits on a model.
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a change to many things goes on before it answers with what it did.
/// Whoever asked sends the rest again. It leaves time for the last piece and
/// for the site to follow, also on a slow disk.
const ANSWER_AFTER: Duration = Duration::from_secs(10);
/// Covers the egress read budget (60s) with room for connect and the reply.
pub(crate) const AI_PROMPT_TIMEOUT: Duration = Duration::from_secs(75);
/// A large video on a slow line. An upload that goes silent ends much sooner.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(60 * 60);
/// VACUUM INTO plus packing media can outlast the default editor timeout, by
/// far on a site with many videos.
pub(crate) const BACKUP_TIMEOUT: Duration = UPLOAD_TIMEOUT;

/// Process-wide state, as one pointer to [`Shared`]. Every handler gets a copy
/// of its own: with the fields themselves in it, each of some 300 handlers held
/// the code to count thirty pointers up and down again.
#[derive(Clone)]
pub struct AppState(Arc<Shared>);

/// What is in [`AppState`]. Feature modules add fields here as they land.
#[derive(Clone)]
pub struct Shared {
    pub pool: sqlx::SqlitePool,
    pub limiter: Arc<RateLimiter>,
    asset_limiter: Arc<RateLimiter>,
    /// Published pages, media and hosted forms.
    pub(crate) site_limiter: Arc<RateLimiter>,
    /// Tighter buckets for what anybody may send: answers to forms, and page
    /// views with Web Vitals.
    answer_limiter: Arc<RateLimiter>,
    view_limiter: Arc<RateLimiter>,
    /// Page views and vitals that are stored together.
    pub(crate) views: Arc<crate::metrics::Waiting>,
    /// Extra per-IP, per-form budget so one form cannot exhaust the one for all.
    pub(crate) form_limiter: Arc<FormLimiter>,
    /// Editor origin (`GESSO_ORIGIN`). Used to validate hosted form posts.
    pub origin: String,
    pub trusted_proxy: Option<crate::config::TrustedProxies>,
    /// SHA-256 of `GESSO_METRICS_TOKEN` when set.
    pub metrics_token_hash: Option<[u8; 32]>,
    /// Unix time when this process built `AppState`.
    pub started_at: i64,
    /// The name of this start.
    pub(crate) run: Arc<str>,
    pub auth: Arc<crate::auth::Auth>,
    pub media: Arc<crate::media::Media>,
    pub public: crate::api_rest::PublicState,
    /// At most one import file is read at a time, so unzip/parse cannot pile up.
    pub import_slots: Arc<Semaphore>,
    pub(crate) imports: Arc<crate::import::jobs::Imports>,
    /// Requests that read whole collections take turns ([`Turn`]).
    pub(crate) heavy: Arc<heavy::Heavy>,
    /// Snapshot + archive work. One at a time so VACUUM INTO cannot pile up.
    pub backup_slots: Arc<Semaphore>,
    /// Process config used by online backup (data dir, SQLite URL, media).
    pub config: Arc<Config>,
    /// Stops the server for work that needs it out of the way.
    pub(crate) leaving: Arc<crate::host::leave::Leaving>,
    /// Whether anything may be changed, and whether visitors get the site.
    pub(crate) switch: Arc<crate::host::switch::Switch>,
    /// Wakes the webhook worker. The worker stops when the last live `AppState`
    /// is dropped.
    pub(crate) webhook_wake: Arc<crate::webhooks::Lifeline>,
    /// Encrypts saved passwords and API keys. `serve` always sets it, from
    /// `GESSO_SECRET` or the generated key file.
    pub secret: Option<crate::config::Secret>,
    /// Loopback provider origin. Set only from process config.
    pub ai_test: Option<crate::ai::TestBase>,
    /// Custom endpoints may dial loopback/LAN. Set only from process config.
    pub allow_local_ai: bool,
    pub ai_limit: Arc<crate::ai::AiLimiter>,
    /// Allow webhook deliveries to loopback. Set only from process config.
    pub webhook_test_allow_loopback: bool,
    /// Built static HTML served at `/`.
    pub public_dir: PathBuf,
    /// Entity tags and policy of the files in `public_dir`.
    pub(crate) site_cache: Arc<crate::site::Cache>,
    /// Media library folder copied into a static export.
    pub media_dir: PathBuf,
    /// Coalesces concurrent managed static rebuilds.
    pub(crate) rebuild: std::sync::Arc<crate::publish::Rebuild>,
    pub(crate) deploys: Arc<crate::deploy::Deploys>,
    pub(crate) connect: Arc<crate::connect::Connect>,
    /// Open screens that hear what the others do.
    pub(crate) stream: Arc<crate::stream::Hub>,
    /// Changes for many locations that somebody looks at before making them.
    pub(crate) looks: Arc<crate::locations::Looks>,
    /// [`ANSWER_AFTER`], which tests make shorter.
    pub(crate) answer_after: Duration,
}

impl std::ops::Deref for AppState {
    type Target = Shared;

    fn deref(&self) -> &Shared {
        &self.0
    }
}

/// Tests change the state of a server before it starts. A server that runs
/// already keeps what it has.
#[cfg(test)]
impl std::ops::DerefMut for AppState {
    fn deref_mut(&mut self) -> &mut Shared {
        Arc::make_mut(&mut self.0)
    }
}

impl AppState {
    pub fn new(config: &Config, pool: sqlx::SqlitePool) -> Self {
        Self::with_media(config, pool, crate::media::Media::new(config))
    }

    /// One of many sites in one process, which work on pictures in turns.
    pub(crate) fn beside(
        config: &Config,
        pool: sqlx::SqlitePool,
        all: &crate::media::Media,
    ) -> Self {
        Self::with_media(config, pool, crate::media::Media::beside(config, all))
    }

    fn with_media(config: &Config, pool: sqlx::SqlitePool, media: crate::media::Media) -> Self {
        let this = Self::without_work(config, pool, media);
        // The demo has no webhooks, and what it does beside its answers starts
        // with its first visitor.
        if !config.sandbox() {
            crate::webhooks::spawn_worker(&this);
        }
        this
    }

    /// For answers only: nothing starts beside them.
    pub(crate) fn without_work(
        config: &Config,
        pool: sqlx::SqlitePool,
        media: crate::media::Media,
    ) -> Self {
        let site_limiter = || {
            Arc::new(RateLimiter::new(
                config.site_limits.site_rate_limit_burst,
                config.site_limits.site_rate_limit_refill_per_sec,
            ))
        };
        let switch = Arc::new(crate::host::switch::Switch::new(config));
        Self(Arc::new(Shared {
            // As cheap as a published file, and as many people can share an
            // address: one screen is some forty files, checked on every load.
            asset_limiter: site_limiter(),
            limiter: Arc::new(RateLimiter::new(
                config.rate_limit_burst,
                config.rate_limit_refill_per_sec,
            )),
            site_limiter: site_limiter(),
            answer_limiter: Arc::new(RateLimiter::new(40, 8)),
            view_limiter: Arc::new(RateLimiter::new(40, 8)),
            views: Arc::default(),
            form_limiter: Arc::new(FormLimiter::new(8, 1)),
            origin: config.origin.clone(),
            trusted_proxy: config.trusted_proxy.clone(),
            metrics_token_hash: config
                .metrics_token
                .as_ref()
                .and_then(|s| s.expose())
                .map(crate::auth::hash_secret),
            started_at: gesso_db::now_ms() / 1000,
            run: gesso_core::content::new_id().into(),
            auth: Arc::new(crate::auth::Auth::new(config)),
            media: Arc::new(media),
            public: crate::api_rest::PublicState::new(config, pool.clone(), switch.clone()),
            pool,
            import_slots: Arc::new(Semaphore::new(1)),
            imports: Arc::new(crate::import::jobs::Imports::new()),
            heavy: Arc::default(),
            backup_slots: Arc::new(Semaphore::new(1)),
            config: Arc::new(config.clone()),
            leaving: Arc::default(),
            switch,
            webhook_wake: Arc::default(),
            secret: config.secret.clone(),
            ai_test: config
                .ai_test_base_url
                .as_deref()
                .map(crate::ai::parse_test_base)
                .transpose()
                .unwrap_or_else(|err| panic!("invalid AI test base URL: {err}")),
            allow_local_ai: config.allow_local_ai,
            ai_limit: Arc::new(crate::ai::AiLimiter::new()),
            webhook_test_allow_loopback: config.webhook_test_allow_loopback,
            public_dir: config.public_dir(),
            site_cache: Arc::new(crate::site::Cache::new(config.sandbox())),
            media_dir: config.media_dir(),
            rebuild: std::sync::Arc::new(crate::publish::Rebuild::default()),
            deploys: Arc::default(),
            connect: Arc::new(crate::connect::Connect::new()),
            stream: Arc::default(),
            looks: Arc::default(),
            answer_after: ANSWER_AFTER,
        }))
    }
}

/// Assemble the application. Feature modules register on this router.
pub fn app(config: &Config, pool: sqlx::SqlitePool) -> Router {
    app_with_state(AppState::new(config, pool))
}

/// Same as [`app`] for tests that need to reach into the shared state.
#[cfg(test)]
pub(crate) fn app_for_test(state: AppState) -> Router {
    app_with_state(state)
}

fn request_timeout(after: Duration) -> TimeoutLayer {
    TimeoutLayer::with_status_code(StatusCode::REQUEST_TIMEOUT, after)
}

/// The time a request has that brings no file and asks no model.
pub(crate) fn quick_timeout() -> TimeoutLayer {
    request_timeout(DEFAULT_REQUEST_TIMEOUT)
}

pub(crate) fn upload_timeout() -> TimeoutLayer {
    request_timeout(UPLOAD_TIMEOUT)
}

fn with_editor_guard(state: &AppState, router: Router<AppState>) -> Router<AppState> {
    router.layer(middleware::from_fn_with_state(
        state.clone(),
        crate::auth::editor_guard,
    ))
}

pub(crate) fn app_with_state(state: AppState) -> Router {
    // The prompt route is merged beside this router so the 30s layer does not
    // wrap it. An outer timeout would cancel the handler before a longer
    // inner timeout could matter.
    let quick = Router::new()
        .route("/", get(crate::site::root))
        .route("/healthz", get(healthz))
        .route("/healthz/details", get(prom::details))
        .route("/metrics", get(crate::http::prom::metrics))
        .merge(crate::editor_assets::router())
        .merge(crate::media::public_router())
        .merge(crate::forms::public_router())
        .merge(crate::metrics::public_router())
        .merge(crate::connect::public_router())
        .merge(crate::share::public_router())
        .merge(
            crate::api_rest::router(state.public.clone())
                .layer(middleware::from_fn(encoding::compress_public_api)),
        )
        .nest("/api/auth", crate::auth::router(state.clone()))
        // Every route merged into the editor API needs a session; writes need
        // the editor or owner role.
        .nest(
            "/api/editor",
            with_editor_guard(&state, editor_api_router(&state)),
        )
        .nest(
            "/api/editor",
            signed_in_router().layer(middleware::from_fn_with_state(
                state.clone(),
                crate::auth::signed_in_guard,
            )),
        )
        .fallback(crate::site::fallback)
        .layer(quick_timeout());
    let callback = Router::new().nest("/api/auth", crate::auth::callback_router());
    let prompts = Router::new()
        .nest(
            "/api/editor",
            with_editor_guard(&state, crate::ai::prompt_router()),
        )
        .layer(request_timeout(AI_PROMPT_TIMEOUT));
    let backups = Router::new()
        .nest(
            "/api/editor",
            with_editor_guard(
                &state,
                crate::backup::router().merge(crate::takeout::routes()),
            ),
        )
        .layer(request_timeout(BACKUP_TIMEOUT));
    let uploads = Router::new()
        .nest(
            "/api/editor",
            with_editor_guard(
                &state,
                crate::media::upload_router(&state)
                    .merge(crate::backup::here::upload_router())
                    .merge(crate::import::jobs::upload_router())
                    .merge(crate::locations::upload_router()),
            ),
        )
        .merge(crate::connect::upload_router())
        .nest("/api/auth", crate::auth::moving_router())
        .layer(upload_timeout());
    // These answer for as long as somebody looks at the screen.
    let streams = Router::new().nest(
        "/api/editor",
        crate::stream::router().layer(middleware::from_fn_with_state(
            state.clone(),
            crate::auth::signed_in_guard,
        )),
    );
    let app = quick
        .merge(streams)
        .merge(callback)
        .merge(prompts)
        .merge(uploads)
        .merge(backups)
        .merge(crate::manage::router(&state))
        .merge(crate::brand::public_router())
        .layer(middleware::from_fn_with_state(
            state.clone(),
            crate::host::switch::guard,
        ))
        .layer(middleware::from_fn(security::csrf))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            rate_limit::check,
        ))
        .layer(middleware::from_fn(security::headers));
    let app = match safari::needed(&state.origin) {
        true => app.layer(middleware::from_fn(safari::cookies)),
        false => app,
    };
    app.layer(middleware::from_fn(trace::layer))
        .layer(DefaultBodyLimit::max(1024 * 1024))
        .with_state(state)
}

/// The published site and its files, while the disk is too full for more. See
/// [`crate::host::full`].
pub(crate) fn app_while_full(state: AppState) -> Router {
    Router::new()
        .route("/", get(crate::site::root))
        .route("/healthz", get(healthz))
        .merge(crate::media::public_router())
        .fallback(crate::site::fallback)
        .layer(middleware::from_fn(only_the_site))
        .layer(quick_timeout())
        .layer(middleware::from_fn_with_state(
            state.clone(),
            rate_limit::check,
        ))
        .layer(middleware::from_fn(security::headers))
        .layer(middleware::from_fn(trace::layer))
        .with_state(state)
}

async fn only_the_site(req: Request, next: middleware::Next) -> Response {
    let reads = matches!(*req.method(), Method::GET | Method::HEAD);
    let path = req.uri().path();
    if reads && (path == "/healthz" || !crate::site::reserved(path)) {
        return next.run(req).await;
    }
    ApiError::disk_full().into_response()
}

/// Authenticated editor API. Other issues merge their routes into this.
pub fn editor_api_router(state: &AppState) -> Router<AppState> {
    Router::new()
        .merge(crate::media::editor_router())
        .merge(crate::content::router())
        .merge(crate::dashboard::router())
        .merge(crate::appearance::router())
        .merge(crate::render::canvas::router())
        .merge(crate::forms::router())
        .merge(crate::metrics::router())
        .merge(crate::seo::router())
        .merge(crate::publish::editor_routes())
        .merge(crate::promote::routes::router())
        .merge(crate::templates::router())
        .merge(crate::template_files::router())
        .merge(crate::import::router(state))
        .merge(crate::import::jobs::router())
        .merge(crate::versions::router())
        .merge(crate::ai::router())
        .merge(crate::ai::team_router())
        .merge(crate::extensions::router())
        .merge(crate::addons::router())
        .merge(crate::locations::router())
        .merge(crate::brand::router())
        .merge(crate::share::router())
        .merge(crate::webhooks::router())
        .merge(crate::deploy::router())
        .merge(crate::mail::router())
        .merge(crate::policy::routes())
        .merge(crate::audit::router())
        .merge(crate::host::switch::router())
        .merge(crate::host::updates::router())
        .merge(crate::host::erase::router())
}

/// Routes for people who may take part without editing. The guard only asks for
/// a session, so every handler here checks its own permission.
fn signed_in_router() -> Router<AppState> {
    Router::new()
        .merge(crate::collaboration::notification_routes())
        .merge(crate::collaboration::routes())
        .merge(crate::home::router())
        .merge(crate::start::router())
        .merge(crate::content::view_routes())
        .merge(crate::render::bound::router())
        .merge(crate::publish::review_routes())
        .merge(crate::reviews::routes())
        .merge(crate::suggest::review::routes())
        .merge(crate::mail::preference_routes())
        .merge(crate::connect::router())
        .merge(crate::manage::key_routes())
        .merge(crate::installations::router())
}

async fn healthz() -> &'static str {
    "ok"
}

/// GET `/healthz` on loopback using `addr`'s port. Distroless has no curl, so
/// the image HEALTHCHECK runs `gesso --healthcheck`.
pub fn probe_health(addr: std::net::SocketAddr) -> Result<(), std::io::Error> {
    use std::io::{Read, Write};
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, TcpStream};
    use std::time::Duration;

    let dest = std::net::SocketAddr::new(
        match addr.ip() {
            IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::LOCALHOST),
        },
        addr.port(),
    );
    let mut stream = TcpStream::connect_timeout(&dest, Duration::from_secs(2))?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    write!(
        stream,
        "GET /healthz HTTP/1.1\r\nHost: localhost:{}\r\nConnection: close\r\n\r\n",
        dest.port()
    )?;
    let mut buf = Vec::new();
    stream.read_to_end(&mut buf)?;
    let text = std::str::from_utf8(&buf).unwrap_or("");
    if (text.starts_with("HTTP/1.1 200") || text.starts_with("HTTP/1.0 200"))
        && text.contains("\r\n\r\nok")
    {
        Ok(())
    } else {
        Err(std::io::Error::other("unhealthy"))
    }
}

#[cfg(test)]
pub(crate) async fn test_pool() -> sqlx::SqlitePool {
    gesso_db::connect("sqlite::memory:")
        .await
        .expect("memory sqlite")
}

#[cfg(test)]
pub(crate) async fn test_app() -> Router {
    app(&crate::config::test_config(), test_pool().await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_config;
    use axum::body::Body;
    use axum::http::{header, Request, StatusCode};
    use tower::ServiceExt;

    async fn app_with_burst(burst: u32) -> Router {
        let mut cfg = test_config();
        cfg.rate_limit_burst = burst;
        cfg.rate_limit_refill_per_sec = 0;
        app(&cfg, test_pool().await)
    }

    async fn send(app: Router, req: Request<Body>) -> axum::http::Response<Body> {
        app.oneshot(req).await.unwrap()
    }

    #[test]
    fn ai_prompt_timeout_outlasts_the_default() {
        assert_eq!(DEFAULT_REQUEST_TIMEOUT, Duration::from_secs(30));
        assert!(AI_PROMPT_TIMEOUT >= Duration::from_secs(70));
        assert!(AI_PROMPT_TIMEOUT > DEFAULT_REQUEST_TIMEOUT);
        assert!(BACKUP_TIMEOUT > DEFAULT_REQUEST_TIMEOUT);
    }

    #[tokio::test]
    async fn healthz_says_ok() {
        let res = send(
            test_app().await,
            Request::get("/healthz").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::OK);
        assert!(res.headers().get(header::SET_COOKIE).is_none());
    }

    #[tokio::test]
    async fn root_redirects_to_editor() {
        let res = send(
            test_app().await,
            Request::get("/").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(res.headers().get(header::LOCATION).unwrap(), "/editor/");
    }

    #[tokio::test]
    async fn root_serves_published_index() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("index.html"), b"<html>hello</html>").unwrap();
        std::fs::write(dir.path().join("404.html"), b"<html>missing</html>").unwrap();
        let mut cfg = test_config();
        cfg.public_dir = Some(dir.path().to_path_buf());
        let app = app(&cfg, test_pool().await);
        let res = send(app.clone(), Request::get("/").body(Body::empty()).unwrap()).await;
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(
            res.headers().get(header::CONTENT_TYPE).unwrap(),
            "text/html; charset=utf-8"
        );
        let body = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
        assert_eq!(&body[..], b"<html>hello</html>");
        let missing = send(
            app,
            Request::get("/no-such-page").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        let missing_body = axum::body::to_bytes(missing.into_body(), 1024)
            .await
            .unwrap();
        assert_eq!(&missing_body[..], b"<html>missing</html>");
    }

    #[tokio::test]
    async fn unknown_path_is_json_404() {
        let res = send(
            test_app().await,
            Request::get("/no-such-route").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        let body = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
        let text = std::str::from_utf8(&body).unwrap();
        assert!(text.contains("not_found"));
    }

    #[tokio::test]
    async fn responses_carry_security_headers() {
        let res = send(
            test_app().await,
            Request::get("/healthz").body(Body::empty()).unwrap(),
        )
        .await;
        let h = res.headers();
        let csp = h
            .get(header::CONTENT_SECURITY_POLICY)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(csp.contains("script-src 'self'"));
        assert!(!csp.contains("unsafe-inline"));
        assert!(csp.contains("frame-ancestors 'none'"));
        assert_eq!(h.get(header::X_CONTENT_TYPE_OPTIONS).unwrap(), "nosniff");
        assert_eq!(h.get(header::REFERRER_POLICY).unwrap(), "no-referrer");
        assert_eq!(h.get(header::X_FRAME_OPTIONS).unwrap(), "DENY");
        assert_eq!(
            h.get(header::STRICT_TRANSPORT_SECURITY).unwrap(),
            "max-age=31536000"
        );
    }

    #[tokio::test]
    async fn api_responses_are_not_stored() {
        let res = send(
            test_app().await,
            Request::get("/api/editor/pages")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            res.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-store"
        );
    }

    #[tokio::test]
    async fn editor_sets_csrf_cookie() {
        let res = send(
            test_app().await,
            Request::get("/editor/").body(Body::empty()).unwrap(),
        )
        .await;
        let cookie = res
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(cookie.starts_with("gesso_csrf="));
        assert!(cookie.contains("SameSite=Lax"));
    }

    #[tokio::test]
    async fn invalid_csrf_cookie_is_replaced() {
        let res = send(
            test_app().await,
            Request::get("/editor/")
                .header(header::COOKIE, "gesso_csrf=bad")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        let cookie = res
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(cookie.starts_with("gesso_csrf="));
        assert_ne!(cookie.split(';').next().unwrap(), "gesso_csrf=bad");
    }

    fn csrf_from(res: &axum::http::Response<Body>) -> String {
        let cookie = res
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap();
        cookie
            .split(';')
            .next()
            .unwrap()
            .strip_prefix("gesso_csrf=")
            .unwrap()
            .to_owned()
    }

    #[tokio::test]
    async fn cross_site_editor_post_without_csrf_is_403() {
        let res = send(
            test_app().await,
            Request::builder()
                .method("POST")
                .uri("/api/editor/pages")
                .header(header::ORIGIN, "https://evil.example")
                .header(header::HOST, "127.0.0.1:4848")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn the_editor_answers_only_to_its_own_names() {
        let cfg = crate::config::Config {
            origin: "https://cms.example.com".into(),
            rp_id: "cms.example.com".into(),
            ..test_config()
        };
        let app = app(&cfg, test_pool().await);
        let get = |host: Option<&'static str>, uri: &'static str| {
            let mut req = Request::get(uri);
            if let Some(host) = host {
                req = req.header(header::HOST, host);
            }
            send(app.clone(), req.body(Body::empty()).unwrap())
        };
        for host in [
            "cms.example.com",
            "CMS.Example.com.:443",
            "localhost:4848",
            "127.0.0.1:4848",
            "[::1]:4848",
        ] {
            let res = get(Some(host), "/api/auth/status").await;
            assert_eq!(res.status(), StatusCode::OK, "{host}");
        }
        assert_eq!(get(None, "/api/auth/status").await.status(), StatusCode::OK);
        for host in [
            "evil.test:4848",
            "example.com",
            "cms.example.com.evil.test",
            "localhost.evil.test",
            "192.168.1.5:4848",
            "",
        ] {
            for uri in ["/api/auth/status", "/api/editor/pages", "/editor/"] {
                let res = get(Some(host), uri).await;
                assert_eq!(res.status(), StatusCode::MISDIRECTED_REQUEST, "{host}{uri}");
                assert!(res.headers().get(header::SET_COOKIE).is_none());
            }
            // The published site and its probes serve every domain.
            assert_eq!(get(Some(host), "/healthz").await.status(), StatusCode::OK);
            let site = get(Some(host), "/").await;
            assert_eq!(site.status(), StatusCode::TEMPORARY_REDIRECT);
        }
        // HTTP/2 carries the name in the URI.
        let res = get(None, "http://evil.test/api/auth/status").await;
        assert_eq!(res.status(), StatusCode::MISDIRECTED_REQUEST);
    }

    #[tokio::test]
    async fn mutating_route_without_token_is_403() {
        let res = send(
            test_app().await,
            Request::builder()
                .method("POST")
                .uri("/api/login")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn editor_post_without_token_is_403() {
        let res = send(
            test_app().await,
            Request::builder()
                .method("POST")
                .uri("/api/editor/pages")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn editor_post_with_matching_csrf_passes_the_check() {
        let app = test_app().await;
        let get = send(
            app.clone(),
            Request::get("/editor/").body(Body::empty()).unwrap(),
        )
        .await;
        let token = csrf_from(&get);
        let res = send(
            app,
            Request::builder()
                .method("POST")
                .uri("/api/editor/pages")
                .header(header::COOKIE, format!("gesso_csrf={token}"))
                .header("x-csrf-token", token)
                .header(header::HOST, "127.0.0.1:4848")
                .header(header::ORIGIN, "http://127.0.0.1:4848")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        // CSRF passed; POST `/pages` is not a write route, so the session guard
        // answers 401 when no one is signed in.
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn editor_post_with_mismatched_csrf_is_403() {
        let app = test_app().await;
        let get = send(
            app.clone(),
            Request::get("/editor/").body(Body::empty()).unwrap(),
        )
        .await;
        let token = csrf_from(&get);
        let res = send(
            app,
            Request::builder()
                .method("POST")
                .uri("/api/editor/pages")
                .header(header::COOKIE, format!("gesso_csrf={token}"))
                .header("x-csrf-token", "0".repeat(64))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn rate_limit_returns_429_after_burst() {
        let app = app_with_burst(3).await;
        for _ in 0..3 {
            let res = send(
                app.clone(),
                Request::get("/api/auth/status")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await;
            assert_eq!(res.status(), StatusCode::OK);
        }
        let res = send(
            app,
            Request::get("/api/auth/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(res.headers().get(header::RETRY_AFTER).unwrap(), "1");
        let csp = res
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(csp.contains("script-src 'self'"));
    }

    #[tokio::test]
    async fn opening_the_editor_often_does_not_use_up_its_files() {
        let mut cfg = test_config();
        cfg.rate_limit_burst = 1;
        cfg.rate_limit_refill_per_sec = 0;
        cfg.site_limits.site_rate_limit_burst = 200;
        cfg.site_limits.site_rate_limit_refill_per_sec = 0;
        let app = app(&cfg, test_pool().await);
        let get =
            |path: &'static str| send(app.clone(), Request::get(path).body(Body::empty()).unwrap());
        // Five people behind one address open a page of forty files.
        for _ in 0..200 {
            let file = get("/editor/assets/test.js").await;
            assert_ne!(file.status(), StatusCode::TOO_MANY_REQUESTS);
        }
        let blocked = get("/editor/assets/test.js").await;
        assert_eq!(blocked.status(), StatusCode::TOO_MANY_REQUESTS);
        for path in ["/", "/api/auth/status"] {
            let other = get(path).await;
            assert_ne!(other.status(), StatusCode::TOO_MANY_REQUESTS, "{path}");
        }
    }

    #[tokio::test]
    async fn visitors_and_the_editor_do_not_spend_each_others_budget() {
        let mut cfg = test_config();
        cfg.rate_limit_burst = 1;
        cfg.rate_limit_refill_per_sec = 0;
        cfg.site_limits.site_rate_limit_burst = 20;
        cfg.site_limits.site_rate_limit_refill_per_sec = 0;
        let app = app(&cfg, test_pool().await);
        let get =
            |path: &'static str| send(app.clone(), Request::get(path).body(Body::empty()).unwrap());
        // One page view with its images and fonts.
        for i in 0..20 {
            let path = ["/", "/media/x.jpg", "/a.css", "/forms/x"][i % 4];
            assert_ne!(get(path).await.status(), StatusCode::TOO_MANY_REQUESTS);
        }
        let blocked = get("/about/").await;
        assert_eq!(blocked.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(
            blocked.headers()[header::CONTENT_TYPE],
            "text/html; charset=utf-8"
        );
        assert_eq!(blocked.headers()[header::RETRY_AFTER], "5");
        assert_eq!(blocked.headers()[header::CACHE_CONTROL], "no-store");
        let body = axum::body::to_bytes(blocked.into_body(), 1 << 16)
            .await
            .unwrap();
        assert!(body.starts_with(b"<!doctype html>"));

        let editor = get("/api/auth/status").await;
        assert_eq!(editor.status(), StatusCode::OK);
        let editor = get("/api/auth/status").await;
        assert_eq!(editor.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(editor.headers()[header::CONTENT_TYPE], "application/json");
    }

    #[tokio::test]
    async fn what_another_website_loads_does_not_use_up_the_limit() {
        let app = app_with_burst(4).await;
        let get = |path: &str, site: &str, mode: &str, dest: &str| {
            let req = Request::get(path)
                .header("sec-fetch-site", site)
                .header("sec-fetch-mode", mode)
                .header("sec-fetch-dest", dest);
            send(app.clone(), req.body(Body::empty()).unwrap())
        };
        for _ in 0..5 {
            for path in [
                "/api/auth/status",
                "/api/auth/sso/callback?state=x",
                "/editor/",
                "/api",
                "/api/x",
            ] {
                for (site, mode, dest) in [
                    ("cross-site", "no-cors", "image"),
                    ("same-site", "no-cors", "empty"),
                    ("cross-site", "navigate", "iframe"),
                ] {
                    let res = get(path, site, mode, dest).await;
                    assert_eq!(res.status(), StatusCode::FORBIDDEN, "{path} {dest}");
                }
            }
        }
        // Not `/metrics/x`: the site can be on another host and report from there.
        for path in ["/api/x", "/"] {
            let req = Request::post(path).header("sec-fetch-site", "cross-site");
            let res = send(app.clone(), req.body(Body::empty()).unwrap()).await;
            assert_eq!(res.status(), StatusCode::FORBIDDEN, "{path}");
        }
        // The canvas is a site of its own, and people follow links.
        for _ in 0..6 {
            let res = get("/editor/assets/x.js", "cross-site", "cors", "script").await;
            assert_eq!(res.status(), StatusCode::NOT_FOUND);
        }
        let res = get("/editor/", "cross-site", "navigate", "document").await;
        assert_eq!(res.status(), StatusCode::OK);
        let back = "/api/auth/sso/callback?state=x";
        let res = get(back, "cross-site", "navigate", "document").await;
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        let res = get("/api/auth/status", "same-origin", "cors", "empty").await;
        assert_eq!(res.status(), StatusCode::OK);
        // A published page may be shown and linked anywhere.
        let res = get("/no-such-page", "cross-site", "no-cors", "image").await;
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn healthz_is_not_rate_limited() {
        let app = app_with_burst(1).await;
        let first = send(
            app.clone(),
            Request::get("/editor/").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(first.status(), StatusCode::OK);
        let blocked = send(
            app.clone(),
            Request::get("/editor/").body(Body::empty()).unwrap(),
        )
        .await;
        assert_eq!(blocked.status(), StatusCode::TOO_MANY_REQUESTS);
        let health = send(app, Request::get("/healthz").body(Body::empty()).unwrap()).await;
        assert_eq!(health.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn probe_health_accepts_ok() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = test_app().await;
        tokio::spawn(async move {
            axum::serve(listener, app.into_make_service())
                .await
                .unwrap();
        });
        tokio::task::yield_now().await;
        tokio::task::spawn_blocking(move || probe_health(addr))
            .await
            .unwrap()
            .unwrap();
    }
}
