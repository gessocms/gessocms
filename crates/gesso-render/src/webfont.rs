//! Font services a site may link to, and what each one needs.

use crate::sanitize::{sanitize_url, UrlKind};

/// A font service whose stylesheet a site may use.
#[derive(Debug, PartialEq, Eq)]
pub struct WebfontHost {
    /// Host of the stylesheet address people paste.
    pub host: &'static str,
    /// Hosts its stylesheets load from (some import a second one).
    pub styles: &'static [&'static str],
    /// Host of the font files when it is not `host`.
    pub files: Option<&'static str>,
    /// Its licence lets a site serve the files itself.
    pub self_host: bool,
}

pub const WEBFONT_HOSTS: &[WebfontHost] = &[
    WebfontHost {
        host: "fonts.googleapis.com",
        styles: &["fonts.googleapis.com"],
        files: Some("fonts.gstatic.com"),
        self_host: true,
    },
    WebfontHost {
        host: "fonts.bunny.net",
        styles: &["fonts.bunny.net"],
        files: None,
        self_host: true,
    },
    WebfontHost {
        host: "api.fontshare.com",
        styles: &["api.fontshare.com"],
        files: Some("cdn.fontshare.com"),
        self_host: true,
    },
    // Adobe Fonts may only be served from Adobe's own hosts.
    WebfontHost {
        host: "use.typekit.net",
        styles: &["p.typekit.net", "use.typekit.net"],
        files: None,
        self_host: false,
    },
];

/// The font service `href` belongs to, or `None` when it is not one of ours.
pub fn webfont_host(href: &str) -> Option<&'static WebfontHost> {
    let url = url::Url::parse(href).ok()?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    let host = url.host_str()?;
    WEBFONT_HOSTS.iter().find(|h| h.host == host)
}

/// Stylesheet address at a supported font service, over https.
pub fn sanitize_webfont_href(raw: &str) -> Option<String> {
    let href = sanitize_url(raw.trim(), UrlKind::Resource)?;
    (href.len() <= 2048 && webfont_host(&href).is_some()).then_some(href)
}

/// CSS `font-family` value used with the webfont.
pub fn sanitize_webfont_family(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 80 {
        return None;
    }
    gesso_core::css::sanitize_css("font-family", s).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_font_services_over_https() {
        for ok in [
            "https://fonts.googleapis.com/css2?family=Newsreader:wght@400;700&display=swap",
            "https://fonts.bunny.net/css?family=inter:400,700",
            "https://api.fontshare.com/v2/css?f[]=satoshi@400&display=swap",
            "https://use.typekit.net/abc1def.css",
        ] {
            assert_eq!(sanitize_webfont_href(ok).as_deref(), Some(ok));
        }
        for bad in [
            "http://fonts.googleapis.com/css2",
            "https://fonts.googleapis.com.evil.test/css2",
            "https://user@fonts.googleapis.com/css2",
            "https://fonts.googleapis.com:8443/css2",
            "https://evil.test/font.css",
            "//fonts.googleapis.com/css2",
        ] {
            assert_eq!(sanitize_webfont_href(bad), None, "{bad}");
        }
        assert_eq!(
            sanitize_webfont_family("Newsreader, serif").as_deref(),
            Some("Newsreader, serif")
        );
    }
}
