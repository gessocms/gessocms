//! Public, read-only content API: REST under `/api/v1` (and GraphQL at
//! `/graphql`, see [`crate::graphql`]), generated from the collections schema.
//!
//! Guarantees:
//! - **Published only.** Every read goes through `gesso_db::published`, which
//!   reads published snapshots of pages and items. Collections that are kept
//!   out of the API are not listed, named or expanded. Items are serialized
//!   from the schema allow-list: no status, owner, audit or draft data.
//! - **Read-only, unauthenticated.** REST answers `GET`/`HEAD` only; GraphQL
//!   `GET` and `POST application/json` with queries only. Cookies are never
//!   read, so CORS is `*` without credentials.
//! - **Rate-limited per IP** with its own bucket ([`PublicApiConfig`]), separate
//!   from the editor/global limiter, which skips these paths. The few places
//!   for those who read at once are shared out by [`places`].
//! - **Cache-friendly.** `ETag` + `Cache-Control: public, max-age=60`;
//!   `If-None-Match` answers `304`.
//!
//! Site: `--public-site` (id or domain), else the site whose domain equals the
//! `Host` header, else the only site. Otherwise 404.

#[cfg(test)]
pub(crate) mod fixture;
mod json;
mod openapi;
mod places;
mod query;
#[cfg(test)]
pub(crate) mod tests;
mod tongues;

pub use json::{item_json, Expand, Expanded};
pub(crate) use places::Turn;
pub use places::{Busy, Places};
pub use query::{
    check_limit, decode_item_cursor, decode_page_cursor, encode_item_cursor, encode_page_cursor,
    expands, filter_key, find_named, ops_for, parse_op, sorts, typed_filter, DEFAULT_PAGE_SIZE,
};
pub(crate) use tongues::Tongues;

use crate::config::Config;
use crate::http::rate_limit::{bucket_key, client_ip};
use crate::http::{ApiError, ErrorBody, RateLimiter, Source};
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, Query, Request, State};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::{Method, StatusCode, Uri};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, MethodRouter};
use axum::{Extension, Json, Router};
use gesso_core::content::address::url_path;
use gesso_core::content::{validate_path, Field, FieldType, Shape, Site};
use gesso_core::languages::validate_item_slug;
use gesso_db::published::{self, ItemQuery, PagesIn, PublishedItem};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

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
    /// wait briefly, then get 503 + Retry-After. All but one of them can go to
    /// questions that look at every item of a collection.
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

/// How long a public request waits for a free place before 503.
const PLACE_WAIT: Duration = Duration::from_millis(500);
/// How long it may have one. An answer takes a few thousandths of a second, so
/// this ends only what would keep others out.
const PLACE_FOR: Duration = Duration::from_secs(5);

/// State behind the public routes. Not part of `AppState`: the public router
/// carries its own.
#[derive(Clone)]
pub struct PublicState {
    pub pool: sqlx::SqlitePool,
    pub limiter: Arc<RateLimiter>,
    pub trusted_proxy: Option<crate::config::TrustedProxies>,
    pub site: Option<String>,
    /// Address of a site that has none of its own (`GESSO_SITE_URL`).
    pub site_url: Option<String>,
    pub graphql: Arc<crate::graphql::GraphqlState>,
    /// Public requests in flight (see [`PublicApiConfig::public_concurrency`]).
    pub places: Places,
    pub place_wait: Duration,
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
            site_url: config.site_url.clone(),
            graphql: Arc::new(crate::graphql::GraphqlState::new(c.graphql_introspection)),
            places: Places::new(c.public_concurrency.clamp(1, 64)),
            place_wait: PLACE_WAIT,
        }
    }

    /// Where `site` is on the web, without a slash at the end. Empty while it
    /// has no address, so that links count from its root.
    pub(crate) fn base(&self, site: &Site) -> String {
        crate::publish::public_url(site, None, self.site_url.as_deref())
    }
}

/// Paths served by the public router (the global limiter skips them).
pub fn is_public_path(path: &str) -> bool {
    path == "/graphql" || path == "/api/v1" || path.starts_with("/api/v1/")
}

/// Everything `openapi.json` describes. A test holds the two together.
fn rest() -> [(&'static str, MethodRouter<PublicState>); 6] {
    [
        ("/api/v1/openapi.json", get(openapi::describe)),
        ("/api/v1/pages", get(list_pages)),
        ("/api/v1/pages/{*slug}", get(get_page)),
        ("/api/v1/collections", get(list_collections)),
        ("/api/v1/collections/{slug}/items", get(list_items)),
        ("/api/v1/collections/{slug}/items/{item}", get(get_item)),
    ]
}

/// The addresses in [`rest`], for the test that reads all others in the code.
#[cfg(test)]
pub(crate) fn listed() -> impl Iterator<Item = &'static str> {
    rest().into_iter().map(|(path, _)| path)
}

/// REST + GraphQL routes with their own state, ready to merge into the app.
pub fn router<S: Clone + Send + Sync + 'static>(state: PublicState) -> Router<S> {
    (rest().into_iter())
        .fold(Router::new(), |all, (path, get)| all.route(path, get))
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
async fn guard(State(state): State<PublicState>, mut req: Request, next: Next) -> Response {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|c| c.0.ip().to_canonical())
        .unwrap_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED));
    let ip = client_ip(peer, req.headers(), state.trusted_proxy.as_ref());
    let source = req.extensions().get().copied();
    if !state.limiter.allow(ip, source.unwrap_or(Source::Unsaid)) {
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
    let Some(turn) = state.places.turn(bucket_key(ip), state.place_wait).await else {
        return with_public_headers(busy());
    };
    req.extensions_mut().insert(turn.clone());
    let answer = tokio::time::timeout(PLACE_FOR, next.run(req)).await;
    with_public_headers(match answer {
        Ok(answer) if !turn.refused() => answer,
        _ => busy(),
    })
}

/// 503 + Retry-After when no place came free in time.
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
) -> Result<Site, ApiError> {
    let sites = gesso_db::sites::list(&state.pool).await?;
    if let Some(want) = state.site.as_deref() {
        return sites
            .into_iter()
            .find(|s| s.id == want || s.domain.eq_ignore_ascii_case(want))
            .ok_or(ApiError::not_found());
    }
    if let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) {
        let bare = host.rsplit_once(':').map_or(host, |(h, _)| h);
        if let Some(site) = sites
            .iter()
            .find(|s| s.domain.eq_ignore_ascii_case(host))
            .or_else(|| sites.iter().find(|s| s.domain.eq_ignore_ascii_case(bare)))
        {
            return Ok(site.clone());
        }
    }
    match sites.as_slice() {
        [only] => Ok(only.clone()),
        _ => Err(ApiError::not_found()),
    }
}

/// JSON with a strong ETag; `304` when `If-None-Match` matches.
pub(crate) fn cached_json(headers: &HeaderMap, body: &Value) -> Response {
    match serde_json::to_vec(body) {
        Ok(bytes) => cached(headers, bytes.into()),
        Err(_) => ApiError::internal().into_response(),
    }
}

fn cached(headers: &HeaderMap, bytes: Bytes) -> Response {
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

/// Where answers about a site lead, and its languages.
pub(crate) struct Home {
    pub base: String,
    pub tongues: Tongues,
}

impl Home {
    pub fn of(state: &PublicState, site: &Site) -> Self {
        Self {
            base: state.base(site),
            tongues: Tongues::of(site),
        }
    }
}

/// The public collections of the site that was asked for, and its address.
async fn open(state: &PublicState, headers: &HeaderMap) -> Result<(Vec<Shape>, Home), ApiError> {
    let site = resolve_site(state, headers).await?;
    let schema = published::public_schema(&state.pool, &site.id).await?;
    Ok((schema, Home::of(state, &site)))
}

fn find_collection<'a>(schema: &'a [Shape], slug: &str) -> Result<&'a Shape, ApiError> {
    let found = schema.iter().find(|c| c.collection.slug == slug);
    found.ok_or(ApiError::not_found())
}

async fn list_collections(
    State(state): State<PublicState>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Response, ApiError> {
    if !query_pairs(&uri)?.is_empty() {
        return Err(ApiError::bad_request("unknown parameter"));
    }
    let (schema, _) = open(&state, &headers).await?;
    let public = |slug: &&str| schema.iter().any(|c| c.collection.slug == **slug);
    let field = |f: &Field| {
        let mut out = json!({
            "key": f.key,
            "name": f.name,
            "type": f.field_type.as_str(),
            "required": f.required,
            "filters": ops_for(f),
            "sort": sorts(f),
            "expand": expands(f),
        });
        // A collection that is not public is not named either.
        if let Some(to) = f.refers_to().filter(public) {
            out["collection"] = json!(to);
        }
        if f.field_type == FieldType::Select {
            let options = f.options.options.iter().map(|o| {
                let label = if o.label.is_empty() {
                    &o.value
                } else {
                    &o.label
                };
                json!({ "value": o.value, "label": label })
            });
            out["options"] = options.collect();
            out["multiple"] = json!(f.options.multiple);
        }
        out
    };
    let data: Vec<Value> = schema
        .iter()
        .map(|c| {
            json!({
                "slug": c.collection.slug,
                "name": c.collection.name,
                "fields": c.fields.iter().map(field).collect::<Vec<_>>(),
            })
        })
        .collect();
    Ok(cached_json(&headers, &json!({ "data": data })))
}

/// [`item_json`] of each item, with the fields in `expand` put in place of
/// their ids.
async fn items_json(
    state: &PublicState,
    schema: &[Shape],
    shape: &Shape,
    home: &Home,
    expand: &[Expand<'_>],
    items: &[PublishedItem],
) -> Result<Vec<Value>, ApiError> {
    let base = &*home.base;
    let mut expanded = Expanded::load(&state.pool, schema, base, expand, items, "").await?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let mut json = item_json(item, shape, base);
        for Expand { field, .. } in expand {
            json["data"][&field.key] = expanded.of(field, item)?;
        }
        out.push(json);
    }
    home.tongues.items(&state.pool, base, &mut out).await?;
    Ok(out)
}

async fn list_items(
    State(state): State<PublicState>,
    Extension(turn): Extension<Turn>,
    Path(slug): Path<String>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Response, ApiError> {
    let pairs = query_pairs(&uri)?;
    let (schema, home) = open(&state, &headers).await?;
    let shape = find_collection(&schema, &slug)?;
    let mut params = query::parse_list_params(&pairs, Some(&shape.fields))?;
    let folder = home.tongues.folder(params.language.as_deref());
    let folder = folder.map_err(ApiError::bad_request)?;
    let after = (params.cursor)
        .map(|c| decode_item_cursor(&c, params.sort))
        .transpose()
        .map_err(ApiError::bad_request)?;
    find_named(&state.pool, &schema, &mut params.filters).await?;
    let id = &shape.collection.id;
    let query = ItemQuery {
        filters: params.filters,
        sort: params.sort,
        after,
        folder: folder.as_deref(),
        limit: params.limit,
        count: true,
    };
    if query.looks_at_all() {
        // The guard answers instead of this.
        turn.long().await.map_err(|Busy| ApiError::internal())?;
    }
    let found = published::list_items(&state.pool, id, &query).await?;
    let rows = found.items;
    let last = rows.last().filter(|_| found.more);
    let next = last.map(|last| encode_item_cursor(params.sort, last));
    let data = items_json(&state, &schema, shape, &home, &params.expand, &rows).await?;
    let page = json!({ "limit": params.limit, "nextCursor": next, "total": found.total });
    Ok(cached_json(
        &headers,
        &json!({ "data": data, "page": page }),
    ))
}

async fn get_item(
    State(state): State<PublicState>,
    Path((slug, item)): Path<(String, String)>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Response, ApiError> {
    let pairs = query_pairs(&uri)?;
    let expand = match pairs.as_slice() {
        [] => "",
        [(key, value)] if key == "expand" => value,
        _ => return Err(ApiError::bad_request("unknown parameter")),
    };
    validate_item_slug(&item).map_err(|_| ApiError::not_found())?;
    let (schema, home) = open(&state, &headers).await?;
    let shape = find_collection(&schema, &slug)?;
    let expand = query::parse_expand(expand, &shape.fields)?;
    let found = published::item_by_slug(&state.pool, &shape.collection.id, &item)
        .await?
        .ok_or(ApiError::not_found())?;
    let data = items_json(&state, &schema, shape, &home, &expand, &[found]).await?;
    Ok(cached_json(&headers, &json!({ "data": data.first() })))
}

async fn list_pages(
    State(state): State<PublicState>,
    headers: HeaderMap,
    uri: Uri,
) -> Result<Response, ApiError> {
    let pairs = query_pairs(&uri)?;
    let params = query::parse_list_params(&pairs, None)?;
    let after = (params.cursor)
        .map(|c| decode_page_cursor(&c))
        .transpose()
        .map_err(ApiError::bad_request)?;
    let site = resolve_site(&state, &headers).await?;
    let Home { base, tongues } = Home::of(&state, &site);
    let folder = tongues.folder(params.language.as_deref());
    let folder = folder.map_err(ApiError::bad_request)?;
    let only = folder.as_deref().map(|folder| tongues.pages_in(folder));
    let after = after.as_deref();
    let (rows, total) = pages_of(&state.pool, &site.id, only, after, params.limit + 1).await?;
    let limit = usize::try_from(params.limit).unwrap_or(0);
    let next = (rows.len() > limit).then(|| encode_page_cursor(&rows[limit - 1].slug));
    let mut data: Vec<Value> = rows
        .iter()
        .take(limit)
        .map(|p| page_summary_json(p, &base))
        .collect();
    tongues.pages(&state.pool, &base, &mut data).await?;
    Ok(cached_json(
        &headers,
        &json!({ "data": data, "page": { "limit": params.limit, "nextCursor": next, "total": total } }),
    ))
}

/// Some of the pages, and how many there are in all.
async fn pages_of(
    pool: &sqlx::SqlitePool,
    site: &str,
    only: Option<PagesIn<'_>>,
    after: Option<&str>,
    limit: i64,
) -> Result<(Vec<published::PublishedPageSummary>, i64), gesso_db::DbError> {
    Ok(match only {
        Some(only) => (
            published::list_page_summaries_in(pool, site, only, after, limit).await?,
            published::count_pages_in(pool, site, only).await?,
        ),
        None => (
            published::list_page_summaries(pool, site, after, limit).await?,
            published::count_pages(pool, site).await?,
        ),
    })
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
        page = published::page_by_slug(&state.pool, &site.id, "").await?;
    }
    if page.is_none() {
        page = published::page_by_slug(&state.pool, &site.id, &slug).await?;
    }
    if page.is_none() {
        let from = if slug == "index" { "" } else { slug.as_str() };
        if let Some(to) = gesso_db::redirects::resolve(&state.pool, &site.id, from).await? {
            if published::page_by_slug(&state.pool, &site.id, &to)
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
    let Home { base, tongues } = Home::of(&state, &site);
    let mut data = [page_json(page, &base)];
    tongues.pages(&state.pool, &base, &mut data).await?;
    let [data] = data;
    body.insert("data".into(), data);
    Ok(cached_json(&headers, &Value::Object(body)))
}

/// A page in a list, without its tree.
pub(crate) fn page_summary_json(page: &published::PublishedPageSummary, base: &str) -> Value {
    json!({
        "slug": page.slug,
        "url": format!("{base}{}", url_path(&page.slug)),
        "title": page.title,
        "publishedAt": page.published_at,
    })
}

/// Public JSON for a published page snapshot. Takes the page by value so the
/// tree is moved, not deep-copied (`json!` copies every node).
pub(crate) fn page_json(page: published::PublishedPage, base: &str) -> Value {
    let mut tree = crate::render::tree_with_props(&page);
    crate::render::clean_rich_text(&mut tree);
    let mut out = Map::new();
    out.insert(
        "url".into(),
        format!("{base}{}", url_path(&page.slug)).into(),
    );
    out.insert("slug".into(), page.slug.into());
    out.insert("title".into(), page.title.into());
    out.insert("publishedAt".into(), page.published_at.into());
    out.insert("seo".into(), Value::Object(page.seo));
    out.insert("tree".into(), tree);
    Value::Object(out)
}
