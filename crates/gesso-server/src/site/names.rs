//! The names under which visitors have reached the site since this start.
//!
//! An address in the settings says where the site will be. Whether a domain
//! already leads here shows once somebody comes by its name.

use axum::http::{header, HeaderMap, Uri};
use std::sync::RwLock;

/// Room for a domain with and without `www`, and for names that nobody asked
/// about. The oldest goes first.
const MOST: usize = 8;
/// The longest name that DNS has.
const LONGEST: usize = 253;

#[derive(Default)]
pub(crate) struct Names(RwLock<Vec<String>>);

impl Names {
    /// Somebody got something of the site by the name in this request.
    pub(super) fn heard(&self, uri: &Uri, headers: &HeaderMap) {
        let header = headers.get(header::HOST).and_then(|v| v.to_str().ok());
        let Some(name) = uri.authority().map(|a| a.as_str()).or(header) else {
            return;
        };
        let name = bare(name);
        if name.is_empty() || name.len() > LONGEST || self.has(name) {
            return;
        }
        let mut names = self.0.write().unwrap_or_else(|e| e.into_inner());
        if names.len() >= MOST {
            names.remove(0);
        }
        names.push(name.to_ascii_lowercase());
    }

    /// `name` as in an address, with or without a port.
    pub(crate) fn has(&self, name: &str) -> bool {
        let names = self.0.read().unwrap_or_else(|e| e.into_inner());
        names
            .iter()
            .any(|known| known.eq_ignore_ascii_case(bare(name)))
    }
}

fn bare(authority: &str) -> &str {
    let name = match authority.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => authority,
    };
    name.strip_suffix('.').unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_few_names_that_visitors_used() {
        let names = Names::default();
        let come = |name: &str| {
            let headers = HeaderMap::from_iter([(header::HOST, name.parse().unwrap())]);
            names.heard(&Uri::from_static("/"), &headers);
        };
        come("WWW.Example.com:443");
        assert!(names.has("www.example.com") && names.has("www.example.com:443"));
        assert!(!names.has("example.com"));
        for n in 0..MOST {
            come(&format!("n{n}.test"));
            come(&format!("n{n}.test"));
        }
        assert!(!names.has("www.example.com") && names.has("n0.test"));
        come(&"a".repeat(LONGEST + 1));
        assert!(names.has("n0.test"));
        // HTTP/2 has the name in the address.
        names.heard(&Uri::from_static("https://two.test/"), &HeaderMap::new());
        assert!(names.has("two.test"));
    }
}
