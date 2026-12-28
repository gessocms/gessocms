use super::*;
use crate::testkit::{App, Person};
use axum::body::BodyDataStream;
use axum::http::StatusCode;
use tokio_stream::StreamExt;

async fn next(from: &mut BodyDataStream) -> Option<String> {
    let part = tokio::time::timeout(Duration::from_secs(5), from.next()).await;
    let part = part.expect("nothing came")?;
    Some(String::from_utf8(part.unwrap().to_vec()).unwrap())
}

/// The next message about the draft.
async fn draft(from: &mut BodyDataStream) -> Value {
    loop {
        let text = next(from).await.expect("it ended");
        let line = text
            .lines()
            .skip_while(|line| *line != "event: draft")
            .nth(1);
        if let Some(json) = line.and_then(|line| line.strip_prefix("data: ")) {
            return serde_json::from_str(json).unwrap();
        }
    }
}

async fn listen(who: &Person, page: &str, client: &str) -> BodyDataStream {
    let path = format!("/stream?client={client}&page={page}");
    let (status, body) = who.listen(&path).await;
    assert_eq!(status, StatusCode::OK);
    body
}

fn looks(app: &App) -> usize {
    app.state.stream.looks.load(Ordering::Relaxed)
}

#[tokio::test]
async fn an_open_draft_hears_who_comes_what_is_saved_and_what_is_said() {
    let app = App::new().await;
    let (ana, bea) = (
        app.person("Ana", "owner").await,
        app.person("Bea", "editor").await,
    );
    let page = app.page("one").await;
    let mut anas = listen(&ana, &page, "a").await;
    let first = draft(&mut anas).await;
    assert_eq!(first["people"], json!([]));

    let mut beas = listen(&bea, &page, "b").await;
    assert_eq!(draft(&mut anas).await["people"][0]["name"], "Bea");
    assert_eq!(draft(&mut beas).await["people"][0]["name"], "Ana");

    let said = json!({ "body": "Is this right?", "nodeId": null });
    bea.post(&format!("/pages/{page}/comments"), said).await;
    let talk = draft(&mut anas).await;
    assert_ne!(talk["talk"], first["talk"]);

    ana.publish(&format!("/pages/{page}")).await;
    while draft(&mut beas).await["standing"]["public"] != true {}

    drop(beas);
    while draft(&mut anas).await["people"] != json!([]) {}
}

#[tokio::test]
async fn nothing_runs_while_nobody_listens() {
    let app = App::new().await;
    let ana = app.person("Ana", "owner").await;
    let page = app.page("one").await;
    let hub = Arc::clone(&app.state.stream);
    ana.publish(&format!("/pages/{page}")).await;
    assert!(!hub.lock().running);
    assert_eq!(looks(&app), 0);

    let mut one = listen(&ana, &page, "a").await;
    draft(&mut one).await;
    assert!(hub.lock().running);
    drop(one);
    tokio::time::timeout(Duration::from_secs(5), async {
        while hub.lock().running {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the task goes on");
    let before = looks(&app);
    ana.post(&format!("/pages/{page}/unpublish"), json!({}))
        .await
        .expect(200);
    tokio::time::sleep(GATHER * 2).await;
    assert_eq!(looks(&app), before);
}

#[tokio::test]
async fn a_draft_is_read_once_for_everybody() {
    let app = App::new().await;
    let page = app.page("one").await;
    let ana = app.person("Ana", "owner").await;
    let mut all = Vec::new();
    for at in 0..12 {
        let who = app.person(&format!("P{at}"), "editor").await;
        all.push(listen(&who, &page, "x").await);
    }
    for one in &mut all {
        draft(one).await;
    }
    tokio::time::sleep(GATHER * 2).await;
    let before = looks(&app);
    ana.publish(&format!("/pages/{page}")).await;
    for one in &mut all {
        while draft(one).await["standing"]["public"] != true {}
    }
    assert!(looks(&app) - before <= 3, "{}", looks(&app) - before);
}

#[tokio::test]
async fn places_are_few_and_free_again() {
    let app = App::new().await;
    let ana = app.person("Ana", "owner").await;
    let page = app.page("one").await;
    let mut all = Vec::new();
    for at in 0..MAX_OWN {
        all.push(listen(&ana, &page, &format!("t{at}")).await);
    }
    let more = format!("/stream?client=more&page={page}");
    let refused = ana.listen(&more).await.0;
    assert_eq!(refused, StatusCode::SERVICE_UNAVAILABLE);
    // The same tab again is not one more.
    let again = listen(&ana, &page, "t0").await;
    assert_eq!(ana.listen(&more).await.0, StatusCode::SERVICE_UNAVAILABLE);
    drop((all, again));
    assert_eq!(ana.listen(&more).await.0, StatusCode::OK);
}

#[tokio::test]
async fn whoever_is_signed_out_hears_nothing_more() {
    let app = App::new().await;
    let (ana, bea) = (
        app.person("Ana", "owner").await,
        app.person("Bea", "editor").await,
    );
    let page = app.page("one").await;
    let mut beas = listen(&bea, &page, "b").await;
    draft(&mut beas).await;
    sqlx::query("DELETE FROM sessions WHERE user_id = ?")
        .bind(&bea.id)
        .execute(&app.pool)
        .await
        .unwrap();
    ana.publish(&format!("/pages/{page}")).await;
    assert_eq!(next(&mut beas).await, None);
    assert_eq!(
        ana.listen("/stream?client=a&page=nope").await.0,
        StatusCode::NOT_FOUND
    );
}

/// The server waits for every connection when it stops, so none may stay.
#[tokio::test]
async fn nobody_keeps_the_server_from_stopping() {
    let app = App::new().await;
    let ana = app.person("Ana", "owner").await;
    let page = app.page("one").await;
    let mut open = listen(&ana, &page, "a").await;
    draft(&mut open).await;
    app.state.leaving.go();
    assert_eq!(next(&mut open).await, None);
    // One that was on its way when that began ends at once.
    let mut late = listen(&ana, &page, "b").await;
    while next(&mut late).await.is_some() {}
}

/// Somebody without an account is not among the people at a draft, and what
/// they say about it is there at once.
#[tokio::test]
async fn an_open_draft_hears_what_a_guest_says() {
    let app = App::new().await;
    let ana = app.person("Ana", "owner").await;
    let page = app.page("one").await;
    let wish = json!({ "days": 7, "comments": true });
    let of = format!("/pages/{page}/preview-links");
    let link = ana.post(&of, wish).await.expect(201).json();
    let link = link["url"].as_str().unwrap();
    let link = link.strip_prefix("http://localhost:4848").unwrap();
    let mut anas = listen(&ana, &page, "a").await;
    let first = draft(&mut anas).await;
    let said = json!({ "path": "one", "name": "Gus", "body": "Lovely" });
    let peer = std::net::SocketAddr::from(([192, 0, 2, 1], 1));
    let request = axum::http::Request::post(format!("{}/_comments", link.trim_end_matches('/')))
        .header("host", "localhost:4848")
        .header("origin", "http://localhost:4848")
        .header("content-type", "application/json")
        .extension(axum::extract::ConnectInfo(peer));
    let request = request.body(said.to_string().into()).unwrap();
    app.send(request).await.expect(200);
    let next = draft(&mut anas).await;
    assert_ne!(next["talk"], first["talk"]);
    assert_eq!(next["people"], json!([]));
}

#[tokio::test]
async fn an_open_draft_hears_each_step_of_its_review_and_of_its_plan() {
    let app = App::new().await;
    let (ana, bea) = (
        app.person("Ana", "editor").await,
        app.person("Bea", "owner").await,
    );
    let page = app.page("one").await;
    let of = format!("/pages/{page}");
    let mut anas = listen(&ana, &page, "a").await;
    let mut round = draft(&mut anas).await["round"].clone();
    // Asked twice for changes in between, the state is the same and the note is another one.
    for (who, action, note) in [
        (&ana, "submit", "First"),
        (&bea, "request_changes", "Say when."),
        (&ana, "submit", "Second"),
        (&bea, "request_changes", "Say where."),
    ] {
        let revision = who.get(&format!("{of}/approval")).await.json()["revision"].clone();
        let step = json!({ "action": action, "revision": revision, "note": note });
        who.post(&format!("{of}/approval"), step).await.expect(200);
        let before = round.clone();
        while round == before {
            round = draft(&mut anas).await["round"].clone();
        }
    }
    // What the reviewer saw then is kept for the next round, with what they asked for.
    let both = bea.get(&format!("{of}/comparison")).await.json();
    assert_eq!(both["looked"]["note"], "Say where.");
    assert_eq!(both["looked"]["you"], true);
    assert_eq!(both["looked"]["root"], both["draft"]["root"]);
    let hers = ana.get(&format!("{of}/comparison")).await.json();
    assert_eq!(
        (&hers["looked"]["by"], &hers["looked"]["you"]),
        (&json!("Bea"), &json!(false))
    );

    let revision = bea.get(&format!("{of}/approval")).await.json()["revision"].clone();
    let step = json!({ "action": "withdraw", "revision": revision, "note": "" });
    bea.post(&format!("{of}/approval"), step).await.expect(200);
    bea.publish(&of).await;
    let both = bea.get(&format!("{of}/comparison")).await.json();
    assert_eq!(both["looked"], Value::Null, "that round is over");
}
