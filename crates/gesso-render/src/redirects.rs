//! Robots.txt and static redirect pages written next to the sitemap.

use crate::escape::escape_attr_into;
use crate::model::RenderSite;
use crate::paths::site_href;

/// `robots.txt` pointing crawlers at this site's sitemap, which needs a
/// public address.
#[must_use]
pub fn render_robots(site: &RenderSite) -> String {
    let mut out = String::from("User-agent: *\nAllow: /\n");
    if !site.base_url.is_empty() {
        out.push_str("Sitemap: ");
        out.push_str(&site_href(&site.base_url, "/sitemap.xml"));
        out.push('\n');
    }
    out
}

/// Netlify-style `_redirects` body: both `/slug` and `/slug/` to `target`.
/// An empty source is the front page. That redirect is temporary, because the
/// front page of a site is never gone for good.
#[must_use]
pub fn render_redirect_rules<'a, I>(pairs: I) -> String
where
    I: IntoIterator<Item = (&'a str, &'a str)>,
{
    let mut rules = String::new();
    for (source, target) in pairs {
        if source.is_empty() {
            rules.push_str("/ ");
            rules.push_str(target);
            rules.push_str(" 302!\n");
            continue;
        }
        rules.push('/');
        rules.push_str(source);
        rules.push(' ');
        rules.push_str(target);
        rules.push_str(" 301!\n/");
        rules.push_str(source);
        rules.push_str("/ ");
        rules.push_str(target);
        rules.push_str(" 301!\n");
    }
    rules
}

/// Script-free HTML refresh for hosts that ignore `_redirects`.
#[must_use]
pub fn render_redirect_html(target: &str) -> String {
    let mut html = String::from(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Page moved</title>\
         <meta name=\"robots\" content=\"noindex\"><meta http-equiv=\"refresh\" content=\"0;url=",
    );
    escape_attr_into(target, &mut html);
    html.push_str("\"><link rel=\"canonical\" href=\"");
    escape_attr_into(target, &mut html);
    html.push_str("\"></head><body><a href=\"");
    escape_attr_into(target, &mut html);
    html.push_str("\">Continue to the new page</a></body></html>");
    html
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{RenderNode, RenderNodeKind, RenderPage};

    #[test]
    fn robots_points_at_the_sitemap() {
        let site = RenderSite::single(RenderPage::new(
            "p",
            "",
            "Home",
            RenderNode::new("n", RenderNodeKind::Section),
        ));
        let robots = render_robots(&site);
        assert!(robots.contains("User-agent: *"));
        assert!(robots.contains("Sitemap: https://example.com/sitemap.xml"));
    }

    #[test]
    fn redirect_rules_cover_slash_and_bare_paths() {
        let rules = render_redirect_rules([("old-about", "/about/")]);
        assert!(rules.contains("/old-about /about/ 301!"));
        assert!(rules.contains("/old-about/ /about/ 301!"));
    }

    #[test]
    fn redirect_html_is_script_free_and_escapes_the_target() {
        let html = render_redirect_html("/about/\"><script>");
        assert!(html.contains("0;url=/about/&quot;&gt;&lt;script&gt;"));
        assert!(!html.contains("<script"));
        assert!(html.contains("noindex"));
    }
}
