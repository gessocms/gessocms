//! HTML and sitemap snapshot tests. Refresh with `UPDATE_SNAPSHOTS=1`.

use gesso_render::{
    render_page, render_sitemap, Collection, CollectionItem, FieldValue, ImageAsset, RenderNode,
    RenderNodeKind, RenderOptions, RenderPage, RenderSite, Seo,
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
    let page = RenderPage::new(
        "p1",
        "",
        "Home",
        RenderNode::new("n1", RenderNodeKind::Heading)
            .with_text("Hello")
            .with_level(1),
    );
    let mut page = page;
    page.seo = Seo {
        description: Some("A tiny site".into()),
        ..Seo::default()
    };
    let site = RenderSite::single(page);
    let html = render_page(&site, &site.pages[0], &pretty()).unwrap().html;
    snap("home_heading.html", &html);
    assert!(!html.contains("<script"));
}

#[test]
fn snapshot_styled_section() {
    let mut section = RenderNode::new("s", RenderNodeKind::Section)
        .with_style_prop("display", "flex")
        .with_style_prop("flex-direction", "column")
        .with_style_prop("gap", "16px")
        .with_style_prop("padding", "32px")
        .with_child(
            RenderNode::new("h", RenderNodeKind::Heading)
                .with_text("Gesso")
                .with_level(1)
                .with_style_prop("font-size", "32px")
                .with_style_prop("color", "#111"),
        )
        .with_child(
            RenderNode::new("t", RenderNodeKind::Text)
                .with_text("Own your site.")
                .with_style_prop("line-height", "1.5"),
        )
        .with_child(
            RenderNode::new("b", RenderNodeKind::Button)
                .with_text("Start")
                .with_href("/start/")
                .with_style_prop("background-color", "#6d28d9")
                .with_style_prop("color", "#fff")
                .with_style_prop("padding", "12px 20px"),
        );
    section.style.set("tablet:padding", "16px".into());
    section.style.set("mobile:padding", "8px".into());

    let page = RenderPage::new("p1", "about", "About", section);
    let mut site = RenderSite::single(page);
    site.base_url = "https://gessocms.com".into();
    let html = render_page(&site, &site.pages[0], &pretty()).unwrap().html;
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
    let page = RenderPage::new(
        "p1",
        "",
        "Home",
        RenderNode::new("s", RenderNodeKind::Section)
            .with_child(RenderNode::new("i1", RenderNodeKind::Image).with_image(image))
            .with_child(
                RenderNode::new("i2", RenderNodeKind::Image)
                    .with_image(ImageAsset::new("/media/small.jpg", "Small").with_size(200, 100)),
            ),
    );
    let site = RenderSite::single(page);
    let html = render_page(&site, &site.pages[0], &pretty()).unwrap().html;
    snap("image_srcset.html", &html);
    assert!(html.contains("srcset="));
    assert!(html.contains("480w"));
    assert!(html.contains("loading=\"eager\""));
    assert!(html.contains("loading=\"lazy\""));
    assert!(html.contains("width=\"1600\" height=\"900\""));
}

#[test]
fn snapshot_collection_list() {
    let template = RenderNode::new("list", RenderNodeKind::CollectionList)
        .with_collection("posts")
        .with_style_prop("display", "grid")
        .with_style_prop("gap", "24px")
        .with_child(
            RenderNode::new("card", RenderNodeKind::Section)
                .with_child(
                    RenderNode::new("h", RenderNodeKind::Heading)
                        .with_bind("title")
                        .with_level(2),
                )
                .with_child(
                    RenderNode::new("b", RenderNodeKind::Text)
                        .with_bind("body")
                        .with_rich(""),
                ),
        );
    let page = RenderPage::new("p1", "blog", "Blog", template);

    let item = |slug: &str, title: &str, body: &str| {
        let mut data = BTreeMap::new();
        data.insert("title".into(), FieldValue::Text(title.into()));
        data.insert("body".into(), FieldValue::RichText(body.into()));
        CollectionItem {
            id: slug.into(),
            slug: slug.into(),
            data,
            ..CollectionItem::default()
        }
    };

    let mut site = RenderSite::single(page);
    site.collections.push(Collection {
        slug: "posts".into(),
        items: vec![
            item("hello", "Hello", "<p>First <strong>post</strong>.</p>"),
            item("next", "Next", "<p>Second post.</p>"),
        ],
        ..Collection::default()
    });
    let html = render_page(&site, &site.pages[0], &pretty()).unwrap().html;
    snap("collection_list.html", &html);
    assert!(html.contains("<h2>Hello</h2>"));
    assert!(html.contains("<h2>Next</h2>"));
    assert!(html.contains("<strong>post</strong>"));
}

#[test]
fn snapshot_xss_escaped() {
    let page = RenderPage::new(
        "p1",
        "",
        "<script>steal()</script>",
        RenderNode::new("s", RenderNodeKind::Section)
            .with_child(
                RenderNode::new("h", RenderNodeKind::Heading)
                    .with_level(1)
                    .with_text("<img src=x onerror=alert(1)>"),
            )
            .with_child(RenderNode::new("t", RenderNodeKind::Text).with_rich(
                r#"<p>ok</p><script>alert(1)</script><a href="javascript:alert(1)">x</a>"#,
            ))
            .with_child(
                RenderNode::new("l", RenderNodeKind::Link)
                    .with_text("click")
                    .with_href("javascript:alert(1)"),
            )
            .with_style_prop("color", "red;}</style><script>alert(1)</script>"),
    );
    let site = RenderSite::single(page);
    let html = render_page(&site, &site.pages[0], &pretty()).unwrap().html;
    snap("xss_escaped.html", &html);
    assert!(!html.contains("<script"));
    assert!(!html.to_ascii_lowercase().contains("javascript:"));
    assert!(html.contains("&lt;img src=x onerror=alert(1)&gt;"));
}

#[test]
fn snapshot_sitemap() {
    let home = RenderPage::new(
        "p1",
        "",
        "Home",
        RenderNode::new("n", RenderNodeKind::Section),
    );
    let mut about = RenderPage::new(
        "p2",
        "about",
        "About",
        RenderNode::new("n", RenderNodeKind::Section),
    );
    about.updated_at = Some("2026-12-10".into());
    let mut draft = RenderPage::new(
        "p3",
        "draft",
        "Draft",
        RenderNode::new("n", RenderNodeKind::Section),
    );
    draft.seo.noindex = true;
    let mut site = RenderSite::single(home);
    site.pages.push(about);
    site.pages.push(draft);
    snap("sitemap.xml", &render_sitemap(&site));
}

#[test]
fn compact_output_has_no_scripts_and_is_smaller_than_pretty() {
    let page = RenderPage::new(
        "p1",
        "",
        "Home",
        RenderNode::new("s", RenderNodeKind::Section)
            .with_style_prop("padding", "24px")
            .with_child(
                RenderNode::new("h", RenderNodeKind::Heading)
                    .with_text("Hi")
                    .with_level(1),
            ),
    );
    let site = RenderSite::single(page);
    let pretty_html = render_page(&site, &site.pages[0], &pretty()).unwrap().html;
    let compact_html = render_page(&site, &site.pages[0], &compact()).unwrap().html;
    assert!(compact_html.len() < pretty_html.len());
    assert!(!compact_html.contains('\n'));
    assert!(!compact_html.contains("<script"));
    assert!(compact_html.contains("<h1>Hi</h1>"));
}

#[test]
fn metadata_uses_overrides_and_escapes_content() {
    let mut page = RenderPage::new(
        "metadata",
        "about",
        "Page title",
        RenderNode::new("root", RenderNodeKind::Section),
    );
    page.seo = Seo {
        title: Some("Search <title>".into()),
        description: Some("A \"description\"".into()),
        canonical: Some("/canonical/".into()),
        social_title: Some("Social & title".into()),
        social_image: Some("https://example.com/social.png?a=1&b=2".into()),
        ..Seo::default()
    };
    let site = RenderSite::single(page);
    let html = render_page(&site, &site.pages[0], &pretty()).unwrap().html;
    assert!(html.contains("<title>Search &lt;title&gt;</title>"));
    assert!(html.contains("rel=\"canonical\" href=\"https://example.com/canonical/\""));
    assert!(html.contains("property=\"og:url\" content=\"https://example.com/canonical/\""));
    assert!(html.contains("property=\"og:title\" content=\"Social &amp; title\""));
    assert!(html.contains("name=\"twitter:description\" content=\"A &quot;description&quot;\""));
    assert!(html.contains("name=\"twitter:card\" content=\"summary_large_image\""));
    assert!(html
        .contains("name=\"twitter:image\" content=\"https://example.com/social.png?a=1&amp;b=2\""));
}

#[test]
fn metadata_uses_page_title_and_rejects_non_web_urls() {
    let mut page = RenderPage::new(
        "metadata",
        "about",
        "Page title",
        RenderNode::new("root", RenderNodeKind::Section),
    );
    page.seo = Seo {
        metadata_enabled: true,
        canonical: Some("mailto:info@example.com".into()),
        social_image: Some("javascript:alert(1)".into()),
        ..Seo::default()
    };
    let site = RenderSite::single(page);
    let html = render_page(&site, &site.pages[0], &pretty()).unwrap().html;
    assert!(html.contains("<title>Page title</title>"));
    assert!(html.contains("name=\"twitter:title\" content=\"Page title\""));
    assert!(html.contains("rel=\"canonical\" href=\"https://example.com/about/\""));
    assert!(!html.contains("og:image"));
    assert!(!html.contains("twitter:image"));
    assert!(!html.contains("mailto:"));
    assert!(!html.contains("javascript:"));
}

#[test]
fn a_page_shares_its_first_picture_that_is_made_for_looking_at() {
    let picture = |src: &str, width: u32| {
        let mut node = RenderNode::new(src, RenderNodeKind::Image);
        node.image = Some(ImageAsset {
            width: Some(width),
            ..ImageAsset::new(src, "")
        });
        node
    };
    let list = RenderNode::new("l", RenderNodeKind::CollectionList)
        .with_children(vec![picture("/media/other.jpg", 1200)]);
    let said = "We bake with four things: flour, water, salt and time.";
    let tree = RenderNode::new("root", RenderNodeKind::Section).with_children(vec![
        RenderNode::new("k", RenderNodeKind::Text).with_text("Since 1901"),
        RenderNode::new("t", RenderNodeKind::Text).with_text(said),
        picture("/media/icon.png", 64),
        picture("/media/logo.svg", 900),
        list,
        picture("/media/bread.jpg", 1200),
    ]);
    let mut site = RenderSite::single(RenderPage::new("p", "about", "About", tree));
    let html = render_page(&site, &site.pages[0], &pretty()).unwrap().html;
    assert!(!html.contains("og:"), "{html}");
    site.pages[0].tells = true;
    let html = render_page(&site, &site.pages[0], &pretty()).unwrap().html;
    let image = "property=\"og:image\" content=\"https://example.com/media/bread.jpg\"";
    assert!(html.contains(image), "{html}");
    let words = format!("property=\"og:description\" content=\"{said}\"");
    assert!(html.contains(&words), "{html}");
    assert!(!html.contains("name=\"description\""), "{html}");
    site.pages[0].seo.description = Some("Bread".into());
    let html = render_page(&site, &site.pages[0], &pretty()).unwrap().html;
    assert!(html.contains("og:description\" content=\"Bread\""));
    site.pages[0].seo.social_image = Some("/media/own.png".into());
    let html = render_page(&site, &site.pages[0], &pretty()).unwrap().html;
    assert!(html.contains("content=\"https://example.com/media/own.png\""));
    assert!(!html.contains("og:image\" content=\"https://example.com/media/bread.jpg"));
}
