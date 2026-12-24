//! The public site beside the addresses of this module, on one name and on two.

use super::*;

/// The editor has another name than the site, as behind a proxy.
const EDITOR: &str = "cms.studio.test";
const PUBLIC: &str = "www.studio.test";

async fn split(paths: &[&str]) -> App {
    let app = App::with(|config| config.origin = format!("https://{EDITOR}")).await;
    publish(&app, paths);
    app
}

/// Pages as a publish leaves them: a folder with `index.html`.
fn publish(app: &App, paths: &[&str]) {
    for path in ["", "404"].iter().chain(paths) {
        let folder = app.state.public_dir.join(path);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("index.html"), format!("page /{path}")).unwrap();
    }
}

async fn ask(app: &App, method: Method, host: &str, path: &str, accept: &str) -> Reply {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, host)
        .header(header::ACCEPT, accept)
        .body(Body::empty())
        .unwrap();
    app.send(request).await
}

const BROWSER: &str = "text/html,application/xhtml+xml,*/*;q=0.8";
const PAGES: [&str; 7] = [
    "mcp",
    "mcp/more",
    "oauth",
    "oauth/how-it-works",
    "oauth/authorize",
    "oauth/token",
    "oauth/revoke",
];

#[tokio::test]
async fn every_page_is_reached_at_the_name_of_the_site() {
    let app = split(&PAGES).await;
    for path in PAGES {
        for address in [format!("/{path}"), format!("/{path}/")] {
            let reply = ask(&app, Method::GET, PUBLIC, &address, BROWSER).await;
            assert_eq!(reply.expect(200).text, format!("page /{path}"), "{address}");
        }
    }
    // What apps call stays with the name of the editor.
    for path in ["/mcp", "/oauth/token", "/oauth/revoke"] {
        ask(&app, Method::POST, PUBLIC, path, "*/*")
            .await
            .expect(421);
    }
    let about = "/.well-known/oauth-protected-resource/mcp";
    ask(&app, Method::GET, PUBLIC, about, "*/*")
        .await
        .expect(421);
    ask(&app, Method::GET, EDITOR, about, "*/*")
        .await
        .expect(200);
}

#[tokio::test]
async fn a_site_on_the_name_of_the_editor_keeps_its_pages_too() {
    let app = split(&PAGES).await;
    for path in PAGES {
        let address = format!("/{path}/");
        let reply = ask(&app, Method::GET, EDITOR, &address, BROWSER).await;
        assert_eq!(reply.expect(200).text, format!("page /{path}"), "{address}");
    }
    let page = ask(&app, Method::GET, EDITOR, "/mcp", BROWSER).await;
    assert_eq!(page.expect(200).text, "page /mcp");
    // An app of the generation before asks for a stream this way.
    for accept in ["text/event-stream", "application/json, text/event-stream"] {
        let reply = ask(&app, Method::GET, EDITOR, "/mcp", accept).await;
        let reply = reply.expect(405);
        assert_eq!(reply.headers[header::ALLOW], "POST");
        assert_eq!(reply.text, "");
    }
    let to = ask(&app, Method::GET, EDITOR, "/oauth/authorize", BROWSER).await;
    to.expect(303);
}

#[tokio::test]
async fn without_such_a_page_only_post_is_open() {
    let app = split(&[]).await;
    for path in ["/mcp", "/oauth/token", "/oauth/revoke"] {
        for method in [Method::GET, Method::HEAD] {
            let reply = ask(&app, method, EDITOR, path, BROWSER).await.expect(405);
            assert_eq!(reply.headers[header::ALLOW], "POST");
        }
        ask(&app, Method::GET, PUBLIC, path, BROWSER)
            .await
            .expect(404);
    }
}

#[tokio::test]
async fn pages_and_collections_may_have_these_names() {
    let app = App::new().await;
    let owner = app.person("Olga", "owner").await;
    for slug in ["mcp", "oauth", "oauth/token"] {
        let page = json!({ "title": slug, "slug": slug });
        owner.post("/pages", page).await.expect(201);
    }
    let posts = json!({ "name": "Posts", "route": "oauth/posts" });
    let made = owner.post("/sites/s/collections", posts).await.expect(201);
    assert_eq!(made.json()["route"], "oauth/posts");
}
