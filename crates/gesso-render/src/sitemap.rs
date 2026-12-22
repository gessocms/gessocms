//! `sitemap.xml` for the published site.

use crate::escape::escape_xml_into;
use crate::model::{PageMeta, RenderSite};
use crate::paths::{metadata_url, page_url};

/// Build a sitemap of indexable pages that use their own canonical URL.
#[must_use]
pub fn render_sitemap(site: &RenderSite) -> String {
    let pages: Vec<PageMeta> = site.pages.iter().map(|p| PageMeta::of(site, p)).collect();
    sitemap(&site.base_url, &pages)
}

pub(crate) fn sitemap(base_url: &str, pages: &[PageMeta]) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">",
    );
    for page in pages.iter().filter(|p| !p.noindex) {
        let Some(location) = page_url(base_url, &page.slug) else {
            continue;
        };
        let canonical = page
            .canonical
            .as_deref()
            .and_then(|url| metadata_url(url, base_url));
        if canonical.is_some() && canonical != metadata_url(&location, base_url) {
            continue;
        }
        out.push_str("\n<url><loc>");
        escape_xml_into(&location, &mut out);
        out.push_str("</loc>");
        if let Some(ts) = &page.updated_at {
            out.push_str("<lastmod>");
            escape_xml_into(ts, &mut out);
            out.push_str("</lastmod>");
        }
        out.push_str("</url>");
    }
    out.push_str("\n</urlset>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{RenderNode, RenderNodeKind, RenderPage, Seo};

    #[test]
    fn skips_noindex_and_escapes_loc() {
        let mut page = RenderPage::new(
            "p",
            "about",
            "About",
            RenderNode::new("n", RenderNodeKind::Section),
        );
        page.updated_at = Some("2026-12-10".into());
        let mut hidden = RenderPage::new(
            "q",
            "secret",
            "Secret",
            RenderNode::new("n", RenderNodeKind::Section),
        );
        hidden.seo = Seo {
            noindex: true,
            ..Seo::default()
        };
        let mut site = RenderSite::single(page);
        site.pages.push(hidden);
        let xml = render_sitemap(&site);
        assert!(xml.contains("https://example.com/about/"));
        assert!(xml.contains("<lastmod>2026-12-10</lastmod>"));
        assert!(!xml.contains("/secret/"));
    }

    #[test]
    fn includes_only_pages_with_self_canonical_urls() {
        let make_page = |slug: &str, canonical: &str| {
            let mut page = RenderPage::new(
                slug,
                slug,
                slug,
                RenderNode::new("n", RenderNodeKind::Section),
            );
            page.seo.canonical = Some(canonical.into());
            page
        };
        let mut site = RenderSite::single(make_page("self", "/self/"));
        site.pages
            .push(make_page("alias", "https://example.com/self/"));
        site.pages
            .push(make_page("external", "https://other.example/external/"));
        site.pages.push(make_page("invalid", "javascript:alert(1)"));
        let xml = render_sitemap(&site);
        assert!(xml.contains("<loc>https://example.com/self/</loc>"));
        assert!(xml.contains("<loc>https://example.com/invalid/</loc>"));
        assert!(!xml.contains("/alias/"));
        assert!(!xml.contains("/external/"));
    }
}
