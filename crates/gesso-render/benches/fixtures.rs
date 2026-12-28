//! Shared page/site builders for Criterion and the JSON suite.

use gesso_render::{RenderNode, RenderNodeKind, RenderPage, RenderSite, Seo};

pub fn count_nodes(node: &RenderNode) -> usize {
    1 + node.children.iter().map(count_nodes).sum::<usize>()
}

fn styled_section(id: impl Into<String>) -> RenderNode {
    RenderNode::new(id, RenderNodeKind::Section)
        .with_style_prop("display", "flex")
        .with_style_prop("flex-direction", "column")
        .with_style_prop("gap", "16px")
        .with_style_prop("padding", "24px")
}

fn heading(id: impl Into<String>, text: impl Into<String>) -> RenderNode {
    RenderNode::new(id, RenderNodeKind::Heading)
        .with_text(text)
        .with_level(2)
        .with_style_prop("font-size", "24px")
        .with_style_prop("color", "#111111")
}

/// `sections` groups of `per_section` headings, plus the root. ~10 / ~80 / ~500 nodes.
pub fn page_tree(sections: usize, per_section: usize) -> RenderNode {
    let mut children = Vec::with_capacity(sections);
    for i in 0..sections {
        let mut section = styled_section(format!("s{i}"));
        for j in 0..per_section {
            section = section.with_child(heading(format!("h{i}-{j}"), format!("Heading {i}-{j}")));
        }
        children.push(section);
    }
    RenderNode::new("root", RenderNodeKind::Container).with_children(children)
}

pub fn page(id: &str, slug: &str, title: &str, tree: RenderNode) -> RenderPage {
    RenderPage::new(id, slug, title, tree)
}

pub fn small_page() -> RenderPage {
    page("small", "", "Small", page_tree(2, 4))
}

pub fn medium_page() -> RenderPage {
    page("medium", "medium", "Medium", page_tree(8, 9))
}

pub fn large_page() -> RenderPage {
    page("large", "large", "Large", page_tree(50, 10))
}

pub fn seo_page() -> RenderPage {
    let mut page = page("seo", "about", "About", page_tree(3, 4));
    page.seo = Seo {
        title: Some("About | Acme".into()),
        description: Some("A quiet CMS for people who like their sites fast.".into()),
        canonical: Some("https://example.com/about/".into()),
        noindex: false,
        social_title: Some("About Acme".into()),
        social_description: Some("Design visually. Publish static HTML.".into()),
        social_image: Some("https://example.com/og.png".into()),
        metadata_enabled: true,
        ..Seo::default()
    };
    page
}

pub fn site_with(pages: Vec<RenderPage>) -> RenderSite {
    RenderSite {
        name: "bench".into(),
        base_url: "https://example.com".into(),
        lang: "en".into(),
        languages: vec![],
        folder: String::new(),
        mirrored: false,
        zone: Default::default(),
        pages,
        collections: vec![],
        favicon: None,
        webfont_href: None,
        webfont_family: None,
        head_html: None,
        code: Default::default(),
        head: Default::default(),
        shell: Default::default(),
        feeds: vec![],
        search: false,
        lookup: false,
    }
}

/// 100 published pages: home plus 99 inner pages, a few noindex, a few with SEO.
pub fn site_100_pages() -> RenderSite {
    let mut pages = Vec::with_capacity(100);
    pages.push(small_page());
    for i in 1..100 {
        let slug = format!("p{i:03}");
        let mut page = page(&slug, &slug, &format!("Page {i}"), page_tree(2, 3));
        page.updated_at = Some("2026-12-18".into());
        match i % 11 {
            0 => page.seo.noindex = true,
            1 => {
                page.seo.description = Some(format!("Description for page {i}"));
                page.seo.canonical = Some(format!("https://example.com/{slug}/"));
                page.seo.metadata_enabled = true;
                page.seo.social_title = Some(format!("Share {i}"));
            }
            _ => {}
        }
        pages.push(page);
    }
    site_with(pages)
}

pub fn redirect_pairs(n: usize) -> Vec<(String, String)> {
    (0..n)
        .map(|i| (format!("old-{i:03}"), format!("/p{i:03}/")))
        .collect()
}
