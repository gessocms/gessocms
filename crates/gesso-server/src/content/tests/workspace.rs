use super::*;

/// Characters that mean something in a query.
fn enc(text: &str) -> String {
    text.bytes().map(|b| format!("%{b:02X}")).collect()
}

#[tokio::test]
async fn every_kit_makes_a_collection_that_works() {
    let desk = Desk::new().await;
    let kits = desk.owner.get("/kits").await.expect(200).json();
    let ids: Vec<&str> = kits["kits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|kit| kit["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        ["posts", "authors", "tags", "projects", "products", "events", "team", "faq"]
    );
    for kit in kits["kits"].as_array().unwrap() {
        if ["authors", "tags"].contains(&kit["id"].as_str().unwrap()) {
            continue;
        }
        let body = json!({
            "kit": kit["id"], "name": kit["name"], "related": true,
        });
        let made = desk.owner.post("/sites/s/collections", body).await;
        let made = made.expect(201).json();
        assert_eq!(made["singular_name"], kit["singular_name"]);
        assert_eq!(made["route"], kit["route"]);
        let count = |list: &Value| list.as_array().unwrap().len();
        assert_eq!(count(&made["fields"]), count(&kit["fields"]), "{kit}");
        let title = made["title_field"].as_str().unwrap();
        let item = desk.draft(&id(&made), json!({ title: "First" })).await;
        assert_eq!(
            (&item["title"], &item["slug"]),
            (&json!("First"), &json!("first"))
        );
    }
    // Posts brought the collections it points into, once.
    let listed = desk.owner.get("/sites/s/collections").await.json();
    let slugs: Vec<&str> = listed["collections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["slug"].as_str().unwrap())
        .collect();
    assert_eq!(slugs.iter().filter(|slug| **slug == "authors").count(), 1);
    assert_eq!(slugs.len(), 8);
    assert_eq!(desk.app.events("collection.create").await.len(), 8);
}

/// Whoever chose Spanish for the editor gets Spanish names, in the types that a
/// kit brings along too. Keys and addresses are the same in every language.
#[tokio::test]
async fn a_kit_speaks_the_language_of_the_editor() {
    let desk = Desk::new().await;
    let kits = desk.owner.get("/kits?language=es").await.expect(200).json();
    let posts = &kits["kits"][0];
    assert_eq!(
        (&posts["name"], &posts["fields"][0]["name"]),
        (&json!("Entradas"), &json!("Título"))
    );
    let body = json!({ "kit": "posts", "name": "Entradas", "slug": "posts", "related": true,
        "pages": true, "language": "es" });
    let made = desk.owner.post("/sites/s/collections", body).await;
    let made = made.expect(201).json();
    let of = |made: &Value, what: &str| -> Vec<String> {
        let all = made["fields"].as_array().unwrap().iter();
        all.map(|field| field[what].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(made["singular_name"], "Entrada");
    assert_eq!(
        of(&made, "name"),
        [
            "Título",
            "Imagen",
            "Resumen",
            "Texto",
            "Autor",
            "Etiquetas",
            "Destacado"
        ]
    );
    assert_eq!(of(&made, "key")[..3], ["title", "cover", "excerpt"]);
    let listed = desk.owner.get("/sites/s/collections").await.json();
    let mut names: Vec<_> = (listed["collections"].as_array().unwrap().iter())
        .map(|one| (one["slug"].as_str().unwrap(), one["name"].as_str().unwrap()))
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            ("authors", "Autores"),
            ("posts", "Entradas"),
            ("tags", "Etiquetas")
        ]
    );
    let layouts = format!("/collections/{}/templates", id(&made));
    let layouts = desk.owner.get(&layouts).await.expect(200).json();
    assert_eq!(layouts["templates"][0]["title"], "Página de Entrada");
    // One that nobody has translated to is English, as without any.
    let kits = desk.owner.get("/kits?language=xx").await.expect(200).json();
    assert_eq!(kits["kits"][0]["name"], "Posts");
}

/// Every text of a kit, in every language of the editor.
#[test]
fn the_words_of_the_kits_are_complete() {
    fn take<'a>(of: &'a Value, out: &mut Vec<&'a str>) {
        for (key, value) in of.as_object().unwrap() {
            match (key.as_str(), value) {
                ("name" | "singular_name" | "description" | "help" | "placeholder", _) => {
                    out.push(value.as_str().unwrap());
                }
                ("options", Value::Array(all)) => {
                    out.extend(all.iter().map(|one| one["label"].as_str().unwrap()));
                }
                ("options", inside) => take(inside, out),
                ("fields", Value::Array(all)) => all.iter().for_each(|one| take(one, out)),
                _ => {}
            }
        }
    }
    let kits: Vec<Value> = serde_json::from_str(include_str!("../kits.json")).unwrap();
    let words: Value = serde_json::from_str(include_str!("../kits-words.json")).unwrap();
    let mut texts = vec!["{name} page"];
    kits.iter().for_each(|kit| take(kit, &mut texts));
    let languages = concat!(env!("CARGO_MANIFEST_DIR"), "/../../editor/src/words");
    let mut seen = 0;
    for folder in std::fs::read_dir(languages).unwrap() {
        let folder = folder.unwrap();
        let tag = folder.file_name().into_string().unwrap();
        if tag == "en" || !folder.path().is_dir() {
            continue;
        }
        seen += 1;
        let words = words[&tag].as_object().expect("a language of the editor");
        for text in &texts {
            assert!(words.contains_key(*text), "{tag} lacks {text:?}");
        }
        for text in words.keys() {
            assert!(
                texts.contains(&text.as_str()),
                "{tag}: nothing says {text:?}"
            );
        }
    }
    assert_eq!(seen, words.as_object().unwrap().len());
}

#[tokio::test]
async fn a_kit_leaves_out_what_the_site_does_not_have() {
    let desk = Desk::new().await;
    let body = json!({ "kit": "posts", "name": "News" });
    let made = desk.owner.post("/sites/s/collections", body).await;
    let made = made.expect(201).json();
    let keys: Vec<&Value> = made["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| &field["key"])
        .collect();
    assert_eq!(keys, ["title", "cover", "excerpt", "body", "featured"]);
    assert_eq!(made["route"], "blog");
    // The address of the kit is taken now. One that somebody asks for is not given up silently.
    let mut second = json!({ "kit": "posts", "name": "Notes" });
    let made = desk
        .owner
        .post("/sites/s/collections", second.clone())
        .await;
    assert_eq!(made.expect(201).json()["route"], Value::Null);
    second["name"] = json!("Diary");
    second["route"] = json!("blog");
    let refused = desk
        .owner
        .post("/sites/s/collections", second.clone())
        .await;
    assert_eq!(refused.expect(409).json()["field"], "route");
    second["route"] = json!("diary");
    let made = desk.owner.post("/sites/s/collections", second).await;
    assert_eq!(made.expect(201).json()["route"], "diary");
    let none = json!({ "kit": "events", "name": "Events", "route": null });
    let made = desk.owner.post("/sites/s/collections", none).await;
    assert_eq!(made.expect(201).json()["route"], Value::Null);
}

#[tokio::test]
async fn an_item_that_is_sent_twice_is_made_once() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", json!([])).await;
    let chosen = gesso_core::content::new_id();
    let path = format!("/collections/{posts}/items");
    let body = json!({ "id": chosen, "data": { "title": "One" } });
    let made = desk.owner.post(&path, body.clone()).await.expect(201);
    assert_eq!(made.json()["id"], json!(chosen));
    // The first answer got lost, so the editor sends it again.
    let again = desk
        .owner
        .post(&path, body.clone())
        .await
        .expect(200)
        .json();
    assert_eq!(
        (&again["id"], &again["repeated"]),
        (&json!(chosen), &json!(true))
    );
    let rows = desk.owner.get(&format!("/collections/{posts}/rows")).await;
    assert_eq!(rows.expect(200).json()["total"], 1);
    // Nobody else gets hold of it that way.
    let ed = desk.app.person("ed", "editor").await;
    let taken = ed.post(&path, body).await.expect(409).json();
    assert_eq!(taken["error"], "exists");
    // Nor can an item take the id of a page, whose comments and reviews go by it.
    let page = desk.app.page("about").await;
    let body = json!({ "id": page, "data": { "title": "Two" } });
    desk.owner.post(&path, body).await.expect(409);
    let other = json!({ "user": "somebody", "data": { "title": "Three" } });
    let refused = desk.owner.post(&path, other).await.expect(409).json();
    assert_eq!(refused["error"], "other_account");
    let bad = json!({ "id": "../x", "data": {} });
    let refused = desk.owner.post(&path, bad).await.expect(422).json();
    assert_eq!(refused["field"], "id");
}

#[tokio::test]
async fn a_title_becomes_an_address_that_is_free() {
    let desk = Desk::new().await;
    let made = json!({ "name": "Posts", "singular_name": "Post", "route": "blog" });
    let made = desk.owner.post("/sites/s/collections", made).await;
    let posts = id(&made.expect(201).json());
    let first = desk.draft(&posts, json!({ "title": "Über uns" })).await;
    let ask = |text: &str, item: &str| {
        let path = format!(
            "/collections/{posts}/address?text={}&item={item}",
            enc(text)
        );
        async { desk.owner.get(&{ path }).await.expect(200).json() }
    };
    let taken = ask("Über uns", "").await;
    assert_eq!(taken["wanted"], "uber-uns");
    assert_eq!(taken["slug"], "uber-uns-2");
    assert_eq!(taken["path"], "/blog/uber-uns-2/");
    assert_eq!(
        taken["problem"],
        "/blog/uber-uns/ is already the address of the item \"Über uns\"."
    );
    let own = ask("Über uns", &id(&first)).await;
    assert_eq!(
        (&own["slug"], &own["problem"]),
        (&json!("uber-uns"), &Value::Null)
    );
    assert_eq!(ask("Привет, мир", "").await["slug"], "privet-mir");
    assert_eq!(ask("!!!", "").await["slug"], "post");
}

/// The address of a translation stays in the folder of its language, whether
/// somebody types that or not.
#[tokio::test]
async fn a_title_becomes_an_address_in_its_own_language() {
    let desk = Desk::new().await;
    let more = json!({ "languages": ["pt-BR"] });
    desk.owner.patch("/sites/s", more).await.expect(200);
    let made = json!({ "name": "Posts", "singular_name": "Post", "route": "blog" });
    let made = desk.owner.post("/sites/s/collections", made).await;
    let posts = id(&made.expect(201).json());
    let first = id(&desk.draft(&posts, json!({ "title": "Hello" })).await);
    let texts = json!({ "texts": { "title": { "text": "Olá" } } });
    let words = format!("/items/{first}/languages/pt-BR");
    let own = desk.owner.post(&words, texts).await.expect(201);
    let own = own.json()["own"]["id"].as_str().unwrap().to_owned();
    for text in ["Boa tarde", "boa-tarde", "pt-br/boa-tarde"] {
        let path = format!("/collections/{posts}/address?text={}&item={own}", enc(text));
        let found = desk.owner.get(&path).await.expect(200).json();
        assert_eq!(found["slug"], "pt-br/boa-tarde", "{found}");
        assert_eq!(found["path"], "/pt-br/blog/boa-tarde/", "{found}");
        assert_eq!(found["problem"], Value::Null, "{found}");
    }
    let set = json!({ "slug": "pt-br/boa-tarde" });
    let saved = desk.owner.patch(&format!("/items/{own}"), set).await;
    assert_eq!(saved.expect(200).json()["slug"], "pt-br/boa-tarde");
    // The list of all of them says which is in which.
    let rows = desk.owner.get(&format!("/collections/{posts}/rows")).await;
    let rows = rows.expect(200).json();
    let of = |wanted: &str| {
        let mut rows = rows["rows"].as_array().unwrap().iter();
        rows.find(|row| row["id"] == wanted).unwrap()["language"].clone()
    };
    assert_eq!(
        (of(&first), of(&own)),
        (json!("English"), json!("Português"))
    );
}

#[tokio::test]
async fn an_open_item_has_the_neighbours_of_the_list_it_came_from() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", json!([])).await;
    let mut ids = Vec::new();
    for title in ["Ant", "Bee", "Cat"] {
        ids.push(id(&desk.draft(&posts, json!({ "title": title })).await));
    }
    let ask = |query: String| {
        let path = format!("/collections/{posts}/place?{query}");
        async { desk.owner.get(&{ path }).await.expect(200).json() }
    };
    let place = ask(format!("item={}&sort=-$title", ids[1])).await;
    assert_eq!((&place["number"], &place["total"]), (&json!(2), &json!(3)));
    assert_eq!(place["previous"]["title"], "Cat");
    assert_eq!(place["next"]["title"], "Ant");
    let gone = ask(format!("item={}&q=ant", ids[1])).await;
    assert_eq!((&gone["number"], &gone["next"]), (&json!(0), &Value::Null));
}

#[tokio::test]
async fn a_list_comes_out_as_csv_with_names_for_what_it_points_at() {
    let desk = Desk::new().await;
    let tags = desk.collection("Tags", json!([])).await;
    let red = id(&desk.draft(&tags, json!({ "title": "Red" })).await);
    let posts = desk
        .collection(
            "Posts",
            json!([
                { "name": "Tags", "key": "tags", "type": "multiref", "options": { "collection": "tags" } },
                { "name": "Rank", "key": "rank", "type": "number" },
            ]),
        )
        .await;
    for n in 0..203 {
        let data = json!({ "title": format!("Post {n:03}"), "rank": n, "tags": [red] });
        let item = gesso_core::content::Item {
            id: gesso_core::content::new_id(),
            collection_id: posts.clone(),
            slug: format!("post-{n:03}"),
            data: data.as_object().unwrap().clone(),
            ..Default::default()
        };
        gesso_db::items::create(&desk.app.pool, item).await.unwrap();
    }
    desk.draft(&posts, json!({ "title": "=1+1, \"x\"" })).await;
    let viewer = desk.app.person("vera", "viewer").await;
    let path = format!("/collections/{posts}/items.csv?sort=$title");
    let csv = viewer.get(&path).await.expect(200);
    assert_eq!(csv.headers["content-type"], "text/csv; charset=utf-8");
    let lines: Vec<&str> = csv.text.trim_end().split("\r\n").collect();
    assert_eq!(lines.len(), 205);
    assert_eq!(
        lines[0],
        "\u{feff}Title,Tags,Rank,Address,Status,Publication date,Last edited,Created by"
    );
    assert!(
        lines[1].starts_with("\"'=1+1, \"\"x\"\"\",,,"),
        "{}",
        lines[1]
    );
    assert!(
        lines[2].starts_with("Post 000,Red,0,post-000,draft,,2"),
        "{}",
        lines[2]
    );
    assert!(lines[204].starts_with("Post 202,"), "{}", lines[204]);
    assert_eq!(desk.app.events("item.export").await.len(), 1);

    let few = desk.owner.get(&format!("{path}&q=post%20201")).await;
    assert_eq!(few.expect(200).text.trim_end().split("\r\n").count(), 2);
    let bad = desk
        .owner
        .get(&format!("/collections/{posts}/items.csv?sort=nope"))
        .await;
    assert_eq!(bad.expect(422).json()["field"], "sort");
}

/// Every way to ask for a list gives the file the rows that the table shows, in
/// their order, over more than one page of 200.
#[tokio::test]
async fn the_csv_of_a_list_has_the_rows_of_the_table() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", json!([])).await;
    let ask = |query: String| {
        let path = format!("/collections/{posts}/items.csv?{query}");
        async { desk.owner.get(&{ path }).await.expect(200).text }
    };
    let head = "\u{feff}Title,Address,Status,Publication date,Last edited,Created by\r\n";
    assert_eq!(ask("sort=$title".into()).await, head, "nothing in it yet");
    for n in 0..410 {
        // Many share a title, a moment and a place.
        let data = json!({ "title": format!("Post {}", n % 7) });
        let item = gesso_core::content::Item {
            id: gesso_core::content::new_id(),
            collection_id: posts.clone(),
            slug: format!("post-{n:03}"),
            data: data.as_object().unwrap().clone(),
            ..Default::default()
        };
        gesso_db::items::create(&desk.app.pool, item).await.unwrap();
    }
    for sql in [
        "UPDATE items SET updated_at = 1000 + rowid % 3, created_at = 5, position = rowid % 4",
        "UPDATE items SET deleted_at = 9 WHERE slug LIKE '%9'",
    ] {
        sqlx::query(sql).execute(&desk.app.pool).await.unwrap();
    }
    for (query, count) in [
        ("", 369),
        ("sort=$title", 369),
        ("sort=-$title", 369),
        ("sort=-title", 369),
        ("sort=$position", 369),
        ("sort=-$created_at", 369),
        ("state=draft", 369),
        ("state=trashed&sort=$title", 41),
        ("state=live", 0),
        ("q=post%201&sort=$slug", 177),
    ] {
        let file = ask(query.into()).await;
        let cells = file.trim_end().split("\r\n").skip(1);
        let seen: Vec<&str> = cells.map(|line| line.split(',').nth(1).unwrap()).collect();
        let mut wanted = Vec::new();
        for offset in [0, 200, 400] {
            let path = format!("/collections/{posts}/rows?limit=200&offset={offset}&{query}");
            let page = desk.owner.get(&path).await.expect(200).json();
            let rows = page["rows"].as_array().unwrap().iter();
            wanted.extend(rows.map(|row| row["slug"].as_str().unwrap().to_owned()));
        }
        assert_eq!(seen, wanted, "{query}");
        assert_eq!(seen.len(), count, "{query}");
    }
}

#[tokio::test]
async fn rows_from_the_middle_name_their_files() {
    let desk = Desk::new().await;
    let field = json!([{ "name": "Cover", "key": "cover", "type": "image" }]);
    let posts = desk.collection("Posts", field).await;
    let file = "a".repeat(64);
    sqlx::query(
        "INSERT INTO media (id, kind, mime, ext, bytes, width, height, original_name, created_at)
         VALUES (?, 'image', 'image/png', 'png', 1, 2, 3, 'dot.png', 0)",
    )
    .bind(&file)
    .execute(&desk.app.pool)
    .await
    .unwrap();
    for title in ["Ant", "Bee", "Cat"] {
        desk.draft(&posts, json!({ "title": title, "cover": file }))
            .await;
    }
    let path = format!("/collections/{posts}/rows?sort=$title&offset=1&limit=1");
    let page = desk.owner.get(&path).await.expect(200).json();
    assert_eq!(page["rows"][0]["title"], "Bee");
    assert_eq!(page["total"], 3);
    assert_eq!(page["media"][0]["name"], "dot.png");
    let item = page["rows"][0]["id"].as_str().unwrap();
    let item = desk.owner.get(&format!("/items/{item}")).await.json();
    assert_eq!(item["media"][0]["src"], format!("/media/{file}.png"));
}

#[tokio::test]
async fn a_search_of_the_site_finds_items_of_every_collection() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", json!([])).await;
    let tags = desk.collection("Tags", json!([])).await;
    desk.draft(&posts, json!({ "title": "About harbors" }))
        .await;
    desk.draft(&tags, json!({ "title": "Harbor" })).await;
    desk.owner
        .patch(&format!("/collections/{posts}"), json!({ "route": "blog" }))
        .await
        .expect(200);
    let found = desk
        .owner
        .get("/sites/s/find?q=harbor")
        .await
        .expect(200)
        .json();
    let titles: Vec<&Value> = found["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| &item["title"])
        .collect();
    assert_eq!(titles, ["Harbor", "About harbors"]);
    assert_eq!(found["items"][0]["collectionId"], json!(tags));
    assert_eq!(found["items"][0]["path"], Value::Null);
    assert_eq!(found["items"][1]["path"], "/blog/about-harbors/");
}

#[tokio::test]
async fn views_are_private_until_somebody_who_may_shares_them() {
    let desk = Desk::new().await;
    let posts = desk.collection("Posts", json!([])).await;
    let vera = desk.app.person("vera", "viewer").await;
    let eddie = desk.app.person("eddie", "editor").await;
    let path = format!("/collections/{posts}/views");
    let query = json!({ "state": "draft", "filter": [{ "field": "title", "op": "empty" }], "columns": ["title"] });

    let mine = json!({ "name": " Mine ", "query": query });
    let mine = vera.post(&path, mine).await.expect(201).json();
    assert_eq!(
        (&mine["name"], &mine["mine"]),
        (&json!("Mine"), &json!(true))
    );
    assert_eq!(mine["query"], query);
    let shared = json!({ "name": "Ours", "shared": true, "query": {} });
    vera.post(&path, shared.clone()).await.expect(403);
    let ours = eddie.post(&path, shared).await.expect(201).json();
    let ours = format!("/views/{}", id(&ours));
    let mine = format!("/views/{}", id(&mine));

    let seen = desk.owner.get(&path).await.json();
    assert_eq!(seen["views"].as_array().unwrap().len(), 1);
    assert_eq!(seen["views"][0]["mine"], false);
    // A view of somebody else is not there, and a shared one is not hers to change.
    eddie.patch(&mine, json!({ "name": "x" })).await.expect(404);
    vera.patch(&ours, json!({ "name": "x" })).await.expect(403);
    vera.delete(&ours).await.expect(403);
    vera.patch(&mine, json!({ "shared": true }))
        .await
        .expect(403);
    desk.owner
        .patch(&ours, json!({ "name": "All" }))
        .await
        .expect(200);
    desk.owner.delete(&ours).await.expect(204);
    vera.delete(&mine).await.expect(204);
    assert_eq!(
        desk.app.events("view.%").await,
        ["view.create", "view.update", "view.delete"]
    );

    for (bad, field) in [
        (json!({ "name": " ", "query": {} }), "name"),
        (json!({ "name": "x", "query": { "nope": 1 } }), "query.nope"),
        (
            json!({ "name": "x", "query": { "filter": [{ "op": "eq" }] } }),
            "query",
        ),
        (json!({ "name": "x", "query": { "q": 3 } }), "query"),
        (
            json!({ "name": "x", "query": { "q": "x".repeat(9000) } }),
            "query",
        ),
    ] {
        let refused = vera.post(&path, bad).await.expect(422).json();
        assert_eq!(refused["field"], field);
    }
}

#[tokio::test]
async fn what_was_published_can_be_brought_back() {
    // More requests than one person makes in a moment.
    let app = App::with(|config| config.rate_limit_burst = 1000).await;
    let owner = app.person("olga", "owner").await;
    let desk = Desk { app, owner };
    let posts = desk.collection("Posts", json!([])).await;
    let item = id(&desk.draft(&posts, json!({ "title": "First" })).await);
    let publish = async || {
        let now = desk.owner.get(&format!("/items/{item}")).await.json();
        let body = json!({ "revision": now["revision"] });
        let path = format!("/items/{item}/publish");
        desk.owner.post(&path, body).await.expect(200);
    };
    let write = async |title: &str| {
        let body = json!({ "client": "tab", "set": { "title": title } });
        desk.owner
            .patch(&format!("/items/{item}"), body)
            .await
            .expect(200);
    };
    let versions = format!("/sites/s/items/{item}/versions");
    let kept = async || {
        let list = desk.owner.get(&versions).await.expect(200).json();
        list["versions"].as_array().unwrap().clone()
    };
    publish().await;
    publish().await;
    assert_eq!(kept().await.len(), 1, "the same state twice");
    write("Second").await;
    publish().await;
    write("Third").await;
    let list = kept().await;
    assert_eq!(list.len(), 2);
    assert_eq!(list[1]["name"], "");
    assert_eq!(list[1]["author"], "olga");
    let restore = format!("{versions}/{}/restore", id(&list[1]));
    let back = desk
        .owner
        .post(&restore, json!({}))
        .await
        .expect(200)
        .json();
    assert_eq!(back["data"]["title"], "First");
    // The draft was never published, and is not lost either.
    let list = kept().await;
    assert_eq!(list[0]["name"], "Before a restore");
    let undo = format!("{versions}/{}/restore", id(&list[0]));
    let back = desk.owner.post(&undo, json!({})).await.expect(200).json();
    assert_eq!(back["data"]["title"], "Third");

    // Only the latest stay, and none of them uses up what people may keep.
    for n in 0..25 {
        write(&format!("Title {n}")).await;
        publish().await;
    }
    let online = kept().await;
    let online = online.iter().filter(|v| v["kind"] == "published");
    assert_eq!(online.count(), 20);
    for n in 0..50 {
        let body = json!({ "name": format!("Named {n}") });
        desk.owner.post(&versions, body).await.expect(201);
    }
    let body = json!({ "name": "One too many" });
    desk.owner.post(&versions, body).await.expect(422);
    let list = desk
        .owner
        .get(&format!("{versions}?limit=100"))
        .await
        .json();
    let names = list["versions"].as_array().unwrap();
    let named = names.iter().filter(|v| v["kind"] == "named");
    assert_eq!(named.count(), 50);
    write("After all that").await;
    publish().await;
}

/// Where `?edit` behind an address of the site ends.
#[tokio::test]
async fn an_address_of_the_site_opens_what_stands_there() {
    let desk = Desk::new().await;
    let posts = desk.collection("Notes", json!([])).await;
    let route = json!({ "route": "blog" });
    let path = format!("/collections/{posts}");
    desk.owner.patch(&path, route).await.expect(200);
    let post = id(&desk.draft(&posts, json!({ "title": "Bread" })).await);
    let page = async |slug: &str| {
        let new =
            json!({ "title": format!("At {slug}"), "slug": slug, "site_id": crate::testkit::SITE });
        id(&desk.owner.post("/pages", new).await.expect(201).json())
    };
    let (home, about) = (page("").await, page("about").await);
    let list = page("blog").await;
    let to = async |path: &str| {
        let reply = desk.owner.get(&format!("/open?path={path}")).await;
        let reply = reply.expect(303);
        reply.headers[axum::http::header::LOCATION]
            .to_str()
            .unwrap()
            .to_owned()
    };
    let open = |kind: &str, id: &str| format!("/editor/?{kind}={id}");
    assert_eq!(to("/").await, open("page", &home));
    for path in ["/about", "/about/", "/about/index.html"] {
        assert_eq!(to(path).await, open("page", &about), "{path}");
    }
    assert_eq!(to("/blog/bread/").await, open("item", &post));
    assert_eq!(to("/blog/page/2/").await, open("page", &list));
    // Nothing there, and nothing that leads out of the editor.
    for path in ["/nothing/", "//example.com/", "/blog/page/x/", "%0d%0aa"] {
        assert_eq!(to(path).await, "/editor/?tab=Pages", "{path}");
    }
}

/// Whoever writes finds their own author in a new post, once there is one with
/// their name or they chose it.
#[tokio::test]
async fn an_account_has_an_entry_of_its_own() {
    let desk = Desk::new().await;
    let owner = &desk.owner;
    let kit = json!({ "kit": "posts", "name": "Posts", "related": true });
    let posts = owner
        .post("/sites/s/collections", kit)
        .await
        .expect(201)
        .json();
    let of = format!("/collections/{}/own", posts["id"].as_str().unwrap());
    let own = async || owner.get(&of).await.expect(200).json()["fields"]["author"].clone();
    let people = own().await["collection"].as_str().unwrap().to_owned();
    assert_eq!(own().await["item"], Value::Null);

    let name = owner.get(&of).await.json()["name"]
        .as_str()
        .unwrap()
        .to_owned();
    let add = async |name: &str| {
        let made = json!({ "data": { "name": name } });
        let made = owner
            .post(&format!("/collections/{people}/items"), made)
            .await;
        made.expect(201).json()["id"].as_str().unwrap().to_owned()
    };
    add(&format!("{name} Longer")).await;
    let same = add(&name.to_uppercase()).await;
    assert_eq!(own().await["item"]["id"], same);
    // Two with one name: nobody can tell which one it is.
    add(&name).await;
    assert_eq!(own().await["item"], Value::Null);

    let other = add("A pen name").await;
    let mine = format!("/collections/{people}/own");
    owner.put(&mine, json!({ "item": other })).await.expect(200);
    assert_eq!(own().await["item"]["title"], "A pen name");
    owner.delete(&format!("/items/{other}")).await;
    assert_eq!(own().await["item"], Value::Null, "it is in the trash");
    let gone = owner.put(&mine, json!({ "item": other })).await;
    gone.expect(422);
    owner.put(&mine, json!({ "item": null })).await.expect(200);
}
