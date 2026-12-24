//! Call one official provider, a custom OpenAI-compatible endpoint, or the
//! loopback test origin when configured.
//!
//! The API key is sent only on that request and is not logged. Model IDs are
//! stored with the credential; this module never hardcodes a single live model
//! as the only option.

use super::egress::{
    post_json, EgressError, Feature, LiveDial, Policy, ResolverFor, TestBase, MAX_RESPONSE,
};
use serde_json::Value;
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    OpenAi,
    Anthropic,
    Google,
    Mistral,
    Groq,
    Xai,
    Custom,
}

#[derive(Debug, Clone, Copy)]
pub struct ModelPreset {
    pub id: &'static str,
    pub label: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct ProviderCatalog {
    pub id: &'static str,
    pub label: &'static str,
    pub default_model: &'static str,
    pub models: &'static [ModelPreset],
}

const OPENAI_MODELS: &[ModelPreset] = &[
    ModelPreset {
        id: "gpt-6-luna",
        label: "GPT-6 Luna",
    },
    ModelPreset {
        id: "gpt-6.1-terra",
        label: "GPT-6.1 Terra",
    },
    ModelPreset {
        id: "gpt-6.2-sol",
        label: "GPT-6.2 Sol",
    },
    ModelPreset {
        id: "gpt-6.3-astra",
        label: "GPT-6.3 Astra",
    },
];

const ANTHROPIC_MODELS: &[ModelPreset] = &[
    ModelPreset {
        id: "claude-haiku-5-5",
        label: "Claude Haiku 5.5",
    },
    ModelPreset {
        id: "claude-sonnet-5-5",
        label: "Claude Sonnet 5.5",
    },
    ModelPreset {
        id: "claude-opus-5-5",
        label: "Claude Opus 5.5",
    },
    ModelPreset {
        id: "claude-fable-5-2",
        label: "Claude Fable 5.2",
    },
];

const GOOGLE_MODELS: &[ModelPreset] = &[
    ModelPreset {
        id: "gemini-4-neon",
        label: "Gemini 4 Neon",
    },
    ModelPreset {
        id: "gemini-4-carbon",
        label: "Gemini 4 Carbon",
    },
    ModelPreset {
        id: "gemini-3.8-flash",
        label: "Gemini 3.8 Flash",
    },
];

const MISTRAL_MODELS: &[ModelPreset] = &[
    ModelPreset {
        id: "mistral-small-latest",
        label: "Mistral Small",
    },
    ModelPreset {
        id: "mistral-medium-latest",
        label: "Mistral Medium",
    },
    ModelPreset {
        id: "mistral-large-latest",
        label: "Mistral Large",
    },
];

const GROQ_MODELS: &[ModelPreset] = &[
    ModelPreset {
        id: "llama-3.3-70b-versatile",
        label: "Llama 3.3 70B",
    },
    ModelPreset {
        id: "openai/gpt-oss-20b",
        label: "GPT-OSS 20B",
    },
    ModelPreset {
        id: "openai/gpt-oss-120b",
        label: "GPT-OSS 120B",
    },
];

const XAI_MODELS: &[ModelPreset] = &[ModelPreset {
    id: "grok-4.7",
    label: "Grok 4.7",
}];

pub const CATALOG: &[ProviderCatalog] = &[
    ProviderCatalog {
        id: "openai",
        label: "OpenAI",
        default_model: "gpt-6.1-terra",
        models: OPENAI_MODELS,
    },
    ProviderCatalog {
        id: "anthropic",
        label: "Anthropic",
        default_model: "claude-haiku-5-5",
        models: ANTHROPIC_MODELS,
    },
    ProviderCatalog {
        id: "google",
        label: "Google",
        default_model: "gemini-4-neon",
        models: GOOGLE_MODELS,
    },
    ProviderCatalog {
        id: "mistral",
        label: "Mistral",
        default_model: "mistral-small-latest",
        models: MISTRAL_MODELS,
    },
    ProviderCatalog {
        id: "groq",
        label: "Groq",
        default_model: "llama-3.3-70b-versatile",
        models: GROQ_MODELS,
    },
    ProviderCatalog {
        id: "xai",
        label: "xAI",
        default_model: "grok-4.7",
        models: XAI_MODELS,
    },
    ProviderCatalog {
        id: "custom",
        label: "Custom (OpenAI-compatible)",
        default_model: "llama3.2",
        models: &[],
    },
];

impl Provider {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "openai" => Self::OpenAi,
            "anthropic" => Self::Anthropic,
            "google" => Self::Google,
            "mistral" => Self::Mistral,
            "groq" => Self::Groq,
            "xai" => Self::Xai,
            "custom" => Self::Custom,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::Anthropic => "anthropic",
            Self::Google => "google",
            Self::Mistral => "mistral",
            Self::Groq => "groq",
            Self::Xai => "xai",
            Self::Custom => "custom",
        }
    }

    pub fn default_model(self) -> &'static str {
        CATALOG
            .iter()
            .find(|p| p.id == self.as_str())
            .map(|p| p.default_model)
            .unwrap_or("gpt-6.1-terra")
    }

    fn openai_compatible(self) -> bool {
        matches!(
            self,
            Self::OpenAi | Self::Mistral | Self::Groq | Self::Xai | Self::Custom
        )
    }

    fn official_endpoint(self, model: &str) -> String {
        match self {
            Self::OpenAi => "https://api.openai.com/v1/chat/completions".into(),
            Self::Anthropic => "https://api.anthropic.com/v1/messages".into(),
            Self::Google => format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
            ),
            Self::Mistral => "https://api.mistral.ai/v1/chat/completions".into(),
            Self::Groq => "https://api.groq.com/openai/v1/chat/completions".into(),
            Self::Xai => "https://api.x.ai/v1/chat/completions".into(),
            Self::Custom => String::new(),
        }
    }
}

/// Model IDs go into JSON and, for Google, the URL path. Keep them token-like.
pub fn model_ok(provider: Provider, model: &str) -> bool {
    let b = model.as_bytes();
    if !(1..=128).contains(&b.len()) {
        return false;
    }
    if model.contains("..") || model.starts_with('/') || model.ends_with('/') {
        return false;
    }
    let allowed =
        |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.' | b'/' | b':');
    if !b.iter().copied().all(allowed) {
        return false;
    }
    if provider == Provider::Google {
        return b
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'));
    }
    true
}

/// Turn a user-supplied OpenAI-compatible base into the chat completions URL.
pub fn normalize_base_url(raw: &str) -> Result<String, &'static str> {
    let raw = raw.trim();
    if raw.len() < 8 || raw.len() > 512 {
        return Err("invalid base URL");
    }
    let url = Url::parse(raw).map_err(|_| "invalid base URL")?;
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err("base URL must be http or https");
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("base URL must not contain userinfo");
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err("base URL must not contain a query or fragment");
    }
    let host = url.host_str().ok_or("base URL is missing a host")?;
    if host.is_empty() {
        return Err("base URL is missing a host");
    }
    let port = url
        .port_or_known_default()
        .ok_or("base URL is missing a port")?;
    let host_part = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_owned()
    };
    let default_port = if url.scheme() == "https" { 443 } else { 80 };
    let origin = if port == default_port {
        format!("{}://{host_part}", url.scheme())
    } else {
        format!("{}://{host_part}:{port}", url.scheme())
    };
    let path = url.path().trim_end_matches('/');
    let path = if path.is_empty() || path == "/" {
        "/v1/chat/completions"
    } else if path.ends_with("/chat/completions") {
        path
    } else {
        return Ok(format!("{origin}{path}/chat/completions"));
    };
    Ok(format!("{origin}{path}"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderError {
    RejectedKey,
    RateLimited,
    Failed,
    LocalBlocked,
    NotHttps,
    Host,
    Blocked,
    Timeout,
    Dns,
    Busy,
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl ProviderError {
    pub fn message(self) -> &'static str {
        match self {
            Self::RejectedKey => "The provider rejected your API key.",
            Self::RateLimited => "The provider is rate limiting requests. Try again shortly.",
            Self::Failed => "provider request failed",
            Self::LocalBlocked => {
                "This address is blocked. Start gesso with --allow-local-ai (or GESSO_ALLOW_LOCAL_AI=true) to use a loopback or LAN endpoint. Link-local and cloud metadata addresses stay blocked."
            }
            Self::NotHttps => "The endpoint must use HTTPS, except loopback or LAN when local AI is allowed.",
            Self::Host => "The endpoint host is not allowed.",
            Self::Blocked => "The endpoint address is not allowed.",
            Self::Timeout => "The provider request timed out.",
            Self::Dns => "The provider DNS lookup failed.",
            Self::Busy => super::names::BUSY,
        }
    }

    fn from_egress(err: EgressError, allow_local: bool, custom: bool) -> Self {
        match err {
            EgressError::Status(401 | 403) => {
                tracing::warn!("ai provider rejected the API key");
                Self::RejectedKey
            }
            EgressError::Status(429) => {
                tracing::warn!("ai provider rate limited the request");
                Self::RateLimited
            }
            EgressError::Blocked if custom && !allow_local => Self::LocalBlocked,
            EgressError::Blocked => Self::Blocked,
            EgressError::NotHttps => Self::NotHttps,
            EgressError::Host | EgressError::Port | EgressError::Userinfo => Self::Host,
            EgressError::Timeout => Self::Timeout,
            EgressError::Dns => Self::Dns,
            EgressError::Busy => Self::Busy,
            other => {
                tracing::warn!(error = %other, "ai provider request failed");
                Self::Failed
            }
        }
    }
}

pub struct Call<'a> {
    /// Whose key it is.
    pub person: &'a str,
    pub provider: Provider,
    pub key: &'a str,
    pub model: &'a str,
    pub base_url: Option<&'a str>,
    pub system: &'a str,
    pub user: &'a str,
    pub test_base: Option<&'a TestBase>,
    pub allow_local: bool,
}

pub async fn complete(call: Call<'_>) -> Result<String, ProviderError> {
    let test_mode = call.test_base.is_some();
    let custom = call.provider == Provider::Custom;
    let url = if let Some(base) = call.test_base {
        format!("{}/v1/chat/completions", base.origin.trim_end_matches('/'))
    } else if custom {
        let raw = call.base_url.ok_or(ProviderError::Host)?;
        normalize_base_url(raw).map_err(|_| ProviderError::Host)?
    } else {
        call.provider.official_endpoint(call.model)
    };
    let openai = test_mode || call.provider.openai_compatible();
    let body = if openai {
        openai_body(call.model, call.system, call.user)
    } else if call.provider == Provider::Anthropic {
        serde_json::json!({
            "model": call.model,
            "max_tokens": 4096,
            "system": call.system,
            "messages": [{"role": "user", "content": call.user}],
        })
    } else {
        serde_json::json!({
            "contents": [{"role": "user", "parts": [{"text": format!("{}\n\n{}", call.system, call.user)}]}],
            "generationConfig": {"temperature": 0},
        })
    };
    let bytes = serde_json::to_vec(&body).map_err(|_| ProviderError::Failed)?;
    if bytes.len() > MAX_RESPONSE {
        return Err(ProviderError::Failed);
    }
    let auth = auth_headers(call.provider, call.key, test_mode);
    let header_refs: Vec<(&str, &str)> =
        auth.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let policy = Policy::for_call(call.test_base, custom, call.allow_local);
    let response = post_json(
        &url,
        &header_refs,
        &bytes,
        &policy,
        &ResolverFor::person(Feature::Ai, call.person),
        &LiveDial,
    )
    .await
    .map_err(|err| ProviderError::from_egress(err, call.allow_local, custom))?;
    extract(call.provider, test_mode, &response)
}

/// A short round-trip used by **Test connection**. Any non-empty model text is success.
pub async fn ping(call: Call<'_>) -> Result<(), ProviderError> {
    let text = complete(Call {
        system: "Reply with the single word ok.",
        user: "ping",
        ..call
    })
    .await?;
    if text.is_empty() {
        return Err(ProviderError::Failed);
    }
    Ok(())
}

fn auth_headers(provider: Provider, key: &str, test_mode: bool) -> Vec<(String, String)> {
    if key.is_empty() && !test_mode {
        return Vec::new();
    }
    if test_mode || provider.openai_compatible() {
        if key.is_empty() {
            return Vec::new();
        }
        vec![("Authorization".into(), format!("Bearer {key}"))]
    } else if provider == Provider::Anthropic {
        vec![
            ("x-api-key".into(), key.to_owned()),
            ("anthropic-version".into(), "2023-06-01".into()),
        ]
    } else {
        vec![("x-goog-api-key".into(), key.to_owned())]
    }
}

fn openai_body(model: &str, system: &str, user: &str) -> Value {
    serde_json::json!({
        "model": model,
        "temperature": 0,
        "messages": [
            {"role": "system", "content": system},
            {"role": "user", "content": user},
        ],
    })
}

fn extract(provider: Provider, test_mode: bool, body: &[u8]) -> Result<String, ProviderError> {
    let value: Value = serde_json::from_slice(body).map_err(|_| ProviderError::Failed)?;
    let text = if test_mode || provider.openai_compatible() {
        value["choices"][0]["message"]["content"].as_str()
    } else if provider == Provider::Anthropic {
        value["content"][0]["text"].as_str()
    } else {
        value["candidates"][0]["content"]["parts"][0]["text"].as_str()
    };
    let text = text
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(ProviderError::Failed)?;
    if text.len() > MAX_RESPONSE {
        return Err(ProviderError::Failed);
    }
    Ok(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::super::egress::{parse_test_base, EgressError, Policy};
    use super::*;
    use std::time::Duration;

    #[test]
    fn classifies_auth_and_rate_limit_statuses() {
        assert_eq!(
            ProviderError::from_egress(EgressError::Status(401), false, false),
            ProviderError::RejectedKey
        );
        assert_eq!(
            ProviderError::from_egress(EgressError::Status(403), false, false),
            ProviderError::RejectedKey
        );
        assert_eq!(
            ProviderError::from_egress(EgressError::Status(429), false, false),
            ProviderError::RateLimited
        );
        assert_eq!(
            ProviderError::from_egress(EgressError::Status(500), false, false),
            ProviderError::Failed
        );
        assert_eq!(
            ProviderError::from_egress(EgressError::Timeout, false, false),
            ProviderError::Timeout
        );
        assert_eq!(
            ProviderError::from_egress(EgressError::Blocked, false, true),
            ProviderError::LocalBlocked
        );
        assert_eq!(
            ProviderError::from_egress(EgressError::Blocked, true, true),
            ProviderError::Blocked
        );
    }

    #[test]
    fn defaults_are_current_catalog_ids() {
        assert_eq!(Provider::OpenAi.default_model(), "gpt-6.1-terra");
        assert_eq!(Provider::Anthropic.default_model(), "claude-haiku-5-5");
        assert_eq!(Provider::Google.default_model(), "gemini-4-neon");
        assert_eq!(Provider::Xai.default_model(), "grok-4.7");
        assert!(Provider::parse("custom") == Some(Provider::Custom));
        assert!(model_ok(Provider::OpenAi, "gpt-6.1-terra"));
        assert!(model_ok(Provider::Groq, "openai/gpt-oss-20b"));
        assert!(!model_ok(Provider::Google, "gemini-4-neon/../x"));
        assert!(!model_ok(Provider::Google, "gemini/4"));
        assert!(!model_ok(Provider::OpenAi, "has space"));
        assert!(!model_ok(Provider::OpenAi, ""));
    }

    #[test]
    fn custom_base_url_normalizes_openai_paths() {
        assert_eq!(
            normalize_base_url("http://127.0.0.1:11434").unwrap(),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert_eq!(
            normalize_base_url("http://127.0.0.1:11434/v1").unwrap(),
            "http://127.0.0.1:11434/v1/chat/completions"
        );
        assert_eq!(
            normalize_base_url("https://openrouter.ai/api/v1").unwrap(),
            "https://openrouter.ai/api/v1/chat/completions"
        );
        assert_eq!(
            normalize_base_url("https://openrouter.ai/api/v1/chat/completions").unwrap(),
            "https://openrouter.ai/api/v1/chat/completions"
        );
        assert!(normalize_base_url("https://user:pass@evil.example/v1").is_err());
        assert!(normalize_base_url("file:///tmp/x").is_err());
        assert!(normalize_base_url("https://openrouter.ai/v1?x=1").is_err());
    }

    #[tokio::test]
    async fn mock_provider_returns_model_text() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 8192];
            let mut got = Vec::new();
            loop {
                let n = tokio::time::timeout(
                    Duration::from_secs(2),
                    tokio::io::AsyncReadExt::read(&mut sock, &mut buf),
                )
                .await
                .unwrap()
                .unwrap();
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
                if got.windows(4).any(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&got);
                    if let Some(len) = head
                        .lines()
                        .find_map(|l| l.strip_prefix("Content-Length:"))
                        .and_then(|n| n.trim().parse::<usize>().ok())
                    {
                        let header_end = got.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
                        if got.len() >= header_end + len {
                            break;
                        }
                    }
                }
            }
            let seen = String::from_utf8_lossy(&got);
            assert!(seen.contains("Bearer gesso-test-key-1234"));
            assert!(seen.contains("Make it quiet"));
            assert!(seen.contains("gpt-6.1-terra"));
            assert!(!seen.contains("super-secret-value"));
            let body = r#"{"choices":[{"message":{"content":"[{\"op\":\"set\",\"id\":\"heading1\",\"prop\":\"text\",\"value\":\"Hi\"}]"}}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = tokio::io::AsyncWriteExt::write_all(&mut sock, resp.as_bytes()).await;
        });
        let base = parse_test_base(&format!("http://127.0.0.1:{port}")).unwrap();
        let text = complete(Call {
            person: "ed",
            provider: Provider::OpenAi,
            key: "gesso-test-key-1234",
            model: "gpt-6.1-terra",
            base_url: None,
            system: "system",
            user: "Make it quiet",
            test_base: Some(&base),
            allow_local: false,
        })
        .await
        .unwrap();
        assert!(text.contains("\"op\":\"set\""));
        let _ = Policy::for_base(Some(&base));
    }
}
