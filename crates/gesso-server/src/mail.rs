//! The site's own mail: its server settings, a stored outbox with retries, and
//! what each person wants to receive.

use crate::ai::egress::{Feature, ResolverFor};
use crate::alarm::Alarm;
use crate::auth::AuthUser;
use crate::config::Config;
use crate::forms::mail::{MailError, Mailer};
use crate::forms::settings::{Secrets, Settings, SettingsPatch};
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::notify::{self, Kind, Topic};
use crate::share::news;
use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::roles::Permission;
use gesso_db::sessions::Asked;
use gesso_db::{audit, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::{SqliteConnection, SqlitePool};
use std::time::Duration;

/// Nobody else takes a mail that is being sent for this long.
const LEASE_MS: i64 = 180_000;
const SEND_TIMEOUT: Duration = Duration::from_secs(90);
/// Wait before each retry, about nine hours in all.
const RETRY_AFTER_SECS: [i64; 5] = [60, 300, 1800, 7200, 21_600];
/// When a mail is tried whose server could not be looked up yet.
const NOT_ASKED_MS: i64 = 5_000;
/// Mail that could not be sent is listed for this long.
const KEEP_FAILED_MS: i64 = 30 * 86_400_000;
/// Most mails that may wait for one site.
const MAX_WAITING: i64 = 2000;
/// As many of them because of what visitors and guests sent. The rest stays
/// free, so that nobody from outside can keep the team's own mail from going out.
const MAX_FROM_OUTSIDE: i64 = MAX_WAITING / 2;

/// Site settings, under the editor guard.
pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site}/mail", get(read).put(save))
        .route("/sites/{site}/mail/test", post(test))
}

/// A person's own choices, for anyone signed in.
pub(crate) fn preference_routes() -> Router<AppState> {
    Router::new().route(
        "/notifications/preferences",
        get(preferences).put(save_preferences),
    )
}

/// What a site has chosen about its mail.
#[derive(Default)]
struct Setup {
    /// It has a mail server of its own and uses it.
    own: bool,
    /// It uses the one of this server, if there is one.
    from_server: bool,
    settings: Settings,
}

/// Where the mail of a site goes out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Own,
    Server,
    Off,
}

impl Setup {
    fn way(&self, state: &AppState) -> Way {
        match () {
            () if self.own => Way::Own,
            () if self.from_server && state.config.host.mail().is_some() => Way::Server,
            () => Way::Off,
        }
    }
}

async fn load(conn: &mut SqliteConnection, site: &str) -> Result<Setup, DbError> {
    let row: Option<(bool, bool, String)> =
        sqlx::query_as("SELECT enabled, from_server, settings FROM site_mail WHERE site_id = ?")
            .bind(site)
            .fetch_optional(conn)
            .await?;
    Ok(match row {
        Some((own, from_server, settings)) => Setup {
            own,
            from_server,
            settings: serde_json::from_str(&settings)?,
        },
        // The same as in the view `sites_with_mail`.
        None => Setup {
            from_server: true,
            ..Setup::default()
        },
    })
}

/// Tell the database whether this server has mail settings, for the view
/// `sites_with_mail`.
pub(crate) async fn note_server(config: &Config, pool: &SqlitePool) -> Result<(), DbError> {
    const KEY: &str = "server_mail";
    let has = config.host.mail().is_some();
    if gesso_db::meta::get(pool, KEY).await?.is_some() != has {
        let mut turn = gesso_db::turn(pool).await?;
        gesso_db::meta::set(&mut *turn, KEY, has.then_some("1")).await?;
    }
    Ok(())
}

/// The site whose mail server is used for what concerns an account.
pub(crate) async fn site_for_accounts(
    conn: &mut SqliteConnection,
) -> Result<Option<String>, DbError> {
    Ok(
        sqlx::query_scalar("SELECT site_id FROM sites_with_mail ORDER BY site_id LIMIT 1")
            .fetch_optional(conn)
            .await?,
    )
}

/// Mail somebody about their own account, if this server can send mail.
pub(crate) async fn to_account(
    conn: &mut SqliteConnection,
    member: &str,
    subject: &str,
    body: &str,
) -> Result<(), DbError> {
    let Some(site) = site_for_accounts(conn).await? else {
        return Ok(());
    };
    let mail = Mail {
        site: &site,
        to: member,
        about: About::Account,
        subject,
        body,
    };
    queue_in(conn, mail).await
}

async fn require_site(conn: &mut SqliteConnection, site: &str) -> Res<()> {
    gesso_db::sites::get_in(conn, site)
        .await?
        .map(|_| ())
        .ok_or_else(|| ApiError::not_found().into())
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct Failure {
    recipient: String,
    subject: String,
    error: Option<String>,
    created_at: i64,
}

async fn view(state: &AppState, conn: &mut SqliteConnection, site: &str) -> Res<Json<Value>> {
    let setup = load(conn, site).await?;
    let way = setup.way(state);
    let settings = &setup.settings;
    let waiting: i64 = sqlx::query_scalar(
        // Not those that wait for a guest to write something.
        "SELECT count(*) FROM mail_outbox
         WHERE site_id = ? AND status = 'pending' AND (after_message IS NULL OR attempts > 0)",
    )
    .bind(site)
    .fetch_one(&mut *conn)
    .await
    .map_err(DbError::from)?;
    let failures: Vec<Failure> = sqlx::query_as(
        "SELECT recipient, subject, error, created_at FROM mail_outbox
         WHERE site_id = ? AND status = 'failed' ORDER BY id DESC LIMIT 20",
    )
    .bind(site)
    .fetch_all(conn)
    .await
    .map_err(DbError::from)?;
    Ok(Json(json!({
        "enabled": way == Way::Own,
        "fromServer": way == Way::Server,
        // Not its password, nor where it is: whoever runs the server sets that.
        "server": state.config.host.mail().map(|mail| json!({ "from": mail.from })),
        "from": settings.notify_from,
        "resendConfigured": !settings.resend_api_key.is_empty(),
        "smtpHost": settings.smtp_host,
        "smtpPort": settings.smtp_port,
        "smtpUsername": settings.smtp_username,
        "smtpConfigured": !settings.smtp_password.is_empty(),
        "waiting": waiting,
        "failures": failures,
    })))
}

async fn read(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    require_site(&mut conn, &site).await?;
    view(&state, &mut conn, &site).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Change {
    /// Send with the mail server given here.
    enabled: Option<bool>,
    /// Send with the one of this server instead.
    from_server: Option<bool>,
    from: Option<String>,
    resend_api_key: Option<String>,
    smtp_host: Option<String>,
    smtp_port: Option<u16>,
    smtp_username: Option<String>,
    smtp_password: Option<String>,
    #[serde(default)]
    clear_resend_api_key: bool,
    #[serde(default)]
    clear_smtp_password: bool,
}

impl WireBody for Change {
    const MAX_BYTES: usize = 8 * 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(change): Wire<Change>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    let mut tx = Asked::By(&user.0).begin(&state.pool).await?;
    require_site(&mut tx, &site).await?;
    let before = load(&mut tx, &site).await?;
    let (was, current) = (before.way(&state), &before.settings);
    let next = current.merge(
        SettingsPatch {
            notify_from: change.from,
            resend_api_key: change.resend_api_key,
            smtp_host: change.smtp_host,
            smtp_port: change.smtp_port,
            smtp_username: change.smtp_username,
            smtp_password: change.smtp_password,
            clear_resend_api_key: change.clear_resend_api_key,
            clear_smtp_password: change.clear_smtp_password,
            ..SettingsPatch::default()
        },
        &Secrets::site(state.secret.as_ref(), &site),
    )?;
    let own = change.enabled.unwrap_or(before.own);
    if own && !next.has_mail_server() {
        return Err(Fail::field(
            "smtpHost",
            "Enter a mail server or a Resend key.",
        ));
    }
    if own && next.notify_from.is_empty() {
        return Err(Fail::field("from", "Enter the address mail is sent from."));
    }
    let after = Setup {
        own,
        // Whoever only says that mail is off means all of it.
        from_server: match (change.from_server, change.enabled) {
            (Some(yes), _) => yes && !own,
            (None, Some(_)) => false,
            (None, None) => before.from_server,
        },
        settings: next,
    };
    sqlx::query(
        "INSERT INTO site_mail (site_id, enabled, from_server, settings, updated_at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(site_id) DO UPDATE SET enabled = excluded.enabled,
            from_server = excluded.from_server, settings = excluded.settings,
            updated_at = excluded.updated_at",
    )
    .bind(&site)
    .bind(after.own)
    .bind(after.from_server)
    .bind(serde_json::to_string(&after.settings).map_err(DbError::from)?)
    .bind(gesso_db::now_ms())
    .execute(&mut *tx)
    .await
    .map_err(DbError::from)?;
    let way = after.way(&state);
    if way == Way::Off {
        sqlx::query("DELETE FROM mail_outbox WHERE site_id = ? AND status = 'pending'")
            .bind(&site)
            .execute(&mut *tx)
            .await
            .map_err(DbError::from)?;
    }
    let mut changed = current
        .changed(&after.settings)
        .replace("notifyFrom", "from");
    if way != was {
        let state = match way {
            Way::Own => "enabled",
            Way::Server => "enabled with the mail server of this server",
            Way::Off => "disabled",
        };
        changed = match changed.as_str() {
            "" => state.to_owned(),
            names => format!("{state}, {names}"),
        };
    }
    if !changed.is_empty() {
        audit::record(
            &mut *tx,
            "site.mail",
            Some(&user.0.user_id),
            Some(&site),
            Some(&ip.to_string()),
            Some(&changed),
        )
        .await?;
    }
    let saved = view(&state, &mut tx, &site).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(saved)
}

/// Send one mail to the person who asks, now, and say how it went.
async fn test(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    require_site(&mut conn, &site).await?;
    let setup = load(&mut conn, &site).await?;
    drop(conn);
    // Its own server can be tried before it is switched on.
    let way = match setup.way(&state) {
        Way::Server => Way::Server,
        _ => Way::Own,
    };
    let Some(address) = gesso_db::account::email(&state.pool, &user.0.user_id).await? else {
        return Err(ApiError::unprocessable("Your account has no email address.").into());
    };
    let sent = tokio::time::timeout(
        Duration::from_secs(25),
        deliver(
            &state,
            &ResolverFor::person(Feature::Mail, &user.0.user_id),
            (&site, way, &setup.settings),
            &address,
            "Test mail from GessoCMS",
            "Mail from this site works.\n",
        ),
    )
    .await
    .unwrap_or(Err(MailError::Network));
    Ok(Json(match sent {
        Ok(()) => json!({ "sent": true, "to": address }),
        Err(err) => json!({ "sent": false, "to": address, "error": err.to_string() }),
    }))
}

async fn deliver(
    state: &AppState,
    names: &ResolverFor,
    (site, way, settings): (&str, Way, &Settings),
    to: &str,
    subject: &str,
    text: &str,
) -> Result<(), MailError> {
    let mailer = match way {
        Way::Own => Mailer::open(settings, &Secrets::site(state.secret.as_ref(), site))?,
        Way::Server => state.config.host.mail().map(Mailer::server),
        Way::Off => None,
    };
    match mailer {
        Some(mailer) => mailer.send(names, to, subject, text).await,
        None => Err(MailError::Config),
    }
}

/// What a mail tells about. Without that there is no mail: it goes away with
/// it, and whoever may not see it any more or wants to hear nothing about it
/// gets none, see [`still`].
#[derive(Debug, Clone, Copy)]
pub(crate) enum About<'a> {
    /// Something that happened to the account of the member. It did, whatever
    /// came later, and nobody can switch these off.
    Account,
    /// The same as this entry in the bell of the member.
    Notice(&'a str),
    /// A response to this form.
    Form(&'a str),
}

pub(crate) struct Mail<'a> {
    pub site: &'a str,
    /// The member it is for. The address is the one they have when it goes out.
    pub to: &'a str,
    pub about: About<'a>,
    pub subject: &'a str,
    pub body: &'a str,
}

/// Add a mail to the outbox. A site that already has too much waiting drops it.
pub(crate) async fn queue_in(conn: &mut SqliteConnection, mail: Mail<'_>) -> Result<(), DbError> {
    let (notice, form) = match mail.about {
        About::Account => (None, None),
        About::Notice(id) => (Some(id), None),
        About::Form(id) => (None, Some(id)),
    };
    // What visitors cause gets half of the room.
    let most = match mail.about {
        About::Form(_) => MAX_FROM_OUTSIDE,
        _ => MAX_WAITING,
    };
    let now = gesso_db::now_ms();
    sqlx::query(
        "INSERT INTO mail_outbox (site_id, member_id, recipient, subject, body, next_attempt_at,
             created_at, notice_id, form_id)
         SELECT ?1, id, email, ?3, ?4, ?5, ?5, ?7, ?8 FROM users
         WHERE id = ?2 AND email IS NOT NULL
           AND (SELECT count(*) FROM mail_outbox WHERE site_id = ?1 AND status = 'pending') < ?6",
    )
    .bind(mail.site)
    .bind(mail.to)
    .bind(one_line(mail.subject))
    .bind(mail.body)
    .bind(now)
    .bind(most)
    .bind(notice)
    .bind(form)
    .execute(conn)
    .await?;
    Ok(())
}

/// A subject is one header, whatever is in the title or name it holds.
fn one_line(subject: &str) -> String {
    let plain = gesso_core::names::plain(subject);
    plain
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect()
}

#[derive(sqlx::FromRow)]
pub(crate) struct Queued {
    id: i64,
    site_id: String,
    pub recipient: String,
    pub subject: String,
    pub body: String,
    attempts: i64,
    member_id: Option<String>,
    /// It is about guests, see [`news`], and covers what they wrote up to this
    /// message.
    after_message: Option<i64>,
    /// It holds a link to a new password.
    reset: bool,
}

async fn claim(pool: &SqlitePool, now: i64) -> Result<Option<Queued>, DbError> {
    let next: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM mail_outbox WHERE status = 'pending' AND next_attempt_at <= ?
         ORDER BY next_attempt_at, id LIMIT 1",
    )
    .bind(now)
    .fetch_optional(pool)
    .await?;
    let Some(id) = next else { return Ok(None) };
    Ok(sqlx::query_as(
        "UPDATE mail_outbox SET attempts = attempts + 1, next_attempt_at = ?
         WHERE id = ? AND status = 'pending' AND next_attempt_at <= ?
         RETURNING id, site_id, recipient, subject, body, attempts, member_id, after_message, reset",
    )
    .bind(now + LEASE_MS)
    .bind(id)
    .bind(now)
    .fetch_optional(&mut *gesso_db::turn(pool).await?)
    .await?)
}

/// The next mail that is due, with its text.
pub(crate) async fn next(state: &AppState, now: i64) -> Result<Option<Queued>, DbError> {
    while let Some(mut mail) = claim(&state.pool, now).await? {
        let goes = match mail.after_message {
            Some(_) => write(state, &mut mail).await?,
            None if mail.reset => with_reset_link(state, &mut mail).await?,
            None => still(state, &mut mail).await?,
        };
        if goes {
            return Ok(Some(mail));
        }
    }
    Ok(None)
}

#[derive(sqlx::FromRow)]
struct Subject {
    member_id: String,
    form_id: Option<String>,
    /// Of the entry in the bell.
    kind: Option<String>,
    /// Nothing is left to do or to look at there.
    over: bool,
}

/// Hours can pass until a mail goes out. Whether its member may still see what
/// it is about, wants to hear of it, and at which address. If not, it goes.
async fn still(state: &AppState, mail: &mut Queued) -> Result<bool, DbError> {
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let subject: Option<Subject> = sqlx::query_as(
        "SELECT m.member_id, m.form_id, n.kind,
            CASE
              WHEN n.kind LIKE 'schedule%' THEN 0
              WHEN n.kind = 'request_submitted' THEN NOT EXISTS (SELECT 1 FROM review_requests
                WHERE id = n.review_id AND status = 'pending')
              WHEN n.kind = 'review_submitted' AND NOT EXISTS (SELECT 1 FROM approvals
                WHERE target_id = n.target_id AND status = 'in_review') THEN 1
              ELSE EXISTS (SELECT 1 FROM pages WHERE id = n.target_id AND deleted_at IS NOT NULL)
                OR EXISTS (SELECT 1 FROM items WHERE id = n.target_id AND deleted_at IS NOT NULL)
            END AS over
         FROM mail_outbox m LEFT JOIN editorial_notifications n ON n.id = m.notice_id
         WHERE m.id = ? AND m.member_id IS NOT NULL",
    )
    .bind(mail.id)
    .fetch_optional(&mut *tx)
    .await?;
    let address = match subject {
        // It went with its subject since it was taken.
        None => None,
        Some(it) => match (it.kind.as_deref().map(Kind::parse), it.form_id) {
            (Some(None), _) => None,
            _ if it.over => None,
            (Some(Some(kind)), _) => {
                let about = Some((kind.topic(), kind.needs()));
                notify::address_of(&mut tx, &mail.site_id, &it.member_id, about).await?
            }
            (None, Some(_)) => {
                let about = Some((Topic::Forms, Some(Permission::ManageSettings)));
                notify::address_of(&mut tx, &mail.site_id, &it.member_id, about).await?
            }
            (None, None) => notify::address_of(&mut tx, &mail.site_id, &it.member_id, None).await?,
        },
    };
    let Some(address) = address else {
        remove(&mut tx, mail.id).await?;
        tx.commit().await?;
        return Ok(false);
    };
    if address != mail.recipient {
        sqlx::query("UPDATE mail_outbox SET recipient = ? WHERE id = ?")
            .bind(&address)
            .bind(mail.id)
            .execute(&mut *tx)
            .await?;
        mail.recipient = address;
    }
    tx.commit().await?;
    Ok(true)
}

/// Write a mail about guests. Without anything to say it goes, in the same
/// transaction: the next message brings another.
async fn write(state: &AppState, mail: &mut Queued) -> Result<bool, DbError> {
    let (member, after) = (
        mail.member_id.as_deref().unwrap_or_default(),
        mail.after_message.unwrap_or_default(),
    );
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let letter = news::letter(&mut tx, state, &mail.site_id, member, after).await?;
    let Some(letter) = letter else {
        remove(&mut tx, mail.id).await?;
        tx.commit().await?;
        return Ok(false);
    };
    mail.recipient = letter.address;
    mail.subject = one_line(&letter.subject);
    mail.body = letter.body;
    mail.after_message = Some(letter.last);
    // For the list of mails that could not be sent.
    sqlx::query("UPDATE mail_outbox SET recipient = ?, subject = ? WHERE id = ?")
        .bind(&mail.recipient)
        .bind(&mail.subject)
        .bind(mail.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}

/// Write a mail with a link to a new password. The link is made now, so that it
/// is nowhere but in the mail, and counts from here.
async fn with_reset_link(state: &AppState, mail: &mut Queued) -> Result<bool, DbError> {
    let member = mail.member_id.clone().unwrap_or_default();
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let letter = crate::auth::reset_letter(&mut tx, state, &member).await?;
    let Some(letter) = letter else {
        remove(&mut tx, mail.id).await?;
        tx.commit().await?;
        return Ok(false);
    };
    mail.recipient = letter.address;
    mail.body = letter.body;
    sqlx::query("UPDATE mail_outbox SET recipient = ? WHERE id = ?")
        .bind(&mail.recipient)
        .bind(mail.id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(true)
}

async fn remove(conn: &mut SqliteConnection, id: i64) -> Result<(), DbError> {
    sqlx::query("DELETE FROM mail_outbox WHERE id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Send the outbox until the process stops.
pub(crate) async fn run(state: AppState) {
    let alarm = Alarm::new(&state.pool, &["mail_outbox"]);
    loop {
        let sent = send_due(&state, gesso_db::now_ms()).await;
        match sent.and(next_due(&state.pool).await) {
            Ok(due) => alarm.wait(due).await,
            Err(error) => {
                tracing::error!(%error, "sending queued mail failed");
                alarm.rest().await;
            }
        }
    }
}

/// When the next mail is to be sent, or the oldest failed one forgotten.
async fn next_due(pool: &SqlitePool) -> Result<Option<i64>, DbError> {
    let (send, forget): (Option<i64>, Option<i64>) = sqlx::query_as(
        "SELECT (SELECT min(next_attempt_at) FROM mail_outbox WHERE status = 'pending'),
                (SELECT min(created_at) FROM mail_outbox WHERE status = 'failed')",
    )
    .fetch_one(pool)
    .await?;
    let forget = forget.map(|failed_at| failed_at + KEEP_FAILED_MS + 1);
    Ok(send.into_iter().chain(forget).min())
}

pub(crate) async fn send_due(state: &AppState, now: i64) -> Result<(), DbError> {
    sqlx::query("DELETE FROM mail_outbox WHERE status = 'failed' AND created_at < ?")
        .bind(now - KEEP_FAILED_MS)
        .execute(&mut *gesso_db::turn(&state.pool).await?)
        .await?;
    let names = ResolverFor::feature(Feature::Mail);
    while let Some(mail) = next(state, now).await? {
        let mut conn = state.pool.acquire().await?;
        let setup = load(&mut conn, &mail.site_id).await?;
        drop(conn);
        let sent = tokio::time::timeout(
            SEND_TIMEOUT,
            deliver(
                state,
                &names,
                (&mail.site_id, setup.way(state), &setup.settings),
                &mail.recipient,
                &mail.subject,
                &mail.body,
            ),
        )
        .await
        .unwrap_or(Err(MailError::Network));
        settle(&state.pool, &mail, sent, now).await?;
    }
    Ok(())
}

/// What becomes of a mail after a try to send it.
pub(crate) async fn settle(
    pool: &SqlitePool,
    mail: &Queued,
    sent: Result<(), MailError>,
    now: i64,
) -> Result<(), DbError> {
    let mut conn = gesso_db::turn(pool).await?;
    let Err(err) = sent else {
        if mail.after_message.is_none() {
            return remove(&mut conn, mail.id).await;
        }
        // Waits for what guests write in the meantime.
        sqlx::query(
            "UPDATE mail_outbox SET after_message = ?, next_attempt_at = ?, attempts = 0,
                 recipient = '', subject = '', error = NULL WHERE id = ?",
        )
        .bind(mail.after_message)
        .bind(now + news::MAIL_EVERY_MS)
        .bind(mail.id)
        .execute(&mut *conn)
        .await?;
        return Ok(());
    };
    if matches!(err, MailError::Busy) {
        // Nobody was asked, so this was no attempt.
        sqlx::query(
            "UPDATE mail_outbox SET attempts = attempts - 1, next_attempt_at = ? WHERE id = ?",
        )
        .bind(now + NOT_ASKED_MS)
        .bind(mail.id)
        .execute(&mut *conn)
        .await?;
        return Ok(());
    }
    tracing::warn!(error = %err, site_id = %mail.site_id, "notification mail failed");
    let retry = match err {
        MailError::Network | MailError::Smtp(_) => usize::try_from(mail.attempts - 1)
            .ok()
            .and_then(|done| RETRY_AFTER_SECS.get(done)),
        // Trying again cannot fix the settings.
        _ => None,
    };
    sqlx::query("UPDATE mail_outbox SET status = ?, error = ?, next_attempt_at = ? WHERE id = ?")
        .bind(if retry.is_some() { "pending" } else { "failed" })
        .bind(err.to_string())
        .bind(now + retry.copied().unwrap_or_default() * 1000)
        .bind(mail.id)
        .execute(&mut *conn)
        .await?;
    Ok(())
}

#[derive(Serialize, Deserialize, sqlx::FromRow)]
#[serde(deny_unknown_fields)]
struct Preferences {
    mentions: bool,
    comments: bool,
    reviews: bool,
    schedules: bool,
    forms: bool,
}

impl WireBody for Preferences {
    const MAX_BYTES: usize = 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

async fn preferences(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
) -> Res<Json<Value>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let saved: Option<Preferences> = sqlx::query_as(
        "SELECT mentions, comments, reviews, schedules, forms FROM notification_preferences
         WHERE user_id = ?",
    )
    .bind(&user.0.user_id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(DbError::from)?;
    // Same defaults as `notify::Topic::wanted`.
    let preferences = saved.unwrap_or(Preferences {
        mentions: true,
        comments: true,
        reviews: true,
        schedules: true,
        forms: false,
    });
    let mail: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sites_with_mail)")
        .fetch_one(&mut *conn)
        .await
        .map_err(DbError::from)?;
    drop(conn);
    let email = gesso_db::account::email(&state.pool, &user.0.user_id).await?;
    Ok(Json(json!({
        "preferences": preferences,
        "email": email,
        "mailEnabled": mail,
        "canReceiveForms": user.can(Permission::ManageSettings),
    })))
}

async fn save_preferences(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Wire(wanted): Wire<Preferences>,
) -> Res<Json<Value>> {
    sqlx::query(
        "INSERT INTO notification_preferences
            (user_id, mentions, comments, reviews, schedules, forms) VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(user_id) DO UPDATE SET mentions = excluded.mentions,
            comments = excluded.comments, reviews = excluded.reviews,
            schedules = excluded.schedules, forms = excluded.forms",
    )
    .bind(&user.0.user_id)
    .bind(wanted.mentions)
    .bind(wanted.comments)
    .bind(wanted.reviews)
    .bind(wanted.schedules)
    .bind(wanted.forms)
    .execute(&mut *gesso_db::turn(&state.pool).await?)
    .await
    .map_err(DbError::from)?;
    preferences(State(state), Extension(user)).await
}
