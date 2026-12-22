//! WebAuthn verifier (no openssl): ES256 and RS256, attestation "none". Phones,
//! browsers and security keys sign with ES256; Windows Hello on some computers
//! only with RS256.
//!
//! Checks clientDataJSON type/challenge/origin, rpIdHash, UP and UV flags,
//! COSE key shape, the signature and the signature counter. The relying-party
//! ID and origin always come from config.

use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine;
use ciborium::Value;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use ring::signature::{UnparsedPublicKey, RSA_PKCS1_2048_8192_SHA256};
use serde::Deserialize;
use sha2::{Digest, Sha256};

const FLAG_UP: u8 = 0x01;
const FLAG_UV: u8 = 0x04;
const FLAG_AT: u8 = 0x40;

/// Why a ceremony was rejected. Only for the audit log; never sent to clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    ClientData,
    Type,
    Challenge,
    Origin,
    RpId,
    UserPresence,
    UserVerification,
    AuthData,
    Cbor,
    UnsupportedKey,
    CredentialId,
    Signature,
    SignCount,
}

impl Error {
    pub fn as_str(self) -> &'static str {
        match self {
            Error::ClientData => "client_data",
            Error::Type => "type",
            Error::Challenge => "challenge",
            Error::Origin => "origin",
            Error::RpId => "rp_id",
            Error::UserPresence => "user_presence",
            Error::UserVerification => "user_verification",
            Error::AuthData => "auth_data",
            Error::Cbor => "cbor",
            Error::UnsupportedKey => "unsupported_key",
            Error::CredentialId => "credential_id",
            Error::Signature => "signature",
            Error::SignCount => "sign_count",
        }
    }
}

/// What the server expects, all chosen server-side.
#[derive(Debug, Clone, Copy)]
pub struct Expect<'a> {
    pub challenge: &'a [u8],
    pub origin: &'a str,
    pub rp_id: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Registered {
    pub credential_id: Vec<u8>,
    /// See [`cose_to_stored`].
    pub public_key: Vec<u8>,
    pub sign_count: u32,
}

#[derive(Deserialize)]
struct ClientData {
    #[serde(rename = "type")]
    kind: String,
    challenge: String,
    origin: String,
    #[serde(default, rename = "crossOrigin")]
    cross_origin: bool,
}

/// Constant-time byte comparison.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |r, (x, y)| r | (x ^ y)) == 0
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

pub fn b64url(data: &[u8]) -> String {
    B64.encode(data)
}

pub fn b64url_decode(s: &str) -> Option<Vec<u8>> {
    B64.decode(s).ok()
}

/// The challenge the client signed, so the server can look it up (and consume
/// it) before verifying.
pub fn challenge_from_client_data(client_data_json: &[u8]) -> Option<Vec<u8>> {
    let cd: ClientData = serde_json::from_slice(client_data_json).ok()?;
    b64url_decode(&cd.challenge)
}

fn check_client_data(kind: &str, e: &Expect<'_>, json: &[u8]) -> Result<(), Error> {
    let cd: ClientData = serde_json::from_slice(json).map_err(|_| Error::ClientData)?;
    if cd.kind != kind {
        return Err(Error::Type);
    }
    let got = b64url_decode(&cd.challenge).ok_or(Error::Challenge)?;
    if !ct_eq(&got, e.challenge) {
        return Err(Error::Challenge);
    }
    if cd.origin != e.origin || cd.cross_origin {
        return Err(Error::Origin);
    }
    Ok(())
}

struct AuthData<'a> {
    flags: u8,
    sign_count: u32,
    rest: &'a [u8],
}

fn parse_auth_data<'a>(e: &Expect<'_>, data: &'a [u8]) -> Result<AuthData<'a>, Error> {
    if data.len() < 37 {
        return Err(Error::AuthData);
    }
    if !ct_eq(&data[..32], &sha256(e.rp_id.as_bytes())) {
        return Err(Error::RpId);
    }
    let flags = data[32];
    if flags & FLAG_UP == 0 {
        return Err(Error::UserPresence);
    }
    if flags & FLAG_UV == 0 {
        return Err(Error::UserVerification);
    }
    let sign_count = u32::from_be_bytes([data[33], data[34], data[35], data[36]]);
    Ok(AuthData {
        flags,
        sign_count,
        rest: &data[37..],
    })
}

fn map_get<'a>(map: &'a [(Value, Value)], key: &Value) -> Option<&'a Value> {
    map.iter().find(|(k, _)| k == key).map(|(_, v)| v)
}

fn as_int(v: &Value) -> Option<i128> {
    match v {
        Value::Integer(i) => Some(i128::from(*i)),
        _ => None,
    }
}

/// First byte of a DER sequence. A P-256 point starts with 0x04.
const DER_SEQUENCE: u8 = 0x30;

/// The key as it is stored: an uncompressed SEC1 point for ES256, or a PKCS#1
/// `RSAPublicKey` in DER for RS256. The first byte tells them apart.
fn cose_to_stored(key: &Value) -> Result<Vec<u8>, Error> {
    let Value::Map(map) = key else {
        return Err(Error::UnsupportedKey);
    };
    let get = |k: i64| map_get(map, &Value::Integer(k.into()));
    let int = |k: i64| get(k).and_then(as_int);
    let bytes = |k: i64| match get(k) {
        Some(Value::Bytes(b)) => b.as_slice(),
        _ => &[],
    };
    match (int(1), int(3)) {
        // kty EC2, alg ES256, crv P-256.
        (Some(2), Some(-7)) if int(-1) == Some(1) => p256_point(bytes(-2), bytes(-3)),
        // kty RSA, alg RS256.
        (Some(3), Some(-257)) => rsa_public_key(bytes(-1), bytes(-2)),
        _ => Err(Error::UnsupportedKey),
    }
}

fn rsa_public_key(n: &[u8], e: &[u8]) -> Result<Vec<u8>, Error> {
    // 2048 to 4096 bits, and an odd exponent of at least 3 without zeros in
    // front. The signature check would refuse others at every sign-in.
    let modulus = (256..=512).contains(&n.len()) && (n[0] & 0x80 != 0 || n.len() > 256);
    let exponent = matches!(e, [first, .., last] if *first != 0 && last & 1 == 1)
        || matches!(e, [one] if *one >= 3 && one & 1 == 1);
    if !modulus || n[0] == 0 || !exponent || e.len() > 4 {
        return Err(Error::UnsupportedKey);
    }
    fn der(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
        let len: usize = parts.iter().map(|part| part.len()).sum();
        let size = (len as u32).to_be_bytes();
        let zeros = size.iter().take_while(|b| **b == 0).count();
        let mut out = vec![tag];
        if len > 127 {
            out.push(0x80 | (4 - zeros) as u8);
            out.extend_from_slice(&size[zeros..]);
        } else {
            out.push(len as u8);
        }
        parts.iter().for_each(|part| out.extend_from_slice(part));
        out
    }
    // An integer with the top bit set would read as negative.
    let integer = |v: &[u8]| {
        let sign: &[u8] = if v[0] & 0x80 == 0 { &[] } else { &[0] };
        der(0x02, &[sign, v])
    };
    Ok(der(DER_SEQUENCE, &[&integer(n), &integer(e)]))
}

fn p256_point(x: &[u8], y: &[u8]) -> Result<Vec<u8>, Error> {
    if x.len() != 32 || y.len() != 32 {
        return Err(Error::UnsupportedKey);
    }
    let out = [&[0x04], x, y].concat();
    // Rejects points that are not on the curve.
    VerifyingKey::from_sec1_bytes(&out).map_err(|_| Error::UnsupportedKey)?;
    Ok(out)
}

/// Verify a registration (`navigator.credentials.create`) response.
pub fn verify_registration(
    e: &Expect<'_>,
    client_data_json: &[u8],
    attestation_object: &[u8],
) -> Result<Registered, Error> {
    check_client_data("webauthn.create", e, client_data_json)?;
    let att: Value = ciborium::de::from_reader(std::io::Cursor::new(attestation_object))
        .map_err(|_| Error::Cbor)?;
    let Value::Map(att) = att else {
        return Err(Error::Cbor);
    };
    let Some(Value::Bytes(auth_data)) = map_get(&att, &Value::Text("authData".into())) else {
        return Err(Error::AuthData);
    };
    let ad = parse_auth_data(e, auth_data)?;
    if ad.flags & FLAG_AT == 0 || ad.rest.len() < 18 {
        return Err(Error::AuthData);
    }
    // aaguid (16) | credIdLen (2) | credId | COSE key
    let id_len = usize::from(u16::from_be_bytes([ad.rest[16], ad.rest[17]]));
    if id_len == 0 || id_len > 1023 || ad.rest.len() < 18 + id_len {
        return Err(Error::CredentialId);
    }
    let credential_id = ad.rest[18..18 + id_len].to_vec();
    let key: Value = ciborium::de::from_reader(std::io::Cursor::new(&ad.rest[18 + id_len..]))
        .map_err(|_| Error::Cbor)?;
    Ok(Registered {
        credential_id,
        public_key: cose_to_stored(&key)?,
        sign_count: ad.sign_count,
    })
}

/// Verify a login (`navigator.credentials.get`) assertion. Returns the new
/// signature counter. A counter that does not increase is rejected, except
/// for authenticators that always report zero.
pub fn verify_assertion(
    e: &Expect<'_>,
    client_data_json: &[u8],
    authenticator_data: &[u8],
    signature: &[u8],
    public_key: &[u8],
    stored_count: u32,
) -> Result<u32, Error> {
    check_client_data("webauthn.get", e, client_data_json)?;
    let ad = parse_auth_data(e, authenticator_data)?;
    let mut msg = Vec::with_capacity(authenticator_data.len() + 32);
    msg.extend_from_slice(authenticator_data);
    msg.extend_from_slice(&sha256(client_data_json));
    if public_key.first() == Some(&DER_SEQUENCE) {
        UnparsedPublicKey::new(&RSA_PKCS1_2048_8192_SHA256, public_key)
            .verify(&msg, signature)
            .map_err(|_| Error::Signature)?;
    } else {
        let vk = VerifyingKey::from_sec1_bytes(public_key).map_err(|_| Error::UnsupportedKey)?;
        let sig = Signature::from_der(signature).map_err(|_| Error::Signature)?;
        vk.verify(&msg, &sig).map_err(|_| Error::Signature)?;
    }
    if (stored_count != 0 || ad.sign_count != 0) && ad.sign_count <= stored_count {
        return Err(Error::SignCount);
    }
    Ok(ad.sign_count)
}

#[cfg(test)]
pub(crate) mod testkit {
    //! A software authenticator for tests.
    use super::*;
    use p256::ecdsa::signature::Signer;
    use p256::ecdsa::SigningKey;

    pub const RP_ID: &str = "localhost";
    pub const ORIGIN: &str = "http://localhost:4848";

    pub struct Authenticator {
        key: SigningKey,
        pub credential_id: Vec<u8>,
    }

    impl Authenticator {
        pub fn new(seed: u8) -> Self {
            Self {
                key: SigningKey::from_slice(&[seed; 32]).unwrap(),
                credential_id: vec![seed; 16],
            }
        }

        pub fn credential_id_b64(&self) -> String {
            b64url(&self.credential_id)
        }

        fn auth_data(&self, rp_id: &str, flags: u8, count: u32, attested: bool) -> Vec<u8> {
            let mut d = sha256(rp_id.as_bytes()).to_vec();
            d.push(flags);
            d.extend_from_slice(&count.to_be_bytes());
            if attested {
                d.extend_from_slice(&[0u8; 16]);
                d.extend_from_slice(&(self.credential_id.len() as u16).to_be_bytes());
                d.extend_from_slice(&self.credential_id);
                let point = self.key.verifying_key().to_sec1_point(false);
                let cose = Value::Map(vec![
                    (Value::Integer(1.into()), Value::Integer(2.into())),
                    (Value::Integer(3.into()), Value::Integer((-7).into())),
                    (Value::Integer((-1).into()), Value::Integer(1.into())),
                    (
                        Value::Integer((-2).into()),
                        Value::Bytes(point.x().unwrap().to_vec()),
                    ),
                    (
                        Value::Integer((-3).into()),
                        Value::Bytes(point.y().unwrap().to_vec()),
                    ),
                ]);
                ciborium::ser::into_writer(&cose, &mut d).unwrap();
            }
            d
        }

        pub fn client_data(kind: &str, challenge: &[u8], origin: &str) -> Vec<u8> {
            format!(
                r#"{{"type":"{kind}","challenge":"{}","origin":"{origin}","crossOrigin":false}}"#,
                b64url(challenge)
            )
            .into_bytes()
        }

        /// `(clientDataJSON, attestationObject)`
        pub fn register(&self, challenge: &[u8]) -> (Vec<u8>, Vec<u8>) {
            self.register_with(challenge, ORIGIN, RP_ID, 0x45)
        }

        pub fn register_with(
            &self,
            challenge: &[u8],
            origin: &str,
            rp_id: &str,
            flags: u8,
        ) -> (Vec<u8>, Vec<u8>) {
            let cd = Self::client_data("webauthn.create", challenge, origin);
            let att = Value::Map(vec![
                (Value::Text("fmt".into()), Value::Text("none".into())),
                (Value::Text("attStmt".into()), Value::Map(vec![])),
                (
                    Value::Text("authData".into()),
                    Value::Bytes(self.auth_data(rp_id, flags, 0, true)),
                ),
            ]);
            let mut out = Vec::new();
            ciborium::ser::into_writer(&att, &mut out).unwrap();
            (cd, out)
        }

        /// `(clientDataJSON, authenticatorData, DER signature)`
        pub fn assert(&self, challenge: &[u8], count: u32) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
            self.assert_with(challenge, count, ORIGIN)
        }

        pub fn assert_with(
            &self,
            challenge: &[u8],
            count: u32,
            origin: &str,
        ) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
            let cd = Self::client_data("webauthn.get", challenge, origin);
            let ad = self.auth_data(RP_ID, 0x05, count, false);
            let mut msg = ad.clone();
            msg.extend_from_slice(&sha256(&cd));
            let sig: Signature = self.key.sign(&msg);
            (cd, ad, sig.to_der().as_bytes().to_vec())
        }

        pub fn public_key(&self) -> Vec<u8> {
            self.key
                .verifying_key()
                .to_sec1_point(false)
                .as_bytes()
                .to_vec()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testkit::*;
    use super::*;

    const CH: &[u8] = b"0123456789abcdef0123456789abcdef";

    fn expect(challenge: &[u8]) -> Expect<'_> {
        Expect {
            challenge,
            origin: ORIGIN,
            rp_id: RP_ID,
        }
    }

    #[test]
    fn registration_round_trip() {
        let a = Authenticator::new(7);
        let (cd, att) = a.register(CH);
        let reg = verify_registration(&expect(CH), &cd, &att).unwrap();
        assert_eq!(reg.credential_id, a.credential_id);
        assert_eq!(reg.public_key, a.public_key());
        assert_eq!(reg.sign_count, 0);
    }

    // An RS256 passkey made and used in Chromium 159 with a virtual authenticator.
    /// clientDataJSON of the registration.
    const RSA_CREATED: &str =
        "eyJ0eXBlIjoid2ViYXV0aG4uY3JlYXRlIiwiY2hhbGxlbmdlIjoiTURFeU16UTFOamM0T1dGaVkyUmxaakF4\
        TWpNME5UWTNPRGxoWW1Oa1pXWSIsIm9yaWdpbiI6Imh0dHA6Ly9sb2NhbGhvc3Q6NDg0OCIsImNyb3NzT3Jp\
        Z2luIjpmYWxzZX0";
    /// attestationObject
    const RSA_ATTESTATION: &str =
        "o2NmbXRkbm9uZWdhdHRTdG10oGhhdXRoRGF0YVkBZ0mWDeWIDoxodDQXD2R2YFuP5K65ooYyx5lc87qDHZdj\
        RQAAAAEBAgMEBQYHCAECAwQFBgcIACBZJ8FcThvgO6l4B-\
        uCOLCCAvzBdaFdeEtrH2CZoDy6oaQBAwM5AQAgWQEArEcLml6pMLV2e-\
        whdFwWkpK6GBpXH5ugtswKnwpNFX4C2lff-6jm-\
        XDsvXSieuPiPobr9kq2bEWpnyq7ASowUypPlqZ44fnyiio3K3187dmNq98RHfnmTPJp-\
        ytIxCvHC4WIp7awn9f3gCOnO_X6VhzVLNKmDpVH4p6HSbZAkOlykNccA5_E-\
        IiybMBBikjMqAeFmkU0uh5xOZpyRjlQQFD8lr7q9N5zAKS-xvjhh3HfvUtfpZeO43t-\
        gYyjhh_8_InqDWKhJpgyu18UjHSUSL5avcLvjp99NBS8gPz4xAw_D-\
        8SZ38DoPUmMO7xKpksNKSB2jJhy0vpPE40iDylmSFDAQAB";
    /// clientDataJSON of the sign-in.
    const RSA_ASSERTED: &str =
        "eyJ0eXBlIjoid2ViYXV0aG4uZ2V0IiwiY2hhbGxlbmdlIjoiTURFeU16UTFOamM0T1dGaVkyUmxaakF4TWpN\
        ME5UWTNPRGxoWW1Oa1pXWSIsIm9yaWdpbiI6Imh0dHA6Ly9sb2NhbGhvc3Q6NDg0OCIsImNyb3NzT3JpZ2lu\
        IjpmYWxzZX0";
    /// authenticatorData
    const RSA_AUTH_DATA: &str = "SZYN5YgOjGh0NBcPZHZgW4_krrmihjLHmVzzuoMdl2MFAAAAAg";
    /// signature
    const RSA_SIGNATURE: &str = "JM-sdGHoQ7gkqkOPFtukmE8GSimq_qUtwTsNyfUI2QJjsG7vipyrb9M_qtx22-\
        kdbtmkl3s5PhDj7y9aYV7nyv42AaP24B_0wKuZJe1HWtAicrJwzC9Bhu8LmJzUMHXblT8wkqc3UGyaub_Y-\
        fJBcCsY9gIlDe-VlEGm21VaXc2dZj_G3vFpbmSGMryoNNlxjpZPytRGggBbmCH-\
        _9EmUfbS9VSSnxryP9ZRARdlYZk4bPML9lOKxhmYR0FX_ydfNybnO22oR6ZZetAma4l7c_mm5SWk3TZdj5jk\
        iexEPeb79QWRasYXRcSwHRw0kc60DOO03SraMmr2a95j81hU1w";

    #[test]
    fn a_real_rs256_passkey_registers_and_signs_in() {
        let bytes = |text: &str| b64url_decode(text).unwrap();
        let (cd, att) = (bytes(RSA_CREATED), bytes(RSA_ATTESTATION));
        let reg = verify_registration(&expect(CH), &cd, &att).unwrap();
        assert_eq!(reg.credential_id.len(), 32);
        assert_eq!((reg.public_key[0], reg.public_key.len()), (0x30, 270));
        assert_eq!(reg.sign_count, 1);
        let (cd, ad, sig) = (
            bytes(RSA_ASSERTED),
            bytes(RSA_AUTH_DATA),
            bytes(RSA_SIGNATURE),
        );
        let key = reg.public_key.as_slice();
        let check = |cd: &[u8], ad: &[u8], sig: &[u8], key: &[u8]| {
            verify_assertion(&expect(CH), cd, ad, sig, key, reg.sign_count)
        };
        assert_eq!(check(&cd, &ad, &sig, key), Ok(2));

        let changed = |data: &[u8], at: usize| {
            let mut data = data.to_vec();
            data[at] ^= 1;
            data
        };
        let bad = Err(Error::Signature);
        assert_eq!(check(&cd, &ad, &changed(&sig, 9), key), bad);
        assert_eq!(check(&cd, &changed(&ad, 36), &sig, key), bad);
        assert_eq!(check(&cd, &ad, &sig, &changed(key, 99)), bad);
        assert_eq!(check(&cd, &ad, &sig[1..], key), bad);
        assert_eq!(check(&cd, &ad, &[], key), bad);
        // A signature of one kind says nothing about a key of the other.
        let other = Authenticator::new(9);
        assert_eq!(check(&cd, &ad, &sig, &other.public_key()), bad);
        let (cd, ad, sig) = other.assert(CH, 5);
        assert_eq!(check(&cd, &ad, &sig, key), bad);
    }

    #[test]
    fn weak_and_malformed_rsa_keys_are_refused() {
        let cose = |alg: i64, n: Vec<u8>, e: Vec<u8>| {
            let int = |i: i64| Value::Integer(i.into());
            cose_to_stored(&Value::Map(vec![
                (int(1), int(3)),
                (int(3), int(alg)),
                (int(-1), Value::Bytes(n)),
                (int(-2), Value::Bytes(e)),
            ]))
        };
        let e = || vec![1, 0, 1];
        assert!(cose(-257, vec![0xc1; 256], e()).is_ok());
        assert!(cose(-257, vec![0x41; 384], vec![3]).is_ok());
        for (alg, n, e) in [
            (-7, vec![0xc1; 256], e()),
            // RS1, with SHA-1.
            (-65535, vec![0xc1; 256], e()),
            (-257, vec![0xc1; 128], e()),
            (-257, vec![0x41; 256], e()),
            (-257, vec![0xc1; 1024], e()),
            (-257, [vec![0], vec![0xc1; 256]].concat(), e()),
            (-257, vec![], e()),
            (-257, vec![0xc1; 256], vec![]),
            (-257, vec![0xc1; 256], vec![1]),
            (-257, vec![0xc1; 256], vec![1, 0, 0]),
            (-257, vec![0xc1; 256], vec![0, 1, 1]),
            (-257, vec![0xc1; 256], vec![1; 5]),
        ] {
            let len = n.len();
            assert_eq!(
                cose(alg, n, e.clone()),
                Err(Error::UnsupportedKey),
                "{alg} {len} {e:?}"
            );
        }
    }

    #[test]
    fn registration_negative_cases() {
        let a = Authenticator::new(7);
        let (cd, att) = a.register(CH);
        assert_eq!(
            verify_registration(&expect(b"other-challenge"), &cd, &att),
            Err(Error::Challenge)
        );
        let (cd2, att2) = a.register_with(CH, "https://evil.example", RP_ID, 0x45);
        assert_eq!(
            verify_registration(&expect(CH), &cd2, &att2),
            Err(Error::Origin)
        );
        let (cd3, att3) = a.register_with(CH, ORIGIN, "evil.example", 0x45);
        assert_eq!(
            verify_registration(&expect(CH), &cd3, &att3),
            Err(Error::RpId)
        );
        // No user verification.
        let (cd4, att4) = a.register_with(CH, ORIGIN, RP_ID, 0x41);
        assert_eq!(
            verify_registration(&expect(CH), &cd4, &att4),
            Err(Error::UserVerification)
        );
        // No user presence.
        let (cd5, att5) = a.register_with(CH, ORIGIN, RP_ID, 0x44);
        assert_eq!(
            verify_registration(&expect(CH), &cd5, &att5),
            Err(Error::UserPresence)
        );
        // Garbage.
        assert_eq!(
            verify_registration(&expect(CH), &cd, b"\xff\xff"),
            Err(Error::Cbor)
        );
        assert_eq!(
            verify_registration(&expect(CH), b"{}", &att),
            Err(Error::ClientData)
        );
        // An assertion's clientData type is not accepted for registration.
        let wrong = Authenticator::client_data("webauthn.get", CH, ORIGIN);
        assert_eq!(
            verify_registration(&expect(CH), &wrong, &att),
            Err(Error::Type)
        );
    }

    #[test]
    fn assertion_round_trip_and_counter() {
        let a = Authenticator::new(9);
        let (cd, ad, sig) = a.assert(CH, 5);
        let n = verify_assertion(&expect(CH), &cd, &ad, &sig, &a.public_key(), 4).unwrap();
        assert_eq!(n, 5);
    }

    #[test]
    fn assertion_negative_cases() {
        let a = Authenticator::new(9);
        let pk = a.public_key();
        let (cd, ad, sig) = a.assert(CH, 5);
        assert_eq!(
            verify_assertion(&expect(b"nope"), &cd, &ad, &sig, &pk, 0),
            Err(Error::Challenge)
        );
        let (cd_o, ad_o, sig_o) = a.assert_with(CH, 5, "https://evil.example");
        assert_eq!(
            verify_assertion(&expect(CH), &cd_o, &ad_o, &sig_o, &pk, 0),
            Err(Error::Origin)
        );
        // Signature from a different key.
        let other = Authenticator::new(11);
        assert_eq!(
            verify_assertion(&expect(CH), &cd, &ad, &sig, &other.public_key(), 0),
            Err(Error::Signature)
        );
        // Tampered signature and tampered authenticator data.
        let mut bad = sig.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert_eq!(
            verify_assertion(&expect(CH), &cd, &ad, &bad, &pk, 0),
            Err(Error::Signature)
        );
        let mut ad2 = ad.clone();
        ad2[36] ^= 1;
        assert_eq!(
            verify_assertion(&expect(CH), &cd, &ad2, &sig, &pk, 0),
            Err(Error::Signature)
        );
        assert_eq!(
            verify_assertion(&expect(CH), &cd, &ad, b"junk", &pk, 0),
            Err(Error::Signature)
        );
    }

    #[test]
    fn sign_count_regression_is_rejected() {
        let a = Authenticator::new(9);
        let pk = a.public_key();
        let (cd, ad, sig) = a.assert(CH, 5);
        assert_eq!(
            verify_assertion(&expect(CH), &cd, &ad, &sig, &pk, 5),
            Err(Error::SignCount)
        );
        assert_eq!(
            verify_assertion(&expect(CH), &cd, &ad, &sig, &pk, 9),
            Err(Error::SignCount)
        );
        // Authenticators that never count stay at zero.
        let (cd, ad, sig) = a.assert(CH, 0);
        assert_eq!(verify_assertion(&expect(CH), &cd, &ad, &sig, &pk, 0), Ok(0));
    }

    #[test]
    fn challenge_is_extracted_from_client_data() {
        let cd = Authenticator::client_data("webauthn.get", CH, ORIGIN);
        assert_eq!(challenge_from_client_data(&cd).unwrap(), CH);
        assert_eq!(challenge_from_client_data(b"not json"), None);
    }

    #[test]
    fn ct_eq_behaves() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
    }
}
