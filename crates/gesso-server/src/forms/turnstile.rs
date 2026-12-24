//! Cloudflare Turnstile siteverify.

use crate::ai::egress::{self, Feature, LiveDial, Policy, ResolverFor};

const VERIFY_URL: &str = "https://challenges.cloudflare.com/turnstile/v0/siteverify";
pub(crate) const HOSTS: &[&str] = &["challenges.cloudflare.com"];

pub async fn verify(secret: &str, token: &str, remote_ip: Option<&str>) -> Result<bool, String> {
    if secret.is_empty() || token.is_empty() {
        return Ok(false);
    }
    if secret.bytes().any(|b| b == b'\r' || b == b'\n')
        || token.bytes().any(|b| b == b'\r' || b == b'\n')
    {
        return Ok(false);
    }
    let body = {
        let mut form = url::form_urlencoded::Serializer::new(String::new());
        form.append_pair("secret", secret);
        form.append_pair("response", token);
        if let Some(ip) = remote_ip.filter(|ip| !ip.is_empty()) {
            form.append_pair("remoteip", ip);
        }
        form.finish().into_bytes()
    };
    let reply = egress::post(
        VERIFY_URL,
        "application/x-www-form-urlencoded",
        &[],
        &body,
        &Policy::Allowlist(HOSTS),
        &ResolverFor::feature(Feature::Turnstile),
        &LiveDial,
    )
    .await
    .map_err(|err| err.to_string())?;
    Ok(success_from_body(std::str::from_utf8(&reply).unwrap_or("")))
}

pub fn success_from_body(body: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|value| value.get("success")?.as_bool())
        == Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_siteverify_success_flag() {
        assert!(success_from_body(r#"{"success":true}"#));
        assert!(!success_from_body(r#"{"success":false}"#));
        assert!(!success_from_body("not json"));
        assert!(!success_from_body("{}"));
    }
}
