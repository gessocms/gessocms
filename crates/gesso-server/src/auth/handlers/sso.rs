//! Sign-in with an identity provider: leaving for it, coming back, and the
//! settings.
//!
//! Somebody who leaves gets a cookie with a random key. The address they
//! leave with carries a random `state`. Nonce and PKCE verifier are derived
//! from both, so the database alone, or a link alone, completes nothing, and
//! an answer meant for another browser is worth nothing here.

use super::*;
use crate::auth::oidc::provider::{self, Metadata, Problem, Redeem};
use crate::auth::oidc::rules::{self, Rules};
use crate::auth::oidc::token::{self, Expected};
use crate::config::Secret;
use crate::secretbox::{hmac_sha256, open_parts, seal_parts, Purpose as Sealed};
use axum::extract::RawQuery;
use axum::http::HeaderMap;
use gesso_db::sessions::Asked;
use gesso_db::sso::{self as db, Purpose, Refusal, Requirement, Saved};
use std::time::Duration;
use zeroize::Zeroizing;

const BROWSER: &str = "__Host-gesso_sso";
/// Time to sign in at the provider.
const AWAY_MS: i64 = 10 * 60_000;
/// How old the provider's description may be when somebody leaves for it.
const DAY_MS: i64 = 24 * 60 * 60_000;
/// Everything that happens once it is somebody's turn after coming back.
const PATIENCE: Duration = Duration::from_secs(25);
/// Waiting for the turn, and the turn itself, with room for the answer.
pub(super) const CALLBACK_TIMEOUT: Duration = Duration::from_secs(40);

const CALLBACK: &str = "/api/auth/sso/callback";

fn redirect_uri(state: &AppState) -> String {
    format!("{}{CALLBACK}", state.auth.origin)
}

fn derive(browser: &str, state: &str, what: &str) -> String {
    b64url(&hmac_sha256(
        browser.as_bytes(),
        format!("{what}:{state}").as_bytes(),
    ))
}

/// What the sign-in page needs to know. Nothing when it is not set up.
pub(super) async fn offer(state: &AppState) -> Res<Option<Value>> {
    let offer = db::offer(&state.pool).await?;
    Ok(offer.map(|(label, required)| json!({ "label": label, "required": required })))
}

/// Refuse a password or passkey that is right but does not count any more.
pub(super) async fn may_sign_in_here(state: &AppState, user: &str) -> Res<()> {
    if db::may_sign_in_here(&state.pool, user).await? {
        return Ok(());
    }
    Err(ApiError::sso_required().into())
}

/// Refuse to make an account that could not sign in afterwards.
pub(super) async fn may_join_here(state: &AppState) -> Res<()> {
    match db::offer(&state.pool).await? {
        Some((_, true)) => Err(ApiError::sso_required().into()),
        _ => Ok(()),
    }
}

// --------------------------------------------------------------- the way out

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Begin {
    /// Accept this invitation.
    #[serde(default)]
    invite: Option<String>,
    /// Connect the account of this reset link.
    #[serde(default)]
    reset: Option<String>,
    /// The provider let this person in without a second step the last time. Ask
    /// it to look at them anew, or it repeats what it said.
    #[serde(default)]
    again: bool,
}

impl WireBody for Begin {
    const MAX_BYTES: usize = 512;
    fn validate(&self) -> Res<()> {
        if self.invite.is_some() && self.reset.is_some() {
            return Err(bad_request());
        }
        for token in [&self.invite, &self.reset].into_iter().flatten() {
            check_b64(token, TOKEN_FIELD_MAX)?;
        }
        Ok(())
    }
}

pub(super) async fn begin(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<Begin>,
) -> Res<Response> {
    let hash = |token: &str| session::hash_token(token).to_vec();
    let pool = &state.pool;
    let (purpose, good) = match (body.invite, body.reset) {
        (Some(invite), _) => {
            let hash = hash(&invite);
            let good = users::invite_is_valid(pool, &hash, now()).await?;
            (Purpose::Invite(hash), good)
        }
        (_, Some(reset)) => {
            let hash = hash(&reset);
            let good = gesso_db::passwords::key_works(pool, &hash, now()).await?;
            (Purpose::Reset(hash), good)
        }
        _ => (Purpose::Login, false),
    };
    let who = match &purpose {
        Purpose::Invite(hash) | Purpose::Reset(hash) if good => Caller::with_link(hash),
        _ => caller(&state, ip, &headers, None).await?,
    };
    depart(&state, &headers, &who, purpose, body.again).await
}

/// Connect the account of whoever is signed in. As for a new password, being
/// signed in is not enough.
pub(super) async fn connect(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<Connect>,
) -> Res<Response> {
    password::prove(
        &state,
        &user.user_id,
        ip,
        &headers,
        body.assertion,
        body.current_password,
    )
    .await?;
    let token = session::token_from_headers(&headers).ok_or_else(ApiError::unauthorized)?;
    let who = caller(&state, ip, &headers, Some(&user.user_id)).await?;
    let purpose = Purpose::Link {
        user: user.user_id,
        session: session::hash_token(token).to_vec(),
    };
    depart(&state, &headers, &who, purpose, false).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Connect {
    #[serde(default)]
    assertion: Option<LoginBody>,
    #[serde(default, rename = "currentPassword")]
    current_password: Option<String>,
}

impl WireBody for Connect {
    const MAX_BYTES: usize = BODY_LIMIT;
    fn validate(&self) -> Res<()> {
        if let Some(assertion) = &self.assertion {
            assertion.validate()?;
        }
        check_len(self.current_password.as_deref().unwrap_or_default(), 512)
    }
}

/// The provider's address with everything it needs, and the cookie that
/// makes the answer count in this browser only.
async fn depart(
    state: &AppState,
    headers: &HeaderMap,
    who: &Caller,
    purpose: Purpose,
    again: bool,
) -> Res<Response> {
    let lock = &state.auth.answer_lock;
    lock.check(who, now_u64()).map_err(Reply::Locked)?;
    let provider = db::get(&state.pool)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let meta = description(state, &provider).await?;
    let rules: Rules = serde_json::from_str(&provider.rules).map_err(internal)?;
    let answer = session::new_token().map_err(internal)?;
    // The same key for a second tab, so that both can come back.
    let browser = match session::cookie(headers, BROWSER) {
        Some(key) => key.to_owned(),
        None => session::new_token().map_err(internal)?,
    };
    let t = now();
    let stored = db::depart(
        &state.pool,
        &db::Attempt {
            state: &session::hash_token(&answer),
            browser: &session::hash_token(&browser),
            revision: provider.revision,
            purpose: &purpose,
            caller: who.as_str(),
            now: t,
            expires: t + AWAY_MS,
        },
        sessions::ChallengeCaps {
            per_ip: MAX_PENDING_PER_IP * 2,
            global: state.auth.max_pending_challenges,
        },
    )
    .await?;
    if !stored {
        return Err(Reply::Locked(30_000));
    }
    let challenge = b64url(&sha256(derive(&browser, &answer, "pkce").as_bytes()));
    let mut url = url::Url::parse(&meta.authorization_endpoint).map_err(internal)?;
    url.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", &provider.client_id)
        .append_pair("redirect_uri", &redirect_uri(state))
        .append_pair("scope", &rules.scope())
        .append_pair("state", &answer)
        .append_pair("nonce", &derive(&browser, &answer, "nonce"))
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256");
    if again {
        url.query_pairs_mut().append_pair("max_age", "0");
    }
    let cookie = format!(
        "{BROWSER}={browser}; Path=/; Max-Age={}; Secure; HttpOnly; SameSite=Lax",
        AWAY_MS / 1000
    );
    Ok(with_cookie(
        Json(json!({ "url": url.as_str() })).into_response(),
        &cookie,
    ))
}

/// The stored description, read again once a day when somebody leaves. When
/// the provider does not answer, the one from before has to do.
async fn description(state: &AppState, provider: &db::Provider) -> Res<Metadata> {
    let stored: Metadata = serde_json::from_str(&provider.metadata).map_err(internal)?;
    if now() - provider.checked_at < DAY_MS {
        return Ok(stored);
    }
    // First the time, so that a crowd does not ask all at once.
    db::refresh(&state.pool, provider.revision, &provider.metadata, now()).await?;
    match provider::discover(&stored.issuer, None, state.config.allow_local_sso).await {
        Ok(fresh) if fresh.issuer == stored.issuer => {
            let text = serde_json::to_string(&fresh).map_err(internal)?;
            db::refresh(&state.pool, provider.revision, &text, now()).await?;
            Ok(fresh)
        }
        Ok(_) => Ok(stored),
        // Nobody asked it, so the next person who leaves does.
        Err(Problem::Busy) => {
            let before = provider.checked_at;
            db::refresh(&state.pool, provider.revision, &provider.metadata, before).await?;
            Ok(stored)
        }
        Err(problem) => {
            tracing::warn!(reason = problem.as_str(), "identity provider not checked");
            Ok(stored)
        }
    }
}

// --------------------------------------------------------------- the way back

#[derive(Default)]
struct Answer {
    code: Option<String>,
    state: Option<String>,
    iss: Option<String>,
    error: Option<String>,
}

impl Answer {
    /// Providers add parameters of their own. Two of the same kind are not an
    /// answer to anything.
    fn parse(query: &str) -> Self {
        let mut answer = Self::default();
        for (name, value) in url::form_urlencoded::parse(query.as_bytes()) {
            let field = match &*name {
                "code" => &mut answer.code,
                "state" => &mut answer.state,
                "iss" => &mut answer.iss,
                "error" => &mut answer.error,
                _ => continue,
            };
            if field.replace(value.into_owned()).is_some() {
                return Self::default();
            }
        }
        answer
    }
}

/// Why nobody was signed in: a word for the page, one for the audit log.
struct Failed {
    shown: &'static str,
    logged: &'static str,
}

impl Failed {
    /// Something the owner has to look at.
    fn setup(logged: &'static str) -> Self {
        Self {
            shown: "failed",
            logged,
        }
    }
}

impl From<Problem> for Failed {
    fn from(problem: Problem) -> Self {
        Self {
            shown: match problem {
                Problem::Unreachable | Problem::Timeout => "unreachable",
                Problem::Busy => "busy",
                _ => "failed",
            },
            logged: problem.as_str(),
        }
    }
}

impl From<DbError> for Failed {
    fn from(error: DbError) -> Self {
        tracing::error!(%error, "sign-in with the identity provider failed");
        Self::setup("database")
    }
}

impl From<Refusal> for Failed {
    fn from(refusal: Refusal) -> Self {
        let (shown, logged) = match refusal {
            Refusal::Changed => ("again", "settings changed meanwhile"),
            Refusal::NoAccount => ("no-account", "no account"),
            Refusal::NoGroup => ("no-group", "in no group with access"),
            Refusal::Unconfirmed => ("unconfirmed", "address not confirmed by the provider"),
            Refusal::Removed => ("removed", "removed by an owner"),
            Refusal::KnownAddress => ("known-address", "address of an account not connected"),
            Refusal::Invite => ("invite", "invitation not valid"),
            Refusal::Reset => ("reset", "reset link not valid"),
            Refusal::ResetKeepsApp => ("reset-app", "reset link keeps two-step sign-in"),
            Refusal::ResetNeedsPassword => ("reset-password", "account has to keep a password"),
            Refusal::SignedOut => ("again", "signed out meanwhile"),
            Refusal::Taken => ("taken", "connected to another account"),
            Refusal::SecondStep => ("second-step", "no second step confirmed"),
        };
        Self { shown, logged }
    }
}

/// The browser comes back from the provider. Whatever happens, it ends up in
/// the editor, and the address with the code in it is gone.
///
/// Any website can send its visitors here, and anybody can come with an
/// answer they made up. Neither is counted or logged, and the locks of the
/// other ways to sign in have no part in this: there is nothing to guess.
pub(super) async fn callback(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    RawQuery(query): RawQuery,
) -> Response {
    let to = |place: &str| {
        let mut res = StatusCode::SEE_OTHER.into_response();
        if let Ok(place) = HeaderValue::from_str(place) {
            res.headers_mut().insert(header::LOCATION, place);
        }
        res
    };
    let answer = Answer::parse(query.as_deref().unwrap_or_default());
    let known = async {
        let given = answer.state.as_deref().filter(|s| s.len() <= 64)?;
        let state_hash = session::hash_token(given);
        let browser = session::hash_token(session::cookie(&headers, BROWSER)?);
        let left = db::who_left(&state.pool, &state_hash, &browser, now()).await;
        left.ok().flatten().map(Caller::stored)
    };
    let Some(who) = known.await else {
        return to("/editor/?sso=again");
    };
    let lock = &state.auth.answer_lock;
    if lock.check(&who, now_u64()).is_err() {
        return to("/editor/?sso=wait");
    }
    let Some(_place) = state.auth.answers.take(&who).await else {
        return to("/editor/?sso=wait");
    };
    match tokio::time::timeout(PATIENCE, come_back(&state, ip, &headers, answer)).await {
        Ok(Ok(cookies)) => {
            lock.record_success(&who);
            match cookies {
                Some(cookies) => cookies.set(to("/editor/")),
                None => to("/editor/?sso=connected"),
            }
        }
        Ok(Err(Reason::Unknown)) => to("/editor/?sso=again"),
        Ok(Err(Reason::Failed(failed))) => {
            if failed.logged == Problem::Code.as_str() {
                lock.record_failure(&who, now_u64());
            }
            log_failure(&state, "sso_failed", None, ip, failed.logged).await;
            to(&format!("/editor/?sso={}", failed.shown))
        }
        Err(_) => {
            log_failure(&state, "sso_failed", None, ip, "took too long").await;
            to("/editor/?sso=unreachable")
        }
    }
}

enum Reason {
    /// Not an answer to a question from this browser, or not any more.
    Unknown,
    Failed(Failed),
}

impl<T: Into<Failed>> From<T> for Reason {
    fn from(failed: T) -> Self {
        Self::Failed(failed.into())
    }
}

async fn come_back(
    state: &AppState,
    ip: IpAddr,
    headers: &HeaderMap,
    answer: Answer,
) -> Result<Option<Cookies>, Reason> {
    let browser = session::cookie(headers, BROWSER).ok_or(Reason::Unknown)?;
    let given = answer.state.as_deref().filter(|s| s.len() <= 64);
    let given = given.ok_or(Reason::Unknown)?;
    let (purpose, revision) = db::come_back(
        &state.pool,
        &session::hash_token(given),
        &session::hash_token(browser),
        now(),
    )
    .await?
    .ok_or(Reason::Unknown)?;
    let provider = db::get(&state.pool)
        .await?
        .filter(|p| p.revision == revision)
        .ok_or(Refusal::Changed)?;
    let meta: Metadata = serde_json::from_str(&provider.metadata)
        .map_err(|_| Failed::setup("stored description not readable"))?;
    // An answer that says it is from somebody else was sent here by mistake,
    // or by somebody who wants its code to go to the wrong place.
    match answer.iss.as_deref() {
        Some(iss) if iss != provider.issuer => {
            return Err(Failed::setup("answer from another issuer").into())
        }
        None if meta.names_issuer => return Err(Failed::setup("answer without its issuer").into()),
        _ => {}
    }
    if let Some(error) = answer.error {
        let shown = if error == "access_denied" {
            "canceled"
        } else {
            "failed"
        };
        return Err(Failed {
            shown,
            logged: "provider said no",
        }
        .into());
    }
    let code = answer.code.filter(|c| !c.is_empty() && c.len() <= 4096);
    let code = Zeroizing::new(code.ok_or(Failed::setup("answer without a code"))?);
    let secret = unseal(state, &provider)?;
    let rules: Rules = serde_json::from_str(&provider.rules)
        .map_err(|_| Failed::setup("stored rules not readable"))?;

    let local = state.config.allow_local_sso;
    let ask = Redeem {
        client_id: &provider.client_id,
        secret: secret.as_deref().map(String::as_str),
        code: &code,
        verifier: &derive(browser, given, "pkce"),
        redirect_uri: &redirect_uri(state),
    };
    let tokens = provider::redeem(&meta, &ask, local).await?;
    let keys = provider::keys(&meta, local).await?;
    let expected = Expected {
        issuer: &provider.issuer,
        client_id: &provider.client_id,
        nonce: &derive(browser, given, "nonce"),
        now: now() / 1000,
    };
    let mut claims = token::verify(&tokens.id_token, &keys, &expected)
        .map_err(|refused| Failed::setup(refused.as_str()))?;
    if !rules.groups.is_empty() && rules::too_many_groups(&claims, &rules.groups_claim) {
        return Err(Failed::setup("too many groups for the token").into());
    }
    let needs_groups = rules.misses_groups(&claims);
    if let (true, Some(url), Some(access)) = (
        needs_groups || !claims.contains_key("email"),
        &meta.userinfo_endpoint,
        &tokens.access_token,
    ) {
        let subject = claims
            .get("sub")
            .and_then(Value::as_str)
            .unwrap_or_default();
        match provider::userinfo(url, access, subject, local).await {
            // The signed token has the last word.
            Ok(more) => {
                for (name, value) in more {
                    claims.entry(name).or_insert(value);
                }
            }
            Err(problem) if needs_groups => return Err(problem.into()),
            Err(problem) => {
                tracing::warn!(
                    reason = problem.as_str(),
                    "no profile from the identity provider"
                );
            }
        }
    }

    let who = rules.read(&provider.issuer, &claims);
    let token = session::new_token().map_err(|_| Failed::setup("no random numbers"))?;
    let t = now();
    sessions::purge_expired(&state.pool, t).await?;
    let mut limits = gesso_db::lifetimes::get(&state.pool).await?;
    limits.longest = rules.lifetime(limits.longest);
    let entered = db::enter(
        &state.pool,
        &purpose,
        provider.read(),
        &db::Person {
            issuer: &provider.issuer,
            subject: &who.subject,
            email: who.email.as_deref(),
            shown: who.shown.as_deref(),
            addresses: &who.addresses,
            name: &who.name,
            by_group: who.by_group,
            newcomer: who.newcomer,
            match_email: who.match_email,
            would_match: who.would_match,
            unconfirmed: who.unconfirmed,
            second_step: who.second_step,
        },
        &db::Session {
            token: &session::hash_token(&token),
            device: &devices::label(headers),
            expires: t + limits.longest,
        },
        &ip.to_string(),
        t,
    )
    .await??;
    if !entered.session {
        return Ok(None);
    }
    let from = (ip, headers);
    Ok(Some(
        arrival::arrive(state, &entered.user, &token, Method::Sso, limits, from).await,
    ))
}

fn unseal(state: &AppState, provider: &db::Provider) -> Result<Option<Zeroizing<String>>, Failed> {
    let (Some(nonce), Some(sealed)) = (&provider.nonce, &provider.ciphertext) else {
        return Ok(None);
    };
    let lost = "client secret cannot be opened with the server key";
    let key = state.secret.as_ref().and_then(Secret::expose);
    let key = key.ok_or(Failed::setup(lost))?;
    let plain = open_parts(key, Sealed::Sso, db::ROW.as_bytes(), nonce, sealed)
        .map_err(|_| Failed::setup(lost))?;
    let text = String::from_utf8(plain.to_vec()).map_err(|_| Failed::setup(lost))?;
    Ok(Some(Zeroizing::new(text)))
}

// ------------------------------------------------------------------- account

/// How the account of whoever asks stands with the provider.
pub(super) async fn mine(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
) -> Res<Json<Value>> {
    let Some((label, required)) = db::offer(&state.pool).await? else {
        return Ok(Json(json!({ "provider": null })));
    };
    let id = &user.user_id;
    let identity = db::identity(&state.pool, id).await?;
    let password = gesso_db::passwords::enabled(&state.pool, id).await?;
    let passkeys = gesso_db::account::passkey_count(&state.pool, id).await?;
    let local = password || passkeys > 0;
    let here = db::may_sign_in_here(&state.pool, id).await?;
    Ok(Json(json!({
        "provider": label,
        "required": required,
        "connected": identity.is_some(),
        "email": identity.flatten(),
        "password": password,
        "passkeys": passkeys > 0,
        "canDisconnect": local && here,
    })))
}

pub(super) async fn disconnect(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
) -> Res<Json<Value>> {
    let by = db::By {
        user: &user.user_id,
        asked: Asked::By(&user),
        ip: &ip.to_string(),
        now: now(),
    };
    if !db::disconnect(&state.pool, by).await? {
        return Err(
            ApiError::conflict("This is your only way to sign in, so it stays connected.").into(),
        );
    }
    Ok(Json(json!({ "ok": true })))
}

// ------------------------------------------------------------------ settings

pub(super) async fn settings(State(state): State<AppState>) -> Res<Json<Value>> {
    Ok(Json(settings_json(&state).await?))
}

/// What the owner reads about others who have something of `id`.
pub(super) fn ties_json(ties: &[db::Tie], id: &str) -> Vec<Value> {
    ties.iter().filter(|t| t.of == id).map(tie_json).collect()
}

fn tie_json(tie: &db::Tie) -> Value {
    let how = match tie.how {
        db::How::Account => "account",
        db::How::Address => "address",
        db::How::Removed => "removed",
    };
    json!({ "name": tie.name, "how": how })
}

async fn settings_json(state: &AppState) -> Res<Value> {
    let owners: Vec<Value> = db::owners(&state.pool)
        .await?
        .iter()
        .map(|o| {
            json!({
                "id": o.id, "name": o.name, "local": o.local,
                "exempt": o.exempt, "connected": o.connected,
            })
        })
        .collect();
    let ties = db::ties(&state.pool).await?;
    let removed: Vec<Value> = db::removed(&state.pool)
        .await?
        .iter()
        .map(|r| {
            json!({
                "id": r.id, "name": r.name, "email": r.email, "at": r.removed_at,
                "ties": ties_json(&ties, &r.id),
            })
        })
        .collect();
    let connected = db::connected(&state.pool).await?;
    let provider = match db::get(&state.pool).await? {
        None => Value::Null,
        Some(p) => json!({
            "label": p.label,
            "issuer": p.issuer,
            "clientId": p.client_id,
            "hasSecret": p.ciphertext.is_some(),
            "rules": serde_json::from_str::<Value>(&p.rules).map_err(internal)?,
            "proven": p.proven_at.is_some(),
            "required": p.required,
            "connected": connected.len(),
            "byGroup": connected.iter().filter(|(_, by_group)| *by_group).count(),
        }),
    };
    Ok(json!({
        "provider": provider,
        "owners": owners,
        "removed": removed,
        "redirectUri": redirect_uri(state),
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Settings {
    label: String,
    issuer: String,
    client_id: String,
    /// Left out: keep the one there is. Empty: a client without a secret.
    #[serde(default)]
    client_secret: Option<String>,
    #[serde(default)]
    rules: Rules,
}

impl WireBody for Settings {
    const MAX_BYTES: usize = BODY_LIMIT;
    fn validate(&self) -> Res<()> {
        check_len(&self.label, NAME_FIELD_MAX)?;
        check_len(&self.issuer, 1024)?;
        check_len(&self.client_id, 512)?;
        check_len(self.client_secret.as_deref().unwrap_or_default(), 2048)
    }
}

/// Which field is wrong, and what to do about it.
pub(super) fn wrong(field: &str, message: &str) -> Response {
    let body = json!({ "error": "validation", "field": field, "message": message });
    (StatusCode::UNPROCESSABLE_ENTITY, Json(body)).into_response()
}

pub(super) async fn save(
    State(state): State<AppState>,
    Extension(AuthUser(me)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<Settings>,
) -> Res<Response> {
    let label = body.label.trim();
    if label.is_empty() || label.chars().count() > 40 || label.chars().any(char::is_control) {
        return Ok(wrong("label", "Enter a name of up to 40 characters."));
    }
    let client_id = body.client_id.trim();
    if client_id.is_empty() || client_id.chars().any(char::is_control) {
        return Ok(wrong(
            "clientId",
            "Enter the client ID the provider gave you.",
        ));
    }
    let local = state.config.allow_local_sso;
    let meta = match provider::discover(body.issuer.trim(), Some(&me.user_id), local).await {
        Ok(meta) => meta,
        Err(problem) => return Ok(wrong("issuer", problem.message())),
    };
    let mut rules = match body.rules.check(&meta.issuer) {
        Ok(rules) => rules,
        Err((field, message)) => return Ok(wrong(field, message)),
    };
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    match rules.check_roles(&mut conn).await {
        Err(DbError::Refused { message, .. }) => return Ok(wrong("groups", &message)),
        checked => checked?,
    }
    drop(conn);
    let old = db::get(&state.pool).await?;
    let same = old
        .as_ref()
        .is_some_and(|o| o.issuer == meta.issuer && o.client_id == client_id);
    // The stored secret belongs to the stored provider. It is not sent to
    // another one because somebody changed the address.
    let has_secret = old.as_ref().is_some_and(|o| o.ciphertext.is_some());
    if !same && has_secret && body.client_secret.is_none() {
        return Ok(wrong(
            "clientSecret",
            "Enter the secret again. The stored one belongs to the provider and client from before.",
        ));
    }
    let typed = body.client_secret.map(Zeroizing::new);
    let sealed = match typed.as_ref().map(|s| s.trim()) {
        None => None,
        Some("") => Some(None),
        Some(secret) => {
            let key = state
                .secret
                .as_ref()
                .and_then(Secret::expose)
                .ok_or_else(ApiError::internal)?;
            let context = db::ROW.as_bytes();
            let sealed = seal_parts(key, Sealed::Sso, context, secret.as_bytes());
            Some(Some(sealed.map_err(internal)?))
        }
    };
    let metadata = serde_json::to_string(&meta).map_err(internal)?;
    let before = old
        .as_ref()
        .and_then(|o| serde_json::from_str::<Rules>(&o.rules).ok());
    let regrouped = !before.as_ref().is_some_and(|b| b.same_groups(&rules));
    let unconfirmed = before.is_some_and(|b| b.second_step) && !rules.second_step;
    let longest = rules.lifetime(gesso_db::lifetimes::get(&state.pool).await?.longest);
    let current = session::token_from_headers(&headers).ok_or_else(ApiError::unauthorized)?;
    let rules = serde_json::to_string(&rules).map_err(internal)?;
    let secret = sealed
        .as_ref()
        .map(|s| s.as_ref().map(|(nonce, text)| (&nonce[..], &text[..])));
    let settings = db::Settings {
        old: old.as_ref().map(db::Provider::read),
        label,
        issuer: &meta.issuer,
        client_id,
        secret,
        metadata: &metadata,
        rules: &rules,
        longest,
        regrouped,
        unconfirmed,
        current: &session::hash_token(current),
    };
    let by = db::By {
        user: &me.user_id,
        asked: Asked::By(&me),
        ip: &ip.to_string(),
        now: now(),
    };
    match db::save(&state.pool, &settings, by).await? {
        Saved::Done => Ok(Json(settings_json(&state).await?).into_response()),
        Saved::Required => Err(first_optional()),
        Saved::Changed => Err(ApiError::conflict(
            "Somebody else saved these settings in the meantime. Reload to see them.",
        )
        .into()),
    }
}

fn first_optional() -> Reply {
    ApiError::conflict(
        "Most people have no other way in. Let them use passwords and passkeys again first.",
    )
    .into()
}

pub(super) async fn remove(
    State(state): State<AppState>,
    Extension(AuthUser(me)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
) -> Res<Json<Value>> {
    let by = db::By {
        user: &me.user_id,
        asked: Asked::By(&me),
        ip: &ip.to_string(),
        now: now(),
    };
    if !db::remove(&state.pool, by).await? && db::offer(&state.pool).await?.is_some() {
        return Err(first_optional());
    }
    Ok(Json(settings_json(&state).await?))
}

/// Somebody an owner removed may come back with the provider.
pub(super) async fn let_in_again(
    State(state): State<AppState>,
    Extension(AuthUser(me)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    let by = db::By {
        user: &me.user_id,
        asked: Asked::By(&me),
        ip: &ip.to_string(),
        now: now(),
    };
    if !db::let_in_again(&state.pool, &id, by).await? {
        return Err(ApiError::not_found().into());
    }
    Ok(Json(settings_json(&state).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Require {
    required: bool,
    /// Owners who can still use their password or passkey.
    #[serde(default)]
    exempt: Vec<String>,
}

impl WireBody for Require {
    const MAX_BYTES: usize = 8 * 1024;
    fn validate(&self) -> Res<()> {
        if self.exempt.len() > 50 {
            return Err(bad_request());
        }
        self.exempt.iter().try_for_each(|id| check_len(id, 64))
    }
}

pub(super) async fn require(
    State(state): State<AppState>,
    Extension(AuthUser(me)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    Wire(body): Wire<Require>,
) -> Res<Json<Value>> {
    let by = db::By {
        user: &me.user_id,
        asked: Asked::By(&me),
        ip: &ip.to_string(),
        now: now(),
    };
    if !body.required {
        db::stop_requiring(&state.pool, by).await?;
        return Ok(Json(settings_json(&state).await?));
    }
    let token = session::token_from_headers(&headers).ok_or_else(ApiError::unauthorized)?;
    let current = session::hash_token(token);
    let refused = match db::require(&state.pool, &body.exempt, &current, by).await? {
        Requirement::Done => return Ok(Json(settings_json(&state).await?)),
        Requirement::NoProvider => "Set up a provider first.",
        Requirement::NotProven => {
            "First sign in with the provider once as an owner, so it is certain that it works."
        }
        Requirement::NoWayIn => {
            "Choose at least one owner with a password or a passkey who can still use it. That is the way back in when the provider is down."
        }
    };
    Err(ApiError::conflict(refused).into())
}
