//! AEAD for deploy adapter secrets. Same construction as stored AI keys:
//! ChaCha20-Poly1305, HKDF-SHA256 of `GESSO_SECRET` (salt `gesso-deploy-v1`).
//! Ciphertext is bound to the adapter kind so a blob cannot be retargeted.

use std::fmt;
use zeroize::Zeroize;

const NONCE_LEN: usize = 12;
const KEY_LEN: usize = 32;
const MIN: usize = 8;
const MAX: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CryptoError;

impl fmt::Display for CryptoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("encryption failed")
    }
}

pub struct Sealed {
    pub nonce: [u8; NONCE_LEN],
    pub ciphertext: Vec<u8>,
}

impl Sealed {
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

pub fn secret_ok(value: &str) -> bool {
    let b = value.as_bytes();
    (MIN..=MAX).contains(&b.len()) && !b.contains(&0)
}

/// Last four alphanumeric characters, or `****` when the tail is not safe to show.
pub fn hint(value: &str) -> String {
    let tail: String = value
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

pub fn seal(server: &str, kind: &str, plaintext: &str) -> Result<Sealed, CryptoError> {
    if server.len() < 16 || kind.is_empty() || !secret_ok(plaintext) {
        return Err(CryptoError);
    }
    let mut key = derive_key(server);
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::fill(&mut nonce).map_err(|_| CryptoError)?;
    let ciphertext = aead(&key, &nonce, kind.as_bytes(), plaintext.as_bytes(), true)?;
    key.zeroize();
    Ok(Sealed { nonce, ciphertext })
}

pub fn open(server: &str, kind: &str, sealed: &Sealed) -> Result<String, CryptoError> {
    if server.len() < 16 || kind.is_empty() {
        return Err(CryptoError);
    }
    let mut key = derive_key(server);
    let plain = aead(
        &key,
        &sealed.nonce,
        kind.as_bytes(),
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
    let mut prk = hmac(b"gesso-deploy-v1", secret.as_bytes());
    let mut info = b"secret".to_vec();
    info.push(1);
    let okm = hmac(&prk, &info);
    prk.zeroize();
    info.zeroize();
    okm
}

fn hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
    crate::webhooks::crypto::hmac_sha256(key, data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_is_bound_to_kind() {
        let sealed = seal("test-secret-value", "netlify", "nfp_test_token_xx").unwrap();
        assert_eq!(
            open("test-secret-value", "netlify", &sealed).unwrap(),
            "nfp_test_token_xx"
        );
        assert!(open("test-secret-value", "s3", &sealed).is_err());
    }
}
