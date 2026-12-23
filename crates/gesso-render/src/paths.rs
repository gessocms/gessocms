//! Page path → URL path and output file helpers.

use crate::error::RenderError;
use std::path::{Component, Path, PathBuf};

pub(crate) fn is_home(slug: &str) -> bool {
    slug.trim_matches('/').is_empty() || slug == "index"
}

pub(crate) fn normalize_slug(slug: &str) -> String {
    if is_home(slug) {
        String::new()
    } else {
        slug.trim_matches('/').to_string()
    }
}

/// Public URL path with a trailing slash, except the site root which is `/`.
pub(crate) fn url_path(slug: &str) -> String {
    if is_home(slug) {
        "/".into()
    } else {
        format!("/{}/", slug.trim_matches('/'))
    }
}

/// Path of one page of a list: `blog`, then `blog/page/2`.
#[must_use]
pub fn page_path(slug: &str, page: u32) -> String {
    let slug = normalize_slug(slug);
    if page < 2 {
        return slug;
    }
    let up = if slug.is_empty() { "" } else { "/" };
    format!(
        "{slug}{up}{}/{page}",
        gesso_core::content::address::PAGINATION
    )
}

/// File path relative to the output folder (`index.html` or `about/index.html`).
pub(crate) fn rel_file(slug: &str) -> String {
    if is_home(slug) {
        "index.html".into()
    } else {
        format!("{}/index.html", slug.trim_matches('/'))
    }
}

/// Empty, `/` and `index` are the home page. Anything else has to be a path a
/// page can have.
pub(crate) fn validate_slug(slug: &str) -> Result<(), RenderError> {
    if is_home(slug) {
        return Ok(());
    }
    gesso_core::content::validate_path(slug.trim_matches('/'), false)
        .map_err(|_| RenderError::InvalidSlug(slug.into()))
}

/// Origin of a web address whose host is made of the characters host names and
/// IP addresses have. The URL parser also takes `;`, `*` and `,`, which mean
/// something else in a Content-Security-Policy, and names with an empty part.
pub fn plain_origin(url: &url::Url) -> Option<String> {
    let plain = match url.host()? {
        url::Host::Domain(host) => {
            // One dot at the end is allowed: it marks a complete name.
            let mut labels = host.strip_suffix('.').unwrap_or(host).split('.');
            labels.all(|label| {
                !label.is_empty()
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            })
        }
        url::Host::Ipv4(_) | url::Host::Ipv6(_) => true,
    };
    (plain && matches!(url.scheme(), "http" | "https")).then(|| url.origin().ascii_serialization())
}

/// `http://` or `https://` origin with no whitespace or control characters.
/// Empty is allowed: the site has no public address yet, so everything that
/// needs an absolute URL is left out instead of pointing somewhere wrong.
pub(crate) fn validate_base_url(raw: &str) -> Result<(), RenderError> {
    if raw.is_empty() {
        return Ok(());
    }
    if raw
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
    {
        return Err(RenderError::InvalidBaseUrl(raw.into()));
    }
    let Some((scheme, rest)) = raw.split_once("://") else {
        return Err(RenderError::InvalidBaseUrl(raw.into()));
    };
    if scheme != "http" && scheme != "https" {
        return Err(RenderError::InvalidBaseUrl(raw.into()));
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() || !host.chars().any(|c| c.is_ascii_alphanumeric()) {
        return Err(RenderError::InvalidBaseUrl(raw.into()));
    }
    Ok(())
}

/// Absolute URL of a page, or `None` while the site has no public address.
pub(crate) fn page_url(base: &str, slug: &str) -> Option<String> {
    (!base.is_empty()).then(|| site_href(base, &url_path(slug)))
}

/// `path` on the site: absolute when the public address is known, else
/// root-relative, which works wherever the files are served.
pub(crate) fn site_href(base: &str, path: &str) -> String {
    format!("{}{path}", base.trim_end_matches('/'))
}

/// Metadata URLs are web URLs. Resolve root-relative paths against the site origin.
pub(crate) fn metadata_url(raw: &str, base: &str) -> Option<String> {
    let sanitized = crate::sanitize::sanitize_url(raw, crate::sanitize::UrlKind::Resource)?;
    let absolute = if sanitized.starts_with('/') && !sanitized.starts_with("//") {
        url::Url::parse(base).ok()?.join(&sanitized).ok()?
    } else {
        let (scheme, _) = sanitized.split_once("://")?;
        if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
            return None;
        }
        url::Url::parse(&sanitized).ok()?
    };
    if absolute.host_str().is_none()
        || !absolute.username().is_empty()
        || absolute.password().is_some()
    {
        return None;
    }
    Some(absolute.into())
}

pub(crate) fn safe_join(root: &Path, rel: &str) -> Result<PathBuf, RenderError> {
    let mut dest = root.to_path_buf();
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(s) => dest.push(s),
            Component::CurDir => {}
            _ => return Err(RenderError::PathEscape(PathBuf::from(rel))),
        }
    }
    if !dest.starts_with(root) {
        return Err(RenderError::PathEscape(dest));
    }
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn home_paths() {
        assert_eq!(url_path(""), "/");
        assert_eq!(rel_file("index"), "index.html");
        assert_eq!(rel_file("about"), "about/index.html");
    }

    #[test]
    fn later_pages_of_a_list_stand_below_it() {
        assert_eq!(page_path("blog", 1), "blog");
        assert_eq!(page_path("blog", 2), "blog/page/2");
        assert_eq!(page_path("", 3), "page/3");
        assert_eq!(url_path(&page_path("index", 1)), "/");
    }

    #[test]
    fn urls_need_a_public_address() {
        assert_eq!(page_url("", "about"), None);
        assert_eq!(
            page_url("https://a.test/", "about").as_deref(),
            Some("https://a.test/about/")
        );
        assert_eq!(site_href("", "/feed.xml"), "/feed.xml");
    }

    #[test]
    fn rejects_dotdot() {
        assert!(validate_slug("../etc").is_err());
        assert!(validate_slug("ok/../../x").is_err());
    }

    #[test]
    fn slash_only_slug_is_home() {
        assert!(is_home("//"));
        assert!(is_home("/"));
        assert_eq!(rel_file("//"), "index.html");
        assert!(validate_slug("//").is_ok());
    }

    #[test]
    fn page_paths_follow_the_rules_of_the_core() {
        for ok in ["about", "a/b", "/docs/guide/first-steps/"] {
            assert!(validate_slug(ok).is_ok(), "{ok}");
        }
        for bad in ["-a-", "a-", "a//b", "A", "a/b/c/d/e/f/g"] {
            assert!(validate_slug(bad).is_err(), "{bad}");
        }
        assert_eq!(url_path("docs/guide"), "/docs/guide/");
        assert_eq!(rel_file("docs/guide"), "docs/guide/index.html");
    }

    #[test]
    fn base_url_rejects_newlines_and_non_http() {
        assert!(validate_base_url("https://example.com").is_ok());
        assert!(validate_base_url("").is_ok());
        assert!(validate_base_url("https://x.test\nDisallow: /").is_err());
        assert!(validate_base_url("javascript:alert(1)").is_err());
        assert!(validate_base_url("ftp://x.test").is_err());
    }
}
