//! A link to a new password by mail, for whoever forgot theirs.
//!
//! The answer is the same for every address and comes before anybody looks for
//! an account, so neither what it says nor how long it takes tells one.
//! Nothing ends until the link is used: the password, the recovery key and the
//! links an owner made go on working.

use super::*;
use gesso_db::reset_mails;
use sqlx::SqliteConnection;

const SUBJECT: &str = "A new password for your account";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Forgot {
    email: String,
}

impl WireBody for Forgot {
    const MAX_BYTES: usize = 512;
    fn validate(&self) -> Res<()> {
        check_len(&self.email, EMAIL_FIELD_MAX)
    }
}

pub(super) async fn ask(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Wire(body): Wire<Forgot>,
) -> Res<Response> {
    if !reset_mails::possible(&state.pool).await? {
        return Err(ApiError::conflict(
            "This server sends no mail for that. Use your recovery key, or ask an owner for a link.",
        )
        .into());
    }
    let email = valid_email(&body.email)?;
    let counted = state
        .auth
        .forgot_lock
        .attempt(Caller::address(ip), now_u64());
    counted.map(drop).map_err(Reply::Locked)?;
    let busy = |_| Reply::Locked(5_000);
    let place = state
        .auth
        .forgotten
        .clone()
        .try_acquire_owned()
        .map_err(busy)?;
    tokio::spawn(async move {
        let _place = place;
        if let Err(error) = send(&state, &email, ip).await {
            tracing::error!(%error, "a mail with a link to a new password could not be written");
        }
    });
    Ok((StatusCode::ACCEPTED, Json(json!({ "ok": true }))).into_response())
}

async fn send(state: &AppState, email: &str, ip: IpAddr) -> Result<(), DbError> {
    let Some(user) = reset_mails::ask(&state.pool, email, SUBJECT, now()).await? else {
        return Ok(());
    };
    let ip = ip.to_string();
    let mut turn = gesso_db::turn(&state.pool).await?;
    // Nobody is signed in, so it has no actor.
    audit::record(
        &mut *turn,
        "reset_mail_asked",
        None,
        Some(&user),
        Some(&ip),
        None,
    )
    .await
}

pub(crate) struct ResetLetter {
    pub address: String,
    pub body: String,
}

/// Write such a mail now that it goes out, and make its link.
pub(crate) async fn reset_letter(
    conn: &mut SqliteConnection,
    state: &AppState,
    user: &str,
) -> Result<Option<ResetLetter>, DbError> {
    let token = session::new_token().map_err(|_| DbError::Sqlx(sqlx::Error::WorkerCrashed))?;
    let hash = session::hash_token(&token);
    let Some(reader) = reset_mails::issue(conn, user, &hash, now()).await? else {
        return Ok(None);
    };
    let editor = format!("{}/editor/", state.origin);
    let who = &reader.name;
    let body = if reader.needs_provider {
        format!(
            "Hello {who},\n\nsomebody asked for a new password for your account. Your team signs in \
             through an identity provider, so a password would open nothing here. Use the button of \
             the provider on this page:\n{editor}\n\n\
             If you did not ask, there is nothing to do.\n"
        )
    } else if reader.only_passkey {
        format!(
            "Hello {who},\n\nsomebody asked for a new password for your account. You sign in with a \
             passkey, and your account has no password, so this mail has no link to a new one. Use \
             your passkey on this page:\n{editor}\n\n\
             If you no longer have it, ask an owner of the site for a link. If you are the only \
             owner, ask whoever runs this server.\n\n\
             If you did not ask, there is nothing to do.\n"
        )
    } else {
        let code = match reader.two_factor {
            true => {
                "Two-step sign-in stays on: you also need a code from your app, or one of your \
                 recovery codes.\n\n"
            }
            false => "",
        };
        format!(
            "Hello {who},\n\nsomebody asked for a new password for your account. Choose one \
             here:\n{editor}?reset#{token}\n\nThe link works for one hour, and once.\n\n{code}\
             If you did not ask, there is nothing to do: your password stays as it is.\n"
        )
    };
    Ok(Some(ResetLetter {
        address: reader.email,
        body,
    }))
}

/// Tell somebody that the password of their account is a new one.
pub(super) async fn tell(state: &AppState, user: &str, ip: IpAddr) {
    let body = format!(
        "Your account has a new password, chosen from {ip}. Every browser that was signed in to it \
         was signed out.\n\nIf that was you, there is nothing to do.\n\n\
         If not, ask an owner of the site for help right away, or choose another password \
         here:\n{}/editor/\n",
        state.origin
    );
    let told = async {
        let mut tx = gesso_db::begin_immediate(&state.pool).await?;
        crate::mail::to_account(&mut tx, user, "Your account has a new password", &body).await?;
        tx.commit().await?;
        Ok::<_, DbError>(())
    };
    if let Err(error) = told.await {
        tracing::error!(%error, "the mail about a new password could not be written");
    }
}

// ----------------------------------------------------------------- the switch

async fn switch(state: &AppState) -> Res<Json<Value>> {
    Ok(Json(json!({
        "allowed": reset_mails::allowed(&state.pool).await?,
        // Without mail it does nothing.
        "works": reset_mails::possible(&state.pool).await?,
    })))
}

pub(super) async fn allowed(State(state): State<AppState>) -> Res<Json<Value>> {
    switch(&state).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Allow {
    allowed: bool,
}

impl WireBody for Allow {
    const MAX_BYTES: usize = 64;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

pub(super) async fn allow(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    Extension(AuthUser(me)): Extension<AuthUser>,
    Wire(body): Wire<Allow>,
) -> Res<Json<Value>> {
    let ip = ip.to_string();
    let by = Audit {
        actor: Some(&me.user_id),
        ip: Some(&ip),
    };
    reset_mails::allow(&state.pool, Asked::By(&me), body.allowed, by).await?;
    switch(&state).await
}
