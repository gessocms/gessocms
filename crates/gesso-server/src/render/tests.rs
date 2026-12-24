//! Adapter tests: canvas structure, snapshots, CSS minimality, escaping.
//! Refresh snapshots with `UPDATE_SNAPSHOTS=1 cargo test -p gesso-server render::`.

use super::*;
use crate::api_rest::fixture::home_tree;
use gesso_core::content::{Field, FieldType, Shape};
use gesso_db::published::PublishedItem;
use gesso_render::{render_page, ImageVariant, RenderOptions, RenderSite};
use serde_json::json;
use std::path::PathBuf;

/// One that the registry has and nothing draws would be an empty box.
#[test]
fn every_block_of_the_registry_is_drawn() {
    for (kind, _) in gesso_core::blocks::all() {
        let drawn = kind_of(&json!({ "kind": kind })) != RenderNodeKind::Unknown;
        // The blocks of a shared part take its place before anything is drawn.
        assert_eq!(drawn, kind != gesso_core::parts::KIND, "{kind}");
    }
}

fn published(slug: &str, tree: Value) -> PublishedPage {
    PublishedPage {
        id: "01HZZZZZZZZZZZZZZZZZZZZZZZ".into(),
        site_id: "01HZZZZZZZZZZZZZZZZZZZZZZY".into(),
        slug: slug.into(),
        title: "Home".into(),
        tree,
        seo: Map::new(),
        published_at: 1_765_324_800_000,
    }
}

fn posts(media: &dyn MediaSource) -> gesso_render::Collection {
    let shape = Shape {
        collection: gesso_core::content::Collection {
            slug: "posts".into(),
            ..Default::default()
        },
        fields: vec![Field {
            key: "title".into(),
            field_type: FieldType::Text,
            ..Field::default()
        }],
    };
    let items = ["Alpha", "Beta"]
        .iter()
        .map(|t| PublishedItem {
            id: "x".into(),
            slug: t.to_lowercase(),
            data: [("title".to_owned(), json!(t))].into_iter().collect(),
            ..PublishedItem::default()
        })
        .collect::<Vec<_>>();
    collection(&shape, &items, media)
}

fn html(tree: Value, media: &dyn MediaSource, pretty: bool) -> String {
    let mut site = RenderSite::single(page(&published("", tree), media));
    site.collections.push(posts(media));
    let opts = if pretty {
        RenderOptions::pretty()
    } else {
        RenderOptions::default()
    };
    render_page(&site, &site.pages[0], &opts).unwrap().html
}

fn snap(name: &str, actual: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src/render/snapshots")
        .join(name);
    if std::env::var("UPDATE_SNAPSHOTS").ok().as_deref() == Some("1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("missing snapshot {name}; run with UPDATE_SNAPSHOTS=1"));
    assert_eq!(expected.replace("\r\n", "\n"), actual, "snapshot {name}");
}

/// Opening tags inside `<body>`, in order.
fn body_tags(html: &str) -> Vec<String> {
    let body = &html[html.find("<body>").unwrap() + 6..html.find("</body>").unwrap()];
    body.split('<')
        .skip(1)
        .filter(|t| !t.starts_with('/'))
        .map(|t| t.split([' ', '>']).next().unwrap().to_owned())
        .collect()
}

#[test]
fn editor_fixture_matches_canvas_structure() {
    let out = html(home_tree(), &NoMedia, true);
    snap("editor_fixture.html", &out);
    // The landmark around the page is not part of the canvas. Canvas: page→div, section, heading→h1, text→p, button with href→a,
    // collection list→div repeating its children per item.
    assert_eq!(
        body_tags(&out),
        ["main", "div", "section", "h1", "p", "a", "div", "h2", "h2", "section", "p"]
    );
    assert!(out.contains("<h1>Make something quiet.</h1>"));
    assert!(out.contains("href=\"/start\""));
    assert!(out.contains(">Alpha</h2>") && out.contains(">Beta</h2>"));
    // Numeric padding becomes px like on the canvas.
    assert!(out.contains("padding:64px") && out.contains("padding:24px"));
    for banned in ["<script", "data-node-id", " on", "javascript:", ".js\""] {
        assert!(!out.contains(banned), "{banned} in output");
    }
}

#[test]
fn css_is_minimal_per_page() {
    let red = json!({ "id": "r", "kind": "section", "style": { "color": "#ff0000" } });
    let blue = json!({ "id": "b", "kind": "section", "style": { "color": "#0000ff" } });
    let a = html(red, &NoMedia, false);
    let b = html(blue, &NoMedia, false);
    assert!(a.contains("color:#ff0000") && !a.contains("color:#0000ff"));
    assert!(b.contains("color:#0000ff") && !b.contains("color:#ff0000"));
    // Unused declarations from the stylesheet allowlist never appear.
    assert!(!a.contains("padding") && !a.contains("@media"));
}

#[test]
fn hostile_content_is_escaped_or_dropped() {
    let tree = json!({ "id": "root", "kind": "page", "children": [
        { "id": "h", "kind": "heading", "props": { "text": "<script>alert(1)</script>" } },
        { "id": "l", "kind": "link", "props": { "text": "x\" onclick=\"y", "href": "javascript:alert(1)" } },
        { "id": "b", "kind": "button", "props": { "label": "Go", "href": "data:text/html,hi" } },
        { "id": "i", "kind": "image", "props": { "src": "javascript:alert(1)" } },
        { "id": "k", "kind": "image", "props": { "src": "/ok.png", "alt": "\"><svg onload=x>" } },
        { "id": "r", "kind": "text", "props": { "rich": true, "text": "<b>ok</b><img src=x onerror=alert(1)>" } },
        { "id": "s", "kind": "section", "style": {
            "background": "url(https://evil.test/x)", "color": "red;}</style><script>",
            "content": "\"x\"", "padding": 9999 } }
    ]});
    let out = html(tree, &NoMedia, false);
    assert!(!out.contains("<script"), "{out}");
    assert!(out.contains("&lt;script&gt;"));
    assert!(!out.contains("javascript:"));
    assert!(!out.contains("data:text/html"));
    // Quotes in text stay text; the link has no href or handler attribute.
    assert!(out.contains("<a>x\" onclick=\"y</a>"), "{out}");
    assert!(
        out.contains("alt=\"&quot;&gt;&lt;svg onload=x&gt;\""),
        "{out}"
    );
    assert!(!out.contains("<svg") && !out.contains("onerror"));
    assert!(!out.contains("evil.test") && out.matches("</style>").count() == 1);
    assert!(!out.contains("content:") && !out.contains("9999"));
    assert!(out.contains("<button type=\"button\">Go</button>"));
    assert!(out.contains("<b>ok</b>"));
}

struct FakeMedia;

impl MediaSource for FakeMedia {
    fn resolve(&self, src: &str) -> Option<ImageAsset> {
        (src == "/media/a.jpg").then(|| ImageAsset {
            captions: Vec::new(),
            src: src.into(),
            alt: "library alt".into(),
            width: Some(1600),
            height: Some(800),
            variants: vec![
                ImageVariant::raster("/media/a-480.jpg", 480),
                ImageVariant::raster("/media/a\"-960.jpg", 960),
            ],
        })
    }

    fn file(&self, _id: &str) -> Option<FileAsset> {
        None
    }
}

#[test]
fn images_get_srcset_from_media_variants() {
    let tree = json!({ "id": "root", "kind": "page", "children": [
        { "id": "i", "kind": "image", "props": { "src": "/media/a.jpg", "alt": "A <cat>" } },
        { "id": "j", "kind": "image", "props": { "src": "/elsewhere.png" } }
    ]});
    let out = html(tree, &FakeMedia, false);
    assert!(
        out.contains("srcset=\"/media/a-480.jpg 480w,/media/a.jpg 1600w\""),
        "{out}"
    );
    // A variant URL that is not safe is left out, not escaped into the page.
    assert!(!out.contains("a\"-960") && !out.contains("a&quot;-960"));
    assert!(out.contains("width=\"1600\" height=\"800\""));
    assert!(out.contains("alt=\"A &lt;cat&gt;\""));
    assert!(out.contains("<img src=\"/elsewhere.png\" alt=\"\""));
    let mut srcs = Vec::new();
    image_srcs(
        &json!({ "kind": "page", "children": [
            { "kind": "image", "props": { "src": "/media/a.jpg" } },
            { "kind": "image", "props": { "src": "/media/a.jpg" } }
        ]}),
        &mut srcs,
    );
    assert_eq!(srcs, ["/media/a.jpg"]);
}

#[test]
fn core_shaped_nodes_render_too() {
    let tree = json!({ "id": "root", "kind": "root", "children": [
        { "id": "h", "kind": "heading", "text": "Core heading", "style": { "level": 3, "fontSize": "24px" } }
    ]});
    let out = html(tree, &NoMedia, false);
    assert!(out.contains(">Core heading</h3>"), "{out}");
    assert!(out.contains("font-size:24px"));
}

#[test]
fn seo_import_extras_keep_image_link_button_and_heading_level() {
    let tree = json!({
        "id": "root", "kind": "section", "children": [
            { "id": "pic", "kind": "image", "text": "/media/logo.png" },
            { "id": "lnk", "kind": "link", "text": "About link" },
            { "id": "btn", "kind": "button", "text": "Go" },
            { "id": "h", "kind": "heading", "text": "Deep" }
        ]
    });
    let seo: Map<String, Value> = serde_json::from_value(json!({
        "import": { "nodes": {
            "pic": { "src": "/media/logo.png", "alt": "AI logo" },
            "lnk": { "href": "/about/" },
            "btn": { "href": "/about/" },
            "h": { "level": 2 },
            "root": { "anchor": "pricing" }
        }}
    }))
    .unwrap();
    let mut pub_page = published("", tree);
    pub_page.seo = seo;
    let mut site = RenderSite::single(page(&pub_page, &NoMedia));
    site.collections.push(posts(&NoMedia));
    let out = render_page(&site, &site.pages[0], &RenderOptions::default())
        .unwrap()
        .html;
    assert!(out.contains("src=\"/media/logo.png\""), "{out}");
    assert!(out.contains("alt=\"AI logo\""), "{out}");
    assert!(out.contains("<img"), "{out}");
    assert!(out.contains("<a href=\"/about/\">About link</a>"), "{out}");
    assert!(out.contains("<a href=\"/about/\">Go</a>"), "{out}");
    assert!(out.contains("<h2>Deep</h2>"), "{out}");
    assert!(!out.contains("<h1>Deep</h1>"), "{out}");
    assert!(out.contains("id=\"pricing\""), "{out}");
    let mut srcs = Vec::new();
    image_srcs(&tree_with_props(&pub_page), &mut srcs);
    assert_eq!(srcs, ["/media/logo.png"]);
}

#[test]
fn deep_trees_are_cut_not_crashing() {
    let mut tree = json!({ "id": "leaf", "kind": "text", "props": { "text": "deep" } });
    for i in 0..200 {
        tree = json!({ "id": format!("n{i}"), "kind": "container", "children": [tree] });
    }
    let out = html(tree, &NoMedia, false);
    assert!(!out.contains("deep"));
}

#[test]
fn iso_dates() {
    assert_eq!(iso_date(0), "1970-01-01");
    assert_eq!(iso_date(1_765_324_800_000), "2025-12-10");
}

/// One more price, before anybody has written what it costs.
#[test]
fn what_waits_for_its_words_is_not_there_yet() {
    let line = |id: &str, text: &str| json!({ "id": id, "kind": "text", "props": { "text": text, "optional": true } });
    let card = |lines: Value| {
        json!({ "id": "c", "kind": "container", "children": [
            // The mark above the words says nothing by itself.
            { "id": "mark", "kind": "container", "style": { "height": "8px" } },
            { "id": "i", "kind": "image", "props": { "optional": true } },
            { "id": "b", "kind": "button", "props": { "label": "", "href": "/buy", "optional": true } },
            { "id": "l", "kind": "container", "children": lines },
        ] })
    };
    let drawn = |card: Value| {
        let title =
            json!({ "id": "h", "kind": "heading", "props": { "text": "Prices", "level": 1 } });
        let tree = json!({ "id": "p", "kind": "page", "children": [title, card] });
        let html = html(tree, &NoMedia, false);
        let at = html.find("<h1").unwrap();
        html[at..].split("</body>").next().unwrap().to_owned()
    };

    let nothing = drawn(card(json!([line("a", ""), line("b", "<p><br></p>")])));
    assert!(
        !nothing.contains("8px") && !nothing.contains("Button"),
        "{nothing}"
    );
    assert_eq!(nothing.matches("<div").count(), 0, "{nothing}");

    let one = drawn(card(json!([line("a", "Bread"), line("b", " ")])));
    assert_eq!(one.matches("<p").count(), 1, "{one}");
    assert!(
        one.contains(">Bread</p>") && !one.contains("<button"),
        "{one}"
    );

    // A page from before, or from an import, keeps the space of an empty text.
    let old = drawn(json!({ "id": "c", "kind": "container", "children": [
        { "id": "t", "kind": "text", "props": { "text": "" } }
    ] }));
    assert_eq!(old.matches("<p").count(), 1, "{old}");
}

#[test]
fn a_picture_that_only_decorates_has_an_empty_description() {
    struct Known;
    impl MediaSource for Known {
        fn resolve(&self, src: &str) -> Option<ImageAsset> {
            Some(ImageAsset::new(src, "A wave"))
        }
        fn file(&self, _id: &str) -> Option<FileAsset> {
            None
        }
    }
    let image = |props: Value| {
        let tree = json!({ "id": "p", "kind": "page", "children": [{ "id": "i", "kind": "image", "props": props }] });
        (html(tree.clone(), &Known, false), marks(&tree).no_alt.len())
    };
    let (told, missing) = image(json!({ "src": "/media/a.jpg" }));
    assert!(told.contains("alt=\"A wave\""), "{told}");
    assert_eq!(missing, 1);
    let (told, missing) = image(json!({ "src": "/media/a.jpg", "decorative": true }));
    assert!(told.contains("alt=\"\""), "{told}");
    assert_eq!(missing, 0);
}
