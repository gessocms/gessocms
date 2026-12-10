//! Output-folder writer tests.

use gesso_render::{write_site, Node, NodeKind, Page, RenderError, RenderOptions, Site};

#[test]
fn writes_pretty_urls_sitemap_and_robots() {
    let home = Page::new(
        "p1",
        "",
        "Home",
        Node::new("h", NodeKind::Heading)
            .with_text("Home")
            .with_level(1),
    );
    let about = Page::new(
        "p2",
        "about",
        "About",
        Node::new("h", NodeKind::Heading)
            .with_text("About")
            .with_level(1),
    );
    let mut site = Site::single(home);
    site.pages.push(about);

    let dir = tempfile::tempdir().unwrap();
    let report = write_site(&site, dir.path(), &RenderOptions::default()).unwrap();

    assert!(report.files.iter().any(|f| f == "index.html"));
    assert!(report.files.iter().any(|f| f == "about/index.html"));
    assert!(report.files.iter().any(|f| f == "sitemap.xml"));
    assert!(report.files.iter().any(|f| f == "robots.txt"));

    let home_html = std::fs::read_to_string(dir.path().join("index.html")).unwrap();
    assert!(home_html.contains("<h1>Home</h1>"));
    assert!(!home_html.contains("<script"));
    assert!(!home_html.contains(".js"));

    let about_html = std::fs::read_to_string(dir.path().join("about/index.html")).unwrap();
    assert!(about_html.contains("<h1>About</h1>"));
    assert!(about_html.contains("rel=\"canonical\" href=\"https://example.com/about/\""));

    let sitemap = std::fs::read_to_string(dir.path().join("sitemap.xml")).unwrap();
    assert!(sitemap.contains("https://example.com/"));
    assert!(sitemap.contains("https://example.com/about/"));

    let robots = std::fs::read_to_string(dir.path().join("robots.txt")).unwrap();
    assert!(robots.contains("Sitemap: https://example.com/sitemap.xml"));

    let js_files: Vec<_> = walkdir_js(dir.path());
    assert!(
        js_files.is_empty(),
        "published output must not include JS files: {js_files:?}"
    );
}

#[test]
fn rejects_duplicate_and_unsafe_slugs() {
    let a = Page::new("p1", "about", "A", Node::new("n", NodeKind::Section));
    let b = Page::new("p2", "about", "B", Node::new("n", NodeKind::Section));
    let mut site = Site::single(a);
    site.pages.push(b);
    let dir = tempfile::tempdir().unwrap();
    let err = write_site(&site, dir.path(), &RenderOptions::default()).unwrap_err();
    assert!(matches!(err, RenderError::DuplicateSlug(_)));

    let evil = Page::new("p1", "../etc", "X", Node::new("n", NodeKind::Section));
    let site = Site::single(evil);
    let err = write_site(&site, dir.path(), &RenderOptions::default()).unwrap_err();
    assert!(matches!(err, RenderError::InvalidSlug(_)));
}

fn walkdir_js(root: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    fn rec(dir: &std::path::Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if path.is_dir() {
                rec(&path, out);
            } else if path.extension().and_then(|e| e.to_str()) == Some("js") {
                out.push(path.display().to_string());
            }
        }
    }
    rec(root, &mut out);
    out
}
