use super::*;
use crate::import::migrate::front_of;
use crate::testkit::{App, Person, SITE};
use gesso_core::blocks::{self, PropType};
use gesso_core::changes::{to_stored, Node};
use gesso_core::content::FieldType;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::io::{Cursor, Read};

type Files = BTreeMap<String, Vec<u8>>;

async fn taken(app: &App) -> (Files, Counts) {
    let site = crate::publish::resolve_site(&app.pool, None).await.unwrap();
    let (media, spool) = (app.state.config.media_dir(), &app.state.media.spool_dir);
    let packed = pack(&app.pool, &site, &media, spool, Everything(true))
        .await
        .unwrap();
    let out = write_all(&packed, ZipWriter::new(Cursor::new(Vec::new()))).unwrap();
    let counts = packed.counts.clone();
    drop(packed);
    let left = fs::read_dir(spool).unwrap().count();
    assert_eq!(left, 0, "nothing unfinished stays");
    (unpacked(out.into_inner()), counts)
}

fn unpacked(bytes: Vec<u8>) -> Files {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = Files::new();
    for at in 0..zip.len() {
        let mut entry = zip.by_index(at).unwrap();
        let name = entry.name().unwrap().into_owned();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        assert!(out.insert(name.clone(), bytes).is_none(), "{name} twice");
    }
    out
}

fn text<'a>(files: &'a Files, name: &str) -> &'a str {
    let all: Vec<&String> = files.keys().collect();
    let bytes = files.get(name);
    std::str::from_utf8(bytes.unwrap_or_else(|| panic!("no {name} in {all:?}"))).unwrap()
}

fn read(files: &Files, name: &str) -> Value {
    serde_json::from_str(text(files, name)).unwrap()
}

fn id(body: &Value) -> String {
    body["id"].as_str().unwrap().to_owned()
}

async fn upload(owner: &Person, name: &str, shade: u8) -> Value {
    let mut png = Cursor::new(Vec::new());
    image::RgbImage::from_pixel(40, 40, image::Rgb([shade; 3]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();
    let sent = owner.send_file("/media", name, &png, &[]).await;
    sent.expect(201).json()
}

async fn collection(owner: &Person, name: &str, fields: Vec<Value>) -> String {
    let path = "/sites/s/collections";
    let made = owner.post(path, json!({ "name": name })).await.expect(201);
    let made = id(&made.json());
    for field in fields {
        let path = format!("/collections/{made}/fields");
        owner.post(&path, field).await.expect(201);
    }
    made
}

/// The file in the ZIP that `media.json` names for this upload.
fn file_of(files: &Files, media: &Value) -> String {
    let all = read(files, "media.json");
    let all = all.as_array().unwrap();
    let entry = all.iter().find(|one| one["id"] == media["id"]).unwrap();
    assert_eq!(entry["address"], media["src"]);
    assert_eq!(entry["missing"], false);
    entry["file"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn every_kind_of_field_is_in_both_forms_with_its_files() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let mut pictures = Vec::new();
    for shade in 1..=6 {
        pictures.push(upload(&owner, &format!("Photo {shade}.png"), shade).await);
    }
    let picture = |at: usize| pictures[at]["id"].clone();
    let shown = pictures[4]["src"].as_str().unwrap();
    let html = |word: &str| {
        format!("<p>{word} <strong>loud</strong> <img src=\"{shown}\" alt=\"Inside\"></p>")
    };

    let people = collection(&owner, "People", vec![]).await;
    let ada = json!({ "slug": "ada", "data": { "title": "Ada" } });
    let ada = owner
        .post(&format!("/collections/{people}/items"), ada)
        .await;
    let ada = id(&ada.expect(201).json());

    // A new kind of field does not compile here until it is thought of.
    let sample = |kind: FieldType| -> (Value, Value, Value) {
        let same = |value: Value| (json!({}), value.clone(), value);
        match kind {
            FieldType::Text => same(json!("One \"line\": with # signs")),
            FieldType::LongText => same(json!("Two\nlines - and a dash")),
            FieldType::RichText => (json!({}), json!(html("Words")), Value::Null),
            FieldType::Number => same(json!(12.5)),
            FieldType::Date => same(json!("2026-12-31")),
            FieldType::DateTime => same(json!("2026-12-31T09:30:00Z")),
            FieldType::Bool => same(json!(true)),
            FieldType::Select => (
                json!({ "options": [{ "value": "red" }, { "value": "blue" }], "multiple": true }),
                json!(["red", "blue"]),
                json!(["red", "blue"]),
            ),
            FieldType::Image => (json!({}), picture(0), json!([0])),
            FieldType::Gallery => (json!({}), json!([picture(1), picture(2)]), json!([1, 2])),
            FieldType::File => (json!({}), picture(3), json!([3])),
            FieldType::Url => same(json!("https://example.com/a?b=c")),
            FieldType::Email => same(json!("ada@example.com")),
            FieldType::Color => same(json!("#aabbcc")),
            FieldType::Reference => (
                json!({ "collection": "people" }),
                json!(ada),
                json!("people/ada"),
            ),
            FieldType::MultiRef => (
                json!({ "collection": "people" }),
                json!([ada]),
                json!(["people/ada"]),
            ),
            FieldType::Repeater => (
                json!({ "fields": [
                    { "key": "label", "name": "Label", "type": "text" },
                    { "key": "shot", "name": "Shot", "type": "image" },
                    { "key": "said", "name": "Said", "type": "richtext" } ] }),
                json!([{ "label": "First", "shot": picture(5), "said": html("Row") }]),
                Value::Null,
            ),
            FieldType::Json => same(json!({ "deep": [1, { "er": null }], "n": "---" })),
        }
    };
    let key = |kind: FieldType| format!("f_{}", json!(kind).as_str().unwrap());
    let (mut fields, mut data) = (Vec::new(), Map::new());
    // Names that the front of a Markdown file has a use for as well.
    for name in ["slug", "draft", "date", "gesso", "yes"] {
        fields.push(json!({ "name": name, "key": name, "type": "text" }));
        data.insert(name.into(), format!("own {name}").into());
    }
    data.insert("title".into(), "All of it".into());
    for kind in FieldType::ALL {
        let (options, value, _) = sample(kind);
        let key = key(kind);
        fields.push(json!({ "name": key, "key": key, "type": kind, "options": options }));
        data.insert(key, value);
    }
    fields.push(json!({ "name": "Aside", "key": "aside", "type": "richtext" }));
    data.insert("aside".into(), html("Aside").into());
    let things = collection(&owner, "Things", fields).await;
    let made = json!({ "slug": "all-of-it", "data": data });
    let made = owner
        .post(&format!("/collections/{things}/items"), made)
        .await;
    let made = id(&made.expect(201).json());
    owner.publish(&format!("/items/{made}")).await.expect(200);
    // Online it stays as it was.
    let newer = json!({ "set": { "title": "Newer" } });
    owner
        .patch(&format!("/items/{made}"), newer)
        .await
        .expect(200);

    let (files, counts) = taken(&app).await;
    assert_eq!((counts.items, counts.files, counts.missing), (2, 6, 0));

    let about = read(&files, "site.json");
    let types = about["types"].as_array().unwrap();
    let ours = types.iter().find(|one| one["slug"] == "things").unwrap();
    assert_eq!(ours["fields"].as_array().unwrap().len(), 1 + 5 + 18 + 1);

    let all = read(&files, "content/things.json");
    let entry = &all[0];
    assert_eq!(entry["state"], "changed");
    assert_eq!(entry["data"]["title"], "Newer");
    let mut stored = entry["online"]["data"].as_object().unwrap().clone();
    for (key, value) in &data {
        assert_eq!(stored.remove(key).as_ref(), Some(value), "{key}");
    }
    assert!(stored.is_empty(), "{stored:?}");

    let names: Vec<String> = pictures.iter().map(|one| file_of(&files, one)).collect();
    for name in &names {
        assert!(name.starts_with("media/photo-"), "{name}");
        assert!(files[name].starts_with(b"\x89PNG"), "{name}");
    }
    let file = |at: u64| json!(format!("../../{}", names[at as usize]));

    let (front, body) = front_of(text(&files, "content/things/all-of-it.md"));
    for name in ["slug", "draft", "date", "gesso", "yes"] {
        assert_eq!(front[name], format!("own {name}"));
    }
    assert_eq!(front["title"], "All of it");
    assert_eq!(front["gesso_"]["id"], made);
    assert_eq!(front["gesso_"]["body"], "f_richtext");
    for kind in FieldType::ALL {
        let (.., want) = sample(kind);
        let want = match kind {
            FieldType::Image | FieldType::File => file(want[0].as_u64().unwrap()),
            FieldType::Gallery => json!([file(1), file(2)]),
            FieldType::RichText | FieldType::Repeater => continue,
            _ => want,
        };
        assert_eq!(front[&key(kind)], want, "{kind:?}");
    }
    let words = |word: &str| {
        let inside = file(4);
        format!("{word} **loud** ![Inside]({})", inside.as_str().unwrap())
    };
    assert_eq!(body.trim(), words("Words"));
    assert_eq!(front["aside"], words("Aside"));
    let row = &front["f_repeater"][0];
    assert_eq!(row["label"], "First");
    assert_eq!(row["shot"], file(5));
    assert_eq!(row["said"], words("Row"));
}

/// Every text, address and picture that somebody can put into a block.
#[tokio::test]
async fn every_block_brings_its_words_links_and_pictures() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let picture = upload(&owner, "Cat.png", 9).await;
    let src = picture["src"].as_str().unwrap();
    let (mut children, mut wanted) = (Vec::new(), Vec::new());
    for (n, (kind, block)) in blocks::all().enumerate() {
        let mut props = BTreeMap::new();
        for (name, prop) in &block.props {
            let value = match prop.kind {
                PropType::Text => json!(format!("Say {kind} {name}")),
                PropType::Url if kind == "embed" => json!("https://vimeo.com/7612345"),
                PropType::Url => json!(format!("/to-{kind}-{name}")),
                PropType::Picture => json!(src),
                _ => continue,
            };
            props.insert(name.clone(), value.clone());
            // The words for people who do not see a picture stay with it.
            wanted.push((kind, value.as_str().unwrap().to_owned()));
        }
        let mut node = Node {
            id: format!("b{n}"),
            kind: kind.to_owned(),
            props,
            style: BTreeMap::new(),
            content: None,
            binding: None,
            children: Vec::new(),
        };
        if block.holds && kind != "collection-list" {
            let word = format!("In a {kind}");
            wanted.push((kind, word.clone()));
            let mut inside = Node {
                id: format!("b{n}c"),
                kind: "text".into(),
                props: [("text".to_owned(), json!(word))].into(),
                style: BTreeMap::new(),
                content: None,
                binding: None,
                children: Vec::new(),
            };
            if kind == "table" {
                let cell = inside.clone();
                inside.kind = "container".into();
                inside.id.push('r');
                inside.props.clear();
                inside.children = vec![cell];
            }
            node.children.push(inside);
        }
        children.push(node);
    }
    let root = Node {
        id: "root".into(),
        kind: "page".into(),
        props: BTreeMap::new(),
        style: BTreeMap::new(),
        content: None,
        binding: None,
        children,
    };
    let (tree, seo) = to_stored(&root);
    for (page, slug, kind) in [("p1", "docs/all", "page"), ("p2", "part:p2", "part")] {
        sqlx::query(
            "INSERT INTO pages (id, site_id, slug, title, tree_json, seo_json, updated_at, page_kind)
             VALUES (?, ?, ?, 'All: blocks', ?, ?, 1, ?)",
        )
        .bind(page)
        .bind(SITE)
        .bind(slug)
        .bind(json!(tree).to_string())
        .bind(json!(seo).to_string())
        .bind(kind)
        .execute(&app.pool)
        .await
        .unwrap();
    }

    let (files, counts) = taken(&app).await;
    assert_eq!(counts.pages, 1);
    let pages = read(&files, "pages.json");
    let entry = &pages[0];
    assert_eq!(entry["address"], "/docs/all");
    assert_eq!(entry["state"], "draft");
    let blocks = entry["content"]["children"].as_array().unwrap();
    assert_eq!(blocks.len(), root.children.len());
    for (block, was) in blocks.iter().zip(&root.children) {
        assert_eq!(block["props"], json!(was.props), "{}", was.kind);
    }
    let file = file_of(&files, &picture);
    let page = text(&files, "pages/docs/all.md");
    let part = text(&files, "shared/all-blocks-p2.md");
    for (text, up) in [(page, "../../"), (part, "../")] {
        let (front, body) = front_of(text);
        assert_eq!(front["title"], "All: blocks");
        assert_eq!(front["draft"], true);
        for (kind, value) in &wanted {
            let want = value.replace(src, &format!("{up}{file}"));
            assert!(body.contains(&want), "{kind}: {want:?} is not in {body}");
        }
        assert!(!body.contains("/media/") || !body.contains(src), "{body}");
        assert!(!body.contains("{{"), "{body}");
    }
}

#[tokio::test]
async fn it_is_for_whoever_runs_the_site_and_holds_no_secret() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let editor = app.person("emil", "editor").await;
    let form = json!({ "title": "Contact", "fields": [{ "label": "Mail", "kind": "email", "required": true }] });
    let form = owner.post("/sites/s/forms", form).await;
    let form = id(&form.expect(201).json());
    sqlx::query("UPDATE forms SET settings = json_set(settings, '$.smtp_password', 'hush-hush')")
        .execute(&app.pool)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO form_submissions (form_id, answers, created_at)
         VALUES (?, '[\"me@visitor.test\"]', 1)",
    )
    .bind(&form)
    .execute(&app.pool)
    .await
    .unwrap();

    editor.get("/content.zip").await.expect(403);
    let runs = app
        .with_role("rita", json!(["edit", "manageSettings"]), None)
        .await;
    let reply = runs.get("/content.zip").await.expect(200);
    assert_eq!(reply.headers["content-type"], "application/zip");
    assert_eq!(
        reply.headers["content-disposition"],
        "attachment; filename=\"studio-content.zip\""
    );
    assert_eq!(reply.headers["cache-control"], "no-store");
    assert_eq!(app.events("content.export").await.len(), 1);

    let (files, _) = taken(&app).await;
    assert_eq!(read(&files, "site.json")["forms"][0]["title"], "Contact");
    for (name, bytes) in &files {
        let text = String::from_utf8_lossy(bytes);
        for secret in ["hush-hush", "me@visitor.test", "olga", "smtp"] {
            assert!(!text.contains(secret), "{secret} in {name}");
        }
    }
}

/// The whole answer, as a browser gets it, more items than are read at once,
/// and what is in the trash or gone from the disk.
#[tokio::test]
async fn many_items_come_in_pieces_and_nothing_is_passed_over() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let picture = upload(&owner, "Gone.png", 3).await;
    let posts = collection(&owner, "Posts", vec![]).await;
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 501)
         INSERT INTO items (id, collection_id, slug, data_json, created_at, updated_at, deleted_at)
         SELECT printf('i%04d', i), ?, 'post-' || i, json_object('title', 'Post ' || i), 1, 1,
                iif(i = 7, 5, NULL) FROM n",
    )
    .bind(&posts)
    .execute(&app.pool)
    .await
    .unwrap();
    let media = app.state.config.media_dir();
    let hash = picture["id"].as_str().unwrap();
    fs::remove_file(crate::media::original_of(&media, hash, "png").unwrap()).unwrap();

    let (files, counts) = taken(&app).await;
    assert_eq!((counts.items, counts.files, counts.missing), (500, 0, 1));
    assert_eq!(read(&files, "media.json")[0]["missing"], true);
    let all = read(&files, "content/posts.json");
    let ids = all.as_array().unwrap().iter().map(id);
    let wanted = (1..=501).filter(|i| *i != 7).map(|i| format!("i{i:04}"));
    assert!(ids.eq(wanted), "each once, in the order of their ids");
    let notes = files
        .keys()
        .filter(|name| name.starts_with("content/posts/"));
    assert_eq!(notes.count(), 500);
    assert!(!files.contains_key("content/posts/post-7.md"));

    let sent = owner.bytes("/content.zip").await;
    // The import knows its own files, and says what is better.
    let options = crate::import::migrate::ParseOptions::default();
    let zip = std::io::Cursor::new(sent.clone());
    let bundle = crate::import::migrate::parse("content.zip", zip, &options).unwrap();
    assert!(bundle.notes[0].detail.contains("restore a backup"));
    let sent = unpacked(sent);
    assert_eq!(
        sent.keys().collect::<Vec<_>>(),
        files.keys().collect::<Vec<_>>()
    );
}
