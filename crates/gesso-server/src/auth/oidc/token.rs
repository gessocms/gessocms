//! Checks an ID token: signature, issuer, audience, time and nonce.

use crate::auth::ct_eq;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ring::signature::{self as sig, RsaPublicKeyComponents, UnparsedPublicKey};
use serde::Deserialize;
use serde_json::{Map, Value};

/// How far the clocks may be apart, in seconds.
const LEEWAY: i64 = 60;
/// A provider signs the token for this one sign-in.
const OLDEST: i64 = 10 * 60;
const MAX_KEYS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::auth) enum Refused {
    Malformed,
    Algorithm,
    Key,
    Signature,
    Issuer,
    Audience,
    Time,
    Nonce,
    Subject,
}

impl Refused {
    /// For the audit log.
    pub(in crate::auth) fn as_str(self) -> &'static str {
        match self {
            Self::Malformed => "token not readable",
            Self::Algorithm => "token algorithm not allowed",
            Self::Key => "token signed with an unknown key",
            Self::Signature => "token signature wrong",
            Self::Issuer => "token from another issuer",
            Self::Audience => "token for another application",
            Self::Time => "token expired, or the clocks differ",
            Self::Nonce => "token of another sign-in",
            Self::Subject => "token without a subject",
        }
    }
}

/// Public-key algorithms only. `none` and the ones with a shared secret
/// (`HS256`) are not in the list, so no token can choose them.
#[derive(Clone, Copy)]
enum Alg {
    Rsa(&'static sig::RsaParameters),
    P256,
    P384,
    Ed25519,
}

impl Alg {
    const NAMES: [&'static str; 9] = [
        "RS256", "RS384", "RS512", "PS256", "PS384", "PS512", "ES256", "ES384", "EdDSA",
    ];

    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "RS256" => Self::Rsa(&sig::RSA_PKCS1_2048_8192_SHA256),
            "RS384" => Self::Rsa(&sig::RSA_PKCS1_2048_8192_SHA384),
            "RS512" => Self::Rsa(&sig::RSA_PKCS1_2048_8192_SHA512),
            "PS256" => Self::Rsa(&sig::RSA_PSS_2048_8192_SHA256),
            "PS384" => Self::Rsa(&sig::RSA_PSS_2048_8192_SHA384),
            "PS512" => Self::Rsa(&sig::RSA_PSS_2048_8192_SHA512),
            "ES256" => Self::P256,
            "ES384" => Self::P384,
            "EdDSA" => Self::Ed25519,
            _ => return None,
        })
    }

    fn fits(self, key: &Key) -> bool {
        let curve = key.crv.as_deref();
        match self {
            Self::Rsa(_) => key.kty == "RSA",
            Self::P256 => key.kty == "EC" && curve == Some("P-256"),
            Self::P384 => key.kty == "EC" && curve == Some("P-384"),
            Self::Ed25519 => key.kty == "OKP" && curve == Some("Ed25519"),
        }
    }

    fn verify(self, key: &Key, message: &[u8], signature: &[u8]) -> bool {
        let part = |v: &Option<String>| v.as_deref().and_then(decode);
        let point = |size: usize| {
            let (x, y) = (part(&key.x)?, part(&key.y)?);
            (x.len() == size && y.len() == size).then(|| [&[4], &x[..], &y[..]].concat())
        };
        let ec = |params: &'static sig::EcdsaVerificationAlgorithm, size| {
            point(size).is_some_and(|public| {
                UnparsedPublicKey::new(params, public)
                    .verify(message, signature)
                    .is_ok()
            })
        };
        match self {
            Self::Rsa(params) => part(&key.n).zip(part(&key.e)).is_some_and(|(n, e)| {
                let bare =
                    |v: &[u8]| -> Vec<u8> { v.iter().copied().skip_while(|b| *b == 0).collect() };
                RsaPublicKeyComponents {
                    n: bare(&n),
                    e: bare(&e),
                }
                .verify(params, message, signature)
                .is_ok()
            }),
            Self::P256 => ec(&sig::ECDSA_P256_SHA256_FIXED, 32),
            Self::P384 => ec(&sig::ECDSA_P384_SHA384_FIXED, 48),
            Self::Ed25519 => part(&key.x).is_some_and(|public| {
                UnparsedPublicKey::new(&sig::ED25519, public)
                    .verify(message, signature)
                    .is_ok()
            }),
        }
    }
}

/// Whether one of a provider's algorithms can be checked here.
pub(super) fn any_supported<'a>(mut names: impl Iterator<Item = &'a str>) -> bool {
    names.any(|name| Alg::NAMES.contains(&name))
}

#[derive(Deserialize)]
struct Key {
    kty: String,
    #[serde(default)]
    kid: Option<String>,
    #[serde(default, rename = "use")]
    usage: Option<String>,
    #[serde(default)]
    alg: Option<String>,
    #[serde(default)]
    crv: Option<String>,
    #[serde(default)]
    n: Option<String>,
    #[serde(default)]
    e: Option<String>,
    #[serde(default)]
    x: Option<String>,
    #[serde(default)]
    y: Option<String>,
}

/// The provider's public keys.
pub(in crate::auth) struct Keys(Vec<Key>);

impl Keys {
    /// Keys of a kind not known here are skipped, as the standard asks.
    pub(in crate::auth) fn parse(body: &[u8]) -> Option<Self> {
        #[derive(Deserialize)]
        struct Set {
            keys: Vec<Value>,
        }
        let set: Set = serde_json::from_slice(body).ok()?;
        let keys: Vec<Key> = set
            .keys
            .into_iter()
            .take(MAX_KEYS)
            .filter_map(|key| serde_json::from_value(key).ok())
            .collect();
        (!keys.is_empty()).then_some(Self(keys))
    }
}

/// What the token has to say to be the answer to this sign-in.
pub(in crate::auth) struct Expected<'a> {
    pub issuer: &'a str,
    pub client_id: &'a str,
    pub nonce: &'a str,
    /// Seconds since 1970.
    pub now: i64,
}

fn decode(part: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(part).ok()
}

fn object(part: &str) -> Option<Map<String, Value>> {
    match serde_json::from_slice(&decode(part)?).ok()? {
        Value::Object(map) => Some(map),
        _ => None,
    }
}

/// The claims of a token that passed every check.
pub(in crate::auth) fn verify(
    token: &str,
    keys: &Keys,
    expected: &Expected<'_>,
) -> Result<Map<String, Value>, Refused> {
    let mut parts = token.split('.');
    let (Some(head), Some(body), Some(signature), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(Refused::Malformed);
    };
    let header = object(head).ok_or(Refused::Malformed)?;
    let name = header.get("alg").and_then(Value::as_str);
    let alg = name.and_then(Alg::parse).ok_or(Refused::Algorithm)?;
    // An extension this does not know must not be passed over.
    if header.contains_key("crit") {
        return Err(Refused::Malformed);
    }
    let kid = header.get("kid").and_then(Value::as_str);
    let fitting: Vec<&Key> = keys
        .0
        .iter()
        .filter(|key| {
            alg.fits(key)
                && key.usage.as_deref().is_none_or(|usage| usage == "sig")
                && key.alg.as_deref().is_none_or(|own| Some(own) == name)
                && (kid.is_none() || key.kid.as_deref() == kid)
        })
        .collect();
    // Without a name there must be no choice.
    if fitting.is_empty() || (kid.is_none() && fitting.len() > 1) {
        return Err(Refused::Key);
    }
    let signature = decode(signature).ok_or(Refused::Malformed)?;
    let message = &token.as_bytes()[..head.len() + 1 + body.len()];
    if !fitting
        .iter()
        .any(|key| alg.verify(key, message, &signature))
    {
        return Err(Refused::Signature);
    }
    let claims = object(body).ok_or(Refused::Malformed)?;
    check_claims(&claims, expected)?;
    Ok(claims)
}

fn check_claims(claims: &Map<String, Value>, expected: &Expected<'_>) -> Result<(), Refused> {
    let text = |name: &str| claims.get(name).and_then(Value::as_str);
    if text("iss") != Some(expected.issuer) {
        return Err(Refused::Issuer);
    }
    let me = expected.client_id;
    let (addressed, others) = match claims.get("aud") {
        Some(Value::String(one)) => (one == me, false),
        Some(Value::Array(all)) => (all.iter().any(|a| a.as_str() == Some(me)), all.len() > 1),
        _ => (false, false),
    };
    let party = claims.get("azp");
    // With several recipients, it has to say that it was made for this one.
    if !addressed || (others && party.is_none()) || party.is_some_and(|p| p.as_str() != Some(me)) {
        return Err(Refused::Audience);
    }
    // Some providers write times as decimals.
    let time = |name: &str| claims.get(name).and_then(Value::as_f64).map(|t| t as i64);
    let now = expected.now;
    let lives = time("exp").is_some_and(|end| now < end.saturating_add(LEEWAY));
    let fresh = time("iat")
        .is_some_and(|at| at <= now + LEEWAY && now.saturating_sub(at) <= OLDEST + LEEWAY);
    let begun = match claims.get("nbf") {
        None => true,
        Some(_) => time("nbf").is_some_and(|at| at <= now + LEEWAY),
    };
    if !(lives && fresh && begun) {
        return Err(Refused::Time);
    }
    if !text("nonce").is_some_and(|n| ct_eq(n.as_bytes(), expected.nonce.as_bytes())) {
        return Err(Refused::Nonce);
    }
    if !text("sub").is_some_and(|s| !s.is_empty() && s.len() <= 255) {
        return Err(Refused::Subject);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    // Made once with OpenSSL. The private key was thrown away.
    const MODULUS: &str =
        "2yU-wBq0QvLthZEIsdmU_8V3mHD89m2iNJi4jCmrCcPJ77hvmLi5kWPtBz0OJxq4GZ3Acsl2y4RQfo6XKHbGNJsk\
        UbhRJQk-KYLErRrSIERfiALVlElAcNp7BicQbxaNwlMyGzwaPmCdAIzeMrzYC70LMqPUrjpYtx_HJdiO_GmqwWRi\
        it7JGG2_JAQ93h_cqG91qJZ5hcowNc86vdbqXfhc_g34dtBWPO2SW8dPq5bz3HXUep3aM3KqkqbA613Ohidu3Qxk\
        Pzqi9oTUew5D0oIUJIlUNEnc129oKvz8HwiSu8rCfUML6Px-MQ70f_9ym5J01l9p6AaU4Q0-sg_nBw";
    const RS256: &str =
        "VBqTtpimLzLdpkMKWASmRT61oy_dN_xfDIFmQyKZ4TQB_uUR_ZVsy53K5bY1YbEnR108AipZdZ7T4Y-u6JkNxmrA\
        82Sv13jOzcZkcZbN0udbBHyRYQgIqRV5T9CEkerDdGmsAt3v1XJW5dUlKt43SYZsHFPbh8iShNz57vDm56UbQwrs\
        6OhV_8J7l3I-BYqZpaFf78z52uo06ORqLoCZZnGmg2Gn15S6dlr1sU5-oIXRY4okmhIBVHhnjQxswunhDC5rc8Lu\
        YKpCVNNp9MTJiRMxaQeBz0_Pz--CR50EPhj4A5zFVNV8_ApBey9tZGEL8kft0TPAn2IFNa3bMyIAHQ";
    const RS512: &str =
        "fRHPd10VEkTtI7JDL6jkUWWNZ4CvAvgaWXe5AqbF1QwRtkBx7BBU6tUWlN0oqQAeLuA2qmvWiwNutkfAp3CrEdjj\
        QxHW7vSKbSagqeV47hu2Jn0uj9iAyNf4LI2x5laSt_zn1ZMYecUv-8TltooHvKUIE_wExGgS70Za-BrLEcaqjSt6\
        yIsUlaLCeEErr6d6mMea_JUX88SYSPg9Fa1z7kddhOkJUGfufHwT64N0jbjmxZLJczbORiXyGhvm0X927Qo671ha\
        p5784airBuf_XJ0ywuTZ3IBCsfb2bWwVZjwDy_oFiNK7fDts5H8bzNL3X1zrJhfT7p5Sce391HdnzQ";
    const PS256: &str =
        "0WiIVsevorTrKa61wAHB18U_K6AHo24u_xB8RDbGwyhbMhiHHKxMbuT9KfMR0t8ujzPTzaidgkOP8Nop4zzPry7J\
        dSDQDO7ckZEEzg2FOdbW-qWppBJa5FkMIDTAFW3CQMFmYfEvZDjbLmXcEqAei_CPfpXVD6wQ1nErlZYrhfMjmVy-\
        4H-Gu6tKmwbooVjByxVCAmGWPrWOC0DZbVUAcROfXWd_p8nSTMLsc1TKKUTsGC8gBBLxpePbaKN42qyJTulPYc8Z\
        RT8PmfwHbm-I69PUMHXAJoVyCaxFm-LYYRi2mL5XaVPf9Kd-PNqV_33MF2rICOLNqTdLTRq3hbXHJQ";
    const CLAIMS: &str =
        r#"{"iss":"https://id.test","aud":"gesso","sub":"1","nonce":"n","iat":1000,"exp":1300}"#;

    fn token(alg: &str, signature: &str) -> String {
        let part = |text: &str| URL_SAFE_NO_PAD.encode(text);
        let header = format!(r#"{{"alg":"{alg}","kid":"r"}}"#);
        format!("{}.{}.{signature}", part(&header), part(CLAIMS))
    }

    fn check(token: &str, key: Value) -> Result<(), Refused> {
        let keys = Keys::parse(json!({ "keys": [key] }).to_string().as_bytes()).unwrap();
        let expected = Expected {
            issuer: "https://id.test",
            client_id: "gesso",
            nonce: "n",
            now: 1100,
        };
        verify(token, &keys, &expected).map(|_| ())
    }

    fn key() -> Value {
        json!({ "kty": "RSA", "kid": "r", "use": "sig", "n": MODULUS, "e": "AQAB" })
    }

    #[test]
    fn rsa_signatures_as_most_providers_make_them() {
        for (alg, signature) in [("RS256", RS256), ("RS512", RS512), ("PS256", PS256)] {
            assert_eq!(check(&token(alg, signature), key()), Ok(()), "{alg}");
            // The header is signed too, so another scheme is another text.
            let other = if alg == "PS256" { "RS256" } else { "PS256" };
            let got = check(&token(other, signature), key());
            assert_eq!(got, Err(Refused::Signature), "{alg} as {other}");
        }
    }

    #[test]
    fn a_key_for_something_else_is_not_used() {
        let good = token("RS256", RS256);
        for (field, value) in [
            ("use", json!("enc")),
            ("alg", json!("RS512")),
            ("kid", json!("s")),
            ("kid", Value::Null),
            ("kty", json!("oct")),
        ] {
            let mut key = key();
            key[field] = value;
            assert_eq!(check(&good, key), Err(Refused::Key), "{field}");
        }
        let mut short = key();
        short["n"] = json!(&MODULUS[..171]);
        assert_eq!(check(&good, short), Err(Refused::Signature), "1024 bits");
    }

    #[test]
    fn unknown_kinds_of_keys_do_not_get_in_the_way() {
        let set = json!({ "keys": [{ "kty": "new", "x": 1 }, 7, key()] });
        assert!(Keys::parse(set.to_string().as_bytes()).is_some());
        for bad in ["", "{}", r#"{"keys":[]}"#, r#"{"keys":[1]}"#, "[]"] {
            assert!(Keys::parse(bad.as_bytes()).is_none(), "{bad}");
        }
    }
}
