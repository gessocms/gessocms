//! Secrets kept in the database: mail passwords, Turnstile keys and webhook
//! signing secrets, plus the server key that encrypts them.
//!
//! The server key is `GESSO_SECRET`, or a random one generated into
//! `{data_dir}/secret.key` on first start. Each purpose derives its own key
//! from it with HKDF-SHA256 and seals with ChaCha20-Poly1305. A sealed value is
//! bound to the row and field it belongs to, so it cannot be moved to another.

use crate::config::{Config, Secret};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use sha2::{Digest, Sha256};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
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
}

impl Purpose {
    fn labels(self) -> (&'static [u8], &'static [u8]) {
        match self {
            Purpose::Webhook => (b"gesso-webhook-v1", b"secret"),
            Purpose::Mail => (b"gesso-mail-v1", b"secret"),
            Purpose::Ai => (b"gesso-ai-v1", b"api-key"),
            Purpose::Deploy => (b"gesso-deploy-v1", b"secret"),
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

fn read_key(path: &Path) -> std::io::Result<Secret> {
    let mut text = Zeroizing::new(String::new());
    std::fs::File::open(path)?.read_to_string(&mut text)?;
    restrict(path)?;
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

fn create_key(path: &Path) -> std::io::Result<Secret> {
    let mut raw = Zeroizing::new([0u8; 32]);
    getrandom::fill(raw.as_mut_slice())
        .map_err(|_| std::io::Error::other("no entropy for the encryption key"))?;
    let text = Zeroizing::new(raw.iter().map(|b| format!("{b:02x}")).collect::<String>());
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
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

/// Owner-only access for a file that holds or protects private data.
pub fn restrict(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path)?.permissions().mode();
        if mode & 0o077 != 0 {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
    }
    let _ = path;
    Ok(())
}

/// Create the database file with owner-only access before SQLite does, and
/// tighten one that an older version left readable. SQLite gives the `-wal` and
/// `-shm` files the mode of the database.
pub fn protect_database(file: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(file)?;
        for suffix in ["", "-wal", "-shm"] {
            let mut path = file.as_os_str().to_owned();
            path.push(suffix);
            match restrict(&PathBuf::from(path)) {
                Err(err) if err.kind() == ErrorKind::NotFound => {}
                other => other?,
            }
        }
    }
    let _ = file;
    Ok(())
}

/// Seal values an older version stored as plain text, and reseal values that
/// still use the generated key after `GESSO_SECRET` was set. Runs on every start
/// and changes nothing once done.
pub async fn migrate(pool: &sqlx::SqlitePool, keys: &Keyring) -> Result<(), gesso_db::DbError> {
    let mut tx = gesso_db::begin_immediate(pool).await?;
    // Overwrite the old text in the file instead of only unlinking it.
    sqlx::query("PRAGMA secure_delete = ON")
        .execute(&mut *tx)
        .await?;
    let mut tally = Tally::default();
    crate::forms::migrate_secrets(&mut tx, keys, &mut tally).await?;
    for (table, id, purpose) in [
        ("webhooks", "id", Purpose::Webhook),
        ("deploy_targets", "kind", Purpose::Deploy),
    ] {
        reseal_table(&mut tx, keys, table, id, purpose, &mut tally).await?;
    }
    reseal_ai(&mut tx, keys, &mut tally).await?;
    tx.commit().await?;
    if tally.changed > 0 {
        // The write-ahead log may still hold pages with the old values.
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(pool)
            .await?;
        tracing::info!(count = tally.changed, "encrypted saved secrets");
    }
    if tally.lost > 0 {
        tracing::error!(
            count = tally.lost,
            "some saved secrets cannot be opened with the current key. Start with the previous \
             GESSO_SECRET or restore {KEY_FILE}, or enter those passwords and API keys again"
        );
    }
    Ok(())
}

/// What [`migrate`] did, for the log.
#[derive(Default)]
pub struct Tally {
    pub changed: usize,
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

async fn reseal_ai(
    conn: &mut sqlx::SqliteConnection,
    keys: &Keyring,
    tally: &mut Tally,
) -> Result<(), gesso_db::DbError> {
    let rows: Vec<(String, String, Vec<u8>, Vec<u8>)> = sqlx::query_as(
        "SELECT user_id, provider, nonce, ciphertext FROM ai_credentials
         WHERE nonce IS NOT NULL AND ciphertext IS NOT NULL",
    )
    .fetch_all(&mut *conn)
    .await?;
    for (user, provider, nonce, sealed) in rows {
        let Ok(context) = crate::ai::crypto::aad(&user, &provider) else {
            continue;
        };
        let fresh = keys.refresh_parts(Purpose::Ai, &context, &nonce, &sealed, tally);
        if let Some((nonce, sealed)) = fresh {
            sqlx::query("UPDATE ai_credentials SET nonce = ?, ciphertext = ? WHERE user_id = ?")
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

    #[test]
    fn values_sealed_by_the_ai_and_deploy_modules_use_the_same_format() {
        let ai = crate::ai::crypto::seal(SERVER, "user", "openai", "sk-test-value").unwrap();
        let aad = crate::ai::crypto::aad("user", "openai").unwrap();
        assert_eq!(
            open_parts(SERVER, Purpose::Ai, &aad, &ai.nonce, &ai.ciphertext)
                .unwrap()
                .as_slice(),
            b"sk-test-value"
        );
        let deploy = crate::deploy::crypto::seal(SERVER, "netlify", "token-value").unwrap();
        assert_eq!(
            open_parts(
                SERVER,
                Purpose::Deploy,
                b"netlify",
                &deploy.nonce,
                &deploy.ciphertext
            )
            .unwrap()
            .as_slice(),
            b"token-value"
        );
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

        migrate(&pool, &keyring(SERVER, Some(OTHER))).await.unwrap();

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
        let kept: Vec<u8> = sqlx::query_scalar("SELECT ciphertext FROM webhooks WHERE id = 'w2'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(
            kept, lost.ciphertext,
            "a value that cannot be opened is kept"
        );
    }
}
