//! What is asked of the provider: its description, its keys, and the tokens
//! for a code. Every address goes through the checks for outbound requests.

use super::token::{any_supported, Keys};
use crate::ai::egress::{
    custom_ip_allowed, Dest, Dial, EgressError, Feature, HttpReply, LiveDial, Resolve, ResolverFor,
};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::net::IpAddr;
use std::time::Duration;
use url::form_urlencoded::{byte_serialize, Serializer};
use url::Url;
use zeroize::Zeroizing;

/// For one request, connecting included.
const PATIENCE: Duration = Duration::from_secs(8);
const MAX_URL: usize = 1024;

/// Why the provider could not be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::auth) enum Problem {
    /// Not an address that may be asked.
    Address,
    /// A network address only reachable from this computer or its network.
    Local,
    Unreachable,
    Timeout,
    /// Nobody asked the provider: this site was looking up too many names.
    Busy,
    Status(u16),
    /// Not the kind of answer the standard describes.
    Answer,
    /// The description belongs to another issuer.
    Issuer,
    /// It cannot do what is needed here.
    Unsupported,
    /// The provider refused the client id or its secret.
    Client,
    /// The provider refused the code.
    Code,
}

impl Problem {
    /// For the audit log.
    pub(in crate::auth) fn as_str(self) -> &'static str {
        match self {
            Self::Address | Self::Local => "provider address not allowed",
            Self::Unreachable => "provider not reachable",
            Self::Timeout => "provider did not answer in time",
            Self::Busy => "provider not asked, too many names being looked up",
            Self::Status(_) | Self::Answer => "provider answered something else",
            Self::Issuer => "provider description of another issuer",
            Self::Unsupported => "provider lacks what is needed",
            Self::Client => "provider refused the client id or secret",
            Self::Code => "provider refused the code",
        }
    }

    /// For the person who sets it up.
    pub(in crate::auth) fn message(self) -> &'static str {
        match self {
            Self::Address => "Enter the issuer as an address that starts with https://.",
            Self::Local => {
                "This address is on a private network. Start Gesso with --allow-local-sso to use it."
            }
            Self::Unreachable => "Nothing answered at this address. Check it and try again.",
            Self::Timeout => "The provider took too long to answer. Try again.",
            Self::Busy => crate::ai::names::BUSY,
            Self::Status(_) | Self::Answer => {
                "There is no OpenID Connect description at this address. Check the issuer."
            }
            Self::Issuer => {
                "The provider calls itself by another address. Copy the issuer from its settings, exactly as it is there."
            }
            Self::Unsupported => {
                "This provider does not support the authorization code flow with PKCE (S256) and signed ID tokens."
            }
            Self::Client => "The provider refused the client ID or the secret.",
            Self::Code => "The provider refused the sign-in.",
        }
    }
}

impl From<EgressError> for Problem {
    fn from(error: EgressError) -> Self {
        match error {
            EgressError::Timeout => Self::Timeout,
            EgressError::TooLarge => Self::Answer,
            EgressError::Busy => Self::Busy,
            _ => Self::Unreachable,
        }
    }
}

/// What is known about the provider, kept in the database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::auth) struct Metadata {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub jwks_uri: String,
    pub userinfo_endpoint: Option<String>,
    /// The answer names its issuer, so its absence is suspicious.
    pub names_issuer: bool,
    /// The secret goes into the body, not into a header.
    pub secret_in_body: bool,
}

/// Why another installation could not be read.
pub(crate) enum Elsewhere {
    /// A network address only reachable from this computer or its network.
    Local,
    Silent,
    Late,
    /// Too many names were being looked up here.
    Busy,
    /// It does not accept the key.
    Refused,
    /// Something else answered.
    Other,
}

/// Read one address of another installation, under the rules for providers.
pub(crate) async fn read_elsewhere(
    url: &str,
    names: &ResolverFor,
    allow_local: bool,
    authorization: &str,
) -> Result<Vec<u8>, Elsewhere> {
    get_json(url, names, allow_local, Some(authorization))
        .await
        .map_err(|problem| match problem {
            Problem::Local => Elsewhere::Local,
            Problem::Address | Problem::Unreachable => Elsewhere::Silent,
            Problem::Timeout => Elsewhere::Late,
            Problem::Busy => Elsewhere::Busy,
            Problem::Status(401 | 403) => Elsewhere::Refused,
            _ => Elsewhere::Other,
        })
}

/// Plain `http` is for a provider on this computer only.
fn check(raw: &str, allow_local: bool) -> Result<Url, Problem> {
    let url = Url::parse(raw).map_err(|_| Problem::Address)?;
    let host = url.host_str().unwrap_or_default();
    // The one name that is as good as a number: [`resolve`] never asks for it.
    let loopback = host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    let scheme = url.scheme() == "https" || (url.scheme() == "http" && allow_local && loopback);
    if raw.len() > MAX_URL
        || !scheme
        || host.is_empty()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err(Problem::Address);
    }
    Ok(url)
}

async fn resolve(url: &Url, names: &ResolverFor, allow_local: bool) -> Result<Dest, Problem> {
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
    let port = url.port_or_known_default().ok_or(Problem::Address)?;
    let ips = match host.parse::<IpAddr>() {
        Ok(ip) => vec![ip],
        // This computer, whatever a name server says.
        Err(_) if host == "localhost" => vec![IpAddr::from([127, 0, 0, 1])],
        Err(_) => names.lookup(host, port).await?,
    };
    // The address that was checked is the one that is connected to.
    let ip = *ips.first().ok_or(Problem::Unreachable)?;
    if ips.iter().any(|ip| !custom_ip_allowed(*ip, allow_local)) {
        let private = ips.iter().all(|ip| custom_ip_allowed(*ip, true));
        return Err(if private {
            Problem::Local
        } else {
            Problem::Address
        });
    }
    Ok(Dest {
        host: host.to_owned(),
        ip,
        port,
        tls: url.scheme() == "https",
    })
}

/// One request. Redirects are not followed: no endpoint of a provider needs
/// them, and the secret must not travel on.
async fn send(
    raw: &str,
    names: &ResolverFor,
    allow_local: bool,
    authorization: Option<&str>,
    form: Option<&str>,
) -> Result<HttpReply, Problem> {
    let url = check(raw, allow_local)?;
    let mut target = url.path().to_owned();
    if let Some(query) = url.query() {
        target = format!("{target}?{query}");
    }
    let host = url.host_str().unwrap_or_default();
    let port = url.port().map_or(String::new(), |port| format!(":{port}"));
    let method = if form.is_some() { "POST" } else { "GET" };
    let mut request = Zeroizing::new(format!(
        "{method} {target} HTTP/1.1\r\nHost: {host}{port}\r\nAccept: application/json\r\n\
         Accept-Encoding: identity\r\nUser-Agent: GessoCMS\r\nConnection: close\r\n"
    ));
    if let Some(value) = authorization {
        if value.bytes().any(|b| b.is_ascii_control()) {
            return Err(Problem::Answer);
        }
        request.push_str(&format!("Authorization: {value}\r\n"));
    }
    let body = form.unwrap_or_default();
    if form.is_some() {
        request.push_str(&format!(
            "Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n",
            body.len()
        ));
    }
    request.push_str("\r\n");
    request.push_str(body);
    let exchange = async {
        let dest = resolve(&url, names, allow_local).await?;
        Ok(LiveDial.exchange(&dest, request.as_bytes()).await?)
    };
    tokio::time::timeout(PATIENCE, exchange)
        .await
        .map_err(|_| Problem::Timeout)?
}

async fn get_json(
    url: &str,
    names: &ResolverFor,
    allow_local: bool,
    authorization: Option<&str>,
) -> Result<Vec<u8>, Problem> {
    let reply = send(url, names, allow_local, authorization, None).await?;
    if reply.status != 200 {
        return Err(Problem::Status(reply.status));
    }
    Ok(reply.body)
}

/// Read the provider's description. `issuer` is what `owner` typed, or a saved
/// one when nobody waits for it by name.
pub(in crate::auth) async fn discover(
    issuer: &str,
    owner: Option<&str>,
    allow_local: bool,
) -> Result<Metadata, Problem> {
    let typed = check(issuer, allow_local)?;
    if typed.query().is_some() {
        return Err(Problem::Address);
    }
    let base = issuer.trim_end_matches('/');
    let url = format!("{base}/.well-known/openid-configuration");
    let names = match owner {
        Some(owner) => ResolverFor::person(Feature::SignIn, owner),
        None => saved(),
    };
    let body = get_json(&url, &names, allow_local, None).await?;
    describe(base, &body, allow_local)
}

fn describe(base: &str, body: &[u8], allow_local: bool) -> Result<Metadata, Problem> {
    let doc: Map<String, Value> = serde_json::from_slice(body).map_err(|_| Problem::Answer)?;
    let text = |name: &str| doc.get(name).and_then(Value::as_str);
    let own = text("issuer").ok_or(Problem::Answer)?;
    // Some end theirs with a slash and some do not. The provider's spelling
    // is the one its tokens carry, and the one they are compared with.
    if own != base && own.strip_suffix('/') != Some(base) {
        return Err(Problem::Issuer);
    }
    let endpoint = |name: &str| -> Result<String, Problem> {
        let raw = text(name).ok_or(Problem::Answer)?;
        check(raw, allow_local).map_err(|_| Problem::Answer)?;
        Ok(raw.to_owned())
    };
    // `true` when the list is there and does not hold any of `wanted`.
    let list = |name: &str| doc.get(name).and_then(Value::as_array);
    let lacks = |name: &str, wanted: &str| {
        list(name).is_some_and(|all| all.iter().all(|v| v.as_str() != Some(wanted)))
    };
    let unsigned = list("id_token_signing_alg_values_supported")
        .is_some_and(|all| !any_supported(all.iter().filter_map(Value::as_str)));
    if lacks("response_types_supported", "code")
        || lacks("code_challenge_methods_supported", "S256")
        || unsigned
    {
        return Err(Problem::Unsupported);
    }
    let auth = "token_endpoint_auth_methods_supported";
    Ok(Metadata {
        issuer: own.to_owned(),
        authorization_endpoint: endpoint("authorization_endpoint")?,
        token_endpoint: endpoint("token_endpoint")?,
        jwks_uri: endpoint("jwks_uri")?,
        userinfo_endpoint: endpoint("userinfo_endpoint").ok(),
        names_issuer: doc.get("authorization_response_iss_parameter_supported")
            == Some(&Value::Bool(true)),
        secret_in_body: lacks(auth, "client_secret_basic") && !lacks(auth, "client_secret_post"),
    })
}

/// For the hosts of the provider that is set up.
fn saved() -> ResolverFor {
    ResolverFor::feature(Feature::SignIn)
}

/// The keys the provider signs with right now.
pub(in crate::auth) async fn keys(meta: &Metadata, allow_local: bool) -> Result<Keys, Problem> {
    let body = get_json(&meta.jwks_uri, &saved(), allow_local, None).await?;
    Keys::parse(&body).ok_or(Problem::Answer)
}

/// One question for the tokens that go with a code.
pub(in crate::auth) struct Redeem<'a> {
    pub client_id: &'a str,
    pub secret: Option<&'a str>,
    pub code: &'a str,
    pub verifier: &'a str,
    pub redirect_uri: &'a str,
}

pub(in crate::auth) struct Tokens {
    pub id_token: String,
    pub access_token: Option<Zeroizing<String>>,
}

type Request = (Option<Zeroizing<String>>, Zeroizing<String>);

/// The `Authorization` header, if the secret goes there, and the form.
fn question(meta: &Metadata, ask: &Redeem<'_>) -> Request {
    let mut form = Serializer::new(String::new());
    form.append_pair("grant_type", "authorization_code")
        .append_pair("code", ask.code)
        .append_pair("redirect_uri", ask.redirect_uri)
        .append_pair("code_verifier", ask.verifier);
    let header = match ask.secret {
        Some(secret) if !meta.secret_in_body => {
            let quote = |v: &str| byte_serialize(v.as_bytes()).collect::<String>();
            let pair = Zeroizing::new(format!("{}:{}", quote(ask.client_id), quote(secret)));
            Some(Zeroizing::new(format!(
                "Basic {}",
                STANDARD.encode(pair.as_bytes())
            )))
        }
        Some(secret) => {
            form.append_pair("client_id", ask.client_id)
                .append_pair("client_secret", secret);
            None
        }
        None => {
            form.append_pair("client_id", ask.client_id);
            None
        }
    };
    (header, Zeroizing::new(form.finish()))
}

pub(in crate::auth) async fn redeem(
    meta: &Metadata,
    ask: &Redeem<'_>,
    allow_local: bool,
) -> Result<Tokens, Problem> {
    let (header, form) = question(meta, ask);
    let header = header.as_ref().map(|h| h.as_str());
    let to = &meta.token_endpoint;
    let reply = send(to, &saved(), allow_local, header, Some(&form)).await?;
    let body: Map<String, Value> =
        serde_json::from_slice(&reply.body).map_err(|_| match reply.status {
            200 => Problem::Answer,
            status => Problem::Status(status),
        })?;
    let text = |name: &str| body.get(name).and_then(Value::as_str);
    if reply.status != 200 {
        return Err(match text("error") {
            Some("invalid_client" | "unauthorized_client") => Problem::Client,
            Some("invalid_grant") => Problem::Code,
            _ => Problem::Status(reply.status),
        });
    }
    Ok(Tokens {
        id_token: text("id_token").ok_or(Problem::Answer)?.to_owned(),
        access_token: text("access_token").map(|t| Zeroizing::new(t.to_owned())),
    })
}

/// More about the person than the token says. Only counts when it is about
/// the same one.
pub(in crate::auth) async fn userinfo(
    url: &str,
    access_token: &str,
    subject: &str,
    allow_local: bool,
) -> Result<Map<String, Value>, Problem> {
    let header = Zeroizing::new(format!("Bearer {access_token}"));
    let body = get_json(url, &saved(), allow_local, Some(&header)).await?;
    let claims: Map<String, Value> = serde_json::from_slice(&body).map_err(|_| Problem::Answer)?;
    if claims.get("sub").and_then(Value::as_str) != Some(subject) {
        return Err(Problem::Answer);
    }
    Ok(claims)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn doc() -> Value {
        json!({
            "issuer": "https://id.test",
            "authorization_endpoint": "https://id.test/authorize",
            "token_endpoint": "https://id.test/token",
            "jwks_uri": "https://keys.test/jwks",
        })
    }

    fn read(change: impl Fn(&mut Value)) -> Result<Metadata, Problem> {
        let mut doc = doc();
        change(&mut doc);
        describe("https://id.test", doc.to_string().as_bytes(), false)
    }

    #[test]
    fn a_description_has_to_be_the_issuers_own() {
        let meta = read(|_| {}).unwrap();
        assert_eq!(meta.issuer, "https://id.test");
        assert!(!meta.secret_in_body && !meta.names_issuer && meta.userinfo_endpoint.is_none());
        // Auth0 ends its issuer with a slash, and so do its tokens.
        let slash = read(|d| d["issuer"] = json!("https://id.test/")).unwrap();
        assert_eq!(slash.issuer, "https://id.test/");
        for other in [
            "https://evil.test",
            "https://id.test.evil.test",
            "http://id.test",
        ] {
            let got = read(|d| d["issuer"] = json!(other));
            assert_eq!(got, Err(Problem::Issuer), "{other}");
        }
    }

    #[test]
    fn a_provider_that_cannot_do_it_is_refused_when_it_is_set_up() {
        for (field, value) in [
            ("response_types_supported", json!(["id_token"])),
            ("code_challenge_methods_supported", json!(["plain"])),
            (
                "id_token_signing_alg_values_supported",
                json!(["HS256", "none"]),
            ),
        ] {
            assert_eq!(
                read(|d| d[field] = value.clone()),
                Err(Problem::Unsupported)
            );
        }
        for field in ["token_endpoint", "authorization_endpoint", "jwks_uri"] {
            for bad in [
                "http://id.test/x",
                "javascript:alert(1)",
                "file:///etc/passwd",
            ] {
                assert_eq!(read(|d| d[field] = json!(bad)), Err(Problem::Answer));
            }
        }
    }

    #[test]
    fn the_secret_goes_where_the_provider_wants_it() {
        let methods = |list: Value| {
            read(|d| d["token_endpoint_auth_methods_supported"] = list.clone())
                .unwrap()
                .secret_in_body
        };
        assert!(!methods(json!([
            "client_secret_post",
            "client_secret_basic"
        ])));
        assert!(methods(json!(["client_secret_post"])));
        assert!(!methods(json!(["private_key_jwt"])));
    }

    #[test]
    fn addresses_that_may_not_be_asked() {
        for bad in [
            "http://id.test",
            "http://127.0.0.1:1",
            "ftp://id.test",
            "https://u:p@id.test",
            "https://id.test/#x",
            "id.test",
            "",
        ] {
            assert_eq!(check(bad, false).err(), Some(Problem::Address), "{bad}");
        }
        assert!(check("http://127.0.0.1:1", true).is_ok());
        assert!(check("http://[::1]:1", true).is_ok());
        assert!(check("http://10.0.0.1", true).is_err(), "not in the clear");
        for name in ["http://id.test:1", "http://localhost.id.test:1"] {
            assert!(check(name, true).is_err(), "a name can lead anywhere");
        }
    }

    /// Two installations on one computer. Their own addresses begin with
    /// `localhost`, which no name server may lead somewhere else.
    #[tokio::test]
    async fn localhost_is_this_computer_and_is_not_looked_up() {
        assert!(
            check("http://localhost:1", false).is_err(),
            "only when allowed"
        );
        let url = check("http://localhost:1", true).unwrap();
        let elsewhere = ResolverFor::feature(Feature::SignIn);
        let to = resolve(&url, &elsewhere, true).await.ok().unwrap();
        assert_eq!(to.ip, IpAddr::from([127, 0, 0, 1]));
    }

    #[tokio::test]
    async fn private_networks_need_the_flag_and_metadata_stays_closed() {
        let to = async |raw: &str, local| {
            let url = Url::parse(raw).unwrap();
            resolve(&url, &saved(), local).await.err()
        };
        assert_eq!(to("https://10.0.0.5", false).await, Some(Problem::Local));
        assert_eq!(to("https://127.0.0.1", false).await, Some(Problem::Local));
        assert_eq!(to("https://10.0.0.5", true).await, None);
        for local in [false, true] {
            assert_eq!(
                to("https://169.254.169.254", local).await,
                Some(Problem::Address)
            );
        }
    }
}
