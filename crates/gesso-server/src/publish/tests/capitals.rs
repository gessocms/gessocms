//! Old addresses that differ from the address of a page in capitals only, on
//! disks that tell them apart and on those that do not (macOS, Windows).

use super::*;
use crate::testkit::{App, SITE};
use axum::http::Method;
use gesso_core::content::Target;

/// What a visitor gets: the page, or where to go.
async fn get(app: &App, path: &str) -> String {
    let there = app.visit(Method::GET, path, "", "http://localhost:4848");
    let there = there.await;
    match there.headers.get("location") {
        Some(to) => to.to_str().unwrap().to_owned(),
        None if there.text.contains("http-equiv=\"refresh\"") => "a page that leads on".into(),
        None => there.status.as_str().to_owned(),
    }
}

#[tokio::test]
async fn a_page_answers_at_its_address_whatever_old_one_is_like_it() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let page = async |slug: &str| format!("/pages/{}", app.page(slug).await);
    let (contact, team) = (page("contact").await, page("team").await);
    owner.publish(&contact).await.expect(200);

    // Its own address on the site before.
    let now = owner.get(&format!("{contact}/seo")).await.json();
    let mut metadata = now["metadata"].clone();
    metadata["redirects"] = json!(["Contact"]);
    let change = json!({ "revision": now["revision"], "metadata": metadata });
    owner
        .put(&format!("{contact}/seo"), change)
        .await
        .expect(200);
    owner.publish(&contact).await.expect(200);
    app.same_as_a_full_build().await;
    assert_eq!(get(&app, "/contact/").await, "200");
    assert_eq!(get(&app, "/Contact/").await, "/contact/");
    assert_eq!(get(&app, "/CONTACT/").await, "/contact/");

    // One that leads to another page, first while there is no page like it.
    let to = Target::page(contact.strip_prefix("/pages/").unwrap());
    let added = gesso_db::redirects::add(&app.pool, SITE, "Team", &to);
    added.await.unwrap();
    owner.post("/publish/rebuild", json!({})).await.expect(200);
    app.same_as_a_full_build().await;
    assert_eq!(get(&app, "/team/").await, "/contact/");
    for _ in 0..2 {
        owner.publish(&team).await.expect(200);
        app.same_as_a_full_build().await;
        assert_eq!(get(&app, "/team/").await, "200");
        assert_eq!(get(&app, "/Team/").await, "/contact/");

        let off = format!("{team}/unpublish");
        owner.post(&off, json!({})).await.expect(200);
        app.same_as_a_full_build().await;
        assert_eq!(get(&app, "/team/").await, "/contact/");
    }
}
