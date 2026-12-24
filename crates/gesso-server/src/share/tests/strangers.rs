//! What somebody can do who has only a link: to the queue, to the team, and
//! after the link has ended.

use super::*;
use gesso_db::links;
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

#[tokio::test]
async fn a_full_line_is_said_at_once() {
    let desk = Desk::new().await;
    let (link, id, _) = desk.open_to_comments().await;
    let line = format!("link:{id}");
    let heavy = &desk.app.state.heavy;
    let _turn = heavy.turn(&line).await;
    let mut waiting: Vec<_> = (0..19).map(|_| Box::pin(heavy.turn(&line))).collect();
    for one in &mut waiting {
        let soon = tokio::time::timeout(Duration::from_millis(1), one);
        assert!(soon.await.is_err());
    }
    let page = format!("{link}/_page/news/");
    let busy = desk.guest(&page).await.expect(503);
    assert!(busy.headers.contains_key(header::RETRY_AFTER));
    assert!(busy.text.contains("Many people are opening"));
    assert!(busy.text.contains(&format!("href=\"{link}/news/\"")));
    drop((_turn, waiting));
    desk.guest(&page).await.expect(200);
}

#[tokio::test]
async fn one_link_takes_so_many_comments_in_a_while() {
    let desk = Desk::new().await;
    let (link, id, page) = desk.open_to_comments().await;
    // From as many addresses, so that no limit of one address matters.
    for n in 0..30 {
        let mut conn = desk.app.pool.acquire().await.unwrap();
        let target = gesso_core::content::Target::page(&page);
        let said = format!("Number {n}");
        links::say_in(&mut conn, &id, &target, None, "Gus", &said)
            .await
            .unwrap();
    }
    let refused = desk.say(&link, said("Gus", "One more")).await.expect(429);
    assert!(refused.text.contains("Wait a few minutes"));
    let earlier = "UPDATE comment_messages SET created_at = '2026-01-01T00:00:00.000Z'";
    sqlx::query(earlier).execute(&desk.app.pool).await.unwrap();
    desk.say(&link, said("Gus", "One more")).await.expect(200);
}

#[tokio::test]
async fn strangers_without_a_link_never_wait_for_those_who_write() {
    let dir = tempfile::tempdir().unwrap();
    let desk = Desk::over(App::on_disk(dir.path(), |_| {}).await).await;
    let _writing = gesso_db::begin_immediate(&desk.app.pool).await.unwrap();
    let nobody = format!("/_preview/{}", "A".repeat(43));
    let answer = desk.say(&nobody, said("Gus", "Hello"));
    let answer = tokio::time::timeout(Duration::from_secs(2), answer).await;
    answer.expect("answered at once").expect(404);
}

#[tokio::test]
async fn news_of_the_team_stay_among_those_of_guests() {
    let desk = Desk::new().await;
    let ed = desk.app.person("ed", "editor").await;
    let (_, link, page) = desk.open_to_comments().await;
    let comment = json!({ "body": "@olga please look", "nodeId": null });
    let path = format!("/pages/{page}/comments");
    ed.post(&path, comment).await.expect(200);
    sqlx::query(
        "WITH n(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 150)
         INSERT INTO editorial_notifications
             (recipient_id, kind, target_kind, target_id, detail, link_id, created_at)
         SELECT ?, 'comment', 'page', ?, 'Gus', ?, '2099-01-01T00:00:00.000Z' FROM n",
    )
    .bind(&desk.owner.id)
    .bind(&page)
    .bind(&link)
    .execute(&desk.app.pool)
    .await
    .unwrap();
    let news = desk.owner.get("/notifications").await.expect(200).json();
    let news = news["notifications"].as_array().unwrap();
    assert_eq!(news.len(), 21);
    assert_eq!(news[20]["actorName"], "ed");
}

#[tokio::test]
async fn comments_of_guests_can_be_deleted_one_by_one() {
    let desk = Desk::new().await;
    let ed = desk.app.person("ed", "editor").await;
    let cora = desk.app.person("cora", "contributor").await;
    let (link, _, page) = desk.open_to_comments().await;
    let comments = format!("/pages/{page}/comments");
    let mine = json!({ "body": "Ours", "nodeId": null });
    ed.post(&comments, mine).await.expect(200);
    for (name, body) in [("Gus", "Fine"), ("Max", "Cheap watches"), ("Max", "More")] {
        desk.say(&link, said(name, body)).await.expect(200);
    }
    let threads = |body: Value| -> Vec<(String, String)> {
        let threads = body["threads"].as_array().unwrap().clone();
        let of = |t: &Value| {
            let first = &t["messages"][0]["body"];
            (id(t), first.as_str().unwrap().to_owned())
        };
        threads.iter().map(of).collect()
    };
    let all = threads(ed.get(&comments).await.expect(200).json());
    let find = |body: &str| all.iter().find(|t| t.1 == body).unwrap().0.clone();
    let ours = find("Ours");
    let last = format!("{comments}/{}", find("More"));
    cora.delete(&last).await.expect(403);
    ed.delete(&format!("{comments}/{ours}")).await.expect(409);
    ed.delete(&last).await.expect(204);
    ed.delete(&last).await.expect(404);

    // The notice goes on to stand for those that are left.
    let bell = |news: Value| -> Vec<(Value, Value)> {
        let news = news["notifications"].as_array().unwrap().clone();
        let news = news.iter().filter(|n| n["guest"] == true);
        news.map(|n| (n["count"].clone(), n["threadId"].clone()))
            .collect()
    };
    let seen = desk.owner.get("/notifications").await.json();
    assert_eq!(bell(seen), [(json!(2), json!(find("Cheap watches")))]);
    ed.delete(&format!("{comments}/{}", find("Cheap watches")))
        .await
        .expect(204);
    ed.delete(&format!("{comments}/{}", find("Fine")))
        .await
        .expect(204);
    let seen = desk.owner.get("/notifications").await.json();
    assert_eq!(bell(seen), []);
    let left = threads(ed.get(&comments).await.expect(200).json());
    assert_eq!(left, [(ours, "Ours".to_owned())]);
    let log = desk.app.audit("comment.delete").await;
    assert_eq!(log.len(), 3);
    assert!(log.iter().any(|l| l.2.as_deref() == Some("Gus (guest)")));
}

#[tokio::test]
async fn a_link_can_take_its_comments_along() {
    let desk = Desk::new().await;
    let cora = desk.app.person("cora", "contributor").await;
    let page = desk.page("news", json!([])).await;
    let of = format!("/pages/{page}");
    let mut links = Vec::new();
    for body in ["Kept", "Gone"] {
        let (link, id) = desk.link(&cora, &of, may_comment()).await;
        desk.say(&link, said("Gus", body)).await.expect(200);
        links.push(id);
    }
    let list = cora.get(&format!("{of}/preview-links")).await.json();
    assert_eq!(list["links"][0]["talks"], 1);
    let with = format!("/preview-links/{}?comments=true", links[1]);
    cora.delete(&with).await.expect(403);
    desk.owner.delete(&with).await.expect(204);
    cora.delete(&format!("/preview-links/{}", links[0]))
        .await
        .expect(204);
    let left = desk.owner.get(&format!("{of}/comments")).await.json();
    let left = left["threads"].as_array().unwrap().clone();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0]["messages"][0]["body"], "Kept");
}

#[tokio::test]
async fn a_note_says_who_a_link_is_for() {
    let desk = Desk::new().await;
    let page = desk.page("news", json!([text("Words")])).await;
    let of = format!("/pages/{page}");
    let wish = json!({ "days": 7, "note": " Anna,\u{202E} \n Studio Nord " });
    let (link, _) = desk.link(&desk.owner, &of, wish).await;
    let long = json!({ "days": 7, "note": "x".repeat(81) });
    let refused = desk.owner.post(&format!("{of}/preview-links"), long).await;
    assert_eq!(refused.expect(422).json()["field"], "note");
    let empty = json!({ "days": 7, "note": "  " });
    desk.link(&desk.owner, &of, empty).await;
    let list = desk.owner.get("/sites/s/preview-links").await.json();
    assert_eq!(list["links"][0]["note"], Value::Null);
    assert_eq!(list["links"][1]["note"], "Anna, Studio Nord");
    let shown = desk.guest(&format!("{link}/")).await.expect(200);
    assert!(!shown.text.contains("Anna"), "for the team only");

    // Whoever looks after the site sees which links lead nowhere.
    assert_eq!(list["links"][1]["hidden"], false);
    desk.owner.delete(&of).await.expect(204);
    let list = desk.owner.get("/sites/s/preview-links").await.json();
    assert_eq!(list["links"][1]["hidden"], true);
}

#[tokio::test]
async fn a_request_that_waited_ends_with_the_sign_in() {
    let desk = Desk::new().await;
    let ed = desk.app.person("ed", "editor").await;
    for (change, status) in [
        ("UPDATE users SET role = 'viewer' WHERE id = ?", 403),
        ("DELETE FROM sessions WHERE user_id = ?", 401),
    ] {
        let turn = desk.app.state.heavy.turn(&ed.id).await;
        let ended = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let change = sqlx::query(change).bind(&ed.id);
            change.execute(&desk.app.pool).await.unwrap();
            drop(turn);
        };
        let (reply, ()) = tokio::join!(ed.get("/dashboard/activity"), ended);
        reply.expect(status);
    }
}

#[tokio::test]
async fn a_member_cannot_take_a_name_that_turns_text() {
    let desk = Desk::new().await;
    let name = json!({ "name": "\u{202E}aglo" });
    desk.owner.post("/api/auth/account", name).await.expect(200);
    let me = desk.owner.get("/api/auth/account").await.expect(200);
    assert!(me.text.contains("aglo"));
    assert!(!me.text.contains('\u{202E}'), "{}", me.text);
}

#[tokio::test]
async fn a_draft_can_move_while_a_guest_writes() {
    let desk = Desk::new().await;
    let (link, _, page) = desk.open_to_comments().await;
    let whole = desk.link(&desk.owner, "/sites/s", may_comment()).await.0;
    let moved = json!({ "slug": "spring-news" });
    let path = format!("/pages/{page}");
    desk.owner.patch(&path, moved).await.expect(200);
    // The page that the guest has open still names the address of before.
    desk.say(&link, said("Gus", "Nice")).await.expect(200);
    let talk = desk.guest(&format!("{link}/_comments?path=news")).await;
    assert!(talk.expect(200).text.contains("Nice"));
    // Behind a link to every draft, only the address says which one is meant.
    let lost = desk.say(&whole, said("Gus", "Nice")).await.expect(404);
    assert!(lost.text.contains("This page has moved"), "{}", lost.text);

    let gone = desk.owner.delete(&path).await;
    gone.expect(204);
    desk.say(&link, said("Gus", "Nice")).await.expect(404);
}
