//! A site in more than one language, from the settings to the files.

use super::fixture;
use crate::testkit::{App, Person, SITE};
use gesso_core::changes::to_stored;
use serde_json::{json, Value};

struct Paper {
    app: App,
    owner: Person,
    home: String,
    about: String,
    posts: String,
    post: String,
    form: String,
}

fn list() -> Value {
    json!({ "id": "01J000000000000000000000N0", "kind": "collection-list",
        "binding": { "collection": "posts" },
        "children": [{ "id": "01J000000000000000000000N1", "kind": "text",
            "binding": { "collection": "posts", "field": "title" } }] })
}

fn text(id: &str, words: &str) -> Value {
    json!({ "id": id, "kind": "text", "props": { "text": words } })
}

/// A stored page that nobody has edited.
async fn page(app: &App, slug: &str, title: &str, tree: Value) -> String {
    let (tree, seo) = to_stored(&serde_json::from_value(tree).unwrap());
    let id = fixture::page(&app.pool, SITE, slug, title, json!(tree)).await;
    sqlx::query("UPDATE pages SET seo_json = ? WHERE id = ?")
        .bind(json!(seo).to_string())
        .bind(&id)
        .execute(&app.pool)
        .await
        .unwrap();
    id
}

impl Paper {
    /// Two pages, a post, a form, a menu and a footer, all in English.
    async fn new() -> Self {
        let app = App::new().await;
        let owner = app.person("olga", "owner").await;
        let own = json!({ "publicUrl": "https://acme.test", "search": true });
        owner.patch("/sites/s", own).await.expect(200);
        let new = json!({ "name": "Posts", "slug": "posts", "kit": "posts", "route": "posts" });
        let posts = owner.post("/sites/s/collections", new).await.expect(201);
        let posts = posts.json()["id"].as_str().unwrap().to_owned();
        let item = json!({ "data": { "title": "Hello" }, "slug": "hello" });
        let path = format!("/collections/{posts}/items");
        let item = owner.post(&path, item).await.expect(201).json();
        let post = item["id"].as_str().unwrap().to_owned();
        let form = json!({ "title": "Contact", "fields": [
            { "label": "Name", "kind": "text", "required": true },
            { "label": "Topic", "kind": "select", "required": true,
              "options": ["Sales", "Help"] }] });
        let form = owner.post("/sites/s/forms", form).await.expect(201).json();
        let form = form["id"].as_str().unwrap().to_owned();
        let link = json!({ "id": "01J000000000000000000000G0", "kind": "button",
            "props": { "label": "About us", "href": "/about#team" } });
        let home = json!({ "id": "01J000000000000000000000R0", "kind": "page",
            "children": [text("01J0000000000000000000000T", "Welcome"), link, list()] });
        let home = page(&app, "", "Home", home).await;
        let ask = json!({ "id": "01J000000000000000000000F0", "kind": "form", "props": { "form": form } });
        let about = json!({ "id": "01J000000000000000000000R0", "kind": "page",
            "children": [text("01J0000000000000000000000T", "Who we are"), ask] });
        let about = page(&app, "about", "About", about).await;
        for path in [
            format!("/items/{post}"),
            format!("/pages/{home}"),
            format!("/pages/{about}"),
        ] {
            owner.publish(&path).await.expect(200);
        }
        let look = owner.get("/sites/s/appearance").await.expect(200).json();
        let mut next = look;
        next["header"] = json!({ "show": true, "center": false, "line": false,
            "languages": true });
        next["footer"] = json!({ "show": true, "text": "Made with care", "menu": true });
        next["links"] = json!([
            { "label": "About", "href": "/about" },
            { "label": "Posts elsewhere", "href": "https://example.com" }]);
        let before = app.state.rebuild.asked();
        owner.put("/sites/s/appearance", next).await.expect(200);
        app.rebuilt(before).await;
        Self {
            app,
            owner,
            home,
            about,
            posts,
            post,
            form,
        }
    }

    fn there(&self, path: &str) -> bool {
        self.app.state.public_dir.join(path).exists()
    }

    fn read(&self, path: &str) -> String {
        let path = self.app.state.public_dir.join(path);
        std::fs::read_to_string(&path).unwrap_or_else(|_| panic!("no {}", path.display()))
    }

    async fn speak(&self, more: Value) {
        let before = self.app.state.rebuild.asked();
        let body = json!({ "languages": more });
        self.owner.patch("/sites/s", body).await.expect(200);
        self.app.rebuilt(before).await;
    }

    /// Translate, publish, and say where it is.
    async fn say(&self, of: &str, lang: &str, texts: Value) -> String {
        let texts = texts.as_object().unwrap().iter();
        let texts = texts.map(|(key, text)| (key.clone(), json!({ "text": text })));
        let texts: serde_json::Map<String, Value> = texts.collect();
        let path = format!("{of}/languages/{lang}");
        let made = self.owner.post(&path, json!({ "texts": texts })).await;
        let made = made.expect(201).json();
        let kind = of.trim_start_matches('/').split('/').next().unwrap();
        let own = format!("/{kind}/{}", made["own"]["id"].as_str().unwrap());
        self.owner.publish(&own).await.expect(200);
        own
    }

    async fn translated() -> Self {
        let paper = Self::new().await;
        paper.speak(json!(["pt-BR", "ar"])).await;
        let about =
            json!({ "$title": "Sobre nós", "01J0000000000000000000000T.text": "Quem somos" });
        paper
            .say(&format!("/pages/{}", paper.about), "pt-BR", about)
            .await;
        let home = json!({ "$title": "Início", "01J0000000000000000000000T.text": "Olá", "01J000000000000000000000G0.label": "Sobre nós" });
        paper
            .say(&format!("/pages/{}", paper.home), "pt-BR", home)
            .await;
        let post = json!({ "title": "Olá mundo" });
        paper
            .say(&format!("/items/{}", paper.post), "pt-BR", post)
            .await;
        paper
    }
}

#[tokio::test]
async fn a_second_language_changes_no_file_of_the_first() {
    let paper = Paper::new().await;
    let pages = ["index.html", "about/index.html", "posts/hello/index.html"];
    let read = || pages.map(|page| paper.read(page));
    let (before, map) = (read(), paper.read("sitemap.xml"));
    let site = paper.owner.get("/sites").await.expect(200).json();
    assert_eq!(site["sites"][0]["languages"], Value::Null);
    for page in &before {
        assert!(!page.contains("hreflang"), "{page}");
        assert!(!page.contains("gesso-languages"), "{page}");
    }
    assert!(map.contains("<urlset"), "{map}");
    paper.speak(json!(["pt-BR"])).await;
    // Nothing is translated, so nobody is sent anywhere.
    let after = read();
    for (before, after) in before.iter().zip(&after) {
        assert_eq!(before, after);
    }
    assert!(!paper.there("pt-br/index.html"));
    paper.speak(json!([])).await;
    assert_eq!(read(), before);
    assert_eq!(paper.read("sitemap.xml"), map);
}

#[tokio::test]
async fn a_translation_is_a_page_of_its_own() {
    let paper = Paper::translated().await;
    let home = paper.read("pt-br/index.html");
    assert!(home.contains("<html lang=\"pt-BR\""), "{home}");
    assert!(home.contains("Olá") && home.contains("Olá mundo"), "{home}");
    // The link and the menu lead to the page in Portuguese, the menu by its name.
    assert!(
        home.contains("href=\"/pt-br/sobre-nos/#team\"")
            || home.contains("href=\"/pt-br/sobre-nos#team\""),
        "{home}"
    );
    assert!(home.contains(">Sobre nós</a>"), "{home}");
    assert!(home.contains("https://example.com"), "{home}");
    // Search engines hear of both, and of the one for everybody else.
    let there = "hreflang=\"pt-BR\" href=\"https://acme.test/pt-br/\"";
    let main = paper.read("index.html");
    for page in [&home, &main] {
        assert!(page.contains(there), "{page}");
        assert!(page.contains("hreflang=\"x-default\""), "{page}");
        assert!(!page.contains("hreflang=\"ar\""), "{page}");
    }
    assert!(
        main.contains("Hello") && !main.contains("Olá mundo"),
        "{main}"
    );
    assert!(!home.contains(">Hello<"), "{home}");
    let post = paper.read("pt-br/posts/ola-mundo/index.html");
    assert!(post.contains("<html lang=\"pt-BR\""), "{post}");
    // Nothing of it is there twice, and each language has its own lists.
    let map = paper.read("sitemap-pt-br.xml");
    assert!(
        map.contains("https://acme.test/pt-br/posts/ola-mundo"),
        "{map}"
    );
    assert!(paper.read("sitemap.xml").contains("sitemap-pt-br.xml"));
    let feed = paper.read("pt-br/posts/feed.xml");
    assert!(
        feed.contains("Olá mundo") && !feed.contains("Hello"),
        "{feed}"
    );
    let feed = paper.read("posts/feed.xml");
    assert!(
        feed.contains("Hello") && !feed.contains("Olá mundo"),
        "{feed}"
    );
    let search = paper.read("pt-br/search.json");
    assert!(
        search.contains("Quem somos") && !search.contains("Who we are"),
        "{search}"
    );
    assert!(!paper.read("search.json").contains("Quem somos"));
    let nowhere = paper.read("pt-br/404.html");
    assert!(nowhere.contains("<html lang=\"pt-BR\""), "{nowhere}");
    // The switch goes to the same page, where there is one.
    assert!(main.contains("gesso-languages"), "{main}");
    paper.app.same_as_a_full_build().await;
}

#[tokio::test]
async fn right_to_left_says_so_and_turns_the_design() {
    let paper = Paper::translated().await;
    let home = json!({ "$title": "الرئيسية", "01J0000000000000000000000T.text": "مرحبا" });
    paper
        .say(&format!("/pages/{}", paper.home), "ar", home)
        .await;
    let page = paper.read("ar/index.html");
    assert!(
        page.contains("lang=\"ar\"") && page.contains("dir=\"rtl\""),
        "{page}"
    );
    assert!(!paper.read("index.html").contains("dir=\"rtl\""));
    // A post that nobody has translated is not in a list of Arabic ones.
    assert!(!page.contains("Hello"), "{page}");
    paper.app.same_as_a_full_build().await;
}

/// Every page follows a new language, so this is a publish in two steps. It is
/// answered after the first one, and the record of all files comes last.
#[tokio::test(flavor = "multi_thread")]
async fn a_publish_in_two_steps_is_a_full_build_at_its_end() {
    let paper = Paper::translated().await;
    paper.app.state.rebuild.idle().await;
    let gate = paper.app.state.rebuild.gate.clone();
    let (held, ready) = std::sync::mpsc::channel();
    let (go_on, wait) = std::sync::mpsc::channel::<()>();
    let holds = std::thread::spawn(move || {
        let _held = gate.lock();
        held.send(()).unwrap();
        let _ = wait.recv();
    });
    ready.recv().unwrap();
    let home = json!({ "$title": "الرئيسية" });
    let path = format!("/pages/{}", paper.home);
    paper.say(&path, "ar", home).await;

    let root = &paper.app.state.public_dir;
    let compare = paper.app.same_as_a_full_build();
    tokio::pin!(compare);
    // The answer came, and the rest is under way: too early to compare.
    assert!(paper.app.state.rebuild.is_running());
    assert!(crate::publish::out_dir::is_unfinished(root));
    let pause = std::time::Duration::from_millis(500);
    assert!(tokio::time::timeout(pause, &mut compare).await.is_err());
    go_on.send(()).unwrap();
    compare.await;
    assert!(!crate::publish::out_dir::is_unfinished(root));
    holds.join().unwrap();
}

#[tokio::test]
async fn an_edit_of_the_original_says_what_is_old_now() {
    let paper = Paper::translated().await;
    let path = format!("/pages/{}/languages/pt-BR", paper.about);
    let pair = paper.owner.get(&path).await.expect(200).json();
    let of = |pair: &Value, key: &str| {
        let texts = pair["texts"].as_array().unwrap();
        texts
            .iter()
            .find(|text| text["key"] == key)
            .unwrap()
            .clone()
    };
    assert_eq!(
        of(&pair, "01J0000000000000000000000T.text")["state"],
        "done",
        "{pair}"
    );
    assert_eq!(pair["own"]["slug"], "sobre-nos");
    let change = json!({ "patch": [{ "op": "set", "id": "01J0000000000000000000000T", "prop": "text",
        "value": "Who we are now" }], "keep": true });
    let to = format!("/sites/s/pages/{}/changes", paper.about);
    paper.owner.post(&to, change).await.expect(201);
    let pair = paper.owner.get(&path).await.expect(200).json();
    let old = of(&pair, "01J0000000000000000000000T.text");
    assert_eq!(
        (&old["state"], &old["now"]),
        (&json!("outdated"), &json!("Quem somos"))
    );
    let rows = paper
        .owner
        .get("/sites/s/languages/pt-br")
        .await
        .expect(200)
        .json();
    let states: Vec<_> = rows["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["title"].clone(), row["state"].clone()))
        .collect();
    assert_eq!(
        states,
        [
            (json!("Home"), json!("done")),
            (json!("About"), json!("outdated"))
        ]
    );
    // Somebody looked at it, and it still says the right thing.
    let same = json!({ "revision": pair["own"]["revision"],
        "texts": { "01J0000000000000000000000T.text": { "text": "Quem somos", "seen": old["seen"] } } });
    let pair = paper.owner.put(&path, same).await.expect(200).json();
    assert_eq!(
        of(&pair, "01J0000000000000000000000T.text")["state"],
        "done"
    );
    let group = format!("/pages/{}/languages", paper.about);
    let group = paper.owner.get(&group).await.expect(200).json();
    assert_eq!(group["languages"][1]["state"], "done", "{group}");
    assert_eq!(group["languages"][2]["own"], Value::Null, "{group}");
}

#[tokio::test]
async fn a_new_section_of_the_original_comes_along() {
    let paper = Paper::translated().await;
    let path = format!("/pages/{}/languages/pt-BR", paper.about);
    let change = json!({ "patch": [{ "op": "insert", "parent": paper.about, "index": 1,
        "node": text("01J000000000000000000000M0", "Come by") }], "keep": true });
    let to = format!("/sites/s/pages/{}/changes", paper.about);
    paper.owner.post(&to, change).await.expect(201);
    let pair = paper.owner.get(&path).await.expect(200).json();
    assert_eq!(pair["own"]["layout"], true, "{pair}");
    let texts = json!({ "01J000000000000000000000M0.text": { "text": "Apareça" } });
    let save = |layout: bool| json!({ "revision": pair["own"]["revision"], "texts": texts, "layout": layout });
    paper.owner.put(&path, save(false)).await.expect(422);
    let pair = paper.owner.put(&path, save(true)).await.expect(200).json();
    assert_eq!(pair["own"]["layout"], false, "{pair}");
    let said: Vec<_> = pair["texts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|text| text["now"].clone())
        .collect();
    assert_eq!(said, ["Sobre nós", "Quem somos", "Apareça"]);
}

#[tokio::test]
async fn a_form_speaks_to_visitors_and_answers_in_the_words_of_its_owner() {
    let paper = Paper::translated().await;
    let path = format!("/sites/s/forms/{}/words/pt-BR", paper.form);
    let words = json!({ "title": "Contato", "fields": [
        { "label": "Nome" }, { "label": "Assunto", "options": ["Vendas", "Ajuda"] }] });
    let before = paper.app.state.rebuild.asked();
    paper.owner.put(&path, words).await.expect(200);
    paper.app.rebuilt(before).await;
    let page = paper.read("pt-br/sobre-nos/index.html");
    assert!(
        page.contains("Assunto") && page.contains("value=\"Help\">Ajuda"),
        "{page}"
    );
    assert!(
        page.contains(&format!("/forms/{}?lang=pt-br", paper.form)),
        "{page}"
    );
    assert!(!paper.read("about/index.html").contains("Assunto"));
    let to = format!("/forms/{}?lang=pt-br", paper.form);
    let form = paper
        .app
        .visit(axum::http::Method::GET, &to, "", "http://localhost")
        .await;
    let form = form.expect(200).text;
    assert!(form.contains("Contato") && form.contains("Nome"), "{form}");
    let sent = paper.app.submit(&to, "field0=Ana&field1=Help").await;
    assert!(sent.is_success(), "{sent}");
    let got = format!("/sites/s/forms/{}/submissions", paper.form);
    let got = paper.owner.get(&got).await.expect(200).json();
    assert!(got.to_string().contains("Help"), "{got}");
    paper.app.same_as_a_full_build().await;
}

#[tokio::test]
async fn a_language_goes_when_nothing_is_left_in_it() {
    let paper = Paper::translated().await;
    let none = json!({ "languages": [] });
    let refused = paper
        .owner
        .patch("/sites/s", none.clone())
        .await
        .expect(422);
    assert_eq!(refused.json()["field"], "languages");
    // Its address keeps it in its language.
    let rows = paper
        .owner
        .get("/sites/s/languages/pt-BR")
        .await
        .expect(200)
        .json();
    let own = rows["rows"][1]["own"]["id"].as_str().unwrap().to_owned();
    let moved = json!({ "slug": "sobre" });
    paper
        .owner
        .patch(&format!("/pages/{own}"), moved)
        .await
        .expect(422);
    // One of each only.
    let again = format!("/pages/{}/languages/pt-BR", paper.about);
    paper.owner.post(&again, json!({})).await.expect(422);
    let taken = json!({ "languages": ["pt-BR", "ar", "api"] });
    paper.owner.patch("/sites/s", taken).await.expect(422);
}

#[tokio::test]
async fn a_page_at_the_address_of_a_new_language_keeps_its_own_until_somebody_agrees() {
    let paper = Paper::new().await;
    let tree = json!({ "id": "01J000000000000000000000R0", "kind": "page",
        "children": [text("01J0000000000000000000000T", "We mend computers")] });
    let services = page(&paper.app, "it", "IT services", tree).await;
    let services = format!("/pages/{services}");
    paper.owner.publish(&services).await.expect(200);
    let before = paper.read("it/index.html");
    assert!(before.contains("lang=\"en\""), "{before}");

    let add = json!({ "languages": ["it"] });
    let asked = paper.owner.patch("/sites/s", add).await.expect(409).json();
    assert_eq!(asked["error"], "pages_change_language");
    assert_eq!(asked["language"], "Italiano");
    let named = json!([{ "title": "IT services", "path": "/it/" }]);
    assert_eq!((&asked["count"], &asked["pages"]), (&json!(1), &named));
    assert_eq!(paper.read("it/index.html"), before);
    let site = paper.owner.get("/sites").await.expect(200).json();
    assert_eq!(site["sites"][0]["languages"], Value::Null);

    // Visitors see an address that the draft has left already.
    let moved = json!({ "slug": "it-services" });
    paper.owner.patch(&services, moved).await.expect(200);
    let add = json!({ "languages": ["it"] });
    paper.owner.patch("/sites/s", add).await.expect(409);

    // Somebody agrees, and can change their mind.
    for (languages, lang) in [(json!(["it"]), "it"), (json!([]), "en")] {
        let body = json!({ "languages": languages });
        paper.owner.patch("/sites/s", body).await.expect(409);
        let asked = paper.app.state.rebuild.asked();
        let body = json!({ "languages": languages, "pagesChangeLanguage": true });
        paper.owner.patch("/sites/s", body).await.expect(200);
        paper.app.rebuilt(asked).await;
        let now = paper.read("it/index.html");
        assert!(now.contains(&format!("lang=\"{lang}\"")), "{now}");
    }
    assert_eq!(paper.read("it/index.html"), before);

    // One with a translation is what that one was translated from.
    paper.owner.publish(&services).await.expect(200);
    let back = json!({ "slug": "it" });
    paper.owner.patch(&services, back).await.expect(200);
    paper.speak(json!(["pt"])).await;
    paper.say(&services, "pt", json!({ "$title": "TI" })).await;
    let add = json!({ "languages": ["pt", "it"], "pagesChangeLanguage": true });
    let refused = paper.owner.patch("/sites/s", add).await.expect(422);
    assert_eq!(refused.json()["field"], "languages");
}

#[tokio::test]
async fn a_shared_part_and_a_design_have_languages_too() {
    let paper = Paper::translated().await;
    let part = json!({ "name": "Call", "node": { "id": "01J0000000000000000000000C", "kind": "section",
        "children": [text("01J0000000000000000000000W", "Call us")] } });
    let part = paper
        .owner
        .post("/sites/s/parts", part)
        .await
        .expect(201)
        .json();
    let part = part["id"].as_str().unwrap().to_owned();
    paper
        .owner
        .publish(&format!("/pages/{part}"))
        .await
        .expect(200);
    let rows = paper
        .owner
        .get("/sites/s/languages/pt-BR?of=parts")
        .await
        .expect(200)
        .json();
    assert_eq!(rows["rows"][0]["id"], part.as_str(), "{rows}");
    let about = &rows["collections"][0]["id"];
    assert_eq!(about, paper.posts.as_str());
    let own = paper
        .owner
        .get("/sites/s/languages/pt-BR")
        .await
        .expect(200)
        .json();
    let own = own["rows"][1]["own"]["id"].as_str().unwrap().to_owned();
    for page in [&paper.about, &own] {
        let put = json!({ "patch": [{ "op": "insert", "parent": page, "index": 0,
            "node": { "id": "01J00000000000000000000VSE", "kind": "part", "props": { "part": part } } }],
            "keep": true });
        paper
            .owner
            .post(&format!("/sites/s/pages/{page}/changes"), put)
            .await
            .expect(201);
        paper
            .owner
            .publish(&format!("/pages/{page}"))
            .await
            .expect(200);
    }
    // Nobody has translated it yet.
    assert!(paper.read("pt-br/sobre-nos/index.html").contains("Call us"));
    let pair = paper
        .owner
        .get(&format!("/pages/{part}/languages/pt-BR"))
        .await;
    let key = pair.expect(200).json()["texts"][0]["key"]
        .as_str()
        .unwrap()
        .to_owned();
    paper
        .say(&format!("/pages/{part}"), "pt-BR", json!({ key: "Ligue" }))
        .await;
    assert!(paper.read("pt-br/sobre-nos/index.html").contains("Ligue"));
    assert!(paper.read("about/index.html").contains("Call us"));
    // The library shows one part, whatever languages it speaks.
    let parts = paper.owner.get("/sites/s/parts").await.expect(200).json();
    assert_eq!(parts["parts"].as_array().unwrap().len(), 1, "{parts}");
    // A canvas asks for it in the language of its page.
    for (lang, words) in [
        ("", "Call us"),
        ("&lang=en", "Call us"),
        ("&lang=pt-BR", "Ligue"),
    ] {
        let drawn = format!("/sites/s/parts?blocks={part}{lang}");
        let drawn = paper.owner.get(&drawn).await.expect(200).json();
        let blocks = drawn["parts"][0]["blocks"].to_string();
        assert!(blocks.contains(words), "{lang} {blocks}");
    }
    // The folder of a language is not for the items of a collection.
    let news = json!({ "name": "News", "slug": "news", "route": "pt-br" });
    let refused = paper.owner.post("/sites/s/collections", news).await;
    assert_eq!(refused.expect(422).json()["field"], "route");
    paper.app.same_as_a_full_build().await;
}

/// Apps that read the content find each language, and one with a single
/// language never hears the word.
#[tokio::test]
async fn the_content_api_knows_the_languages() {
    async fn get(paper: &Paper, path: &str, status: u16) -> Value {
        let uri = axum::http::Uri::builder()
            .path_and_query(path)
            .build()
            .unwrap();
        let ask = axum::http::Request::get(uri).body(axum::body::Body::empty());
        paper.app.send(ask.unwrap()).await.expect(status).json()
    }
    async fn slugs(paper: &Paper, path: &str) -> Vec<String> {
        let found = get(paper, path, 200).await;
        let rows = found["data"].as_array().unwrap().iter();
        let rows: Vec<String> = rows
            .map(|row| row["slug"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(found["page"]["total"], rows.len(), "{found}");
        rows
    }
    let one = Paper::new().await;
    let page = get(&one, "/api/v1/pages/about", 200).await;
    assert_eq!(page["data"]["language"], Value::Null);
    assert!(page["data"].get("translations").is_none(), "{page}");
    assert_eq!(slugs(&one, "/api/v1/pages?language=en").await.len(), 2);
    get(&one, "/api/v1/pages?language=pt-BR", 400).await;

    let paper = Paper::translated().await;
    assert_eq!(slugs(&paper, "/api/v1/pages").await.len(), 4);
    let all = "/api/v1/pages?language=";
    assert_eq!(slugs(&paper, &format!("{all}en")).await, ["", "about"]);
    let own = slugs(&paper, &format!("{all}pt-br")).await;
    assert_eq!(own, ["pt-br", "pt-br/sobre-nos"]);
    assert!(slugs(&paper, &format!("{all}ar")).await.is_empty());
    get(&paper, &format!("{all}de"), 400).await;
    let all = "/api/v1/collections/posts/items";
    for (more, found) in [
        ("?language=en", "hello"),
        ("?language=pt-BR", "pt-br/ola-mundo"),
        ("?language=pt-BR&sort=-title", "pt-br/ola-mundo"),
        ("?language=en&sort=title", "hello"),
    ] {
        assert_eq!(slugs(&paper, &format!("{all}{more}")).await, [found]);
    }
    let post = get(&paper, &format!("{all}/hello"), 200).await;
    assert_eq!(post["data"]["language"], "en");
    let other = json!([{ "language": "pt-BR", "slug": "pt-br/ola-mundo",
        "url": "https://acme.test/pt-br/posts/ola-mundo/" }]);
    let said = &post["data"]["translations"];
    assert_eq!(said[0]["slug"], other[0]["slug"], "{post}");
    let url = said[0]["url"].as_str().unwrap();
    let whole = other[0]["url"].as_str().unwrap();
    assert_eq!(url.trim_end_matches('/'), whole.trim_end_matches('/'));
    let page = get(&paper, "/api/v1/pages/pt-br/sobre-nos", 200).await;
    assert_eq!(page["data"]["language"], "pt-BR");
    assert_eq!(page["data"]["translations"][0]["slug"], "about", "{page}");

    let ask = "{posts(language:\"pt-BR\"){totalCount items{slug language translations{slug}}}\
               pages(language:\"en\"){totalCount items{slug language translations{language}}}}";
    let ask: String = url::form_urlencoded::byte_serialize(ask.as_bytes()).collect();
    let found = get(&paper, &format!("/graphql?query={ask}"), 200).await;
    let posts = &found["data"]["posts"];
    let own = json!({ "totalCount": 1, "items": [{ "slug": "pt-br/ola-mundo",
        "language": "pt-BR", "translations": [{ "slug": "hello" }] }] });
    assert_eq!(*posts, own, "{found}");
    let pages = &found["data"]["pages"];
    assert_eq!(pages["totalCount"], 2, "{found}");
    assert_eq!(pages["items"][1]["translations"][0]["language"], "pt-BR");
}

/// The box of each language looks into the list of that language, and the one
/// of the main language is not touched when there is a second.
#[tokio::test]
async fn a_search_box_finds_pages_in_its_own_language() {
    let paper = Paper::new().await;
    let put = json!({ "patch": [{ "op": "insert", "parent": paper.about, "index": 0,
        "node": { "id": "01J00000000000000000000VSE", "kind": "search" } }], "keep": true });
    let to = format!("/sites/s/pages/{}/changes", paper.about);
    paper.owner.post(&to, put).await.expect(201);
    let about = format!("/pages/{}", paper.about);
    paper.owner.publish(&about).await.expect(200);
    let script = |html: &str| {
        let (_, src) = html.split_once("src=\"/media/gesso/search-").unwrap();
        let name = src.split('"').next().unwrap();
        paper.read(&format!("media/gesso/search-{name}"))
    };
    let main = paper.read("about/index.html");
    assert!(script(&main).contains("`/search-index.json`"));
    paper.speak(json!(["pt-BR"])).await;
    assert_eq!(paper.read("about/index.html"), main);
    let texts = json!({ "$title": "Sobre", "01J0000000000000000000000T.text": "Quem somos" });
    paper.say(&about, "pt-BR", texts).await;
    let own = script(&paper.read("pt-br/sobre/index.html"));
    assert!(own.contains("`/pt-br/search-index.json`"), "{own}");
    assert!(script(&paper.read("about/index.html")).contains("`/search-index.json`"));
    paper.app.same_as_a_full_build().await;
}

/// A page, what it is in another language, and a shared part in both go online
/// with one release, and one step takes all of it back.
#[tokio::test]
async fn one_release_brings_both_languages_with_their_shared_part() {
    let paper = Paper::new().await;
    paper.speak(json!(["pt-BR"])).await;
    let owner = &paper.owner;
    let part = json!({ "name": "Call", "node": { "id": "01J0000000000000000000000C", "kind": "section",
        "children": [text("01J0000000000000000000000W", "Call us")] } });
    let part = owner.post("/sites/s/parts", part).await.expect(201).json();
    let part = part["id"].as_str().unwrap().to_owned();
    let put = json!({ "patch": [{ "op": "insert", "parent": paper.about, "index": 0,
        "node": { "id": "01J00000000000000000000VSE", "kind": "part", "props": { "part": part } } }],
        "keep": true });
    let to = format!("/sites/s/pages/{}/changes", paper.about);
    owner.post(&to, put).await.expect(201);
    let mut drafts = vec![paper.about.clone(), part.clone()];
    // The blocks of a part have names of their own, so it is asked for them.
    let path = format!("/pages/{part}/languages/pt-BR");
    let pair = owner.get(&path).await.expect(200).json();
    let call = pair["texts"][0]["key"].as_str().unwrap().to_owned();
    let about = json!({ "$title": { "text": "Sobre" },
        "01J0000000000000000000000T.text": { "text": "Quem somos" } });
    for (of, texts) in [
        (&paper.about, about),
        (&part, json!({ call: { "text": "Ligue" } })),
    ] {
        let path = format!("/pages/{of}/languages/pt-BR");
        let made = owner.post(&path, json!({ "texts": texts })).await;
        let made = made.expect(201).json();
        drafts.push(made["own"]["id"].as_str().unwrap().to_owned());
    }
    let release = owner.post("/sites/s/releases", json!({ "name": "Both" }));
    let release = release.await.expect(201).json();
    let of = format!("/releases/{}", release["id"].as_str().unwrap());
    let entries = json!({ "drafts": drafts });
    owner
        .post(&format!("{of}/entries"), entries)
        .await
        .expect(200);
    assert!(!paper.there("pt-br/sobre/index.html"));

    let run = |what: &'static str| {
        let of = &of;
        let paper = &paper;
        async move {
            let view = paper.owner.get(of).await.expect(200).json();
            let seen: Value = (view["entries"].as_array().unwrap().iter())
                .map(|entry| json!({ "id": entry["id"], "seen": entry["seen"] }))
                .collect();
            let body = match what {
                "publish" => json!({ "seen": seen }),
                _ => json!({}),
            };
            let before = paper.app.state.rebuild.asked();
            let done = paper.owner.post(&format!("{of}/{what}"), body).await;
            done.expect(200);
            paper.app.rebuilt(before).await;
        }
    };
    run("publish").await;
    let (english, portuguese) = (
        paper.read("about/index.html"),
        paper.read("pt-br/sobre/index.html"),
    );
    assert!(english.contains("Call us") && !english.contains("Ligue"));
    assert!(portuguese.contains("Quem somos") && portuguese.contains("Ligue"));
    assert!(!portuguese.contains("Call us"), "{portuguese}");
    paper.app.same_as_a_full_build().await;

    // Another page shows the part now, so it cannot go.
    let change = |patch: Value| {
        let to = format!("/sites/s/pages/{}/changes", paper.home);
        let home = format!("/pages/{}", paper.home);
        async move {
            let body = json!({ "patch": [patch], "keep": true });
            owner.post(&to, body).await.expect(201);
            owner.publish(&home).await.expect(200);
        }
    };
    let call =
        json!({ "id": "01J00000000000000000000VSF", "kind": "part", "props": { "part": part } });
    change(json!({ "op": "insert", "parent": paper.home, "index": 0, "node": call })).await;
    let refused = owner.post(&format!("{of}/put-back"), json!({})).await;
    let refused = refused.expect(422).json()["message"].to_string();
    assert!(refused.contains("Home"), "{refused}");
    assert!(!refused.contains("About"), "{refused}");
    change(json!({ "op": "remove", "id": "01J00000000000000000000VSF" })).await;
    // Drafts keep the part when it goes, and nothing on the site shows it.
    run("put-back").await;
    assert!(!paper.there("pt-br/sobre/index.html"));
    assert!(!paper.read("about/index.html").contains("Call us"));
    paper.app.same_as_a_full_build().await;
}

/// What goes online with a translation, and what it would show, is in the same
/// language. The menu is not: it follows the one of the main language.
#[tokio::test]
async fn a_translation_goes_online_among_its_own_language() {
    let paper = Paper::new().await;
    paper.speak(json!(["pt-BR"])).await;
    let owner = &paper.owner;
    let items = format!("/collections/{}/items", paper.posts);
    let more = json!({ "data": { "title": "Second" }, "slug": "second" });
    owner.post(&items, more).await.expect(201);
    let translate = |of: String, body: Value| async move {
        let made = owner.post(&format!("{of}/languages/pt-BR"), body).await;
        let made = made.expect(201).json();
        made["own"]["id"].as_str().unwrap().to_owned()
    };
    let post = json!({ "texts": { "title": { "text": "Olá" } } });
    let post = translate(format!("/items/{}", paper.post), post).await;
    let home = json!({ "texts": { "$title": { "text": "Início" } } });
    let home = translate(format!("/pages/{}", paper.home), home).await;
    let about = json!({ "texts": { "$title": { "text": "Sobre" } }, "slug": "sobre" });
    let about = translate(format!("/pages/{}", paper.about), about).await;
    let titles = |checks: &Value| -> Vec<String> {
        let drafts = checks["drafts"].as_array().unwrap().iter();
        drafts
            .map(|d| d["title"].as_str().unwrap().to_owned())
            .collect()
    };

    // English has a post online, and this list is empty all the same.
    let checks = owner.get(&format!("/pages/{home}/checks")).await;
    let checks = checks.expect(200).json();
    assert_eq!(titles(&checks), ["Olá"], "{checks}");
    let empty = checks["findings"].as_array().unwrap().iter();
    let empty: Vec<_> = empty.filter(|f| f["code"] == "list_drafts").collect();
    assert_eq!(empty.len(), 1, "{checks}");
    assert_eq!(empty[0]["drafts"], json!([post]));

    // Its front page is the Portuguese one.
    for of in [format!("/pages/{about}"), format!("/items/{post}")] {
        let checks = owner.get(&format!("{of}/checks")).await.expect(200).json();
        assert_eq!(titles(&checks), ["Início"], "{checks}");
        assert_eq!(checks["drafts"][0]["in_menu"], true, "{checks}");
        assert_eq!(checks["menu"], Value::Null, "{checks}");
        let body = json!({ "menu": true, "seen": checks["seen"] });
        let refused = owner.post(&format!("{of}/publish"), body).await;
        assert_eq!(refused.expect(422).json()["field"], "menu");
    }
    let look = owner.get("/sites/s/appearance").await.expect(200).json();
    assert_eq!(look["links"].as_array().unwrap().len(), 2, "{look}");
}

/// The menu of a language leads to what visitors can open in that language,
/// whether the original is online yet or not.
#[tokio::test]
async fn a_menu_leads_to_a_translation_that_is_online_before_its_original() {
    let paper = Paper::translated().await;
    let menu = |page: &str| {
        let html = paper.read(page);
        let nav = html.split("<nav").nth(1).unwrap_or_default().to_owned();
        nav.split("</nav>").next().unwrap().to_owned()
    };
    assert!(menu("pt-br/index.html").contains(">Sobre nós</a>"));
    let about = &paper.about;
    let before = paper.app.state.rebuild.asked();
    paper
        .owner
        .post(&format!("/pages/{about}/unpublish"), json!({}))
        .await
        .expect(200);
    paper.app.rebuilt(before).await;
    let (main, own) = (menu("index.html"), menu("pt-br/index.html"));
    assert!(!main.contains(">About</a>"), "{main}");
    assert!(own.contains(">Sobre nós</a>"), "{own}");
}

/// The words in a block of an add-on are translated like any others, are
/// called what the block calls them, and stand in its order.
#[tokio::test]
async fn the_words_of_an_add_on_and_of_an_empty_list_are_translated() {
    use crate::addons::tests::{example, install, page_with};
    let paper = Paper::new().await;
    paper.speak(json!(["pt-BR"])).await;
    let owner = &paper.owner;
    install(owner, &example("opening-hours", |_| {})).await;
    let page = page_with(&paper.app, owner, "hours").await;
    let mut list = list();
    list["binding"]["list"] = json!({ "empty": "Nothing is planned." });
    let add = json!({ "patch": [{ "op": "insert", "parent": page, "index": 1, "node": list }],
        "keep": true });
    let to = format!("/sites/s/pages/{page}/changes");
    owner.post(&to, add).await.expect(201);

    let path = format!("/pages/{page}/languages/pt-BR");
    let made = owner.post(&path, json!({ "texts": {} })).await;
    let made = made.expect(201).json();
    let texts = made["texts"].as_array().unwrap();
    let names: Vec<_> = texts
        .iter()
        .filter_map(|text| text["name"].as_str())
        .collect();
    assert_eq!(
        names,
        [
            "Opening hours: Heading",
            "Opening hours: Days 1, Day",
            "Opening hours: Days 1, Hours"
        ]
    );
    let of = |text: &str| {
        let found = texts.iter().find(|one| one["text"] == text);
        found.unwrap()["key"].as_str().unwrap().to_owned()
    };
    let said = [
        ("Come in", "Entre"),
        ("Friday", "Sexta"),
        ("Nothing is planned.", "Nada marcado."),
    ];
    let mut body = json!({ "revision": made["own"]["revision"], "texts": {} });
    for (text, own) in said {
        body["texts"][of(text)] = json!({ "text": own });
    }
    // Whoever may only write translates all of it.
    let writer = json!(["edit", "comment", "publish"]);
    let writer = paper.app.with_role("wil", writer, None).await;
    let saved = writer.put(&path, body).await.expect(200).json();
    let again = owner.get(&path).await.expect(200).json();
    assert_eq!(saved["texts"], again["texts"]);
    for (text, own) in said {
        let texts = again["texts"].as_array().unwrap().iter();
        let now = texts
            .filter(|one| one["text"] == text)
            .map(|one| &one["now"]);
        assert_eq!(now.collect::<Vec<_>>(), [own], "{again}");
    }
}

/// Menus, buttons and links are made for a page. They follow it to a new
/// address, in every language, and stay with it when another page gets the old
/// one.
#[tokio::test]
async fn a_page_with_a_new_address_keeps_its_menus_buttons_and_links() {
    let paper = Paper::translated().await;
    let owner = &paper.owner;
    let about = format!("/pages/{}", paper.about);
    let words = json!({ "id": "01J000000000000000000000W0", "kind": "text", "children": [],
        "props": { "rich": true, "text": "<p>Read <a href=\"/about/?a=1\">who we are</a></p>" } });
    let words = json!({ "patch": [{ "op": "insert", "parent": paper.home,
        "index": 0, "node": words }], "keep": true });
    let to = format!("/sites/s/pages/{}/changes", paper.home);
    owner.post(&to, words).await.expect(201);
    owner
        .publish(&format!("/pages/{}", paper.home))
        .await
        .expect(200);
    let own = || async {
        let menu = owner.get("/sites/s/menu/pt-BR").await.expect(200).json();
        menu["links"][0]["href"].as_str().unwrap().to_owned()
    };

    let renamed = json!({ "slug": "our-story" });
    owner.patch(&about, renamed).await.expect(200);
    assert_eq!(own().await, "/pt-br/sobre-nos/", "the draft has moved");
    owner.publish(&about).await.expect(200);
    let look = owner.get("/sites/s/appearance").await.expect(200).json();
    assert_eq!(look["links"][0]["href"], "/our-story/");
    assert_eq!(own().await, "/pt-br/sobre-nos/");
    let check = |own: &str| {
        let main = paper.read("index.html");
        for link in ["/our-story/", "/our-story/#team", "/our-story/?a=1"] {
            assert!(main.contains(&format!("href=\"{link}\"")), "{link} {main}");
        }
        assert!(!main.contains("href=\"/about"), "{main}");
        let other = paper.read("pt-br/index.html");
        assert!(
            other.contains(&format!("href=\"{own}\">Sobre nós</a>")),
            "{other}"
        );
        assert!(other.contains(&format!("href=\"{own}#team\"")), "{other}");
    };
    check("/pt-br/sobre-nos/");
    paper.app.same_as_a_full_build().await;

    let group = owner
        .get(&format!("{about}/languages"))
        .await
        .expect(200)
        .json();
    let twin = group["languages"][1]["own"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let twin = format!("/pages/{twin}");
    let renamed = json!({ "slug": "pt-br/historia" });
    owner.patch(&twin, renamed).await.expect(200);
    owner.publish(&twin).await.expect(200);
    check("/pt-br/historia/");

    // Another page at the old address does not take the links over.
    let new = json!({ "title": "About the town", "slug": "about" });
    let new = owner.post("/pages", new).await.expect(201).json();
    owner
        .publish(&format!("/pages/{}", new["id"].as_str().unwrap()))
        .await
        .expect(200);
    assert!(paper.read("about/index.html").contains("About the town"));
    check("/pt-br/historia/");
    paper.app.same_as_a_full_build().await;
}

/// Prices of this year at the address of last year's: once the old page is
/// offline, everything that led there leads to the new one, year after year,
/// and to the old one again when it is back.
#[tokio::test]
async fn a_page_that_took_the_place_of_another_gets_its_links_when_that_goes() {
    let paper = Paper::new().await;
    let owner = &paper.owner;
    let old = format!("/pages/{}", paper.about);
    let next = async |old: &str, moved: &str, title: &str| {
        let renamed = json!({ "slug": moved });
        owner.patch(old, renamed).await.expect(200);
        owner.publish(old).await.expect(200);
        let new = json!({ "title": title, "slug": "about" });
        let new = owner.post("/pages", new).await.expect(201).json();
        let new = format!("/pages/{}", new["id"].as_str().unwrap());
        owner.publish(&new).await.expect(200);
        new
    };
    let leads_to = |path: &str| {
        let home = paper.read("index.html");
        let menu = format!("href=\"{path}\">About</a>");
        assert!(home.contains(&menu), "{path} {home}");
        assert!(home.contains(&format!("href=\"{path}#team\"")), "{home}");
    };
    let new = next(&old, "about-1", "Second").await;
    leads_to("/about-1/");
    owner
        .post(&format!("{old}/unpublish"), json!({}))
        .await
        .expect(200);
    leads_to("/about/");
    paper.app.same_as_a_full_build().await;
    owner.publish(&old).await.expect(200);
    leads_to("/about-1/");
    owner.delete(&old).await.expect(204);
    leads_to("/about/");

    let third = next(&new, "about-2", "Third").await;
    leads_to("/about-2/");
    owner
        .post(&format!("{new}/unpublish"), json!({}))
        .await
        .expect(200);
    leads_to("/about/");
    paper.app.same_as_a_full_build().await;

    // Gone for good, and the menu has the address itself.
    owner.delete(&format!("{old}/permanent")).await.expect(204);
    leads_to("/about/");
    owner
        .post(&format!("{third}/unpublish"), json!({}))
        .await
        .expect(200);
    owner.publish(&new).await.expect(200);
    leads_to("/about-2/");
    paper.app.same_as_a_full_build().await;
}

/// The translation of a page that is offline still has its own links.
#[tokio::test]
async fn a_translation_keeps_its_links_when_another_page_took_the_place_of_its_original() {
    let paper = Paper::translated().await;
    let owner = &paper.owner;
    let old = format!("/pages/{}", paper.about);
    owner
        .patch(&old, json!({ "slug": "our-story" }))
        .await
        .expect(200);
    owner.publish(&old).await.expect(200);
    let new = json!({ "title": "About the town", "slug": "about" });
    let new = owner.post("/pages", new).await.expect(201).json();
    let new = format!("/pages/{}", new["id"].as_str().unwrap());
    owner.publish(&new).await.expect(200);
    owner
        .post(&format!("{old}/unpublish"), json!({}))
        .await
        .expect(200);
    let main = paper.read("index.html");
    assert!(main.contains("href=\"/about/\">About</a>"), "{main}");
    let other = paper.read("pt-br/index.html");
    let own = "href=\"/pt-br/sobre-nos/\">Sobre nós</a>";
    assert!(other.contains(own), "{other}");
    assert!(other.contains("href=\"/pt-br/sobre-nos/#team\""), "{other}");
    paper.app.same_as_a_full_build().await;
}

/// A page can be translated before the one that its button leads to.
#[tokio::test]
async fn a_link_leads_to_the_translation_as_soon_as_that_is_online() {
    let paper = Paper::new().await;
    paper.speak(json!(["pt-BR"])).await;
    let home = json!({ "$title": "Início" });
    paper
        .say(&format!("/pages/{}", paper.home), "pt-BR", home)
        .await;
    let leads = |to: &str| {
        let page = paper.read("pt-br/index.html");
        assert!(page.contains(&format!("href=\"{to}\"")), "{to} {page}");
    };
    leads("/about#team");
    let about = json!({ "$title": "Sobre nós" });
    let own = paper
        .say(&format!("/pages/{}", paper.about), "pt-BR", about)
        .await;
    leads("/pt-br/sobre-nos/#team");
    paper.app.same_as_a_full_build().await;
    let before = paper.app.state.rebuild.asked();
    paper
        .owner
        .post(&format!("{own}/unpublish"), json!({}))
        .await
        .expect(200);
    paper.app.rebuilt(before).await;
    leads("/about#team");
    paper.app.same_as_a_full_build().await;
}

impl Paper {
    /// Both pages in Spanish, and neither online.
    async fn waiting() -> (Self, String, String) {
        let paper = Self::new().await;
        let mut look = paper.look().await;
        look["header"]["languages"] = json!(false);
        let before = paper.app.state.rebuild.asked();
        paper
            .owner
            .put("/sites/s/appearance", look)
            .await
            .expect(200);
        paper.app.rebuilt(before).await;
        paper.speak(json!(["es"])).await;
        let mut ids = Vec::new();
        for (page, title) in [(&paper.about, "Nosotros"), (&paper.home, "Inicio")] {
            let texts = json!({ "$title": { "text": title },
                "01J0000000000000000000000T.text": { "text": "Hola" } });
            let path = format!("/pages/{page}/languages/es");
            let made = paper.owner.post(&path, json!({ "texts": texts })).await;
            let made = made.expect(201).json();
            ids.push(made["own"]["id"].as_str().unwrap().to_owned());
        }
        let home = ids.pop().unwrap();
        (paper, ids.pop().unwrap(), home)
    }

    async fn look(&self) -> Value {
        self.owner
            .get("/sites/s/appearance")
            .await
            .expect(200)
            .json()
    }
}

#[tokio::test]
async fn all_translated_pages_go_online_together() {
    let (paper, about, home) = Paper::waiting().await;
    let owner = &paper.owner;
    let asked = "/sites/s/languages/es/drafts";
    let waiting = owner.get(asked).await.expect(200).json();
    let state = |id: &str| {
        let mut all = waiting["pages"].as_array().unwrap().iter();
        all.find(|page| page["id"] == id).unwrap()["state"].clone()
    };
    // The button of the front page is still in English.
    assert_eq!(
        (state(&about), state(&home)),
        (json!("done"), json!("missing"))
    );
    assert_eq!(waiting["more"], false);

    let ids = json!([about, home]);
    let told = json!({ "ids": ids });
    let told = owner
        .post("/sites/s/pages/drafts", told)
        .await
        .expect(200)
        .json();
    // Nothing leads to the other languages, and nobody has seen one of them.
    assert_eq!(told["languages"], false, "{told}");
    let alone = owner
        .get(&format!("/pages/{about}/checks"))
        .await
        .expect(200)
        .json();
    assert_eq!(alone["languages"], false);
    let english = owner.get(&format!("/pages/{}/checks", paper.about)).await;
    assert_eq!(english.expect(200).json()["languages"], Value::Null);
    let chosen = told["chosen"].as_array().unwrap();
    assert_eq!(chosen.len(), 2);
    assert!(chosen.iter().all(|page| page["settled"] == false));
    let seen: serde_json::Map<String, Value> = (chosen.iter())
        .map(|page| {
            (
                page["id"].as_str().unwrap().to_owned(),
                page["seen"].clone(),
            )
        })
        .collect();

    // Whoever may only write cannot, and what has changed since then stays.
    let kim = paper.app.person("kim", "contributor").await;
    let all = json!({ "action": "publish", "ids": ids, "seen": seen, "languages": true });
    kim.post("/sites/s/pages/bulk", all.clone())
        .await
        .expect(403);
    let title = json!({ "title": "Quiénes somos" });
    owner
        .patch(&format!("/pages/{about}"), title)
        .await
        .expect(200);
    let before = paper.app.state.rebuild.asked();
    let went = owner
        .post("/sites/s/pages/bulk", all)
        .await
        .expect(200)
        .json();
    paper.app.rebuilt(before).await;
    assert_eq!(
        (&went["done"], &went["failed"]),
        (&json!(1), &json!(1)),
        "{went}"
    );
    assert_eq!(went["results"][0]["error"]["error"], "moved", "{went}");
    assert_eq!(went["results"][1], json!({ "id": home, "ok": true }));
    assert!(paper.there("es/index.html") && !paper.there("es/nosotros/index.html"));
    assert_eq!(paper.look().await["header"]["languages"], true);
    assert!(paper.read("index.html").contains("href=\"/es/\""));

    let left = owner.get(asked).await.expect(200).json();
    assert_eq!(left["pages"].as_array().unwrap().len(), 1, "{left}");
    let told = json!({ "ids": [about, home] });
    let told = owner
        .post("/sites/s/pages/drafts", told)
        .await
        .expect(200)
        .json();
    assert_eq!(told["languages"], Value::Null);
    assert_eq!(told["chosen"][1]["settled"], true);
}

#[tokio::test]
async fn every_page_needs_its_own_approval_and_the_header_too() {
    let (paper, about, home) = Paper::waiting().await;
    let own = json!({ "requireApproval": true });
    paper.owner.put("/sites/s/policy", own).await.expect(200);
    let ids = json!([about, home]);
    let told = json!({ "ids": ids });
    let told = paper.owner.post("/sites/s/pages/drafts", told).await;
    let told = told.expect(200).json();
    assert_eq!(told["languages"], Value::Null, "{told}");
    let review = |page: &Value| page["review"] == true;
    assert!(told["chosen"].as_array().unwrap().iter().all(review));
    let ed = paper.app.person("ed", "editor").await;
    let all = json!({ "action": "publish", "ids": ids });
    let went = ed.post("/sites/s/pages/bulk", all).await.expect(200).json();
    assert_eq!(went["done"], 0, "{went}");
    for result in went["results"].as_array().unwrap() {
        assert_eq!(result["error"]["error"], "approval_required", "{went}");
    }
    // What is offline needs none to be thrown away. What visitors see does.
    let away = json!({ "action": "trash", "ids": [about, paper.about] });
    let went = ed
        .post("/sites/s/pages/bulk", away)
        .await
        .expect(200)
        .json();
    let ok = |at: usize| went["results"][at]["ok"] == true;
    assert!(ok(0) && !ok(1), "{went}");
}

/// A post whose translation forgot the gallery and the button was called
/// translated, and went online without a word.
#[tokio::test]
async fn whoever_publishes_a_translation_hears_which_blocks_it_does_not_have() {
    let paper = Paper::new().await;
    paper.speak(json!(["pt-BR"])).await;
    let picture = |nr: &str| {
        let src = nr.repeat(64);
        format!("<li><figure><img src=\"/media/{src}.jpg\" alt=\"\"></figure></li>")
    };
    let body = format!(
        "<p>On Saturday.</p><ul data-gallery=\"2\">{}{}</ul><p data-button=\"filled\"><a href=\"/\">Come along</a></p>",
        picture("a"),
        picture("b")
    );
    let item = json!({ "data": { "title": "A walk", "body": body }, "slug": "walk" });
    let path = format!("/collections/{}/items", paper.posts);
    let post = paper.owner.post(&path, item).await.expect(201).json();
    let post = format!("/items/{}", post["id"].as_str().unwrap());

    let path = format!("{post}/languages/pt-BR");
    let texts =
        json!({ "title": { "text": "Um passeio" }, "body": { "text": "<p>No sábado.</p>" } });
    let made = paper.owner.post(&path, json!({ "texts": texts })).await;
    let made = made.expect(201).json();
    let own = format!("/items/{}", made["own"]["id"].as_str().unwrap());

    let missing = |checks: &Value| -> Vec<String> {
        let found = checks["findings"].as_array().unwrap().iter();
        let found = found.filter(|f| f["code"] == "translation_lacks");
        let message = |f: &Value| f["message"].as_str().unwrap().to_owned();
        found.map(message).collect()
    };
    let checks = paper.owner.get(&format!("{own}/checks")).await;
    let checks = checks.expect(200).json();
    assert_eq!(
        missing(&checks),
        [
            "Buttons that only the original has: 1.",
            "Galleries that only the original has: 1.",
            "Pictures that only the original has: 2.",
        ]
    );
    assert_eq!(checks["atOnce"], json!(false));
    let found = checks["findings"].as_array().unwrap().iter();
    let beside = found.filter_map(|f| f.get("translation")).next().unwrap();
    let id = post.rsplit('/').next().unwrap();
    assert_eq!(
        *beside,
        json!({ "lang": "pt-BR", "kind": "item", "id": id })
    );
    let list = format!("/sites/s/languages/pt-BR?of={}", paper.posts);
    let state = |list: Value| {
        let rows = list["rows"].as_array().unwrap().iter();
        let row = rows.into_iter().find(|row| row["id"] == *id).unwrap();
        (row["state"].clone(), row["lacking"].clone())
    };
    let rows = paper.owner.get(&list).await.expect(200).json();
    assert_eq!(state(rows), (json!("outdated"), json!(4)));

    // With everything in it, there is nothing to say.
    let whole = body.replace("On Saturday", "No sábado");
    let next =
        json!({ "revision": made["own"]["revision"], "texts": { "body": { "text": whole } } });
    paper.owner.put(&path, next).await.expect(200);
    let checks = paper.owner.get(&format!("{own}/checks")).await;
    assert_eq!(missing(&checks.expect(200).json()), Vec::<String>::new());
    let rows = paper.owner.get(&list).await.expect(200).json();
    assert_eq!(state(rows), (json!("done"), json!(0)));
}

/// The same for a page whose original has a new block.
#[tokio::test]
async fn whoever_publishes_a_translated_page_hears_of_a_new_block() {
    let paper = Paper::translated().await;
    let group = format!("/pages/{}/languages", paper.about);
    let group = paper.owner.get(&group).await.expect(200).json();
    let own = group["languages"][1]["own"]["id"].as_str().unwrap();
    let own = format!("/pages/{own}/checks");
    let codes = |checks: Value| -> Vec<Value> {
        let found = checks["findings"].as_array().unwrap().iter();
        let found = found.filter(|f| f["code"] == "translation_lacks");
        found.map(|f| f["message"].clone()).collect()
    };
    let before = paper.owner.get(&own).await.expect(200).json();
    assert_eq!(codes(before), Vec::<Value>::new());
    let add = json!([{ "op": "insert", "parent": paper.about, "index": 1,
        "node": text("01J0000000000000000000000X", "New") }]);
    let path = format!("/sites/s/pages/{}/changes", paper.about);
    let body = json!({ "keep": true, "patch": add });
    paper.owner.post(&path, body).await.expect(201);
    let after = paper.owner.get(&own).await.expect(200).json();
    let said = json!("Sections and blocks that only the original has: 1.");
    assert_eq!(codes(after.clone()), [said]);
    // Visitors do not see the block now either, and that is no reason to be
    // silent.
    let known = |f: &Value| f["code"] == "translation_lacks" && f["known"] == true;
    assert!(!after["findings"].as_array().unwrap().iter().any(known));
    assert_eq!(after["atOnce"], false);
}
