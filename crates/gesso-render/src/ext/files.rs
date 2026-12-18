//! Extra files written next to HTML: RSS, llms.txt, analytics.json.

use super::html::count_words;
use super::runtime::ExtensionRuntime;
use crate::escape::escape_xml_into;
use crate::model::{RenderNode, RenderNodeKind, RenderSite};
use crate::paths::url_path;

/// Relative path and UTF-8 body for each extra file.
pub fn extra_files(site: &RenderSite, ext: &ExtensionRuntime) -> Vec<(String, String)> {
    let mut files = Vec::new();
    if ext.is_enabled("rss-feed") {
        files.push(("feed.xml".into(), rss(site, ext)));
    }
    if ext.is_enabled("llms-txt") {
        files.push(("llms.txt".into(), llms(site, ext)));
    }
    if ext.is_enabled("publish-stats") {
        files.push(("analytics.json".into(), stats(site)));
    }
    files
}

fn rss(site: &RenderSite, ext: &ExtensionRuntime) -> String {
    let limit = ext.int("rss-feed", "limit", 20).clamp(1, 100) as usize;
    let title = ext.str("rss-feed", "title", site.name.as_str());
    let desc = ext.str("rss-feed", "description", "");
    let origin = site.base_url.trim_end_matches('/');
    let mut out =
        String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<rss version=\"2.0\"><channel>");
    out.push_str("<title>");
    escape_xml_into(title, &mut out);
    out.push_str("</title><link>");
    escape_xml_into(origin, &mut out);
    out.push_str("</link><description>");
    escape_xml_into(desc, &mut out);
    out.push_str("</description>");
    for page in site.pages.iter().filter(|p| !p.seo.noindex).take(limit) {
        let link = format!("{origin}{}", url_path(&page.slug));
        out.push_str("<item><title>");
        escape_xml_into(&page.title, &mut out);
        out.push_str("</title><link>");
        escape_xml_into(&link, &mut out);
        out.push_str("</link>");
        if let Some(d) = page.seo.description.as_deref().filter(|s| !s.is_empty()) {
            out.push_str("<description>");
            escape_xml_into(d, &mut out);
            out.push_str("</description>");
        }
        out.push_str("</item>");
    }
    out.push_str("</channel></rss>\n");
    out
}

fn llms(site: &RenderSite, ext: &ExtensionRuntime) -> String {
    let include = ext.bool("llms-txt", "includeSummaries", true);
    let origin = site.base_url.trim_end_matches('/');
    let mut out = String::new();
    out.push_str("# ");
    out.push_str(&plain(&site.name));
    out.push('\n');
    for page in site.pages.iter().filter(|p| !p.seo.noindex) {
        let url = format!("{origin}{}", url_path(&page.slug));
        out.push_str("- [");
        out.push_str(&plain(&page.title));
        out.push_str("](");
        out.push_str(&plain(&url));
        out.push(')');
        if include {
            if let Some(d) = page.seo.description.as_deref().filter(|s| !s.is_empty()) {
                out.push_str(": ");
                out.push_str(&plain(d));
            }
        }
        out.push('\n');
    }
    out
}

fn stats(site: &RenderSite) -> String {
    let mut pages = Vec::new();
    let mut words_total: u64 = 0;
    for page in &site.pages {
        let words = count_words(&page.tree);
        words_total += u64::from(words);
        pages.push(serde_json::json!({
            "slug": page.slug,
            "title": page.title,
            "words": words,
            "headings": heading_count(&page.tree),
        }));
    }
    serde_json::to_string(&serde_json::json!({
        "pages": pages,
        "totals": { "pages": site.pages.len(), "words": words_total }
    }))
    .unwrap_or_else(|_| "{}".into())
}

fn heading_count(node: &RenderNode) -> u32 {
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
