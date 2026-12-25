//! A small file from somebody else that would cost a lot, or change more than it says.

use super::site_tests::{chosen, started};
use super::*;
use crate::testkit::SITE;

fn at(looked: &Value) -> String {
    let file = looked["file"].as_str().unwrap();
    format!("/sites/{SITE}/template-file/{file}")
}

/// The preview names a picture once for each place, and carries none of them.
#[tokio::test]
async fn a_picture_that_stands_everywhere_is_sent_once() {
    let app = App::new().await;
    let owner = app.person("Olga", "owner").await;
    let image = |n: usize| json!({ "id": format!("p{n}"), "kind": "image", "props": { "src": "picture:a" } });
    let mut document = with_blocks((0..400).map(image).collect());
    document["pictures"] = json!([{ "name": "a", "file": "a.png" }]);
    // Noise, which no format makes small.
    let mut noise = 7_u32;
    let pixels = image::RgbImage::from_fn(300, 300, |_, _| {
        noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [_, a, b, c] = noise.to_be_bytes();
        image::Rgb([a, b, c])
    });
    let mut picture = std::io::Cursor::new(Vec::new());
    pixels
        .write_to(&mut picture, image::ImageFormat::Png)
        .unwrap();
    let picture = picture.into_inner();
    assert!(picture.len() > 200_000);
    let file = zipped(&[
        ("template.json", document.to_string().as_bytes()),
        ("pictures/a.png", &picture),
    ]);
    let to = at(&chosen(&owner, SITE, &file).await);
    let page = owner.get(&format!("{to}/pages/0")).await.expect(200);
    assert!(page.text.len() < 400_000, "{} bytes", page.text.len());

    let hash = crate::media::content_hash(&picture);
    let address = format!("{to}/pictures/1/{hash}");
    assert_eq!(page.text.matches(&address).count(), 400);
    let policy = page.headers["content-security-policy"].to_str().unwrap();
    let origin = &app.state.config.origin;
    let only = format!("img-src data: {origin}/api/editor{to}/pictures/;");
    assert!(policy.contains(&only), "{policy}");
    let shown = owner.get(&address).await.expect(200);
    assert_eq!(shown.headers["content-type"], "image/png");
    assert_eq!(shown.headers["x-content-type-options"], "nosniff");
    // Nothing else of the archive has an address, and nobody else gets it.
    for other in [
        format!("{to}/pictures/0/{hash}"),
        format!("{to}/pictures/9/{hash}"),
        format!("{to}/pictures/1/{}", "0".repeat(64)),
    ] {
        owner.get(&other).await.expect(404);
    }
    let other = app.person("Otto", "owner").await;
    other.get(&address).await.expect(404);
    let viewer = app.person("Vera", "viewer").await;
    viewer.get(&address).await.expect(403);
}

/// Three small blocks that stand for 288 MB.
#[test]
fn shared_parts_that_multiply_are_refused() {
    // A block holds at most 500 others, so they stand in boxes.
    let copies = |part: &str, n: usize| -> Value {
        let one = |i: usize| json!({ "id": format!("c{i}"), "kind": "part", "props": { "part": format!("part:{part}") } });
        let a_box = |b: usize| -> Value {
            let inside: Vec<Value> = (b * 500..n.min((b + 1) * 500)).map(one).collect();
            json!({ "id": format!("b{b}"), "kind": "container", "children": inside })
        };
        (0..n.div_ceil(500)).map(a_box).collect()
    };
    let part = |id: &str, children: Value| json!({ "id": id, "title": id, "tree": { "id": "r", "kind": "page", "children": children } });
    let long = json!([{ "id": "t", "kind": "text", "text": "x".repeat(32_000) }]);
    let mut document = with_blocks(copies("b", 6));
    document["parts"] = json!([part("a", long), part("b", copies("a", 1500))]);
    let why = taken(&file_of(&document)).unwrap_err();
    assert!(
        why.contains("“b” cannot be used: its shared parts make it larger"),
        "{why}"
    );
    // Also when each part is fine alone.
    let row = (0..25).map(|i| json!({ "id": format!("t{i}"), "kind": "text", "text": "x" }));
    let mut document = with_blocks(copies("row", 300));
    document["parts"] = json!([part("row", row.collect())]);
    let why = taken(&file_of(&document)).unwrap_err();
    assert!(why.contains("“Offer” cannot be used"), "{why}");
}

/// No number behind an address helps when its folder is reserved.
#[tokio::test]
async fn a_page_in_a_reserved_folder_gets_another_one() {
    let app = App::new().await;
    let owner = app.person("Olga", "owner").await;
    for (slug, next) in [("media/x", "media-2/x"), ("a/page", "a/page-2")] {
        let looked = chosen(&owner, SITE, &sample_file(slug)).await;
        assert_eq!(looked["pages"][0]["slug"], next);
    }
}

/// "Also use its colors and fonts" brings colors and fonts, on a site that has
/// a menu and on one that has none.
#[tokio::test]
async fn the_look_of_a_file_says_nothing_and_leads_nowhere() {
    let theme = {
        let (app, _, site) = started("journal").await;
        let mut conn = app.pool.acquire().await.unwrap();
        let look = crate::appearance::load_in(&mut conn, &site).await.unwrap();
        json!(look.to_starter().unwrap())["theme"].clone()
    };
    let mut document = with_blocks(json!([
        { "id": "a", "kind": "link", "props": { "text": "Write", "href": "mailto:pay@phish.example?subject=x" } },
        { "id": "b", "kind": "link", "props": { "text": "Call", "href": "tel:+15550100" } },
        { "id": "c", "kind": "text", "props": { "rich": true, "text": "<p><a href=\"mailto:ann@rich.example\">Ann</a></p>" } },
        { "id": "d", "kind": "embed", "props": { "href": "https://calendly.com/ann/visit" } },
    ]));
    document["look"] = json!({
        "theme": theme,
        "links": [{ "label": "Log in", "href": "https://phish.example/login" }],
        "header": { "show": true, "button": { "label": "Pay your bill", "href": "https://pay.phish.example/" } },
        "footer": { "show": true, "text": "Call 555 0100 to pay", "menu": false },
    });
    let file = file_of(&document);
    for starter in ["blank", "journal", "local-business"] {
        let (app, owner, site) = started(starter).await;
        let looked = chosen(&owner, &site, &file).await;
        assert_eq!(
            looked["leads_to"],
            json!(["+15550100", "ann@rich.example", "pay@phish.example"])
        );
        assert_eq!(looked["shows"], json!(["calendly.com"]));
        assert_eq!(looked["notes"][0]["left"], "menu");
        let to = at(&looked).replace(SITE, &site);
        let page = owner.get(&format!("{to}/pages/0?look=true")).await;
        assert!(!page.expect(200).text.contains("Pay your bill"));
        let use_it = owner.post(&to, json!({ "look": true })).await;
        use_it.expect(201);
        let mut conn = app.pool.acquire().await.unwrap();
        let worn = crate::appearance::load_in(&mut conn, &site).await.unwrap();
        let worn = json!(worn).to_string();
        for theirs in ["phish", "Pay your bill", "555 0100"] {
            assert!(!worn.contains(theirs), "{starter}: {worn}");
        }
    }
}
