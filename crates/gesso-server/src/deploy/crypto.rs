//! Deploy adapter secrets: format rules and sealing. Encryption lives in
//! [`crate::secretbox`]; a sealed secret is bound to its adapter kind, so it
//! cannot be retargeted.

pub use crate::secretbox::CryptoError;
use crate::secretbox::{open_parts, seal_parts, Purpose, NONCE_LEN};
use zeroize::Zeroize;

const MIN: usize = 8;
const MAX: usize = 1024;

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
    if !secret_ok(plaintext) {
        return Err(CryptoError);
    }
    let (nonce, ciphertext) = seal_parts(
        server,
        Purpose::Deploy,
        kind.as_bytes(),
        plaintext.as_bytes(),
    )?;
    Ok(Sealed { nonce, ciphertext })
}

pub fn open(server: &str, kind: &str, sealed: &Sealed) -> Result<String, CryptoError> {
    let plain = open_parts(
        server,
        Purpose::Deploy,
        kind.as_bytes(),
        &sealed.nonce,
        &sealed.ciphertext,
    )?;
    let text = String::from_utf8(plain.to_vec()).map_err(|_| CryptoError)?;
    if !secret_ok(&text) {
        return Err(CryptoError);
    }
    Ok(text)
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
