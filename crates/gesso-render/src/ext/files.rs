//! Extra files written next to HTML: RSS, llms.txt, analytics.json.

use super::runtime::ExtensionRuntime;
use crate::escape::escape_xml_into;
use crate::model::{PageMeta, RenderNode, RenderNodeKind, RenderSite};
use crate::paths::{site_href, url_path};

/// Relative path and UTF-8 body for each extra file.
pub fn extra_files(site: &RenderSite, ext: &ExtensionRuntime) -> Vec<(String, String)> {
    let pages: Vec<PageMeta> = site.pages.iter().map(|p| PageMeta::of(site, p)).collect();
    extra_files_for(site, &pages, ext)
}

/// Same as [`extra_files`] with the pages given as metadata; `site.pages` is
/// not read.
pub(crate) fn extra_files_for(
    site: &RenderSite,
    pages: &[PageMeta],
    ext: &ExtensionRuntime,
) -> Vec<(String, String)> {
    let files = extra_names(ext).map(|name| {
        let body = match name {
            FEED => rss(site, pages, ext),
            LLMS => llms(site, pages, ext),
            _ => stats(pages),
        };
        (name.to_owned(), body)
    });
    files.collect()
}

const FEED: &str = "feed.xml";
const LLMS: &str = "llms.txt";
const STATS: &str = "analytics.json";

/// The names of those files. Each is there as long as its extension is on.
pub(crate) fn extra_names(ext: &ExtensionRuntime) -> impl Iterator<Item = &'static str> + '_ {
    let all = [
        ("rss-feed", FEED),
        ("llms-txt", LLMS),
        ("publish-stats", STATS),
    ];
    let on = all.into_iter().filter(|(id, _)| ext.is_enabled(id));
    on.map(|(_, name)| name)
}

fn rss(site: &RenderSite, pages: &[PageMeta], ext: &ExtensionRuntime) -> String {
    let limit = ext.int("rss-feed", "limit", 20).clamp(1, 100) as usize;
    let title = ext.str("rss-feed", "title", site.name.as_str());
    let desc = ext.str("rss-feed", "description", "");
    let mut out =
        String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\"><channel>");
    out.push_str("<title>");
    escape_xml_into(title, &mut out);
    out.push_str("</title><link>");
    let home = if site.base_url.is_empty() { "/" } else { "" };
    escape_xml_into(&site_href(&site.base_url, home), &mut out);
    out.push_str("</link><description>");
    escape_xml_into(desc, &mut out);
    out.push_str("</description>");
    if !site.lang.is_empty() {
        out.push_str("<language>");
        escape_xml_into(&site.lang, &mut out);
        out.push_str("</language>");
    }
    // Items have feeds of their own.
    let listed = pages
        .iter()
        .filter(|p| !p.noindex && !p.continued && p.section.is_none());
    for page in listed.take(limit) {
        let link = site_href(&site.base_url, &url_path(&page.slug));
        out.push_str("<item><title>");
        escape_xml_into(&page.title, &mut out);
        out.push_str("</title><link>");
        escape_xml_into(&link, &mut out);
        out.push_str("</link>");
        if let Some(d) = page.description.as_deref() {
            out.push_str("<description>");
            escape_xml_into(d, &mut out);
            out.push_str("</description>");
        }
        out.push_str("</item>");
    }
    out.push_str("</channel></rss>\n");
    out
}

fn llms(site: &RenderSite, pages: &[PageMeta], ext: &ExtensionRuntime) -> String {
    let include = ext.bool("llms-txt", "includeSummaries", true);
    let mut out = String::new();
    out.push_str("# ");
    out.push_str(&plain(&site.name));
    out.push('\n');
    let listed = pages
        .iter()
        .filter(|p| !p.noindex && !p.continued && !p.private);
    for page in listed {
        let url = site_href(&site.base_url, &url_path(&page.slug));
        out.push_str("- [");
        out.push_str(&plain(&page.title));
        out.push_str("](");
        out.push_str(&plain(&url));
        out.push(')');
        if include {
            if let Some(d) = page.description.as_deref() {
                out.push_str(": ");
                out.push_str(&plain(d));
            }
        }
        out.push('\n');
    }
    out
}

fn stats(pages: &[PageMeta]) -> String {
    let pages: Vec<&PageMeta> = pages
        .iter()
        .filter(|p| !p.continued && !p.private)
        .collect();
    let words_total: u64 = pages.iter().map(|p| u64::from(p.words)).sum();
    let list: Vec<_> = pages
        .iter()
        .map(|page| {
            serde_json::json!({
                "slug": page.slug,
                "title": page.title,
                "words": page.words,
                "headings": page.headings,
            })
        })
        .collect();
    serde_json::to_string(&serde_json::json!({
        "pages": list,
        "totals": { "pages": pages.len(), "words": words_total }
    }))
    .unwrap_or_else(|_| "{}".into())
}

pub(crate) fn heading_count(node: &RenderNode) -> u32 {
    let mut n = u32::from(node.kind == RenderNodeKind::Heading);
    if node.kind != RenderNodeKind::CollectionList {
        for child in &node.children {
            n = n.saturating_add(heading_count(child));
        }
    }
    n
}

fn plain(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace([']', '['], "")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext::ExtensionRuntime;
    use crate::model::{RenderNode, RenderNodeKind, RenderPage, RenderSite, Seo};
    use serde_json::json;

    fn site() -> RenderSite {
        let home = RenderPage::new(
            "p1",
            "",
            "Home",
            RenderNode::new("h", RenderNodeKind::Heading)
                .with_text("Hello there")
                .with_level(1),
        );
        let mut about = RenderPage::new(
            "p2",
            "about",
            "About",
            RenderNode::new("h", RenderNodeKind::Heading).with_text("About us"),
        );
        about.seo = Seo {
            description: Some("Who we are".into()),
            ..Seo::default()
        };
        let mut site = RenderSite::single(home);
        site.name = "Acme".into();
        site.pages.push(about);
        site
    }

    #[test]
    fn rss_and_llms_and_stats_are_written() {
        let cfg = json!({});
        let rt = ExtensionRuntime::load([
            ("rss-feed", &cfg),
            ("llms-txt", &cfg),
            ("publish-stats", &cfg),
        ]);
        let files = extra_files(&site(), &rt);
        let rss = files.iter().find(|(p, _)| p == "feed.xml").unwrap();
        assert!(rss.1.contains("<rss version=\"2.0\">"));
        assert!(rss.1.contains("https://example.com/about/"));
        assert!(!rss.1.contains("<script"));
        let llms = files.iter().find(|(p, _)| p == "llms.txt").unwrap();
        assert!(llms.1.contains("# Acme"));
        assert!(llms.1.contains("Who we are"));
        let stats = files.iter().find(|(p, _)| p == "analytics.json").unwrap();
        assert!(stats.1.contains("\"words\""));
        assert!(!stats.1.contains("<"));
    }

    #[test]
    fn noindex_pages_are_omitted_from_feeds() {
        let mut s = site();
        s.pages[0].seo.noindex = true;
        let cfg = json!({});
        let rt = ExtensionRuntime::load([("rss-feed", &cfg), ("llms-txt", &cfg)]);
        let files = extra_files(&s, &rt);
        let rss = &files.iter().find(|(p, _)| p == "feed.xml").unwrap().1;
        assert!(!rss.contains("<item><title>Home"));
        assert!(rss.contains("<item><title>About"));
    }
}
