//! Secrets kept in the database: mail passwords, Turnstile keys, webhook
//! signing secrets, API keys and authenticator secrets, plus the server key that
//! encrypts them.
//!
//! The server key is `GESSO_SECRET`, or a random one generated into
//! `{data_dir}/secret.key` on first start. Each purpose derives its own key
//! from it with HKDF-SHA256 and seals with ChaCha20-Poly1305. A sealed value is
//! bound to the row and field it belongs to, so it cannot be moved to another.

use crate::config::{Config, Secret};
use crate::datadir;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use sha2::{Digest, Sha256};
use std::io::{ErrorKind, Read, Write};
use std::path::Path;
use zeroize::{Zeroize, Zeroizing};

pub const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;
/// Shortest server secret accepted.
pub const MIN_SERVER_SECRET: usize = 16;
/// Name of the generated key inside the data directory. Not part of a backup
/// unless asked for: an archive that holds both is as good as plain text.
pub const KEY_FILE: &str = "secret.key";
const PREFIX: &str = "sealed:v1:";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CryptoError;

impl std::fmt::Display for CryptoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("encryption failed")
    }
}

/// What a value is for. Every purpose uses a different key. The labels are part
/// of the stored format and must not change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Webhook,
    /// Mail and Turnstile secrets, in form and site settings.
    Mail,
    Ai,
    Deploy,
    /// Shared secret of an authenticator app.
    TwoFactor,
    /// Client secret of the identity provider.
    Sso,
    /// What a head office signs with, and what a location proves itself with.
    Brand,
    /// The keys that read how other installations are, and the one that says
    /// there who somebody is.
    Sites,
}

impl Purpose {
    fn labels(self) -> (&'static [u8], &'static [u8]) {
        match self {
            Purpose::Webhook => (b"gesso-webhook-v1", b"secret"),
            Purpose::Mail => (b"gesso-mail-v1", b"secret"),
            Purpose::Ai => (b"gesso-ai-v1", b"api-key"),
            Purpose::Deploy => (b"gesso-deploy-v1", b"secret"),
            Purpose::TwoFactor => (b"gesso-totp-v1", b"secret"),
            Purpose::Sso => (b"gesso-sso-v1", b"client-secret"),
            Purpose::Brand => (b"gesso-brand-v1", b"secret"),
            Purpose::Sites => (b"gesso-sites-v1", b"secret"),
        }
    }
}

/// Encrypt `plain` for the row or field named by `context`.
pub fn seal_parts(
    server: &str,
    purpose: Purpose,
    context: &[u8],
    plain: &[u8],
) -> Result<([u8; NONCE_LEN], Vec<u8>), CryptoError> {
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|_| CryptoError)?;
    let sealed = aead(server, purpose, &nonce, context, plain, true)?;
    Ok((nonce, sealed))
}

pub fn open_parts(
    server: &str,
    purpose: Purpose,
    context: &[u8],
    nonce: &[u8],
    sealed: &[u8],
) -> Result<Zeroizing<Vec<u8>>, CryptoError> {
    let nonce = nonce.try_into().map_err(|_| CryptoError)?;
    aead(server, purpose, &nonce, context, sealed, false).map(Zeroizing::new)
}

/// Text form for a JSON or TEXT column. An empty value stays empty.
pub fn seal(
    server: &str,
    purpose: Purpose,
    context: &str,
    plain: &str,
) -> Result<String, CryptoError> {
    if plain.is_empty() {
        return Ok(String::new());
    }
    let (nonce, sealed) = seal_parts(server, purpose, context.as_bytes(), plain.as_bytes())?;
    let mut raw = nonce.to_vec();
    raw.extend_from_slice(&sealed);
    Ok(format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(raw)))
}

pub fn open(
    server: &str,
    purpose: Purpose,
    context: &str,
    stored: &str,
) -> Result<String, CryptoError> {
    if stored.is_empty() {
        return Ok(String::new());
    }
    let raw = stored.strip_prefix(PREFIX).ok_or(CryptoError)?;
    let raw = URL_SAFE_NO_PAD.decode(raw).map_err(|_| CryptoError)?;
    let (nonce, sealed) = raw.split_at_checked(NONCE_LEN).ok_or(CryptoError)?;
    let plain = open_parts(server, purpose, context.as_bytes(), nonce, sealed)?;
    String::from_utf8(plain.to_vec()).map_err(|_| CryptoError)
}

pub fn is_sealed(stored: &str) -> bool {
    stored.starts_with(PREFIX)
}

fn aead(
    server: &str,
    purpose: Purpose,
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    input: &[u8],
    encrypt: bool,
) -> Result<Vec<u8>, CryptoError> {
    use chacha20poly1305::aead::{Aead, KeyInit, Payload};
    use chacha20poly1305::ChaCha20Poly1305;

    if server.len() < MIN_SERVER_SECRET || aad.is_empty() {
        return Err(CryptoError);
    }
    let mut key = derive_key(server, purpose);
    let cipher = ChaCha20Poly1305::new(&key.into());
    key.zeroize();
    let nonce = &(*nonce).into();
    let payload = Payload { msg: input, aad };
    if encrypt {
        cipher.encrypt(nonce, payload).map_err(|_| CryptoError)
    } else {
        cipher.decrypt(nonce, payload).map_err(|_| CryptoError)
    }
}

/// HKDF-SHA256 with one output block.
fn derive_key(server: &str, purpose: Purpose) -> [u8; KEY_LEN] {
    let (salt, label) = purpose.labels();
    let mut prk = hmac_sha256(salt, server.as_bytes());
    let mut info = label.to_vec();
    info.push(1);
    let okm = hmac_sha256(&prk, &info);
    prk.zeroize();
    okm
}

pub(crate) fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        k[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(k.map(|b| b ^ 0x36));
    inner.update(data);
    let mut outer = Sha256::new();
    outer.update(k.map(|b| b ^ 0x5c));
    outer.update(inner.finalize());
    k.zeroize();
    outer.finalize().into()
}

/// The key new values are sealed with, and the one older values may still use.
pub struct Keyring {
    pub current: Secret,
    previous: Option<Secret>,
}

/// `GESSO_SECRET` when set, else the generated key. When both exist, values
/// sealed with the generated key are resealed by [`migrate`].
pub fn load(config: &Config) -> std::io::Result<Keyring> {
    let path = config.data_dir.join(KEY_FILE);
    if let Some(secret) = config.secret.as_ref().filter(|s| s.expose().is_some()) {
        let previous = match read_key(&path) {
            Ok(key) => Some(key),
            Err(err) if err.kind() == ErrorKind::NotFound => None,
            Err(err) => return Err(err),
        };
        return Ok(Keyring {
            current: secret.clone(),
            previous,
        });
    }
    let current = match read_key(&path) {
        Err(err) if err.kind() == ErrorKind::NotFound => create_key(&path)?,
        other => other?,
    };
    Ok(Keyring {
        current,
        previous: None,
    })
}

pub(crate) fn read_key(path: &Path) -> std::io::Result<Secret> {
    let mut text = Zeroizing::new(String::new());
    std::fs::File::open(path)?.read_to_string(&mut text)?;
    datadir::restrict_file(path)?;
    let key = text.trim();
    if key.len() < 32 || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(std::io::Error::other(format!(
            "{} is damaged. Restore it from your copy, or delete it and enter the saved \
             passwords and API keys again.",
            path.display()
        )));
    }
    Ok(Secret::new(key))
}

/// Whether the generated key in `file` is `secret`.
pub(crate) fn is_key(file: &Path, secret: &str) -> bool {
    read_key(file).is_ok_and(|key| key.expose() == Some(secret))
}

/// Seal every value in a copy of the database anew, with a key made for it in
/// `path`. For a copy that leaves a server whose own key must stay there.
pub(crate) async fn hand_over(
    copy: &sqlx::SqlitePool,
    secret: &str,
    path: &Path,
) -> Result<(), gesso_db::DbError> {
    let keys = Keyring {
        current: create_key(path).map_err(sqlx::Error::Io)?,
        previous: Some(Secret::new(secret)),
    };
    migrate(copy, &keys).await.map(|_| ())
}

/// How many saved passwords and keys there are, and how many of them `key`
/// does not open. Changes nothing.
pub(crate) async fn count(
    pool: &sqlx::SqlitePool,
    key: Option<&str>,
) -> Result<(usize, usize), gesso_db::DbError> {
    // Nothing is sealed with this one, so every value is looked at.
    let nobodys = Zeroizing::new(getrandom_hex()?);
    let keys = Keyring {
        current: Secret::new(nobodys.as_str()),
        previous: key.map(Secret::new),
    };
    let mut tx = gesso_db::begin_immediate(pool).await?;
    let tally = reseal(&mut tx, &keys).await?;
    tx.rollback().await?;
    Ok((tally.changed + tally.lost, tally.lost))
}

fn getrandom_hex() -> Result<String, sqlx::Error> {
    let mut raw = Zeroizing::new([0u8; 32]);
    getrandom::fill(raw.as_mut_slice())
        .map_err(|_| sqlx::Error::Io(std::io::Error::other("no entropy")))?;
    Ok(raw.iter().map(|b| format!("{b:02x}")).collect())
}

fn create_key(path: &Path) -> std::io::Result<Secret> {
    let text = Zeroizing::new(
        getrandom_hex().map_err(|_| std::io::Error::other("no entropy for the encryption key"))?,
    );
    match datadir::create_private_file(path) {
        Ok(mut file) => {
            file.write_all(text.as_bytes())?;
            file.write_all(b"\n")?;
            file.sync_all()?;
            tracing::info!(
                path = %path.display(),
                "created the key that encrypts saved passwords and API keys. Backups leave it \
                 out: keep a copy somewhere safe"
            );
            Ok(Secret::new(text.as_str()))
        }
        // Another process won the race.
        Err(err) if err.kind() == ErrorKind::AlreadyExists => read_key(path),
        Err(err) => Err(err),
    }
}

/// Seal values an older version stored as plain text, and reseal values that
/// still use the generated key after `GESSO_SECRET` was set. Runs on every start
/// and changes nothing once done.
pub async fn migrate(pool: &sqlx::SqlitePool, keys: &Keyring) -> Result<Tally, gesso_db::DbError> {
    let mut tx = gesso_db::begin_immediate(pool).await?;
    // Overwrite the old text in the file instead of only unlinking it.
    sqlx::query("PRAGMA secure_delete = ON")
        .execute(&mut *tx)
        .await?;
    let tally = reseal(&mut tx, keys).await?;
    if tally.changed > 0 {
        gesso_db::meta::set(&mut *tx, REWRITE, Some("1")).await?;
    }
    tx.commit().await?;
    if tally.changed > 0 {
        tracing::info!(count = tally.changed, "encrypted saved secrets");
    }
    rewrite_file(pool).await?;
    if tally.lost > 0 {
        tracing::error!(
            count = tally.lost,
            "some saved secrets cannot be opened with the current key. Start with the previous \
             GESSO_SECRET or restore {KEY_FILE}, or enter those passwords and API keys again"
        );
    }
    Ok(tally)
}

async fn reseal(
    conn: &mut sqlx::SqliteConnection,
    keys: &Keyring,
) -> Result<Tally, gesso_db::DbError> {
    let mut tally = Tally::default();
    crate::forms::migrate_secrets(conn, keys, &mut tally).await?;
    for (table, id, purpose) in [
        ("webhooks", "id", Purpose::Webhook),
        ("deploy_targets", "kind", Purpose::Deploy),
        ("two_factor", "user_id", Purpose::TwoFactor),
        ("sso", "id", Purpose::Sso),
        ("installations", "id", Purpose::Sites),
        ("installation_key", "id", Purpose::Sites),
    ] {
        reseal_table(conn, keys, table, id, purpose, &mut tally).await?;
    }
    reseal_ai(conn, keys, &mut tally).await?;
    crate::webhooks::address::migrate(conn, keys, &mut tally).await?;
    crate::brand::reseal(conn, keys, &mut tally).await?;
    Ok(tally)
}

/// Set while the database file may still hold old values. `secure_delete` wipes
/// only the cell it frees; copies from earlier writes stay in unused parts of
/// the file until it is written anew.
const REWRITE: &str = "rewrite_after_encryption";

/// Write the database file anew after secrets were encrypted. A failure, such
/// as a full disk, does not stop the server; the next start tries again.
async fn rewrite_file(pool: &sqlx::SqlitePool) -> Result<(), gesso_db::DbError> {
    if gesso_db::meta::get(pool, REWRITE).await?.is_none() {
        return Ok(());
    }
    let done = async {
        let mut turn = gesso_db::turn(pool).await?;
        sqlx::query("VACUUM").execute(&mut *turn).await?;
        // The write-ahead log still holds the old pages.
        let (busy, ..): (i64, i64, i64) = sqlx::query_as("PRAGMA wal_checkpoint(TRUNCATE)")
            .fetch_one(&mut *turn)
            .await?;
        Ok::<_, gesso_db::DbError>(busy == 0)
    };
    match done.await {
        Ok(true) => {
            let mut turn = gesso_db::turn(pool).await?;
            gesso_db::meta::set(&mut *turn, REWRITE, None).await
        }
        Ok(false) => {
            tracing::warn!("another program is using the database file, so unencrypted copies of saved secrets may still be in it. The next start removes them");
            Ok(())
        }
        Err(error) => {
            tracing::error!(%error, "could not rewrite the database file, so unencrypted copies of saved secrets may still be in it. Check the free disk space and start again");
            Ok(())
        }
    }
}

/// What [`migrate`] did, for the log.
#[derive(Default)]
pub struct Tally {
    pub changed: usize,
    /// Of those, the ones that were plain text until now.
    pub plain: usize,
    pub lost: usize,
}

impl Keyring {
    fn key(secret: &Secret) -> &str {
        secret.expose().unwrap_or_default()
    }

    /// Bring one text value up to date. `None` when it already is, or cannot
    /// be opened.
    pub fn refresh(
        &self,
        purpose: Purpose,
        context: &str,
        stored: &str,
        tally: &mut Tally,
    ) -> Option<String> {
        if stored.is_empty() {
            return None;
        }
        let current = Self::key(&self.current);
        let plain = if !is_sealed(stored) {
            Zeroizing::new(stored.to_owned())
        } else if open(current, purpose, context, stored).is_ok() {
            return None;
        } else if let Some(plain) = self
            .previous
            .as_ref()
            .and_then(|old| open(Self::key(old), purpose, context, stored).ok())
        {
            Zeroizing::new(plain)
        } else {
            tally.lost += 1;
            return None;
        };
        let sealed = seal(current, purpose, context, &plain).ok()?;
        tally.changed += 1;
        tally.plain += usize::from(!is_sealed(stored));
        Some(sealed)
    }

    /// The same for a nonce and ciphertext stored in two columns.
    fn refresh_parts(
        &self,
        purpose: Purpose,
        context: &[u8],
        nonce: &[u8],
        sealed: &[u8],
        tally: &mut Tally,
    ) -> Option<([u8; NONCE_LEN], Vec<u8>)> {
        let current = Self::key(&self.current);
        if open_parts(current, purpose, context, nonce, sealed).is_ok() {
            return None;
        }
        let Some(plain) = self
            .previous
            .as_ref()
            .and_then(|old| open_parts(Self::key(old), purpose, context, nonce, sealed).ok())
        else {
            tally.lost += 1;
            return None;
        };
        let fresh = seal_parts(current, purpose, context, &plain).ok()?;
        tally.changed += 1;
        Some(fresh)
    }
}

async fn reseal_table(
    conn: &mut sqlx::SqliteConnection,
    keys: &Keyring,
    table: &'static str,
    id: &'static str,
    purpose: Purpose,
    tally: &mut Tally,
) -> Result<(), gesso_db::DbError> {
    let rows: Vec<(String, Vec<u8>, Vec<u8>)> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT {id}, nonce, ciphertext FROM {table}
         WHERE nonce IS NOT NULL AND ciphertext IS NOT NULL"
    )))
    .fetch_all(&mut *conn)
    .await?;
    for (row, nonce, sealed) in rows {
        let fresh = keys.refresh_parts(purpose, row.as_bytes(), &nonce, &sealed, tally);
        if let Some((nonce, sealed)) = fresh {
            sqlx::query(sqlx::AssertSqlSafe(format!(
                "UPDATE {table} SET nonce = ?, ciphertext = ? WHERE {id} = ?"
            )))
            .bind(nonce.to_vec())
            .bind(sealed)
            .bind(row)
            .execute(&mut *conn)
            .await?;
        }
    }
    Ok(())
}

/// Whose key it is, `None` for the team, then the provider and what is stored.
type AiKey = (Option<String>, String, Vec<u8>, Vec<u8>);

async fn reseal_ai(
    conn: &mut sqlx::SqliteConnection,
    keys: &Keyring,
    tally: &mut Tally,
) -> Result<(), gesso_db::DbError> {
    let rows: Vec<AiKey> = sqlx::query_as(
        "SELECT user_id, provider, nonce, ciphertext FROM ai_credentials
         WHERE nonce IS NOT NULL AND ciphertext IS NOT NULL
         UNION ALL SELECT NULL, provider, nonce, ciphertext FROM ai_team
         WHERE nonce IS NOT NULL AND ciphertext IS NOT NULL",
    )
    .fetch_all(&mut *conn)
    .await?;
    for (user, provider, nonce, sealed) in rows {
        let whose = user.as_deref().unwrap_or(crate::ai::team::WHOSE);
        let Ok(context) = crate::ai::crypto::aad(whose, &provider) else {
            continue;
        };
        let fresh = keys.refresh_parts(Purpose::Ai, &context, &nonce, &sealed, tally);
        if let Some((nonce, sealed)) = fresh {
            let update = match &user {
                Some(_) => "UPDATE ai_credentials SET nonce = ?, ciphertext = ? WHERE user_id = ?",
                None => "UPDATE ai_team SET nonce = ?, ciphertext = ? WHERE ? IS NULL",
            };
            sqlx::query(update)
                .bind(nonce.to_vec())
                .bind(sealed)
                .bind(user)
                .execute(&mut *conn)
                .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVER: &str = "test-secret-value";
    const OTHER: &str = "another-secret-value";

    fn keyring(current: &str, previous: Option<&str>) -> Keyring {
        Keyring {
            current: Secret::new(current),
            previous: previous.map(Secret::new),
        }
    }

    fn temp_config(tag: &str) -> Config {
        let mut config = crate::config::test_config();
        config.data_dir =
            std::env::temp_dir().join(format!("gesso-key-{tag}-{}", gesso_core::content::new_id()));
        config.secret = None;
        config
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn a_sealed_value_opens_only_with_its_key_purpose_and_context() {
        let sealed = seal(
            SERVER,
            Purpose::Mail,
            "f1:smtpPassword",
            "p\u{e4}ss \"word\"",
        )
        .unwrap();
        assert!(is_sealed(&sealed) && !sealed.contains("word"));
        assert_eq!(
            open(SERVER, Purpose::Mail, "f1:smtpPassword", &sealed).unwrap(),
            "p\u{e4}ss \"word\""
        );
        assert!(open(OTHER, Purpose::Mail, "f1:smtpPassword", &sealed).is_err());
        assert!(open(SERVER, Purpose::Webhook, "f1:smtpPassword", &sealed).is_err());
        assert!(open(SERVER, Purpose::Mail, "f2:smtpPassword", &sealed).is_err());
        assert!(open(SERVER, Purpose::Mail, "f1:smtpPassword", "plain").is_err());
        assert!(open(SERVER, Purpose::Mail, "f1:smtpPassword", "sealed:v1:AAAA").is_err());
        assert!(seal("short", Purpose::Mail, "f1:x", "value").is_err());
        assert_eq!(seal(SERVER, Purpose::Mail, "f1:x", "").unwrap(), "");
        assert_eq!(open(SERVER, Purpose::Mail, "f1:x", "").unwrap(), "");
        // A fresh nonce every time.
        assert_ne!(
            sealed,
            seal(
                SERVER,
                Purpose::Mail,
                "f1:smtpPassword",
                "p\u{e4}ss \"word\""
            )
            .unwrap()
        );
    }

    /// Written by the release before this module existed, with test values.
    #[test]
    fn values_of_earlier_releases_still_open() {
        const OLD: &str = "upgrade-test-secret-01";
        let bytes = |hex: &str| -> Vec<u8> {
            (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect()
        };
        let ai = crate::ai::crypto::aad("01MAF6X33CSQH6ZJJ2JZJPAACG", "openai").unwrap();
        for (purpose, context, nonce, sealed, plain) in [
            (
                Purpose::Ai,
                ai.as_slice(),
                "b87496ee85db477e416942a1",
                "cb0b9718d2df7464b38afc4308ca73f0107c3d00e514df753f2338204c3961ac98e3d5a77d2b4f410988bf8ee8bbcc87",
                "sk-upgrade-test-0123456789abcdef",
            ),
            (
                Purpose::Deploy,
                b"webhook",
                "f96a24d696d53a7b6fe848ab",
                "e851a53873f8ab635f673d9464dd41784ee3fe5a9681aba2c39cb5960ae063bae0ac14be",
                "deploy-upgrade-token",
            ),
            (
                Purpose::Webhook,
                b"01MAF6X7NDRRD69P2BXATY3WQM",
                "362a3cae78cb36271b2cc55a",
                "d7fd91d7430e925ff447bfcb36cf2c5769955bf8054d4a0beaa9314124e8ecc4ed996f725207056215080ca252b17915",
                "whsec_upgrade_test_secret_123456",
            ),
        ] {
            let opened = open_parts(OLD, purpose, context, &bytes(nonce), &bytes(sealed));
            assert_eq!(opened.unwrap().as_slice(), plain.as_bytes(), "{purpose:?}");
        }
    }

    #[test]
    fn a_key_is_generated_once_and_only_its_owner_can_read_it() {
        let config = temp_config("new");
        config.ensure_data_dirs().unwrap();
        let first = load(&config).unwrap();
        let again = load(&config).unwrap();
        let key = first.current.expose().unwrap().to_owned();
        assert_eq!(key.len(), 64);
        assert_eq!(again.current.expose(), Some(key.as_str()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file = config.data_dir.join(KEY_FILE);
            assert_eq!(mode(&file), 0o600);
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
            load(&config).unwrap();
            assert_eq!(mode(&file), 0o600);
        }
        std::fs::remove_dir_all(&config.data_dir).unwrap();
    }

    #[test]
    fn a_damaged_key_file_stops_the_start_instead_of_being_replaced() {
        let config = temp_config("bad");
        config.ensure_data_dirs().unwrap();
        let file = config.data_dir.join(KEY_FILE);
        std::fs::write(&file, "oops\n").unwrap();
        assert!(load(&config).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "oops\n");
        std::fs::remove_dir_all(&config.data_dir).unwrap();
    }

    #[test]
    fn the_environment_secret_wins_and_the_generated_key_stays_readable() {
        let mut config = temp_config("env");
        config.ensure_data_dirs().unwrap();
        let generated = load(&config).unwrap().current;
        config.secret = Some(Secret::new(SERVER));
        let keys = load(&config).unwrap();
        assert_eq!(keys.current.expose(), Some(SERVER));
        assert_eq!(keys.previous.unwrap().expose(), generated.expose());
        std::fs::remove_dir_all(&config.data_dir).unwrap();
    }

    #[tokio::test]
    async fn migration_reseals_every_table_and_counts_what_it_cannot_open() {
        let pool = crate::http::test_pool().await;
        let hook = crate::webhooks::crypto::seal(OTHER, "w1", "whsec-abcdefgh-1234").unwrap();
        let lost = crate::webhooks::crypto::seal("forgotten-secret-1", "w2", "whsec-abcdefgh-1234")
            .unwrap();
        for (id, sealed) in [("w1", &hook), ("w2", &lost)] {
            sqlx::query(
                "INSERT INTO webhooks (id, url, events, nonce, ciphertext, enabled, created_at, updated_at)
                 VALUES (?, 'https://example.com', '[\"page.published\"]', ?, ?, 1, 0, 0)",
            )
            .bind(id)
            .bind(sealed.nonce.to_vec())
            .bind(sealed.ciphertext.clone())
            .execute(&pool)
            .await
            .unwrap();
        }
        let deploy = crate::deploy::crypto::seal(OTHER, "netlify", "token-value").unwrap();
        sqlx::query(
            "INSERT INTO deploy_targets (kind, config, nonce, ciphertext, auto_deploy, updated_at)
             VALUES ('netlify', '{}', ?, ?, 0, 0)",
        )
        .bind(deploy.nonce.to_vec())
        .bind(deploy.ciphertext.clone())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES ('u', 'u', 'owner', 0)")
            .execute(&pool)
            .await
            .unwrap();
        let ai = crate::ai::crypto::seal(OTHER, "u", "openai", "sk-test-value").unwrap();
        sqlx::query(
            "INSERT INTO ai_credentials
             (user_id, provider, model, nonce, ciphertext, hint, created_at, updated_at)
             VALUES ('u', 'openai', 'm', ?, ?, 'alue', 0, 0)",
        )
        .bind(ai.nonce.to_vec())
        .bind(ai.ciphertext.clone())
        .execute(&pool)
        .await
        .unwrap();

        let whose = crate::ai::team::WHOSE;
        let team = crate::ai::crypto::seal(OTHER, whose, "openai", "sk-team-value").unwrap();
        sqlx::query(
            "INSERT INTO ai_team (provider, model, nonce, ciphertext, hint, each_month, all_month,
                 updated_at) VALUES ('openai', 'm', ?, ?, 'alue', 1, 1, 0)",
        )
        .bind(team.nonce.to_vec())
        .bind(team.ciphertext.clone())
        .execute(&pool)
        .await
        .unwrap();

        let (nonce, app) =
            seal_parts(OTHER, Purpose::TwoFactor, b"u", b"JBSWY3DPEHPK3PXP").unwrap();
        gesso_db::two_factor::begin(&pool, gesso_db::sessions::Asked::Here, "u", &nonce, &app, 0)
            .await
            .unwrap();

        // Each of these with the context that its own module uses.
        let parts = |purpose, context: &str| {
            seal_parts(OTHER, purpose, context.as_bytes(), b"kept-value").unwrap()
        };
        let rows = [
            (
                "INSERT INTO sso (id, label, issuer, client_id, nonce, ciphertext, metadata,
                     checked_at, rules, updated_at)
                 VALUES ('main', 'l', 'https://id.example.com', 'c', ?, ?, '{}', 0, '{}', 0)",
                parts(Purpose::Sso, "main"),
            ),
            (
                "INSERT INTO installations (id, name, url, nonce, ciphertext, created_at)
                 VALUES ('i1', 'n', 'https://cms.example.com', ?, ?, 0)",
                parts(Purpose::Sites, "i1"),
            ),
            (
                "INSERT INTO installation_key (id, public, nonce, ciphertext)
                 VALUES ('main', 'p', ?, ?)",
                parts(Purpose::Sites, "main"),
            ),
        ];
        for (sql, (nonce, sealed)) in rows {
            sqlx::query(sql)
                .bind(nonce.to_vec())
                .bind(sealed)
                .execute(&pool)
                .await
                .unwrap();
        }
        sqlx::query("INSERT INTO sites (id, domain, name, created_at) VALUES ('s', 's', 's', 0)")
            .execute(&pool)
            .await
            .unwrap();
        for (sql, context) in [
            (
                "INSERT INTO brand_offices (site_id, brand_id, name, public_key, sealed_key)
                 VALUES ('s', 'b', 'n', 'p', ?)",
                "b",
            ),
            (
                "INSERT INTO brand_homes (site_id, brand_id, name, location_id, address, public_key,
                     sealed_token, joined_at)
                 VALUES ('s', 'b', 'n', 'l', 'https://head.example.com', 'p', ?, 0)",
                "s",
            ),
        ] {
            sqlx::query(sql)
                .bind(seal(OTHER, Purpose::Brand, context, "kept-value").unwrap())
                .execute(&pool)
                .await
                .unwrap();
        }

        migrate(&pool, &keyring(SERVER, Some(OTHER))).await.unwrap();

        for (table, purpose, context) in [
            ("sso", Purpose::Sso, "main"),
            ("installations", Purpose::Sites, "i1"),
            ("installation_key", Purpose::Sites, "main"),
        ] {
            let sql = format!("SELECT nonce, ciphertext FROM {table}");
            let (nonce, sealed): (Vec<u8>, Vec<u8>) = sqlx::query_as(sqlx::AssertSqlSafe(sql))
                .fetch_one(&pool)
                .await
                .unwrap();
            let opened = open_parts(SERVER, purpose, context.as_bytes(), &nonce, &sealed);
            assert_eq!(opened.unwrap().as_slice(), b"kept-value", "{table}");
        }
        for (sql, context) in [
            ("SELECT sealed_key FROM brand_offices", "b"),
            ("SELECT sealed_token FROM brand_homes", "s"),
        ] {
            let sealed: String = sqlx::query_scalar(sql).fetch_one(&pool).await.unwrap();
            let opened = open(SERVER, Purpose::Brand, context, &sealed);
            assert_eq!(opened.unwrap(), "kept-value", "{sql}");
        }

        let app = gesso_db::two_factor::get(&pool, "u")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            open_parts(
                SERVER,
                Purpose::TwoFactor,
                b"u",
                &app.nonce,
                &app.ciphertext
            )
            .unwrap()
            .as_slice(),
            b"JBSWY3DPEHPK3PXP"
        );
        let (nonce, sealed): (Vec<u8>, Vec<u8>) =
            sqlx::query_as("SELECT nonce, ciphertext FROM webhooks WHERE id = 'w1'")
                .fetch_one(&pool)
                .await
                .unwrap();
        let blob = crate::webhooks::crypto::Sealed::from_stored(&nonce, sealed).unwrap();
        assert_eq!(
            crate::webhooks::crypto::open(SERVER, "w1", &blob).unwrap(),
            "whsec-abcdefgh-1234"
        );
        let (nonce, sealed): (Vec<u8>, Vec<u8>) =
            sqlx::query_as("SELECT nonce, ciphertext FROM deploy_targets")
                .fetch_one(&pool)
                .await
                .unwrap();
        let blob = crate::deploy::crypto::Sealed::from_stored(&nonce, sealed).unwrap();
        assert_eq!(
            crate::deploy::crypto::open(SERVER, "netlify", &blob).unwrap(),
            "token-value"
        );
        let (nonce, sealed): (Vec<u8>, Vec<u8>) =
            sqlx::query_as("SELECT nonce, ciphertext FROM ai_credentials")
                .fetch_one(&pool)
                .await
                .unwrap();
        let aad = crate::ai::crypto::aad("u", "openai").unwrap();
        assert!(open_parts(SERVER, Purpose::Ai, &aad, &nonce, &sealed).is_ok());
        let (nonce, sealed): (Vec<u8>, Vec<u8>) =
            sqlx::query_as("SELECT nonce, ciphertext FROM ai_team")
                .fetch_one(&pool)
                .await
                .unwrap();
        let aad = crate::ai::crypto::aad(whose, "openai").unwrap();
        assert!(open_parts(SERVER, Purpose::Ai, &aad, &nonce, &sealed).is_ok());
        let kept: Vec<u8> = sqlx::query_scalar("SELECT ciphertext FROM webhooks WHERE id = 'w2'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(
            kept, lost.ciphertext,
            "a value that cannot be opened is kept"
        );
    }

    /// A database file as an older version left it: secrets in plain text, and
    /// more copies of them in parts of the file that are no longer used.
    #[tokio::test]
    async fn no_plain_copy_stays_in_the_file_after_the_upgrade() {
        const PLAIN: &str = "OLDplainPASSWORDxyz";
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("gesso.db");
        let url = format!("sqlite://{}", file.display());
        let pool = gesso_db::connect(&url).await.unwrap();
        let hook = crate::webhooks::crypto::seal(SERVER, "w", "whsec-abcdefgh-1234").unwrap();
        for query in [
            "INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', '', 0)",
            "INSERT INTO forms (id, site_id, title, fields, settings, created_at)
             VALUES ('f', 's', 'T', '[]', '{}', 0)",
        ] {
            sqlx::query(query).execute(&pool).await.unwrap();
        }
        sqlx::query(
            "INSERT INTO webhooks (id, url, events, nonce, ciphertext, enabled, created_at, updated_at)
             VALUES ('w', 'https://hooks.example.com/' || ?, '[\"page.published\"]', ?, ?, 1, 0, 0)",
        )
        .bind(PLAIN)
        .bind(hook.nonce.to_vec())
        .bind(hook.ciphertext.clone())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO deploy_targets (kind, config, auto_deploy, updated_at)
             VALUES ('webhook', json_object('url', 'https://build.example.com/' || ?), 0, 0)",
        )
        .bind(PLAIN)
        .execute(&pool)
        .await
        .unwrap();
        for grown in [0, 300, 3000, 50, 6000, 10] {
            let settings = serde_json::json!({
                "smtpPassword": PLAIN,
                "notifyEmail": format!("a@example.com{}", "x".repeat(grown)),
            });
            sqlx::query("UPDATE forms SET settings = ?")
                .bind(settings.to_string())
                .execute(&pool)
                .await
                .unwrap();
        }
        let copies = || {
            std::fs::read_dir(dir.path())
                .unwrap()
                .map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
                .map(|bytes| {
                    let found = bytes
                        .windows(PLAIN.len())
                        .filter(|w| *w == PLAIN.as_bytes());
                    found.count()
                })
                .sum::<usize>()
        };
        assert!(copies() > 3);

        migrate(&pool, &keyring(SERVER, None)).await.unwrap();
        assert_eq!(copies(), 0);
        assert_eq!(gesso_db::meta::get(&pool, REWRITE).await.unwrap(), None);
        let (shown, address): (String, String) =
            sqlx::query_as("SELECT url, address FROM webhooks")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(shown, "https://hooks.example.com/\u{2026}Dxyz");
        let opened = crate::webhooks::address::open(SERVER, Purpose::Webhook, "w", &address);
        assert!(opened.unwrap().ends_with(PLAIN));
        let config: String = sqlx::query_scalar("SELECT config FROM deploy_targets")
            .fetch_one(&pool)
            .await
            .unwrap();

        // Later starts change nothing, and a new key reseals the addresses.
        migrate(&pool, &keyring(SERVER, None)).await.unwrap();
        let same: String = sqlx::query_scalar("SELECT config FROM deploy_targets")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(same, config);
        migrate(&pool, &keyring(OTHER, Some(SERVER))).await.unwrap();
        let (kept, address): (String, String) = sqlx::query_as("SELECT url, address FROM webhooks")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(kept, shown);
        let opened = crate::webhooks::address::open(OTHER, Purpose::Webhook, "w", &address);
        assert!(opened.unwrap().ends_with(PLAIN));
        pool.close().await;
    }

    #[tokio::test]
    async fn an_unfinished_rewrite_is_done_on_the_next_start() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("gesso.db").display());
        let pool = gesso_db::connect(&url).await.unwrap();
        gesso_db::meta::set(&pool, REWRITE, Some("1"))
            .await
            .unwrap();
        // Someone else reads the file, so the old pages cannot be dropped yet.
        let mut reader = pool.begin().await.unwrap();
        let _: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM meta")
            .fetch_one(&mut *reader)
            .await
            .unwrap();
        migrate(&pool, &keyring(SERVER, None)).await.unwrap();
        assert!(gesso_db::meta::get(&pool, REWRITE).await.unwrap().is_some());
        reader.rollback().await.unwrap();
        migrate(&pool, &keyring(SERVER, None)).await.unwrap();
        assert!(gesso_db::meta::get(&pool, REWRITE).await.unwrap().is_none());
        pool.close().await;
    }
}
