//! How websites of one brand know each other.
//!
//! Head office signs what it says with a key that never leaves it. The other
//! half stands in the invitation, so a location knows it before the first word
//! over the network, and nobody who takes over the address, the name or the
//! connection can speak for head office. A location proves itself with a secret
//! that head office made for it alone and keeps as a hash.

use super::Trouble;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ring::rand::SystemRandom;
use ring::signature::{Ed25519KeyPair, KeyPair, UnparsedPublicKey, ED25519};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const START: &str = "gesso-location-";

/// What is signed. Each has its own first line, so none can stand for another.
#[derive(Clone, Copy)]
pub(super) enum Says {
    /// "You belong to us", in answer to a code.
    Welcome,
    List,
    News,
    /// The id of a file and the SHA-256 of what is in it.
    File,
}

impl Says {
    fn message(self, text: &str) -> Vec<u8> {
        let first = match self {
            Self::Welcome => "gesso-brand-welcome-v1\n",
            Self::List => "gesso-brand-list-v1\n",
            Self::News => "gesso-brand-news-v1\n",
            Self::File => "gesso-brand-file-v1\n",
        };
        [first.as_bytes(), text.as_bytes()].concat()
    }
}

/// A new pair: the public half, and the other one to be sealed.
pub(crate) fn new_keys() -> Option<(String, String)> {
    let secret = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).ok()?;
    let pair = Ed25519KeyPair::from_pkcs8(secret.as_ref()).ok()?;
    let public = URL_SAFE_NO_PAD.encode(pair.public_key().as_ref());
    Some((public, URL_SAFE_NO_PAD.encode(secret.as_ref())))
}

pub(super) fn sign(secret: &str, says: Says, text: &str) -> Option<String> {
    sign_bytes(secret, &says.message(text))
}

/// Without a first line of ours, for a key that signs nothing but one kind of
/// message.
pub(crate) fn sign_plain(secret: &str, text: &str) -> Option<String> {
    sign_bytes(secret, text.as_bytes())
}

fn sign_bytes(secret: &str, message: &[u8]) -> Option<String> {
    let secret = zeroize::Zeroizing::new(URL_SAFE_NO_PAD.decode(secret).ok()?);
    let pair = Ed25519KeyPair::from_pkcs8(&secret).ok()?;
    Some(URL_SAFE_NO_PAD.encode(pair.sign(message).as_ref()))
}

pub(super) fn is_signed(public: &str, says: Says, text: &str, signature: &str) -> bool {
    let (Ok(public), Ok(signature)) = (
        URL_SAFE_NO_PAD.decode(public),
        URL_SAFE_NO_PAD.decode(signature),
    ) else {
        return false;
    };
    UnparsedPublicKey::new(&ED25519, public)
        .verify(&says.message(text), &signature)
        .is_ok()
}

/// A secret of 256 bits, as text.
pub(super) fn secret() -> Option<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).ok()?;
    Some(URL_SAFE_NO_PAD.encode(bytes))
}

pub(super) fn hash(secret: &str) -> String {
    let digest = Sha256::digest(secret.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Everything a location needs to find head office and to know it again, in one
/// piece of text to paste.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Invitation {
    #[serde(rename = "a")]
    pub address: String,
    #[serde(rename = "b")]
    pub brand: String,
    #[serde(rename = "c")]
    pub code: String,
    #[serde(rename = "k")]
    pub key: String,
}

impl Invitation {
    pub(super) fn write(&self) -> String {
        let text = serde_json::to_string(self).unwrap_or_default();
        format!("{START}{}", URL_SAFE_NO_PAD.encode(text))
    }

    pub(crate) fn read(text: &str) -> Result<Self, Trouble> {
        let bad =
            || Trouble::Said("This is not an invitation of a head office. Copy all of it.".into());
        let text: String = text.split_whitespace().collect();
        let raw = text.strip_prefix(START).ok_or_else(bad)?;
        let raw = URL_SAFE_NO_PAD.decode(raw).map_err(|_| bad())?;
        serde_json::from_slice(&raw).map_err(|_| bad())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signature_fits_one_key_one_text_and_one_kind() {
        let (public, secret) = new_keys().unwrap();
        let (other, _) = new_keys().unwrap();
        let signed = sign(&secret, Says::List, "all pages").unwrap();
        assert!(is_signed(&public, Says::List, "all pages", &signed));
        assert!(!is_signed(&public, Says::List, "all page", &signed));
        assert!(!is_signed(&public, Says::News, "all pages", &signed));
        assert!(!is_signed(&other, Says::List, "all pages", &signed));
        assert!(!is_signed("", Says::List, "all pages", &signed));
        assert!(!is_signed(&public, Says::List, "all pages", ""));
    }

    #[test]
    fn an_invitation_survives_a_mail() {
        let all = Invitation {
            address: "https://head.test".into(),
            brand: "B".into(),
            code: secret().unwrap(),
            key: "k".into(),
        };
        let text = all.write();
        let (a, b) = text.split_at(40);
        assert_eq!(Invitation::read(&format!(" {a}\n {b} ")).unwrap(), all);
        assert!(Invitation::read("gesso-location-xyz").is_err());
        assert!(Invitation::read(&text[..60]).is_err());
    }
}
