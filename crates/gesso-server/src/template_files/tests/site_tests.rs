//! From one site to another, over the addresses that the editor uses.

use super::*;
use crate::testkit::SITE;
use axum::http::Method;

/// A server whose site was made from a starter.
pub(super) async fn started(starter: &str) -> (App, Person, String) {
    let app = App::with(|config| config.rate_limit_burst = 100_000).await;
    let empty = "DELETE FROM sites";
    sqlx::query(empty).execute(&app.pool).await.unwrap();
    let owner = app.person("Olga", "owner").await;
    let body = json!({ "title": "Rosa Flowers", "starter": starter });
    owner.post("/pages", body).await.expect(201);
    let mut conn = app.pool.acquire().await.unwrap();
    let site = gesso_db::sites::first_id_in(&mut conn).await.unwrap();
    (app, owner, site.unwrap())
}

/// The file as the browser would save it.
async fn saved(app: &App, site: &str, ask: &str) -> Vec<u8> {
    let whole = super::super::export::Wanted {
        label: super::super::Label {
            name: "Rosa".into(),
            ..Default::default()
        },
        pages: Vec::new(),
        look: true,
        entries: ask.contains("entries"),
    };
    let Ok(made) = super::super::export::export(&app.state, site, whole).await else {
        panic!("the site could not be exported");
    };
    made.zip
}

fn document(file: &[u8]) -> TemplateFile {
    open(file, &limits(), &mut Notes::default()).unwrap().file
}

pub(super) async fn chosen(who: &Person, site: &str, file: &[u8]) -> Value {
    let to = format!("/sites/{site}/template-file");
    let sent = who.send_file(&to, "x.gesso.zip", file, &[]).await;
    sent.expect(200).json()
}

/// Every starter goes to another site and comes back the same.
#[tokio::test]
async fn a_site_becomes_a_file_and_a_site_again() {
    for starter in ["local-business", "journal", "portfolio", "north-studio"] {
        let (app, _, site) = started(starter).await;
        let file = saved(&app, &site, "").await;
        let first = document(&file);

        let there = App::new().await;
        let owner = there.person("Otto", "owner").await;
        let looked = chosen(&owner, SITE, &file).await;
        assert_eq!(looked["pages"].as_array().unwrap().len(), first.pages.len());
        assert_eq!(looked["notes"], json!([]), "{starter}");
        let used = format!(
            "/sites/s/template-file/{}",
            looked["file"].as_str().unwrap()
        );
        let html = owner
            .get(&format!("{used}/pages/0?look=true"))
            .await
            .expect(200);
        assert!(!html.text.contains("<script") && !html.text.contains("picture:"));
        let made = owner
            .post(&used, json!({ "look": true }))
            .await
            .expect(201)
            .json();
        assert_eq!(made["pages"].as_array().unwrap().len(), first.pages.len());

        // The home page of a template is a page beside the one that is there.
        let home = "rosa-flowers";
        let second = document(&saved(&there, SITE, "").await);
        let pages = |file: &TemplateFile| {
            let pages = file.pages.iter();
            let mut pages: Vec<String> = pages
                .map(|page| {
                    let text = json!(page).to_string();
                    text.replace(&format!("\"slug\":\"{home}\""), "\"slug\":\"\"")
                        .replace(&format!("\"/{home}"), "\"/")
                })
                .collect();
            pages.sort();
            pages
        };
        assert_eq!(pages(&first), pages(&second), "{starter}");
        assert_eq!(first.forms, second.forms);
        assert_eq!(first.design, second.design);
        assert_eq!(first.collections.len(), second.collections.len());
    }
}

/// Nothing of a template is online, and no page of the site is touched.
#[tokio::test]
async fn a_template_comes_as_drafts_beside_what_is_there() {
    let (app, owner, site) = started("journal").await;
    let before = gesso_db::pages::list(&app.pool, &site).await.unwrap();
    let file = saved(&app, &site, "").await;
    let looked = chosen(&owner, &site, &file).await;
    let to = format!(
        "/sites/{site}/template-file/{}",
        looked["file"].as_str().unwrap()
    );
    let made = owner.post(&to, json!({})).await.expect(201).json();
    let after = gesso_db::pages::list(&app.pool, &site).await.unwrap();
    assert_eq!(after.len(), before.len() * 2);
    for page in &before {
        assert!(after.contains(page), "{}", page.title);
    }
    // The kinds of posts are there already and fit, so there is still one.
    assert_eq!(made["collections"], json!([]));
    let live: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pages WHERE published_at IS NOT NULL AND page_kind = 'page'",
    )
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert_eq!(live, 0);
    // The file is used up.
    owner.post(&to, json!({})).await.expect(409);
    let events = app.events("template.%").await;
    assert_eq!(events, ["template.import"]);
}

/// What has the name of something else gets its own, and everything follows.
#[tokio::test]
async fn names_that_are_taken_do_not_change_the_site() {
    let app = App::new().await;
    let owner = app.person("Olga", "owner").await;
    app.page("offer").await;
    let posts = json!({ "name": "Posts", "slug": "posts", "route": "posts" });
    owner.post("/sites/s/collections", posts).await.expect(201);
    let own = json!({ "colors": [{ "id": "sand", "name": "Sand", "value": "#eeddcc" }],
                      "buttons": [{ "id": "soft", "name": "Soft", "style": { "color": "#111111" } }] });
    let design = owner.get("/sites/s/design").await.expect(200).json();
    let own = json!({ "revision": design["revision"], "own": own });
    owner.put("/sites/s/design", own).await.expect(200);

    let mut document = with_blocks(json!([
        { "id": "a", "kind": "button", "props": { "label": "Go", "href": "/offer#top", "look": "soft" },
          "style": { "border-color": "var(--site-c-sand)", "background-color": "var(--site-c-sky)" } },
        { "id": "b", "kind": "text", "props": { "rich": true, "text": "<p><a href=\"/posts/one\">One</a></p>" } },
        { "id": "c", "kind": "collection-list", "binding": { "collection": "posts" }, "children": [
            { "id": "d", "kind": "text", "text": "", "binding": { "collection": "posts", "field": "headline" } } ] },
    ]));
    document["design"] = json!({
        "colors": [{ "id": "sand", "name": "Sand", "value": "#aa8844" },
                   { "id": "sky", "name": "Sky", "value": "#88bbff" }],
        "buttons": [{ "id": "soft", "name": "Soft", "style": { "color": "var(--site-c-sand)" } }],
    });
    document["collections"] = json!([{
        "name": "Posts", "slug": "posts", "route": "posts",
        "fields": [{ "name": "Headline", "key": "headline", "type": "text", "required": true },
                   { "name": "Next", "key": "next", "type": "ref", "options": { "collection": "posts" } }],
        "items": [{ "slug": "one", "data": { "headline": "One", "next": "{item:posts/two}" } },
                  { "slug": "two", "data": { "headline": "Two", "next": "{item:posts/one}" } }],
    }]);
    let looked = chosen(&owner, SITE, &file_of(&document)).await;
    assert_eq!(looked["pages"][0]["slug"], "offer-2");
    let to = format!(
        "/sites/s/template-file/{}",
        looked["file"].as_str().unwrap()
    );
    let made = owner.post(&to, json!({})).await.expect(201).json();

    let design = owner.get("/sites/s/design").await.expect(200).json();
    let ids = |of: &str| -> Vec<String> {
        let all = design["own"][of].as_array().unwrap().iter();
        all.map(|n| format!("{} {}", n["id"], n["value"])).collect()
    };
    assert_eq!(
        ids("colors"),
        [
            "\"sand\" \"#eeddcc\"",
            "\"sand-2\" \"#aa8844\"",
            "\"sky\" \"#88bbff\""
        ]
    );
    assert_eq!(design["own"]["buttons"][0]["style"]["color"], "#111111");
    assert_eq!(
        design["own"]["buttons"][1]["style"]["color"],
        "var(--site-c-sand-2)"
    );

    let page = format!("/pages/{}", made["pages"][0]["id"].as_str().unwrap());
    let page = owner.get(&page).await.expect(200).json();
    let blocks = &page["root"]["children"];
    assert_eq!(blocks[0]["props"]["look"], "soft-2");
    assert_eq!(blocks[0]["props"]["href"], "/offer-2#top");
    assert_eq!(blocks[0]["style"]["border-color"], "var(--site-c-sand-2)");
    assert!(blocks[1]["props"]["text"]
        .as_str()
        .unwrap()
        .contains("/posts-2/one"));
    assert_eq!(blocks[2]["binding"]["collection"], "posts-2");
    let items: Vec<(String, String)> =
        sqlx::query_as("SELECT id, json_extract(data_json, '$.next') FROM items ORDER BY slug")
            .fetch_all(&app.pool)
            .await
            .unwrap();
    assert_eq!((&items[0].0, &items[1].0), (&items[1].1, &items[0].1));
}

/// A second person never gets at a file that somebody else is looking at.
#[tokio::test]
async fn only_designers_use_templates_and_each_their_own_file() {
    let app = App::new().await;
    let owner = app.person("Olga", "owner").await;
    let other = app.person("Otto", "owner").await;
    let editor = app.person("Edda", "editor").await;
    let words = "UPDATE users SET may_design = 0 WHERE name = 'Edda'";
    sqlx::query(words).execute(&app.pool).await.unwrap();
    let file = file_of(&with_blocks(json!([])));
    assert!(document(&file).pages.len() == 1);
    let looked = chosen(&owner, SITE, &file).await;
    let to = format!(
        "/sites/s/template-file/{}",
        looked["file"].as_str().unwrap()
    );
    other.post(&to, json!({})).await.expect(409);
    other.get(&format!("{to}/pages/0")).await.expect(409);
    for (method, path) in [
        (Method::GET, "/sites/s/template-file".to_owned()),
        (Method::GET, "/sites/s/template-file/contents".to_owned()),
        (Method::GET, format!("{to}/pages/0")),
        (Method::POST, to.clone()),
    ] {
        let body = if method == Method::POST {
            json!({})
        } else {
            Value::Null
        };
        editor.call(method, &path, body).await.expect(403);
    }
    let sent = editor
        .send_file("/sites/s/template-file", "x", &file, &[])
        .await;
    sent.expect(403);
    owner.get(&format!("{to}/pages/7")).await.expect(404);
    let html = owner.get(&format!("{to}/pages/0")).await.expect(200);
    let policy = html.headers["content-security-policy"].to_str().unwrap();
    assert!(
        policy.contains("default-src 'none'") && policy.ends_with("; sandbox allow-same-origin")
    );
    assert!(!policy.contains("script") && !policy.contains("img-src 'self'"));
}

/// A file that fails half way leaves no page, no form and no picture.
#[tokio::test]
async fn a_template_is_used_whole_or_not_at_all() {
    let app = App::new().await;
    let owner = app.person("Olga", "owner").await;
    let mut document = with_blocks(json!([
        { "id": "a", "kind": "image", "props": { "src": "picture:a", "alt": "" } },
        { "id": "f", "kind": "form", "props": { "form": "form:ask" } },
    ]));
    document["pictures"] = json!([{ "name": "a", "file": "a.png" }]);
    document["forms"] = json!([{ "id": "ask", "title": "Ask", "fields": [
        { "label": "Name", "kind": "text", "required": true } ] }]);
    let file = zipped(&[
        ("template.json", document.to_string().as_bytes()),
        ("pictures/a.png", &png(9)),
    ]);
    let looked = chosen(&owner, SITE, &file).await;
    assert_eq!(
        (&looked["pictures"], &looked["forms"]),
        (&json!(1), &json!(["Ask"]))
    );
    let refuse = "CREATE TRIGGER no_page BEFORE INSERT ON pages
                  BEGIN SELECT RAISE(ABORT, 'no'); END";
    sqlx::query(refuse).execute(&app.pool).await.unwrap();
    let to = format!(
        "/sites/s/template-file/{}",
        looked["file"].as_str().unwrap()
    );
    let failed = owner.post(&to, json!({})).await;
    assert!(!failed.status.is_success());
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM pages) + (SELECT count(*) FROM forms) + (SELECT count(*) FROM media)",
    )
    .fetch_one(&app.pool)
    .await
    .unwrap();
    assert_eq!(left, 0);
    let hash = crate::media::content_hash(&png(9));
    let kept = app
        .state
        .media
        .dir
        .join(&hash[..2])
        .join(format!("{hash}.png"));
    assert!(!kept.exists());
    sqlx::query("DROP TRIGGER no_page")
        .execute(&app.pool)
        .await
        .unwrap();
    owner.post(&to, json!({})).await.expect(201);
    assert!(kept.exists());
}

/// Block styles, dark colors, gradients, the looks of a part and a part inside
/// a part all come along, under free names, and leave again the same way.
#[tokio::test]
async fn the_whole_design_of_a_block_comes_along() {
    let app = App::new().await;
    let owner = app.person("Olga", "owner").await;
    let own = json!({
        "colors": [{ "id": "sand", "name": "Sand", "value": "#aa8844", "dark": "#111111" }],
        "classes": [{ "id": "card", "name": "Card", "style": { "padding": "4px" } }],
    });
    let design = owner.get("/sites/s/design").await.expect(200).json();
    let own = json!({ "revision": design["revision"], "own": own });
    owner.put("/sites/s/design", own).await.expect(200);

    let mut document = with_blocks(json!([
        { "id": "a", "kind": "section", "props": { "classes": "card wide gone" }, "children": [] },
        { "id": "b", "kind": "part", "props": { "part": "part:box", "variant": "dark", "own": {
            "box/3.call/2": { "text": "Ring us" }, "box/2": { "hidden": true } } } },
    ]));
    document["design"] = json!({
        "colors": [{ "id": "sand", "name": "Sand", "value": "#aa8844", "dark": "#332211" }],
        "gradient": [{ "id": "dusk", "name": "Dusk",
                       "value": "linear-gradient(90deg, var(--site-c-sand), #000000)" }],
        "classes": [{ "id": "card", "name": "Card",
                      "style": { "background-image": "var(--site-gradient-dusk)" } },
                    { "id": "wide", "name": "Wide", "style": { "width": "100%" } }],
    });
    document["parts"] = json!([
        { "id": "call", "title": "Call", "tree": { "id": "1", "kind": "page", "children": [
            { "id": "2", "kind": "heading", "props": { "text": "Call us",
              "shared": { "name": "Title", "looks": { "dark": {
                  "style": { "color": "var(--site-c-sand)" }, "classes": "card gone" } } } } } ] } },
        { "id": "box", "title": "Box", "tree": { "id": "1", "kind": "page",
          "props": { "variants": [{ "id": "dark", "name": "Dark" }] }, "children": [
            { "id": "2", "kind": "text", "props": { "text": "Small", "shared": { "hideable": true } } },
            { "id": "3", "kind": "part", "props": { "part": "part:call" } } ] } },
    ]);
    // The other look belongs to the part inside, too.
    document["parts"][0]["tree"]["props"] =
        json!({ "variants": [{ "id": "dark", "name": "Dark" }] });

    let looked = chosen(&owner, SITE, &file_of(&document)).await;
    assert_eq!(looked["notes"][0]["what"], "gone");
    let to = format!(
        "/sites/s/template-file/{}",
        looked["file"].as_str().unwrap()
    );
    let html = owner.get(&format!("{to}/pages/0")).await.expect(200).text;
    assert!(
        html.contains("Ring us") && !html.contains("Small"),
        "{html}"
    );
    let made = owner.post(&to, json!({})).await.expect(201).json();

    let design = owner.get("/sites/s/design").await.expect(200).json();
    let own = &design["own"];
    assert_eq!(own["colors"][1]["id"], "sand-2");
    assert_eq!(own["colors"][1]["dark"], "#332211");
    let dusk = own["gradient"][0]["value"].as_str().unwrap();
    assert!(dusk.contains("var(--site-c-sand-2)"), "{dusk}");
    assert_eq!(own["classes"][1]["id"], "card-2");

    let page = format!("/pages/{}", made["pages"][0]["id"].as_str().unwrap());
    let page = owner.get(&page).await.expect(200).json();
    let blocks = &page["root"]["children"];
    assert_eq!(blocks[0]["props"]["classes"], "card-2 wide");
    let parts: Vec<(String, String)> =
        sqlx::query_as("SELECT title, seo_json FROM pages WHERE page_kind = 'part' ORDER BY title")
            .fetch_all(&app.pool)
            .await
            .unwrap();
    let call = &parts[1].1;
    assert!(call.contains("card-2") && call.contains("--site-c-sand-2") && !call.contains("gone"));

    // And out again: what stands inside comes first, and nothing is lost.
    let again = document_of(&app).await;
    let titles: Vec<&str> = again.parts.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(titles, ["Call", "Box"]);
    let text = json!(again).to_string();
    for part in [
        "box/3.call/2",
        "\"hidden\":true",
        "\"variants\"",
        "\"hideable\":true",
        "card-2 wide",
    ] {
        assert!(text.contains(part), "{part} is missing in {text}");
    }
}

async fn document_of(app: &App) -> TemplateFile {
    document(&saved(app, SITE, "").await)
}

/// A part of a file holds only what comes before it, so none holds itself.
#[tokio::test]
async fn parts_of_a_file_never_stand_in_themselves() {
    let mut document = with_blocks(json!([]));
    let holds = |id: &str, other: &str| {
        json!({ "id": id, "title": id, "tree": { "id": "1", "kind": "page", "children": [
            { "id": "2", "kind": "part", "props": { "part": format!("part:{other}") } } ] } })
    };
    document["parts"] = json!([holds("a", "b"), holds("b", "a"), holds("c", "c")]);
    let (stored, notes) = taken(&file_of(&document)).unwrap();
    assert_eq!(notes.len(), 2, "{notes:?} {stored}");

    let mut deep = vec![json!({ "id": "p0", "title": "p0",
        "tree": { "id": "1", "kind": "page", "children": [{ "id": "2", "kind": "text", "text": "Hi" }] } })];
    deep.extend((1..9).map(|n| holds(&format!("p{n}"), &format!("p{}", n - 1))));
    document["parts"] = json!(deep);
    assert!(taken(&file_of(&document)).is_err());
}
