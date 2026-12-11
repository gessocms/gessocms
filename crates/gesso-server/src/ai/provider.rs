//! Call one official provider, or the loopback test origin when configured.
//! The API key is sent only on that request and is not logged.

use super::egress::{
    post_json, EgressError, LiveDial, Policy, SystemResolver, TestBase, MAX_RESPONSE,
};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    OpenAi,
    Anthropic,
    Google,
    Mistral,
    Groq,
    Xai,
}

impl Provider {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "openai" => Self::OpenAi,
            "anthropic" => Self::Anthropic,
            "google" => Self::Google,
            "mistral" => Self::Mistral,
            "groq" => Self::Groq,
            "xai" => Self::Xai,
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
        }
    }

    fn endpoint(self) -> &'static str {
        match self {
            Self::OpenAi => "https://api.openai.com/v1/chat/completions",
            Self::Anthropic => "https://api.anthropic.com/v1/messages",
            Self::Google => "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.0-flash:generateContent",
            Self::Mistral => "https://api.mistral.ai/v1/chat/completions",
            Self::Groq => "https://api.groq.com/openai/v1/chat/completions",
            Self::Xai => "https://api.x.ai/v1/chat/completions",
        }
    }

    fn model(self) -> &'static str {
        match self {
            Self::OpenAi => "gpt-4o-mini",
            Self::Anthropic => "claude-3-5-haiku-latest",
            Self::Google => "gemini-2.0-flash",
            Self::Mistral => "mistral-small-latest",
            Self::Groq => "llama-3.3-70b-versatile",
            Self::Xai => "grok-3-mini",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderError {
    RejectedKey,
    RateLimited,
    Failed,
}

impl std::fmt::Display for ProviderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::RejectedKey => "provider rejected the API key",
            Self::RateLimited => "provider rate limited the request",
            Self::Failed => "provider request failed",
        })
    }
}

impl From<EgressError> for ProviderError {
    fn from(err: EgressError) -> Self {
        match err {
            EgressError::Status(401 | 403) => {
                tracing::warn!("ai provider rejected the API key");
                Self::RejectedKey
            }
            EgressError::Status(429) => {
                tracing::warn!("ai provider rate limited the request");
                Self::RateLimited
            }
            other => {
                tracing::warn!(error = %other, "ai provider request failed");
                Self::Failed
            }
        }
    }
}

pub async fn complete(
    provider: Provider,
    key: &str,
    system: &str,
    user: &str,
    base: Option<&TestBase>,
) -> Result<String, ProviderError> {
    let test_mode = base.is_some();
    let url = match base {
        Some(base) => format!("{}/v1/chat/completions", base.origin.trim_end_matches('/')),
        None => provider.endpoint().to_owned(),
    };
    let body = if test_mode
        || matches!(
            provider,
            Provider::OpenAi | Provider::Mistral | Provider::Groq | Provider::Xai
        ) {
        openai_body(provider.model(), system, user)
    } else if provider == Provider::Anthropic {
        serde_json::json!({
            "model": provider.model(),
            "max_tokens": 4096,
            "system": system,
            "messages": [{"role": "user", "content": user}],
        })
    } else {
        serde_json::json!({
            "contents": [{"role": "user", "parts": [{"text": format!("{system}\n\n{user}")}]}],
            "generationConfig": {"temperature": 0},
        })
    };
    let bytes = serde_json::to_vec(&body).map_err(|_| ProviderError::Failed)?;
    if bytes.len() > MAX_RESPONSE {
        return Err(ProviderError::Failed);
    }
    let auth = auth_headers(provider, key, test_mode);
    let header_refs: Vec<(&str, &str)> =
        auth.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let policy = Policy::for_base(base);
    let response = post_json(
        &url,
        &header_refs,
        &bytes,
        &policy,
        &SystemResolver,
        &LiveDial,
    )
    .await?;
    extract(provider, test_mode, &response)
}

fn auth_headers(provider: Provider, key: &str, test_mode: bool) -> Vec<(String, String)> {
    if test_mode
        || matches!(
            provider,
            Provider::OpenAi | Provider::Mistral | Provider::Groq | Provider::Xai
        )
    {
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
    let text = if test_mode
        || matches!(
            provider,
            Provider::OpenAi | Provider::Mistral | Provider::Groq | Provider::Xai
        ) {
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
            ProviderError::from(EgressError::Status(401)),
            ProviderError::RejectedKey
        );
        assert_eq!(
            ProviderError::from(EgressError::Status(403)),
            ProviderError::RejectedKey
        );
        assert_eq!(
            ProviderError::from(EgressError::Status(429)),
            ProviderError::RateLimited
        );
        assert_eq!(
            ProviderError::from(EgressError::Status(500)),
            ProviderError::Failed
        );
        assert_eq!(
            ProviderError::from(EgressError::Timeout),
            ProviderError::Failed
        );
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
            assert!(!seen.contains("super-secret-value"));
            let body = r#"{"choices":[{"message":{"content":"[{\"op\":\"set\",\"id\":\"heading1\",\"prop\":\"text\",\"value\":\"Hi\"}]"}}]}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = tokio::io::AsyncWriteExt::write_all(&mut sock, resp.as_bytes()).await;
        });
        let base = parse_test_base(&format!("http://127.0.0.1:{port}")).unwrap();
        let text = complete(
            Provider::OpenAi,
            "gesso-test-key-1234",
            "system",
            "Make it quiet",
            Some(&base),
        )
        .await
        .unwrap();
        assert!(text.contains("\"op\":\"set\""));
        let _ = Policy::for_base(Some(&base));
    }
}
