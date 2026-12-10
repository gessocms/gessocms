//! `sitemap.xml` for the published site.

use crate::escape::escape_xml_into;
use crate::model::Site;
use crate::paths::url_path;

/// Build a sitemap. Pages with `seo.noindex` are omitted.
#[must_use]
pub fn render_sitemap(site: &Site) -> String {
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
    use crate::model::{Node, NodeKind, Page, Seo};

    #[test]
    fn skips_noindex_and_escapes_loc() {
        let mut page = Page::new("p", "about", "About", Node::new("n", NodeKind::Section));
        page.updated_at = Some("2026-12-10".into());
        let mut hidden = Page::new("q", "secret", "Secret", Node::new("n", NodeKind::Section));
        hidden.seo = Seo {
            noindex: true,
            ..Seo::default()
        };
        let mut site = Site::single(page);
        site.pages.push(hidden);
        let xml = render_sitemap(&site);
        assert!(xml.contains("https://example.com/about/"));
        assert!(xml.contains("<lastmod>2026-12-10</lastmod>"));
        assert!(!xml.contains("/secret/"));
    }
}
