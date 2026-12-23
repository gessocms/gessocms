//! First-party extensions: HTML hooks, extra files, and CSP-safe output.

use gesso_render::{
    extra_files, render_page_with, write_site_with, ExtensionRuntime, RenderNode, RenderNodeKind,
    RenderOptions, RenderPage, RenderSite, Seo, SiteFooter, SiteHeader, SiteShell, SiteTheme,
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
            RenderNode::new("h3", RenderNodeKind::Heading)
                .with_text("Later")
                .with_level(3),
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
    let mut page = RenderPage::new("p1", "hello", "Hello", tree);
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
fn a_heading_in_a_row_has_the_reading_time_under_the_row() {
    let node = |id: &str, kind| RenderNode::new(id, kind);
    let heading = |id: &str| node(id, RenderNodeKind::Heading).with_text(id);
    let text = |id: &str| node(id, RenderNodeKind::Text).with_text(id);
    let styled = |mut node: RenderNode, style: &[(&str, &str)]| {
        for (prop, value) in style {
            node = node.with_style_prop(*prop, *value);
        }
        node
    };
    let stack = [("display", "flex"), ("flexDirection", "column")];
    let row = [("display", "flex")];
    let grid = [("display", "grid"), ("gridTemplateColumns", "2fr 1fr")];
    let one_column = [("display", "grid"), ("grid-template-columns", "1fr")];
    let hero = |outer: &[(&str, &str)], inner: &[(&str, &str)]| {
        styled(node("hero", RenderNodeKind::Section), outer)
            .with_child(
                styled(node("words", RenderNodeKind::Container), inner)
                    .with_child(heading("First"))
                    .with_child(text("Under")),
            )
            .with_child(text("Beside"))
    };
    let mark = "<p class=\"gesso-ext-reading-time\">";
    for (outer, inner, order) in [
        (&row[..], &stack[..], ["First", "Under", "Beside", mark]),
        (&grid, &row, ["First", "Under", "Beside", mark]),
        (&stack, &grid, ["First", "Under", mark, "Beside"]),
        (&stack, &one_column, ["First", mark, "Under", "Beside"]),
    ] {
        let mut site = article();
        let mut list = node("list", RenderNodeKind::CollectionList);
        list.children = vec![heading("Of an item")];
        site.pages[0].tree.children = vec![hero(outer, inner), heading("Second"), list];
        let html = render_page_with(&site, &site.pages[0], &RenderOptions::default(), &all_on())
            .unwrap()
            .html;
        let body = &html[html.find("<body>").unwrap()..];
        let shown = order.map(|text| match text.starts_with('<') {
            true => text.to_owned(),
            false => format!(">{text}</"),
        });
        let places = places(
            body,
            [&shown[0], &shown[1], &shown[2], &shown[3]].map(String::as_str),
        );
        assert!(places.is_sorted(), "{outer:?} {inner:?}: {body}");
        assert_eq!(body.matches(mark).count(), 1);
        let toc = body.find("<details class=\"gesso-ext-toc\"").unwrap();
        assert!(toc > body.find(mark).unwrap());
    }
}

/// `site` with a header and a banner around the page, as a publish does it.
fn inside_a_site(mut site: RenderSite) -> RenderSite {
    let node = |id: &str, kind| RenderNode::new(id, kind);
    site.shell = SiteShell {
        theme: Some(SiteTheme::default()),
        fill: true,
        header: Some(SiteHeader::default()),
        footer: Some(SiteFooter::default()),
        ..SiteShell::default()
    };
    for page in &mut site.pages {
        let own = std::mem::replace(&mut page.tree, node("site", RenderNodeKind::Container));
        page.tree.children = vec![
            node("banner", RenderNodeKind::Heading).with_text("Banner of the site"),
            node("top", RenderNodeKind::SiteHeader),
            node("own", RenderNodeKind::Content).with_child(own),
            node("end", RenderNodeKind::SiteFooter),
        ];
    }
    site
}

/// Where each text starts in `html`, which has to have all of them.
fn places<const N: usize>(html: &str, texts: [&str; N]) -> [usize; N] {
    texts.map(|text| {
        html.find(text)
            .unwrap_or_else(|| panic!("no {text} in {html}"))
    })
}

#[test]
fn extensions_write_between_the_header_and_the_footer() {
    let mut site = inside_a_site(article());
    site.lang = "pt-BR".into();
    let html = render_page_with(&site, &site.pages[0], &RenderOptions::default(), &all_on())
        .unwrap()
        .html;
    let order = places(
        &html,
        [
            "Banner of the site</h2>",
            "</header>",
            "<nav class=\"gesso-ext-home\"",
            "Hello world from Gesso</h1>",
            "<p class=\"gesso-ext-reading-time\">1 min de leitura</p>",
            "<details class=\"gesso-ext-toc\"><summary>Índice</summary>",
            "Next steps</h2>",
            "<form class=\"gesso-ext-form\"",
            "<footer class=\"site-footer\"",
        ],
    );
    assert!(order.is_sorted(), "{order:?} in {html}");
    assert!(!html.contains("Banner of the site</a>"), "{html}");
    assert!(
        html.contains("<button type=\"submit\">Enviar</button>"),
        "{html}"
    );
    assert!(html.contains("<label>E-mail<input type=\"email\""));
    assert_eq!(html.matches("gesso-ext-reading-time\"").count(), 1);
    // Their styles use the theme, so it has to be there.
    assert!(html.contains("--site-gutter:"));
    let named = json!({ "action": "https://forms.example.com/in", "submitLabel": "Vamos" });
    let ext = ExtensionRuntime::load([("contact-form", &named)]);
    let html = render_page_with(&site, &site.pages[0], &RenderOptions::default(), &ext)
        .unwrap()
        .html;
    assert!(
        html.contains("<button type=\"submit\">Vamos</button>"),
        "{html}"
    );
}

#[test]
fn a_site_without_header_and_footer_keeps_the_same_order() {
    let site = article();
    let html = render_page_with(&site, &site.pages[0], &RenderOptions::default(), &all_on())
        .unwrap()
        .html;
    let order = places(
        &html,
        [
            "<body>",
            "<nav class=\"gesso-ext-home\"",
            "</h1>",
            "gesso-ext-reading-time\"",
            "<details",
            "</h2>",
            "<form",
        ],
    );
    assert!(order.is_sorted(), "{order:?} in {html}");
    assert!(html.contains("--site-gutter:"));
}

#[test]
fn the_home_page_needs_no_way_home_and_no_table_of_contents() {
    let mut site = inside_a_site(article());
    site.pages[0].slug = String::new();
    let show = |site: &RenderSite, ext: &ExtensionRuntime| {
        render_page_with(site, &site.pages[0], &RenderOptions::default(), ext)
            .unwrap()
            .html
    };
    let html = show(&site, &all_on());
    assert!(!html.contains("<nav class=\"gesso-ext-home\""));
    assert!(!html.contains("<details") && !html.contains("gesso-h-1"));
    assert!(html.contains("<p class=\"gesso-ext-reading-time\""));

    // Nor does a page with one heading.
    let one = json!({ "minLevel": 2, "maxLevel": 2 });
    let toc = ExtensionRuntime::load([("table-of-contents", &one)]);
    let site = inside_a_site(article());
    assert!(!show(&site, &toc).contains("<details"));
    let open = json!({ "open": true });
    let toc = ExtensionRuntime::load([("table-of-contents", &open)]);
    assert!(show(&site, &toc).contains("<details class=\"gesso-ext-toc\" open>"));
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
    let html = std::fs::read_to_string(dir.path().join("hello/index.html")).unwrap();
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
