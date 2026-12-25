//! A site that moves to another server, or that comes back from a backup: what
//! apps suggested is there, and none of them gets in any more.

use super::files::{expect_file, png, put};
use super::working::Desk;
use super::*;
use crate::http::{app_for_test, AppState};
use axum::http::StatusCode;
use tower::ServiceExt;

#[tokio::test]
async fn suggestions_come_along_and_their_apps_do_not() {
    let dir = tempfile::tempdir().unwrap();
    let app = App::on_disk(dir.path(), |_| {}).await;
    let desk = Desk::on(app, "product-launch").await;
    let (id, _, path) = expect_file(&desk, "shop.png").await;
    let ask = json!({ "kind": "page", "title": "Pricing", "change": id });
    desk.call("create_content", ask).await;
    let use_of = "INSERT INTO ai_use (user_id, month, asked, read, written)
                  SELECT id, '2026-12', 2, 300, 40 FROM users";
    sqlx::query(use_of).execute(&desk.app.pool).await.unwrap();

    let file = dir.path().join("there.db");
    sqlx::query("VACUUM INTO ?")
        .bind(file.to_str().unwrap())
        .execute(&desk.app.pool)
        .await
        .unwrap();
    gesso_db::open::end_access(&file).await.unwrap();
    let url = format!("sqlite://{}", file.display());
    let there = gesso_db::connect(&url).await.unwrap();
    let state = AppState::new(&desk.app.state.config, there.clone());
    let router = app_for_test(state);
    let send =
        async |request: Request<Body>| router.clone().oneshot(request).await.unwrap().status();

    // Neither the key of the app nor the address for its file works there.
    let count = async |what: &str| -> i64 {
        let count = sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {what}"));
        let count = sqlx::query_scalar(count).fetch_one(&there);
        count.await.unwrap()
    };
    assert_eq!(count("ai_connections").await, 0);
    assert_eq!(send(put(&path, png(9))).await, StatusCode::NOT_FOUND);
    let call = Request::post("/mcp")
        .header(header::HOST, "localhost:4848")
        .header(header::AUTHORIZATION, format!("Bearer {}", desk.key))
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#,
        ))
        .unwrap();
    assert_eq!(send(call).await, StatusCode::UNAUTHORIZED);
    assert_eq!(count("media").await, 0);

    // What it suggested waits for a person there, with the name of the app.
    assert_eq!(count("ai_use WHERE read = 300").await, 1);
    let cookie = crate::auth::test_session(&there, "Bo", "owner").await;
    let of = format!("/api/editor/sites/{}/changes/{id}", desk.site);
    let request = Request::get(of)
        .header(header::HOST, "localhost:4848")
        .header(header::COOKIE, cookie);
    let response = router.oneshot(request.body(Body::empty()).unwrap()).await;
    let response = response.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await;
    let set: Value = serde_json::from_slice(&body.unwrap()).unwrap();
    assert_eq!(set["app"], "Claude", "{set}");
    assert_eq!(set["state"], "open");

    // And here everything goes on.
    desk.app.send(put(&path, png(9))).await.expect(201);
}
