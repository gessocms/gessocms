//! First-party extensions: HTML hooks, extra files, and CSP-safe output.

use gesso_render::{
    extra_files, render_page_with, write_site_with, ExtensionRuntime, RenderNode, RenderNodeKind,
    RenderOptions, RenderPage, RenderSite, Seo,
};
use serde_json::json;

fn article() -> RenderSite {
    let tree = RenderNode::new("root", RenderNodeKind::Section)
        .with_child(
            RenderNode::new("h1", RenderNodeKind::Heading)
                .with_text("Hello world from Gesso")
                .with_level(1),
        )
        .with_child(
            RenderNode::new("h2", RenderNodeKind::Heading)
                .with_text("Next steps")
                .with_level(2),
        )
        .with_child(
            RenderNode::new("p", RenderNodeKind::Text).with_text("A short paragraph of words."),
        )
        .with_child(
            RenderNode::new("a", RenderNodeKind::Link)
                .with_text("Partner")
                .with_href("https://partner.example/x"),
        )
        .with_child(
            RenderNode::new("home", RenderNodeKind::Link)
                .with_text("Local")
                .with_href("/about/"),
        );
    let mut page = RenderPage::new("p1", "", "Hello", tree);
    page.seo = Seo {
        description: Some("A greeting".into()),
        ..Seo::default()
    };
    RenderSite::single(page)
}

fn all_on() -> ExtensionRuntime {
    let empty = json!({});
    ExtensionRuntime::load([
        ("reading-time", &json!({ "wordsPerMinute": 60 })),
        ("home-link", &json!({ "label": "Home", "href": "/" })),
        (
            "table-of-contents",
            &json!({ "minLevel": 2, "maxLevel": 3 }),
        ),
        ("external-links-noopener", &json!({ "newTab": true })),
        ("rss-feed", &empty),
        ("llms-txt", &empty),
        ("json-ld-article", &empty),
        (
            "contact-form",
            &json!({ "action": "https://forms.example.com/in" }),
        ),
        ("publish-stats", &empty),
    ])
}

#[test]
fn html_extensions_are_csp_safe() {
    let site = article();
    let html = render_page_with(&site, &site.pages[0], &RenderOptions::default(), &all_on())
        .unwrap()
        .html;
    assert!(html.contains("class=\"gesso-ext-reading-time\""));
    assert!(html.contains("1 min read"));
    assert!(html.contains("class=\"gesso-ext-home\""));
    assert!(html.contains("class=\"gesso-ext-toc\""));
    assert!(html.contains("href=\"#gesso-h-1\""));
    assert!(html.contains("id=\"gesso-h-1\""));
    assert!(html.contains("rel=\"noopener noreferrer\""));
    assert!(html.contains("target=\"_blank\""));
    assert!(html.contains("https://partner.example/x"));
    assert!(!html.contains("rel=\"noopener noreferrer\" href=\"/about/\""));
    assert!(html.contains("type=\"application/ld+json\""));
    assert!(html.contains("application/rss+xml"));
    assert!(html.contains("llms.txt"));
    assert!(html.contains("class=\"gesso-ext-form\""));
    assert!(html.contains("action=\"https://forms.example.com/in\""));
    assert!(!html.contains("onclick"));
    assert!(!html.contains("javascript:"));
    assert!(!html.contains("style="));
    assert!(!html.contains("unsafe-inline"));
    let scripts = html.matches("<script").count();
    assert_eq!(scripts, 1);
    assert!(html.contains("<script type=\"application/ld+json\">"));
}

#[test]
fn default_render_is_unchanged_without_extensions() {
    let site = article();
    let with = render_page_with(
        &site,
        &site.pages[0],
        &RenderOptions::default(),
        &ExtensionRuntime::empty(),
    )
    .unwrap();
    let without =
        gesso_render::render_page(&site, &site.pages[0], &RenderOptions::default()).unwrap();
    assert_eq!(with.html, without.html);
    assert!(!without.html.contains("gesso-ext-"));
    assert!(!without.html.contains("<script"));
}

#[test]
fn extra_files_and_write_site() {
    let site = article();
    let ext = all_on();
    let files = extra_files(&site, &ext);
    assert!(files
        .iter()
        .any(|(p, b)| p == "feed.xml" && b.contains("<rss")));
    assert!(files
        .iter()
        .any(|(p, b)| p == "llms.txt" && b.contains("# test")));
    assert!(files
        .iter()
        .any(|(p, b)| p == "analytics.json" && b.contains("words")));

    let dir = tempfile::tempdir().unwrap();
    let report = write_site_with(&site, dir.path(), &RenderOptions::default(), &ext).unwrap();
    assert!(report.files.iter().any(|f| f == "feed.xml"));
    assert!(report.files.iter().any(|f| f == "llms.txt"));
    assert!(report.files.iter().any(|f| f == "analytics.json"));
    let html = std::fs::read_to_string(dir.path().join("index.html")).unwrap();
    assert!(html.contains("gesso-ext-toc"));
}

#[test]
fn contact_form_stays_off_until_https_action_is_set() {
    let site = article();
    let cfg = json!({ "action": "" });
    let rt = ExtensionRuntime::load([("contact-form", &cfg)]);
    let html = render_page_with(&site, &site.pages[0], &RenderOptions::default(), &rt)
        .unwrap()
        .html;
    assert!(!html.contains("<form"));
    let cfg = json!({ "action": "http://insecure.example" });
    let rt = ExtensionRuntime::load([("contact-form", &cfg)]);
    let html = render_page_with(&site, &site.pages[0], &RenderOptions::default(), &rt)
        .unwrap()
        .html;
    assert!(!html.contains("<form"));
}
