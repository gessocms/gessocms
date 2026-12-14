//! Output-folder writer tests.

use gesso_render::{
    write_site, RenderError, RenderNode, RenderNodeKind, RenderOptions, RenderPage, RenderSite,
};

#[test]
fn writes_pretty_urls_sitemap_and_robots() {
    let home = RenderPage::new(
        "p1",
        "",
        "Home",
        RenderNode::new("h", RenderNodeKind::Heading)
            .with_text("Home")
            .with_level(1),
    );
    let about = RenderPage::new(
        "p2",
        "about",
        "About",
        RenderNode::new("h", RenderNodeKind::Heading)
            .with_text("About")
            .with_level(1),
    );
    let mut site = RenderSite::single(home);
    site.pages.push(about);

    let dir = tempfile::tempdir().unwrap();
    let report = write_site(&site, dir.path(), &RenderOptions::default()).unwrap();

    assert!(report.files.iter().any(|f| f == "index.html"));
    assert!(report.files.iter().any(|f| f == "about/index.html"));
    assert!(report.files.iter().any(|f| f == "sitemap.xml"));
    assert!(report.files.iter().any(|f| f == "robots.txt"));
    assert!(report.files.iter().any(|f| f == "404.html"));
    let not_found = std::fs::read_to_string(dir.path().join("404.html")).unwrap();
    assert!(not_found.contains("<h1>Page not found</h1>"));
    assert!(not_found.contains("href=\"/\""));
    assert!(not_found.contains("noindex"));
    assert!(!not_found.contains("<script"));
    assert!(!std::fs::read_to_string(dir.path().join("sitemap.xml"))
        .unwrap()
        .contains("404.html"));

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
    let a = RenderPage::new(
        "p1",
        "about",
        "A",
        RenderNode::new("n", RenderNodeKind::Section),
    );
    let b = RenderPage::new(
        "p2",
        "about",
        "B",
        RenderNode::new("n", RenderNodeKind::Section),
    );
    let mut site = RenderSite::single(a);
    site.pages.push(b);
    let dir = tempfile::tempdir().unwrap();
    let err = write_site(&site, dir.path(), &RenderOptions::default()).unwrap_err();
    assert!(matches!(err, RenderError::DuplicateSlug(_)));

    let evil = RenderPage::new(
        "p1",
        "../etc",
        "X",
        RenderNode::new("n", RenderNodeKind::Section),
    );
    let site = RenderSite::single(evil);
    let err = write_site(&site, dir.path(), &RenderOptions::default()).unwrap_err();
    assert!(matches!(err, RenderError::InvalidSlug(_)));

    let long = "a".repeat(65);
    let huge = RenderPage::new(
        "p1",
        long,
        "X",
        RenderNode::new("n", RenderNodeKind::Section),
    );
    let site = RenderSite::single(huge);
    let err = write_site(&site, dir.path(), &RenderOptions::default()).unwrap_err();
    assert!(matches!(err, RenderError::InvalidSlug(_)));
    assert!(dir.path().read_dir().unwrap().next().is_none());
}

#[test]
fn slash_only_slug_is_home_and_duplicates_empty() {
    let home = RenderPage::new(
        "p1",
        "",
        "Home",
        RenderNode::new("n", RenderNodeKind::Section),
    );
    let slashes = RenderPage::new(
        "p2",
        "//",
        "Also home",
        RenderNode::new("n", RenderNodeKind::Section),
    );
    let mut site = RenderSite::single(home);
    site.pages.push(slashes);
    let dir = tempfile::tempdir().unwrap();
    let err = write_site(&site, dir.path(), &RenderOptions::default()).unwrap_err();
    assert!(matches!(err, RenderError::DuplicateSlug(_)));
    assert!(!dir.path().join("index.html").exists());
}

#[test]
fn rejects_base_url_newline_before_writing_robots() {
    let page = RenderPage::new(
        "p1",
        "",
        "Home",
        RenderNode::new("n", RenderNodeKind::Section),
    );
    let mut site = RenderSite::single(page);
    site.base_url = "https://x.test\nDisallow: /".into();
    let dir = tempfile::tempdir().unwrap();
    let err = write_site(&site, dir.path(), &RenderOptions::default()).unwrap_err();
    assert!(matches!(err, RenderError::InvalidBaseUrl(_)));
    assert!(!dir.path().join("robots.txt").exists());
}

#[test]
fn refuses_symlink_escape_out_of_output_dir() {
    let page = RenderPage::new(
        "p1",
        "about",
        "About",
        RenderNode::new("h", RenderNodeKind::Heading)
            .with_text("About")
            .with_level(1),
    );
    let site = RenderSite::single(page);
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join("out");
    let elsewhere = dir.path().join("elsewhere");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, out.join("about")).unwrap();
    let err = write_site(&site, &out, &RenderOptions::default()).unwrap_err();
    assert!(matches!(err, RenderError::PathEscape(_)));
    assert!(
        !elsewhere.join("index.html").exists(),
        "publish must not follow a planted symlink out of the output folder"
    );
}

#[test]
fn atomic_write_leaves_no_tmp_files() {
    let page = RenderPage::new(
        "p1",
        "",
        "Home",
        RenderNode::new("h", RenderNodeKind::Heading)
            .with_text("Home")
            .with_level(1),
    );
    let site = RenderSite::single(page);
    let dir = tempfile::tempdir().unwrap();
    write_site(&site, dir.path(), &RenderOptions::default()).unwrap();
    let leftovers: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| {
            let name = e.ok()?.file_name();
            let s = name.to_string_lossy();
            s.ends_with(".tmp").then(|| s.into_owned())
        })
        .collect();
    assert!(leftovers.is_empty(), "tmp files left behind: {leftovers:?}");
}

#[test]
fn atomic_write_does_not_follow_planted_tmp_symlink() {
    let page = RenderPage::new(
        "p1",
        "",
        "Home",
        RenderNode::new("h", RenderNodeKind::Heading)
            .with_text("Home")
            .with_level(1),
    );
    let site = RenderSite::single(page);
    let dir = tempfile::tempdir().unwrap();
    let scratch = dir.path().join("scratch.txt");
    std::fs::write(&scratch, b"secret").unwrap();
    std::os::unix::fs::symlink(&scratch, dir.path().join("sitemap.xml.tmp")).unwrap();
    write_site(&site, dir.path(), &RenderOptions::default()).unwrap();
    assert_eq!(std::fs::read(&scratch).unwrap(), b"secret");
    let sitemap = std::fs::read_to_string(dir.path().join("sitemap.xml")).unwrap();
    assert!(sitemap.contains("<urlset"));
    assert!(!dir.path().join("sitemap.xml").is_symlink());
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
