//! Blocks that the server draws, from the editor to the published page.

use crate::media::inspect::samples;
use crate::testkit::{App, Person, SITE};
use gesso_core::content::new_id;
use serde_json::{json, Value};

struct Desk {
    app: App,
    owner: Person,
    page: String,
}

impl Desk {
    async fn new() -> Self {
        let app = App::new().await;
        let owner = app.person("olive", "owner").await;
        let page = app.page("contact").await;
        Self { app, owner, page }
    }

    async fn place(&self, kind: &str, props: Value) -> String {
        let root: String = sqlx::query_scalar("SELECT tree_json ->> 'id' FROM pages WHERE id = ?")
            .bind(&self.page)
            .fetch_one(&self.app.pool)
            .await
            .unwrap();
        let id = new_id();
        let node = json!({ "id": id, "kind": kind, "props": props, "children": [] });
        let op = json!({ "op": "insert", "parent": root, "index": 0, "node": node });
        let changes = format!("/sites/s/pages/{}/changes", self.page);
        let change = json!({ "keep": true, "patch": [op] });
        self.owner.post(&changes, change).await.expect(201);
        id
    }

    async fn publish(&self) {
        let path = format!("/pages/{}/publish", self.page);
        self.owner.post(&path, json!({})).await.expect(200);
        self.app.same_as_a_full_build().await;
    }

    async fn drawn(&self) -> Value {
        let bound = format!("/pages/{}/bound", self.page);
        self.owner.get(&bound).await.expect(200).json()["drawn"].clone()
    }

    fn live(&self) -> String {
        let file = self.app.state.public_dir.join("contact/index.html");
        std::fs::read_to_string(file).unwrap()
    }
}

#[tokio::test]
async fn a_form_on_a_page_is_as_open_as_the_form() {
    let desk = Desk::new().await;
    let forms = format!("/sites/{SITE}/forms");
    let form = json!({ "title": "Write \"us\"", "fields": [
        { "label": "Name", "kind": "text", "required": true },
        { "label": "Message", "kind": "textarea", "required": false },
    ]});
    let made = desk.owner.post(&forms, form).await.expect(201).json();
    let form = made["id"].as_str().unwrap().to_owned();
    let block = desk.place("form", json!({ "form": form })).await;
    desk.publish().await;

    let live = desk.live();
    assert!(
        live.contains(&format!(
            "<div class=\"site-form\"><form method=\"post\" action=\"/forms/{form}\" aria-label=\"Write &quot;us&quot;\">"
        )),
        "{live}"
    );
    let field = format!(
        "id=\"{}-field0\" name=\"field0\" required",
        form.to_ascii_lowercase()
    );
    assert!(live.contains(&field), "{live}");
    assert!(
        !live.contains("<script") && live.contains(".site-form input")
            || live.contains(".site-form :is(input")
    );
    // The canvas shows the same.
    let drawn = desk.drawn().await;
    assert!(live.contains(drawn[block.as_str()].as_str().unwrap()));

    // It is taken and answered like one on a page of its own.
    let path = format!("/forms/{form}");
    assert_eq!(
        desk.app
            .submit(&path, "field0=Ida&field1=Hi&_gotcha=")
            .await,
        200
    );

    let form = format!("{forms}/{form}");
    let before = desk.app.state.rebuild.asked();
    desk.owner
        .patch(&form, json!({ "active": false }))
        .await
        .expect(204);
    desk.app.rebuilt(before).await;
    let live = desk.live();
    assert!(!live.contains("<form") && live.contains("<div class=\"site-form\"><p>"));
    desk.app.same_as_a_full_build().await;

    let before = desk.app.state.rebuild.asked();
    desk.owner.delete(&form).await.expect(204);
    desk.app.rebuilt(before).await;
    assert!(!desk.live().contains("<div class=\"site-form\">"));
    assert_eq!(desk.drawn().await, Value::Null);
}

#[tokio::test]
async fn a_film_and_an_icon_are_shown_as_published() {
    let desk = Desk::new().await;
    let sent = desk
        .owner
        .send_file("/media", "shop.mp4", &samples::video(), &[])
        .await;
    let film = sent.expect(201).json()["src"].as_str().unwrap().to_owned();
    let still = desk.owner.upload(7).await["src"]
        .as_str()
        .unwrap()
        .to_owned();
    let video = desk
        .place(
            "video",
            json!({ "src": film, "poster": still, "text": "Our shop" }),
        )
        .await;
    let icon = desk
        .place("icon", json!({ "icon": "phone", "href": "tel:+15550100" }))
        .await;
    let elsewhere = desk
        .place("video", json!({ "src": "https://films.example/a.mp4" }))
        .await;
    desk.publish().await;

    let (live, drawn) = (desk.live(), desk.drawn().await);
    for id in [&video, &icon] {
        // The canvas does not know which picture is the first of the page.
        let html = drawn[id.as_str()].as_str().unwrap();
        let html = html.replace(" loading=\"lazy\"", "");
        assert!(live.contains(&html), "{html}\n{live}");
    }
    // Not wider than a page, so in its own size.
    let poster = still.replace(".png", ".webp");
    assert!(live.contains(&format!(
        "<video class=\"gesso-video\" src=\"{film}\" poster=\"{poster}\" "
    )));
    assert!(!live.contains(" loading=\"lazy\""), "{live}");
    assert!(
        live.contains("<a class=\"gesso-icon\" href=\"tel:+15550100\" aria-label=\"Telephone\">")
    );
    // A film of another host would not load, so nothing is shown for it.
    assert_eq!(drawn.get(elsewhere.as_str()), None);
    assert!(!live.contains("films.example"));
    for file in [film, still] {
        let file = desk.app.state.public_dir.join(file.trim_start_matches('/'));
        assert!(file.is_file(), "{}", file.display());
    }
}

/// The canvas and the page show the same size of it. The file itself stays in the
/// site: a page from before, in the cache of a browser, still asks for it.
#[tokio::test]
async fn a_large_picture_before_a_film_is_shown_in_a_size_for_pages() {
    let desk = Desk::new().await;
    let sent = desk
        .owner
        .send_file("/media", "shop.mp4", &samples::video(), &[])
        .await;
    let film = sent.expect(201).json()["src"].as_str().unwrap().to_owned();
    let plain = image::RgbImage::from_pixel(2000, 1000, image::Rgb([90, 40, 20]));
    // Small squares in two colors: a copy with soft edges is a larger file.
    let sharp = image::RgbImage::from_fn(2000, 1000, |x, y| {
        let (x, y) = (x / 8, y / 8);
        let on = (x * x * 7 + y * 13 + x * y * 5) % 11 < 5;
        image::Rgb([if on { 0 } else { 255 }; 3])
    });
    for (picture, small) in [(plain, true), (sharp, false)] {
        let mut png = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let sent = desk
            .owner
            .send_file("/media", "shop.png", &png.into_inner(), &[])
            .await;
        let still = sent.expect(201).json()["src"].as_str().unwrap().to_owned();
        let video = desk
            .place("video", json!({ "src": film, "poster": still }))
            .await;
        desk.publish().await;

        // The new film is the first on the page.
        let (live, drawn) = (desk.live(), desk.drawn().await);
        let html = drawn[&video].as_str().unwrap();
        let html = html.replace(" loading=\"lazy\"", "");
        assert!(live.contains(&html), "{html}\n{live}");
        let (_, poster) = live.split_once(" poster=\"").unwrap();
        let (poster, _) = poster.split_once('"').unwrap();
        let name = still.strip_suffix(".png").unwrap();
        let copy = poster.starts_with(&format!("{name}-1600."));
        assert!(if small { copy } else { poster == still }, "{poster}");
        let len = |src: &str| {
            let file = desk.app.state.public_dir.join(src.trim_start_matches('/'));
            std::fs::metadata(file).unwrap().len()
        };
        assert!(len(poster) <= len(&still));
        assert_eq!(len(&format!("{name}-1600.png")) > len(&still), !small);
    }
}

/// Only a page with a search box brings a script, and only then does the site
/// have what can be found.
#[tokio::test]
async fn a_search_box_brings_what_it_needs() {
    let desk = Desk::new().await;
    desk.place("text", json!({ "text": "Bread" })).await;
    desk.publish().await;
    let public = &desk.app.state.public_dir;
    assert!(!public.join("search-index.json").exists());
    assert!(!desk.live().contains("<script"));

    let id = desk.place("search", json!({})).await;
    let drawn = desk.drawn().await;
    let shown = drawn[&id].as_str().unwrap();
    assert!(shown.starts_with("<form class=\"gesso-search\" role=\"search\""));
    assert!(!shown.contains("<script"), "{shown}");

    desk.publish().await;
    let live = desk.live();
    let (_, src) = live.split_once("<script type=\"module\" src=\"/").unwrap();
    let (src, _) = src.split_once('"').unwrap();
    assert!(src.starts_with("media/gesso/search-"), "{src}");
    assert!(public.join(src).is_file());
    let read = |rel: &str| std::fs::read_to_string(public.join(rel)).unwrap();
    let list: Value = serde_json::from_str(&read("search-index.json")).unwrap();
    let words = list["rooms"][0]["words"][0][1].as_str().unwrap();
    let words = read(&format!("media/gesso/words-{words}.txt"));
    assert!(words.lines().any(|line| line == "bread 0"), "{words}");
    // The large file is only for a search box that somebody makes.
    assert!(!public.join("search.json").exists());
    let headers = std::fs::read_to_string(public.join("_headers")).unwrap();
    assert!(headers.contains("script-src 'self';"), "{headers}");
}

#[tokio::test]
async fn the_canvas_shows_the_headings_and_the_way_as_published() {
    let desk = Desk::new().await;
    let text = json!({ "text": "Opening hours", "level": 2 });
    let heading = desk.place("heading", text).await;
    let contents = desk.place("contents", json!({})).await;
    let way = desk.place("breadcrumbs", json!({})).await;
    let drawn = desk.drawn().await;
    desk.publish().await;
    let live = desk.live();
    for id in [&contents, &way] {
        let shown = drawn[id].as_str().unwrap();
        assert!(live.contains(shown), "{shown} in {live}");
    }
    assert!(drawn[&contents]
        .as_str()
        .unwrap()
        .contains(">Opening hours</a>"));
    assert!(drawn[&heading].is_null());
}
