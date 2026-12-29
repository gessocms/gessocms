//! `sitemap.xml` for the published site. One that would hold more addresses
//! than search engines read becomes a list of several.

use crate::escape::escape_xml_into;
use crate::model::{PageMeta, RenderSite};
use crate::paths::{metadata_url, page_url, site_href};

/// Most addresses the sitemap protocol allows in one file.
pub const MAX_URLS: usize = 50_000;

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
pub(crate) fn files(site: &RenderSite, pages: &[PageMeta]) -> Vec<(String, String)> {
    split(site, pages, MAX_URLS)
}

fn split(site: &RenderSite, pages: &[PageMeta], max: usize) -> Vec<(String, String)> {
    let base_url = &site.base_url;
    let listed = listed(base_url, pages);
    // Each language has a file of its own, or several.
    let mut parts: Vec<(String, Vec<_>)> = Vec::new();
    if site.languages.is_empty() {
        let chunks = listed.chunks(max).enumerate();
        parts.extend(chunks.map(|(n, part)| (format!("sitemap-{}.xml", n + 1), part.to_vec())));
    }
    for language in &site.languages {
        let own = listed.iter().filter(|(_, page)| {
            site.language_at(&page.slug).map(|l| &l.folder) == Some(&language.folder)
        });
        let own: Vec<_> = own.cloned().collect();
        let name = language.lang.to_ascii_lowercase();
        parts.extend(own.chunks(max).enumerate().map(|(n, part)| {
            let nr = match n {
                0 => String::new(),
                n => format!("-{}", n + 1),
            };
            (format!("sitemap-{name}{nr}.xml"), part.to_vec())
        }));
    }
    if listed.len() <= max && parts.len() < 2 {
        return vec![("sitemap.xml".into(), urlset(&listed))];
    }
    let mut files = Vec::new();
    let mut index = format!("{HEAD}<sitemapindex {XMLNS}>");
    for (name, part) in parts {
        index.push_str("\n<sitemap><loc>");
        escape_xml_into(&site_href(base_url, &format!("/{name}")), &mut index);
        index.push_str("</loc>");
        let newest = part.iter().filter_map(|(_, page)| page.updated_at.as_ref());
        lastmod(newest.max(), &mut index);
        index.push_str("</sitemap>");
        files.push((name, urlset(&part)));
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
        entry(location, page, &mut out);
    }
    out.push_str("\n</urlset>\n");
    out
}

fn entry(location: &str, page: &PageMeta, out: &mut String) {
    out.push_str("\n<url><loc>");
    escape_xml_into(location, out);
    out.push_str("</loc>");
    lastmod(page.updated_at.as_ref(), out);
    out.push_str("</url>");
}

/// What `sitemap.xml` says of one page. `None` when it leaves the page out.
#[must_use]
pub fn sitemap_entry(base_url: &str, page: &PageMeta) -> Option<String> {
    let (location, page) = listed(base_url, std::slice::from_ref(page)).pop()?;
    let mut out = String::new();
    entry(&location, page, &mut out);
    Some(out)
}

/// `sitemap.xml` of a site in one language, out of what [`sitemap_entry`] gave
/// for its pages, at most [`MAX_URLS`] of them.
#[must_use]
pub fn sitemap_of(entries: &str) -> String {
    format!("{HEAD}<urlset {XMLNS}>{entries}\n</urlset>\n")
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
        let mut site = RenderSite::single(RenderPage::new(
            "x",
            "x",
            "x",
            RenderNode::new("n", RenderNodeKind::Section),
        ));
        site.base_url = base.into();
        assert_eq!(split(&site, &pages, 4).len(), 1, "later pages do not count");
        let files = split(&site, &pages, 3);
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
    fn each_language_has_its_own_file() {
        let mut site = RenderSite::single(RenderPage::new(
            "x",
            "x",
            "x",
            RenderNode::new("n", RenderNodeKind::Section),
        ));
        site.base_url = "https://a.test".into();
        let language = |lang: &str, folder: &str| crate::SiteLanguage {
            lang: lang.into(),
            folder: folder.into(),
            name: lang.into(),
            home: true,
        };
        site.languages = vec![
            language("en", ""),
            language("pt-BR", "pt-br"),
            language("de", "de"),
        ];
        let page = |slug: &str| PageMeta {
            slug: slug.into(),
            ..PageMeta::default()
        };
        let pages = [page("a"), page("b"), page("pt-br"), page("pt-br/a")];
        let files = split(&site, &pages, 9);
        let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            ["sitemap.xml", "sitemap-en.xml", "sitemap-pt-br.xml"]
        );
        assert!(files[2].1.contains("/pt-br/a/") && !files[1].1.contains("pt-br"));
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
