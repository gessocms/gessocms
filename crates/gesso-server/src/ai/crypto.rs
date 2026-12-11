//! Authenticated encryption for stored AI API keys.
//!
//! ChaCha20-Poly1305 with a fresh 12-byte nonce. The key is HKDF-SHA256 of
//! `GESSO_SECRET` (salt `gesso-ai-v1`, info `api-key`). Ciphertext is bound to
//! the provider name as additional data, so a blob cannot be retargeted.
//!
//! Plaintext keys are never logged, returned, or put in `Debug`.

use sha2::{Digest, Sha256};
use zeroize::Zeroize;

const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;

/// Minimum accepted API key. Short enough to reject blanks, long enough that
/// the hint (last four characters) is not the whole secret.
pub const MIN_KEY_LEN: usize = 8;
pub const MAX_KEY_LEN: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CryptoError;

impl std::fmt::Display for CryptoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("encryption failed")
    }
}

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
    if secret.len() < 16 || user_id.is_empty() || !key_ok(plaintext) || provider.is_empty() {
        return Err(CryptoError);
    }
    let mut key = derive_key(secret);
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|_| CryptoError)?;
    let associated = aad(user_id, provider)?;
    let ciphertext = aead(&key, &nonce, &associated, plaintext.as_bytes(), true)?;
    key.zeroize();
    Ok(Sealed { nonce, ciphertext })
}

pub fn open(
    secret: &str,
    user_id: &str,
    provider: &str,
    sealed: &Sealed,
) -> Result<String, CryptoError> {
    if secret.len() < 16 || user_id.is_empty() || provider.is_empty() {
        return Err(CryptoError);
    }
    let mut key = derive_key(secret);
    let associated = aad(user_id, provider)?;
    let plain = aead(&key, &sealed.nonce, &associated, &sealed.ciphertext, false)?;
    key.zeroize();
    let text = String::from_utf8(plain).map_err(|_| CryptoError)?;
    if !key_ok(&text) {
        return Err(CryptoError);
    }
    Ok(text)
}

/// Length-prefixed user id and provider, so a copied row cannot be opened
/// for a different user and the two fields cannot be swapped by concatenation.
fn aad(user_id: &str, provider: &str) -> Result<Vec<u8>, CryptoError> {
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

fn aead(
    key: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    input: &[u8],
    encrypt: bool,
) -> Result<Vec<u8>, CryptoError> {
    use chacha20poly1305::aead::{Aead, KeyInit, Payload};
    use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};

    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    let nonce = Nonce::from_slice(nonce);
    let payload = Payload { msg: input, aad };
    if encrypt {
        cipher.encrypt(nonce, payload).map_err(|_| CryptoError)
    } else {
        cipher.decrypt(nonce, payload).map_err(|_| CryptoError)
    }
}

/// HKDF-SHA256 (RFC 5869) with a fixed salt and info string. One block of output.
fn derive_key(secret: &str) -> [u8; KEY_LEN] {
    let mut prk = hmac_sha256(b"gesso-ai-v1", secret.as_bytes());
    let mut info = b"api-key".to_vec();
    info.push(1);
    let okm = hmac_sha256(&prk, &info);
    prk.zeroize();
    info.zeroize();
    okm
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut k = [0u8; BLOCK];
    if key.len() > BLOCK {
        let hashed = Sha256::digest(key);
        k[..32].copy_from_slice(&hashed);
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] ^= k[i];
        opad[i] ^= k[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner = inner.finalize();
    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner);
    let out: [u8; 32] = outer.finalize().into();
    k.zeroize();
    ipad.zeroize();
    opad.zeroize();
    out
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

    #[test]
    fn same_secret_derives_the_same_key() {
        assert_eq!(derive_key(SECRET), derive_key(SECRET));
        assert_ne!(derive_key(SECRET), derive_key("other-secret-value"));
    }
}
