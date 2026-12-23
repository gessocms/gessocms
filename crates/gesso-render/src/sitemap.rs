//! `sitemap.xml` for the published site. One that would hold more addresses
//! than search engines read becomes a list of several.

use crate::escape::escape_xml_into;
use crate::model::{PageMeta, RenderSite};
use crate::paths::{metadata_url, page_url, site_href};

/// Most addresses the sitemap protocol allows in one file.
const MAX_URLS: usize = 50_000;

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n";
const XMLNS: &str = "xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\"";

/// Build a sitemap of indexable pages that use their own canonical URL.
#[must_use]
pub fn render_sitemap(site: &RenderSite) -> String {
    let pages: Vec<PageMeta> = site.pages.iter().map(|p| PageMeta::of(site, p)).collect();
    sitemap(&site.base_url, &pages)
}

fn sitemap(base_url: &str, pages: &[PageMeta]) -> String {
    urlset(&listed(base_url, pages))
}

/// `sitemap.xml`, and the files it names when there are too many addresses.
pub(crate) fn files(base_url: &str, pages: &[PageMeta]) -> Vec<(String, String)> {
    split(base_url, pages, MAX_URLS)
}

fn split(base_url: &str, pages: &[PageMeta], max: usize) -> Vec<(String, String)> {
    let listed = listed(base_url, pages);
    if listed.len() <= max {
        return vec![("sitemap.xml".into(), urlset(&listed))];
    }
    let mut files = Vec::new();
    let mut index = format!("{HEAD}<sitemapindex {XMLNS}>");
    for (n, part) in listed.chunks(max).enumerate() {
        let name = format!("sitemap-{}.xml", n + 1);
        index.push_str("\n<sitemap><loc>");
        escape_xml_into(&site_href(base_url, &format!("/{name}")), &mut index);
        index.push_str("</loc>");
        let newest = part.iter().filter_map(|(_, page)| page.updated_at.as_ref());
        lastmod(newest.max(), &mut index);
        index.push_str("</sitemap>");
        files.push((name, urlset(part)));
    }
    index.push_str("\n</sitemapindex>\n");
    files.insert(0, ("sitemap.xml".into(), index));
    files
}

/// Pages a search engine should know, with their addresses.
fn listed<'p>(base_url: &str, pages: &'p [PageMeta]) -> Vec<(String, &'p PageMeta)> {
    let indexed = pages.iter().filter(|p| !p.noindex && !p.continued);
    let listed = indexed.filter_map(|page| {
        let location = page_url(base_url, &page.slug)?;
        let canonical = page
            .canonical
            .as_deref()
            .and_then(|url| metadata_url(url, base_url));
        let own = canonical.is_none() || canonical == metadata_url(&location, base_url);
        own.then_some((location, page))
    });
    listed.collect()
}

fn lastmod(at: Option<&String>, out: &mut String) {
    if let Some(at) = at {
        out.push_str("<lastmod>");
        escape_xml_into(at, out);
        out.push_str("</lastmod>");
    }
}

fn urlset(pages: &[(String, &PageMeta)]) -> String {
    let mut out = format!("{HEAD}<urlset {XMLNS}>");
    for (location, page) in pages {
        out.push_str("\n<url><loc>");
        escape_xml_into(location, &mut out);
        out.push_str("</loc>");
        lastmod(page.updated_at.as_ref(), &mut out);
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
    fn too_many_addresses_are_split_over_files() {
        let page = |n: u32| PageMeta {
            slug: format!("p{n}"),
            updated_at: Some(format!("2026-12-0{n}")),
            ..PageMeta::default()
        };
        let mut pages: Vec<PageMeta> = (1..=5).map(page).collect();
        pages[4].continued = true;
        let base = "https://a.test";
        assert_eq!(split(base, &pages, 4).len(), 1, "later pages do not count");
        let files = split(base, &pages, 3);
        let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["sitemap.xml", "sitemap-1.xml", "sitemap-2.xml"]);
        assert!(files[0].1.contains("<sitemapindex xmlns="));
        assert!(files[0].1.contains(
            "<sitemap><loc>https://a.test/sitemap-1.xml</loc><lastmod>2026-12-03</lastmod></sitemap>"
        ));
        assert_eq!(files[1].1.matches("<url>").count(), 3);
        assert!(files[2].1.contains("<loc>https://a.test/p4/</loc>"));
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
