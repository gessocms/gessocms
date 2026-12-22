//! Two people, one browser: tabs share the sign-in, but not the work.

use crate::testkit::App;
use axum::http::Method;
use serde_json::{json, Value};

#[tokio::test]
async fn nothing_from_a_tab_of_somebody_else_is_saved() {
    let app = App::new().await;
    let ana = app.person("ana", "owner").await;
    let bo = app.person("bo", "owner").await;
    let page = app.page("about").await;
    let seo = format!("/pages/{page}/seo");
    let form = json!({ "title": "Contact", "fields": [
        { "label": "Name", "kind": "text", "required": true },
    ] });
    let collection = json!({ "name": "News", "slug": "news" });
    let policy = json!({ "requireApproval": true });
    // Bo signed in in another tab. This tab still shows what Ana typed.
    for (method, path, body) in [
        (Method::POST, "/pages".into(), json!({ "title": "New" })),
        (
            Method::PATCH,
            format!("/pages/{page}"),
            json!({ "title": "X" }),
        ),
        (Method::DELETE, format!("/pages/{page}"), Value::Null),
        (Method::PUT, seo.clone(), json!({ "revision": "0" })),
        (Method::POST, "/sites/s/forms".into(), form.clone()),
        (Method::POST, "/sites/s/collections".into(), collection),
        (Method::PUT, "/sites/s/policy".into(), policy),
        (
            Method::POST,
            "/api/auth/account".into(),
            json!({ "name": "Ana" }),
        ),
        (
            Method::POST,
            "/api/auth/invites".into(),
            json!({ "role": "editor" }),
        ),
        (Method::POST, "/api/auth/two-factor/begin".into(), json!({})),
    ] {
        let from_ana = [("x-gesso-user", ana.id.as_str())];
        let refused = bo.call_with(method.clone(), &path, body, &from_ana).await;
        assert_eq!(refused.status, 409, "{method} {path}: {}", refused.text);
        assert_eq!(refused.json()["error"], "other_account", "{path}");
    }
    let own = [("x-gesso-user", bo.id.as_str())];
    let forms = "/sites/s/forms";
    let made = bo.call_with(Method::POST, forms, form.clone(), &own).await;
    made.expect(201);
    // Other clients do not name an account.
    bo.post(forms, form).await.expect(201);
    assert_eq!(app.events("form.create").await.len(), 2);

    // Reading shows nothing new, and signing out is always possible.
    let other = [("x-gesso-user", ana.id.as_str())];
    let read = bo.call_with(Method::GET, &seo, Value::Null, &other).await;
    read.expect(200);
    let out = bo.call_with(Method::POST, "/api/auth/logout", json!({}), &other);
    assert!(out.await.status.is_success());
    bo.get("/api/auth/me").await.expect(401);
}
