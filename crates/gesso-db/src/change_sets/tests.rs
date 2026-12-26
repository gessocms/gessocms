use super::*;
use crate::changes::Key;
use crate::sessions::Asked;
use crate::{begin_immediate, pages, sites, test_pool};
use gesso_core::content::{Page, Site};
use serde_json::{json, Map};
use sqlx::SqlitePool;

const ANA: &str = "01HSTVD10ANNAAAAAAAAAAAAAA";

struct Shop {
    pool: SqlitePool,
    site: String,
}

fn patch(ops: Value) -> Patch {
    serde_json::from_value(ops).unwrap()
}

fn text(id: &str, says: &str) -> Patch {
    patch(json!([{ "op": "set", "id": id, "prop": "text", "value": says }]))
}

fn says(doc: &Doc, id: &str) -> String {
    let node = doc.node();
    let node = gesso_core::changes::find(&node, id).unwrap();
    gesso_core::changes::node_text(node).unwrap_or_default()
}

const ROOT: &str = "01HSTVD10AAAAAAAAAAAAAAAT0";
const TITLE: &str = "01HSTVD10AAAAAAAAAAAAAAAT1";
const LEAD: &str = "01HSTVD10AAAAAAAAAAAAAAAT2";

fn hand() -> Hand<'static> {
    Hand {
        user: ANA,
        app: "Claude",
        ip: None,
        right: Right::Content(Given::default()),
    }
}

impl Shop {
    async fn new() -> Self {
        let pool = test_pool().await;
        sqlx::query("INSERT INTO users (id, name, display_name, role, created_at) VALUES ('01HSTVD10ANNAAAAAAAAAAAAAA', 'ana', 'Ana', 'editor', 1)")
            .execute(&pool)
            .await
            .unwrap();
        let site = Site {
            id: new_id(),
            name: "Studio".into(),
            domain: "studio.test".into(),
            settings: Map::new(),
            created_at: 0,
        };
        let site = sites::create(&pool, site).await.unwrap().id;
        Self { pool, site }
    }

    fn page(&self, slug: &str) -> Page {
        let tree = json!({ "id": ROOT, "kind": "page", "children": [
            { "id": TITLE, "kind": "heading", "text": "Bread" },
            { "id": LEAD, "kind": "text", "text": "Baked at night" },
        ]});
        Page {
            id: new_id(),
            site_id: self.site.clone(),
            slug: slug.into(),
            title: slug.into(),
            tree: serde_json::from_value(tree).unwrap(),
            seo: Map::new(),
            updated_at: 0,
        }
    }

    async fn add(&self, slug: &str) -> Target {
        let page = pages::create(&self.pool, self.page(slug)).await.unwrap();
        Target::page(&page.id)
    }

    async fn set(&self) -> ChangeSet {
        let mut tx = begin_immediate(&self.pool).await.unwrap();
        let new = NewSet {
            by_person: false,
            site_id: &self.site,
            user_id: ANA,
            connection_id: Some("c1"),
            app: "Claude",
            note: "Shorter",
        };
        let set = create_in(&mut tx, &new).await.unwrap();
        tx.commit().await.unwrap();
        set
    }

    async fn get(&self, set: &str) -> ChangeSet {
        let mut conn = self.pool.acquire().await.unwrap();
        get_in(&mut conn, &self.site, set).await.unwrap().unwrap()
    }

    async fn suggest(&self, set: &str, target: &Target, ops: Patch) -> Result<Doc, String> {
        let mut tx = begin_immediate(&self.pool).await.unwrap();
        let desk = open_in(&mut tx, &self.site, Some(set), target).await;
        let desk = match desk.unwrap().unwrap() {
            Ok(desk) => desk,
            Err(clash) => return Err(format!("clash with {:?}", clash.by)),
        };
        let doc = store_in(&mut tx, set, desk, ops, Vec::new(), hand())
            .await
            .map_err(|err| err.to_string())?;
        tx.commit().await.unwrap();
        Ok(doc)
    }

    /// Somebody writes in the editor.
    async fn write(&self, target: &Target, ops: Patch) {
        let new = NewChange {
            site_id: &self.site,
            target,
            source: ChangeSource::User,
            patch: ops,
            built: &[],
            created_by: Some(ANA),
            ip: None,
            keep: true,
            right: Right::Design,
        };
        changes::save(&self.pool, Asked::Here, new, Base::default())
            .await
            .unwrap();
    }

    async fn keep(&self, set: &str, how: Overlaps) -> Result<Vec<Clash>, String> {
        let mut tx = begin_immediate(&self.pool).await.unwrap();
        let mut left = Vec::new();
        for row in edits_in(&mut tx, set).await.unwrap() {
            match keep_edits_in(&mut tx, row, how, (ANA, None), Right::Design).await {
                Ok(clash) => left.extend(clash),
                Err(SaveError::Clash(clash)) => return Err(format!("{:?}", clash.differences)),
                Err(SaveError::Db(err)) => panic!("{err:?}"),
            }
        }
        tx.commit().await.unwrap();
        Ok(left)
    }

    async fn doc(&self, target: &Target) -> Doc {
        let mut conn = self.pool.acquire().await.unwrap();
        Doc::get_in(&mut conn, target).await.unwrap().unwrap()
    }
}

#[tokio::test]
async fn edits_of_one_page_add_up_and_the_draft_stays_until_somebody_keeps_them() {
    let shop = Shop::new().await;
    let (home, about) = (shop.add("home").await, shop.add("about").await);
    let set = shop.set().await.id;
    shop.suggest(&set, &home, text(TITLE, "Rolls"))
        .await
        .unwrap();
    shop.suggest(&set, &home, text(TITLE, "Rolls and bread"))
        .await
        .unwrap();
    let doc = shop
        .suggest(&set, &home, text(LEAD, "Fresh"))
        .await
        .unwrap();
    assert_eq!(says(&doc, TITLE), "Rolls and bread");
    shop.suggest(&set, &about, text(LEAD, "Us")).await.unwrap();

    let mut conn = shop.pool.acquire().await.unwrap();
    let rows = edits_in(&mut conn, &set).await.unwrap();
    assert_eq!(rows.len(), 2, "one row for a page");
    assert_eq!(
        rows[0].patch.len(),
        2,
        "a text that is improved is one step"
    );
    drop(conn);
    assert_eq!(says(&shop.doc(&home).await, TITLE), "Bread");
    assert_eq!(shop.get(&set).await.state, State::Open);

    assert!(shop.keep(&set, Overlaps::Ask).await.unwrap().is_empty());
    assert_eq!(says(&shop.doc(&home).await, TITLE), "Rolls and bread");
    assert_eq!(shop.get(&set).await.state, State::Kept);
    let copies: Vec<String> =
        sqlx::query_scalar("SELECT target_id FROM versions WHERE kind = 'safety'")
            .fetch_all(&shop.pool)
            .await
            .unwrap();
    assert_eq!(copies.len(), 2, "one safety copy of each page");
}

#[tokio::test]
async fn what_a_person_wrote_since_is_theirs_and_the_rest_can_be_kept() {
    let shop = Shop::new().await;
    let page = shop.add("home").await;
    let set = shop.set().await.id;
    let mut both = text(TITLE, "Rolls");
    both.extend(text(LEAD, "Fresh"));
    shop.suggest(&set, &page, both).await.unwrap();
    shop.write(&page, text(TITLE, "Bread by Ana")).await;

    let asked = shop.keep(&set, Overlaps::Ask).await.unwrap_err();
    assert!(
        asked.contains("Bread by Ana") && !asked.contains("Fresh"),
        "{asked}"
    );
    assert_eq!(says(&shop.doc(&page).await, LEAD), "Baked at night");
    // The app is told as well, before it builds on something that is gone.
    let told = shop
        .suggest(&set, &page, text(LEAD, "Hot"))
        .await
        .unwrap_err();
    assert!(told.contains("Ana"), "{told}");

    let left = shop.keep(&set, Overlaps::Leave).await.unwrap();
    assert_eq!(left[0].differences.len(), 1);
    assert_eq!(left[0].by.as_deref(), Some("Ana"));
    let doc = shop.doc(&page).await;
    assert_eq!(
        (says(&doc, TITLE).as_str(), says(&doc, LEAD).as_str()),
        ("Bread by Ana", "Fresh")
    );
}

#[tokio::test]
async fn a_draft_of_the_change_is_written_directly_until_a_person_touches_it() {
    let shop = Shop::new().await;
    let set = shop.set().await.id;
    let page = {
        let mut tx = begin_immediate(&shop.pool).await.unwrap();
        let right = Right::Allowed(Because::ServerMade);
        let page = pages::create_in(&mut tx, shop.page("new"), right)
            .await
            .unwrap();
        let page = Target::page(&page.id);
        made_in(&mut tx, &set, &page, (ANA, "Claude"))
            .await
            .unwrap();
        tx.commit().await.unwrap();
        page
    };
    shop.suggest(&set, &page, text(TITLE, "One")).await.unwrap();
    shop.suggest(&set, &page, text(TITLE, "Two")).await.unwrap();
    assert_eq!(says(&shop.doc(&page).await, TITLE), "Two");
    let mut conn = shop.pool.acquire().await.unwrap();
    let part = parts_in(&mut conn, &set).await.unwrap().remove(0);
    assert!(!touched_in(&mut conn, &part).await.unwrap());
    assert!(others_in(&mut conn, &set, &page).await.unwrap().is_empty());
    drop(conn);

    shop.write(&page, text(LEAD, "By hand")).await;
    let mut conn = shop.pool.acquire().await.unwrap();
    assert!(touched_in(&mut conn, &part).await.unwrap());
    let others = others_in(&mut conn, &set, &page).await.unwrap();
    assert_eq!(others[0].user_id, ANA, "{others:?}");
    drop(conn);
    shop.suggest(&set, &page, text(TITLE, "Three"))
        .await
        .unwrap();
    assert_eq!(
        says(&shop.doc(&page).await, TITLE),
        "Two",
        "only suggested now"
    );
}

#[tokio::test]
async fn pages_of_one_moment_stay_in_the_order_of_the_app() {
    let shop = Shop::new().await;
    let set = shop.set().await.id;
    let mut pages = Vec::new();
    for slug in ["one", "two", "three", "four", "five", "six"] {
        let page = shop.add(slug).await;
        shop.suggest(&set, &page, text(TITLE, "Rolls"))
            .await
            .unwrap();
        pages.push(page.id);
    }
    sqlx::query("UPDATE changes SET created_at = 1")
        .execute(&shop.pool)
        .await
        .unwrap();
    let mut conn = shop.pool.acquire().await.unwrap();
    let rows = edits_in(&mut conn, &set).await.unwrap();
    let order: Vec<_> = rows.into_iter().map(|row| row.target.id).collect();
    assert_eq!(order, pages);
}

#[tokio::test]
async fn a_suggestion_needs_the_right_to_design_as_a_save_does() {
    let shop = Shop::new().await;
    let page = shop.add("home").await;
    let set = shop.set().await.id;
    let style =
        patch(json!([{ "op": "set_style", "id": TITLE, "prop": "color", "value": "#ff0000" }]));
    let refused = shop.suggest(&set, &page, style.clone()).await.unwrap_err();
    assert!(refused.contains("Bread"), "{refused}");
    // Nor in a second step, after one that was fine.
    shop.suggest(&set, &page, text(LEAD, "Fresh"))
        .await
        .unwrap();
    shop.suggest(&set, &page, style).await.unwrap_err();
}

#[tokio::test]
async fn the_state_follows_what_was_decided() {
    let shop = Shop::new().await;
    let (home, about) = (shop.add("home").await, shop.add("about").await);
    let set = shop.set().await.id;
    shop.suggest(&set, &home, text(TITLE, "A")).await.unwrap();
    shop.suggest(&set, &about, text(TITLE, "B")).await.unwrap();
    let mut tx = begin_immediate(&shop.pool).await.unwrap();
    let mut rows = edits_in(&mut tx, &set).await.unwrap();
    // Two that were made in the same millisecond have no order.
    rows.sort_by_key(|row| row.target == about);
    let last = rows.pop().unwrap();
    let first = rows.pop().unwrap();
    undo_edits_in(&mut tx, first, (Some(ANA), None))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(shop.get(&set).await.state, State::Open);
    let mut tx = begin_immediate(&shop.pool).await.unwrap();
    let id = last.id.clone();
    keep_edits_in(&mut tx, last, Overlaps::Ask, (ANA, None), Right::Design)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(shop.get(&set).await.state, State::PartlyKept);
    let key = Key {
        site_id: &shop.site,
        target: &about,
        id: &id,
    };
    changes::undo(
        &shop.pool,
        Asked::Here,
        key,
        Base::default(),
        Some(ANA),
        None,
    )
    .await
    .unwrap();
    assert_eq!(shop.get(&set).await.state, State::Discarded);

    // What was suggested for a page that is gone for good waits for nobody.
    let set = shop.set().await.id;
    shop.suggest(&set, &home, text(TITLE, "C")).await.unwrap();
    pages::trash(&shop.pool, &home.id).await.unwrap();
    pages::purge(&shop.pool, &home.id).await.unwrap();
    assert_eq!(shop.get(&set).await.state, State::Discarded);
}

#[tokio::test]
async fn an_open_change_expires_by_itself() {
    let shop = Shop::new().await;
    let page = shop.add("home").await;
    let set = shop.set().await.id;
    shop.suggest(&set, &page, text(TITLE, "A")).await.unwrap();
    sqlx::query("UPDATE change_sets SET expires_at = 5")
        .execute(&shop.pool)
        .await
        .unwrap();
    assert_eq!(shop.get(&set).await.state, State::Expired);
    let mut tx = begin_immediate(&shop.pool).await.unwrap();
    assert_eq!(open_count_in(&mut tx, "c1").await.unwrap(), 0);
    assert!(list_in(&mut tx, &shop.site, None, true, None, 10)
        .await
        .unwrap()
        .is_empty());
    drop(tx);
    let over = next_expired(&shop.pool, None).await.unwrap().unwrap();
    assert_eq!((&over.site_id, &over.id), (&shop.site, &set));
    // One that could not be closed does not come again in the same round.
    let next = next_expired(&shop.pool, Some(&over)).await.unwrap();
    assert!(next.is_none());
    let mut tx = begin_immediate(&shop.pool).await.unwrap();
    close_expired_in(&mut tx, &set).await.unwrap();
    assert_eq!(
        edits_in(&mut tx, &set).await.unwrap()[0].status,
        ChangeStatus::Undone
    );
    tx.commit().await.unwrap();
    assert!(next_expired(&shop.pool, None).await.unwrap().is_none());
    assert_eq!(shop.get(&set).await.state, State::Expired);
}

#[tokio::test]
async fn a_name_that_somebody_changed_is_not_replaced() {
    let shop = Shop::new().await;
    let page = shop.add("home").await;
    let set = shop.set().await.id;
    let suggest = |name: &'static str, before: &'static str, after: &'static str| {
        let (pool, set, page) = (shop.pool.clone(), set.clone(), page.clone());
        async move {
            let mut tx = begin_immediate(&pool).await.unwrap();
            let new = NewPart {
                kind: part::FIELD,
                subject: ("page", &page.id),
                name,
                before: &json!(before),
                after: &json!(after),
                revision: None,
            };
            put_part_in(&mut tx, &set, &new).await.unwrap();
            tx.commit().await.unwrap();
        }
    };
    suggest("title", "home", "Bakery").await;
    suggest("description", "", "Bread and rolls").await;
    let by = Author::user(ANA);
    pages::rename(&shop.pool, &page.id, Some("Ana's"), None, &by)
        .await
        .unwrap();
    let mut tx = begin_immediate(&shop.pool).await.unwrap();
    let parts = parts_in(&mut tx, &set).await.unwrap();
    let asked = keep_fields_in(&mut tx, &shop.site, &parts, Overlaps::Ask, ANA)
        .await
        .unwrap();
    assert_eq!(asked.len(), 1);
    let left = keep_fields_in(&mut tx, &shop.site, &parts, Overlaps::Leave, ANA)
        .await
        .unwrap();
    assert_eq!(left[0].name, "title");
    tx.commit().await.unwrap();
    let doc = shop.doc(&page).await;
    assert_eq!(field_of(&doc, "title"), "Ana's");
    assert_eq!(field_of(&doc, "description"), "Bread and rolls");
    assert_eq!(shop.get(&set).await.state, State::PartlyKept);
}

#[tokio::test]
async fn people_can_answer() {
    let shop = Shop::new().await;
    let set = shop.set().await.id;
    let mut tx = begin_immediate(&shop.pool).await.unwrap();
    assert!(reply_in(&mut tx, &set, ANA, "Shorter please")
        .await
        .unwrap());
    let replies = replies_in(&mut tx, &set).await.unwrap();
    assert_eq!(
        (replies[0].name.as_deref(), replies[0].body.as_str()),
        (Some("Ana"), "Shorter please")
    );
}
