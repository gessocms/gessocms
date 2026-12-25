//! A page or an entry that somebody moved to the trash while a suggestion for
//! it was waiting.

use super::*;
use change_sets::State;

/// Suggests something for a page, for an entry and for the home page, and
/// moves the first two to the trash.
async fn with_trash() -> (Bench, Vec<Target>, [String; 3]) {
    let bench = Bench::with("blog").await;
    let post = "SELECT c.slug || '/' || i.slug FROM items i
        JOIN collections c ON c.id = i.collection_id WHERE c.slug = 'posts' LIMIT 1";
    let post: String = sqlx::query_scalar(post)
        .fetch_one(&bench.app.pool)
        .await
        .unwrap();
    let new = [json!({ "kind": "text", "text": "New" })];
    let made = bench.create(New {
        title: "Jobs",
        blocks: Some(&new),
        ..NEW
    });
    let made = made.await.unwrap();
    bench.keep(&made.set.id, &BTreeMap::new()).await;
    let mut ids = Vec::new();
    let mut targets = Vec::new();
    let more = |at: &str| json!([{ "at": at, "do": "insert", "blocks": [{ "kind": "text", "text": "More" }] }]);
    for (at, edit) in [
        ("/jobs", more("/jobs")),
        (
            post.as_str(),
            json!([{ "at": format!("{post}#title"), "do": "set", "value": "Another name" }]),
        ),
        ("/", more("/")),
    ] {
        ids.push(bench.edit(edit).await.unwrap().set.id);
        targets.push(bench.target(at).await);
    }
    for target in &targets[..2] {
        bench.owner.delete(&of(target)).await.expect(204);
    }
    (bench, targets, ids.try_into().unwrap())
}

fn of(target: &Target) -> String {
    match target.kind {
        TargetKind::Page => format!("/pages/{}", target.id),
        _ => format!("/items/{}", target.id),
    }
}

#[tokio::test]
async fn what_is_suggested_for_something_in_the_trash_can_be_discarded() {
    let (bench, targets, ids) = with_trash().await;
    for (id, target) in ids.iter().zip(&targets[..2]) {
        let path = format!("/sites/{}/changes/{id}", bench.site);
        let view = bench.owner.get(&path).await.expect(200).json();
        let docs = view["docs"].as_array().unwrap();
        assert_eq!(docs.len(), 1, "{view}");
        assert_eq!(docs[0]["trashed"], true);
        assert_eq!(docs[0]["changes"], 1);
        assert_ne!(docs[0]["title"], "");
        assert!(docs[0]["address"].as_str().unwrap().contains('/'));

        // Nothing can be kept there, and the answer says why.
        let body = json!({ "seen": view["seen"] });
        let keep = format!("{path}/keep");
        let refused = bench.owner.post(&keep, body.clone());
        let refused = refused.await.expect(409).json();
        let said = refused["message"].as_str().unwrap();
        assert!(said.contains("is in the trash"), "{said}");
        assert_eq!(bench.set(id).await.state, State::Open);

        let view = bench.owner.post(&format!("{path}/discard"), body).await;
        assert_eq!(view.expect(200).json()["state"], "discarded");
        let mut conn = bench.app.pool.acquire().await.unwrap();
        let info = gesso_db::targets::info_in(&mut conn, target).await.unwrap();
        assert!(info.unwrap().deleted, "it stays where it is");
    }
}

#[tokio::test]
async fn an_app_withdraws_what_it_suggested_for_something_in_the_trash() {
    let (bench, _, ids) = with_trash().await;
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let state = &bench.app.state;
    let read = tell::read(&mut conn, state, &bench.site, bench.who(), Some(&ids[0]));
    let told = refusal(read.await).unwrap().text;
    assert!(
        told.contains("/jobs") && told.contains("in the trash"),
        "{told}"
    );
    drop(conn);
    for id in &ids[..2] {
        assert_eq!(bench.take_back(id).await, 0);
        assert_eq!(bench.set(id).await.state, State::Discarded);
    }
    assert_eq!(bench.set(&ids[2]).await.state, State::Open);
}

#[tokio::test]
async fn one_page_in_the_trash_does_not_stop_the_others() {
    let (bench, targets, ids) = with_trash().await;
    // One suggestion for a page that is there and one that is not.
    let more = json!([{ "at": "/", "do": "set", "name": "description", "value": "Short" }]);
    let both = bench.edit(more).await.unwrap().set.id;
    sqlx::query("UPDATE changes SET set_id = ? WHERE set_id = ?")
        .bind(&both)
        .bind(&ids[0])
        .execute(&bench.app.pool)
        .await
        .unwrap();
    let kept = bench.keep(&both, &BTreeMap::new()).await;
    assert!(matches!(kept, Kept::Done(_)));
    assert!(bench.read("/").await.contains("description: \"Short\""));
    // What waits for the page in the trash goes on waiting: it may come back.
    assert_eq!(bench.set(&both).await.state, State::Open);
    let back = format!("{}/restore", of(&targets[0]));
    let back = bench.owner.post(&back, json!({})).await;
    assert!(back.status.is_success(), "{:?}", back.status);
    bench.keep(&both, &BTreeMap::new()).await;
    assert_eq!(bench.set(&both).await.state, State::Kept);
    assert!(bench.read("/jobs").await.contains("More"));
}

#[tokio::test]
async fn time_runs_out_for_each_change_by_itself() {
    let (bench, _, ids) = with_trash().await;
    // Something that cannot be cleared away, whatever the reason.
    let broken = bench.create(NEW).await.unwrap().set.id;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE TRIGGER stuck BEFORE UPDATE OF status ON change_parts WHEN OLD.set_id = '{broken}'
         BEGIN SELECT RAISE(ABORT, 'stuck'); END"
    )))
    .execute(&bench.app.pool)
    .await
    .unwrap();
    sqlx::query("UPDATE change_sets SET expires_at = CASE id WHEN ? THEN 1 ELSE 2 END")
        .bind(&broken)
        .execute(&bench.app.pool)
        .await
        .unwrap();
    // It ends, says that something is left, and has closed the others.
    assert!(decide::expire(&bench.app.state).await.unwrap());
    for id in &ids {
        let state = "change_sets WHERE state = 'expired' AND id = ";
        assert_eq!(bench.count(&format!("{state}'{id}'")).await, 1);
    }
    assert_eq!(bench.count("changes WHERE status = 'proposed'").await, 0);
    assert_eq!(bench.count("change_sets WHERE state = 'open'").await, 1);
    // The next run closes it, once it can.
    sqlx::query("DROP TRIGGER stuck")
        .execute(&bench.app.pool)
        .await
        .unwrap();
    decide::expire(&bench.app.state).await.unwrap();
    assert_eq!(bench.count("change_sets WHERE state = 'open'").await, 0);
}

/// Nothing that this server does by itself changes a site that is closed to
/// changes. It goes on once the site is open.
#[tokio::test]
async fn expiry_waits_while_nobody_can_change_anything() {
    let bench = Bench::with("product-launch").await;
    let id = bench.create(NEW).await.unwrap().set.id;
    sqlx::query("UPDATE change_sets SET expires_at = 1")
        .execute(&bench.app.pool)
        .await
        .unwrap();
    let closed = json!({ "readOnly": true, "offline": false });
    bench.owner.put("/switch", closed).await.expect(200);
    let state = bench.app.state.clone();
    let work = tokio::spawn(async move { decide::expire(&state).await });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    let ended = "change_sets WHERE state = 'expired'";
    assert_eq!(bench.count(ended).await, 0);
    // The person sees that its time is over, and can do nothing about it yet.
    assert_eq!(bench.set(&id).await.state, State::Expired);
    let open = json!({ "readOnly": false, "offline": false });
    bench.owner.put("/switch", open).await.expect(200);
    work.await.unwrap().unwrap();
    assert_eq!(bench.count(ended).await, 1);
}
