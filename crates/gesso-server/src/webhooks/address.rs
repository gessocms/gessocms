//! Addresses of receivers. Build and chat hooks are secret only through their
//! address, so it is stored encrypted, and shown without the part that counts.

use crate::secretbox::{self, CryptoError, Keyring, Purpose, Tally};
use sqlx::SqliteConnection;
use url::{Position, Url};

/// A stored address: what may be shown, and the whole of it encrypted.
pub struct Address {
    pub shown: String,
    pub sealed: String,
}

impl Address {
    pub fn seal(server: &str, purpose: Purpose, id: &str, url: &Url) -> Result<Self, CryptoError> {
        Ok(Self {
            shown: shown(url),
            sealed: secretbox::seal(server, purpose, &context(id), url.as_str())?,
        })
    }
}

pub fn open(server: &str, purpose: Purpose, id: &str, sealed: &str) -> Result<String, CryptoError> {
    secretbox::open(server, purpose, &context(id), sealed)
}

/// A shown address with some of it edited: its missing part cannot be guessed.
pub fn is_shortened(raw: &str) -> bool {
    raw.contains('\u{2026}')
}

fn context(id: &str) -> String {
    format!("{id}:url")
}

/// The host, and the end of a path that is long enough to stay a secret.
fn shown(url: &Url) -> String {
    let origin = url.origin().ascii_serialization();
    let rest = &url[Position::BeforePath..];
    if rest.len() <= 1 {
        return origin;
    }
    let tail = rest
        .get(rest.len().saturating_sub(4)..)
        .filter(|tail| rest.len() >= 16 && tail.bytes().all(|b| b.is_ascii_alphanumeric()))
        .unwrap_or_default();
    format!("{origin}/\u{2026}{tail}")
}

/// Encrypt addresses an older version stored as plain text, and reseal the
/// others when the key changed.
pub(crate) async fn migrate(
    conn: &mut SqliteConnection,
    keys: &Keyring,
    tally: &mut Tally,
) -> Result<(), gesso_db::DbError> {
    let rows: Vec<(String, String, Option<String>)> =
        sqlx::query_as("SELECT id, url, address FROM webhooks")
            .fetch_all(&mut *conn)
            .await?;
    for (id, url, address) in rows {
        if let Some((shown, sealed)) = refresh(keys, Purpose::Webhook, &id, url, address, tally) {
            sqlx::query("UPDATE webhooks SET url = ?, address = ? WHERE id = ?")
                .bind(shown)
                .bind(sealed)
                .bind(id)
                .execute(&mut *conn)
                .await?;
        }
    }
    let config: Option<String> =
        sqlx::query_scalar("SELECT config FROM deploy_targets WHERE kind = 'webhook'")
            .fetch_optional(&mut *conn)
            .await?;
    let Some(mut config) = config
        .as_deref()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok())
    else {
        return Ok(());
    };
    let field = |name: &str| config.get(name)?.as_str().map(str::to_owned);
    let Some(url) = field("url") else {
        return Ok(());
    };
    let address = field("address");
    if let Some((shown, sealed)) = refresh(keys, Purpose::Deploy, "webhook", url, address, tally) {
        config["url"] = shown.into();
        config["address"] = sealed.into();
        sqlx::query("UPDATE deploy_targets SET config = ? WHERE kind = 'webhook'")
            .bind(config.to_string())
            .execute(conn)
            .await?;
    }
    Ok(())
}

/// New values for both columns, or `None` when nothing has to change.
fn refresh(
    keys: &Keyring,
    purpose: Purpose,
    id: &str,
    url: String,
    address: Option<String>,
    tally: &mut Tally,
) -> Option<(String, String)> {
    let stored = address.as_deref().unwrap_or(&url);
    let sealed = keys.refresh(purpose, &context(id), stored, tally)?;
    let shown = match &address {
        Some(_) => url,
        None => Url::parse(&url).map_or_else(|_| "\u{2026}".into(), |url| shown(&url)),
    };
    Some((shown, sealed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shown_address_names_the_host_and_keeps_the_secret() {
        for (url, wanted) in [
            (
                "https://hooks.example.com/services/T0/B0/aVeryLongToken9x7K",
                "https://hooks.example.com/\u{2026}9x7K",
            ),
            (
                "https://build.example.com/hook?key=0123456789abcdef",
                "https://build.example.com/\u{2026}cdef",
            ),
            (
                "https://a.test:8443/deploy/",
                "https://a.test:8443/\u{2026}",
            ),
            (
                "https://a.test/deploys/12345/start-",
                "https://a.test/\u{2026}",
            ),
            ("https://a.test/", "https://a.test"),
            ("https://a.test", "https://a.test"),
            ("https://a.test/?k=1", "https://a.test/\u{2026}"),
        ] {
            assert_eq!(shown(&Url::parse(url).unwrap()), wanted);
        }
    }
}
