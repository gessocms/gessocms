//! `.gesso-site.json`: what a publish tells the server and the exporters about
//! the folder it wrote. Never served itself, like every dotfile.

use axum::http::HeaderValue;
use gesso_render::HOST_PLACEHOLDER;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

pub(crate) const FILE: &str = ".gesso-site.json";

/// Raise this when published files change shape, so that a folder written by
/// an older Gesso is built again on start.
const FORMAT: u32 = 1;

/// Used when the folder does not say what it needs: nothing from outside.
const CLOSED: HeaderValue = HeaderValue::from_static(
    "default-src 'self'; script-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; frame-src 'none'; worker-src 'none'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'",
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Info {
    format: u32,
    /// Policy for pages this server sends, possibly with a host placeholder.
    csp: String,
    /// Changes for hosts that cannot receive page views.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) export: Option<Export>,
}

/// Page views are counted by Gesso, so a copy on a static host leaves the
/// script out instead of failing on every page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Export {
    pub(super) tag: String,
    pub(super) headers: String,
}

impl Info {
    pub(super) fn new(csp: String, export: Option<Export>) -> Self {
        Self {
            format: FORMAT,
            csp,
            export,
        }
    }

    pub(super) fn read(root: &Path) -> Option<Self> {
        let path = root.join(FILE);
        if !fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    pub(super) fn current(&self) -> bool {
        self.format >= FORMAT
    }

    /// The policy header for a page asked for on `host`.
    pub(super) fn policy(info: Option<&Self>, host: Option<&str>) -> HeaderValue {
        let Some(info) = info else { return CLOSED };
        if !info.csp.contains(HOST_PLACEHOLDER) {
            return HeaderValue::from_str(&info.csp).unwrap_or(CLOSED);
        }
        let host = host.filter(|h| host_source(h));
        let csp = info
            .csp
            .split("; ")
            .map(|directive| match host {
                Some(host) => directive.replace(HOST_PLACEHOLDER, host),
                // Page views go uncounted rather than opening every endpoint.
                None => directive
                    .split(' ')
                    .filter(|source| !source.contains(HOST_PLACEHOLDER))
                    .collect::<Vec<_>>()
                    .join(" "),
            })
            .collect::<Vec<_>>()
            .join("; ");
        HeaderValue::from_str(&csp).unwrap_or(CLOSED)
    }
}

/// `host[:port]` as a policy source. `Host` is client input: anything that is
/// not a plain name could add sources of its own.
fn host_source(host: &str) -> bool {
    let (name, port) = host.split_once(':').unwrap_or((host, "80"));
    (1..=253).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        && (1..=5).contains(&port.len())
        && port.bytes().all(|b| b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_is_filled_in_only_when_it_is_a_plain_name() {
        let info = Info::new(
            "default-src 'self'; connect-src {host}/metrics/s1 https://plausible.io".into(),
            None,
        );
        let policy = |host| Info::policy(Some(&info), host).to_str().unwrap().to_owned();
        assert_eq!(
            policy(Some("north.studio:4848")),
            "default-src 'self'; connect-src north.studio:4848/metrics/s1 https://plausible.io"
        );
        for host in [
            None,
            Some("evil.test *; script-src *"),
            Some("a.test:80;x"),
            Some("*"),
            Some("[::1]:80"),
            Some(""),
        ] {
            assert_eq!(
                policy(host),
                "default-src 'self'; connect-src https://plausible.io",
                "{host:?}"
            );
        }
        assert_eq!(Info::policy(None, Some("a.test")), CLOSED);
    }
}
