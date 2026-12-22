//! Stored AI API keys: format rules and sealing. Encryption lives in
//! [`crate::secretbox`]; a sealed key is bound to its user and provider, so a
//! copied row cannot be opened for another.
//!
//! Plaintext keys are never logged, returned, or put in `Debug`.

pub use crate::secretbox::CryptoError;
use crate::secretbox::{open_parts, seal_parts, Purpose, NONCE_LEN};
use zeroize::Zeroize;

/// Minimum accepted API key. Short enough to reject blanks, long enough that
/// the hint (last four characters) is not the whole secret.
pub const MIN_KEY_LEN: usize = 8;
pub const MAX_KEY_LEN: usize = 256;

/// Nonce plus ciphertext-and-tag. `Debug` is redacted.
pub struct Sealed {
    pub nonce: [u8; NONCE_LEN],
    pub ciphertext: Vec<u8>,
}

impl std::fmt::Debug for Sealed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sealed([redacted])")
    }
}

impl Drop for Sealed {
    fn drop(&mut self) {
        self.nonce.zeroize();
        self.ciphertext.zeroize();
    }
}

/// `true` when `key` can be stored and placed in an HTTP header.
pub fn key_ok(key: &str) -> bool {
    let b = key.as_bytes();
    (MIN_KEY_LEN..=MAX_KEY_LEN).contains(&b.len())
        && b.iter()
            .all(|c| c.is_ascii_graphic() && *c != b'"' && *c != b'\\')
}

/// Last four alphanumeric characters, or `****` when the tail is not safe to show.
pub fn hint(key: &str) -> String {
    let tail: String = key
        .chars()
        .rev()
        .take(4)
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    if tail.len() == 4 && tail.chars().all(|c| c.is_ascii_alphanumeric()) {
        tail
    } else {
        "****".to_owned()
    }
}

pub fn seal(
    secret: &str,
    user_id: &str,
    provider: &str,
    plaintext: &str,
) -> Result<Sealed, CryptoError> {
    if user_id.is_empty() || provider.is_empty() || !key_ok(plaintext) {
        return Err(CryptoError);
    }
    let context = aad(user_id, provider)?;
    let (nonce, ciphertext) = seal_parts(secret, Purpose::Ai, &context, plaintext.as_bytes())?;
    Ok(Sealed { nonce, ciphertext })
}

pub fn open(
    secret: &str,
    user_id: &str,
    provider: &str,
    sealed: &Sealed,
) -> Result<String, CryptoError> {
    if user_id.is_empty() || provider.is_empty() {
        return Err(CryptoError);
    }
    let context = aad(user_id, provider)?;
    let plain = open_parts(
        secret,
        Purpose::Ai,
        &context,
        &sealed.nonce,
        &sealed.ciphertext,
    )?;
    let text = String::from_utf8(plain.to_vec()).map_err(|_| CryptoError)?;
    if !key_ok(&text) {
        return Err(CryptoError);
    }
    Ok(text)
}

/// Length-prefixed user id and provider, so a copied row cannot be opened
/// for a different user and the two fields cannot be swapped by concatenation.
pub(crate) fn aad(user_id: &str, provider: &str) -> Result<Vec<u8>, CryptoError> {
    let user = user_id.as_bytes();
    let name = provider.as_bytes();
    let user_len = u32::try_from(user.len()).map_err(|_| CryptoError)?;
    let name_len = u32::try_from(name.len()).map_err(|_| CryptoError)?;
    let mut out = Vec::with_capacity(8 + user.len() + name.len());
    out.extend_from_slice(&user_len.to_be_bytes());
    out.extend_from_slice(user);
    out.extend_from_slice(&name_len.to_be_bytes());
    out.extend_from_slice(name);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "test-secret-value";
    const KEY: &str = "gesso-test-key-1234";

    #[test]
    fn round_trip_and_rejects_tampering() {
        let sealed = seal(SECRET, "user-1", "openai", KEY).unwrap();
        assert_eq!(open(SECRET, "user-1", "openai", &sealed).unwrap(), KEY);
        assert!(open("another-secret-value", "user-1", "openai", &sealed).is_err());
        assert!(open(SECRET, "user-1", "anthropic", &sealed).is_err());
        assert!(open(SECRET, "user-2", "openai", &sealed).is_err());

        let mut flipped = Sealed {
            nonce: sealed.nonce,
            ciphertext: sealed.ciphertext.clone(),
        };
        let last = flipped.ciphertext.len() - 1;
        flipped.ciphertext[last] ^= 0x01;
        assert!(open(SECRET, "user-1", "openai", &flipped).is_err());
        let _ = flipped;
    }

    #[test]
    fn debug_and_errors_do_not_contain_the_key() {
        let sealed = seal(SECRET, "user-1", "openai", KEY).unwrap();
        let rendered = format!("{sealed:?} {err}", err = CryptoError);
        assert!(!rendered.contains(KEY));
        assert!(!rendered.contains(SECRET));
        assert!(!rendered.contains("ciphertext"));
        let status = serde_json::json!({
            "configured": true,
            "provider": "openai",
            "hint": hint(KEY),
        });
        let json = status.to_string();
        assert!(!json.contains(KEY));
        assert!(json.contains("1234"));
        assert!(!json.contains("ciphertext"));
        assert!(!json.contains("nonce"));
    }

    #[test]
    fn hint_hides_a_symbolic_tail() {
        assert_eq!(hint("gesso-test-key-1234"), "1234");
        assert_eq!(hint("abcd1234!!!!"), "****");
    }

    #[test]
    fn rejects_short_secret_and_header_breaking_keys() {
        assert!(seal("short", "user-1", "openai", KEY).is_err());
        assert!(!key_ok("short"));
        assert!(!key_ok("has space-in-it"));
        assert!(!key_ok("line\nbreak-key"));
        assert!(!key_ok("quote\"-key-xx"));
        assert!(key_ok(KEY));
    }
}
