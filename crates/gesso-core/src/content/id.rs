use super::ValidationError;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

const ULID_LEN: usize = 26;
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

static SEED: OnceLock<RandomState> = OnceLock::new();
static COUNTER: AtomicU64 = AtomicU64::new(0);

/// A new ULID as 26-character Crockford Base32 text.
pub fn new_id() -> String {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
        & 0xFFFF_FFFF_FFFF;
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut hasher = SEED.get_or_init(RandomState::new).build_hasher();
    hasher.write_u64(ms);
    hasher.write_u64(n);
    hasher.write_u32(std::process::id());
    let hi = u128::from(hasher.finish());
    hasher.write_u8(1);
    let lo = u128::from(hasher.finish());
    let rand80 = ((hi << 32) ^ lo) & ((1u128 << 80) - 1);
    encode((u128::from(ms) << 80) | rand80)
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

/// ULID text: 26 uppercase Crockford Base32 characters.
pub fn validate_id(id: &str) -> Result<(), ValidationError> {
    if id.len() == ULID_LEN && id.bytes().all(is_crockford) {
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

/// Lowercase `[a-z0-9-]`, no leading or trailing hyphen.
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
    if bytes[0] == b'-'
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
    if bytes.is_empty() || !bytes[0].is_ascii_lowercase() {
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

pub(super) fn require_nonempty(value: &str, field: &'static str) -> Result<(), ValidationError> {
    if value.trim().is_empty() {
        Err(ValidationError::Empty(field))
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
        // lowercase is not the stored form
        assert!(validate_id("01arz3ndektsv4rrffq69g5fav").is_err());
        // Crockford excludes I, L, O, U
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
}
