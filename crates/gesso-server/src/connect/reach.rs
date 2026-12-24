//! Whether the address for apps answers, as far as this computer can tell.
//!
//! The check asks the site's own address once, when somebody opens the screen
//! or presses the button. It leaves this computer only when the address does.

use super::oauth;
use crate::ai::egress::{is_blocked_ip, EgressError, Feature, LiveDial, Resolve, ResolverFor};
use crate::deploy::http::{send_with, HostPolicy, HttpError};
use crate::http::{is_loopback_host, origin_host, AppState};
use crate::webhooks::ssrf::SsrfError;
use serde::Serialize;
use std::time::Duration;
use url::Url;

const TIMEOUT: Duration = Duration::from_secs(8);

/// The words for each are in the editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Reach {
    /// This site answered at its own address.
    Ok,
    /// The address is one of this computer only.
    Computer,
    /// The address is one of this home or office only.
    Network,
    /// Apps on the web only accept https.
    NotHttps,
    /// The name has no address.
    Dns,
    /// The certificate is not accepted.
    Tls,
    /// Nothing answered in time.
    Silent,
    /// Something else answered.
    Other,
}

/// What the address itself tells, without asking anybody.
fn by_address(origin: &str) -> Option<Reach> {
    let host = origin_host(origin)?;
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if is_loopback_host(host) || bare.ends_with(".localhost") {
        return Some(Reach::Computer);
    }
    let private = bare.parse().is_ok_and(is_blocked_ip)
        || !bare.contains(['.', ':'])
        || [".local", ".lan", ".internal", ".home.arpa"]
            .iter()
            .any(|end| bare.to_ascii_lowercase().ends_with(end));
    if private {
        return Some(Reach::Network);
    }
    (!origin.starts_with("https://")).then_some(Reach::NotHttps)
}

pub(super) async fn check(state: &AppState) -> Reach {
    if let Some(known) = by_address(&state.origin) {
        return known;
    }
    let Ok(url) = Url::parse(&state.origin) else {
        return Reach::Dns;
    };
    let (host, port) = (
        url.host_str().unwrap_or_default().to_owned(),
        url.port_or_known_default().unwrap_or(443),
    );
    let resolver = ResolverFor::feature(Feature::Reach);
    match resolver.lookup(&host, port).await {
        Err(EgressError::Timeout) => return Reach::Silent,
        Err(_) => return Reach::Dns,
        Ok(ips) if ips.iter().any(|ip| is_blocked_ip(*ip)) => return Reach::Network,
        Ok(_) => {}
    }
    let asked = format!("{}/.well-known/oauth-protected-resource/mcp", state.origin);
    let reply = send_with(
        &asked,
        "GET",
        &[("Accept", "application/json")],
        b"",
        HostPolicy::Open,
        false,
        &resolver,
        &LiveDial,
    );
    judge(state, tokio::time::timeout(TIMEOUT, reply).await.ok())
}

fn judge(
    state: &AppState,
    reply: Option<Result<crate::ai::egress::HttpReply, HttpError>>,
) -> Reach {
    match reply {
        Some(Ok(reply)) if reply.status == 200 && oauth::is_ours(state, &reply.body) => Reach::Ok,
        Some(Ok(_)) => Reach::Other,
        Some(Err(HttpError::Egress(EgressError::Tls))) => Reach::Tls,
        Some(Err(HttpError::Egress(EgressError::TooLarge))) => Reach::Other,
        Some(Err(HttpError::Ssrf(SsrfError::Dns))) => Reach::Dns,
        Some(Err(HttpError::Ssrf(SsrfError::Blocked))) => Reach::Network,
        _ => Reach::Silent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::egress::HttpReply;
    use crate::testkit::App;

    #[test]
    fn an_address_that_only_works_here_is_told_without_asking() {
        for (origin, reach) in [
            ("http://localhost:4848", Some(Reach::Computer)),
            ("http://127.0.0.1:4848", Some(Reach::Computer)),
            ("http://[::1]:4848", Some(Reach::Computer)),
            ("https://studio.localhost", Some(Reach::Computer)),
            ("https://192.168.1.20", Some(Reach::Network)),
            ("https://nas.local", Some(Reach::Network)),
            ("https://nas", Some(Reach::Network)),
            ("http://cms.studio.test", Some(Reach::NotHttps)),
            ("https://cms.studio.test", None),
        ] {
            assert_eq!(by_address(origin), reach, "{origin}");
        }
    }

    #[tokio::test]
    async fn each_answer_has_its_reason() {
        let app = App::with(|config| config.origin = "https://cms.studio.test".into()).await;
        let reply = |status, body: &str| {
            Some(Ok(HttpReply {
                status,
                headers: Vec::new(),
                body: body.as_bytes().to_vec(),
            }))
        };
        let ours = r#"{"resource":"https://cms.studio.test/mcp"}"#;
        let failed = |error| Some(Err(HttpError::Egress(error)));
        for (reply, reach) in [
            (reply(200, ours), Reach::Ok),
            (reply(200, "<html>Welcome</html>"), Reach::Other),
            (
                reply(200, r#"{"resource":"https://other.test/mcp"}"#),
                Reach::Other,
            ),
            (reply(403, ours), Reach::Other),
            (failed(EgressError::Tls), Reach::Tls),
            (failed(EgressError::Io), Reach::Silent),
            (None, Reach::Silent),
            (
                Some(Err(HttpError::Ssrf(SsrfError::Blocked))),
                Reach::Network,
            ),
        ] {
            assert_eq!(judge(&app.state, reply), reach);
        }
    }
}
