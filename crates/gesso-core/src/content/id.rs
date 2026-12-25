use super::ValidationError;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const ULID_LEN: usize = 26;
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// Max bytes for a slug (URLs and publish paths).
pub const MAX_SLUG_LEN: usize = 64;
/// Max bytes for names and titles.
pub const MAX_NAME_LEN: usize = 120;
/// Max bytes for a hostname (RFC 1035), not counting an optional `:port`.
pub const MAX_DOMAIN_LEN: usize = 253;
pub const MAX_FIELD_KEY_LEN: usize = 64;

static COUNTER: AtomicU64 = AtomicU64::new(0);

/// Unix milliseconds.
pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

/// A new ULID as 26-character Crockford Base32 text.
pub fn new_id() -> String {
    let ms = now_ms().unsigned_abs() & 0xFFFF_FFFF_FFFF;
    let mut bytes = [0u8; 10];
    getrandom::fill(&mut bytes).expect("system entropy");
    let mut rand80: u128 = 0;
    for b in bytes {
        rand80 = (rand80 << 8) | u128::from(b);
    }
    // Counter keeps IDs unique if the clock stalls; entropy stays from getrandom.
    rand80 ^= u128::from(COUNTER.fetch_add(1, Ordering::Relaxed));
    rand80 &= (1u128 << 80) - 1;
    encode((u128::from(ms) << 80) | rand80)
}

/// The id that `bytes` always make at that time, for something that a repeated
/// request must not make twice.
pub fn id_of(ms: i64, bytes: [u8; 10]) -> String {
    let ms = u128::from(ms.unsigned_abs() & 0xFFFF_FFFF_FFFF);
    let low = bytes.iter().fold(0, |all, b| (all << 8) | u128::from(*b));
    encode((ms << 80) | low)
}

fn encode(mut value: u128) -> String {
    let mut buf = [0u8; ULID_LEN];
    for slot in buf.iter_mut().rev() {
        *slot = CROCKFORD[(value & 0x1f) as usize];
        value >>= 5;
    }
    let mut s = String::with_capacity(ULID_LEN);
    s.extend(buf.iter().map(|&b| b as char));
    s
}

/// When [`new_id`] made `id`, in Unix milliseconds. The editor makes the ids of
/// new blocks from chance alone, which name a moment that never was.
pub fn made_at(id: &str) -> Option<i64> {
    validate_id(id).ok()?;
    let ms = id[..10].bytes().try_fold(0_i64, |ms, byte| {
        let digit = CROCKFORD.iter().position(|one| *one == byte)?;
        Some(ms << 5 | i64::try_from(digit).ok()?)
    })?;
    // From 2020 on, with a day for a clock that went wrong.
    (1_577_836_800_000..now_ms() + 86_400_000)
        .contains(&ms)
        .then_some(ms)
}

/// ULID text: 26 uppercase Crockford Base32 characters.
pub fn validate_id(id: &str) -> Result<(), ValidationError> {
    if id.len() == ULID_LEN && id.bytes().all(is_crockford) {
        Ok(())
    } else {
        Err(ValidationError::InvalidId(id.into()))
    }
}

/// Media library id: the SHA-256 of the uploaded bytes, 64 lowercase hex
/// characters (the `media.id` column; same rule as the media file names).
pub fn validate_media_id(id: &str) -> Result<(), ValidationError> {
    if id.len() == 64 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        Ok(())
    } else {
        Err(ValidationError::InvalidId(id.into()))
    }
}

fn is_crockford(b: u8) -> bool {
    matches!(
        b,
        b'0'..=b'9' | b'A'..=b'H' | b'J' | b'K' | b'M' | b'N' | b'P'..=b'T' | b'V'..=b'Z'
    )
}

/// Lowercase `[a-z0-9-]`, no leading or trailing hyphen, at most [`MAX_SLUG_LEN`] bytes.
/// Empty is allowed when `allow_empty` is true (the site home page).
pub fn validate_slug(slug: &str, allow_empty: bool) -> Result<(), ValidationError> {
    if slug.is_empty() {
        return if allow_empty {
            Ok(())
        } else {
            Err(ValidationError::InvalidSlug(slug.into()))
        };
    }
    let bytes = slug.as_bytes();
    if bytes.len() > MAX_SLUG_LEN
        || bytes[0] == b'-'
        || bytes[bytes.len() - 1] == b'-'
        || !bytes
            .iter()
            .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-'))
    {
        return Err(ValidationError::InvalidSlug(slug.into()));
    }
    Ok(())
}

/// Collection field key: `[a-z][a-z0-9_]*`.
pub fn validate_field_key(key: &str) -> Result<(), ValidationError> {
    let bytes = key.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_FIELD_KEY_LEN || !bytes[0].is_ascii_lowercase() {
        return Err(ValidationError::InvalidFieldKey(key.into()));
    }
    if bytes[1..]
        .iter()
        .all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_'))
    {
        Ok(())
    } else {
        Err(ValidationError::InvalidFieldKey(key.into()))
    }
}

/// Hostname (labels of letters, digits, hyphens) with an optional numeric port.
pub fn validate_domain(domain: &str) -> Result<(), ValidationError> {
    let invalid = || ValidationError::InvalidDomain(domain.into());
    if domain.is_empty()
        || domain.len() > MAX_DOMAIN_LEN + 6
        || domain.contains('/')
        || domain.contains(' ')
        || domain.contains('\n')
        || domain.contains('\r')
        || domain.contains('\\')
    {
        return Err(invalid());
    }
    let host = match domain.rsplit_once(':') {
        Some((h, port)) if !h.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
            if port.is_empty() || port.len() > 5 {
                return Err(invalid());
            }
            let n: u32 = port.parse().unwrap_or(0);
            if n == 0 || n > 65535 {
                return Err(invalid());
            }
            h
        }
        _ => domain,
    };
    if host.is_empty()
        || host.len() > MAX_DOMAIN_LEN
        || host.starts_with('.')
        || host.ends_with('.')
    {
        return Err(invalid());
    }
    for label in host.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(invalid());
        }
    }
    Ok(())
}

pub(super) fn require_nonempty(value: &str, field: &'static str) -> Result<(), ValidationError> {
    if value.trim().is_empty() {
        Err(ValidationError::Empty(field))
    } else if value.len() > MAX_NAME_LEN {
        Err(ValidationError::TooLong(field))
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn new_id_is_a_valid_ulid() {
        let id = new_id();
        validate_id(&id).unwrap();
        assert_eq!(id.len(), 26);
    }

    #[test]
    fn new_ids_are_unique() {
        let ids: HashSet<_> = (0..256).map(|_| new_id()).collect();
        assert_eq!(ids.len(), 256);
    }

    #[test]
    fn rejects_bad_ids() {
        assert!(validate_id("").is_err());
        assert!(validate_id("not-a-ulid").is_err());
        assert!(validate_id("01ARZ3NDEKTSV4RRFFQ69G5FAV").is_ok());
        assert!(validate_id("01arz3ndektsv4rrffq69g5fav").is_err());
        assert!(validate_id("01ARZ3NDEKTSV4RRFFQ69G5FAI").is_err());
    }

    #[test]
    fn slug_rules() {
        validate_slug("", true).unwrap();
        assert!(validate_slug("", false).is_err());
        validate_slug("home", false).unwrap();
        validate_slug("a", false).unwrap();
        validate_slug("post-123", false).unwrap();
        assert!(validate_slug("Home", false).is_err());
        assert!(validate_slug("-home", false).is_err());
        assert!(validate_slug("home-", false).is_err());
        assert!(validate_slug("home_page", false).is_err());
        assert!(validate_slug("has space", false).is_err());
        assert!(validate_slug(&"a".repeat(MAX_SLUG_LEN + 1), false).is_err());
    }

    #[test]
    fn field_key_rules() {
        validate_field_key("title").unwrap();
        validate_field_key("body_html").unwrap();
        validate_field_key("h1").unwrap();
        assert!(validate_field_key("").is_err());
        assert!(validate_field_key("Title").is_err());
        assert!(validate_field_key("1title").is_err());
        assert!(validate_field_key("body-html").is_err());
    }

    #[test]
    fn domain_rules() {
        validate_domain("acme.test").unwrap();
        validate_domain("localhost").unwrap();
        validate_domain("example.com:443").unwrap();
        assert!(validate_domain("").is_err());
        assert!(validate_domain("http://acme.test").is_err());
        assert!(validate_domain("acme.test/path").is_err());
        assert!(validate_domain("acme test").is_err());
        assert!(validate_domain("acme.test\n").is_err());
        assert!(validate_domain("-bad.com").is_err());
        assert!(validate_domain("acme.test:99999").is_err());
    }
}
