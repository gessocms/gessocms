use super::*;
use serde_json::Value;

const HOME: &[u8] = br##"<!doctype html><html><head><title>Bakery</title>
<meta name="description" content="Bread since 1950">
<link rel="stylesheet" href="css/Main.css"></head><body>
<h1>Welcome</h1>
<p>See <a href="Docs/About%20us.html#team">the team</a>, the <a href="files/Menu.pdf">menu</a>
or <a href="https://www.bakery.example/docs/">all pages</a>.</p>
<img src="img/Shop.png" alt="The shop"><img src="https://cdn.example/oven.jpg" alt="Oven">
<a class="btn" href="nowhere.html">Gone</a><iframe src="https://maps.example/"></iframe>
</body></html>"##;

fn site(top: &str) -> Vec<u8> {
    let picture = b"\x89PNG\r\n\x1a\nxxxx";
    let files: [(&str, &[u8]); 8] = [
        ("index.html", HOME),
        (
            "Docs/About us.html",
            b"<title>About us</title><p>Back <a href='../index.html'>home</a>.",
        ),
        (
            "Docs/index.html",
            "<title>Docs</title><p>Caf\u{e9}".as_bytes(),
        ),
        ("css/Main.css", b"h1 { color: #112233; zoom: 1 }"),
        ("files/Menu.pdf", b"%PDF-1.7"),
        ("img/Shop.png", picture),
        ("img/unused.png", picture),
        ("data/breads.csv", b"name,price\nRye,4\nOat,5\n"),
    ];
    let named: Vec<(String, &[u8])> = files
        .iter()
        .map(|(name, bytes)| (format!("{top}{name}"), *bytes))
        .chain([("README.txt".to_owned(), &b"Thanks"[..])])
        .collect();
    let named: Vec<(&str, &[u8])> = named.iter().map(|(n, b)| (n.as_str(), *b)).collect();
    zip(&named)
}

fn parse_site(bytes: &[u8]) -> ImportBundle {
    let options = ParseOptions {
        site_url: Some("bakery.example".into()),
        ..ParseOptions::default()
    };
    let bundle = parse("site.zip", Cursor::new(bytes), &options).unwrap();
    check(&bundle).unwrap();
    bundle
}

/// `(kind, text, extras)` of every node, in order.
fn nodes(page: &BundlePage) -> Vec<(String, String, Value)> {
    fn walk(n: &gesso_core::content::Node, l: &Layout, out: &mut Vec<(String, String, Value)>) {
        let extras = l.extras.get(&n.id).cloned().unwrap_or_default();
        let text = n.text.clone().unwrap_or_default();
        out.push((n.kind.clone(), text, Value::Object(extras)));
        n.children.iter().for_each(|c| walk(c, l, out));
    }
    let layout = page.layout.as_ref().unwrap();
    let mut out = Vec::new();
    walk(&layout.tree, layout, &mut out);
    out
}

/// Most people zip the folder, not what is in it.
#[test]
fn a_site_in_one_folder_has_its_start_page() {
    for top in ["", "my-site/", "my-site/dist/"] {
        let b = parse_site(&site(top));
        assert_eq!(b.format, Format::Html);
        assert_eq!(b.site.title, "Bakery");
        let pages: Vec<_> = b
            .pages
            .iter()
            .map(|p| {
                (
                    p.path.as_str(),
                    p.title.as_str(),
                    p.old_address.as_deref().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            pages,
            [
                ("", "Bakery", "/"),
                ("docs", "Docs", "/Docs/"),
                ("docs/about-us", "About us", "/Docs/About%20us.html"),
            ],
            "{top}"
        );
    }
}

#[test]
fn links_and_files_follow_their_page() {
    let b = parse_site(&site("my-site/"));
    let mut site = SiteSnapshot::default();
    site.pages.insert("docs/about-us".into());
    let p = plan(&b, &site);
    let home = nodes(&b.pages[0]);
    let find = |kind: &str| home.iter().filter(|n| n.0 == kind).collect::<Vec<_>>();
    assert_eq!(
        b.pages[0].seo.description.as_deref(),
        Some("Bread since 1950")
    );
    let images: Vec<_> = find("image").iter().map(|n| n.2["src"].clone()).collect();
    assert_eq!(
        images,
        [
            "archive:my-site/img/Shop.png",
            "https://cdn.example/oven.jpg"
        ]
    );
    let text = &home.iter().find(|n| n.1.contains("team")).unwrap().1;
    let new = p.text(text, &|key| Change::To(format!("/media/{}", key.len())));
    // In a paragraph of its own, so that the links do not turn the browser's blue
    // on a page that has a design.
    assert_eq!(
        new,
        "<p>See <a href=\"/docs/about-us-2/#team\">the team</a>, the <a href=\"/media/30\">menu</a> \
         or <a href=\"/docs/\">all pages</a>.</p>"
    );
    let shop = b.media.iter().find(|m| m.file_name == "Shop.png").unwrap();
    assert_eq!(shop.alt, "The shop");
    assert_eq!(
        (p.media.archive, p.media.download, p.media.unused),
        (2, 1, 2),
        "the table is a file that nothing links to"
    );
    let from: Vec<&str> = p.redirects.iter().map(|r| r.from.as_str()).collect();
    assert_eq!(from, ["Docs", "Docs/About us.html"]);

    let noted = |kind, name: &str| {
        b.notes
            .iter()
            .any(|n| n.kind == kind && n.name.contains(name))
    };
    assert!(noted(NoteKind::Element, "iframe"), "{:?}", b.notes);
    assert!(noted(NoteKind::Reference, "nowhere.html"));
    assert!(noted(NoteKind::Style, "zoom"));

    let breads = &b.collections[0];
    assert_eq!((breads.key.as_str(), breads.items.len()), ("breads", 2));
    let price = breads.fields.iter().find(|f| f.key == "price").unwrap();
    assert_eq!(price.kind, FieldKind::Number);
}

#[test]
fn files_of_one_name_get_their_own_address() {
    let b = parse_site(&zip(&[
        ("index.html", b"<p>a"),
        ("index.htm", b"<p>b"),
        ("A b.html", b"<p>c"),
        ("a_b.html", b"<p>d"),
        ("\u{65e5}.html", b"<p>e"),
        ("latin.html", b"<title>Caf\xe9</title>"),
    ]));
    let mut paths: Vec<&str> = b.pages.iter().map(|p| p.path.as_str()).collect();
    paths.sort_unstable();
    assert_eq!(paths, ["", "a-b", "a-b-2", "home", "latin", "page"]);
    assert!(b.pages.iter().any(|p| p.title == "Caf\u{e9}"));
}

#[test]
fn pages_that_only_a_script_writes_are_named_and_left_out() {
    let shell = b"<title>App</title><div id=root></div><script src=app.js></script>";
    let b = parse_site(&zip(&[("index.html", shell), ("about.html", b"<p>a")]));
    assert_eq!(b.pages.len(), 1);
    assert!(
        b.notes.iter().any(|n| n.name == "index.html"),
        "{:?}",
        b.notes
    );
    let alone = zip(&[("index.html", shell)]);
    let refused = parse("site.zip", Cursor::new(&alone), &ParseOptions::default());
    let said = refused.err().unwrap().to_string();
    assert!(said.contains("until a program writes them"), "{said}");
}
