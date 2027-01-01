//! The live site as the server sees it: addresses, renamed and missing pages,
//! and what people are told after publishing.

use super::*;
use serde_json::Value;

struct Live {
    env: Editor,
    state: crate::http::AppState,
    owner: String,
    f: fixture::Fixture,
    tmp: tempfile::TempDir,
}

struct Answer {
    status: StatusCode,
    location: Option<String>,
    text: String,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap()
    }
}

impl Live {
    async fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let mut cfg = test_config();
        cfg.data_dir = tmp.path().join("data");
        cfg.public_dir = Some(tmp.path().join("public"));
        fs::create_dir_all(&cfg.data_dir).unwrap();
        let pool = pool().await;
        let f = fixture::seed(&pool).await;
        let state = crate::http::AppState::new(&cfg, pool.clone());
        let app = crate::http::app_with_state(state.clone());
        let mut env = editor_env().await;
        env.app = app;
        env.pool = pool;
        let owner = session(&env.pool, Role::Owner).await;
        Self {
            env,
            state,
            owner,
            f,
            tmp,
        }
    }

    fn public(&self) -> PathBuf {
        self.tmp.path().join("public")
    }

    async fn send(&self, method: &str, uri: &str, body: Option<Value>) -> Answer {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "localhost:4848")
            .header(header::ORIGIN, "http://localhost:4848")
            .header(header::CONTENT_TYPE, "application/json")
            .header("x-csrf-token", &self.env.csrf)
            .header(
                header::COOKIE,
                format!("gesso_csrf={}; {}", self.env.csrf, self.owner),
            )
            .body(body.map_or_else(Body::empty, |b| Body::from(b.to_string())))
            .unwrap();
        let res = self.env.app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let location = res
            .headers()
            .get(header::LOCATION)
            .map(|v| v.to_str().unwrap().to_owned());
        let body = axum::body::to_bytes(res.into_body(), 1 << 20)
            .await
            .unwrap();
        Answer {
            status,
            location,
            text: String::from_utf8_lossy(&body).into_owned(),
        }
    }

    async fn get(&self, uri: &str) -> Answer {
        self.send("GET", uri, None).await
    }

    async fn page(&self, id: &str, action: &str) -> Value {
        let uri = format!("/api/editor/pages/{id}/{action}");
        let answer = self.send("POST", &uri, None).await;
        assert_eq!(answer.status, StatusCode::OK, "{action}: {}", answer.text);
        answer.json()
    }

    /// Give a page a new slug and publish it.
    async fn rename(&self, id: &str, slug: &str) {
        sqlx::query("UPDATE pages SET slug = ? WHERE id = ?")
            .bind(slug)
            .bind(id)
            .execute(&self.env.pool)
            .await
            .unwrap();
        self.page(id, "publish").await;
    }

    async fn home_id(&self) -> String {
        sqlx::query_scalar("SELECT id FROM pages WHERE published_slug = ''")
            .fetch_one(&self.env.pool)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn publishing_says_where_the_page_is_live() {
    let live = Live::new().await;
    let uri = format!("/api/editor/sites/{}", live.f.site_id);
    let site = live
        .send("PATCH", &uri, Some(json!({"publicUrl": "www.acme.test"})))
        .await
        .json();
    assert_eq!(site["publicUrl"], "https://www.acme.test");

    let res = live.page(&live.f.about_id, "publish").await;
    assert_eq!(res["staticExport"], "ok");
    assert_eq!(res["error"], Value::Null);
    assert_eq!(res["path"], "/about/");
    assert_eq!(res["url"], "https://www.acme.test/about/");
    assert_eq!(live.get("/about/").await.status, StatusCode::OK);

    // The compressed copies follow after the answer.
    live.state.rebuild.idle().await;
    let status = live.get("/api/editor/publish/status").await.json();
    assert_eq!(status["state"], "ok");
    assert_eq!(status["pages"], 2);
    assert_eq!(status["deploy"], Value::Null);
}

#[tokio::test]
async fn a_failed_update_is_reported_with_its_reason_and_can_be_retried() {
    let live = Live::new().await;
    fs::create_dir_all(live.public()).unwrap();
    fs::write(live.public().join("notes.txt"), "not ours").unwrap();

    let res = live.page(&live.f.about_id, "publish").await;
    assert_eq!(res["staticExport"], "failed");
    let error = res["error"].as_str().unwrap();
    assert!(error.contains("holds something else"), "{res}");
    assert!(
        !error.contains(live.public().to_str().unwrap()),
        "shows a server path: {error}"
    );
    let status = live.get("/api/editor/publish/status").await.json();
    assert_eq!(status["state"], "failed");
    assert_eq!(status["error"], res["error"]);
    assert!(live.public().join("notes.txt").is_file());

    fs::remove_file(live.public().join("notes.txt")).unwrap();
    let retry = live.send("POST", "/api/editor/publish/rebuild", None).await;
    assert_eq!(retry.json()["state"], "ok", "{}", retry.text);
    assert_eq!(live.get("/about/").await.status, StatusCode::OK);
}

#[cfg(unix)]
#[tokio::test]
async fn a_folder_the_server_may_not_write_to_is_named_as_the_reason() {
    use std::os::unix::fs::PermissionsExt;
    let live = Live::new().await;
    live.page(&live.f.about_id, "publish").await;
    let parent = live.public().parent().unwrap().to_path_buf();
    let mode = |m| fs::set_permissions(&parent, fs::Permissions::from_mode(m)).unwrap();
    mode(0o555);
    if fs::write(parent.join("probe"), "").is_ok() {
        mode(0o755);
        return; // root ignores the permission
    }
    let res = live.page(&live.f.about_id, "publish").await;
    let page = live.get("/about/").await.status;
    mode(0o755);
    assert_eq!(res["staticExport"], "failed", "{res}");
    assert_eq!(
        res["error"],
        "The server is not allowed to write to the folder of the published site."
    );
    assert_eq!(page, StatusCode::OK, "the previous version keeps serving");
}

/// The first pages of a large change are online and the others cannot be
/// written. The status says so, and the rest follows without anybody asking.
#[cfg(unix)]
#[tokio::test]
async fn what_failed_after_the_first_pages_is_tried_again() {
    use std::os::unix::fs::PermissionsExt;
    let live = Live::new().await;
    live.page(&live.f.about_id, "publish").await;
    for n in 0..20 {
        let new = json!({ "title": format!("Page {n}"), "slug": format!("p-{n}") });
        let new = live.send("POST", "/api/editor/pages", Some(new)).await;
        live.page(new.json()["id"].as_str().unwrap(), "publish")
            .await;
    }
    let mode = |m| {
        for n in 0..20 {
            let folder = live.public().join(format!("p-{n}"));
            fs::set_permissions(&folder, fs::Permissions::from_mode(m)).unwrap();
        }
    };
    let status = async || live.get("/api/editor/publish/status").await.json();
    let until = async |state: &str| {
        for _ in 0..200 {
            let now = status().await;
            if now["state"] == state {
                return now;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("never {state}: {}", status().await);
    };
    mode(0o555);
    if fs::write(live.public().join("p-1/probe"), "").is_ok() {
        mode(0o755);
        return; // root ignores the permission
    }
    let look = format!("/api/editor/sites/{}/appearance", live.f.site_id);
    let mut next = live.get(&look).await.json();
    next["links"] = json!([{ "label": "Our story", "href": "/about" }]);
    let saved = live.send("PUT", &look, Some(next)).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text);
    let failed = until("failed").await;
    let again = until("failed").await;
    mode(0o755);
    let hint = failed["hint"].as_str().unwrap_or_default();
    assert!(hint.contains("Some pages are new already"), "{failed}");
    assert!(hint.contains("tries again by itself"), "{failed}");
    assert!(failed["failedSince"].is_i64(), "{failed}");
    assert_eq!(again["failedSince"], failed["failedSince"]);
    let ok = until("ok").await;
    assert_eq!(ok["hint"], Value::Null);
    assert_eq!(ok["failedSince"], Value::Null);
    for n in 0..20 {
        let page = live.get(&format!("/p-{n}/")).await.text;
        assert!(page.contains("Our story"), "{n}");
    }
}

#[tokio::test]
async fn a_host_without_the_latest_changes_is_named() {
    let live = Live::new().await;
    let pool = &live.env.pool;
    let host = gesso_db::deploy::Upsert {
        kind: "webhook",
        config: r#"{"url":"https://hooks.example/build"}"#,
        nonce: None,
        ciphertext: None,
        hint: None,
        auto_deploy: false,
        actor: None,
        ip: None,
    };
    gesso_db::deploy::upsert(pool, gesso_db::sessions::Asked::Here, host)
        .await
        .unwrap();
    live.page(&live.f.about_id, "publish").await;
    let deploy = || async {
        let status = live.get("/api/editor/publish/status").await.json();
        status["deploy"]["state"].clone()
    };
    assert_eq!(deploy().await, Value::Null, "never deployed");

    gesso_db::deploy::record_result(pool, "webhook", "success", None)
        .await
        .unwrap();
    live.page(&live.f.about_id, "publish").await;
    assert_eq!(deploy().await, "success", "nothing changed");
    live.page(&live.f.about_id, "unpublish").await;
    assert_eq!(deploy().await, "outdated");
}

#[tokio::test]
async fn a_renamed_page_redirects_from_its_old_address() {
    let live = Live::new().await;
    live.page(&live.f.about_id, "publish").await;
    live.rename(&live.f.about_id, "team").await;
    live.rename(&live.f.about_id, "people").await;
    for (from, to) in [
        ("/about", "/people/"),
        ("/about/", "/people/"),
        ("/team?utm=1", "/people/?utm=1"),
    ] {
        let res = live.get(from).await;
        assert_eq!(res.status, StatusCode::MOVED_PERMANENTLY, "{from}");
        assert_eq!(res.location.as_deref(), Some(to), "{from}");
    }
    assert_eq!(live.get("/people/").await.status, StatusCode::OK);
    // A compressed copy left over from the old page is not sent instead.
    let old = live.state.public_dir.join("about/index.html");
    assert!(old.is_file(), "for hosts that know no redirects");
    std::fs::write(old.with_extension("html.br"), "old page").unwrap();
    let req = Request::get("/about/")
        .header(header::ACCEPT_ENCODING, "br")
        .body(Body::empty())
        .unwrap();
    let res = live.env.app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::MOVED_PERMANENTLY);
    assert!(!res.headers().contains_key(header::CONTENT_ENCODING));

    // Renamed back: the first name works again and nothing loops.
    live.rename(&live.f.about_id, "about").await;
    assert_eq!(live.get("/about/").await.status, StatusCode::OK);
    for old in ["/team/", "/people/"] {
        assert_eq!(live.get(old).await.location.as_deref(), Some("/about/"));
    }
}

#[tokio::test]
async fn pages_below_other_pages_are_served_and_moved() {
    let live = Live::new().await;
    live.rename(&live.f.about_id, "company/about").await;
    for path in ["/company/about/", "/company/about"] {
        let page = live.get(path).await;
        assert_eq!(page.status, StatusCode::OK, "{path}");
        assert!(page.text.contains("draft text"), "{}", page.text);
    }
    assert_eq!(live.get("/company/").await.status, StatusCode::NOT_FOUND);
    let map = live.get("/sitemap.xml").await.text;
    assert!(
        map.contains("<loc>https://acme.test/company/about/</loc>"),
        "{map}"
    );

    live.rename(&live.f.about_id, "team").await;
    let moved = live.get("/company/about").await;
    assert_eq!(moved.status, StatusCode::MOVED_PERMANENTLY);
    assert_eq!(moved.location.as_deref(), Some("/team/"));
    // The old name can be a folder now.
    live.rename(&live.f.about_id, "team/people").await;
    assert_eq!(live.get("/team/people/").await.status, StatusCode::OK);
    assert_eq!(
        live.get("/team/").await.location.as_deref(),
        Some("/team/people/")
    );
}

#[tokio::test]
async fn addresses_of_the_site_before_lead_to_the_new_pages() {
    let live = Live::new().await;
    let new = json!({ "title": "Story", "slug": "our/story", "site_id": live.f.site_id });
    let made = live.send("POST", "/api/editor/pages", Some(new)).await;
    let made = made.json();
    let id = made["id"].as_str().unwrap();
    let uri = format!("/api/editor/pages/{id}/seo");
    let mut seo = live.get(&uri).await.json();
    let old = [
        "/2019/03/My_Post.html",
        "?page_id=12",
        "/index.php?id=7",
        "/caf%C3%A9/",
        "/About-Us",
    ];
    let edit = |seo: &Value| json!({ "revision": seo["revision"], "metadata": seo["metadata"] });
    seo["metadata"]["redirects"] = json!(old);
    let saved = live.send("PUT", &uri, Some(edit(&seo))).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text);
    live.page(id, "publish").await;
    for (from, to) in [
        ("/2019/03/My_Post.html", "/our/story/"),
        ("/2019/03/my_post.html", "/our/story/"),
        ("/?page_id=12", "/our/story/"),
        ("/index.php?id=7", "/our/story/"),
        ("/caf%C3%A9", "/our/story/"),
        ("/about-us/?utm=1", "/our/story/?utm=1"),
    ] {
        let res = live.get(from).await;
        assert_eq!(res.status, StatusCode::MOVED_PERMANENTLY, "{from}");
        assert_eq!(res.location.as_deref(), Some(to), "{from}");
    }
    assert_eq!(live.get("/").await.status, StatusCode::OK);
    assert_eq!(
        live.get("/index.php?id=8").await.status,
        StatusCode::NOT_FOUND
    );

    // A live page, the media folder and the editor are never hidden.
    let mut seo = live.get(&uri).await.json();
    for (bad, says) in [
        ("/", "home page"),
        ("/media/2019/a.jpg", "reserved"),
        ("/editor/", "reserved"),
        ("/a/../b", "not a valid address"),
        ("/robots.txt", "a file of the site"),
    ] {
        seo["metadata"]["redirects"] = json!([bad]);
        let refused = live.send("PUT", &uri, Some(edit(&seo))).await;
        assert!(refused.status.is_client_error(), "{bad}: {}", refused.text);
        let body = refused.json();
        assert_eq!(body["field"], "redirects", "{bad}");
        let message = body["message"].as_str().unwrap();
        assert!(message.contains(says), "{bad}: {message}");
    }
}

#[tokio::test]
async fn unpublishing_or_trashing_the_home_page_keeps_the_site_up() {
    let live = Live::new().await;
    let home = live.home_id().await;
    let published = live.page(&live.f.about_id, "publish").await;
    let front = live.get(&format!("/api/editor/pages/{home}")).await.json()["name"].clone();
    for (id, mut answer) in [
        (
            &home,
            json!({"path": "/", "url": "https://acme.test/", "home": true,
                "pages": [{"id": live.f.about_id, "title": published["title"], "slug": "about"}]}),
        ),
        (
            &live.f.about_id,
            json!({"path": "/about/", "url": "https://acme.test/about/", "home": false, "pages": []}),
        ),
        (
            &live.f.draft_page_id,
            json!({"path": null, "url": null, "home": false, "pages": []}),
        ),
    ] {
        answer["front"] = front.clone();
        answer["live"] = json!(2);
        answer["plan"] = Value::Null;
        // Nobody has come by the public name yet.
        answer["open"] = answer["path"].clone();
        let uri = format!("/api/editor/pages/{id}/live");
        assert_eq!(live.get(&uri).await.json(), answer);
    }
    for remove in ["unpublish", "trash"] {
        if remove == "trash" {
            live.page(&home, "publish").await;
            assert!(live.get("/").await.text.contains("Make something quiet."));
            let uri = format!("/api/editor/pages/{home}");
            let res = live.send("DELETE", &uri, None).await;
            assert_eq!(res.status, StatusCode::NO_CONTENT);
        } else {
            live.page(&home, "unpublish").await;
        }
        assert_eq!(live.get("/about/").await.status, StatusCode::OK);
        let uri = format!("/api/editor/pages/{}/live", live.f.about_id);
        let now = live.get(&uri).await.json();
        assert_eq!((&now["front"], &now["live"]), (&Value::Null, &json!(1)));
        let front = live.get("/").await;
        assert_eq!(front.status, StatusCode::OK, "{remove}");
        assert!(front.text.contains("href=\"/about/\""), "{}", front.text);
        assert!(!front.text.contains("Make something quiet."));
    }
}

#[tokio::test]
async fn another_page_becomes_the_home_page() {
    let live = Live::new().await;
    let home = live.home_id().await;
    let uri = format!("/api/editor/pages/{}/home", live.f.draft_page_id);
    let refused = live.send("POST", &uri, None).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{}", refused.text);

    let res = live.page(&live.f.about_id, "home").await;
    assert_eq!(res["staticExport"], "ok");
    let front = live.get("/").await;
    assert!(front.text.contains("About us"));
    assert!(!front.text.contains(SECRET), "drafts are not published");
    assert_eq!(live.get("/about/").await.location.as_deref(), Some("/"));
    assert!(live
        .get("/home/")
        .await
        .text
        .contains("Make something quiet."));
    live.page(&home, "unpublish").await;
    assert_eq!(live.get("/home/").await.status, StatusCode::NOT_FOUND);
    assert!(live.get("/").await.text.contains("About us"));
}

#[tokio::test]
async fn new_alt_text_reaches_the_live_images_that_have_none_of_their_own() {
    let live = Live::new().await;
    let hash = "c".repeat(64);
    media(&live.env.pool, &live.state.media_dir, &hash, "Old words").await;
    let tree = json!({ "id": "root", "kind": "page", "children": [
        { "id": "i", "kind": "image", "style": { "src": format!("/media/{hash}.jpg") } }
    ] });
    let page = fixture::page(&live.env.pool, &live.f.site_id, "photo", "Photo", tree).await;
    let uri = format!("/api/editor/media/{hash}");
    let set = |alt: &str| Some(json!({ "alt": alt }));

    // Nobody sees the image yet, so anyone who may edit can describe it.
    let contributor = session(&live.env.pool, Role::Contributor).await;
    let mut other = Live {
        owner: contributor,
        ..Live::new().await
    };
    other.env.app = live.env.app.clone();
    let res = other.send("PATCH", &uri, set("A draft")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text);
    live.page(&page, "publish").await;
    assert!(live.get("/photo/").await.text.contains("alt=\"A draft\""));

    let res = other.send("PATCH", &uri, set("Not allowed")).await;
    assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text);
    assert_eq!(res.json()["error"], "approval_required");
    assert!(live.get("/photo/").await.text.contains("alt=\"A draft\""));
    let res = live.send("PATCH", &uri, set(" A quiet room ")).await;
    assert_eq!(res.json()["alt"], "A quiet room");
    let page = live.get("/photo/").await.text;
    assert!(page.contains("alt=\"A quiet room\""), "{page}");

    let res = live.send("PATCH", &uri, set(&"x".repeat(301))).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json()["field"], "alt");
    let missing = format!("/api/editor/media/{}", "d".repeat(64));
    let res = live.send("PATCH", &missing, set("x")).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let detail: String = sqlx::query_scalar(
        "SELECT detail FROM audit_log WHERE event = 'media.update' ORDER BY id DESC LIMIT 1",
    )
    .fetch_one(&live.env.pool)
    .await
    .unwrap();
    assert!(
        detail.ends_with("alt text from \"A draft\" to \"A quiet room\""),
        "{detail}"
    );
}

#[tokio::test]
async fn a_site_without_an_address_never_mentions_localhost() {
    let live = Live::new().await;
    sqlx::query("UPDATE sites SET domain = 'localhost'")
        .execute(&live.env.pool)
        .await
        .unwrap();
    let res = live.page(&live.f.about_id, "publish").await;
    assert_eq!(res["staticExport"], "ok");
    assert_eq!(res["url"], Value::Null);
    for file in files(&live.public()) {
        let text = fs::read_to_string(live.public().join(&file)).unwrap();
        assert!(!text.contains("localhost"), "{file}: {text}");
    }
    assert!(!live.public().join("sitemap.xml").exists());

    let uri = format!("/api/editor/sites/{}", live.f.site_id);
    let sites = live.get("/api/editor/sites").await.json();
    assert_eq!(sites["sites"][0]["effectiveUrl"], Value::Null);
    for (body, field) in [
        (json!({"publicUrl": "http://localhost:4848"}), "publicUrl"),
        (json!({"publicUrl": "https://a.test/blog"}), "publicUrl"),
        (json!({"lang": "not a language"}), "lang"),
    ] {
        let res = live.send("PATCH", &uri, Some(body)).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{}", res.text);
        assert!(res.text.contains(field), "{}", res.text);
    }
    let set = json!({"publicUrl": "https://acme.test/", "lang": "pt-BR"});
    let res = live.send("PATCH", &uri, Some(set)).await;
    assert_eq!(res.json()["effectiveUrl"], "https://acme.test");
    let about = live.get("/about/").await.text;
    assert!(about.contains("<link rel=\"canonical\" href=\"https://acme.test/about/\">"));
    assert!(about.contains("<html lang=\"pt-BR\">"), "{about}");
    let sitemap = live.get("/sitemap.xml").await.text;
    assert!(sitemap.contains("https://acme.test/about/"));

    let res = live
        .send("PATCH", &uri, Some(json!({"publicUrl": ""})))
        .await;
    assert_eq!(res.json()["publicUrl"], Value::Null);
    assert!(!live.get("/about/").await.text.contains("canonical"));
}

#[tokio::test]
async fn a_search_file_is_published_only_when_the_owner_asks_for_it() {
    let live = Live::new().await;
    let uri = format!("/api/editor/sites/{}", live.f.site_id);
    live.page(&live.f.about_id, "publish").await;
    let sites = live.get("/api/editor/sites").await.json();
    assert_eq!(sites["sites"][0]["search"], false);
    assert!(!live.public().join("search.json").exists());

    let res = live
        .send("PATCH", &uri, Some(json!({"search": true})))
        .await;
    assert_eq!(res.json()["search"], true, "{}", res.text);
    let file = live.get("/search.json").await;
    assert_eq!(file.status, StatusCode::OK);
    assert!(file.text.contains("/about/"), "{}", file.text);
    let logged = "SELECT detail FROM audit_log WHERE event = 'site.settings'
         ORDER BY id DESC LIMIT 1";
    let detail: String = sqlx::query_scalar(logged)
        .fetch_one(&live.env.pool)
        .await
        .unwrap();
    assert!(detail.contains("search file"), "{detail}");

    // Other settings leave it alone.
    let res = live.send("PATCH", &uri, Some(json!({"lang": "de"}))).await;
    assert_eq!(res.json()["search"], true);
    let res = live
        .send("PATCH", &uri, Some(json!({"search": false})))
        .await;
    assert_eq!(res.json()["search"], false);
    assert!(!live.public().join("search.json").exists());
}

#[tokio::test]
async fn only_the_owner_changes_site_settings() {
    let mut live = Live::new().await;
    live.owner = session(&live.env.pool, Role::Editor).await;
    let uri = format!("/api/editor/sites/{}", live.f.site_id);
    let body = json!({"publicUrl": "https://other.test"});
    let res = live.send("PATCH", &uri, Some(body)).await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn starting_the_server_clears_leftovers_and_updates_the_site() {
    let live = Live::new().await;
    let stale = live.tmp.path().join(".public.gesso-new-0123456789abcdef");
    fs::create_dir_all(stale.join("about")).unwrap();
    fs::write(stale.join("about/index.html"), "half").unwrap();
    let other = live.tmp.path().join(".public.gesso-new-mine");
    fs::create_dir(&other).unwrap();
    // The server died between moving the old site away and the new one in.
    let old = live.tmp.path().join(".public.gesso-old-0123456789abcdef");
    fs::create_dir(&old).unwrap();
    fs::write(old.join(out_dir::MANIFEST), "{\"version\":1,\"files\":[]}").unwrap();

    managed::check_folder(&live.state.config).unwrap();
    assert!(!stale.exists() && !old.exists());
    assert!(other.exists(), "only our own folders are removed");
    assert!(live.public().join(out_dir::MANIFEST).is_file());
    start(&live.state).await;
    // Before the first visitor, not at some point after.
    assert!(live.public().join("about/index.html").is_file());
}

#[tokio::test]
async fn many_requests_share_few_rebuilds() {
    let live = Live::new().await;
    let all: Vec<_> = (0..40)
        .map(|_| {
            let state = live.state.clone();
            tokio::spawn(async move { owe(&state).pay().await })
        })
        .collect();
    for done in all {
        assert_eq!(done.await.unwrap(), "ok");
    }
    assert!(live.get("/about/").await.text.contains("About us"));
}

/// Write a stream to a file, leaving holes for zeros.
async fn save_sparse(body: Body, path: &Path) -> (u64, usize) {
    use std::io::{Seek, SeekFrom, Write};
    let mut file = fs::File::create(path).unwrap();
    let mut body = body.into_data_stream();
    let (mut total, mut largest) = (0, 0);
    while let Some(chunk) = tokio_stream::StreamExt::next(&mut body).await {
        let chunk = chunk.unwrap();
        largest = largest.max(chunk.len());
        total += chunk.len() as u64;
        if chunk.iter().all(|b| *b == 0) {
            file.seek(SeekFrom::Current(chunk.len() as i64)).unwrap();
        } else {
            file.write_all(&chunk).unwrap();
        }
    }
    file.set_len(total).unwrap();
    (total, largest)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_large_site_downloads_as_a_stream() {
    let live = Live::new().await;
    live.page(&live.f.about_id, "publish").await;
    // Far above the old limits of 50 MB in all and 10 MB per file.
    fs::create_dir_all(live.public().join("media")).unwrap();
    for n in 0..11 {
        let path = live.public().join(format!("media/{n}.jpg"));
        fs::File::create(path).unwrap().set_len(20_000_000).unwrap();
    }
    let download = async || {
        let req = Request::get("/api/editor/export.zip")
            .header(header::COOKIE, &live.owner)
            .body(Body::empty())
            .unwrap();
        live.env.app.clone().oneshot(req).await.unwrap()
    };
    let res = download().await;
    assert_eq!(res.status(), StatusCode::OK);
    let second = download().await.status();
    assert_eq!(second, StatusCode::TOO_MANY_REQUESTS, "one at a time");
    // Publishing goes on while someone is downloading.
    published::unpublish_page(&live.env.pool, &live.f.about_id)
        .await
        .unwrap();
    assert_eq!(owe(&live.state).pay().await, "ok");
    assert!(!live.public().join("about").exists());

    let path = live.tmp.path().join("site.zip");
    let (total, largest) = save_sparse(res.into_body(), &path).await;
    let next = download().await;
    assert_eq!(next.status(), StatusCode::OK, "the first one is finished");
    assert!(total > 220_000_000, "{total}");
    assert!(
        largest < 1_000_000,
        "sent in pieces, not at once: {largest}"
    );
    let mut zip = zip::ZipArchive::new(fs::File::open(&path).unwrap()).unwrap();
    let names: Vec<String> = zip.file_names().map(|n| n.unwrap().into_owned()).collect();
    assert!(names.contains(&"about/index.html".to_owned()), "{names:?}");
    assert!(!names.iter().any(|n| n.contains("gesso")), "{names:?}");
    let mut image = zip.by_name("media/7.jpg").unwrap();
    assert_eq!(image.size(), 20_000_000);
    let read = std::io::copy(&mut image, &mut std::io::sink()).unwrap();
    assert_eq!(read, 20_000_000, "checksum verified while reading");
}
