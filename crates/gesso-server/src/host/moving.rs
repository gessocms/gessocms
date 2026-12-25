//! A site that moves here from another server: a backup of it, opened and
//! looked through beside the live files, until somebody says yes.

use crate::backup::restore::{self, size, Staged};
use crate::backup::BackupError;
use crate::config::Config;
use crate::http::origin_host;
use crate::secretbox;
use crate::startup;
use gesso_core::roles::Role;
use gesso_db::sessions::Asked;
use gesso_db::Database;
use serde::Serialize;
use std::path::Path;

/// How long the one-time password works that an owner gets on arrival.
const RESET_MS: i64 = 24 * 60 * 60 * 1000;

pub(crate) struct Arrived {
    pub staged: Staged,
    pub report: Report,
}

/// What came, for whoever decides.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Report {
    pub id: String,
    pub site: Option<String>,
    pub created_at: Option<i64>,
    pub people: usize,
    /// Pictures and files.
    pub files: usize,
    pub bytes: u64,
    /// Where it was.
    pub from: Option<String>,
    /// Passkeys belong to a host name.
    pub passkeys_work: bool,
    pub passkeys: i64,
    pub key: Key,
    /// People with a second step from an authenticator app.
    pub two_factor: usize,
    pub owners: Vec<Owner>,
}

/// Whether the saved passwords and keys can be read here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Key {
    /// Nothing is saved.
    Unused,
    /// It came along, or this server has the same.
    Here,
    Missing,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Owner {
    id: String,
    name: String,
    email: Option<String>,
    /// Can sign in here with a password.
    pub password: bool,
    two_factor: bool,
}

fn message(text: &str) -> BackupError {
    BackupError::Message(text.into())
}

/// Unpack and look through the archive. Blocks for as long as that takes.
pub(crate) async fn arrive(config: &Config, archive: &Path) -> Result<Arrived, BackupError> {
    let staged = restore::arrive(config, archive).await?;
    let media = staged.media.unwrap_or_default();
    let pool = gesso_db::open::open(&Database::File(staged.database()), false).await?;
    gesso_db::open::migrate(&pool).await?;
    let from = gesso_db::meta::get(&pool, startup::ORIGIN).await?;
    let methods = gesso_db::two_factor::methods(&pool).await?;
    let mut owners = Vec::new();
    let people = gesso_db::users::list(&pool).await?;
    for user in people.iter().filter(|u| u.role == Role::Owner) {
        let how = methods.iter().find(|m| m.user_id == user.id);
        let has = gesso_db::passwords::hash_for(&pool, &user.id)
            .await?
            .is_some();
        owners.push(Owner {
            password: has && gesso_db::sso::may_sign_in_here(&pool, &user.id).await?,
            id: user.id.clone(),
            name: user.name.clone(),
            email: how.and_then(|m| m.email.clone()),
            two_factor: how.is_some_and(|m| m.two_factor),
        });
    }
    if owners.is_empty() {
        return Err(message("a site that nobody owns"));
    }
    let report = Report {
        id: gesso_core::content::new_id(),
        site: gesso_db::sites::first_name(&pool).await?,
        created_at: staged.created_at,
        people: people.len(),
        files: media.files,
        bytes: media.bytes,
        passkeys_work: from.as_deref().and_then(origin_host) == origin_host(&config.origin),
        passkeys: methods.iter().map(|m| m.passkeys).sum(),
        from,
        key: key(config, &pool, &staged.key()).await?,
        two_factor: methods.iter().filter(|m| m.two_factor).count(),
        owners,
    };
    pool.close().await;
    Ok(Arrived { staged, report })
}

/// Also leaves behind a key that came and opens nothing, or the one of this
/// server would have to make room for it.
async fn key(config: &Config, pool: &sqlx::SqlitePool, came: &Path) -> Result<Key, BackupError> {
    let (all, _) = secretbox::count(pool, None).await?;
    if all == 0 {
        return Ok(Key::Unused);
    }
    let mut useless = false;
    if let Ok(key) = secretbox::read_key(came) {
        let (_, lost) = secretbox::count(pool, key.expose()).await?;
        if lost == 0 {
            return Ok(Key::Here);
        }
        useless = lost == all;
    }
    let ours = match &config.secret {
        Some(key) => secretbox::count(pool, key.expose()).await?.1 == 0,
        None => false,
    };
    if useless || (ours && came.exists()) {
        std::fs::remove_file(came)?;
    }
    Ok(if ours { Key::Here } else { Key::Missing })
}

/// Why it cannot go on.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    WrongKey,
    WhichOwner,
}

/// Make ready what [`arrive`] unpacked. `key` opens the saved passwords.
/// `owner` gets a one-time key for a new password, which is returned.
pub(crate) async fn settle(
    arrived: &mut Arrived,
    key: Option<&str>,
    owner: Option<&str>,
    ip: &str,
) -> Result<Result<Option<String>, Stop>, BackupError> {
    let report = &arrived.report;
    let who = match owner {
        Some(id) => match report.owners.iter().find(|o| o.id == id) {
            Some(owner) => Some(owner),
            None => return Ok(Err(Stop::WhichOwner)),
        },
        // Nobody could sign in and let the others in.
        None if !report.passkeys_work && !report.owners.iter().any(|o| o.password) => {
            return Ok(Err(Stop::WhichOwner))
        }
        None => None,
    };
    let database = Database::File(arrived.staged.database());
    let pool = gesso_db::open::open(&database, false).await?;
    let mut lost = report.key == Key::Missing;
    if let (true, Some(key)) = (lost, key.map(str::trim).filter(|k| !k.is_empty())) {
        if secretbox::count(&pool, Some(key)).await?.1 > 0 {
            pool.close().await;
            return Ok(Err(Stop::WrongKey));
        }
        let file = arrived.staged.key();
        // One that came along and does not open them.
        let _ = std::fs::remove_file(&file);
        secretbox::hand_over(&pool, key, &file).await?;
        lost = false;
    }
    let mut opened = None;
    if let Some(owner) = who {
        let raw = crate::auth::new_secret().map_err(|_| message("no entropy"))?;
        let now = gesso_db::now_ms();
        gesso_db::sso::exempt(&pool, &owner.id).await?;
        gesso_db::passwords::create_reset(
            &pool,
            Asked::Here,
            &owner.id,
            &crate::auth::hash_secret(&raw),
            // Nobody can check the codes of the app without the key.
            lost && owner.two_factor,
            now,
            now + RESET_MS,
        )
        .await?;
        opened = Some(raw);
    }
    let mut detail = match report.created_at {
        Some(at) => format!("backup from {}", crate::datadir::readable_time(at)),
        None => "backup".to_owned(),
    };
    if let Some(from) = &report.from {
        detail.push_str(&format!(" of {from}"));
    }
    detail.push_str(&format!(", {}", size(report.bytes)));
    if let Some(owner) = who {
        detail.push_str(&format!(", new password for {}", owner.name));
    }
    let mut turn = gesso_db::turn(&pool).await?;
    gesso_db::audit::record(
        &mut *turn,
        "site.moved",
        None,
        None,
        Some(ip),
        Some(&detail),
    )
    .await?;
    drop(turn);
    pool.close().await;
    arrived.report.key = if lost { Key::Missing } else { Key::Here };
    Ok(Ok(opened))
}
