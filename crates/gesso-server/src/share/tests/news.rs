//! What the team hears about comments of guests, in the bell and by mail.

use super::strangers::{may_comment, said};
use super::*;
use crate::forms::mail::MailError;
use crate::mail::{self, Queued};
use crate::testkit::SITE;
use gesso_db::now_ms;

const HOUR_MS: i64 = 3_600_000;

/// The unread entries about guests: how many comments each stands for, the
/// draft and the last thread.
fn from_guests(bell: &Value) -> Vec<(i64, String, String)> {
    let all = bell["notifications"].as_array().unwrap().iter();
    let unread = all.filter(|n| n["guest"] == true && n["readAt"].is_null());
    let text = |n: &Value, key: &str| n[key].as_str().unwrap().to_owned();
    unread
        .map(|n| {
            let count = n["count"].as_i64().unwrap();
            (count, text(n, "pageId"), text(n, "threadId"))
        })
        .collect()
}

async fn bell(who: &Person) -> Value {
    who.get("/notifications").await.expect(200).json()
}

/// Mark as read what `bell` showed: one entry, or `None` for all.
async fn read(who: &Person, bell: &Value, one: Option<&Value>) {
    let path = one.map_or("read-all".to_owned(), |n| {
        format!("{}/read", n["id"].as_str().unwrap())
    });
    let (at, guests) = (&bell["seen"]["at"], &bell["seen"]["guests"]);
    let at = at.as_str().unwrap_or_default();
    let path = format!("/notifications/{path}?at={at}&guests={guests}");
    who.post(&path, json!({})).await.expect(204);
}

#[tokio::test]
async fn every_draft_with_new_comments_is_shown_before_the_number_is_zero() {
    let desk = Desk::new().await;
    let ed = desk.app.person("ed", "editor").await;
    let whole = desk.link(&desk.owner, "/sites/s", may_comment()).await.0;
    let mut pages = Vec::new();
    for n in 0..25_u8 {
        let slug = format!("plan{n}");
        pages.push(desk.page(&slug, json!([text("Words")])).await);
        let mut comment = said("Gus", "Look here");
        comment["path"] = json!(slug);
        desk.say_from(n, &whole, comment).await.expect(200);
    }
    let note = json!({ "body": "@ed please look" });
    let of_team = format!("/pages/{}/comments", pages[0]);
    desk.owner.post(&of_team, note).await.expect(200);

    let mut shown = Vec::new();
    let mut news = bell(&ed).await;
    assert_eq!(news["unreadCount"], 26, "each draft counts once");
    let all = news["notifications"].as_array().unwrap();
    assert_eq!(all.len(), 21, "guests cannot push the team out");
    assert!(all.iter().any(|n| n["actorName"] == "olga"));
    for _ in 0..3 {
        let all = news["notifications"].as_array().unwrap();
        for one in all.iter().filter(|n| n["readAt"].is_null()) {
            shown.push(one["pageId"].as_str().unwrap().to_owned());
            read(&ed, &news, Some(one)).await;
        }
        news = bell(&ed).await;
    }
    assert_eq!(news["unreadCount"], 0);
    assert!(pages.iter().all(|page| shown.contains(page)));
    assert_eq!(bell(&desk.owner).await["unreadCount"], 25);
}

/// The list on the first screen and in the bell has the same comments, beside
/// what waits for a decision, and marks no more as read than it showed.
#[tokio::test]
async fn what_waits_has_the_comments_of_guests_once_for_each_draft() {
    let desk = Desk::new().await;
    let ed = desk.app.person("ed", "editor").await;
    let see = async || desk.owner.get("/sites/s/desk").await.expect(200).json();
    let whole = desk.link(&desk.owner, "/sites/s", may_comment()).await.0;
    for n in 0..22_u8 {
        let slug = format!("plan{n}");
        desk.page(&slug, json!([text("Words")])).await;
        let two = [("Gus", "Look here"), ("Max", "And here")];
        // A link takes so many comments and no more.
        for (guest, body) in &two[..if n == 21 { 2 } else { 1 }] {
            let mut comment = said(guest, body);
            comment["path"] = json!(slug);
            desk.say_from(n, &whole, comment).await.expect(200);
        }
    }
    let first = see().await;
    let rows = first["waiting"].as_array().unwrap();
    assert_eq!((rows.len(), &first["more"]), (20, &json!(2)));
    assert_eq!(first["comments"], 23);
    assert_eq!(
        (&rows[0]["guest"], &rows[0]["count"]),
        (&json!(true), &json!(2))
    );
    assert_eq!(
        (&rows[0]["by"], &rows[0]["title"]),
        (&json!("Max"), &json!("plan21"))
    );
    // With its words, for those who may read comments.
    assert_eq!(rows[0]["note"], "And here");
    let notes = async || {
        let seen = ed.get("/sites/s/desk").await.expect(200).json();
        let rows = seen["waiting"].as_array().unwrap().clone();
        rows.iter().filter(|row| row["note"] != "").count()
    };
    assert_eq!(notes().await, 20);
    let role = "UPDATE users SET role = 'viewer' WHERE name = 'ed'";
    sqlx::query(role).execute(&desk.app.pool).await.unwrap();
    assert_eq!(notes().await, 0);

    // A key for an app is news as well, and nobody can crowd it out.
    let key = json!({ "name": "Script", "level": "look", "days": 30 });
    desk.owner.post("/connect/keys", key).await.expect(201);
    let shown = see().await;
    assert_eq!(shown["waiting"][0]["kind"], "key_made");
    assert_eq!(shown["waiting"][0]["title"], "Script");
    assert_eq!(
        (&shown["more"], shown["waiting"].as_array().unwrap().len()),
        (&json!(2), 21)
    );

    // One came after the list was loaded.
    let mut late = said("Zoe", "Late");
    late["path"] = json!("plan3");
    desk.say_from(30, &whole, late).await.expect(200);
    read(&desk.owner, &shown, None).await;
    let left = see().await;
    let rows = left["waiting"].as_array().unwrap();
    assert_eq!((rows.len(), &left["more"]), (1, &json!(0)), "{left}");
    assert_eq!(
        (&rows[0]["by"], &rows[0]["count"]),
        (&json!("Zoe"), &json!(1))
    );
    read(&desk.owner, &left, Some(&rows[0])).await;
    let done = see().await;
    assert_eq!(
        (&done["waiting"], &done["comments"]),
        (&json!([]), &json!(24))
    );

    // Whoever may not comment hears about no guests. A page in the trash waits
    // for nobody.
    let mut again = said("Zoe", "Again");
    again["path"] = json!("plan3");
    desk.say_from(31, &whole, again).await.expect(200);
    let waits = see().await["waiting"].clone();
    let page = format!("/pages/{}", waits[0]["pageId"].as_str().unwrap());
    desk.owner.delete(&page).await.expect(204);
    let gone = see().await;
    assert_eq!((&gone["waiting"], &gone["more"]), (&json!([]), &json!(0)));
    assert_eq!(gone["comments"], 22);
    let viewer = desk.app.person("vera", "viewer").await;
    let theirs = viewer.get("/sites/s/desk").await.expect(200).json();
    assert_eq!(
        (&theirs["waiting"], &theirs["comments"]),
        (&json!([]), &json!(0))
    );
}

#[tokio::test]
async fn old_news_of_the_team_move_up_as_others_are_read() {
    let desk = Desk::new().await;
    let page = desk.page("news", json!([])).await;
    sqlx::query(
        "WITH n(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < 130)
         INSERT INTO editorial_notifications (recipient_id, kind, target_kind, target_id)
         SELECT ?, 'mention', 'page', ? FROM n",
    )
    .bind(&desk.owner.id)
    .bind(&page)
    .execute(&desk.app.pool)
    .await
    .unwrap();
    let news = bell(&desk.owner).await;
    assert_eq!(news["unreadCount"], 130);
    for one in news["notifications"].as_array().unwrap() {
        read(&desk.owner, &news, Some(one)).await;
    }
    let news = bell(&desk.owner).await;
    let all = news["notifications"].as_array().unwrap();
    let unread = all.iter().filter(|n| n["readAt"].is_null()).count();
    assert_eq!((unread, &news["unreadCount"]), (30, &json!(30)));
}

#[tokio::test]
async fn reading_takes_only_what_was_shown() {
    let desk = Desk::new().await;
    let (link, _, page) = desk.open_to_comments().await;
    for whole in [false, true] {
        desk.say(&link, said("Gus", "First")).await.expect(200);
        let seen = bell(&desk.owner).await;
        assert_eq!(from_guests(&seen)[0].0, 1);
        for body in ["Second", "Third"] {
            desk.say(&link, said("Max", body)).await.expect(200);
        }
        let one = (!whole).then_some(&seen["notifications"][0]);
        read(&desk.owner, &seen, one).await;
        let after = bell(&desk.owner).await;
        assert_eq!(after["unreadCount"], 1, "all at once: {whole}");
        let left = from_guests(&after);
        assert_eq!((left[0].0, &left[0].1), (2, &page), "{after}");
        read(&desk.owner, &after, None).await;
        let done = bell(&desk.owner).await;
        assert_eq!(done["unreadCount"], 0);
        assert!(done["notifications"][0]["readAt"].is_string(), "{done}");
    }
}

#[tokio::test]
async fn nobody_reads_ahead() {
    let desk = Desk::new().await;
    let (link, _, _) = desk.open_to_comments().await;
    let all = "/notifications/read-all?guests=9000000000000000000";
    for body in ["First", "Second"] {
        desk.say(&link, said("Gus", body)).await.expect(200);
        assert_eq!(bell(&desk.owner).await["unreadCount"], 1, "{body}");
        desk.owner.post(all, json!({})).await.expect(204);
        assert_eq!(bell(&desk.owner).await["unreadCount"], 0);
    }
}

#[tokio::test]
async fn deleting_one_conversation_keeps_the_news_about_the_others() {
    let desk = Desk::new().await;
    for withdrawn in [false, true] {
        let slug = format!("news{withdrawn}");
        let page = desk.page(&slug, json!([])).await;
        let of = format!("/pages/{page}");
        let (link, id) = desk.link(&desk.owner, &of, may_comment()).await;
        for body in ["Fine", "Good", "Cheap watches"] {
            desk.say(&link, said("Gus", body)).await.expect(200);
        }
        if withdrawn {
            let link = format!("/preview-links/{id}");
            desk.owner.delete(&link).await.expect(204);
        }
        let mut left = 3;
        while left > 0 {
            let news = from_guests(&bell(&desk.owner).await);
            let [(count, about, last)] = &news[..] else {
                panic!("{news:?}");
            };
            assert_eq!((*count, about), (left, &page), "withdrawn: {withdrawn}");
            let talk = format!("{of}/comments/{last}");
            desk.owner.delete(&talk).await.expect(204);
            left -= 1;
        }
        assert_eq!(bell(&desk.owner).await["unreadCount"], 0);
    }
}

#[tokio::test]
async fn each_draft_counts_only_its_own_comments() {
    let desk = Desk::new().await;
    let (link, _) = desk.link(&desk.owner, "/sites/s", may_comment()).await;
    for (path, times) in [("one", 1), ("two", 3)] {
        desk.page(path, json!([])).await;
        for _ in 0..times {
            let words = json!({ "path": path, "name": "Gus", "body": "Hm" });
            desk.say(&link, words).await.expect(200);
        }
    }
    let mut counts: Vec<_> = from_guests(&bell(&desk.owner).await)
        .into_iter()
        .map(|(count, ..)| count)
        .collect();
    counts.sort_unstable();
    assert_eq!(counts, [1, 3]);
}

#[tokio::test]
async fn a_comment_after_a_deleted_one_is_new() {
    let desk = Desk::new().await;
    let (link, _, page) = desk.open_to_comments().await;
    desk.say(&link, said("Max", "Cheap watches"))
        .await
        .expect(200);
    let news = bell(&desk.owner).await;
    let (_, _, thread) = from_guests(&news).remove(0);
    read(&desk.owner, &news, None).await;
    let talk = format!("/pages/{page}/comments/{thread}");
    desk.owner.delete(&talk).await.expect(204);
    desk.say(&link, said("Gus", "A question")).await.expect(200);
    assert_eq!(bell(&desk.owner).await["unreadCount"], 1);
}

impl Desk {
    /// Mail is on, and everybody has an address.
    async fn with_mail(&self) {
        sqlx::query(
            "INSERT INTO site_mail (site_id, enabled, settings, updated_at) VALUES (?, 1, '{}', 0)",
        )
        .bind(SITE)
        .execute(&self.app.pool)
        .await
        .unwrap();
        sqlx::query("UPDATE users SET email = name || '@studio.test'")
            .execute(&self.app.pool)
            .await
            .unwrap();
    }

    /// Everything that goes out at this moment, with a server that takes it.
    async fn mailed(&self, now: i64) -> Vec<Queued> {
        let mut all = Vec::new();
        while let Some(mail) = mail::next(&self.app.state, now).await.unwrap() {
            let sent = mail::settle(&self.app.pool, &mail, Ok(()), now);
            sent.await.unwrap();
            all.push(mail);
        }
        all
    }
}

#[tokio::test]
async fn a_burst_is_one_mail_and_the_rest_follows_after_an_hour() {
    let desk = Desk::new().await;
    desk.with_mail().await;
    let (link, _, page) = desk.open_to_comments().await;
    desk.say(&link, said("Gus", "First")).await.expect(200);
    let now = now_ms();
    let first = desk.mailed(now).await;
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].recipient, "olga@studio.test");
    assert_eq!(first[0].subject, "Gus (guest) commented on \"news\"");
    assert!(first[0].body.contains("\n> First\n"));
    let to = format!("/editor/?page={page}&comment=");
    assert!(first[0].body.contains(&to), "{}", first[0].body);

    for body in ["Second, urgent", "Third"] {
        desk.say(&link, said("Max", body)).await.expect(200);
    }
    assert!(desk.mailed(now + HOUR_MS - 60_000).await.is_empty());
    let waiting = desk.owner.get("/sites/s/mail").await.expect(200).json();
    assert_eq!(waiting["waiting"], 0, "nothing is stuck");
    let second = desk.mailed(now + HOUR_MS).await;
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].subject, "2 new comments by guests on \"news\"");
    for quote in ["> Second, urgent", "> Third", "Max (guest):"] {
        assert!(second[0].body.contains(quote), "{}", second[0].body);
    }
    assert!(!second[0].body.contains("First"), "that was in the first");

    // An hour without a comment ends it, and the next one is mailed at once.
    assert!(desk.mailed(now + 2 * HOUR_MS).await.is_empty());
    assert_eq!(desk.count("SELECT count(*) FROM mail_outbox").await, 0);
    desk.say(&link, said("Gus", "Fourth")).await.expect(200);
    let fourth = desk.mailed(now_ms()).await;
    assert_eq!(fourth.len(), 1);
    assert!(fourth[0].body.contains("> Fourth"));
}

#[tokio::test]
async fn a_mail_names_every_draft_and_leaves_out_what_was_read() {
    let desk = Desk::new().await;
    let ed = desk.app.person("ed", "editor").await;
    let vera = desk.app.person("vera", "viewer").await;
    desk.with_mail().await;
    let whole = desk.link(&ed, "/sites/s", may_comment()).await.0;
    for n in 0..12_u8 {
        let slug = format!("plan{n}");
        desk.page(&slug, json!([])).await;
        let mut comment = said("Gus", &format!("Number {n}"));
        comment["path"] = json!(slug);
        desk.say_from(n, &whole, comment).await.expect(200);
    }
    read(&ed, &bell(&ed).await, None).await;
    let mails = desk.mailed(now_ms()).await;
    let to: Vec<_> = mails.iter().map(|m| m.recipient.as_str()).collect();
    assert_eq!(to, ["olga@studio.test"], "not for who has read it");
    assert_eq!(mails[0].subject, "12 new comments by guests");
    let body = &mails[0].body;
    assert!(body.contains("Gus (guest) on \"plan0\":\n> Number 0\n"));
    assert!(body.contains("And 2 more."), "{body}");
    assert!(body.contains("/editor/?tab=Overview"));
    assert_eq!(bell(&vera).await["unreadCount"], 0);
}

#[tokio::test]
async fn a_mail_that_cannot_be_sent_does_not_lose_the_next_comment() {
    let desk = Desk::new().await;
    desk.with_mail().await;
    let (link, _, _) = desk.open_to_comments().await;
    desk.say(&link, said("Gus", "First")).await.expect(200);
    let mut now = now_ms();
    let state = &desk.app.state;
    let mail = mail::next(state, now).await.unwrap().unwrap();
    let failed = mail::settle(&desk.app.pool, &mail, Err(MailError::Network), now);
    failed.await.unwrap();
    desk.say(&link, said("Gus", "Second")).await.expect(200);
    now += 60_000;
    let again = desk.mailed(now).await;
    assert_eq!(again.len(), 1);
    assert!(again[0].body.contains("> First") && again[0].body.contains("> Second"));
    desk.say(&link, said("Gus", "Third")).await.expect(200);
    now += HOUR_MS;
    // The settings are of no use, so nothing is tried again.
    mail::send_due(state, now).await.unwrap();
    let seen = desk.owner.get("/sites/s/mail").await.expect(200).json();
    assert_eq!(
        seen["failures"][0]["subject"],
        "Gus (guest) commented on \"news\""
    );
    desk.say(&link, said("Gus", "Fourth")).await.expect(200);
    let last = desk.mailed(now).await;
    assert_eq!(last.len(), 1);
    assert!(last[0].body.contains("> Fourth"));
}

#[tokio::test]
async fn no_mail_goes_to_who_wants_none() {
    let desk = Desk::new().await;
    desk.with_mail().await;
    let (link, _, _) = desk.open_to_comments().await;
    desk.say(&link, said("Gus", "First")).await.expect(200);
    let wants = json!({
        "mentions": true, "comments": false, "reviews": true, "schedules": true, "forms": false,
    });
    let path = "/notifications/preferences";
    desk.owner.put(path, wants).await.expect(200);
    assert!(desk.mailed(now_ms()).await.is_empty(), "changed since");
    desk.say(&link, said("Gus", "Second")).await.expect(200);
    assert_eq!(desk.count("SELECT count(*) FROM mail_outbox").await, 0);
}
