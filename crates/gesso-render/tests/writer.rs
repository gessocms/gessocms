//! Output-folder writer tests.

use gesso_render::{
    write_site, write_site_with, ExtensionRuntime, RenderError, RenderNode, RenderNodeKind,
    RenderOptions, RenderPage, RenderSite,
};
use serde_json::json;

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
    assert!(not_found.contains(">Page not found</h1>"));
    assert!(!not_found.contains("canonical"));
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

fn heading_page(slug: &str, title: &str) -> RenderPage {
    RenderPage::new(
        format!("id-{slug}"),
        slug,
        title,
        RenderNode::new("h", RenderNodeKind::Heading).with_text(title),
    )
}

#[test]
fn a_site_without_a_public_address_never_invents_one() {
    let mut home = heading_page("", "Home");
    home.seo.metadata_enabled = true;
    home.seo.social_image = Some("/media/share.png".into());
    let mut site = RenderSite::single(home);
    site.base_url = String::new();
    site.pages.push(heading_page("about", "About"));
    let cfg = json!({});
    let ext = ExtensionRuntime::load([
        ("rss-feed", &cfg),
        ("llms-txt", &cfg),
        ("json-ld-article", &cfg),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let report = write_site_with(&site, dir.path(), &RenderOptions::default(), &ext).unwrap();
    assert!(
        !report.files.iter().any(|f| f == "sitemap.xml"),
        "a sitemap needs absolute URLs"
    );
    for file in &report.files {
        let body = std::fs::read_to_string(dir.path().join(file)).unwrap();
        for bad in [
            "localhost",
            "example.com",
            "rel=\"canonical\"",
            "og:url",
            "og:image",
        ] {
            assert!(!body.contains(bad), "{bad} in {file}: {body}");
        }
    }
    let read = |f: &str| std::fs::read_to_string(dir.path().join(f)).unwrap();
    assert!(!read("robots.txt").contains("Sitemap"));
    assert!(read("index.html").contains("href=\"/feed.xml\""));
    assert!(read("feed.xml").contains("<link>/about/</link>"));
    assert!(read("llms.txt").contains("(/about/)"));
}

#[test]
fn an_absolute_canonical_survives_without_a_public_address() {
    let mut home = heading_page("", "Home");
    home.seo.canonical = Some("https://original.test/post/".into());
    let mut site = RenderSite::single(home);
    site.base_url = String::new();
    let dir = tempfile::tempdir().unwrap();
    write_site(&site, dir.path(), &RenderOptions::default()).unwrap();
    assert!(std::fs::read_to_string(dir.path().join("index.html"))
        .unwrap()
        .contains("rel=\"canonical\" href=\"https://original.test/post/\""));
}

#[test]
fn a_site_without_a_home_page_gets_a_front_page_that_links_its_pages() {
    let mut site = RenderSite::single(heading_page("about", "About <us>"));
    let mut hidden = heading_page("unlisted", "Unlisted");
    hidden.seo.noindex = true;
    site.pages.push(hidden);
    site.name = "Acme".into();
    let dir = tempfile::tempdir().unwrap();
    let report = write_site(&site, dir.path(), &RenderOptions::default()).unwrap();
    assert!(report.files.iter().any(|f| f == "index.html"));
    let front = std::fs::read_to_string(dir.path().join("index.html")).unwrap();
    assert!(front.contains("<title>Acme</title>"), "{front}");
    assert!(front.contains("<a href=\"/about/\">About &lt;us&gt;</a>"));
    assert!(front.contains("noindex") && !front.contains("Unlisted"));
    assert!(front.contains("max-width:640px"), "{front}");

    site.pages.push(heading_page("", "Real home"));
    let dir = tempfile::tempdir().unwrap();
    write_site(&site, dir.path(), &RenderOptions::default()).unwrap();
    assert!(std::fs::read_to_string(dir.path().join("index.html"))
        .unwrap()
        .contains("Real home"));
}

#[test]
fn a_site_without_pages_has_no_front_page() {
    let mut site = RenderSite::single(heading_page("", "x"));
    site.pages.clear();
    let dir = tempfile::tempdir().unwrap();
    let report = write_site(&site, dir.path(), &RenderOptions::default()).unwrap();
    assert!(!report.files.iter().any(|f| f == "index.html"));
}

#[test]
fn the_site_language_reaches_pages_and_feeds() {
    let mut site = RenderSite::single(heading_page("", "Home"));
    site.lang = "ar-EG".into();
    let cfg = json!({});
    let ext = ExtensionRuntime::load([("rss-feed", &cfg), ("json-ld-article", &cfg)]);
    let dir = tempfile::tempdir().unwrap();
    write_site_with(&site, dir.path(), &RenderOptions::default(), &ext).unwrap();
    let read = |f: &str| std::fs::read_to_string(dir.path().join(f)).unwrap();
    assert!(read("index.html").contains("<html lang=\"ar-EG\" dir=\"rtl\">"));
    assert!(read("index.html").contains("\"inLanguage\":\"ar-EG\""));
    assert!(read("feed.xml").contains("<language>ar-EG</language>"));
}
