//! Time-based one-time codes (RFC 6238) and recovery codes.
//!
//! SHA-1, six digits and 30 seconds, because that is what every
//! authenticator app supports. Pure functions; the clock is an argument.

use super::ct_eq;
use qrcodegen::{QrCode, QrCodeEcc};
use sha1::{Digest, Sha1};

const STEP_MS: i64 = 30_000;
const DIGITS: u32 = 6;
const SECRET_BYTES: usize = 20;
/// Steps before and after the current one that are accepted, for clocks that
/// are a little off.
const DRIFT: i64 = 1;
const BASE32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// A new shared secret in base32, as authenticator apps take it.
pub(super) fn new_secret() -> Result<String, getrandom::Error> {
    let mut raw = [0u8; SECRET_BYTES];
    getrandom::fill(&mut raw)?;
    Ok(base32(&raw))
}

fn base32(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    let (mut buffer, mut bits) = (0u32, 0);
    for byte in bytes {
        buffer = (buffer << 8) | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(BASE32[(buffer >> bits) as usize & 31]));
        }
    }
    if bits > 0 {
        out.push(char::from(BASE32[(buffer << (5 - bits)) as usize & 31]));
    }
    out
}

fn decode_base32(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 5 / 8);
    let (mut buffer, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let value = BASE32.iter().position(|b| *b == c)?;
        buffer = (buffer << 5) | u32::try_from(value).ok()?;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

fn hmac_sha1(key: &[u8], message: &[u8]) -> [u8; 20] {
    let mut block = [0u8; 64];
    if key.len() > block.len() {
        block[..20].copy_from_slice(&Sha1::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let inner = Sha1::new()
        .chain_update(block.map(|b| b ^ 0x36))
        .chain_update(message)
        .finalize();
    Sha1::new()
        .chain_update(block.map(|b| b ^ 0x5c))
        .chain_update(inner)
        .finalize()
        .into()
}

fn code_at(secret: &[u8], step: i64) -> String {
    let mac = hmac_sha1(secret, &step.to_be_bytes());
    let at = usize::from(mac[19] & 15);
    let word = u32::from_be_bytes([mac[at] & 0x7f, mac[at + 1], mac[at + 2], mac[at + 3]]);
    format!("{:06}", word % 10u32.pow(DIGITS))
}

/// The time step `code` belongs to, if it is valid at `now` (milliseconds).
pub(super) fn matching_step(secret: &str, code: &str, now: i64) -> Option<i64> {
    let secret = decode_base32(secret)?;
    let current = now.div_euclid(STEP_MS);
    // Check every step, so that timing does not tell which one matched.
    (current - DRIFT..=current + DRIFT)
        .map(|step| {
            (
                step,
                ct_eq(code_at(&secret, step).as_bytes(), code.as_bytes()),
            )
        })
        .fold(
            None,
            |found, (step, ok)| if ok { Some(step) } else { found },
        )
}

/// The code an app shows at `now`. For tests.
#[cfg(test)]
pub(super) fn current_code(secret: &str, now: i64) -> String {
    code_at(&decode_base32(secret).unwrap(), now.div_euclid(STEP_MS))
}

/// The address an authenticator app reads from the QR code.
pub(super) fn uri(secret: &str, issuer: &str, account: &str) -> String {
    let (issuer, account) = (encode(issuer), encode(account));
    format!("otpauth://totp/{issuer}:{account}?secret={secret}&issuer={issuer}&algorithm=SHA1&digits={DIGITS}&period=30")
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                char::from(b).to_string()
            }
            b => format!("%{b:02X}"),
        })
        .collect()
}

/// A QR code as one SVG path in a square of `size` units, without the white
/// margin.
pub(super) struct Qr {
    pub size: i32,
    pub path: String,
}

pub(super) fn qr(text: &str) -> Option<Qr> {
    let code = QrCode::encode_text(text, QrCodeEcc::Medium).ok()?;
    let size = code.size();
    let mut path = String::new();
    for y in 0..size {
        let mut x = 0;
        while x < size {
            let start = x;
            while x < size && code.get_module(x, y) {
                x += 1;
            }
            if x > start {
                path.push_str(&format!("M{start} {y}h{0}v1h-{0}z", x - start));
            }
            x += 1;
        }
    }
    Some(Qr { size, path })
}

pub(super) const RECOVERY_CODES: usize = 10;

/// `k7qd-m2xa-9fhe-w3tz`: 80 random bits, without letters that look alike.
pub(super) fn recovery_code() -> Result<String, getrandom::Error> {
    const ALPHABET: &[u8; 32] = b"abcdefghjkmnpqrstuvwxyz023456789";
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw)?;
    let mut out = String::with_capacity(19);
    for (i, byte) in raw.iter().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push('-');
        }
        out.push(char::from(ALPHABET[usize::from(byte & 31)]));
    }
    Ok(out)
}

/// What someone typed, without the spaces and dashes people add.
pub(super) fn clean(typed: &str) -> String {
    typed
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(char::to_lowercase)
        .collect()
}

/// Six digits are an app code; anything else is taken for a recovery code.
pub(super) fn is_app_code(clean: &str) -> bool {
    clean.len() == DIGITS as usize && clean.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 6238, appendix B (last six of the eight digits it lists).
    #[test]
    fn matches_the_rfc_test_vectors() {
        let secret = base32(b"12345678901234567890");
        assert_eq!(secret, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        for (seconds, code) in [
            (59, "287082"),
            (1_111_111_109, "081804"),
            (1_111_111_111, "050471"),
            (1_234_567_890, "005924"),
            (2_000_000_000, "279037"),
            (20_000_000_000, "353130"),
        ] {
            assert_eq!(current_code(&secret, seconds * 1000), code);
        }
    }

    #[test]
    fn hmac_matches_rfc_2202() {
        let hex = |b: [u8; 20]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(
            hex(hmac_sha1(b"Jefe", b"what do ya want for nothing?")),
            "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79"
        );
        assert_eq!(
            hex(hmac_sha1(
                &[0xaa; 80],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            "aa4ae5e15272d00e95705637ce8a3b55ed402112"
        );
    }

    #[test]
    fn accepts_one_step_of_drift_and_no_more() {
        let secret = new_secret().unwrap();
        assert_eq!(secret.len(), 32);
        let now = 1_800_000_000_000;
        let step = now / STEP_MS;
        for drift in -3..=3 {
            let code = current_code(&secret, now + drift * STEP_MS);
            let expected = (drift.abs() <= 1).then_some(step + drift);
            // Two of the million codes can be equal by chance.
            if expected.is_some() {
                assert!(matching_step(&secret, &code, now).is_some());
            } else if matching_step(&secret, &code, now).is_some() {
                assert!((-1..=1).any(|d| current_code(&secret, now + d * STEP_MS) == code));
            }
        }
        assert_eq!(matching_step(&secret, "", now), None);
        assert_eq!(matching_step("not base32!", "123456", now), None);
    }

    #[test]
    fn the_uri_and_its_qr_code_are_well_formed() {
        let uri = uri("ABC", "cms.example.com", "ada+x@example.com");
        assert_eq!(uri, "otpauth://totp/cms.example.com:ada%2Bx%40example.com?secret=ABC&issuer=cms.example.com&algorithm=SHA1&digits=6&period=30");
        let qr = qr(&uri).unwrap();
        // The top left finder pattern starts with seven dark modules.
        assert!(qr.path.starts_with("M0 0h7v1h-7z"), "{}", qr.path);
        assert!(qr.size >= 21);
    }

    #[test]
    fn recovery_codes_survive_retyping() {
        let code = recovery_code().unwrap();
        assert_eq!(code.len(), 19);
        assert_ne!(code, recovery_code().unwrap());
        let typed = format!(" {} ", code.to_uppercase().replace('-', " "));
        assert_eq!(clean(&typed), clean(&code));
        assert!(!is_app_code(&clean(&code)));
        assert!(is_app_code(&clean("123 456")));
    }
}
