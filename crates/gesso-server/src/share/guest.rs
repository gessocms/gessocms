//! The pages behind a link: a bar, the draft in a frame, and one page for
//! everything that a link does not show.

use super::{talk, words, ROOT};
use crate::auth::{ct_eq, hash_secret, opens_link};
use crate::http::{ApiError, AppState, ClientIp};
use crate::publish;
use axum::body::{to_bytes, Body};
use axum::extract::{Path, State};
use axum::http::header::{self, HeaderName, HeaderValue};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use gesso_core::content::Target;
use gesso_db::links::{self, Link};
use gesso_db::{drafts, now_ms, DbError};
use serde_json::json;
use sqlx::SqliteConnection;

/// The bar around a draft runs one script of ours, and frames nothing else.
const AROUND: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
    connect-src 'self'; frame-src 'self'; base-uri 'none'; form-action 'self'; \
    frame-ancestors 'none'";
/// A page that only says something. It can stand in the frame of the draft.
const PLAIN: &str = "default-src 'none'; style-src 'self'; base-uri 'none'; form-action 'self'; \
    frame-ancestors 'self'";

const SCRIPT: &str = include_str!("guest.js");
const STYLE: &str = include_str!("guest.css");

pub(crate) fn public_router() -> Router<AppState> {
    let one = Router::new()
        .route("/{token}", get(start))
        .route("/{token}/", get(start))
        .route("/{token}/{*path}", get(around))
        .route("/{token}/_page", get(front_page))
        .route("/{token}/_page/", get(front_page))
        .route("/{token}/_page/{*path}", get(page))
        .route("/{token}/_open", get(back).post(unlock))
        .route("/{token}/_comments", get(talk::read).post(talk::write))
        .route("/_guest.js", get(script))
        .route("/_guest.css", get(style));
    // `ROOT`, written out for the test that reads every address.
    Router::new().nest("/_preview", one)
}

async fn script() -> impl IntoResponse {
    asset("text/javascript; charset=utf-8", SCRIPT)
}

async fn style() -> impl IntoResponse {
    asset("text/css; charset=utf-8", STYLE)
}

/// Without a hash in the name, a browser has to ask after an update.
fn asset(kind: &'static str, body: &'static str) -> impl IntoResponse {
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "public, max-age=3600"),
    ];
    (headers, body)
}

/// Why a request behind a link gets something else than the draft.
pub(super) enum Refused {
    /// Unknown, run out, withdrawn, or its maker may not share this any more.
    Ended,
    Locked,
    Failed,
}

impl From<DbError> for Refused {
    fn from(err: DbError) -> Self {
        tracing::error!(error = %err, "could not read a preview link");
        Self::Failed
    }
}

impl From<sqlx::Error> for Refused {
    fn from(err: sqlx::Error) -> Self {
        DbError::from(err).into()
    }
}

/// The link of this address, if it shows something to whoever sent `headers`.
pub(super) async fn open(
    conn: &mut SqliteConnection,
    token: &str,
    headers: &HeaderMap,
) -> Result<Link, Refused> {
    let link = find(conn, token).await?;
    match &link.password_hash {
        Some(hash) if !has_key(headers, &link, token, hash) => Err(Refused::Locked),
        _ => Ok(link),
    }
}

pub(super) async fn find(conn: &mut SqliteConnection, token: &str) -> Result<Link, Refused> {
    let link = links::open_in(conn, &hash_secret(token)).await?;
    link.filter(|link| link.works(now_ms()))
        .ok_or(Refused::Ended)
}

/// What a page behind a link is made from.
pub(super) struct Spot {
    pub target: Target,
    /// Page of the list that is spread over pages.
    number: u32,
}

/// What is at `path` behind the link. `Err` holds whether the site might have
/// such a page: a link to one draft says nothing about the others.
pub(super) async fn spot(
    conn: &mut SqliteConnection,
    link: &Link,
    path: &str,
) -> Result<Option<Spot>, DbError> {
    let path = path.trim_matches('/');
    for (path, number) in readings(path) {
        let target = match &link.target {
            Some(own) => {
                let at = drafts::path_of(conn, own).await?;
                at.is_some_and(|at| at == path).then(|| own.clone())
            }
            None => drafts::at(conn, &link.site_id, path).await?,
        };
        if let Some(target) = target {
            return Ok(Some(Spot { target, number }));
        }
    }
    Ok(None)
}

/// `blog/page/2` is a page of its own or the second page of `blog`.
fn readings(path: &str) -> impl Iterator<Item = (&str, u32)> {
    let list = path.rsplit_once('/').and_then(|(list, number)| {
        let number = number.parse().ok().filter(|n| *n > 1)?;
        let list = match list {
            "page" => "",
            list => list.strip_suffix("/page")?,
        };
        Some((list, number))
    });
    [Some((path, 1)), list].into_iter().flatten()
}

async fn start(
    state: State<AppState>,
    Path(token): Path<String>,
    headers: HeaderMap,
) -> Result<Response, Response> {
    show_around(state, &token, None, &headers).await
}

async fn around(
    state: State<AppState>,
    Path((token, path)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Response> {
    show_around(state, &token, Some(&path), &headers).await
}

/// The bar with the draft at `path` below it, or the first one.
async fn show_around(
    State(state): State<AppState>,
    token: &str,
    path: Option<&str>,
    headers: &HeaderMap,
) -> Result<Response, Response> {
    let refused = |why| match why {
        Refused::Locked => ask(
            StatusCode::UNAUTHORIZED,
            token,
            path.unwrap_or_default(),
            None,
        ),
        why => refusal(why, token),
    };
    let mut conn = (state.pool.acquire().await).map_err(|err| refused(err.into()))?;
    let link = open(&mut conn, token, headers).await.map_err(refused)?;
    let first = async {
        Ok::<_, DbError>(match (&link.target, path) {
            (Some(target), _) => drafts::path_of(&mut conn, target).await?,
            (None, Some(path)) => Some(path.trim_matches('/').to_owned()),
            (None, None) => drafts::front(&mut conn, &link.site_id).await?,
        })
    };
    let first = first.await.map_err(|err| refused(err.into()))?;
    let Some(first) = first else {
        return Err(note(
            StatusCode::NOT_FOUND,
            words::MISSING,
            words::MISSING_WHY,
            None,
        ));
    };
    let site = gesso_db::sites::get_in(&mut conn, &link.site_id).await;
    let site = site.map_err(|err| refused(err.into()))?;
    let site = site.map(|site| site.name).unwrap_or_default();
    let frame = address(&format!("{ROOT}/{token}/_page"), &first);
    // A link to one draft says nothing about the others.
    let others = match link.target {
        Some(_) => Ok(Vec::new()),
        None => drafts::waiting_in(&mut conn, &link.site_id, MOST_LISTED).await,
    };
    let others = others.map_err(|err| refused(err.into()))?;
    let comments = if link.comments {
        comment_panel()
    } else {
        String::new()
    };
    let button = match link.comments {
        true => format!(
            r#"<button type="button" id="toggle" aria-expanded="false" aria-controls="comments" hidden>{}<span id="count"></span></button>"#,
            words::COMMENTS
        ),
        false => String::new(),
    };
    let texts: serde_json::Map<_, _> = words::SCRIPT
        .iter()
        .map(|(key, text)| ((*key).to_owned(), json!(text)))
        .collect();
    let body = format!(
        r#"<header><strong>{site}</strong><span class="badge">{badge}</span>{others}<span class="until">{until} <time datetime="{at}">{day}</time></span>{button}</header>
<main data-root="{ROOT}/{token}" data-words="{texts}"><iframe id="draft" title="{title}" src="{frame}"></iframe>{comments}</main>
<script src="{ROOT}/_guest.js"></script>"#,
        site = escape(&site),
        badge = words::BADGE,
        others = list_of(&others, &format!("{ROOT}/{token}")),
        until = words::UNTIL,
        at = link.expires_at,
        day = day(link.expires_at),
        token = escape(token),
        texts = escape(&serde_json::Value::Object(texts).to_string()),
        title = words::FRAME,
        frame = escape(&frame),
    );
    let title = format!("{} · {site}", words::BADGE);
    Ok(document(StatusCode::OK, &title, "around", &body, AROUND))
}

/// Most drafts that the bar leads to.
const MOST_LISTED: i64 = 50;

/// The way from one draft to the others that somebody should look at.
fn list_of(drafts: &[drafts::Waiting], root: &str) -> String {
    if drafts.is_empty() {
        return String::new();
    }
    let one = |draft: &drafts::Waiting| {
        let title = match draft.title.trim() {
            "" => words::UNTITLED,
            title => title,
        };
        format!(
            r#"<li><a href="{}">{}<small>/{}</small></a></li>"#,
            escape(&address(root, &draft.path)),
            escape(title),
            escape(&draft.path)
        )
    };
    let all: String = drafts.iter().map(one).collect();
    let name = words::DRAFTS;
    format!(r#"<details id="drafts"><summary>{name}</summary><ul>{all}</ul></details>"#)
}

/// `path` below `root`, with a slash at the end. It never leads out of there.
pub(super) fn address(root: &str, path: &str) -> String {
    let mut out = format!("{root}/");
    let parts = path.split('/');
    for part in parts.filter(|part| !matches!(*part, "" | "." | "..")) {
        out.extend(url::form_urlencoded::byte_serialize(part.as_bytes()));
        out.push('/');
    }
    out
}

fn comment_panel() -> String {
    format!(
        r#"<section id="comments" aria-label="{comments}" hidden><div class="head"><h2 id="about" tabindex="-1">{comments}</h2><button type="button" id="close">{close}</button></div>
<div id="threads" aria-live="polite"></div>
<form id="write"><label>{name}<input name="name" maxlength="60" autocomplete="name" required></label><label>{comment}<textarea name="body" maxlength="2000" rows="3" required></textarea></label><p id="at" class="at"><button type="button" id="point">{point}</button><span id="spot"></span></p><p class="hint">{who}</p><p id="said" role="status"></p><button type="submit" class="primary">{send}</button></form></section>"#,
        comments = words::COMMENTS,
        close = words::CLOSE,
        name = words::NAME,
        comment = words::COMMENT,
        who = words::WHO_READS,
        send = words::SEND,
        point = words::POINT,
    )
}

async fn front_page(
    state: State<AppState>,
    Path(token): Path<String>,
    headers: HeaderMap,
) -> Result<Response, Response> {
    show_page(state, &token, "", &headers).await
}

async fn page(
    state: State<AppState>,
    Path((token, path)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, Response> {
    show_page(state, &token, &path, &headers).await
}

/// Requests for drafts of one link that run or wait. A team that opens a link
/// at the same time fits, and the last of them waits for seconds, not minutes.
const MAX_WAITING: usize = 20;

/// The link as it is at this moment, and the draft at `path` behind it.
async fn found(
    state: &AppState,
    token: &str,
    path: &str,
    headers: &HeaderMap,
) -> Result<(Link, Spot), Response> {
    let refused = |why| refusal(why, token);
    let mut conn = (state.pool.acquire().await).map_err(|err| refused(err.into()))?;
    let link = open(&mut conn, token, headers).await.map_err(refused)?;
    let spot = spot(&mut conn, &link, path).await;
    match spot.map_err(|err| refused(err.into()))? {
        Some(spot) => Ok((link, spot)),
        None => Err(nothing_at(&link, token)),
    }
}

fn nothing_at(link: &Link, token: &str) -> Response {
    let (title, why) = match link.target {
        Some(_) => (words::ELSEWHERE, words::ELSEWHERE_WHY),
        None => (words::MISSING, words::MISSING_WHY),
    };
    let start = format!("{ROOT}/{token}/");
    note(
        StatusCode::NOT_FOUND,
        title,
        why,
        Some((&start, words::BACK)),
    )
}

/// The draft at `path` itself, for the frame.
async fn show_page(
    State(state): State<AppState>,
    token: &str,
    path: &str,
    headers: &HeaderMap,
) -> Result<Response, Response> {
    let refused = |why| refusal(why, token);
    let (link, _) = found(&state, token, path, headers).await?;
    // A page can take long to put together, so it stands in line. Only somebody
    // who has a link gets here, and all who share one have one place.
    let line = format!("link:{}", link.id);
    let Some(_turn) = state.heavy.shared_turn(&line, MAX_WAITING).await else {
        let mut busy = note(
            StatusCode::SERVICE_UNAVAILABLE,
            words::BUSY,
            words::BUSY_WHY,
            Some((&address(&format!("{ROOT}/{token}"), path), words::AGAIN)),
        );
        let soon = HeaderValue::from_static("5");
        busy.headers_mut().insert(header::RETRY_AFTER, soon);
        return Err(busy);
    };
    // The link may have ended while this request waited, and the draft moved.
    let (link, spot) = found(&state, token, path, headers).await?;
    let whole = link.target.is_none();
    let root = format!("{ROOT}/{token}/_page");
    let shown = publish::shown(&state, &spot.target, whole, spot.number, root).await;
    let shown = match shown {
        Ok(Some(shown)) => shown,
        Ok(None) => return Err(nothing_at(&link, token)),
        Err(_) => return Err(refused(Refused::Failed)),
    };
    let mut answer = (StatusCode::OK, shown.html).into_response();
    let policy = HeaderValue::from_str(&shown.policy).map_err(|_| refused(Refused::Failed))?;
    private(&mut answer, policy);
    Ok(answer)
}

/// What every page behind a link says to browsers and search engines.
fn private(answer: &mut Response, policy: HeaderValue) {
    let framed = policy
        .to_str()
        .is_ok_and(|policy| policy.contains("frame-ancestors 'self'"));
    let headers = answer.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(header::CONTENT_SECURITY_POLICY, policy);
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // The address opens the draft, so no other site gets to see it.
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static("noindex, nofollow, noarchive"),
    );
    if framed {
        headers.insert(
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("SAMEORIGIN"),
        );
    }
}

fn document(
    status: StatusCode,
    title: &str,
    class: &str,
    body: &str,
    policy: &'static str,
) -> Response {
    let html = format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="robots" content="noindex,nofollow"><title>{}</title><link rel="stylesheet" href="{ROOT}/_guest.css"></head><body class="{class}">{body}</body></html>"#,
        escape(title)
    );
    let mut answer = (status, html).into_response();
    private(&mut answer, HeaderValue::from_static(policy));
    answer
}

/// A page with one thing to say, and where to go from there.
fn note(status: StatusCode, title: &str, why: &str, next: Option<(&str, &str)>) -> Response {
    let next = next.map(|(to, text)| {
        let to = escape(to);
        format!(r#"<p><a href="{to}" target="_top">{text}</a></p>"#)
    });
    let body = format!(
        "<main><h1>{title}</h1><p>{why}</p>{}</main>",
        next.unwrap_or_default()
    );
    document(status, title, "note", &body, PLAIN)
}

fn refusal(why: Refused, token: &str) -> Response {
    match why {
        Refused::Ended => note(StatusCode::NOT_FOUND, words::ENDED, words::ENDED_WHY, None),
        Refused::Locked => ask(StatusCode::UNAUTHORIZED, token, "", None),
        Refused::Failed => note(
            StatusCode::SERVICE_UNAVAILABLE,
            words::FAILED,
            words::FAILED_WHY,
            None,
        ),
    }
}

/// Ask for the password, and go on to `path` with it. Says nothing about what
/// is behind it.
fn ask(status: StatusCode, token: &str, path: &str, problem: Option<&str>) -> Response {
    let (problem, described) = match problem {
        Some(problem) => (
            format!(r#"<p id="problem" class="problem" role="alert">{problem}</p>"#),
            r#" aria-invalid="true" aria-describedby="problem""#,
        ),
        None => (String::new(), ""),
    };
    let body = format!(
        r#"<main><h1>{}</h1><p>{}</p><form method="post" action="{ROOT}/{}/_open" target="_top"><input type="hidden" name="to" value="{}"><label>{}<input type="password" name="password" autocomplete="off" maxlength="200" required autofocus{described}></label>{problem}<button type="submit" class="primary">{}</button></form></main>"#,
        words::LOCKED,
        words::LOCKED_WHY,
        escape(token),
        escape(path),
        words::PASSWORD,
        words::OPEN,
    );
    document(status, words::LOCKED, "note", &body, PLAIN)
}

/// After a wrong password this address stays in the browser, and people load it
/// again or pass it on.
async fn back(Path(token): Path<String>) -> impl IntoResponse {
    to_start(&token, "")
}

fn to_start(token: &str, path: &str) -> (StatusCode, [(HeaderName, String); 2]) {
    let headers = [
        (header::LOCATION, address(&format!("{ROOT}/{token}"), path)),
        (header::CACHE_CONTROL, "no-store".to_owned()),
    ];
    (StatusCode::SEE_OTHER, headers)
}

async fn unlock(
    State(state): State<AppState>,
    Path(token): Path<String>,
    ClientIp(ip): ClientIp,
    body: Body,
) -> Result<Response, Response> {
    let mut conn = (state.pool.acquire().await).map_err(|err| refusal(err.into(), &token))?;
    let link = find(&mut conn, &token).await;
    let link = link.map_err(|why| refusal(why, &token))?;
    drop(conn);
    let Some(hash) = &link.password_hash else {
        return Ok(to_start(&token, "").into_response());
    };
    let body = to_bytes(body, 4 * 1024).await;
    let body = body.map_err(|_| ApiError::payload_too_large().into_response())?;
    let sent = |wanted: &str| {
        url::form_urlencoded::parse(&body)
            .find(|(name, _)| name == wanted)
            .map(|(_, value)| value.into_owned())
            .unwrap_or_default()
    };
    let (typed, to) = (sent("password"), sent("to"));
    match opens_link(&state, (&link.id, ip), typed, hash.clone()).await {
        Ok(true) => {}
        Ok(false) => {
            let wrong = Some(words::WRONG);
            return Err(ask(StatusCode::UNAUTHORIZED, &token, &to, wrong));
        }
        Err(busy) => {
            let mut page = ask(busy.status(), &token, &to, Some(words::TOO_OFTEN));
            if let Some(wait) = busy.headers().get(header::RETRY_AFTER) {
                page.headers_mut().insert(header::RETRY_AFTER, wait.clone());
            }
            return Err(page);
        }
    }
    let secure = if state.origin.starts_with("https://") {
        "; Secure"
    } else {
        ""
    };
    let cookie = format!(
        "{KEY}={}; Path={ROOT}/{token}; Max-Age={}; HttpOnly; SameSite=Lax{secure}",
        key(&link, &token, hash),
        (link.expires_at - now_ms()).max(0) / 1000,
    );
    let mut answer = to_start(&token, &to).into_response();
    if let Ok(cookie) = HeaderValue::from_str(&cookie) {
        answer.headers_mut().insert(header::SET_COOKIE, cookie);
    }
    Ok(answer)
}

const KEY: &str = "gesso_preview";

/// What a browser keeps once the password was right. Whoever has only the
/// address, or only a copy of the database, cannot work it out.
fn key(link: &Link, token: &str, password_hash: &str) -> String {
    let parts = format!("preview\n{}\n{token}\n{password_hash}", link.id);
    let hash = hash_secret(&parts);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn has_key(headers: &HeaderMap, link: &Link, token: &str, password_hash: &str) -> bool {
    let right = key(link, token, password_hash);
    let cookies = headers.get_all(header::COOKIE).iter();
    let cookies = cookies.filter_map(|value| value.to_str().ok());
    cookies
        .flat_map(|value| value.split(';'))
        .filter_map(|part| part.trim().strip_prefix(KEY)?.strip_prefix('='))
        .any(|value| ct_eq(value.as_bytes(), right.as_bytes()))
}

/// `2026-12-30`, until the script writes it as the guest would.
fn day(ms: i64) -> String {
    let text = crate::forms::csv::timestamp(ms);
    text.chars().take(10).collect()
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_goes_on_below_its_page() {
        let all = |path| readings(path).collect::<Vec<_>>();
        assert_eq!(all(""), [("", 1)]);
        assert_eq!(all("blog"), [("blog", 1)]);
        assert_eq!(all("blog/page/2"), [("blog/page/2", 1), ("blog", 2)]);
        assert_eq!(all("page/3"), [("page/3", 1), ("", 3)]);
        assert_eq!(all("blog/page/0"), [("blog/page/0", 1)]);
        assert_eq!(all("blog/other/2"), [("blog/other/2", 1)]);
    }
}
