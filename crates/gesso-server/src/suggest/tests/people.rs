//! Another text that a person suggests in a comment.

use super::*;

fn block(page: &Value, words: &str) -> Option<String> {
    let mut left = vec![page];
    while let Some(one) = left.pop() {
        match one {
            Value::Object(all) => {
                let says = all.get("props").and_then(|props| props.as_object());
                let says = says.is_some_and(|props| props.values().any(|v| *v == json!(words)));
                if let (true, Some(id)) = (says, all.get("id").and_then(Value::as_str)) {
                    return Some(id.to_owned());
                }
                left.extend(all.values());
            }
            Value::Array(all) => left.extend(all),
            _ => {}
        }
    }
    None
}

#[tokio::test]
async fn a_reviewer_suggests_a_text_and_an_editor_decides() {
    let bench = Bench::with("product-launch").await;
    let site = &bench.site;
    let rea = bench.app.person("Rea", "reviewer").await;
    let ben = bench.app.person("Ben", "editor").await;
    let vic = bench.app.person("Vic", "viewer").await;
    let home: String = sqlx::query_scalar("SELECT id FROM pages WHERE site_id = ? AND slug = ''")
        .bind(site)
        .fetch_one(&bench.app.pool)
        .await
        .unwrap();
    let page = ben.get(&format!("/pages/{home}")).await.expect(200).json();
    let price = block(&page, "$8").expect("no price");
    let path = format!("/pages/{home}/suggestions");
    let words = rea
        .get(&format!("{path}?part={price}"))
        .await
        .expect(200)
        .json();
    assert_eq!(words["text"], "$8");

    let ask = |text: &str| json!({ "nodeId": price, "text": text, "body": "It costs more now" });
    vic.post(&path, ask("$9")).await.expect(403);
    rea.post(&path, ask("$8")).await.expect(422);
    let thread = rea.post(&path, ask("$9")).await.expect(200).json();
    let change = thread["changeId"].as_str().unwrap();
    assert_eq!(thread["changeState"], "open");
    assert_eq!(thread["nodeId"], json!(price));

    // It waits on Home with her name, and is decided where those of apps are.
    let desk = ben
        .get(&format!("/sites/{site}/desk"))
        .await
        .expect(200)
        .json();
    assert!(desk.to_string().contains(change), "{desk}");
    let at = format!("/sites/{site}/changes/{change}");
    let view = rea.get(&at).await.expect(200).json();
    assert_eq!(
        (&view["app"], &view["byPerson"]),
        (&json!("Rea"), &json!(true))
    );
    assert_eq!(
        (&view["can"]["decide"], &view["can"]["withdraw"]),
        (&json!(false), &json!(true))
    );
    rea.post(&format!("{at}/keep"), json!({ "seen": view["seen"] }))
        .await
        .expect(403);
    let view = ben.get(&at).await.expect(200).json();
    ben.post(&format!("{at}/keep"), json!({ "seen": view["seen"] }))
        .await
        .expect(200);
    let page = ben.get(&format!("/pages/{home}")).await.expect(200).json();
    assert_eq!(block(&page, "$9").as_ref(), Some(&price));
    let talk = ben
        .get(&format!("/pages/{home}/comments"))
        .await
        .expect(200)
        .json();
    assert_eq!(talk["threads"][0]["changeState"], "kept");

    // Whoever suggested something takes it back, and nobody else of her role.
    let thread = rea.post(&path, ask("$10")).await.expect(200).json();
    let at = format!(
        "/sites/{site}/changes/{}",
        thread["changeId"].as_str().unwrap()
    );
    let seen = rea.get(&at).await.expect(200).json()["seen"].clone();
    let ria = bench.app.person("Ria", "reviewer").await;
    ria.post(&format!("{at}/discard"), json!({ "seen": seen }))
        .await
        .expect(403);
    let view = rea
        .post(&format!("{at}/discard"), json!({ "seen": seen }))
        .await
        .expect(200);
    assert_eq!(view.json()["state"], "discarded");
}
