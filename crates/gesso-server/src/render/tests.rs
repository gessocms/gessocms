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

/// What a page at `/guide/start` below "Guide" has between its landmarks.
fn body(children: Value) -> String {
    let tree = json!({ "id": "r", "kind": "page", "children": children });
    let mut page = page(&published("guide/start", tree), &NoMedia);
    let crumb = |title: &str, slug: &str| gesso_render::Crumb {
        title: title.into(),
        slug: slug.into(),
    };
    page.crumbs = vec![crumb("The site", ""), crumb("Guide", "guide")];
    let site = RenderSite::single(page);
    let html = render_page(&site, &site.pages[0], &RenderOptions::default());
    let html = html.unwrap().html;
    let (_, body) = html.split_once("<body>").unwrap();
    body.replace(['\n'], "")
}

fn text(text: &str) -> Value {
    json!({ "id": text, "kind": "text", "props": { "text": text } })
}

#[test]
fn a_list_a_quote_and_a_table_give_their_children_a_place() {
    let list = |marks: &str| {
        body(
            json!([{ "id": "l", "kind": "list", "props": { "marks": marks }, "children": [
            text("One"),
            { "id": "h", "kind": "heading", "props": { "text": "Two", "level": 3 } },
        ] }]),
        )
    };
    assert!(
        list("points").contains("<ul class=\"gesso-list\"><li>One</li><li><h3>Two</h3></li></ul>")
    );
    assert!(list("numbers").contains("<ol class=\"gesso-list\"><li>One</li>"));
    assert!(list("ticks").contains("<ul class=\"gesso-list gesso-ticks\" role=\"list\"><li>"));

    let quote =
        body(json!([{ "id": "q", "kind": "quote", "children": [text("So good"), text("Ann")] }]));
    assert!(quote.contains("<figure class=\"gesso-quote\"><blockquote>So good</blockquote><figcaption>Ann</figcaption></figure>"));

    let row = |cells: Value| json!({ "id": "r", "kind": "container", "children": cells });
    let table = body(
        json!([{ "id": "t", "kind": "table", "props": { "text": "Prices", "head": true, "side": true },
        "children": [
            row(json!([text("What"), text("Price")])),
            row(json!([text("Cut"), { "id": "b", "kind": "button", "props": { "label": "Book" } }])),
        ] }]),
    );
    assert!(
        table.contains("<div class=\"gesso-sheet\" role=\"region\" aria-label=\"Prices\" tabindex=\"0\"><table><caption>Prices</caption><tbody><tr><th scope=\"col\">What</th><th scope=\"col\">Price</th></tr><tr><th scope=\"row\">Cut</th><td><button class=\"gesso-button\" type=\"button\">Book</button></td></tr></tbody></table></div>"),
        "{table}"
    );
}

#[test]
fn one_tab_is_open_and_opening_another_closes_it() {
    let tab = |text: &str, open: bool| json!({ "id": text, "kind": "accordion", "props": { "text": text, "open": open }, "children": [] });
    let tabs = |a, b| {
        body(json!([
            { "id": "t", "kind": "tabs", "children": [tab("A", a), tab("B", b)] },
            { "id": "u", "kind": "tabs", "children": [tab("C", false)] },
        ]))
    };
    let names = |html: &str| -> Vec<String> {
        let parts = html.split("<details name=\"").skip(1);
        parts
            .map(|p| p[..p.find('"').unwrap()].to_owned())
            .collect()
    };
    let html = tabs(false, false);
    let found = names(&html);
    assert_eq!(found.len(), 3, "{html}");
    assert!(found[0] == found[1] && found[0] != found[2]);
    assert!(html.contains(" open class=\"gesso-fold\"><summary>A<"));
    let html = tabs(false, true);
    assert!(
        html.contains("<summary>B<") && !html.contains(" open class=\"gesso-fold\"><summary>A<")
    );
}

#[test]
fn a_page_says_where_it_is_and_what_is_on_it() {
    let html = body(json!([
        { "id": "w", "kind": "breadcrumbs" },
        { "id": "c", "kind": "contents", "props": { "depth": 3 } },
        { "id": "a", "kind": "heading", "props": { "text": "First & last", "level": 2 } },
        { "id": "b", "kind": "text", "props": { "rich": true, "text": "<h3>Inside</h3><p>x</p><h4>Too deep</h4><h2>Next</h2>" } },
        { "id": "d", "kind": "heading", "props": { "text": "Named", "level": 2, "anchor": "team" } },
    ]));
    assert!(html.contains("<nav class=\"gesso-crumbs\" aria-label=\"You are here\"><ol><li><a href=\"/\">Home</a></li><li><a href=\"/guide/\">Guide</a></li><li aria-current=\"page\">Home</li></ol></nav>"), "{html}");
    assert!(html.contains("<nav class=\"gesso-toc\" aria-label=\"Table of contents\"><ol><li data-level=\"2\"><a href=\"#gesso-h-1\">First &amp; last</a></li><li data-level=\"3\"><a href=\"#gesso-h-2\">Inside</a></li><li data-level=\"2\"><a href=\"#gesso-h-3\">Next</a></li><li data-level=\"2\"><a href=\"#team\">Named</a></li></ol></nav>"), "{html}");
    assert!(html.contains("<h2 id=\"gesso-h-1\">First"));
    assert!(html.contains(
        "<h3 id=\"gesso-h-2\">Inside</h3><p>x</p><h4>Too deep</h4><h2 id=\"gesso-h-3\">Next</h2>"
    ));
    assert!(html.contains("<h2 id=\"team\">Named"));

    // Or only on what is in the same section.
    let section = |id: &str, own: Value| json!({ "id": id, "kind": "section", "children": own });
    let heading =
        |id: &str| json!({ "id": id, "kind": "heading", "props": { "text": id, "level": 2 } });
    let list = |id: &str| json!({ "id": id, "kind": "contents", "props": { "here": true } });
    let html = body(json!([
        section("s1", json!([heading("One")])),
        section(
            "s2",
            json!([{ "id": "box", "kind": "container", "children": [list("c1")] }, heading("Two")])
        ),
        section("s3", json!([list("c2")])),
    ]));
    assert!(
        html.contains("<ol><li data-level=\"2\"><a href=\"#gesso-h-2\">Two</a></li></ol>"),
        "{html}"
    );
    assert_eq!(html.matches("gesso-toc\"").count(), 1, "{html}");
}

#[test]
fn code_stays_as_it_was_written_and_a_map_can_wait_for_a_click() {
    let html = body(json!([
        { "id": "c", "kind": "code", "props": { "text": "if a < b {\n  go();\n}" } },
        { "id": "m", "kind": "embed", "props": { "href": "https://maps.google.com/?q=Lisbon&output=embed", "ask": true, "text": "The shop" } },
    ]));
    assert!(html.contains(
        "<pre class=\"gesso-code\" tabindex=\"0\"><code>if a &lt; b {  go();}</code></pre>"
    ));
    assert!(html.contains("<div class=\"gesso-embed gesso-ask\"><details><summary><span>Show content from Google Maps</span></summary><div class=\"gesso-embed\""));
    assert!(html.contains(" loading=\"lazy\""));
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
    assert!(out.contains("<button class=\"gesso-button\" type=\"button\">Go</button>"));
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
