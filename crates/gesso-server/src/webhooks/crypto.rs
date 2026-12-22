//! Webhook signing secrets: format rules, sealing for storage, and the
//! signature of a delivery. Encryption lives in [`crate::secretbox`]; a sealed
//! secret is bound to its webhook id, so it cannot be copied onto another row.

pub(crate) use crate::secretbox::hmac_sha256;
pub use crate::secretbox::CryptoError;
use crate::secretbox::{open_parts, seal_parts, Purpose, NONCE_LEN};
use zeroize::Zeroize;

pub const MIN_SECRET_LEN: usize = 16;
pub const MAX_SECRET_LEN: usize = 256;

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
    if !secret_ok(plaintext) {
        return Err(CryptoError);
    }
    let (nonce, ciphertext) = seal_parts(
        server_secret,
        Purpose::Webhook,
        webhook_id.as_bytes(),
        plaintext.as_bytes(),
    )?;
    Ok(Sealed { nonce, ciphertext })
}

pub fn open(server_secret: &str, webhook_id: &str, sealed: &Sealed) -> Result<String, CryptoError> {
    let plain = open_parts(
        server_secret,
        Purpose::Webhook,
        webhook_id.as_bytes(),
        &sealed.nonce,
        &sealed.ciphertext,
    )?;
    let text = String::from_utf8(plain.to_vec()).map_err(|_| CryptoError)?;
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

/// `t=<unix seconds>,v1=<hex>`, where the HMAC is over `<unix seconds>.<body>`.
pub fn timestamped_signature(secret: &str, now: i64, body: &[u8]) -> String {
    let mut signed = format!("{now}.").into_bytes();
    signed.extend_from_slice(body);
    format!("t={now},v1={}", sign(secret, &signed))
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
    fn the_timestamp_is_part_of_the_signature() {
        let signed = timestamped_signature("whsec", 1_700_000_000, b"{}");
        let mac = sign("whsec", b"1700000000.{}");
        assert_eq!(signed, format!("t=1700000000,v1={mac}"));
        assert_ne!(signed, timestamped_signature("whsec", 1_700_000_001, b"{}"));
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
