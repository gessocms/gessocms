//! How many saves of one draft stay, and that the way back stays with them.

use super::*;

/// About what an article of 1,500 words takes.
fn long(n: usize) -> String {
    format!("{n} {}", "word ".repeat(1_800))
}

async fn desk() -> (Desk, Target) {
    let posts = posts(vec![
        field("title", FieldType::Text, json!({})),
        field("body", FieldType::LongText, json!({})),
    ])
    .await;
    let data = json!({ "title": "Soup", "body": long(0) });
    let item = posts.add("soup", ItemStatus::Draft, data).await;
    let site = posts.collection.site_id.clone();
    let desk = Desk::of(posts.pool.clone(), site).await;
    (desk, Target::item(&item.id))
}

impl Desk {
    /// Saves of one field or text, as ids, the oldest first.
    async fn write(
        &self,
        target: &Target,
        (id, prop): (&str, &str),
        texts: impl Iterator<Item = String>,
    ) -> Vec<String> {
        let mut ids = Vec::new();
        for text in texts {
            let saved = self.save(target, ANA, vec![set(id, prop, text)]).await;
            ids.push(saved.change.unwrap().id);
        }
        ids
    }

    /// The ids of what is left, the oldest first, and how long their texts are.
    async fn left(&self, target: &Target) -> (Vec<String>, i64) {
        let rows: Vec<(String, i64)> = sqlx::query_as(
            "SELECT id, length(patch_json) + length(inverse_json) FROM changes
             WHERE target_id = ? ORDER BY kept_seq",
        )
        .bind(&target.id)
        .fetch_all(&self.pool)
        .await
        .unwrap();
        let bytes = rows.iter().map(|row| row.1).sum();
        (rows.into_iter().map(|row| row.0).collect(), bytes)
    }

    async fn body(&self, target: &Target) -> Value {
        let Doc::Item { item, .. } = self.draft(target).await else {
            panic!("an item")
        };
        item.data["body"].clone()
    }
}

#[tokio::test]
async fn long_texts_keep_the_latest_saves_and_the_way_back() {
    let (desk, target) = desk().await;
    let body = (&*target.id, "body");
    let ids = desk.write(&target, body, (1..=60).map(long)).await;
    // The twenty that always stay, and the one that came after the look.
    let (left, _) = desk.left(&target).await;
    assert_eq!(left, ids[39..]);

    for (n, id) in ids.iter().enumerate().skip(39).rev() {
        desk.undo(&target, id).await;
        assert_eq!(desk.body(&target).await, long(n));
    }
    let key = Key {
        site_id: &desk.site,
        target: &target,
        id: &ids[38],
    };
    let gone = changes::undo(&desk.pool, Asked::Here, key, Base::default(), None, None).await;
    assert!(matches!(gone, Err(SaveError::Db(DbError::NotFound))));
    // And it goes on from there.
    desk.write(&target, body, (70..=71).map(long)).await;
    assert_eq!(desk.body(&target).await, long(71));
}

#[tokio::test]
async fn short_saves_stay_until_they_fill_the_room() {
    let (desk, target) = desk().await;
    let title = (&*target.id, "title");
    let ids = desk
        .write(&target, title, (0..100).map(|n| format!("Soup {n}")))
        .await;
    assert_eq!(desk.left(&target).await.0, ids);

    // Long ones push them out, the oldest first, down to a quarter of a megabyte.
    let text = |n| format!("{n} {}", "word ".repeat(400));
    let body = (&*target.id, "body");
    let more = desk.write(&target, body, (0..100).map(text)).await;
    let (left, bytes) = desk.left(&target).await;
    assert!(left.len() > 21 && left.len() < 100, "{}", left.len());
    assert_eq!(left, more[100 - left.len()..]);
    let one = 2 * text(0).len() as i64;
    assert!((256 * 1024 - one..256 * 1024 + 2 * one).contains(&bytes));
}

#[tokio::test]
async fn suggestions_and_pages_keep_every_change() {
    let (desk, target) = desk().await;
    let body = (&*target.id, "body");
    let ids = desk.write(&target, body, (1..=4).map(long)).await;
    for (id, put) in ids
        .iter()
        .zip(["set_id = id", "source = 'ai'", "beside_json = '{}'"])
    {
        let sql = format!("UPDATE changes SET {put} WHERE id = ?");
        let done = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(id);
        done.execute(&desk.pool).await.unwrap();
    }
    let more = desk.write(&target, body, (5..=40).map(long)).await;
    let (left, _) = desk.left(&target).await;
    assert_eq!(left[..3], ids[..3]);
    assert_eq!(left[3..], more[more.len() - 21..]);

    let page = desk.page("hours").await;
    let target = Target::page(&page.id);
    let price = page.tree.children[1].id.clone();
    let ids = desk
        .write(&target, (&price, "text"), (1..=40).map(long))
        .await;
    assert_eq!(desk.left(&target).await.0, ids);
}

#[tokio::test]
async fn another_item_keeps_its_saves() {
    let (desk, target) = desk().await;
    let collection = {
        let mut conn = desk.pool.acquire().await.unwrap();
        let item = crate::items::get_in(&mut conn, &target.id).await;
        item.unwrap().unwrap().collection_id
    };
    let other = Item {
        id: new_id(),
        collection_id: collection,
        slug: "bread".into(),
        data: json!({ "title": "Bread" }).as_object().unwrap().clone(),
        ..Item::default()
    };
    let other = crate::items::create(&desk.pool, other).await.unwrap();
    let other = Target::item(&other.id);
    let theirs = desk
        .write(&other, (&other.id, "body"), (1..=15).map(long))
        .await;
    desk.write(&target, (&target.id, "body"), (1..=40).map(long))
        .await;
    assert_eq!(desk.left(&other).await.0, theirs);
}

#[tokio::test]
async fn a_save_sent_again_after_its_row_went_writes_nothing() {
    let (desk, target) = desk().await;
    let save = |n: usize, batch: &'static str| {
        let (desk, target) = (&desk, &target);
        async move {
            let new = NewChange {
                site_id: &desk.site,
                target,
                source: ChangeSource::User,
                patch: vec![set(&target.id, "body", long(n))],
                created_by: Some(ANA),
                ip: None,
                keep: true,
                built: &[],
                right: Right::Design,
            };
            let base = Base {
                batch: Some(batch),
                ..Base::default()
            };
            let saved = changes::save(&desk.pool, Asked::Here, new, base).await;
            saved.unwrap()
        }
    };
    let first = save(1, "the-first-one").await;
    desk.write(&target, (&target.id, "body"), (2..=40).map(long))
        .await;
    let again = save(1, "the-first-one").await;
    assert!(again.repeated && again.change.is_none());
    assert_eq!(again.revision, first.revision);
    assert_eq!(desk.body(&target).await, long(40));
}
