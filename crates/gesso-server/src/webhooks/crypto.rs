//! AEAD for webhook signing secrets and HMAC-SHA256 of delivery bodies.
//!
//! ChaCha20-Poly1305, HKDF-SHA256 of `GESSO_SECRET` (salt `gesso-webhook-v1`,
//! info `secret`). Ciphertext is bound to the webhook id so a blob cannot be
//! copied onto another row.

use sha2::{Digest, Sha256};
use zeroize::Zeroize;

const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;
pub const MIN_SECRET_LEN: usize = 16;
pub const MAX_SECRET_LEN: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CryptoError;

impl std::fmt::Display for CryptoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("encryption failed")
    }
}

pub struct Sealed {
    pub nonce: [u8; NONCE_LEN],
    pub ciphertext: Vec<u8>,
}

impl Sealed {
    /// Rebuild a sealed blob from the nonce and ciphertext stored in the database.
    pub fn from_stored(nonce: &[u8], ciphertext: Vec<u8>) -> Result<Self, CryptoError> {
        Ok(Self {
            nonce: nonce.try_into().map_err(|_| CryptoError)?,
            ciphertext,
        })
    }
}

impl Drop for Sealed {
    fn drop(&mut self) {
        self.nonce.zeroize();
        self.ciphertext.zeroize();
    }
}

pub fn secret_ok(secret: &str) -> bool {
    let b = secret.as_bytes();
    (MIN_SECRET_LEN..=MAX_SECRET_LEN).contains(&b.len())
        && b.iter()
            .all(|c| c.is_ascii_graphic() && *c != b'"' && *c != b'\\')
}

pub fn generate() -> Result<String, CryptoError> {
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).map_err(|_| CryptoError)?;
    Ok(hex(&raw))
}

pub fn seal(server_secret: &str, webhook_id: &str, plaintext: &str) -> Result<Sealed, CryptoError> {
    if server_secret.len() < 16 || webhook_id.is_empty() || !secret_ok(plaintext) {
        return Err(CryptoError);
    }
    let mut key = derive_key(server_secret);
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|_| CryptoError)?;
    let associated = webhook_id.as_bytes();
    let ciphertext = aead(&key, &nonce, associated, plaintext.as_bytes(), true)?;
    key.zeroize();
    Ok(Sealed { nonce, ciphertext })
}

pub fn open(server_secret: &str, webhook_id: &str, sealed: &Sealed) -> Result<String, CryptoError> {
    if server_secret.len() < 16 || webhook_id.is_empty() {
        return Err(CryptoError);
    }
    let mut key = derive_key(server_secret);
    let plain = aead(
        &key,
        &sealed.nonce,
        webhook_id.as_bytes(),
        &sealed.ciphertext,
        false,
    )?;
    key.zeroize();
    let text = String::from_utf8(plain).map_err(|_| CryptoError)?;
    if !secret_ok(&text) {
        return Err(CryptoError);
    }
    Ok(text)
}

/// HMAC-SHA256 of `body` using the webhook secret. Hex-encoded.
pub fn sign(secret: &str, body: &[u8]) -> String {
    hex(&hmac_sha256(secret.as_bytes(), body))
}

pub fn signature_header(secret: &str, body: &[u8]) -> String {
    format!("sha256={}", sign(secret, body))
}

fn aead(
    key: &[u8; KEY_LEN],
    nonce: &[u8; NONCE_LEN],
    aad: &[u8],
    input: &[u8],
    encrypt: bool,
) -> Result<Vec<u8>, CryptoError> {
    use chacha20poly1305::aead::{Aead, KeyInit, Payload};
    use chacha20poly1305::ChaCha20Poly1305;

    let cipher = ChaCha20Poly1305::new(&(*key).into());
    let nonce = &(*nonce).into();
    let payload = Payload { msg: input, aad };
    if encrypt {
        cipher.encrypt(nonce, payload).map_err(|_| CryptoError)
    } else {
        cipher.decrypt(nonce, payload).map_err(|_| CryptoError)
    }
}

fn derive_key(secret: &str) -> [u8; KEY_LEN] {
    let mut prk = hmac_sha256(b"gesso-webhook-v1", secret.as_bytes());
    let mut info = b"secret".to_vec();
    info.push(1);
    let okm = hmac_sha256(&prk, &info);
    prk.zeroize();
    info.zeroize();
    okm
}

pub(crate) fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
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

pub(crate) fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0xf) as usize] as char);
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc4231_case_1() {
        let mac = hmac_sha256(&[0x0b; 20], b"Hi There");
        assert_eq!(
            hex(&mac),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
    }

    #[test]
    fn round_trip_secret() {
        let sealed = seal("test-secret-value", "hook-1", "webhook-secret-xx").unwrap();
        assert_eq!(
            open("test-secret-value", "hook-1", &sealed).unwrap(),
            "webhook-secret-xx"
        );
        assert!(open("test-secret-value", "hook-2", &sealed).is_err());
    }

    #[test]
    fn stored_nonce_must_be_twelve_bytes() {
        let sealed = seal("test-secret-value", "hook-1", "webhook-secret-xx").unwrap();
        let restored = Sealed::from_stored(&sealed.nonce, sealed.ciphertext.clone()).unwrap();
        assert_eq!(
            open("test-secret-value", "hook-1", &restored).unwrap(),
            "webhook-secret-xx"
        );
        assert!(Sealed::from_stored(&sealed.nonce[..11], sealed.ciphertext.clone()).is_err());
    }
}
