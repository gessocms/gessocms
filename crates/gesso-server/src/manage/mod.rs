//! `/api/v1/manage`: what a program may do with a key of a person.
//!
//! No route here has rules of its own. Each asks the same handler or query as
//! the editor, as the person of the key with the part of their rights that the
//! key was given, and puts the answer into the form of the API. So a write of
//! a key is checked, recorded and told to webhooks like one in the editor.
//!
//! [`ROUTES`] names every address with its scope, parameters and body. The
//! router is built from it, and a test holds `openapi.json` against it.

mod content;
mod door;
mod keys;
mod media;
#[cfg(test)]
mod openapi;
mod problem;
mod promote;
mod schema;
mod site;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use keys::router as key_routes;
pub(crate) use problem::{busy, shape};

use crate::auth::AuthUser;
use crate::host::switch;
use crate::http::rate_limit::{bucket_key, client_ip};
use crate::http::wire::{Fail, Res};
use crate::http::{ApiError, AppState, Turn};
use axum::body::{to_bytes, Body};
use axum::extract::{ConnectInfo, DefaultBodyLimit, RawPathParams, Request};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::middleware;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, MethodFilter, MethodRouter};
use axum::{Json, Router};
use gesso_core::scopes::Scope;
use gesso_db::api_keys::{self, ApiKey, Before, Call};
use gesso_db::DbError;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex, OnceLock};
use tower::ServiceExt;

pub(crate) const BASE: &str = "/api/v1/manage";

/// Every start of a key, so that a leaked one is recognised.
pub(crate) const KEY: &str = "gso_";

/// The largest body that is not a file.
const MAX_BODY: usize = 1024 * 1024;
/// The largest answer of the editor that is read.
const MAX_ANSWER: usize = 16 * 1024 * 1024;
/// The largest answer that is kept for a call with a name.
const MAX_KEPT: usize = 256 * 1024;
/// A call that began this long ago is not on its way any more. Every request
/// has less time than that.
const LOST_AFTER: i64 = 2 * 60 * 1000;

pub(crate) fn is_path(path: &str) -> bool {
    path.strip_prefix(BASE)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

type Step = for<'a> fn(&'a Ctx) -> Pin<Box<dyn Future<Output = Res<Answer>> + Send + 'a>>;
type Run = fn(Ctx) -> Pin<Box<dyn Future<Output = Res<Answer>> + Send>>;

/// What the body of a request has to be.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Takes {
    Nothing,
    /// An object with some of these keys.
    Json(&'static [&'static str]),
    /// The same for whole pages, which can be long.
    Long(&'static [&'static str]),
    /// A form with a file. It is handed on as it arrives.
    File,
}

struct Route {
    method: Method,
    path: &'static str,
    /// `None` for what every key may ask.
    scope: Option<Scope>,
    query: &'static [&'static str],
    takes: Takes,
    /// Sending it twice comes to the same as once, however far the first got.
    again: bool,
    run: Run,
}

macro_rules! route {
    ($method:ident $path:literal $scope:expr, $query:expr, $takes:expr, $again:literal, $run:path) => {
        Route {
            method: Method::$method,
            path: $path,
            scope: $scope,
            query: &$query,
            takes: $takes,
            again: $again,
            run: |ctx| Box::pin($run(ctx)),
        }
    };
}

use Scope::*;
use Takes::{File, Json as Keys, Long, Nothing};

const PART: [&str; 2] = ["limit", "cursor"];
const SEEN: Takes = Keys(&["seen"]);
const PLAN: Takes = Keys(&["at", "seen"]);
const COLLECTION: [&str; 7] = [
    "name",
    "slug",
    "singularName",
    "description",
    "route",
    "titleField",
    "settings",
];
const FIELD: [&str; 7] = [
    "name", "key", "type", "required", "position", "help", "options",
];

static ROUTES: &[Route] = &[
    route!(GET "/" None, [], Nothing, true, site::whoami),
    route!(GET "/pages" Some(ContentRead), PART, Nothing, true, content::list_pages),
    route!(POST "/pages" Some(ContentWrite), [], Keys(&["title", "slug"]), false, content::create_page),
    route!(GET "/pages/{page}" Some(ContentRead), [], Nothing, true, content::read),
    route!(PATCH "/pages/{page}" Some(ContentWrite), [],
        Keys(&["title", "slug", "seo", "changes", "content"]), true, content::change_page),
    route!(DELETE "/pages/{page}" Some(ContentWrite), [], Nothing, true, content::trash),
    route!(POST "/pages/{page}/restore" Some(ContentWrite), [], Nothing, true, content::restore),
    route!(GET "/pages/{page}/checks" Some(ContentRead), [], Nothing, true, content::checks),
    route!(POST "/pages/{page}/publish" Some(ContentPublish), [], SEEN, true, content::publish),
    route!(POST "/pages/{page}/unpublish" Some(ContentPublish), [], Nothing, true, content::unpublish),
    route!(PUT "/pages/{page}/schedule" Some(ContentPublish), [], PLAN, true, content::plan),
    route!(DELETE "/pages/{page}/schedule" Some(ContentPublish), [], Nothing, true, content::unplan),
    route!(GET "/pages/{page}/versions" Some(ContentRead), PART, Nothing, true, content::versions),
    route!(POST "/pages/{page}/versions/{version}/restore" Some(ContentWrite), [], Nothing, true, content::go_back),
    route!(GET "/collections" Some(SchemaRead), [], Nothing, true, schema::list),
    route!(POST "/collections" Some(SchemaWrite), [],
        Keys(&["name", "slug", "singularName", "description", "route", "pages"]), false, schema::create),
    route!(GET "/collections/{collection}" Some(SchemaRead), [], Nothing, true, schema::read),
    route!(PATCH "/collections/{collection}" Some(SchemaWrite), [], Keys(&COLLECTION), true, schema::change),
    route!(DELETE "/collections/{collection}" Some(SchemaWrite), [], Nothing, true, schema::delete),
    route!(POST "/collections/{collection}/fields" Some(SchemaWrite), [], Keys(&FIELD), false, schema::add_field),
    route!(PATCH "/collections/{collection}/fields/{field}" Some(SchemaWrite), [],
        Keys(&["name", "key", "type", "required", "position", "help", "options", "acceptLoss"]),
        true, schema::change_field),
    route!(DELETE "/collections/{collection}/fields/{field}" Some(SchemaWrite), [], Nothing, true, schema::delete_field),
    route!(GET "/collections/{collection}/items" Some(ContentRead),
        ["limit", "cursor", "q", "state", "sort", "filter"], Nothing, true, content::list_items),
    route!(POST "/collections/{collection}/items" Some(ContentWrite), [],
        Keys(&["slug", "data", "seo"]), true, content::create_item),
    route!(GET "/collections/{collection}/items/{item}" Some(ContentRead), [], Nothing, true, content::read),
    route!(PATCH "/collections/{collection}/items/{item}" Some(ContentWrite), [],
        Keys(&["slug", "data", "seo"]), true, content::change_item),
    route!(DELETE "/collections/{collection}/items/{item}" Some(ContentWrite), ["detach"], Nothing, true, content::trash),
    route!(POST "/collections/{collection}/items/{item}/restore" Some(ContentWrite), [], Nothing, true, content::restore),
    route!(GET "/collections/{collection}/items/{item}/checks" Some(ContentRead), [], Nothing, true, content::checks),
    route!(POST "/collections/{collection}/items/{item}/publish" Some(ContentPublish), [], SEEN, true, content::publish),
    route!(POST "/collections/{collection}/items/{item}/unpublish" Some(ContentPublish), [], Nothing, true, content::unpublish),
    route!(PUT "/collections/{collection}/items/{item}/schedule" Some(ContentPublish), [], PLAN, true, content::plan),
    route!(DELETE "/collections/{collection}/items/{item}/schedule" Some(ContentPublish), [], Nothing, true, content::unplan),
    route!(GET "/collections/{collection}/items/{item}/versions" Some(ContentRead), PART, Nothing, true, content::versions),
    route!(POST "/collections/{collection}/items/{item}/versions/{version}/restore" Some(ContentWrite), [], Nothing, true, content::go_back),
    route!(GET "/media" Some(MediaRead), ["limit", "cursor", "q", "kind"], Nothing, true, media::list),
    route!(POST "/media" Some(MediaWrite), [], File, true, media::upload),
    route!(GET "/media/{file}" Some(MediaRead), [], Nothing, true, media::read),
    route!(PATCH "/media/{file}" Some(MediaWrite), [], Keys(&["alt", "name", "captions"]), true, media::change),
    route!(DELETE "/media/{file}" Some(MediaWrite), [], Nothing, true, media::delete),
    route!(GET "/forms" Some(FormsRead), [], Nothing, true, site::forms),
    route!(GET "/forms/{form}/messages" Some(FormsRead), ["cursor"], Nothing, true, site::messages),
    route!(GET "/menu" Some(SiteRead), [], Nothing, true, site::menu),
    route!(PUT "/menu" Some(SiteWrite), [], Keys(&["links"]), true, site::set_menu),
    route!(GET "/redirects" Some(SiteRead), PART, Nothing, true, site::redirects),
    route!(POST "/redirects" Some(SiteWrite), [], Keys(&["from", "to"]), true, site::add_redirect),
    route!(DELETE "/redirects/{redirect}" Some(SiteWrite), [], Nothing, true, site::delete_redirect),
    route!(GET "/promotion" Some(ContentRead), [], Nothing, true, promote::manifest),
    route!(GET "/promotion/{kind}/{thing}" Some(ContentRead), ["live"], Nothing, true, promote::read),
    route!(POST "/promotions" Some(ContentWrite), [],
        Long(&["source", "things", "menu", "design", "look", "files", "check"]), false, promote::send),
    route!(POST "/promotions/{promotion}/publish" Some(ContentPublish), [], SEEN, true, promote::publish),
    route!(POST "/promotions/{promotion}/undo" Some(ContentWrite), [], Nothing, false, promote::undo),
    route!(GET "/status" Some(SiteRead), [], Nothing, true, site::status),
];

/// Every address with its methods, for the tests of the gate and for the demo.
pub(crate) fn listed() -> impl Iterator<Item = (&'static str, String)> {
    let full = |path: &str| match path {
        "/" => BASE.to_owned(),
        path => format!("{BASE}{path}"),
    };
    let own = ROUTES
        .iter()
        .map(move |r| (r.method.as_str(), full(r.path)));
    let all = ["GET", "POST", "PUT", "PATCH", "DELETE"];
    let unknown = all.map(|method| (method, format!("{BASE}/{{*rest}}")));
    own.chain([("GET", format!("{BASE}/openapi.json"))])
        .chain(unknown)
}

/// What all routes share.
struct Shared {
    /// The handlers of the editor without its door. Built with the first call,
    /// so that a site without keys has nothing of it.
    editor: OnceLock<Router>,
    rates: door::Rates,
}

pub(crate) fn router(state: &AppState) -> Router<AppState> {
    let shared = Arc::new(Shared {
        editor: OnceLock::new(),
        rates: door::Rates::default(),
    });
    let mut paths: BTreeMap<&str, Vec<&'static Route>> = BTreeMap::new();
    for route in ROUTES {
        paths.entry(route.path).or_default().push(route);
    }
    let (mut quick, mut files) = (Router::new(), Router::new());
    for (path, routes) in paths {
        let full = match path {
            "/" => BASE.to_owned(),
            path => format!("{BASE}{path}"),
        };
        let takes_files = routes
            .iter()
            .any(|route| matches!(route.takes, File | Long(_)));
        let mut methods = MethodRouter::new();
        for route in routes {
            let filter = MethodFilter::try_from(route.method.clone()).expect("a usual method");
            let (state, shared) = (state.clone(), shared.clone());
            methods = methods.on(filter, move |params: RawPathParams, request: Request| {
                serve(state.clone(), shared.clone(), route, params, request)
            });
        }
        let door = door::Door {
            state: state.clone(),
            shared: shared.clone(),
        };
        let methods = methods
            .route_layer(middleware::from_fn_with_state(door, door::open))
            .fallback(no_such_method);
        let of = if takes_files { &mut files } else { &mut quick };
        *of = Router::route(std::mem::take(of), &full, methods);
    }
    let quick = quick
        .route("/api/v1/manage/openapi.json", get(document))
        .route("/api/v1/manage/{*rest}", nowhere())
        .layer(crate::http::quick_timeout());
    // An upload has as long as one in the editor, and its own limit.
    let files = files
        .layer(DefaultBodyLimit::disable())
        .layer(crate::http::upload_timeout());
    quick.merge(files).layer(middleware::map_response(shape))
}

async fn document() -> Response {
    let kept = [(header::CACHE_CONTROL, "public, max-age=3600")];
    let json = [(header::CONTENT_TYPE, "application/json")];
    (kept, json, include_str!("openapi.json")).into_response()
}

/// Named one by one, so that the gate and the demo know them.
fn nowhere() -> MethodRouter<AppState> {
    get(no_such_address)
        .post(no_such_address)
        .put(no_such_address)
        .patch(no_such_address)
        .delete(no_such_address)
        .fallback(no_such_method)
}

async fn no_such_address() -> ApiError {
    ApiError::missing(
        "There is no such address in this API. /api/v1/manage/openapi.json lists all.",
    )
}

async fn no_such_method() -> Response {
    let body = json!({
        "error": "method_not_allowed",
        "message": "This address does not take that method. The Allow header names those it takes.",
    });
    (StatusCode::METHOD_NOT_ALLOWED, Json(body)).into_response()
}

/// A request that came through the door, with what its handler needs.
struct Ctx {
    state: AppState,
    key: ApiKey,
    editor: Router,
    /// Values of the address by name.
    params: BTreeMap<String, String>,
    query: Vec<(String, String)>,
    body: Map<String, Value>,
    /// The request with a file, which nobody has read yet.
    file: Mutex<Option<Request>>,
    /// The revision the caller has seen, from `If-Match`.
    seen: Option<i64>,
    /// Names this write in the history, so that it is applied once.
    batch: Option<String>,
    /// When it began, which with `batch` makes the same id every time.
    began: i64,
    /// An earlier try may have done all of it.
    repeated: bool,
    /// Whom the activity log names.
    ip: String,
    from: Option<ConnectInfo<SocketAddr>>,
    forwarded: Option<HeaderValue>,
}

/// What a handler has to say.
#[derive(Debug)]
struct Answer {
    status: StatusCode,
    body: Value,
    revision: Option<i64>,
}

impl Answer {
    fn of(data: Value) -> Self {
        Self::whole(json!({ "data": data }))
    }

    /// A part of a list, and where the next begins.
    fn part(data: Vec<Value>, limit: i64, next: Option<String>, total: Option<i64>) -> Self {
        let mut page = json!({ "limit": limit, "nextCursor": next });
        if let Some(total) = total {
            page["total"] = json!(total);
        }
        Self::whole(json!({ "data": data, "page": page }))
    }

    fn whole(body: Value) -> Self {
        Self {
            status: StatusCode::OK,
            body,
            revision: None,
        }
    }

    fn nothing() -> Self {
        Self {
            status: StatusCode::NO_CONTENT,
            ..Self::whole(Value::Null)
        }
    }

    fn made(self) -> Self {
        Self {
            status: StatusCode::CREATED,
            ..self
        }
    }

    fn at(self, revision: Option<i64>) -> Self {
        Self { revision, ..self }
    }

    fn kept(&self) -> Option<String> {
        let kept = json!({ "body": self.body, "revision": self.revision }).to_string();
        (kept.len() <= MAX_KEPT).then_some(kept)
    }

    fn from_kept(status: u16, kept: &str) -> Option<Self> {
        let mut kept: Value = serde_json::from_str(kept).ok()?;
        Some(Self {
            status: StatusCode::from_u16(status).ok()?,
            revision: kept["revision"].as_i64(),
            body: kept["body"].take(),
        })
    }
}

impl IntoResponse for Answer {
    fn into_response(self) -> Response {
        let mut response = match self.status {
            StatusCode::NO_CONTENT => self.status.into_response(),
            status => (status, Json(self.body)).into_response(),
        };
        if let Some(revision) = self.revision {
            let tag = HeaderValue::from_str(&format!("\"{revision}\""));
            response
                .headers_mut()
                .insert(header::ETAG, tag.expect("a number"));
        }
        response
    }
}

async fn serve(
    state: AppState,
    shared: Arc<Shared>,
    route: &'static Route,
    params: RawPathParams,
    request: Request,
) -> Response {
    let params = params
        .iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    match answer(state, shared, route, params, request).await {
        Ok(response) => response,
        Err(fail) => fail.into_response(),
    }
}

async fn answer(
    state: AppState,
    shared: Arc<Shared>,
    route: &'static Route,
    params: BTreeMap<String, String>,
    request: Request,
) -> Res<Response> {
    let key = request.extensions().get::<ApiKey>().cloned();
    let key = key.ok_or_else(ApiError::unauthorized)?;
    may(&key, route)?;
    let query = query(request.uri(), route.query)?;
    let headers = request.headers();
    let seen = seen(headers)?;
    let name = name(headers)?;
    let from: Option<ConnectInfo<SocketAddr>> = request.extensions().get().copied();
    let peer = from.map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |c| {
        c.0.ip().to_canonical()
    });
    let ip = bucket_key(client_ip(peer, headers, state.trusted_proxy.as_ref())).to_string();
    let forwarded = headers.get("x-forwarded-for").cloned();
    let editor = shared.editor.get_or_init(|| {
        let all = crate::http::editor_api_router(&state)
            .merge(crate::media::upload_router(&state))
            .layer(DefaultBodyLimit::max(MAX_BODY))
            .route_layer(middleware::from_fn_with_state(
                state.clone(),
                crate::auth::doors::ask,
            ));
        Router::new()
            .nest("/api/editor", all)
            .with_state(state.clone())
    });
    let mut ctx = Ctx {
        editor: editor.clone(),
        key,
        params,
        query,
        body: Map::new(),
        file: Mutex::new(None),
        seen,
        batch: None,
        began: gesso_db::now_ms(),
        repeated: false,
        ip,
        from,
        forwarded,
        state,
    };
    if route.takes == File {
        // A file is known by its content, so sending it again changes nothing.
        ctx.file = Mutex::new(Some(request));
        return Ok((route.run)(ctx).await?.into_response());
    }
    let mut hash = Sha256::new();
    if name.is_some() {
        hash.update(format!(
            "{} {}\n{seen:?}\n",
            request.method(),
            request.uri()
        ));
    }
    let is_json = is_json(request.headers());
    let most = match route.takes {
        Long(_) => crate::promote::routes::MAX_BODY,
        _ => MAX_BODY,
    };
    let bytes = to_bytes(request.into_body(), most)
        .await
        .map_err(|_| ApiError::payload_too_large())?;
    hash.update(&bytes);
    if let Keys(known) | Long(known) = route.takes {
        if !bytes.is_empty() {
            if !is_json {
                return Err(ApiError::unsupported_media_type().into());
            }
            ctx.body = object(&bytes, known)?;
        }
    } else if !bytes.is_empty() {
        return Err(ApiError::unprocessable("This address does not take a body.").into());
    }
    let Some(name) = name.filter(|_| !route.method.is_safe()) else {
        return Ok((route.run)(ctx).await?.into_response());
    };
    once(ctx, route, name, hash.finalize().into()).await
}

/// Carry out a call with a name of its own, or give the answer it had before.
async fn once(mut ctx: Ctx, route: &'static Route, name: String, hash: [u8; 32]) -> Res<Response> {
    let (pool, key) = (ctx.state.pool.clone(), ctx.key.id.clone());
    let call = |name| Call {
        key: &key,
        name,
        request_hash: &hash,
    };
    let refused = |status, error: &str, message: &str| {
        Fail::Body(
            status,
            Box::new(json!({ "error": error, "message": message })),
        )
    };
    match call(&name).begin(&pool, ctx.began).await? {
        Before::New => {}
        Before::Done(status, kept) => {
            let kept = kept.and_then(|kept| Answer::from_kept(status, &kept));
            let answer = kept.ok_or_else(|| {
                let message = "This was done before. Its answer was too long to keep. Read what is there now.";
                refused(StatusCode::CONFLICT, "done_before", message)
            })?;
            let again = [("idempotent-replayed", "true")];
            return Ok((again, answer).into_response());
        }
        Before::Other => {
            let message = "This Idempotency-Key was used for another request. Use a new one.";
            return Err(refused(
                StatusCode::UNPROCESSABLE_ENTITY,
                "key_reused",
                message,
            ));
        }
        Before::Begun(at) => {
            let lost = at < ctx.state.started_at * 1000 || at < ctx.began - LOST_AFTER;
            if !lost {
                let message = "The same request is on its way. Wait for its answer.";
                return Err(refused(StatusCode::CONFLICT, "in_progress", message));
            }
            if !route.again {
                let message = "The server stopped during this request, and it is not known whether it was done. Look, and use a new Idempotency-Key if it was not.";
                return Err(refused(StatusCode::CONFLICT, "outcome_unknown", message));
            }
            (ctx.began, ctx.repeated) = (at, true);
        }
    }
    let token = Sha256::digest(format!("{key}\n{name}"));
    ctx.batch = Some(token.iter().take(20).map(|b| format!("{b:02x}")).collect());
    let person = ctx.key.name.clone();
    // It goes on when the caller hangs up, so that its answer is there when
    // they ask again.
    let work = async move {
        let done = (route.run)(ctx).await;
        let call = Call {
            key: &key,
            name: &name,
            request_hash: &hash,
        };
        let noted = match &done {
            Ok(answer) => {
                let kept = answer.kept();
                call.done(&pool, answer.status.as_u16(), kept.as_deref())
                    .await
            }
            Err(_) => call.forget(&pool).await,
        };
        if let Err(error) = noted {
            tracing::warn!(%error, "could not note the end of a call with a name");
        }
        done
    };
    let work = async move { gesso_db::audit::through(&person, work).await };
    let done = tokio::spawn(work)
        .await
        .map_err(|_| ApiError::internal())??;
    Ok(done.into_response())
}

/// Forget named calls after a day, also of a key that nobody uses any more.
/// False when none is left.
pub(crate) async fn forget_calls(state: &AppState, now: i64) -> Result<bool, DbError> {
    let (any, mut old) = api_keys::known_calls(&state.pool, now).await?;
    if !old {
        return Ok(any);
    }
    while old {
        let mut tx = switch::turn(state).await?;
        old = api_keys::forget_old_in(&mut tx, now).await?;
        tx.commit().await?;
    }
    Ok(api_keys::known_calls(&state.pool, now).await?.0)
}

/// 403 unless the key has the scope, and the site or the collections it knows
/// are what this is about.
fn may(key: &ApiKey, route: &Route) -> Res<()> {
    let refused = |message: String, scope: Option<Scope>| {
        let mut body = json!({ "error": "scope", "message": message });
        if let Some(scope) = scope {
            body["scope"] = json!(scope);
        }
        Err(Fail::Body(StatusCode::FORBIDDEN, Box::new(body)))
    };
    let Some(scope) = route.scope else {
        return Ok(());
    };
    if !key.scopes.has(scope) {
        let message = format!("This key does not have the scope {}.", scope.as_str());
        return refused(message, Some(scope));
    }
    let person = &key.user;
    if scope.needs().is_some_and(|needed| !person.can(needed)) {
        let message = format!(
            "The person of this key may not do this any more, so the key may not either ({}).",
            scope.as_str()
        );
        return refused(message, Some(scope));
    }
    let whole = ["/pages", "/promotion"];
    let whole = whole.iter().any(|start| route.path.starts_with(start));
    if key.collections.is_some() && (!scope.fits_collections() || whole) {
        return refused(
            "This key only works with some collections. This is about the whole site.".to_owned(),
            None,
        );
    }
    Ok(())
}

/// The parameters, each known and at most once.
fn query(uri: &Uri, known: &[&str]) -> Res<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = Vec::new();
    for (name, value) in url::form_urlencoded::parse(uri.query().unwrap_or("").as_bytes()) {
        let base = name.split_once('[').map_or(&*name, |(base, _)| base);
        let bracket = base != name;
        if !known.contains(&base) || bracket != (base == "filter") {
            let message = "There is no such parameter here.";
            return Err(parameter(&name, message));
        }
        if out.iter().any(|(seen, _)| *seen == *name) {
            return Err(parameter(&name, "This parameter is there twice."));
        }
        out.push((name.into_owned(), value.into_owned()));
    }
    Ok(out)
}

/// 400 about one parameter.
fn parameter(name: &str, message: &str) -> Fail {
    let body = json!({ "error": "bad_parameter", "parameter": name, "message": message });
    Fail::Body(StatusCode::BAD_REQUEST, Box::new(body))
}

fn is_json(headers: &HeaderMap) -> bool {
    let kind = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok());
    let kind = kind.and_then(|v| v.split(';').next());
    kind.is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json"))
}

fn object(bytes: &[u8], known: &[&str]) -> Res<Map<String, Value>> {
    let body: Value = serde_json::from_slice(bytes).map_err(|err| {
        let message = format!("The body is not JSON: {err}.");
        let body = json!({ "error": "bad_json", "message": message });
        Fail::Body(StatusCode::BAD_REQUEST, Box::new(body))
    })?;
    let Value::Object(body) = body else {
        return Err(ApiError::unprocessable("The body has to be a JSON object.").into());
    };
    if let Some(key) = body.keys().find(|key| !known.contains(&key.as_str())) {
        let message = format!("There is no such key. Known are: {}.", known.join(", "));
        return Err(Fail::field(key.clone(), message));
    }
    Ok(body)
}

/// `If-Match`: the revision that a write is based on.
fn seen(headers: &HeaderMap) -> Res<Option<i64>> {
    let Some(value) = headers.get(header::IF_MATCH) else {
        return Ok(None);
    };
    let value = value.to_str().unwrap_or_default().trim();
    if value == "*" {
        return Ok(None);
    }
    let revision = value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .and_then(|number| number.parse().ok());
    match revision {
        Some(revision) => Ok(Some(revision)),
        // A tag of something else can never be the current one.
        None => Err(changed(None)),
    }
}

/// 412: what the caller has seen is not what is there.
fn changed(revision: Option<i64>) -> Fail {
    let body = json!({
        "error": "changed",
        "message": "This was changed since you read it. Read it again, then send your change with the new ETag.",
        "revision": revision,
    });
    Fail::Body(StatusCode::PRECONDITION_FAILED, Box::new(body))
}

fn name(headers: &HeaderMap) -> Res<Option<String>> {
    let Some(value) = headers.get("idempotency-key") else {
        return Ok(None);
    };
    let value = value.to_str().unwrap_or_default();
    match (1..=200).contains(&value.len()) {
        true => Ok(Some(value.to_owned())),
        false => Err(ApiError::bad_request(
            "An Idempotency-Key has 1 to 200 letters, digits and signs.",
        )
        .into()),
    }
}

impl Ctx {
    fn user(&self) -> AuthUser {
        AuthUser(self.key.user.clone())
    }

    fn site(&self) -> &str {
        &self.key.site_id
    }

    fn param(&self, name: &str) -> &str {
        self.params.get(name).map_or("", String::as_str)
    }

    fn asks(&self, name: &str) -> Option<&str> {
        let found = self.query.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.as_str())
    }

    /// The most entries of one answer.
    fn limit(&self) -> Res<i64> {
        const MOST: i64 = 100;
        let Some(raw) = self.asks("limit") else {
            return Ok(20);
        };
        let limit = raw.parse().ok().filter(|n| (1..=MOST).contains(n));
        limit.ok_or_else(|| parameter("limit", "Use a number from 1 to 100."))
    }

    fn text(&self, key: &str) -> Res<Option<&str>> {
        match self.body.get(key) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text)),
            Some(_) => Err(Fail::field(key.to_owned(), "This has to be a text.")),
        }
    }

    fn map(&self, key: &str) -> Res<Option<&Map<String, Value>>> {
        match self.body.get(key) {
            None => Ok(None),
            Some(Value::Object(map)) => Ok(Some(map)),
            Some(_) => Err(Fail::field(key.to_owned(), "This has to be an object.")),
        }
    }

    /// 412 when the caller has seen another revision than this. The write says
    /// the same once more in its transaction.
    fn check_seen(&self, now: i64) -> Res<()> {
        match self.seen {
            // A repeated write moved it on itself.
            Some(seen) if seen != now && !self.repeated => Err(changed(Some(now))),
            _ => Ok(()),
        }
    }

    /// Do it once more when somebody was faster than what it read itself. A
    /// caller who sent `If-Match` decides about that, and gets 412, unless the
    /// revision is still theirs.
    async fn settle(&self, step: Step) -> Res<Answer> {
        const TRIES: usize = 5;
        for _ in 1..TRIES {
            match step(self).await {
                Err(Fail::Body(StatusCode::PRECONDITION_FAILED, body))
                    if self.seen.is_none_or(|seen| body["revision"] == seen) => {}
                done => return done,
            }
        }
        step(self).await
    }

    /// One place at a time per person for what reads a lot, as in the editor.
    async fn turn(&self) -> Turn {
        self.state.heavy.turn(&self.key.user.user_id).await
    }

    fn request(&self, method: Method, path: &str) -> axum::http::request::Builder {
        let mut request = Request::builder()
            .method(method)
            .uri(format!("/api/editor{path}"))
            .extension(self.user());
        if let Some(from) = self.from {
            request = request.extension(from);
        }
        if let Some(forwarded) = &self.forwarded {
            request = request.header("x-forwarded-for", forwarded);
        }
        request
    }

    /// Ask a handler of the editor. What it refuses is the answer.
    async fn call(&self, method: Method, path: &str, body: Option<Value>) -> Res<Value> {
        let request = self
            .request(method, path)
            .header(header::CONTENT_TYPE, "application/json");
        let body = body.map_or_else(Body::empty, |body| Body::from(body.to_string()));
        let request = request.body(body).map_err(|_| ApiError::not_found())?;
        Ok(self.send(request).await?.1)
    }

    async fn send(&self, request: Request) -> Res<(StatusCode, Value)> {
        let response = self.editor.clone().oneshot(request).await;
        let response = response.unwrap_or_else(|never| match never {});
        let status = response.status();
        let bytes = to_bytes(response.into_body(), MAX_ANSWER).await;
        let bytes = bytes.map_err(|_| ApiError::internal())?;
        let body = match bytes.is_empty() {
            true => Value::Null,
            false => serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        };
        if status.is_success() {
            return Ok((status, body));
        }
        if body["error"].is_string() {
            return Err(Fail::Body(status, Box::new(body)));
        }
        tracing::error!(%status, "the editor refused a request of the API without a reason");
        Err(ApiError::internal().into())
    }
}

/// `feed_full` as `feedFull`. What people wrote stays as it is.
fn camel(value: Value) -> Value {
    keys_of(value, &camel_word)
}

fn camel_word(key: &str) -> String {
    let mut out = String::with_capacity(key.len());
    let mut up = false;
    for c in key.chars() {
        match c {
            '_' => up = true,
            c if up => {
                out.push(c.to_ascii_uppercase());
                up = false;
            }
            c => out.push(c),
        }
    }
    out
}

fn snake(value: Value) -> Value {
    keys_of(value, &|key| {
        let mut out = String::with_capacity(key.len() + 2);
        for c in key.chars() {
            if c.is_ascii_uppercase() {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        }
        out
    })
}

fn keys_of(value: Value, name: &dyn Fn(&str) -> String) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, value)| match key.as_str() {
                    // A value of a field, whose keys somebody made up.
                    "default" | "data" => (key, value),
                    _ => (name(&key), keys_of(value, name)),
                })
                .collect(),
        ),
        Value::Array(all) => Value::Array(all.into_iter().map(|one| keys_of(one, name)).collect()),
        other => other,
    }
}
