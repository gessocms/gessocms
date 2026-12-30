//! Two switches for the whole server: nothing may be changed, and visitors get
//! no site.
//!
//! The owners have theirs, in the database. Whoever runs the server has another
//! pair, in a file beside it, which `gesso switch` writes while the server runs
//! and which no owner can turn back. Neither is part of a backup that is put in
//! place: a site that was closed to be moved is open where it arrives.

use crate::api_rest::{is_public_path, with_public_headers};
use crate::auth::AuthUser;
use crate::config::Config;
use crate::http::wire::{Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Request, State};
use axum::http::{header, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::roles::Permission;
use gesso_db::DbError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::Notify;

/// `meta` key of what the owners chose.
pub(crate) const KEY: &str = "switch";
pub(crate) const FILE: &str = "switch.json";
/// The file is looked for at most this often.
const LOOK: Duration = Duration::from_secs(1);
/// How often it is looked for when nobody asks for anything and work waits for
/// it to say something else. All that waits looks at the same moment.
const SELDOM: Duration = Duration::from_secs(30);
const MAX_MESSAGE: usize = 200;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct Flags {
    pub read_only: bool,
    pub offline: bool,
    /// Shown to visitors while it is offline, and in the editor.
    pub message: String,
}

impl Flags {
    fn is_on(&self) -> bool {
        self.read_only || self.offline
    }
}

pub(crate) struct Switch {
    file: PathBuf,
    owners: RwLock<Flags>,
    host: Mutex<(Option<Instant>, Flags)>,
    /// See [`Stopped`].
    restoring: AtomicBool,
    /// Rings when something may be changed again.
    opened: Notify,
}

/// What holds now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Now {
    pub owners: Flags,
    pub host: Flags,
    /// A backup is about to take the place of everything.
    pub restoring: bool,
}

impl Now {
    pub(crate) fn read_only(&self) -> bool {
        self.owners.read_only || self.host.read_only || self.restoring
    }

    /// Why nothing may be changed.
    fn refusal(&self) -> ApiError {
        match self.restoring {
            true => ApiError::restoring(),
            false => ApiError::read_only(),
        }
    }

    pub(crate) fn offline(&self) -> bool {
        self.owners.offline || self.host.offline
    }

    fn message(&self) -> &str {
        match self.host.is_on() && !self.host.message.is_empty() {
            true => &self.host.message,
            false => &self.owners.message,
        }
    }

    /// For the people in the editor. `None` while nothing is switched.
    pub(crate) fn told(&self) -> Option<Value> {
        (self.read_only() || self.offline()).then(|| {
            json!({
                "readOnly": self.read_only(),
                "offline": self.offline(),
                "message": self.message(),
                "byHost": self.host.is_on(),
            })
        })
    }
}

impl Switch {
    pub(crate) fn new(config: &Config) -> Self {
        Self {
            file: config.data_dir.join(FILE),
            owners: RwLock::default(),
            host: Mutex::default(),
            restoring: AtomicBool::new(false),
            opened: Notify::new(),
        }
    }

    /// Read what the owners chose, once at the start.
    pub(crate) async fn load(&self, pool: &sqlx::SqlitePool) -> Result<(), DbError> {
        let stored = gesso_db::meta::get(pool, KEY).await?;
        self.set(stored.and_then(|s| serde_json::from_str(&s).ok()));
        Ok(())
    }

    fn set(&self, flags: Option<Flags>) {
        *self.owners.write().unwrap_or_else(|e| e.into_inner()) = flags.unwrap_or_default();
        self.opened.notify_waiters();
    }

    fn host(&self) -> MutexGuard<'_, (Option<Instant>, Flags)> {
        self.host.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// As if the file had just been read.
    #[cfg(test)]
    pub(crate) fn set_host(&self, flags: Flags) {
        *self.host() = (Some(Instant::now()), flags);
    }

    /// Whoever runs the server has it closed to changes, not the owners.
    pub(crate) fn held_by_host(&self) -> bool {
        self.now().host.read_only
    }

    pub(crate) fn now(&self) -> Now {
        let owners = self.owners.read().unwrap_or_else(|e| e.into_inner());
        let owners = owners.clone();
        Now {
            owners,
            host: self.looked_at().1.clone(),
            restoring: self.restoring.load(Ordering::Acquire),
        }
    }

    /// As it is nearly always. Every visit asks.
    pub(crate) fn is_nothing_on(&self) -> bool {
        let owners = self.owners.read().unwrap_or_else(|e| e.into_inner());
        !owners.is_on() && !self.looked_at().1.is_on() && !self.restoring.load(Ordering::Acquire)
    }

    /// The switches of the host, with a look at the file when it is time for one.
    fn looked_at(&self) -> MutexGuard<'_, (Option<Instant>, Flags)> {
        let mut host = self.host();
        if host.0.is_none_or(|at| at.elapsed() >= LOOK) {
            let was = host.1.read_only;
            *host = (Some(Instant::now()), read(&self.file));
            if was && !host.1.read_only {
                self.opened.notify_waiters();
            }
        }
        host
    }

    /// Work of the server itself waits here while nothing may change. A site can
    /// stay closed for months, so this does nothing until somebody opens it.
    /// Nobody tells the server about `gesso switch`: the next request finds out,
    /// or one look at the file every half minute.
    pub(crate) async fn writable(&self) {
        loop {
            let mut opened = std::pin::pin!(self.opened.notified());
            // From here on nothing is missed.
            opened.as_mut().enable();
            let now = self.now();
            if !now.read_only() {
                return;
            }
            // While the owners have it closed, the file changes nothing.
            if now.owners.read_only || now.restoring {
                opened.await;
                continue;
            }
            tokio::select! {
                () = opened => {}
                () = tokio::time::sleep(crate::alarm::until_next(SELDOM)) => {}
            }
        }
    }

    /// Ask again once the turn at the database has come, in a request that can
    /// take long: the door was open when it came in.
    pub(crate) fn still_open(&self) -> Result<(), ApiError> {
        match self.now().read_only() {
            true => Err(self.now().refusal()),
            false => Ok(()),
        }
    }
}

/// Nothing is changed any more while somebody holds this, neither by people nor by
/// the server: a backup is made of what is here, and another one takes its
/// place. Everything that was answered as saved is in the first one.
pub(crate) struct Stopped {
    switch: Arc<Switch>,
    shut: gesso_db::Shut,
}

impl Stopped {
    /// `last` is the last transaction before it.
    pub(crate) async fn after(state: &AppState, last: gesso_db::Tx) -> Result<Self, DbError> {
        // Requests that are in already wait for their turn, and find it shut.
        let shut = gesso_db::Shut::after(last).await?;
        let switch = Arc::clone(&state.switch);
        switch.restoring.store(true, Ordering::Release);
        Ok(Self { switch, shut })
    }

    /// For what has to be written down about it.
    pub(crate) async fn begin(&self, pool: &sqlx::SqlitePool) -> Result<gesso_db::Tx, DbError> {
        self.shut.begin(pool).await
    }
}

impl Drop for Stopped {
    fn drop(&mut self) {
        self.switch.restoring.store(false, Ordering::Release);
        self.switch.opened.notify_waiters();
    }
}

/// A turn at the database for work of the server itself. While nobody can
/// change anything it waits. The switch is stored in a transaction too, so
/// nothing is written after that one.
pub(crate) async fn turn(state: &AppState) -> Result<gesso_db::Tx, DbError> {
    loop {
        state.switch.writable().await;
        let tx = match gesso_db::begin_immediate(&state.pool).await {
            // The switch says so in a moment.
            Err(DbError::Shut) => {
                tokio::time::sleep(LOOK).await;
                continue;
            }
            tx => tx?,
        };
        // Switched on while this waited for its turn.
        if !state.switch.now().read_only() {
            return Ok(tx);
        }
    }
}

/// A file that cannot be read says nothing. It would be a pity to close a site
/// for a comma.
fn read(file: &Path) -> Flags {
    let Ok(text) = std::fs::read(file) else {
        return Flags::default();
    };
    serde_json::from_slice(&text).unwrap_or_else(|error| {
        tracing::warn!(%error, file = %file.display(), "this file is not valid and counts as off");
        Flags::default()
    })
}

// ------------------------------------------------------------------- the CLI

#[derive(Debug, Clone, clap::Args)]
pub struct SwitchArgs {
    /// Nobody can change anything: no edits, no uploads, no answers to forms.
    /// Signing in and backups still work.
    #[arg(long, value_name = "on|off", value_parser = on_or_off, action = clap::ArgAction::Set)]
    read_only: Option<bool>,

    /// Visitors get a short page instead of the site. The editor stays.
    #[arg(long, value_name = "on|off", value_parser = on_or_off, action = clap::ArgAction::Set)]
    offline: Option<bool>,

    /// A sentence for visitors and for people in the editor.
    #[arg(long, value_name = "TEXT")]
    message: Option<String>,
}

fn on_or_off(text: &str) -> Result<bool, String> {
    match text {
        "on" => Ok(true),
        "off" => Ok(false),
        _ => Err("say on or off".into()),
    }
}

/// `gesso switch`: works while the server runs, and tells what holds.
pub async fn run_cli(config: &Config, args: SwitchArgs) -> Result<(), Box<dyn std::error::Error>> {
    if !config.data_dir.is_dir() {
        return Err(format!("there is no folder {}", config.data_dir.display()).into());
    }
    let file = config.data_dir.join(FILE);
    let mut flags = read(&file);
    let changed = args.read_only.is_some() || args.offline.is_some() || args.message.is_some();
    flags.read_only = args.read_only.unwrap_or(flags.read_only);
    flags.offline = args.offline.unwrap_or(flags.offline);
    if let Some(message) = args.message {
        flags.message = clean(&message);
    }
    if !flags.is_on() {
        flags = Flags::default();
    }
    if changed {
        write(&file, &flags)?;
    }
    let owners = match config.database().file() {
        Some(database) => gesso_db::open::peek(&database, KEY).await,
        None => None,
    };
    let owners = owners.and_then(|text| serde_json::from_str(&text).ok());
    print!("{}", report(&flags, &owners.unwrap_or_default()));
    Ok(())
}

/// What was switched here, and what the owners have on beside it: this command
/// does not end that, so whoever says `off` has to hear that it goes on.
pub(super) fn report(here: &Flags, owners: &Flags) -> String {
    let line = |here, owners| match (here, owners) {
        (true, _) => "on",
        (false, true) => "on, by an owner",
        (false, false) => "off",
    };
    let mut out = format!(
        "read-only  {}\noffline    {}\n",
        line(here.read_only, owners.read_only),
        line(here.offline, owners.offline)
    );
    if !here.message.is_empty() {
        out.push_str(&format!("message    {}\n", here.message));
    }
    if owners.is_on() {
        let what = match (owners.read_only, owners.offline) {
            (true, true) => "closed the site to changes and to visitors",
            (true, false) => "closed the site to changes",
            _ => "closed the site to visitors",
        };
        out.push_str(&format!(
            "An owner {what} in the editor, under Settings, Site. That stays until an owner opens it there.\n"
        ));
    }
    out
}

fn write(file: &Path, flags: &Flags) -> std::io::Result<()> {
    if !flags.is_on() {
        return match std::fs::remove_file(file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let part = file.with_extension("part");
    let _ = std::fs::remove_file(&part);
    let mut out = crate::datadir::create_private_file(&part)?;
    out.write_all(&serde_json::to_vec_pretty(flags)?)?;
    out.sync_all()?;
    std::fs::rename(part, file)
}

fn clean(message: &str) -> String {
    let plain = gesso_core::names::plain(message);
    let one_line = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    one_line.chars().take(MAX_MESSAGE).collect()
}

// ------------------------------------------------------------- for the owners

pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/switch", get(show).put(save))
}

fn view(now: &Now) -> Json<Value> {
    Json(json!({
        "readOnly": now.owners.read_only,
        "offline": now.owners.offline,
        "message": now.owners.message,
        "host": now.host.is_on().then_some(&now.host),
    }))
}

async fn show(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    Ok(view(&state.switch.now()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Wanted {
    read_only: bool,
    offline: bool,
    #[serde(default)]
    message: String,
}

impl WireBody for Wanted {
    const MAX_BYTES: usize = 2048;

    fn validate(&self) -> Res<()> {
        if self.message.chars().count() > MAX_MESSAGE {
            return Err(crate::http::wire::Fail::field(
                "message",
                "The message can have 200 characters.",
            ));
        }
        Ok(())
    }
}

async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(wanted): Wire<Wanted>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    let mut next = Flags {
        read_only: wanted.read_only,
        offline: wanted.offline,
        message: clean(&wanted.message),
    };
    if !next.is_on() {
        next.message.clear();
    }
    let mut tx = user.begin(&state.pool).await?;
    let before = state.switch.now().owners;
    if before != next {
        let text = serde_json::to_string(&next).map_err(DbError::from)?;
        gesso_db::meta::set(&mut *tx, KEY, next.is_on().then_some(&text)).await?;
        let word = |on| if on { "on" } else { "off" };
        let detail = gesso_db::audit::changes(&[
            ("read-only", word(before.read_only), word(next.read_only)),
            ("offline", word(before.offline), word(next.offline)),
            ("message", &before.message, &next.message),
        ]);
        gesso_db::audit::record(
            &mut *tx,
            "site.switch",
            Some(&user.0.user_id),
            None,
            Some(&ip.to_string()),
            Some(&detail),
        )
        .await?;
        // It holds before it is stored, so whatever gets its turn at the
        // database after this one sees it. A task of its own, because a request
        // can be given up between the two.
        let here = state.clone();
        let stored = tokio::spawn(async move {
            here.switch.set(Some(next));
            let stored = tx.commit().await;
            if stored.is_err() {
                here.switch.set(Some(before));
            }
            stored
        });
        let stored = stored.await.map_err(|_| sqlx::Error::WorkerCrashed);
        stored.and_then(|done| done).map_err(DbError::from)?;
    }
    Ok(view(&state.switch.now()))
}

// ------------------------------------------------------------------- the door

/// What has to work while nothing may be changed: getting in and out, copies,
/// and requests that only ask although they are sent like a change.
const ASKS: &[&str] = &[
    "/api/auth/login/",
    "/api/auth/logout",
    "/api/auth/password/begin",
    "/api/auth/password/forgot",
    "/api/auth/password/login",
    "/api/auth/password/recover",
    "/api/auth/sso/begin",
    "/api/auth/two-factor/begin",
    "/api/auth/two-factor/enable",
    "/api/auth/keys/verify",
    "/api/auth/browsers",
    "/api/auth/devices/revoke",
    "/api/auth/roles/places",
    "/api/editor/backups",
    "/api/editor/switch",
    "/graphql",
];
/// Apps read the site and renew their sign-in. A tool that would change
/// something says no itself, in words that the app can pass on.
const APPS: &[(Method, &str)] = &[
    (Method::POST, "/mcp"),
    (Method::POST, "/oauth/token"),
    (Method::POST, crate::installations::TOKEN),
];
const ASKS_AT_THE_END: &[&str] = &["/design/preview", "/bound", "/locations/changes/check"];
/// Taking access away, which cannot wait until something may be changed again.
/// `*` stands for one name.
const SHUTS: &[(Method, &str)] = &[
    (Method::DELETE, "/api/auth/support/*"),
    (Method::DELETE, "/api/auth/invites/*"),
    (Method::DELETE, "/api/auth/users/*"),
    (Method::DELETE, "/api/auth/users/*/reset"),
    (Method::POST, "/api/auth/users/*/logout"),
    (Method::POST, "/api/auth/keys/remove"),
    (Method::DELETE, "/api/editor/connect/*"),
    (Method::DELETE, "/api/editor/installations/*"),
    (Method::DELETE, "/api/editor/installations/*/sign-in"),
    (Method::DELETE, "/api/editor/sites/*/brand/locations/*"),
    (Method::DELETE, "/api/editor/sites/*/brand/home"),
    (Method::DELETE, "/api/editor/ai/key"),
    (Method::DELETE, "/api/editor/ai/team"),
    (Method::DELETE, "/api/editor/preview-links/*"),
    (Method::POST, "/oauth/revoke"),
];
const LINKS: &str = "/api/editor/preview-links/";
/// Letting support in. That gives nobody a way to change anything meanwhile,
/// and a closed site is when help is wanted.
const HELPS: &[(Method, &str)] = &[
    (Method::POST, "/api/auth/support"),
    (Method::POST, "/api/auth/support/look"),
    (Method::POST, "/api/auth/support/enter"),
];
/// "Delete everything". It changes no content, asks for the name of the site
/// and a proof, and is the last step of moving away from a closed server.
/// What is on it belongs to the owners, so whoever runs the server does not
/// hold it back either. Their switch stays, and so nothing new begins here.
const ENDS: &[(Method, &str)] = &[(Method::POST, "/api/editor/erase")];

fn is_one_of(list: &[(Method, &str)], method: &Method, path: &str) -> bool {
    list.iter().any(|(way, known)| {
        let (mut known, mut parts) = (known.split('/'), path.split('/'));
        way == method
            && known.by_ref().all(|name| {
                parts
                    .next()
                    .is_some_and(|p| p == name || (name == "*" && !p.is_empty()))
            })
            && parts.next().is_none()
    })
}

pub(super) fn only_asks(method: &Method, path: &str) -> bool {
    method.is_safe()
        || is_one_of(SHUTS, method, path)
        || is_one_of(HELPS, method, path)
        || is_one_of(ENDS, method, path)
        || is_one_of(APPS, method, path)
        || ASKS.iter().any(|start| path.starts_with(start))
        || (path.starts_with("/api/editor/") && ASKS_AT_THE_END.iter().any(|e| path.ends_with(e)))
}

/// What the people who make the site need. Everything else is for visitors.
/// Pictures are among it: the page in the editor shows them, and it is a frame
/// that nobody is signed in to.
fn for_the_team(path: &str) -> bool {
    if searched(path) {
        return false;
    }
    let below = |root: &str| {
        path.strip_prefix(root)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    };
    [
        "/editor",
        "/api/auth",
        "/api/editor",
        crate::manage::BASE,
        "/healthz",
        "/media",
        "/mcp",
        "/oauth",
        "/_preview",
        "/.well-known/oauth-protected-resource",
        "/.well-known/oauth-authorization-server",
    ]
    .iter()
    .any(|root| below(root))
        || path == "/metrics"
}

/// The files of the search box: they say what the pages say.
fn searched(path: &str) -> bool {
    let file = crate::site::safe_rel(path).filter(|_| path.starts_with("/media"));
    let file = file.as_deref().and_then(std::path::Path::to_str);
    file.is_some_and(gesso_render::is_lookup)
}

pub(crate) async fn guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let now = state.switch.now();
    if !now.owners.is_on() && !now.host.is_on() && !now.restoring {
        return next.run(request).await;
    }
    let path = request.uri().path();
    let visitor = !for_the_team(path);
    // What a script on another website asks before its question.
    if request.method() == Method::OPTIONS && is_public_path(path) {
        return next.run(request).await;
    }
    if now.offline() && visitor {
        return away(&state, path, &now).await;
    }
    // Withdrawing a link can also delete what guests wrote. That waits.
    let more = path.starts_with(LINKS) && request.uri().query().is_some();
    let held = more && !request.method().is_safe();
    if now.read_only() && (held || !only_asks(request.method(), path)) {
        // A page that was counted is no reason to trouble its reader.
        if path.starts_with("/metrics/") {
            return StatusCode::NO_CONTENT.into_response();
        }
        if visitor {
            return away(&state, path, &now).await;
        }
        let refused = now.refusal().into_response();
        return match crate::manage::is_path(path) {
            true => crate::manage::shape(refused).await,
            false => refused,
        };
    }
    next.run(request).await
}

fn not_available() -> Response {
    ApiError::unavailable("This site is not available right now. Try again later.").into_response()
}

/// What a visitor gets instead of the site, or of an answer to a form.
async fn away(state: &AppState, path: &str, now: &Now) -> Response {
    let mut response = if is_public_path(path) {
        with_public_headers(not_available())
    } else if path.starts_with("/api/") {
        not_available()
    } else {
        let sites = gesso_db::sites::list(&state.pool).await.unwrap_or_default();
        let (name, lang) = match sites.first() {
            Some(site) => (site.name.as_str(), crate::publish::language(site)),
            None => ("", "en".to_owned()),
        };
        let page = page(name, &lang, now.message());
        let headers = [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; frame-ancestors 'none'",
            ),
        ];
        (StatusCode::SERVICE_UNAVAILABLE, headers, page).into_response()
    };
    let headers = response.headers_mut();
    let plain = axum::http::HeaderValue::from_static;
    headers.insert(header::RETRY_AFTER, plain("3600"));
    headers.insert(header::CACHE_CONTROL, plain("no-store"));
    response
}

/// The two sentences of the page in the language of the site.
fn words(lang: &str) -> (&'static str, &'static str) {
    match lang.split('-').next().unwrap_or_default() {
        "pt" => ("Indisponível no momento", "Volte mais tarde."),
        "es" => ("No disponible por ahora", "Vuelve más tarde."),
        "de" => (
            "Im Moment nicht erreichbar",
            "Bitte später noch einmal versuchen.",
        ),
        "fr" => ("Indisponible pour le moment", "Merci de revenir plus tard."),
        "it" => ("Non disponibile al momento", "Torna più tardi."),
        "nl" => ("Nu even niet bereikbaar", "Probeer het later nog eens."),
        "ca" => ("No disponible ara mateix", "Torna més tard."),
        "da" => ("Ikke tilgængelig lige nu", "Prøv igen senere."),
        "nb" | "nn" | "no" => ("Ikke tilgjengelig akkurat nå", "Prøv igjen senere."),
        "sv" => ("Inte tillgänglig just nu", "Försök igen senare."),
        "fi" => ("Ei saatavilla juuri nyt", "Yritä myöhemmin uudelleen."),
        "pl" => ("Chwilowo niedostępne", "Spróbuj ponownie później."),
        "cs" => ("Momentálně nedostupné", "Zkuste to prosím později."),
        "tr" => (
            "Şu anda kullanılamıyor",
            "Lütfen daha sonra tekrar deneyin.",
        ),
        "uk" => ("Зараз недоступно", "Спробуйте пізніше."),
        "ru" => ("Сейчас недоступно", "Попробуйте позже."),
        "ja" => (
            "現在ご利用いただけません",
            "しばらくしてからもう一度お試しください。",
        ),
        "ko" => ("지금은 이용할 수 없습니다", "나중에 다시 시도해 주세요."),
        "zh" => ("暂时无法访问", "请稍后再试。"),
        _ => ("Not available right now", "Please come back later."),
    }
}

fn page(name: &str, lang: &str, message: &str) -> String {
    let safe = |text: &str| {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('"', "&quot;")
    };
    let (title, later) = words(lang);
    let known = words(lang) != words("en") || lang.starts_with("en");
    let lang = if known { safe(lang) } else { "en".to_owned() };
    let site = if name.is_empty() {
        String::new()
    } else {
        format!("<p>{}</p>", safe(name))
    };
    let text = if message.is_empty() {
        later.to_owned()
    } else {
        safe(message)
    };
    format!(
        "<!doctype html><html lang=\"{lang}\"><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width\"><meta name=\"robots\" content=\"noindex\">\
         <title>{title}</title><style>:root{{color-scheme:light dark}}body{{font:1.125rem/1.5 system-ui,\
         sans-serif;display:grid;place-content:center;min-height:90vh;margin:0;padding:1.5rem;text-align:\
         center}}h1{{font-size:1.75rem;margin:.25rem 0}}p{{margin:.25rem 0;max-width:34rem}}</style>\
         {site}<h1>{title}</h1><p>{text}</p></html>"
    )
}
