//! Public, read-only GraphQL at `/graphql`, generated from a site's
//! collections (see [`schema`]).
//!
//! - `GET ?query=&variables=&operationName=` or `POST application/json`
//!   with one `{query, variables, operationName}` object. Arrays (batches)
//!   are refused.
//! - Queries only; mutations and subscriptions do not exist and are refused
//!   before execution. Depth, selection, alias, directive and cost limits run
//!   first ([`limits`]), then async-graphql's own depth/complexity limits.
//! - Introspection is off unless `--graphql-introspection`. No playground.
//! - Rate limiting, CORS and method checks come from the public router guard.

mod limits;
mod schema;
#[cfg(test)]
mod tests;

use crate::api_rest::{cached_json, resolve_site, AsOf, Home, PublicState, Turn};
use axum::body::Body;
use axum::extract::{Query, Request, State};
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::Extension;
use gesso_core::content::Shape;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

/// Largest query document.
pub const MAX_QUERY_BYTES: usize = 8 * 1024;
/// Largest POST body (query + variables).
pub const MAX_BODY_BYTES: usize = 32 * 1024;
/// Sites whose schema is kept built.
const MAX_CACHED: usize = 64;

/// Built schemas, keyed by site and rebuilt when the collections change.
pub struct GraphqlState {
    introspection: bool,
    cache: Mutex<HashMap<String, Built>>,
}

struct Built {
    /// The collections it was last asked for with, and a hash of them.
    of: Arc<[Shape]>,
    /// The site has several languages, which a question can ask for.
    several: bool,
    print: u64,
    schema: async_graphql::dynamic::Schema,
}

impl GraphqlState {
    pub fn new(introspection: bool) -> Self {
        Self {
            introspection,
            cache: Mutex::new(HashMap::new()),
        }
    }

    fn schema_for(
        &self,
        collections: Arc<[Shape]>,
        site_id: &str,
        several: bool,
    ) -> Result<async_graphql::dynamic::Schema, Response> {
        {
            let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(built) = cache.get(site_id) {
                if built.several == several && Arc::ptr_eq(&built.of, &collections) {
                    return Ok(built.schema.clone());
                }
            }
        }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        format!("{several}{collections:?}").hash(&mut h);
        let print = h.finish();
        {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(built) = cache.get_mut(site_id) {
                if built.print == print {
                    built.of = collections;
                    built.several = several;
                    return Ok(built.schema.clone());
                }
            }
        }
        let schema = schema::build(&collections, several, self.introspection).map_err(|e| {
            tracing::error!(error = %e, "graphql schema build failed");
            crate::http::ApiError::internal().into_response()
        })?;
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() >= MAX_CACHED {
            cache.clear();
        }
        let built = Built {
            of: collections,
            several,
            print,
            schema: schema.clone(),
        };
        cache.insert(site_id.to_owned(), built);
        Ok(schema)
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GqlBody {
    query: String,
    #[serde(default, rename = "operationName")]
    operation_name: Option<String>,
    #[serde(default)]
    variables: Option<Value>,
    #[serde(default)]
    #[allow(dead_code)]
    extensions: Option<Value>,
}

fn gql_error(status: StatusCode, message: &str) -> Response {
    let mut res = (
        status,
        axum::Json(json!({ "errors": [{ "message": message }] })),
    )
        .into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}

/// `GET /graphql?query=...`
pub(crate) async fn http_get(
    State(state): State<PublicState>,
    Extension(turn): Extension<Turn>,
    Extension(now): Extension<AsOf>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    if uri.query().is_some_and(|q| q.len() > MAX_BODY_BYTES) {
        return gql_error(StatusCode::PAYLOAD_TOO_LARGE, "request too large");
    }
    let Ok(Query(pairs)) = Query::<Vec<(String, String)>>::try_from_uri(&uri) else {
        return gql_error(StatusCode::BAD_REQUEST, "invalid query string");
    };
    let mut query = None;
    let mut operation_name = None;
    let mut variables = None;
    for (k, v) in pairs {
        let slot = match k.as_str() {
            "query" => &mut query,
            "operationName" => &mut operation_name,
            "variables" => &mut variables,
            _ => return gql_error(StatusCode::BAD_REQUEST, "unknown parameter"),
        };
        if slot.replace(v).is_some() {
            return gql_error(StatusCode::BAD_REQUEST, "duplicate parameter");
        }
    }
    let Some(query) = query else {
        return gql_error(StatusCode::BAD_REQUEST, "missing query");
    };
    let variables = match variables.as_deref().map(serde_json::from_str::<Value>) {
        None => None,
        Some(Ok(v)) => Some(v),
        Some(Err(_)) => return gql_error(StatusCode::BAD_REQUEST, "variables must be JSON"),
    };
    execute(
        &state,
        (turn, now),
        &headers,
        GqlBody {
            query,
            operation_name,
            variables,
            extensions: None,
        },
        true,
    )
    .await
}

/// `POST /graphql` with `Content-Type: application/json`.
pub(crate) async fn http_post(
    State(state): State<PublicState>,
    Extension(turn): Extension<Turn>,
    Extension(now): Extension<AsOf>,
    req: Request,
) -> Response {
    let json_type = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json"));
    if !json_type {
        return gql_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "expected application/json",
        );
    }
    let (parts, body) = req.into_parts();
    let Ok(bytes) = axum::body::to_bytes(Body::new(body), MAX_BODY_BYTES).await else {
        return gql_error(StatusCode::PAYLOAD_TOO_LARGE, "request too large");
    };
    let value: Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        Err(_) => return gql_error(StatusCode::BAD_REQUEST, "invalid JSON"),
    };
    if value.is_array() {
        return gql_error(
            StatusCode::BAD_REQUEST,
            "batched requests are not supported",
        );
    }
    let body: GqlBody = match serde_json::from_value(value) {
        Ok(b) => b,
        Err(_) => return gql_error(StatusCode::BAD_REQUEST, "invalid GraphQL request"),
    };
    execute(&state, (turn, now), &parts.headers, body, false).await
}

async fn execute(
    state: &PublicState,
    (turn, now): (Turn, AsOf),
    headers: &HeaderMap,
    body: GqlBody,
    get: bool,
) -> Response {
    if body.query.len() > MAX_QUERY_BYTES {
        return gql_error(StatusCode::PAYLOAD_TOO_LARGE, "query too large");
    }
    let vars = match body.variables {
        None | Some(Value::Null) => Value::Object(Default::default()),
        Some(v @ Value::Object(_)) => v,
        Some(_) => return gql_error(StatusCode::BAD_REQUEST, "variables must be an object"),
    };
    let introspection = state.graphql.introspection;
    if let Err(msg) = limits::check(&body.query, &vars, introspection) {
        return gql_error(StatusCode::BAD_REQUEST, &msg);
    }
    let site = match resolve_site(state, now, headers).await {
        Ok(site) => site,
        Err(e) => return e.into_response(),
    };
    let collections = match now.collections(state, &site.id).await {
        Ok(collections) => collections,
        Err(e) => return crate::http::ApiError::from(e).into_response(),
    };
    let Home { base, tongues } = Home::of(state, &site);
    let schema = match (state.graphql).schema_for(collections, &site.id, tongues.several()) {
        Ok(s) => s,
        Err(res) => return res,
    };
    let mut request = async_graphql::Request::new(body.query)
        .variables(async_graphql::Variables::from_json(vars))
        .data(schema::GqlCtx {
            pool: state.pool.clone(),
            base,
            tongues,
            used: state.used.clone(),
            site_id: site.id,
            db: tokio::sync::Mutex::new(()),
            turn,
            read: 0.into(),
            related: 0.into(),
        });
    if let Some(name) = body.operation_name {
        request = request.operation_name(name);
    }
    let resp = schema.execute(request).await;
    let ok = resp.is_ok();
    let out = match serde_json::to_value(&resp) {
        Ok(v) => v,
        Err(_) => return crate::http::ApiError::internal().into_response(),
    };
    if get && ok {
        return cached_json(&out);
    }
    let mut res = axum::Json(out).into_response();
    res.headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    res
}
