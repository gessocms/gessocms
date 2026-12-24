//! What somebody can do who has only a link: to the queue, to the team, and
//! after the link has ended.

use super::*;
use std::time::Duration;

fn may_comment() -> Value {
    json!({ "days": 7, "comments": true })
}

impl Desk {
    /// A link to a new page `news` that takes comments, its id, and the page.
    async fn open_to_comments(&self) -> (String, String, String) {
        let page = self.page("news", json!([text("Words")])).await;
        let of = format!("/pages/{page}");
        let (link, id) = self.link(&self.owner, &of, may_comment()).await;
        (link, id, page)
    }

    async fn count(&self, sql: &'static str) -> i64 {
        let count = sqlx::query_scalar(sql).fetch_one(&self.app.pool);
        count.await.unwrap()
    }
}

fn said(name: &str, body: &str) -> Value {
    json!({ "path": "news", "name": name, "body": body })
}

#[tokio::test]
async fn a_request_that_waited_shows_nothing_once_the_link_has_ended() {
    let desk = Desk::new().await;
    for (n, end) in ["withdrawn", "expired", "maker"].into_iter().enumerate() {
        let slug = format!("news{n}");
        let page = desk.page(&slug, json!([text("Words")])).await;
        let ed = desk.app.person(&format!("ed{n}"), "editor").await;
        let of = format!("/pages/{page}");
        let (link, id) = desk.link(&ed, &of, week()).await;
        let turn = desk.app.state.heavy.turn(&format!("link:{id}")).await;
        let path = format!("{link}/_page/{slug}/");
        let ended = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            match end {
                "withdrawn" => {
                    let withdrawn = ed.delete(&format!("/preview-links/{id}")).await;
                    withdrawn.expect(204);
                }
                "expired" => {
                    sqlx::query("UPDATE preview_links SET expires_at = 1")
                        .execute(&desk.app.pool)
                        .await
                        .unwrap();
                }
                _ => {
                    sqlx::query("UPDATE users SET role = 'viewer' WHERE id = ?")
                        .bind(&ed.id)
                        .execute(&desk.app.pool)
                        .await
                        .unwrap();
                }
            }
            drop(turn);
        };
        let (shown, ()) = tokio::join!(desk.guest(&path), ended);
        assert_eq!(shown.status, 404, "{end}");
        assert!(!shown.text.contains("Words"), "{end}");
    }
}

#[tokio::test]
async fn many_comments_are_one_notice_and_one_mail() {
    let desk = Desk::new().await;
    sqlx::query("INSERT INTO site_mail VALUES (?, 1, '{}', 0)")
        .bind(crate::testkit::SITE)
        .execute(&desk.app.pool)
        .await
        .unwrap();
    sqlx::query("UPDATE users SET email = 'olga@studio.test'")
        .execute(&desk.app.pool)
        .await
        .unwrap();
    let (link, _, _) = desk.open_to_comments().await;
    for n in 0..5 {
        let comment = said("Gus", &format!("Number {n}"));
        desk.say(&link, comment).await.expect(200);
    }
    let news = desk.owner.get("/notifications").await.expect(200).json();
    assert_eq!(news["unreadCount"], 1, "{news}");
    assert_eq!(news["notifications"].as_array().unwrap().len(), 1);
    assert_eq!(news["notifications"][0]["count"], 5);
    assert_eq!(desk.count("SELECT count(*) FROM mail_outbox").await, 1);
}

#[tokio::test]
async fn a_name_cannot_hide_that_it_is_a_guest() {
    let desk = Desk::new().await;
    let (link, _, page) = desk.open_to_comments().await;
    let turned = said("\u{202E}enimda\u{2066}\u{200F}", "Hello");
    desk.say(&link, turned).await.expect(200);
    let comments = format!("/pages/{page}/comments");
    let team = desk.owner.get(&comments).await.expect(200).json();
    assert_eq!(team["threads"][0]["messages"][0]["authorName"], "enimda");
    for nobody in [
        "\u{200B}",
        "\u{2060}\u{FE0F}",
        "\u{3164}",
        "\u{202E} \u{202C}",
    ] {
        let refused = desk.say(&link, said(nobody, "Hello")).await;
        assert_eq!(refused.expect(422).json()["field"], "name", "{nobody:?}");
    }
    // Joined emoji and names that are written from right to left are names.
    let family = "\u{1F469}\u{200D}\u{1F467}";
    for name in ["\u{645}\u{62D}\u{645}\u{62F}", family] {
        desk.say(&link, said(name, "Hello")).await.expect(200);
    }
    let team = desk.owner.get(&comments).await.expect(200);
    assert!(team.text.contains(family));
}

#[tokio::test]
async fn refusals_are_sentences_for_guests() {
    let desk = Desk::new().await;
    let (link, id, _) = desk.open_to_comments().await;
    let message = |reply: &Reply| reply.json()["message"].as_str().unwrap().to_owned();
    let mut last = desk.say(&link, said("Gus", "Once more")).await;
    for _ in 0..50 {
        if last.status != 200 {
            break;
        }
        last = desk.say(&link, said("Gus", "Once more")).await;
    }
    let last = last.expect(429);
    assert!(
        message(&last).starts_with("That was a lot"),
        "{}",
        last.text
    );
    let gone = desk.owner.delete(&format!("/preview-links/{id}")).await;
    gone.expect(204);
    let ended = desk.say(&link, said("Gus", "Too late")).await.expect(404);
    assert!(message(&ended).contains("does not work any more"));
}

#[tokio::test]
async fn the_address_after_a_wrong_password_leads_back() {
    let desk = Desk::new().await;
    let page = desk.page("news", json!([])).await;
    let wish = json!({ "days": 7, "password": "open sesame" });
    let of = format!("/pages/{page}");
    let (link, _) = desk.link(&desk.owner, &of, wish).await;
    let back = desk.guest(&format!("{link}/_open")).await.expect(303);
    assert_eq!(back.headers[header::LOCATION], format!("{link}/"));
}
