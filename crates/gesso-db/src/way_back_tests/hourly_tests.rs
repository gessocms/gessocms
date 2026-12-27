//! How each hour of editing left a draft, and what is thinned out later.

use super::*;
use gesso_core::content::VersionSummary;
use std::collections::BTreeMap;

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

impl Desk {
    /// Let everything about this have happened `ms` earlier.
    async fn later(&self, target: &Target, ms: i64) {
        for sql in [
            "UPDATE pages SET updated_at = updated_at - ?1, published_at = published_at - ?1
             WHERE id = ?2",
            "UPDATE items SET updated_at = updated_at - ?1, published_at = published_at - ?1
             WHERE id = ?2",
            "UPDATE edits SET at = at - ?1 WHERE target_id = ?2",
            "UPDATE versions SET created_at = created_at - ?1, live_at = live_at - ?1,
                 until = until - ?1 WHERE target_id = ?2",
        ] {
            let done = sqlx::query(sql).bind(ms).bind(&target.id);
            done.execute(&self.pool).await.unwrap();
        }
    }

    async fn hourly(&self, target: &Target) -> Vec<VersionSummary> {
        let all = versions::list(&self.pool, &self.site, target, 500).await;
        let all = all.unwrap().into_iter();
        all.filter(|v| v.kind == VersionKind::Hourly).collect()
    }

    async fn text_of(&self, version: &str) -> String {
        let version = versions::get(&self.pool, version).await.unwrap().unwrap();
        version.snapshot.to_string()
    }
}

#[tokio::test]
async fn an_hour_of_editing_leaves_one_version() {
    let desk = Desk::new().await;
    let page = desk.page("hours").await;
    let target = Target::page(&page.id);
    let price = page.tree.children[1].id.clone();
    let say = |text: &str| vec![set(&price, "text", text)];

    desk.save(&target, ANA, say("Coffee €1")).await;
    desk.save(&target, BO, say("Coffee €2")).await;
    assert!(desk.hourly(&target).await.is_empty());

    desk.later(&target, 2 * HOUR).await;
    let edited = desk.draft(&target).await;
    let Doc::Page(edited) = edited else { panic!() };
    desk.save(&target, ANA, say("Coffee €3")).await;
    desk.save(&target, ANA, say("Coffee €4")).await;
    let kept = desk.hourly(&target).await;
    assert_eq!(kept.len(), 1);
    // As it was left, when, and by whom.
    assert!(desk.text_of(&kept[0].id).await.contains("Coffee €2"));
    assert_eq!(kept[0].created_at, edited.updated_at);
    assert_eq!(kept[0].author_id.as_deref(), Some(BO));

    // It brings the text back to those who wrote it.
    versions::restore(
        &desk.pool,
        Asked::Here,
        &desk.site,
        &target,
        &kept[0].id,
        Base::default(),
        Some(ANA),
        None,
    )
    .await
    .unwrap();
    let authors: Vec<String> = desk
        .authors(&target)
        .await
        .into_iter()
        .map(|a| a.0)
        .collect();
    assert_eq!(authors, [ANA, BO]);
}

#[tokio::test]
async fn an_item_has_them_too() {
    let posts = posts(vec![field("title", FieldType::Text, json!({}))]).await;
    let item = posts.add("one", ItemStatus::Draft, json!({ "title": "One" }));
    let item = item.await;
    let target = Target::item(&item.id);
    let desk = Desk::of(posts.pool.clone(), posts.collection.site_id.clone()).await;
    desk.later(&target, 3 * HOUR).await;
    let two = Item {
        data: json!({ "title": "Two" }).as_object().unwrap().clone(),
        ..item
    };
    posts.save(&two).await;
    let kept = desk.hourly(&target).await;
    assert_eq!(kept.len(), 1);
    assert!(desk.text_of(&kept[0].id).await.contains("One"));
    // Saving the same again is no edit.
    desk.later(&target, 3 * HOUR).await;
    posts.save(&two).await;
    assert_eq!(desk.hourly(&target).await.len(), 1);
}

#[tokio::test]
async fn what_is_kept_already_is_not_kept_twice() {
    let desk = Desk::new().await;
    let page = desk.page("hours").await;
    let target = Target::page(&page.id);
    let price = page.tree.children[1].id.clone();
    let say = |text: &str| vec![set(&price, "text", text)];

    // Published by hand: that version is how the hour left it.
    desk.save(&target, ANA, say("Coffee €1")).await;
    desk.publish(&target, ANA).await;
    desk.later(&target, 2 * HOUR).await;
    desk.save(&target, ANA, say("Coffee €2")).await;
    assert!(desk.hourly(&target).await.is_empty());

    // Online from a starter or an import, without a version.
    sqlx::query("DELETE FROM versions")
        .execute(&desk.pool)
        .await
        .unwrap();
    desk.publish(&target, ANA).await;
    sqlx::query("DELETE FROM versions")
        .execute(&desk.pool)
        .await
        .unwrap();
    desk.later(&target, 2 * HOUR).await;
    desk.save(&target, ANA, say("Coffee €3")).await;
    let kinds = desk.kinds(&target).await;
    assert_eq!(kinds, [(VersionKind::Published, String::new())]);
}

#[tokio::test]
async fn bringing_a_page_in_keeps_nothing() {
    let desk = Desk::new().await;
    let mut page = desk.page("hours").await;
    let target = Target::page(&page.id);
    desk.later(&target, 900 * DAY).await;
    page.title = "Other hours".into();
    page.updated_at -= 900 * DAY;
    let mut tx = begin_immediate(&desk.pool).await.unwrap();
    pages::complete_in(&mut tx, &page, &Author::default(), Right::Design)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert!(desk.kinds(&target).await.is_empty());

    // The first edit of a person keeps how it came in, however old it is.
    let price = page.tree.children[1].id.clone();
    desk.save(&target, ANA, vec![set(&price, "text", "New")])
        .await;
    let kept = desk.hourly(&target).await;
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].name, "");
}

#[tokio::test]
async fn hours_are_kept_a_week_and_days_ninety() {
    let desk = Desk::new().await;
    let target = Target::page(&desk.page("hours").await.id);
    let mut conn = desk.pool.acquire().await.unwrap();
    let now = 20_000 * DAY + 13 * HOUR;
    for n in (0..4 * 100).rev() {
        let edited = now - (n + 1) * 6 * HOUR;
        let times = (edited, edited + 6 * HOUR);
        versions::hourly_in(&mut conn, &target, times, || json!({ "n": n }))
            .await
            .unwrap();
    }
    drop(conn);
    let kept: Vec<i64> = (desk.hourly(&target).await.iter())
        .map(|v| v.created_at)
        .collect();
    let (week, older): (Vec<i64>, Vec<i64>) = kept.iter().partition(|at| now - **at <= 7 * DAY);
    // Four a day, and one for each day before.
    assert_eq!(week.len(), 28);
    let mut days = BTreeMap::<i64, Vec<i64>>::new();
    for at in older {
        assert!(now - at < 91 * DAY);
        days.entry(at.div_euclid(DAY)).or_default().push(at);
    }
    assert!((82..=84).contains(&days.len()), "{}", days.len());
    for (day, all) in days {
        assert_eq!(all, [day * DAY + 19 * HOUR]);
    }
}

#[tokio::test]
async fn large_pages_keep_fewer() {
    let desk = Desk::new().await;
    let page = desk.page("hours").await;
    let target = Target::page(&page.id);
    let ids: Vec<String> = page.tree.children[0]
        .children
        .iter()
        .map(|n| n.id.clone())
        .collect();
    let much = "a".repeat(32_000);
    let patch = ids.iter().take(1).map(|id| set(id, "text", much.clone()));
    desk.save(&target, ANA, patch.collect()).await;
    let price = page.tree.children[1].id.clone();
    // As if each of them had been much larger.
    for n in 0..12 {
        desk.later(&target, 2 * HOUR).await;
        desk.save(
            &target,
            ANA,
            vec![set(&price, "text", format!("Coffee {n}"))],
        )
        .await;
        sqlx::query(
            "UPDATE versions SET snapshot_json = json_set(snapshot_json, '$.more', hex(zeroblob(600000)))
             WHERE json_extract(snapshot_json, '$.more') IS NULL",
        )
        .execute(&desk.pool)
        .await
        .unwrap();
    }
    let kept = desk.hourly(&target).await;
    // Six of 1.2 MB, and the newest, which was small when they were counted.
    assert_eq!(kept.len(), 7);
    assert!(desk.text_of(&kept[0].id).await.contains("Coffee 10"));
}

#[tokio::test]
async fn what_was_online_stays_thinned_out_for_ever() {
    let desk = Desk::new().await;
    let target = Target::page(&desk.page("hours").await.id);
    let mut conn = desk.pool.acquire().await.unwrap();
    // The last of these is 1 July 2026, and there are two a day.
    let now = 20_635 * DAY + 13 * HOUR;
    for n in (0..2 * 400).rev() {
        let at = now - n * 12 * HOUR;
        sqlx::query(
            "INSERT INTO versions (id, site_id, target_kind, target_id, kind, snapshot_json,
                 created_at) VALUES (?, ?, 'page', ?, 'published', '{}', ?)",
        )
        .bind(new_id())
        .bind(&desk.site)
        .bind(&target.id)
        .bind(at)
        .execute(&mut *conn)
        .await
        .unwrap();
        versions::thin_out_published(&mut conn, &desk.site, &target, at)
            .await
            .unwrap();
    }
    drop(conn);
    let all = versions::list(&desk.pool, &desk.site, &target, 200).await;
    let days: Vec<String> = (all.unwrap().into_iter())
        .map(|v| gesso_core::content::value::utc_from_ms(v.created_at)[..13].to_owned())
        .collect();
    assert_eq!(days[0], "2026-07-01T13");
    assert_eq!(days[19], "2026-06-22T01");
    // One a day, the last one.
    assert_eq!(days[20], "2026-06-21T13");
    assert_eq!(days[21], "2026-06-20T13");
    // One a month, for as long as there is something.
    let months: Vec<&str> = days
        .iter()
        .rev()
        .take(10)
        .rev()
        .map(String::as_str)
        .collect();
    assert_eq!(months.last(), Some(&"2025-05-31T13"));
    assert_eq!(months[1..9].len(), 8);
    let of_2025 = days.iter().filter(|day| day.starts_with("2025"));
    assert!(of_2025.clone().all(|day| day.ends_with("T13")));
    assert_eq!(of_2025.count(), 8);
}

/// What a page of 500 blocks costs that is edited every hour for a month.
#[tokio::test]
#[ignore = "measurement: run with --ignored --nocapture"]
async fn size_and_time_of_a_large_page() {
    let desk = Desk::new().await;
    let page = desk.page("large").await;
    let target = Target::page(&page.id);
    let mut large = page.clone();
    let block = large.tree.children[1].clone();
    large.tree.children.extend((0..495).map(|_| {
        let mut next = block.clone();
        next.id = new_id();
        next.text = Some("Bread, cake and coffee from nine to five. ".repeat(3));
        next
    }));
    let snapshot = crate::pages::snapshot(&large);
    let mut conn = desk.pool.acquire().await.unwrap();
    let now = crate::now_ms();
    let start = std::time::Instant::now();
    for hour in (1..=30 * 24).rev() {
        let edited = now - hour * HOUR;
        let mut snapshot = snapshot.clone();
        snapshot["title"] = json!(hour);
        versions::hourly_in(&mut conn, &target, (edited, edited + HOUR), || snapshot)
            .await
            .unwrap();
    }
    let kept = start.elapsed();
    let start = std::time::Instant::now();
    for _ in 0..1000 {
        versions::hourly_in(&mut conn, &target, (now, now), || unreachable!())
            .await
            .unwrap();
    }
    let same_hour = start.elapsed();
    let (rows, bytes): (i64, i64) = sqlx::query_as(
        "SELECT count(*), sum(length(snapshot_json)) FROM versions WHERE target_id = ?",
    )
    .bind(&target.id)
    .fetch_one(&mut *conn)
    .await
    .unwrap();
    println!(
        "{} bytes a version, {rows} kept, {bytes} bytes in all; {:?} for the first save of an hour, {:?} for the others",
        snapshot.to_string().len(),
        kept / 720,
        same_hour / 1000
    );
}

/// The clock was 400 days ahead for a while. What was written then does not
/// stop the versions of today, nor take their place.
#[tokio::test]
async fn a_clock_that_was_ahead_stops_no_version() {
    let desk = Desk::new().await;
    let target = Target::page(&desk.page("hours").await.id);
    let mut conn = desk.pool.acquire().await.unwrap();
    let now = 20_000 * DAY + 13 * HOUR;
    let ahead = now + 400 * DAY;
    let mut keep = async |edited: i64, now: i64, text: &str| {
        versions::hourly_in(
            &mut conn,
            &target,
            (edited, now),
            || json!({ "text": text }),
        )
        .await
        .unwrap();
    };
    keep(ahead, ahead + HOUR, "of the future").await;
    keep(ahead + HOUR, now, "left there").await;
    for hour in 1..=5 {
        let edited = now + (hour - 1) * HOUR;
        keep(edited, edited + HOUR, &format!("hour {hour}")).await;
        keep(edited + HOUR, edited + HOUR + 1, "the same hour").await;
    }
    drop(conn);
    let kept = desk.hourly(&target).await;
    let real = kept.iter().filter(|v| v.created_at <= now + 5 * HOUR);
    assert_eq!(real.count(), 6, "{kept:?}");
    assert_eq!(kept.len(), 7);
}
