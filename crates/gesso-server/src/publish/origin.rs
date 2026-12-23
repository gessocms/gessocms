//! The public address and language of a site.
//!
//! The address is the owner's Public URL setting, else `GESSO_SITE_URL`, else
//! the site's domain. A site that only has the `localhost` placeholder domain
//! has no public address: nothing absolute is written for it, because a made-up
//! address in a canonical link or sitemap is worse than none.

use gesso_core::content::Site;
use serde_json::Value;
use std::net::{Ipv4Addr, Ipv6Addr};

/// Keys in `sites.settings_json`.
pub(crate) const URL_KEY: &str = "base_url";
pub(crate) const LANG_KEY: &str = "lang";
pub(crate) const SEARCH_KEY: &str = "search";
const DEFAULT_LANG: &str = "en";

/// Origin for absolute URLs, without a trailing slash; empty when unknown.
/// `flag` wins over the setting, which wins over `default` (`GESSO_SITE_URL`).
pub(crate) fn public_url(site: &Site, flag: Option<&str>, default: Option<&str>) -> String {
    if let Some(flag) = flag.filter(|f| !f.is_empty()) {
        return flag.trim_end_matches('/').to_owned();
    }
    configured(site)
        .or_else(|| default.and_then(|d| parse_public_url(d).ok()))
        .or_else(|| parse_public_url(&site.domain).ok())
        .unwrap_or_default()
}

/// The owner's Public URL setting.
pub(crate) fn configured(site: &Site) -> Option<String> {
    let raw = site.settings.get(URL_KEY)?.as_str()?;
    parse_public_url(raw).ok()
}

pub(crate) fn language(site: &Site) -> String {
    site.settings
        .get(LANG_KEY)
        .and_then(Value::as_str)
        .and_then(parse_language)
        .unwrap_or_else(|| DEFAULT_LANG.into())
}

/// Whether the site publishes `search.json`.
pub(crate) fn searchable(site: &Site) -> bool {
    site.settings.get(SEARCH_KEY) == Some(&Value::Bool(true))
}

/// An `https://` or `http://` origin other people can reach. A missing scheme
/// means `https`. The site is served from the root of its host, so a path is
/// refused instead of being dropped silently.
pub fn parse_public_url(raw: &str) -> Result<String, &'static str> {
    const SHAPE: &str = "Enter an address like https://www.example.com.";
    let raw = raw.trim();
    // The URL parser would silently drop line breaks and tabs.
    if raw.is_empty() || raw.len() > 300 || raw.chars().any(char::is_control) {
        return Err(SHAPE);
    }
    let full = if raw.contains("://") {
        raw.to_owned()
    } else {
        format!("https://{raw}")
    };
    let mut url = url::Url::parse(&full).map_err(|_| SHAPE)?;
    gesso_render::plain_origin(&url).ok_or(SHAPE)?;
    // `example.com.` is the same place, but another origin for a browser.
    if let Some(host) = url.host_str().and_then(|host| host.strip_suffix('.')) {
        let host = host.to_owned();
        url.set_host(Some(&host)).map_err(|_| SHAPE)?;
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("Leave the user name and password out of the address.");
    }
    if url.path() != "/" || url.query().is_some() || url.fragment().is_some() {
        return Err("Use only the address of the site, without a path after the domain.");
    }
    let private = match url.host().ok_or(SHAPE)? {
        url::Host::Domain(d) => d == "localhost" || d.ends_with(".localhost"),
        url::Host::Ipv4(ip) => ip.is_loopback() || ip == Ipv4Addr::UNSPECIFIED,
        url::Host::Ipv6(ip) => ip.is_loopback() || ip == Ipv6Addr::UNSPECIFIED,
    };
    if private {
        return Err("That address only works on this computer. Enter the one visitors will use.");
    }
    Ok(url.origin().ascii_serialization())
}

/// A BCP 47 language tag such as `en` or `pt-BR`.
pub(crate) fn parse_language(raw: &str) -> Option<String> {
    let raw = raw.trim();
    let mut parts = raw.split('-');
    let primary = parts.next()?;
    let ok = raw.len() <= 35
        && (2..=3).contains(&primary.len())
        && primary.bytes().all(|b| b.is_ascii_alphabetic())
        && parts
            .all(|p| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()));
    ok.then(|| raw.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn site(domain: &str, settings: Value) -> Site {
        Site {
            id: String::new(),
            name: "Acme".into(),
            domain: domain.into(),
            settings: settings.as_object().unwrap().clone(),
            created_at: 0,
        }
    }

    #[test]
    fn the_setting_wins_then_the_default_then_a_real_domain() {
        let set = site("acme.test", json!({"base_url": "https://www.acme.test"}));
        let unset = site("acme.test", json!({}));
        let default = Some("https://env.test");
        assert_eq!(public_url(&set, None, default), "https://www.acme.test");
        assert_eq!(public_url(&unset, None, default), "https://env.test");
        assert_eq!(public_url(&unset, None, None), "https://acme.test");
        assert_eq!(
            public_url(&set, Some("https://flag.test/"), default),
            "https://flag.test"
        );
    }

    #[test]
    fn the_placeholder_domain_is_not_an_address() {
        for domain in ["localhost", "localhost:4848", "127.0.0.1:4848"] {
            assert_eq!(
                public_url(&site(domain, json!({})), None, None),
                "",
                "{domain}"
            );
        }
        let stale = site("localhost", json!({"base_url": "https://localhost"}));
        assert_eq!(public_url(&stale, None, None), "");
    }

    #[test]
    fn public_urls_are_checked_and_normalized() {
        for (raw, want) in [
            ("https://www.Example.com/", "https://www.example.com"),
            ("example.com", "https://example.com"),
            ("http://shop.test:8080", "http://shop.test:8080"),
            ("https://example.com.", "https://example.com"),
            (
                "  https://münchen.example ",
                "https://xn--mnchen-3ya.example",
            ),
        ] {
            assert_eq!(parse_public_url(raw).as_deref(), Ok(want), "{raw}");
        }
        for bad in [
            "",
            "ftp://example.com",
            "javascript:alert(1)",
            "https://user:pw@example.com",
            "https://example.com/blog",
            "https://example.com/?a=1",
            "https://exa mple.com",
            "https://example.com\nx",
            "https://example.com;script-src",
            "https://*.example.com",
            "https://a,b.example.com",
            "https://a..test",
            "https://.a.test",
            "https://a.test..",
            "http://localhost:4848",
            "https://localhost.",
            "https://app.localhost.",
            "http://127.0.0.1",
            "http://127.0.0.1.",
            "https://[::1]",
            "0.0.0.0",
        ] {
            assert!(parse_public_url(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn languages_are_bcp_47_tags() {
        for ok in ["en", "pt-BR", "zh-Hant-TW", "fil"] {
            assert_eq!(parse_language(ok).as_deref(), Some(ok));
        }
        for bad in [
            "",
            "e",
            "english",
            "en_US",
            "en-",
            "en\" onload",
            "en-toolongpart",
        ] {
            assert_eq!(parse_language(bad), None, "{bad}");
        }
        assert_eq!(language(&site("a.test", json!({"lang": "de"}))), "de");
        assert_eq!(language(&site("a.test", json!({"lang": "<x>"}))), "en");
    }
}
