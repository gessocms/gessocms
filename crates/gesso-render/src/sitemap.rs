//! `sitemap.xml` for the published site.

use crate::escape::escape_xml_into;
use crate::model::RenderSite;
use crate::paths::url_path;

/// Build a sitemap. Pages with `seo.noindex` are omitted.
#[must_use]
pub fn render_sitemap(site: &RenderSite) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">",
    );
    let base = site.base_url.trim_end_matches('/');
    for page in &site.pages {
        if page.seo.noindex {
            continue;
        }
        out.push_str("\n<url><loc>");
        escape_xml_into(base, &mut out);
        escape_xml_into(&url_path(&page.slug), &mut out);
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
}
