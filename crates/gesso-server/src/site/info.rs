//! `.gesso-site.json`: what a publish tells the server and the exporters about
//! the folder it wrote. Never served itself, like every dotfile.

use axum::http::HeaderValue;
use gesso_render::HOST_PLACEHOLDER;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub(crate) const FILE: &str = ".gesso-site.json";

/// Used when the folder does not say what it needs: nothing from outside.
const CLOSED: HeaderValue = HeaderValue::from_static(
    "default-src 'self'; script-src 'none'; style-src 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self'; frame-src 'none'; worker-src 'none'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'",
);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Info {
    /// Policy for pages this server sends, possibly with a host placeholder.
    csp: String,
    /// Changes for hosts that cannot receive page views.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) export: Option<Export>,
    /// A page may ask where the visitor is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) position: bool,
    /// `csp` for the address that the editor has too: without the scripts from
    /// hosts that an owner named, which would run beside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) beside_editor: Option<String>,
    /// Files that are shown in a frame and have a policy of their own.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) framed: BTreeMap<String, String>,
}

/// Stands for the address of Gesso in [`Export::headers`]. It is written only
/// when a copy is made, so that a new address needs no new publish.
pub(super) const GESSO: &str = "https://gesso.invalid";
/// How the forms in a page start their address, see `forms::page`.
const FORM: &str = "action=\"/forms/";

/// Page views are counted by Gesso, so a copy on a static host leaves the
/// script out, or sends them to Gesso as it does with forms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Export {
    pub(super) tag: String,
    pub(super) headers: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) forms: bool,
    /// `headers` for a host whose pages send their views to Gesso.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) counted: Option<String>,
}

impl Export {
    /// `None` when static hosts get the files as they are.
    pub(crate) fn read(root: &Path, counted: bool) -> Option<Self> {
        let mut export = Info::read(root)?.export?;
        match export.counted.take().filter(|_| counted) {
            Some(headers) => {
                export.headers = headers.clone();
                export.counted = Some(headers);
            }
            None => export.counted = None,
        }
        Some(export)
    }

    fn is_script(&self, rel: &str) -> bool {
        self.tag.contains(&format!("\"/{rel}\""))
    }

    /// Whether a static host has no use for the file at `rel`.
    pub(crate) fn leaves_out(&self, rel: &str) -> bool {
        self.counted.is_none() && self.is_script(rel)
    }

    /// What a static host gets in place of the file at `rel`, or `None` when
    /// it gets the same. Gesso itself is at `origin`.
    pub(crate) fn replaces(
        &self,
        root: &Path,
        rel: &str,
        origin: &str,
    ) -> std::io::Result<Option<Vec<u8>>> {
        if rel == super::HEADERS {
            // The rules for downloads come after the ones that are replaced.
            let own = self.headers.lines().count();
            let hosted = fs::read_to_string(root.join(rel))?;
            let mut headers = self.headers.replace(GESSO, origin);
            for line in hosted.lines().skip(own) {
                headers.push_str(line);
                headers.push('\n');
            }
            return Ok(Some(headers.into_bytes()));
        }
        if self.is_script(rel) {
            let script = fs::read_to_string(root.join(rel))?;
            return Ok(Some(crate::editor_assets::counts_at(&script, origin)));
        }
        if !rel.ends_with(".html") {
            return Ok(None);
        }
        let html = fs::read_to_string(root.join(rel))?;
        let mut out = html.clone();
        if self.counted.is_some() {
            // Browsers keep the script for good, and it knows the address.
            let known = blake3::hash(origin.as_bytes()).to_hex();
            let tag = self.tag.replace(".js\"", &format!(".js?{}\"", &known[..8]));
            out = out.replace(&self.tag, &tag);
        } else if !self.tag.is_empty() {
            out = out.replace(&self.tag, "");
        }
        if self.forms {
            out = out.replace(FORM, &FORM.replace("\"/", &format!("\"{origin}/")));
        }
        Ok((out != html).then(|| out.into_bytes()))
    }
}

impl Info {
    pub(super) fn new(csp: String, export: Option<Export>, position: bool) -> Self {
        Self {
            csp,
            export,
            position,
            beside_editor: None,
            framed: BTreeMap::new(),
        }
    }

    pub(super) fn read(root: &Path) -> Option<Self> {
        let path = root.join(FILE);
        if !fs::symlink_metadata(&path).ok()?.is_file() {
            return None;
        }
        serde_json::from_slice(&fs::read(path).ok()?).ok()
    }

    /// What fits the pages of two builds, for as long as a folder holds some of
    /// both. `None` when `new` does.
    pub(crate) fn for_both(old: &[u8], new: &[u8]) -> Option<Vec<u8>> {
        let old: Self = serde_json::from_slice(old).ok()?;
        let mut both: Self = serde_json::from_slice(new).ok()?;
        let sources = |csp: &str, name: &str| -> Vec<String> {
            let mut found = csp.split("; ").filter_map(|d| d.split_once(' '));
            let (_, sources) = found.find(|(d, _)| *d == name).unwrap_or_default();
            sources.split(' ').map(str::to_owned).collect()
        };
        let merged = both.csp.split("; ").map(|directive| {
            let Some((name, _)) = directive.split_once(' ') else {
                return directive.to_owned();
            };
            let mut all = sources(&both.csp, name);
            // What a script may ask of this server is up to the new pages.
            if name != "connect-src" {
                let more = sources(&old.csp, name).into_iter();
                let more: Vec<_> = more.filter(|s| !s.is_empty() && !all.contains(s)).collect();
                all.extend(more);
            }
            if all.len() > 1 {
                all.retain(|source| source != "'none'");
            }
            format!("{name} {}", all.join(" "))
        });
        let csp = merged.collect::<Vec<_>>().join("; ");
        let position = both.position || old.position;
        let more = old
            .framed
            .keys()
            .any(|file| !both.framed.contains_key(file));
        if csp == both.csp && position == both.position && !more {
            return None;
        }
        for (file, policy) in old.framed {
            both.framed.entry(file).or_insert(policy);
        }
        both.csp = csp;
        both.position = position;
        serde_json::to_vec(&both).ok()
    }

    /// Whether the page in the folder `rel` is shown in a frame.
    pub(super) fn has_own_policy(&self, rel: &str) -> bool {
        let file = || format!("{rel}/index.html");
        !self.framed.is_empty() && self.framed.contains_key(file().trim_start_matches('/'))
    }

    /// The policy header for a page asked for on `host`.
    /// `editor` is the host that the editor is on.
    pub(super) fn policy(info: Option<&Self>, host: Option<&str>, editor: &str) -> HeaderValue {
        let Some(info) = info else { return CLOSED };
        let name = host.map(|host| host.split(':').next().unwrap_or(host).trim_end_matches('.'));
        let beside = name.is_none_or(|name| {
            name.eq_ignore_ascii_case(editor) || crate::http::is_loopback_host(name)
        });
        let csp = match &info.beside_editor {
            Some(closed) if beside => closed,
            _ => &info.csp,
        };
        if !csp.contains(HOST_PLACEHOLDER) {
            return HeaderValue::from_str(csp).unwrap_or(CLOSED);
        }
        let host = host.filter(|h| host_source(h));
        let csp = csp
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
    fn pages_of_two_builds_both_get_what_they_need() {
        let file = |csp: &str, position| {
            serde_json::to_vec(&Info::new(csp.into(), None, position)).unwrap()
        };
        let old = file(
            "default-src 'self'; script-src 'sha256-a'; connect-src 'self'; frame-src 'none'",
            true,
        );
        let new = file("default-src 'self'; script-src 'sha256-b'; connect-src https://a.test; frame-src https://b.test", false);
        let both: Info = serde_json::from_slice(&Info::for_both(&old, &new).unwrap()).unwrap();
        // What scripts may ask of this server is never more than the new pages need.
        assert_eq!(
            both.csp,
            "default-src 'self'; script-src 'sha256-b' 'sha256-a'; connect-src https://a.test; frame-src https://b.test"
        );
        assert!(both.position);
        assert!(Info::for_both(&new, &new).is_none());
        assert!(Info::for_both(b"{", &new).is_none());
    }

    #[test]
    fn the_host_is_filled_in_only_when_it_is_a_plain_name() {
        let info = Info::new(
            "default-src 'self'; connect-src {host}/metrics/s1 https://plausible.io".into(),
            None,
            false,
        );
        let policy = |host| {
            Info::policy(Some(&info), host, "cms.test")
                .to_str()
                .unwrap()
                .to_owned()
        };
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
        assert_eq!(Info::policy(None, Some("a.test"), "cms.test"), CLOSED);
    }
}
