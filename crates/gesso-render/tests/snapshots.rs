//! HTML and sitemap snapshot tests. Refresh with `UPDATE_SNAPSHOTS=1`.

use gesso_render::{
    render_page, render_sitemap, Collection, CollectionItem, FieldValue, ImageAsset, Node,
    NodeKind, Page, RenderOptions, Seo, Site, Style,
};
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

fn snap(name: &str, actual: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots")
        .join(name);
    let actual = actual.replace("\r\n", "\n");
    if std::env::var("UPDATE_SNAPSHOTS").ok().as_deref() == Some("1") {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, &actual).unwrap();
        return;
    }
    let expected = fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!("missing snapshot {name}; run UPDATE_SNAPSHOTS=1 cargo test -p gesso-render")
    });
    let expected = expected.replace("\r\n", "\n");
    assert_eq!(
        expected, actual,
        "snapshot {name} mismatch; UPDATE_SNAPSHOTS=1 cargo test -p gesso-render to refresh"
    );
}

fn pretty() -> RenderOptions {
    RenderOptions::pretty()
}

fn compact() -> RenderOptions {
    RenderOptions::default()
}

#[test]
fn snapshot_home_heading() {
    let page = Page::new(
        "p1",
        "",
        "Home",
        Node::new("n1", NodeKind::Heading)
            .with_text("Hello")
            .with_level(1),
    );
    let mut page = page;
    page.seo = Seo {
        description: Some("A tiny site".into()),
        ..Seo::default()
    };
    let site = Site::single(page);
    let html = render_page(&site, &site.pages[0], &pretty()).html;
    snap("home_heading.html", &html);
    assert!(!html.contains("<script"));
}

#[test]
fn snapshot_styled_section() {
    let mut tablet = Style::default();
    tablet.props.insert("padding".into(), "16px".into());
    let mut mobile = Style::default();
    mobile.props.insert("padding".into(), "8px".into());

    let mut section = Node::new("s", NodeKind::Section)
        .with_style_prop("display", "flex")
        .with_style_prop("flex-direction", "column")
        .with_style_prop("gap", "16px")
        .with_style_prop("padding", "32px")
        .with_child(
            Node::new("h", NodeKind::Heading)
                .with_text("Gesso")
                .with_level(1)
                .with_style_prop("font-size", "32px")
                .with_style_prop("color", "#111"),
        )
        .with_child(
            Node::new("t", NodeKind::Text)
                .with_text("Own your site.")
                .with_style_prop("line-height", "1.5"),
        )
        .with_child(
            Node::new("b", NodeKind::Button)
                .with_text("Start")
                .with_href("/start/")
                .with_style_prop("background-color", "#6d28d9")
                .with_style_prop("color", "#fff")
                .with_style_prop("padding", "12px 20px"),
        );
    section.style.tablet = Some(Box::new(tablet));
    section.style.mobile = Some(Box::new(mobile));

    let page = Page::new("p1", "about", "About", section);
    let mut site = Site::single(page);
    site.base_url = "https://gessocms.com".into();
    let html = render_page(&site, &site.pages[0], &pretty()).html;
    snap("styled_section.html", &html);
    assert!(html.contains("<style>"));
    assert!(html.contains("@media (max-width:768px)"));
    assert!(html.contains("@media (max-width:480px)"));
}

#[test]
fn snapshot_image_srcset() {
    let image = ImageAsset::new("/media/hero.jpg", "Hero")
        .with_size(1600, 900)
        .with_variant("/media/hero-480.jpg", 480)
        .with_variant("/media/hero-960.jpg", 960)
        .with_variant("/media/hero-1600.jpg", 1600);
    let page = Page::new(
        "p1",
        "",
        "Home",
        Node::new("s", NodeKind::Section)
            .with_child(Node::new("i1", NodeKind::Image).with_image(image))
            .with_child(
                Node::new("i2", NodeKind::Image)
                    .with_image(ImageAsset::new("/media/small.jpg", "Small").with_size(200, 100)),
            ),
    );
    let site = Site::single(page);
    let html = render_page(&site, &site.pages[0], &pretty()).html;
    snap("image_srcset.html", &html);
    assert!(html.contains("srcset="));
    assert!(html.contains("480w"));
    assert!(html.contains("loading=\"eager\""));
    assert!(html.contains("loading=\"lazy\""));
    assert!(html.contains("width=\"1600\" height=\"900\""));
}

#[test]
fn snapshot_collection_list() {
    let template = Node::new("list", NodeKind::CollectionList)
        .with_collection("posts")
        .with_style_prop("display", "grid")
        .with_style_prop("gap", "24px")
        .with_child(
            Node::new("card", NodeKind::Section)
                .with_child(
                    Node::new("h", NodeKind::Heading)
                        .with_bind("title")
                        .with_level(2),
                )
                .with_child(
                    Node::new("b", NodeKind::Text)
                        .with_bind("body")
                        .with_rich(""),
                ),
        );
    let page = Page::new("p1", "blog", "Blog", template);

    let item = |slug: &str, title: &str, body: &str| {
        let mut data = BTreeMap::new();
        data.insert("title".into(), FieldValue::Text(title.into()));
        data.insert("body".into(), FieldValue::RichText(body.into()));
        CollectionItem {
            slug: slug.into(),
            data,
        }
    };

    let mut site = Site::single(page);
    site.collections.push(Collection {
        slug: "posts".into(),
        items: vec![
            item("hello", "Hello", "<p>First <strong>post</strong>.</p>"),
            item("next", "Next", "<p>Second post.</p>"),
        ],
    });
    let html = render_page(&site, &site.pages[0], &pretty()).html;
    snap("collection_list.html", &html);
    assert!(html.contains("<h2>Hello</h2>"));
    assert!(html.contains("<h2>Next</h2>"));
    assert!(html.contains("<strong>post</strong>"));
}

#[test]
fn snapshot_xss_escaped() {
    let page = Page::new(
        "p1",
        "",
        "<script>steal()</script>",
        Node::new("s", NodeKind::Section)
            .with_child(
                Node::new("h", NodeKind::Heading)
                    .with_level(1)
                    .with_text("<img src=x onerror=alert(1)>"),
            )
            .with_child(Node::new("t", NodeKind::Text).with_rich(
                r#"<p>ok</p><script>alert(1)</script><a href="javascript:alert(1)">x</a>"#,
            ))
            .with_child(
                Node::new("l", NodeKind::Link)
                    .with_text("click")
                    .with_href("javascript:alert(1)"),
            )
            .with_style_prop("color", "red;}</style><script>alert(1)</script>"),
    );
    let site = Site::single(page);
    let html = render_page(&site, &site.pages[0], &pretty()).html;
    snap("xss_escaped.html", &html);
    assert!(!html.contains("<script"));
    assert!(!html.to_ascii_lowercase().contains("javascript:"));
    assert!(html.contains("&lt;img src=x onerror=alert(1)&gt;"));
}

#[test]
fn snapshot_sitemap() {
    let home = Page::new("p1", "", "Home", Node::new("n", NodeKind::Section));
    let mut about = Page::new("p2", "about", "About", Node::new("n", NodeKind::Section));
    about.updated_at = Some("2026-12-10".into());
    let mut draft = Page::new("p3", "draft", "Draft", Node::new("n", NodeKind::Section));
    draft.seo.noindex = true;
    let mut site = Site::single(home);
    site.pages.push(about);
    site.pages.push(draft);
    snap("sitemap.xml", &render_sitemap(&site));
}

#[test]
fn compact_output_has_no_scripts_and_is_smaller_than_pretty() {
    let page = Page::new(
        "p1",
        "",
        "Home",
        Node::new("s", NodeKind::Section)
            .with_style_prop("padding", "24px")
            .with_child(
                Node::new("h", NodeKind::Heading)
                    .with_text("Hi")
                    .with_level(1),
            ),
    );
    let site = Site::single(page);
    let pretty_html = render_page(&site, &site.pages[0], &pretty()).html;
    let compact_html = render_page(&site, &site.pages[0], &compact()).html;
    assert!(compact_html.len() < pretty_html.len());
    assert!(!compact_html.contains('\n'));
    assert!(!compact_html.contains("<script"));
    assert!(compact_html.contains("<h1>Hi</h1>"));
}
