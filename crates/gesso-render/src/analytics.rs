//! Analytics providers a site can turn on by name and ID. Gesso writes the
//! tag itself from a validated ID, so nobody pastes script code, and the same
//! table says which hosts the page's security policy has to allow.

use crate::escape::escape_attr_into;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Tags one site may have. Two of one provider is legal (two properties).
pub const MAX_ANALYTICS_TAGS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalyticsProvider {
    Plausible,
    Fathom,
    Umami,
    Goatcounter,
    SimpleAnalytics,
    Google,
    Cloudflare,
}

/// One configured provider. `id` is what the provider calls its site ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnalyticsTag {
    pub provider: AnalyticsProvider,
    #[serde(default)]
    pub id: String,
}

/// Hosts a provider needs, by CSP directive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sources {
    pub script: Vec<String>,
    pub connect: Vec<String>,
    pub img: Vec<String>,
}

fn list(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

impl AnalyticsProvider {
    pub const ALL: [Self; 7] = [
        Self::Plausible,
        Self::Fathom,
        Self::Umami,
        Self::Goatcounter,
        Self::SimpleAnalytics,
        Self::Google,
        Self::Cloudflare,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Plausible => "Plausible",
            Self::Fathom => "Fathom",
            Self::Umami => "Umami",
            Self::Goatcounter => "GoatCounter",
            Self::SimpleAnalytics => "Simple Analytics",
            Self::Google => "Google tag",
            Self::Cloudflare => "Cloudflare Web Analytics",
        }
    }

    /// Hosts needed whatever the ID is. GoatCounter's own host depends on it.
    pub(crate) fn sources(self) -> Sources {
        let (script, connect, img): (&[&str], &[&str], &[&str]) = match self {
            Self::Plausible => (&["https://plausible.io"], &["https://plausible.io"], &[]),
            Self::Fathom => (
                &["https://cdn.usefathom.com"],
                &["https://cdn.usefathom.com"],
                &["https://cdn.usefathom.com"],
            ),
            // The collecting host has moved between these two domains.
            Self::Umami => (
                &["https://cloud.umami.is"],
                &["https://*.umami.is", "https://*.umami.dev"],
                &[],
            ),
            Self::Goatcounter => (&["https://gc.zgo.at"], &[], &[]),
            Self::SimpleAnalytics => (
                &["https://scripts.simpleanalyticscdn.com"],
                &["https://queue.simpleanalyticscdn.com"],
                &["https://queue.simpleanalyticscdn.com"],
            ),
            Self::Google => (
                &["https://www.googletagmanager.com"],
                &[
                    "https://www.googletagmanager.com",
                    "https://*.google-analytics.com",
                    "https://*.google.com",
                ],
                &[
                    "https://www.googletagmanager.com",
                    "https://*.google-analytics.com",
                ],
            ),
            Self::Cloudflare => (
                &["https://static.cloudflareinsights.com"],
                &["https://cloudflareinsights.com"],
                &[],
            ),
        };
        Sources {
            script: list(script),
            connect: list(connect),
            img: list(img),
        }
    }
}

impl AnalyticsTag {
    /// Trim and check the ID. The error is a sentence for the person typing.
    pub fn normalize(&self) -> Result<Self, &'static str> {
        let raw = self.id.trim();
        let id = match self.provider {
            AnalyticsProvider::Plausible => plausible_id(raw).ok_or(
                "Enter the domain you added in Plausible, such as example.com, or the pa-… code from its script address.",
            )?,
            AnalyticsProvider::Fathom => {
                let id = raw.to_ascii_uppercase();
                if !(4..=16).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    return Err("A Fathom site ID is a short code of letters, such as ABCDEFGH.");
                }
                id
            }
            AnalyticsProvider::Umami => uuid(raw).ok_or(
                "An Umami website ID looks like 94db1cb1-74f4-4a40-ad6c-962362670409.",
            )?,
            AnalyticsProvider::Goatcounter => goatcounter_code(raw).ok_or(
                "Enter your GoatCounter code: the first part of code.goatcounter.com.",
            )?,
            AnalyticsProvider::SimpleAnalytics if raw.is_empty() => String::new(),
            AnalyticsProvider::SimpleAnalytics => domain(raw).ok_or(
                "Leave this empty, or enter the domain you added in Simple Analytics.",
            )?,
            AnalyticsProvider::Google => google_id(raw)?,
            AnalyticsProvider::Cloudflare => {
                let id = raw.to_ascii_lowercase();
                if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err("A Cloudflare Web Analytics token has 32 letters and digits.");
                }
                id
            }
        };
        Ok(Self {
            provider: self.provider,
            id,
        })
    }

    /// Script tag(s) for this provider, or `None` when the ID is not valid.
    pub fn html(&self) -> Option<String> {
        let tag = self.normalize().ok()?;
        let id = &tag.id;
        let (attrs, src) = match tag.provider {
            AnalyticsProvider::Plausible if id.starts_with("pa-") => {
                (String::new(), format!("https://plausible.io/js/{id}.js"))
            }
            AnalyticsProvider::Plausible => (
                data("domain", id),
                "https://plausible.io/js/script.js".to_owned(),
            ),
            AnalyticsProvider::Fathom => (
                data("site", id),
                "https://cdn.usefathom.com/script.js".to_owned(),
            ),
            AnalyticsProvider::Umami => (
                data("website-id", id),
                "https://cloud.umami.is/script.js".to_owned(),
            ),
            AnalyticsProvider::Goatcounter => (
                data(
                    "goatcounter",
                    &format!("https://{id}.goatcounter.com/count"),
                ),
                "https://gc.zgo.at/count.js".to_owned(),
            ),
            AnalyticsProvider::SimpleAnalytics => (
                if id.is_empty() {
                    String::new()
                } else {
                    data("hostname", id)
                },
                "https://scripts.simpleanalyticscdn.com/latest.js".to_owned(),
            ),
            AnalyticsProvider::Google => (
                String::new(),
                format!("https://www.googletagmanager.com/gtag/js?id={id}"),
            ),
            AnalyticsProvider::Cloudflare => (
                data("cf-beacon", &format!("{{\"token\": \"{id}\"}}")),
                "https://static.cloudflareinsights.com/beacon.min.js".to_owned(),
            ),
        };
        let mut out = String::new();
        if let Some(code) = tag.inline_script() {
            out.push_str("<script>");
            out.push_str(&code);
            out.push_str("</script>");
        }
        out.push_str("<script defer src=\"");
        escape_attr_into(&src, &mut out);
        out.push('"');
        out.push_str(&attrs);
        out.push_str("></script>");
        Some(out)
    }

    /// The only inline code Gesso ever publishes. Fixed text around an ID
    /// that is letters, digits, `-` and `_`; the policy allows it by hash.
    fn inline_script(&self) -> Option<String> {
        match self.provider {
            AnalyticsProvider::Plausible if self.id.starts_with("pa-") => Some(
                "window.plausible=window.plausible||function(){(plausible.q=plausible.q||[]).push(arguments)},plausible.init=plausible.init||function(i){plausible.o=i||{}};plausible.init()"
                    .into(),
            ),
            AnalyticsProvider::Google => Some(format!(
                "window.dataLayer=window.dataLayer||[];function gtag(){{dataLayer.push(arguments)}}gtag('js',new Date());gtag('config','{}')",
                self.id
            )),
            _ => None,
        }
    }

    pub(crate) fn sources(&self) -> Option<Sources> {
        let tag = self.normalize().ok()?;
        let mut sources = tag.provider.sources();
        if tag.provider == AnalyticsProvider::Goatcounter {
            let host = format!("https://{}.goatcounter.com", tag.id);
            sources.connect.push(host.clone());
            sources.img.push(host);
        }
        if let Some(code) = tag.inline_script() {
            let hash = STANDARD.encode(Sha256::digest(code.as_bytes()));
            sources.script.push(format!("'sha256-{hash}'"));
        }
        Some(sources)
    }
}

/// Gesso's own page views and Web Vitals: a script the site serves itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetricsTag {
    /// Path of the published script, `/media/gesso/metrics-<hash>.js`.
    pub src: String,
    pub site: String,
}

impl MetricsTag {
    pub fn html(&self) -> String {
        let mut out = String::from("<script type=\"module\" src=\"");
        escape_attr_into(&self.src, &mut out);
        out.push('"');
        out.push_str(&data("site", &self.site));
        out.push_str(" data-pages></script>");
        out
    }
}

fn data(name: &str, value: &str) -> String {
    let mut out = format!(" data-{name}=\"");
    escape_attr_into(value, &mut out);
    out.push('"');
    out
}

fn plausible_id(raw: &str) -> Option<String> {
    if let Some(code) = raw.strip_prefix("pa-") {
        return ((8..=64).contains(&code.len())
            && code
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        .then(|| raw.to_owned());
    }
    let domains = raw.split(',').map(domain).collect::<Option<Vec<_>>>()?;
    (domains.len() <= 4).then(|| domains.join(","))
}

/// A bare domain. A pasted `https://example.com/` is reduced to its host.
pub(crate) fn domain(raw: &str) -> Option<String> {
    let raw = raw.trim().to_ascii_lowercase();
    let host = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))
        .unwrap_or(&raw)
        .trim_end_matches('/');
    let ok = host.len() <= 253
        && host.contains('.')
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
    ok.then(|| host.to_owned())
}

pub(crate) fn uuid(raw: &str) -> Option<String> {
    let id = raw.to_ascii_lowercase();
    let ok = id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        });
    ok.then_some(id)
}

fn goatcounter_code(raw: &str) -> Option<String> {
    let raw = raw.to_ascii_lowercase();
    let code = raw
        .strip_prefix("https://")
        .unwrap_or(&raw)
        .split('/')
        .next()?;
    let code = code.strip_suffix(".goatcounter.com").unwrap_or(code);
    let ok = (1..=63).contains(&code.len())
        && !code.starts_with('-')
        && !code.ends_with('-')
        && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    ok.then(|| code.to_owned())
}

fn google_id(raw: &str) -> Result<String, &'static str> {
    let id = raw.to_ascii_uppercase();
    if id.starts_with("GTM-") {
        return Err("Tag Manager containers can load any script, so they are not supported. Use the G-… measurement ID instead.");
    }
    if id.starts_with("UA-") {
        return Err("Google switched off UA- properties. Use the G-… measurement ID instead.");
    }
    let code = id.strip_prefix("G-").or_else(|| id.strip_prefix("GT-"));
    match code {
        Some(code)
            if (4..=16).contains(&code.len())
                && code.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            Ok(id)
        }
        _ => Err("A Google measurement ID looks like G-ABC123DEF4."),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A valid ID for every provider, used by the policy tests too.
    pub(crate) fn sample(provider: AnalyticsProvider) -> AnalyticsTag {
        let id = match provider {
            AnalyticsProvider::Plausible => "north.studio",
            AnalyticsProvider::Fathom => "ABCDEFGH",
            AnalyticsProvider::Umami => "94db1cb1-74f4-4a40-ad6c-962362670409",
            AnalyticsProvider::Goatcounter => "north",
            AnalyticsProvider::SimpleAnalytics => "",
            AnalyticsProvider::Google => "G-ABC123DEF4",
            AnalyticsProvider::Cloudflare => "0123456789abcdef0123456789abcdef",
        };
        AnalyticsTag {
            provider,
            id: id.into(),
        }
    }

    fn tag(provider: AnalyticsProvider, id: &str) -> Result<String, &'static str> {
        AnalyticsTag {
            provider,
            id: id.into(),
        }
        .normalize()
        .map(|t| t.id)
    }

    #[test]
    fn every_provider_writes_its_documented_tag() {
        let html = |p| sample(p).html().unwrap();
        assert_eq!(
            html(AnalyticsProvider::Plausible),
            r#"<script defer src="https://plausible.io/js/script.js" data-domain="north.studio"></script>"#
        );
        assert_eq!(
            html(AnalyticsProvider::Fathom),
            r#"<script defer src="https://cdn.usefathom.com/script.js" data-site="ABCDEFGH"></script>"#
        );
        assert_eq!(
            html(AnalyticsProvider::Umami),
            r#"<script defer src="https://cloud.umami.is/script.js" data-website-id="94db1cb1-74f4-4a40-ad6c-962362670409"></script>"#
        );
        assert_eq!(
            html(AnalyticsProvider::Goatcounter),
            r#"<script defer src="https://gc.zgo.at/count.js" data-goatcounter="https://north.goatcounter.com/count"></script>"#
        );
        assert_eq!(
            html(AnalyticsProvider::SimpleAnalytics),
            r#"<script defer src="https://scripts.simpleanalyticscdn.com/latest.js"></script>"#
        );
        let google = html(AnalyticsProvider::Google);
        assert!(google.contains("gtag('config','G-ABC123DEF4')"));
        assert!(google.contains("https://www.googletagmanager.com/gtag/js?id=G-ABC123DEF4"));
        let cloudflare = html(AnalyticsProvider::Cloudflare);
        assert!(cloudflare.contains("https://static.cloudflareinsights.com/beacon.min.js"));
        assert!(cloudflare.contains("0123456789abcdef0123456789abcdef"));
    }

    #[test]
    fn ids_are_tidied_or_refused_with_a_reason() {
        use AnalyticsProvider::*;
        assert_eq!(
            tag(Plausible, " https://North.Studio/ ").unwrap(),
            "north.studio"
        );
        assert_eq!(tag(Plausible, "a.com, b.com").unwrap(), "a.com,b.com");
        assert!(tag(Plausible, "pa-AbC_123-xyz").is_ok());
        assert_eq!(tag(Fathom, "abcdefgh").unwrap(), "ABCDEFGH");
        assert_eq!(
            tag(Goatcounter, "https://north.goatcounter.com/count").unwrap(),
            "north"
        );
        assert_eq!(tag(Google, "g-abc123def4").unwrap(), "G-ABC123DEF4");
        assert!(tag(Google, "GTM-ABC123")
            .unwrap_err()
            .contains("Tag Manager"));
        assert!(tag(Google, "UA-12345-1")
            .unwrap_err()
            .contains("switched off"));
        assert!(tag(Umami, "not-a-uuid").is_err());
        assert!(tag(Cloudflare, "zz").is_err());
    }

    #[test]
    fn an_id_can_never_carry_markup_or_code() {
        for provider in AnalyticsProvider::ALL {
            for bad in [
                "\"><script>alert(1)</script>",
                "x');alert(1)//",
                "a b.com",
                "é.com",
                "a.com\r\nX: y",
                "*.example.com",
                "a.com; script-src *",
            ] {
                assert!(tag(provider, bad).is_err(), "{provider:?} took {bad}");
                let raw = AnalyticsTag {
                    provider,
                    id: bad.into(),
                };
                assert!(raw.html().is_none() && raw.sources().is_none());
            }
        }
    }
}
