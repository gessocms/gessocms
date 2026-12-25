use super::api::{is_missing, Api};
use super::content::{self, ContentCommand};
use super::media::{self, MediaCommand};
use super::schema::{self, SchemaCommand};
use super::types::{self, TypesArgs};
use super::Site;
use crate::config::Secret;
use crate::testkit::App;
use serde_json::{json, Value};

/// A site that answers on a port, and the commands with a key for it.
struct Here {
    app: App,
    site: Site,
    api: Api,
    folder: tempfile::TempDir,
}

async fn here() -> Here {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let scopes = [
        "content:read",
        "content:write",
        "content:publish",
        "media:read",
        "media:write",
        "schema:read",
        "schema:write",
    ];
    let body = json!({ "name": "Laptop", "scopes": scopes });
    let made = owner.post("/api-keys", body).await.expect(201).json();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/editor/", listener.local_addr().unwrap());
    let router = crate::http::app_for_test(app.state.clone());
    tokio::spawn(async move { axum::serve(listener, router).await });
    let site = Site {
        url,
        key: Some(Secret::new(made["key"].as_str().unwrap())),
    };
    Here {
        api: Api::new(&site).unwrap(),
        app,
        site,
        folder: tempfile::tempdir().unwrap(),
    }
}

impl Here {
    fn file(&self, name: &str, value: &Value) -> String {
        let path = self.folder.path().join(name);
        std::fs::write(&path, value.to_string()).unwrap();
        path.to_str().unwrap().to_owned()
    }

    async fn push(&self, file: &str, delete: bool, yes: bool) -> Result<String, String> {
        let command = SchemaCommand::Push {
            file: file.to_owned(),
            yes,
            check: false,
            delete,
            accept_loss: false,
        };
        let done = schema::run(&self.api, command, &|_| false).await;
        done.map_err(|err| err.to_string())
    }

    async fn get(&self, path: &str) -> Value {
        let command = ContentCommand::Get {
            path: path.to_owned(),
        };
        serde_json::from_str(&content::run(&self.api, command).await.unwrap()).unwrap()
    }

    async fn set(&self, path: &str, file: String, publish: bool) -> Result<String, String> {
        let command = ContentCommand::Set {
            path: path.to_owned(),
            file,
            publish,
        };
        let done = content::run(&self.api, command).await;
        done.map_err(|err| err.to_string())
    }
}

#[tokio::test]
async fn a_schema_goes_from_a_file_to_a_site_and_back() {
    let here = here().await;
    let schema = json!({ "version": 1, "collections": [
        { "slug": "makers", "name": "Makers", "titleField": "title", "fields": [
            { "key": "title", "name": "Name", "type": "text", "required": true },
            { "key": "best", "name": "Best", "type": "ref", "options": { "collection": "things" } },
        ] },
        { "slug": "things", "name": "Things", "route": "things", "titleField": "title", "settings": { "feed": true, "feedFull": false, "publicApi": true, "seo": {} }, "fields": [
            { "key": "price", "name": "Price", "type": "number" },
            { "key": "title", "name": "Title", "type": "text", "required": true },
        ] },
    ] });
    let file = here.file("schema.json", &schema);
    // Nobody said yes.
    let no = here.push(&file, false, false).await.unwrap_err();
    assert!(no.contains("Nothing was changed"));
    assert!(schema::all(&here.api).await.unwrap().is_empty());
    let done = here.push(&file, false, true).await.unwrap();
    assert!(done.contains("changes made"), "{done}");
    let again = here.push(&file, true, true).await.unwrap();
    assert_eq!(again, "The site is as in the file.\n");

    let command = SchemaCommand::Pull {
        file: "-".to_owned(),
    };
    let pulled = schema::run(&here.api, command, &|_| false).await.unwrap();
    let pulled: Value = serde_json::from_str(&pulled).unwrap();
    let of = |schema: &Value, slug: &str| {
        let all = schema["collections"].as_array().unwrap();
        all.iter().find(|one| one["slug"] == slug).unwrap()["fields"].clone()
    };
    assert_eq!(of(&pulled, "things"), of(&schema, "things"));
    assert_eq!(of(&pulled, "makers"), of(&schema, "makers"));

    let args = TypesArgs {
        site: here.site.clone(),
        out: Some(here.folder.path().join("content.ts")),
    };
    assert!(types::run(&here.api, &args)
        .await
        .unwrap()
        .ends_with("written\n"));
    assert!(types::run(&here.api, &args)
        .await
        .unwrap()
        .ends_with("is up to date\n"));
    let types = std::fs::read_to_string(args.out.unwrap()).unwrap();
    assert!(types.contains("links: { best: \"things\"; }"), "{types}");

    let fewer = here.file("fewer.json", &json!({ "version": 1, "collections": [] }));
    here.push(&fewer, true, true).await.unwrap();
    assert!(schema::all(&here.api).await.unwrap().is_empty());
}

#[tokio::test]
async fn content_is_read_written_and_published() {
    let here = here().await;
    let schema = json!({ "version": 1, "collections": [
        { "slug": "posts", "name": "Posts", "route": "blog", "titleField": "title", "fields": [
            { "key": "title", "name": "Title", "type": "text", "required": true },
            { "key": "price", "name": "Price", "type": "number" },
        ] },
    ] });
    let schema = here.file("schema.json", &schema);
    here.push(&schema, false, true).await.unwrap();
    let first = here.file("first.json", &json!({ "title": "First", "price": 3 }));
    let said = here.set("posts/first", first, true).await.unwrap();
    assert_eq!(
        said,
        "posts/first: online at https://studio.test/blog/first/\n"
    );

    // What was read can be changed and written back, once.
    let mut read = here.get("posts/first").await;
    read["data"]["price"] = json!(4);
    let file = here.file("again.json", &read);
    here.set("posts/first", file.clone(), false).await.unwrap();
    let late = here.set("posts/first", file, false).await.unwrap_err();
    assert!(late.contains("changed since"), "{late}");
    assert_eq!(here.get("posts/first").await["data"]["price"], 4);

    let list = |filter: &str, json| ContentCommand::Ls {
        what: "posts".to_owned(),
        state: None,
        filter: vec![filter.to_owned()],
        sort: Some("-price".to_owned()),
        query: None,
        limit: 150,
        json,
    };
    let shown = content::run(&here.api, list("price[gte]=4", false))
        .await
        .unwrap();
    assert_eq!(shown, "first  changed  First\n");
    let shown = content::run(&here.api, list("price=5", true))
        .await
        .unwrap();
    assert_eq!(shown, "");

    let page = json!({ "title": "Setup", "seo": { "description": "How" }, "content": {
        "kind": "page", "children": [{ "kind": "heading", "props": { "text": "Hello", "level": 1 } }],
    } });
    let page = here.file("page.json", &page);
    here.set("pages/docs/setup", page, false).await.unwrap();
    let page = here.get("pages/docs/setup").await;
    assert_eq!(page["seo"]["description"], "How");
    assert_eq!(page["content"]["children"][0]["props"]["text"], "Hello");
    // Written back as it is, nothing changes.
    let file = here.file("same.json", &page);
    here.set("pages/docs/setup", file, false).await.unwrap();
    assert_eq!(
        here.get("pages/docs/setup").await["revision"],
        page["revision"]
    );
    let command = ContentCommand::Publish {
        path: vec!["posts/first".to_owned(), "pages/docs/setup".to_owned()],
    };
    let said = content::run(&here.api, command).await.unwrap();
    assert!(said.contains("pages/docs/setup: online at https://studio.test/docs/setup/"));
    assert_eq!(here.app.events("page.publish").await.len(), 1);

    let gone = here.api.get(&["pages", "nothing"]).await.err().unwrap();
    assert!(is_missing(gone.as_ref()));
}

#[tokio::test]
async fn files_are_uploaded_once() {
    let here = here().await;
    let path = here.folder.path().join("sun \"1\".png");
    let shade = image::RgbImage::from_pixel(8, 8, image::Rgb([9; 3]));
    shade.save(&path).unwrap();
    let command = MediaCommand::Upload {
        file: vec![path],
        alt: Some("A sun".to_owned()),
    };
    let once = media::run(&here.api, command.clone()).await.unwrap();
    assert!(once.trim_end().ends_with(".png"), "{once}");
    assert_eq!(media::run(&here.api, command).await.unwrap(), once);
}

#[tokio::test]
async fn a_key_is_needed_and_has_to_work() {
    let mut site = here().await.site;
    let wrong = Site {
        key: Some(Secret::new(
            "gso_0000000000000000000000000000000000000000000",
        )),
        ..site.clone()
    };
    let refused = Api::new(&wrong)
        .unwrap()
        .get(&["pages"])
        .await
        .err()
        .unwrap();
    let said = refused.to_string();
    assert!(said.contains("key"), "{said}");
    site.key = None;
    assert!(Api::new(&site)
        .err()
        .unwrap()
        .to_string()
        .contains("GESSO_KEY"));
}
