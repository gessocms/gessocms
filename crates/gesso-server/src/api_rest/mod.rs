//! Public, read-only content API: REST under `/api/v1` (and GraphQL at
//! `/graphql`, see [`crate::graphql`]), generated from the collections schema.
//!
//! Guarantees:
//! - **Published only.** Every read goes through `gesso_db::published`, which
//!   filters on published page snapshots and `status = 'published'` items.
//!   Items are serialized from the schema allow-list: no status, owner, audit
//!   or draft data.
//! - **Read-only, unauthenticated.** REST answers `GET`/`HEAD` only; GraphQL
//!   `GET` and `POST application/json` with queries only. Cookies are never
//!   read, so CORS is `*` without credentials.
//! - **Rate-limited per IP** with its own bucket ([`PublicApiConfig`]), separate
//!   from the editor/global limiter, which skips these paths.
//! - **Cache-friendly.** `ETag` + `Cache-Control: public, max-age=60`;
//!   `If-None-Match` answers `304`.
//!
//! Site: `--public-site` (id or domain), else the site whose domain equals the
//! `Host` header, else the only site. Otherwise 404.

#[cfg(test)]
pub(crate) mod fixture;
mod query;
#[cfg(test)]
pub(crate) mod tests;

pub use query::{
    check_limit, decode_item_cursor, decode_page_cursor, encode_item_cursor, encode_page_cursor,
    item_json, ops_for, parse_op, typed_filter, DEFAULT_PAGE_SIZE,
};

use crate::config::Config;
use crate::http::rate_limit::client_ip;
use crate::http::{ApiError, ErrorBody, RateLimiter};
use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{Method, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use axum::{Json, Router};
use gesso_core::content::{validate_path, validate_slug, Shape};
use gesso_db::published::{self, ItemQuery};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;

/// Longest query string the REST API reads.
const MAX_QUERY_LEN: usize = 2048;
const CACHE: HeaderValue = HeaderValue::from_static("public, max-age=60");
const ANY_ORIGIN: HeaderValue = HeaderValue::from_static("*");
const ROBOTS: HeaderName = HeaderName::from_static("x-robots-tag");

/// Public API flags (flattened into [`Config`]).
#[derive(Debug, Clone, clap::Args)]
pub struct PublicApiConfig {
    /// Public API (REST + GraphQL) token-bucket burst per IP. Separate from
    /// the editor limiter.
    #[arg(long, env = "GESSO_PUBLIC_RATE_LIMIT_BURST", default_value_t = 60)]
    pub public_rate_limit_burst: u32,

    /// Tokens added to each public API IP bucket per second.
    #[arg(
        long = "public-rate-limit-refill",
        env = "GESSO_PUBLIC_RATE_LIMIT_REFILL",
        default_value_t = 10
    )]
    pub public_rate_limit_refill_per_sec: u32,

    /// Serve GraphQL introspection (`__schema`, `__type`). Off by default.
    #[arg(long, env = "GESSO_GRAPHQL_INTROSPECTION")]
    pub graphql_introspection: bool,

    /// Site the public API serves (id or domain). Default: match the `Host`
    /// header to a site domain, else the only site.
    #[arg(long, env = "GESSO_PUBLIC_SITE")]
    pub public_site: Option<String>,

    /// Public API requests served at once. Each uses at most one database
    /// connection, so the editor always keeps the rest of the pool. Others
    /// wait briefly, then get 503 + Retry-After.
    #[arg(long, env = "GESSO_PUBLIC_CONCURRENCY", default_value_t = 2)]
    pub public_concurrency: usize,
}

impl Default for PublicApiConfig {
    fn default() -> Self {
        Self {
            public_rate_limit_burst: 60,
            public_rate_limit_refill_per_sec: 10,
            graphql_introspection: false,
            public_site: None,
            public_concurrency: 2,
        }
    }
}

/// How long a public request waits for a free slot before 503.
const SLOT_WAIT: Duration = Duration::from_millis(500);

/// State behind the public routes. Not part of `AppState`: the public router
/// carries its own.
#[derive(Clone)]
pub struct PublicState {
    pub pool: sqlx::SqlitePool,
    pub limiter: Arc<RateLimiter>,
    pub trusted_proxy: Option<crate::config::TrustedProxies>,
    pub site: Option<String>,
    pub graphql: Arc<crate::graphql::GraphqlState>,
    /// Public requests in flight (see [`PublicApiConfig::public_concurrency`]).
    pub slots: Arc<Semaphore>,
    pub slot_wait: Duration,
}

impl PublicState {
    pub fn new(config: &Config, pool: sqlx::SqlitePool) -> Self {
        let c = &config.public_api;
        Self {
            pool,
            limiter: Arc::new(RateLimiter::new(
                c.public_rate_limit_burst,
                c.public_rate_limit_refill_per_sec,
            )),
            trusted_proxy: config.trusted_proxy.clone(),
            site: c.public_site.clone(),
            graphql: Arc::new(crate::graphql::GraphqlState::new(c.graphql_introspection)),
            slots: Arc::new(Semaphore::new(c.public_concurrency.clamp(1, 64))),
            slot_wait: SLOT_WAIT,
        }
    }
}

/// Paths served by the public router (the global limiter skips them).
pub fn is_public_path(path: &str) -> bool {
    path == "/graphql" || path == "/api/v1" || path.starts_with("/api/v1/")
}

/// REST + GraphQL routes with their own state, ready to merge into the app.
pub fn router<S: Clone + Send + Sync + 'static>(state: PublicState) -> Router<S> {
    Router::new()
        .route("/api/v1/collections", get(list_collections))
        .route("/api/v1/collections/{slug}/items", get(list_items))
        .route("/api/v1/collections/{slug}/items/{item}", get(get_item))
        .route("/api/v1/pages", get(list_pages))
        .route("/api/v1/pages/{*slug}", get(get_page))
        .route(
            "/graphql",
            get(crate::graphql::http_get).post(crate::graphql::http_post),
        )
        // Unknown /api/v1 paths still pass the public guard (rate limit).
        .route("/api/v1", any(not_found))
        .route("/api/v1/{*rest}", any(not_found))
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

async fn not_found() -> ApiError {
    ApiError::not_found()
}

/// Rate limit, method allow-list, CORS preflight and headers.
async fn guard(State(state): State<PublicState>, req: Request, next: Next) -> Response {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip().to_canonical())
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    let ip = client_ip(peer, req.headers(), state.trusted_proxy.as_ref());
    if !state.limiter.allow(ip) {
        return with_public_headers(ApiError::rate_limited().into_response());
    }
    let graphql = req.uri().path() == "/graphql";
    let allow = if graphql {
        "GET, POST, OPTIONS"
    } else {
        "GET, HEAD, OPTIONS"
    };
    let method = req.method().clone();
    if method == Method::OPTIONS {
        let mut res = StatusCode::NO_CONTENT.into_response();
        let h = res.headers_mut();
        h.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static(allow),
        );
        h.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("content-type, if-none-match"),
        );
        h.insert(
            header::ACCESS_CONTROL_MAX_AGE,
            HeaderValue::from_static("600"),
        );
        return with_public_headers(res);
    }
    let ok = method == Method::GET || method == Method::HEAD || (graphql && method == Method::POST);
    if !ok {
        let mut res = (
            StatusCode::METHOD_NOT_ALLOWED,
            Json(ErrorBody {
                error: "method_not_allowed",
                message: "the public API is read-only",
            }),
        )
            .into_response();
        res.headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static(allow));
        return with_public_headers(res);
    }
    // Held until the response is built: bounds public database use.
    let Ok(Ok(_slot)) =
        tokio::time::timeout(state.slot_wait, state.slots.clone().acquire_owned()).await
    else {
        return with_public_headers(busy());
    };
    with_public_headers(next.run(req).await)
}

/// 503 + Retry-After when every public slot is taken.
fn busy() -> Response {
    let mut res = (
        StatusCode::SERVICE_UNAVAILABLE,
        Json(ErrorBody {
            error: "busy",
            message: "too many requests in progress, retry shortly",
        }),
    )
        .into_response();
    res.headers_mut()
        .insert(header::RETRY_AFTER, HeaderValue::from_static("1"));
    res
}

fn with_public_headers(mut res: Response) -> Response {
    let h = res.headers_mut();
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, ANY_ORIGIN);
    h.insert(
        header::ACCESS_CONTROL_EXPOSE_HEADERS,
        HeaderValue::from_static("etag, retry-after"),
    );
    h.insert(ROBOTS, HeaderValue::from_static("noindex"));
    h.remove(header::SET_COOKIE);
    res
}

/// Which site this request reads. See the module docs.
pub(crate) async fn resolve_site(
    state: &PublicState,
    headers: &HeaderMap,
) -> Result<String, ApiError> {
    let sites = gesso_db::sites::list(&state.pool).await?;
    if let Some(want) = state.site.as_deref() {
        return sites
            .into_iter()
            .find(|s| s.id == want || s.domain.eq_ignore_ascii_case(want))
            .map(|s| s.id)
            .ok_or(ApiError::not_found());
    }
    if let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) {
        let bare = host.rsplit_once(':').map_or(host, |(h, _)| h);
        if let Some(site) = sites
            .iter()
            .find(|s| s.domain.eq_ignore_ascii_case(host))
            .or_else(|| sites.iter().find(|s| s.domain.eq_ignore_ascii_case(bare)))
        {
            return Ok(site.id.clone());
        }
    }
    match sites.as_slice() {
        [only] => Ok(only.id.clone()),
        _ => Err(ApiError::not_found()),
    }
}

/// JSON with a strong ETag; `304` when `If-None-Match` matches.
pub(crate) fn cached_json(headers: &HeaderMap, body: &Value) -> Response {
    let Ok(bytes) = serde_json::to_vec(body) else {
        return ApiError::internal().into_response();
    };
    let digest = Sha256::digest(&bytes);
    let mut tag = String::with_capacity(34);
    tag.push('"');
    for b in &digest[..16] {
        tag.push_str(&format!("{b:02x}"));
    }
    tag.push('"');
    let etag = HeaderValue::from_str(&tag).unwrap_or(HeaderValue::from_static("\"0\""));
    let fresh = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| {
            v.split(',')
                .map(|t| t.trim().trim_start_matches("W/"))
                .any(|t| t == tag || t == "*")
        });
    let mut res = if fresh {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        (
            [(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            )],
            bytes,
        )
            .into_response()
    };
    res.headers_mut().insert(header::ETAG, etag);
    res.headers_mut().insert(header::CACHE_CONTROL, CACHE);
    res
}

fn query_pairs(uri: &Uri) -> Result<Vec<(String, String)>, ApiError> {
    if uri.query().is_some_and(|q| q.len() > MAX_QUERY_LEN) {
        return Err(ApiError::bad_request("query string too long"));
    }
    Query::<Vec<(String, String)>>::try_from_uri(uri)
        .map(|q| q.0)
        .map_err(|_| ApiError::bad_request("invalid query string"))
}

async fn find_collection(
    state: &PublicState,
    headers: &HeaderMap,
    slug: &str,
) -> Result<Shape, ApiError> {
    validate_slug(slug, false).map_err(|_| ApiError::not_found())?;
    let site = resolve_site(state, headers).await?;
    published::public_schema(&state.pool, &site)
        .await?
        .into_iter()
        .find(|c| c.collection.slug == slug)
        .ok_or(ApiError::not_found())
}

async fn list_collections(
    State(state): State<PublicState>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Response, ApiError> {
    if !query_pairs(&uri)?.is_empty() {
        return Err(ApiError::bad_request("unknown parameter"));
    }
    let site = resolve_site(&state, &headers).await?;
    let schema = published::public_schema(&state.pool, &site).await?;
    let data: Vec<Value> = schema
        .iter()
        .map(|c| {
            json!({
                "slug": c.collection.slug,
                "name": c.collection.name,
                "fields": c.fields.iter().map(|f| json!({
                    "key": f.key,
                    "name": f.name,
                    "type": f.field_type.as_str(),
                    "required": f.required,
                    "filters": ops_for(f),
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(cached_json(&headers, &json!({ "data": data })))
}

async fn list_items(
    State(state): State<PublicState>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Response, ApiError> {
    let pairs = query_pairs(&uri)?;
    let collection = find_collection(&state, &headers, &slug).await?;
    let (mut params, cursor) = query::parse_list_params(&pairs, Some(&collection.fields))?;
    if let Some(c) = cursor {
        params.after = Some(decode_item_cursor(&c, params.sort).map_err(ApiError::bad_request)?);
    }
    let rows = published::list_items(
        &state.pool,
        &collection.collection.id,
        &ItemQuery {
            filters: params.filters,
            sort: params.sort,
            after: params.after,
            limit: params.limit + 1,
        },
    )
    .await?;
    let limit = usize::try_from(params.limit).unwrap_or(0);
    let next = (rows.len() > limit).then(|| encode_item_cursor(params.sort, &rows[limit - 1]));
    let data: Vec<Value> = rows
        .iter()
        .take(limit)
        .map(|i| item_json(i, &collection.fields))
        .collect();
    Ok(cached_json(
        &headers,
        &json!({ "data": data, "page": { "limit": params.limit, "nextCursor": next } }),
    ))
}

async fn get_item(
    State(state): State<PublicState>,
    Path((slug, item)): Path<(String, String)>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Response, ApiError> {
    if !query_pairs(&uri)?.is_empty() {
        return Err(ApiError::bad_request("unknown parameter"));
    }
    validate_slug(&item, false).map_err(|_| ApiError::not_found())?;
    let collection = find_collection(&state, &headers, &slug).await?;
    let found = published::item_by_slug(&state.pool, &collection.collection.id, &item)
        .await?
        .ok_or(ApiError::not_found())?;
    Ok(cached_json(
        &headers,
        &json!({ "data": item_json(&found, &collection.fields) }),
    ))
}

async fn list_pages(
    State(state): State<PublicState>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Response, ApiError> {
    let pairs = query_pairs(&uri)?;
    let (params, cursor) = query::parse_list_params(&pairs, None)?;
    let after = cursor
        .map(|c| decode_page_cursor(&c))
        .transpose()
        .map_err(ApiError::bad_request)?;
    let site = resolve_site(&state, &headers).await?;
    let rows =
        published::list_page_summaries(&state.pool, &site, after.as_deref(), params.limit + 1)
            .await?;
    let limit = usize::try_from(params.limit).unwrap_or(0);
    let next = (rows.len() > limit).then(|| encode_page_cursor(&rows[limit - 1].slug));
    let data: Vec<Value> = rows
        .iter()
        .take(limit)
        .map(|p| json!({ "slug": p.slug, "title": p.title, "publishedAt": p.published_at }))
        .collect();
    Ok(cached_json(
        &headers,
        &json!({ "data": data, "page": { "limit": params.limit, "nextCursor": next } }),
    ))
}

/// `/api/v1/pages/index` is the home page (published slug `""`). Other pages
/// are at their whole path, like `/api/v1/pages/docs/setup`.
async fn get_page(
    State(state): State<PublicState>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Response, ApiError> {
    if !query_pairs(&uri)?.is_empty() {
        return Err(ApiError::bad_request("unknown parameter"));
    }
    validate_path(&slug, false).map_err(|_| ApiError::not_found())?;
    let site = resolve_site(&state, &headers).await?;
    let mut page = None;
    if slug == "index" {
        page = published::page_by_slug(&state.pool, &site, "").await?;
    }
    if page.is_none() {
        page = published::page_by_slug(&state.pool, &site, &slug).await?;
    }
    if page.is_none() {
        let from = if slug == "index" { "" } else { slug.as_str() };
        if let Some(to) = gesso_db::redirects::resolve(&state.pool, &site, from).await? {
            if published::page_by_slug(&state.pool, &site, &to)
                .await?
                .is_some()
            {
                let loc = if to.is_empty() {
                    "/api/v1/pages/index".to_owned()
                } else {
                    format!("/api/v1/pages/{to}")
                };
                return Ok(
                    (StatusCode::MOVED_PERMANENTLY, [(header::LOCATION, loc)]).into_response()
                );
            }
        }
    }
    let page = page.ok_or(ApiError::not_found())?;
    let mut body = Map::new();
    body.insert("data".into(), page_json(page));
    Ok(cached_json(&headers, &Value::Object(body)))
}

/// Public JSON for a published page snapshot. Takes the page by value so the
/// tree is moved, not deep-copied (`json!` copies every node).
pub(crate) fn page_json(page: published::PublishedPage) -> Value {
    let mut tree = crate::render::tree_with_props(&page);
    crate::render::clean_rich_text(&mut tree);
    let mut out = Map::new();
    out.insert("slug".into(), page.slug.into());
    out.insert("title".into(), page.title.into());
    out.insert("publishedAt".into(), page.published_at.into());
    out.insert("seo".into(), Value::Object(page.seo));
    out.insert("tree".into(), tree);
    Value::Object(out)
}
