//! Call one official provider, a custom OpenAI-compatible endpoint, or the
//! loopback test origin when configured.
//!
//! The API key is sent only on that request and is not logged. Model IDs are
//! stored with the credential; this module never hardcodes a single live model
//! as the only option.

use super::egress::{self, Arriving, EgressError, Feature, Policy, ResolverFor, TestBase};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Value};
use url::Url;

/// Most bytes of a request. A picture is the largest thing in one.
const MAX_REQUEST: usize = 6 * 1024 * 1024;
/// Most bytes of what a model says in one answer.
pub const MAX_ANSWER: usize = 128 * 1024;
/// Most bytes of one event, and of an answer that comes in one piece.
const MAX_EVENT: usize = 512 * 1024;
/// Most tokens of an answer, where a provider wants to be told. What a model
/// thinks before it answers counts too.
const MAX_TOKENS: u32 = 16_000;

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
                "https://generativelanguage.googleapis.com/v1beta/models/{model}:streamGenerateContent"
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
    /// The account of the person has nothing left to pay with.
    NoCredit,
    NoModel,
    /// More words than the model reads at once.
    TooLong,
    NoPictures,
    Overloaded,
    /// The model said no.
    Refused,
    /// The answer reached the most that the model says at once.
    CutOff,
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
            Self::RejectedKey => "The provider rejected your API key. Enter it again in the AI settings.",
            Self::RateLimited => "The provider takes no more questions for a moment. Wait a minute and try again.",
            Self::NoCredit => "Your account with the provider has no credit left, or reached its spending limit. Top it up there and try again.",
            Self::NoModel => "The provider does not have this model, or your key may not use it. Choose another one in the AI settings.",
            Self::TooLong => "This is too long for the model. Ask about a smaller part, or choose another model in the AI settings.",
            Self::NoPictures => "This model does not look at pictures. Choose another one in the AI settings.",
            Self::Overloaded => "The provider has too much to do right now. Try again in a few minutes.",
            Self::Refused => "The model declined to answer this. Nothing was changed. Say it in another way, or choose another model.",
            Self::CutOff => "The answer was too long and broke off. Nothing was changed. Ask for less at once.",
            Self::Failed => "The provider did not answer as expected. Try again, or test the connection in the AI settings.",
            Self::LocalBlocked => {
                "This address is blocked. Start gesso with --allow-local-ai (or GESSO_ALLOW_LOCAL_AI=true) to use a loopback or LAN endpoint. Link-local and cloud metadata addresses stay blocked."
            }
            Self::NotHttps => "The endpoint must use HTTPS, except loopback or LAN when local AI is allowed.",
            Self::Host => "The endpoint host is not allowed.",
            Self::Blocked => "The endpoint address is not allowed.",
            Self::Timeout => "The provider did not answer in time. Try again.",
            Self::Dns => "The provider DNS lookup failed.",
            Self::Busy => super::names::BUSY,
        }
    }

    /// What the editor decides by, such as whether to offer the settings.
    pub fn code(self) -> &'static str {
        match self {
            Self::RejectedKey => "key",
            Self::NoModel | Self::NoPictures => "model",
            Self::LocalBlocked | Self::NotHttps | Self::Host | Self::Blocked => "address",
            Self::RateLimited | Self::NoCredit | Self::Overloaded => "limit",
            Self::TooLong | Self::CutOff => "length",
            Self::Refused => "refused",
            Self::Timeout | Self::Dns | Self::Busy | Self::Failed => "provider",
        }
    }

    fn from_egress(err: EgressError, allow_local: bool, custom: bool) -> Self {
        match err {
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

    /// What a refused request means. `said` is the body of the answer, which is
    /// not shown: some providers repeat a part of the key in it.
    fn from_status(status: u16, said: &str, picture: bool) -> Self {
        let said = said.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|word| said.contains(word));
        tracing::warn!(status, "ai provider refused the request");
        if status == 402 || has(&["insufficient_quota", "credit balance", "billing_error"]) {
            return Self::NoCredit;
        }
        match status {
            401 | 403 => Self::RejectedKey,
            400 if has(&["api key not valid", "api_key_invalid"]) => Self::RejectedKey,
            429 => Self::RateLimited,
            413 => Self::TooLong,
            400 | 422
                if has(&[
                    "context_length",
                    "context length",
                    "too long",
                    "token limit",
                ]) =>
            {
                Self::TooLong
            }
            400 | 404 | 422 if picture && has(&["image", "vision", "multimodal", "modalit"]) => {
                Self::NoPictures
            }
            404 => Self::NoModel,
            400 | 422 if has(&["model"]) => Self::NoModel,
            500..=599 => Self::Overloaded,
            _ => Self::Failed,
        }
    }

    /// An error that comes in the middle of an answer.
    fn from_event(error: &Value) -> Self {
        let said = error.to_string().to_ascii_lowercase();
        let has = |word: &str| said.contains(word);
        tracing::warn!("ai provider broke off its answer");
        if has("insufficient_quota") || has("billing") {
            Self::NoCredit
        } else if has("rate_limit") {
            Self::RateLimited
        } else if has("overloaded") || has("unavailable") || has("capacity") {
            Self::Overloaded
        } else {
            Self::Failed
        }
    }
}

/// One turn of a talk with a model.
#[derive(Debug, Clone)]
pub enum Turn {
    Asked(String),
    /// What the model answered before.
    Said(String),
}

/// A picture of the library, for a model to look at.
pub struct Picture {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

pub struct Call<'a> {
    /// Whose key it is.
    pub person: &'a str,
    pub provider: Provider,
    pub key: &'a str,
    pub model: &'a str,
    pub base_url: Option<&'a str>,
    pub system: &'a str,
    pub turns: &'a [Turn],
    /// Goes with the first turn.
    pub picture: Option<&'a Picture>,
    /// The answer is to be one JSON object.
    pub json: bool,
    pub test_base: Option<&'a TestBase>,
    pub allow_local: bool,
}

/// Tokens of one request, as the provider counts them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Used {
    pub read: u64,
    pub written: u64,
}

/// An answer that is being written. Dropping it ends the request.
pub struct Talk {
    how: Wire,
    arriving: Arriving,
    /// Bytes of the event that is not complete yet.
    line: Vec<u8>,
    /// Pieces that came with one read.
    ready: std::collections::VecDeque<String>,
    whole: bool,
    over: bool,
    end: Option<ProviderError>,
    said: usize,
    pub used: Used,
    allow_local: bool,
    custom: bool,
}

/// How a provider writes its answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wire {
    OpenAi,
    Anthropic,
    Google,
}

/// Ask. What comes back is read bit by bit with [`Talk::next`].
pub async fn open(call: Call<'_>) -> Result<Talk, ProviderError> {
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
    let how = match call.provider {
        _ if test_mode => Wire::OpenAi,
        Provider::Anthropic => Wire::Anthropic,
        Provider::Google => Wire::Google,
        _ => Wire::OpenAi,
    };
    let body = match how {
        Wire::OpenAi => openai_body(&call),
        Wire::Anthropic => anthropic_body(&call),
        Wire::Google => google_body(&call),
    };
    let bytes = serde_json::to_vec(&body).map_err(|_| ProviderError::Failed)?;
    if bytes.len() > MAX_REQUEST {
        return Err(ProviderError::TooLong);
    }
    // Without this, Google answers with one long list.
    let query = if how == Wire::Google { "?alt=sse" } else { "" };
    let auth = auth_headers(call.provider, call.key, test_mode);
    let headers: Vec<(&str, &str)> = auth.iter().map(|(k, v)| (*k, v.as_str())).collect();
    let policy = Policy::for_call(call.test_base, custom, call.allow_local);
    let resolver = ResolverFor::person(Feature::Ai, call.person);
    let arriving = egress::open(&url, query, &headers, &bytes, &policy, &resolver).await;
    let arriving =
        arriving.map_err(|err| ProviderError::from_egress(err, call.allow_local, custom))?;
    let mut talk = Talk {
        how,
        line: Vec::new(),
        ready: std::collections::VecDeque::new(),
        // Some servers know no other way than to answer at once.
        whole: !arriving
            .header("content-type")
            .is_some_and(|kind| kind.starts_with("text/event-stream")),
        arriving,
        over: false,
        end: None,
        said: 0,
        used: Used::default(),
        allow_local: call.allow_local,
        custom,
    };
    let status = talk.arriving.status;
    if status != 200 {
        // Enough to tell why. What does not arrive changes only the reason.
        while talk.line.len() < 4096 && talk.fill().await.unwrap_or(false) {}
        let said = String::from_utf8_lossy(&talk.line).into_owned();
        return Err(ProviderError::from_status(
            status,
            &said,
            call.picture.is_some(),
        ));
    }
    Ok(talk)
}

impl Talk {
    /// The next words. `None` when the answer is complete.
    pub async fn next(&mut self) -> Result<Option<String>, ProviderError> {
        loop {
            if let Some(words) = self.ready.pop_front() {
                self.said += words.len();
                if self.said > MAX_ANSWER {
                    return Err(ProviderError::CutOff);
                }
                return Ok(Some(words));
            }
            if let Some(end) = self.end {
                return Err(end);
            }
            if self.over {
                return Ok(None);
            }
            let more = self.fill().await?;
            if self.whole {
                if !more {
                    let all = serde_json::from_slice(&self.line);
                    self.event(&all.map_err(|_| ProviderError::Failed)?);
                    self.over = true;
                }
                continue;
            }
            self.events(!more)?;
            self.over |= !more;
        }
    }

    async fn fill(&mut self) -> Result<bool, ProviderError> {
        let piece = self.arriving.next().await;
        let piece =
            piece.map_err(|e| ProviderError::from_egress(e, self.allow_local, self.custom))?;
        let Some(piece) = piece else {
            return Ok(false);
        };
        self.line.extend_from_slice(&piece);
        match self.line.len() > MAX_EVENT {
            true => Err(ProviderError::Failed),
            false => Ok(true),
        }
    }

    /// Read every complete line of `line`. An event of all these providers is
    /// one line of data.
    fn events(&mut self, last: bool) -> Result<(), ProviderError> {
        let mut lines = std::mem::take(&mut self.line);
        if last {
            lines.push(b'\n');
        }
        let Some(end) = lines.iter().rposition(|b| *b == b'\n') else {
            self.line = lines;
            return Ok(());
        };
        self.line = lines.split_off(end + 1);
        for line in lines.split(|b| *b == b'\n') {
            let Some(data) = line.strip_prefix(b"data:") else {
                continue;
            };
            let data = data.trim_ascii();
            if data == b"[DONE]" {
                self.over = true;
                break;
            }
            if !data.is_empty() {
                let event = serde_json::from_slice(data);
                self.event(&event.map_err(|_| ProviderError::Failed)?);
            }
        }
        Ok(())
    }

    fn event(&mut self, event: &Value) {
        if let Some(error) = event.get("error").filter(|error| !error.is_null()) {
            self.end = Some(ProviderError::from_event(error));
            return;
        }
        let ended = match self.how {
            Wire::OpenAi => self.openai(event),
            Wire::Anthropic => self.anthropic(event),
            Wire::Google => self.google(event),
        };
        if ended.is_some() {
            self.end = ended;
        }
    }

    fn say(&mut self, words: &Value) {
        if let Some(words) = words.as_str().filter(|words| !words.is_empty()) {
            self.ready.push_back(words.to_owned());
        }
    }

    fn openai(&mut self, event: &Value) -> Option<ProviderError> {
        let usage = &event["usage"];
        if usage.is_object() {
            self.used = Used {
                read: usage["prompt_tokens"].as_u64().unwrap_or(0),
                written: usage["completion_tokens"].as_u64().unwrap_or(0),
            };
        }
        let choice = &event["choices"][0];
        let part = match self.whole {
            true => &choice["message"],
            false => &choice["delta"],
        };
        self.say(&part["content"]);
        let refused = part["refusal"]
            .as_str()
            .is_some_and(|said| !said.is_empty());
        match choice["finish_reason"].as_str() {
            _ if refused => Some(ProviderError::Refused),
            Some("content_filter") => Some(ProviderError::Refused),
            Some("length") => Some(ProviderError::CutOff),
            _ => None,
        }
    }

    fn anthropic(&mut self, event: &Value) -> Option<ProviderError> {
        let message = if self.whole { event } else { &event["message"] };
        for usage in [&message["usage"], &event["usage"]] {
            let count = |name: &str| usage[name].as_u64();
            if let Some(read) = count("input_tokens") {
                let cached = ["cache_read_input_tokens", "cache_creation_input_tokens"];
                self.used.read = read + cached.iter().filter_map(|name| count(name)).sum::<u64>();
            }
            if let Some(written) = count("output_tokens") {
                self.used.written = written;
            }
        }
        // What the model thinks comes in blocks of another kind.
        if event["delta"]["type"] == "text_delta" {
            self.say(&event["delta"]["text"]);
        }
        if self.whole {
            for block in event["content"].as_array().into_iter().flatten() {
                if block["type"] == "text" {
                    self.say(&block["text"]);
                }
            }
        }
        let stop = match self.whole {
            true => &event["stop_reason"],
            false => &event["delta"]["stop_reason"],
        };
        match stop.as_str() {
            Some("refusal") => Some(ProviderError::Refused),
            Some("max_tokens" | "model_context_window_exceeded") => Some(ProviderError::CutOff),
            _ => None,
        }
    }

    fn google(&mut self, event: &Value) -> Option<ProviderError> {
        let usage = &event["usageMetadata"];
        if usage.is_object() {
            let count = |name: &str| usage[name].as_u64().unwrap_or(0);
            self.used = Used {
                read: count("promptTokenCount"),
                written: count("candidatesTokenCount") + count("thoughtsTokenCount"),
            };
        }
        let first = &event["candidates"][0];
        for part in first["content"]["parts"].as_array().into_iter().flatten() {
            if part["thought"] != true {
                self.say(&part["text"]);
            }
        }
        if !event["promptFeedback"]["blockReason"].is_null() {
            return Some(ProviderError::Refused);
        }
        match first["finishReason"].as_str() {
            None | Some("STOP" | "FINISH_REASON_UNSPECIFIED") => None,
            Some("MAX_TOKENS") => Some(ProviderError::CutOff),
            Some("OTHER" | "LANGUAGE") => Some(ProviderError::Failed),
            Some(_) => Some(ProviderError::Refused),
        }
    }
}

/// A short round-trip used by **Test connection**. Any words are success.
pub async fn ping(call: Call<'_>) -> Result<(), ProviderError> {
    let mut talk = open(call).await?;
    match talk.next().await? {
        Some(_) => Ok(()),
        None => Err(ProviderError::Failed),
    }
}

fn auth_headers(provider: Provider, key: &str, test_mode: bool) -> Vec<(&'static str, String)> {
    if key.is_empty() {
        return Vec::new();
    }
    if test_mode || provider.openai_compatible() {
        vec![("Authorization", format!("Bearer {key}"))]
    } else if provider == Provider::Anthropic {
        vec![
            ("x-api-key", key.to_owned()),
            ("anthropic-version", "2023-06-01".into()),
        ]
    } else {
        vec![("x-goog-api-key", key.to_owned())]
    }
}

/// The turns, each made by `asked` or `said`. The first gets the picture.
fn turns<'a>(
    call: &'a Call<'_>,
    asked: impl Fn(&'a str, Option<&'a Picture>) -> Value,
    said: impl Fn(&'a str) -> Value,
) -> Vec<Value> {
    let turns = call.turns.iter().enumerate();
    turns
        .map(|(at, turn)| match turn {
            Turn::Asked(text) => asked(text, call.picture.filter(|_| at == 0)),
            Turn::Said(text) => said(text),
        })
        .collect()
}

// No temperature is sent anywhere: models that think refuse one.

fn openai_body(call: &Call<'_>) -> Value {
    let asked = |text: &str, picture: Option<&Picture>| match picture {
        None => json!({ "role": "user", "content": text }),
        Some(Picture { mime, bytes }) => {
            let url = format!("data:{mime};base64,{}", STANDARD.encode(bytes));
            json!({ "role": "user", "content": [
                { "type": "text", "text": text },
                { "type": "image_url", "image_url": { "url": url } },
            ]})
        }
    };
    let said = |text: &str| json!({ "role": "assistant", "content": text });
    let mut messages = vec![json!({ "role": "system", "content": call.system })];
    messages.extend(turns(call, asked, said));
    let mut body = json!({ "model": call.model, "stream": true, "messages": messages });
    // Mistral counts without being asked, and refuses the question.
    if call.provider != Provider::Mistral {
        body["stream_options"] = json!({ "include_usage": true });
    }
    // Groq does not stream JSON, and other servers may not know it.
    let knows = matches!(
        call.provider,
        Provider::OpenAi | Provider::Mistral | Provider::Xai
    );
    if call.json && knows {
        body["response_format"] = json!({ "type": "json_object" });
    }
    body
}

fn anthropic_body(call: &Call<'_>) -> Value {
    let asked = |text: &str, picture: Option<&Picture>| match picture {
        None => json!({ "role": "user", "content": text }),
        Some(Picture { mime, bytes }) => json!({ "role": "user", "content": [
            { "type": "image", "source": {
                "type": "base64", "media_type": mime, "data": STANDARD.encode(bytes),
            }},
            { "type": "text", "text": text },
        ]}),
    };
    let said = |text: &str| json!({ "role": "assistant", "content": text });
    json!({
        "model": call.model,
        "max_tokens": MAX_TOKENS,
        "stream": true,
        // The rules are the same in every request, so the second one within
        // minutes costs a tenth of them.
        "system": [{
            "type": "text", "text": call.system, "cache_control": { "type": "ephemeral" },
        }],
        "messages": turns(call, asked, said),
    })
}

fn google_body(call: &Call<'_>) -> Value {
    let asked = |text: &str, picture: Option<&Picture>| {
        let mut parts = vec![json!({ "text": text })];
        if let Some(Picture { mime, bytes }) = picture {
            let data = STANDARD.encode(bytes);
            parts.push(json!({ "inlineData": { "mimeType": mime, "data": data } }));
        }
        json!({ "role": "user", "parts": parts })
    };
    let said = |text: &str| json!({ "role": "model", "parts": [{ "text": text }] });
    let mut body = json!({
        "systemInstruction": { "parts": [{ "text": call.system }] },
        "contents": turns(call, asked, said),
    });
    if call.json {
        body["generationConfig"] = json!({ "responseMimeType": "application/json" });
    }
    body
}

#[cfg(test)]
mod tests {
    use super::super::egress::parse_test_base;
    use super::*;

    #[test]
    fn a_refused_request_says_what_to_do() {
        use ProviderError as E;
        for (status, said, picture, error) in [
            (401, "", false, E::RejectedKey),
            (403, "", false, E::RejectedKey),
            (400, "API key not valid. Pass one.", false, E::RejectedKey),
            (429, "slow down", false, E::RateLimited),
            (
                429,
                r#"{"error":{"code":"insufficient_quota"}}"#,
                false,
                E::NoCredit,
            ),
            (400, "Your credit balance is too low", false, E::NoCredit),
            (402, "", false, E::NoCredit),
            (404, "", false, E::NoModel),
            (400, "The model `x` does not exist", false, E::NoModel),
            (
                400,
                "context_length_exceeded for this model",
                false,
                E::TooLong,
            ),
            (413, "", false, E::TooLong),
            (
                400,
                "This model does not support image input",
                true,
                E::NoPictures,
            ),
            (529, "", false, E::Overloaded),
            (500, "", false, E::Overloaded),
            (418, "", false, E::Failed),
        ] {
            assert_eq!(
                E::from_status(status, said, picture),
                error,
                "{status} {said}"
            );
        }
    }

    #[test]
    fn a_connection_that_fails_says_why() {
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

    /// Answers one request with `reply`, in pieces of `size` bytes, and gives
    /// back what was asked.
    async fn answer(reply: Vec<u8>, size: usize) -> (TestBase, tokio::task::JoinHandle<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut got = Vec::new();
            let mut buf = vec![0u8; 8192];
            loop {
                let n = sock.read(&mut buf).await.unwrap();
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got);
                let whole = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                    let mut lines = head.lines();
                    let len = lines
                        .find_map(|l| l.strip_prefix("Content-Length: "))
                        .unwrap();
                    body.len() >= len.parse().unwrap()
                });
                if n == 0 || whole {
                    break;
                }
            }
            for piece in reply.chunks(size) {
                sock.write_all(piece).await.unwrap();
                sock.flush().await.unwrap();
                tokio::task::yield_now().await;
            }
            String::from_utf8_lossy(&got).into_owned()
        });
        (
            parse_test_base(&format!("http://127.0.0.1:{port}")).unwrap(),
            seen,
        )
    }

    fn stream(events: &str) -> Vec<u8> {
        let mut out =
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nTransfer-Encoding: chunked\r\n\r\n"
                .to_vec();
        for piece in events.as_bytes().chunks(50) {
            out.extend_from_slice(format!("{:x}\r\n", piece.len()).as_bytes());
            out.extend_from_slice(piece);
            out.extend_from_slice(b"\r\n");
        }
        out.extend_from_slice(b"0\r\n\r\n");
        out
    }

    fn call<'a>(turns: &'a [Turn], base: &'a TestBase) -> Call<'a> {
        Call {
            person: "ed",
            provider: Provider::OpenAi,
            key: "gesso-test-key-1234",
            model: "gpt-6.1-terra",
            base_url: None,
            system: "system",
            turns,
            picture: None,
            json: false,
            test_base: Some(base),
            allow_local: false,
        }
    }

    async fn all(talk: &mut Talk) -> Result<Vec<String>, ProviderError> {
        let mut out = Vec::new();
        while let Some(words) = talk.next().await? {
            out.push(words);
        }
        Ok(out)
    }

    #[tokio::test]
    async fn an_answer_arrives_bit_by_bit_however_it_is_cut() {
        let events = "data: {\"choices\":[{\"delta\":{\"content\":\"Größe \"}}]}\n\n\
                      : a comment\n\n\
                      data: {\"choices\":[{\"delta\":{\"content\":\"zählt\"},\"finish_reason\":\"stop\"}]}\r\n\r\n\
                      data: {\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":3}}\n\n\
                      data: [DONE]\n\n";
        for size in [1, 7, 4096] {
            let (base, seen) = answer(stream(events), size).await;
            let turns = [
                Turn::Asked("Make it quiet".into()),
                Turn::Said("no".into()),
                Turn::Asked("Again".into()),
            ];
            let mut talk = open(call(&turns, &base)).await.unwrap();
            assert_eq!(all(&mut talk).await.unwrap(), ["Größe ", "zählt"], "{size}");
            assert_eq!(
                talk.used,
                Used {
                    read: 12,
                    written: 3
                }
            );
            let seen = seen.await.unwrap();
            assert!(seen.contains("Authorization: Bearer gesso-test-key-1234\r\n"));
            assert!(seen.contains("Make it quiet") && seen.contains("\"assistant\""));
            assert!(seen.contains("\"stream\":true") && !seen.contains("temperature"));
        }
    }

    #[tokio::test]
    async fn a_server_that_answers_at_once_is_read_too() {
        let body = r#"{"choices":[{"message":{"content":"Hi"}}],"usage":{"prompt_tokens":2,"completion_tokens":1}}"#;
        let reply = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let (base, _) = answer(reply.into_bytes(), 9).await;
        let turns = [Turn::Asked("Hello".into())];
        let mut talk = open(call(&turns, &base)).await.unwrap();
        assert_eq!(all(&mut talk).await.unwrap(), ["Hi"]);
        assert_eq!(talk.used.read, 2);
    }

    #[tokio::test]
    async fn an_answer_that_breaks_off_is_none() {
        let half = "data: {\"choices\":[{\"delta\":{\"content\":\"Half\"}}]}\n\n";
        let mut cut = stream(half);
        cut.truncate(cut.len() - 5);
        let refused = format!(
            "{half}data: {{\"choices\":[{{\"delta\":{{\"refusal\":\"I will not\"}}}}]}}\n\n"
        );
        let long = format!(
            "{half}data: {{\"choices\":[{{\"delta\":{{}},\"finish_reason\":\"length\"}}]}}\n\n"
        );
        let error = format!("{half}data: {{\"error\":{{\"type\":\"overloaded_error\"}}}}\n\n");
        for (reply, error) in [
            (cut, ProviderError::Failed),
            (stream(&refused), ProviderError::Refused),
            (stream(&long), ProviderError::CutOff),
            (stream(&error), ProviderError::Overloaded),
            (stream("data: {oops\n\n"), ProviderError::Failed),
        ] {
            let (base, _) = answer(reply, 64).await;
            let turns = [Turn::Asked("Hello".into())];
            let mut talk = open(call(&turns, &base)).await.unwrap();
            assert_eq!(all(&mut talk).await.unwrap_err(), error);
        }
    }

    /// The events of `how`, fed to a talk that has no connection.
    async fn heard(how: Wire, events: &[Value]) -> (Vec<String>, Option<ProviderError>, Used) {
        let (base, _) = answer(stream("data: [DONE]\n\n"), 64).await;
        let turns = [Turn::Asked("Hello".into())];
        let mut talk = open(call(&turns, &base)).await.unwrap();
        talk.how = how;
        for event in events {
            talk.event(event);
        }
        (talk.ready.into_iter().collect(), talk.end, talk.used)
    }

    #[tokio::test]
    async fn what_claude_and_gemini_send_is_understood() {
        let claude = [
            json!({ "type": "message_start", "message": { "usage": {
                "input_tokens": 10, "cache_read_input_tokens": 90, "output_tokens": 1 } } }),
            json!({ "type": "content_block_start", "content_block": { "type": "thinking" } }),
            json!({ "type": "content_block_delta", "delta": { "type": "thinking_delta", "thinking": "Hm" } }),
            json!({ "type": "ping" }),
            json!({ "type": "content_block_delta", "delta": { "type": "text_delta", "text": "Yes" } }),
            json!({ "type": "message_delta", "delta": { "stop_reason": "end_turn" }, "usage": { "output_tokens": 25 } }),
            json!({ "type": "message_stop" }),
        ];
        let used = Used {
            read: 100,
            written: 25,
        };
        let yes = vec!["Yes".to_owned()];
        assert_eq!(
            heard(Wire::Anthropic, &claude).await,
            (yes.clone(), None, used)
        );
        let refused = [json!({ "type": "message_delta", "delta": { "stop_reason": "refusal" } })];
        let (_, end, _) = heard(Wire::Anthropic, &refused).await;
        assert_eq!(end, Some(ProviderError::Refused));

        let gemini = [
            json!({ "candidates": [{ "content": { "parts": [
                { "text": "Hm", "thought": true }, { "text": "Yes" } ] } }] }),
            json!({ "candidates": [{ "finishReason": "STOP" }], "usageMetadata": {
                "promptTokenCount": 100, "candidatesTokenCount": 5, "thoughtsTokenCount": 20 } }),
        ];
        assert_eq!(heard(Wire::Google, &gemini).await, (yes, None, used));
        for (event, error) in [
            (
                json!({ "promptFeedback": { "blockReason": "SAFETY" } }),
                ProviderError::Refused,
            ),
            (
                json!({ "candidates": [{ "finishReason": "SAFETY" }] }),
                ProviderError::Refused,
            ),
            (
                json!({ "candidates": [{ "finishReason": "MAX_TOKENS" }] }),
                ProviderError::CutOff,
            ),
        ] {
            assert_eq!(heard(Wire::Google, &[event]).await.1, Some(error));
        }
    }

    #[test]
    fn a_picture_goes_out_as_each_provider_takes_it() {
        let base = parse_test_base("http://127.0.0.1:1").unwrap();
        let turns = [Turn::Asked("What is this?".into())];
        let picture = Picture {
            mime: "image/png",
            bytes: vec![1, 2, 3],
        };
        let call = Call {
            picture: Some(&picture),
            json: true,
            ..call(&turns, &base)
        };
        let open = openai_body(&call);
        assert_eq!(
            open["messages"][1]["content"][1]["image_url"]["url"],
            "data:image/png;base64,AQID"
        );
        assert_eq!(open["response_format"]["type"], "json_object");
        let claude = anthropic_body(&call);
        assert_eq!(
            claude["messages"][0]["content"][0]["source"]["data"],
            "AQID"
        );
        let gemini = google_body(&call);
        assert_eq!(
            gemini["contents"][0]["parts"][1]["inlineData"]["data"],
            "AQID"
        );
        assert_eq!(gemini["systemInstruction"]["parts"][0]["text"], "system");
    }
}
