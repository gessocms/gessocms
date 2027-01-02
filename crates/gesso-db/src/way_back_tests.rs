//! What a page or an item is said to be, and every way back from an edit or a
//! publish.

use crate::changes::{self, Key, NewChange, SaveError, Saved};
use crate::items::tests::{field, posts};
use crate::pending::{self, Who};
use crate::published::{self, Approval};
use crate::revisions::{Author, Base};
use crate::schedules::{self, Again};
use crate::sessions::Asked;
use crate::standing::{self, Pending, Standing};
use crate::targets::Doc;
use crate::versions::{self, NewNamed, MAX_PER_TARGET, MAX_PUBLISHED, MAX_SAFETY};
use crate::Right;
use crate::{appearances, begin_immediate, pages, sites, test_pool, DbError};
use gesso_core::changes::{ChangeSource, Op, Patch};
use gesso_core::content::{
    new_id, FieldType, Item, ItemStatus, LiveItem, Node, Page, Site, Target, ValidationError,
    VersionKind,
};
use serde_json::{json, Map, Value};
use sqlx::SqlitePool;

mod hourly_tests;
mod saves_tests;

const ANA: &str = "01MAFBXSM8Z8RPHQB0YX3WWYAA";
const BO: &str = "01MAFBXSM8Z8RPHQB0YX3WWYBB";

struct Desk {
    pool: SqlitePool,
    site: String,
}

impl Desk {
    async fn new() -> Self {
        let pool = test_pool().await;
        let site = Site {
            id: new_id(),
            name: "Acme".into(),
            domain: "acme.test".into(),
            settings: Map::new(),
            created_at: 0,
        };
        let site = sites::create(&pool, site).await.unwrap().id;
        Self::of(pool, site).await
    }

    async fn of(pool: SqlitePool, site: String) -> Self {
        for id in [ANA, BO] {
            sqlx::query(
                "INSERT INTO users (id, name, role, created_at) VALUES (?1, ?1, 'editor', 0)",
            )
            .bind(id)
            .execute(&pool)
            .await
            .unwrap();
        }
        Self { pool, site }
    }

    /// A page as an early release stored it: a root with an id of its own, the
    /// old spelling of a style, an old kind of block and settings of blocks that are
    /// gone.
    async fn page(&self, slug: &str) -> Page {
        let block = |kind: &str, text: &str, style: Value| Node {
            id: new_id(),
            kind: kind.into(),
            style: style.as_object().unwrap().clone(),
            text: Some(text.into()),
            binding: None,
            children: vec![],
        };
        let mut section = block("section", "", json!({ "paddingTop": "8px" }));
        section.text = None;
        section.children = vec![
            block("heading", "Opening hours", json!({ "fontSize": "20px" })),
            block("rich-text", "<p>Nine to five</p>", json!({})),
            block("text", "Closed on Monday", json!({})),
        ];
        let heading = section.children[0].id.clone();
        let mut tree = block("page", "", json!({}));
        tree.text = None;
        tree.children = vec![section, block("text", "Coffee €12", json!({}))];
        let seo = json!({
            "title": "Hours",
            "import": { "nodes": { heading: { "level": 2 }, new_id(): { "level": 3 } } },
        });
        let page = Page {
            id: new_id(),
            site_id: self.site.clone(),
            slug: slug.into(),
            title: "Hours".into(),
            tree,
            seo: seo.as_object().unwrap().clone(),
            updated_at: 0,
        };
        pages::create(&self.pool, page).await.unwrap()
    }

    async fn save(&self, target: &Target, by: &str, patch: Patch) -> Saved {
        let new = NewChange {
            site_id: &self.site,
            target,
            source: ChangeSource::User,
            patch,
            created_by: Some(by),
            ip: None,
            keep: true,
            built: &[],
            right: Right::Design,
        };
        let saved = changes::save(&self.pool, Asked::Here, new, Base::default()).await;
        saved.unwrap()
    }

    async fn undo(&self, target: &Target, id: &str) {
        let key = Key {
            site_id: &self.site,
            target,
            id,
        };
        let done = changes::undo(
            &self.pool,
            Asked::Here,
            key,
            Base::default(),
            Some(ANA),
            None,
        )
        .await;
        done.unwrap();
    }

    async fn standing(&self, target: &Target) -> Standing {
        let mut conn = self.pool.acquire().await.unwrap();
        standing::of(&mut conn, target).await.unwrap().unwrap()
    }

    async fn publish(&self, target: &Target, by: &str) -> String {
        let mut tx = begin_immediate(&self.pool).await.unwrap();
        let id = published::publish_in(&mut tx, target, Approval::Required, Some(by))
            .await
            .unwrap();
        tx.commit().await.unwrap();
        id
    }

    async fn put_back(&self, target: &Target) -> Result<published::PutBack, DbError> {
        let mut tx = begin_immediate(&self.pool).await.unwrap();
        let done = published::put_back_in(&mut tx, target, Some(ANA)).await?;
        tx.commit().await.unwrap();
        Ok(done)
    }

    async fn authors(&self, target: &Target) -> Vec<(String, i64)> {
        let mut conn = self.pool.acquire().await.unwrap();
        let mut all: Vec<_> = (pending::authors_in(&mut conn, target).await.unwrap())
            .into_iter()
            .map(|who| (who.user_id, who.edits))
            .collect();
        all.sort();
        all
    }

    async fn draft(&self, target: &Target) -> Doc {
        let mut conn = self.pool.acquire().await.unwrap();
        Doc::get_in(&mut conn, target).await.unwrap().unwrap()
    }

    async fn live(&self, target: &Target) -> String {
        let mut conn = self.pool.acquire().await.unwrap();
        let live = versions::live_snapshot_in(&mut conn, target).await.unwrap();
        live.unwrap().0.to_string()
    }

    async fn kinds(&self, target: &Target) -> Vec<(VersionKind, String)> {
        let all = versions::list(&self.pool, &self.site, target, 200).await;
        all.unwrap().into_iter().map(|v| (v.kind, v.name)).collect()
    }
}

fn set(id: &str, prop: &str, value: impl Into<Value>) -> Op {
    Op::Set {
        id: id.into(),
        prop: prop.into(),
        value: value.into(),
    }
}

/// A block that can be changed, moved and removed: any but the root.
fn blocks(doc: &Doc) -> Vec<(String, String, usize)> {
    fn walk(node: &gesso_core::changes::Node, out: &mut Vec<(String, String, usize)>) {
        for child in &node.children {
            out.push((child.id.clone(), child.kind.clone(), child.children.len()));
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    walk(&doc.node(), &mut out);
    out
}

#[tokio::test]
async fn undoing_every_edit_leaves_nothing_to_publish() {
    let desk = Desk::new().await;
    let mut dice = 7_u64;
    let mut roll = move |n: usize| {
        dice = dice
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (dice >> 33) as usize % n
    };
    for round in 0..12 {
        let page = desk.page(&format!("hours-{round}")).await;
        let target = Target::page(&page.id);
        desk.publish(&target, ANA).await;
        let live = desk.live(&target).await;
        let mut done = Vec::new();
        for n in 0..8 {
            let doc = desk.draft(&target).await;
            let all = blocks(&doc);
            let texts: Vec<_> = all.iter().filter(|b| b.1 != "section").collect();
            if texts.is_empty() {
                break;
            }
            let (id, _, _) = texts[roll(texts.len())];
            let op = match roll(5) {
                0 => set(id, "text", format!("Words {n}")),
                1 => Op::SetStyle {
                    id: id.clone(),
                    prop: "font-size".into(),
                    value: json!(format!("{}px", 10 + n)),
                },
                2 => Op::Move {
                    id: id.clone(),
                    parent: page.id.clone(),
                    index: 0,
                },
                3 => Op::Remove { id: id.clone() },
                _ => Op::Insert {
                    parent: page.id.clone(),
                    index: 0,
                    node: gesso_core::changes::Node {
                        id: new_id(),
                        kind: "text".into(),
                        props: [("text".to_owned(), json!("New"))].into(),
                        style: Default::default(),
                        content: None,
                        binding: None,
                        children: vec![],
                    },
                },
            };
            let saved = desk.save(&target, ANA, vec![op]).await;
            done.push(saved.change.unwrap().id);
            let now = desk.standing(&target).await;
            assert_eq!((now.public, now.pending), (true, Pending::Changes));
        }
        for id in done.iter().rev() {
            desk.undo(&target, id).await;
        }
        let now = desk.standing(&target).await;
        assert_eq!((now.public, now.pending), (true, Pending::None), "{round}");
        assert_eq!(desk.authors(&target).await, []);
        assert_eq!(desk.live(&target).await, live, "visitors saw none of it");
    }
}

#[tokio::test]
async fn a_name_and_an_address_count_as_a_change_until_they_are_back() {
    let desk = Desk::new().await;
    let page = desk.page("hours").await;
    let target = Target::page(&page.id);
    assert_eq!(desk.standing(&target).await, Standing::default());
    desk.publish(&target, ANA).await;
    let by = Author::user(ANA);
    let to = |title: &'static str| pages::rename(&desk.pool, &page.id, Some(title), None, &by);
    to("Times").await.unwrap();
    assert_eq!(desk.standing(&target).await.pending, Pending::Changes);
    assert_eq!(desk.authors(&target).await, [(ANA.to_owned(), 1)]);
    to("Hours").await.unwrap();
    assert_eq!(desk.standing(&target).await.pending, Pending::None);
    assert_eq!(desk.authors(&target).await, []);
}

#[tokio::test]
async fn back_to_live_is_one_change_that_can_be_undone() {
    let desk = Desk::new().await;
    let page = desk.page("hours").await;
    let target = Target::page(&page.id);
    let back = async |base: Base<'_>| {
        changes::back_to_live(
            &desk.pool,
            Asked::Here,
            &desk.site,
            &target,
            base,
            Some(BO),
            None,
        )
        .await
    };
    let err = back(Base::default()).await.unwrap_err();
    assert!(matches!(err, SaveError::Db(DbError::NotPublic)), "{err:?}");
    desk.publish(&target, ANA).await;
    // Nothing to do is no change.
    assert!(back(Base::default()).await.unwrap().change.is_none());

    let [section, price] = [0, 1].map(|n| page.tree.children[n].id.clone());
    let heading = page.tree.children[0].children[0].id.clone();
    desk.save(&target, ANA, vec![set(&price, "text", "Coffee €14")])
        .await;
    let ops = vec![
        set(&heading, "text", "Closed"),
        Op::Remove { id: price },
        Op::Move {
            id: heading,
            parent: page.id.clone(),
            index: 0,
        },
    ];
    desk.save(&target, ANA, ops).await;
    let by = Author::user(ANA);
    pages::rename(&desk.pool, &page.id, Some("Times"), Some("times"), &by)
        .await
        .unwrap();
    let edited = desk.draft(&target).await;

    // Somebody else has written since the page was opened.
    let stale = Base {
        revision: Some(1),
        client: Some("tab"),
        ..Base::default()
    };
    let err = back(stale).await.unwrap_err();
    assert!(matches!(err, SaveError::Clash(_)), "{err:?}");

    let done = back(Base::default()).await.unwrap().change.unwrap();
    assert_eq!(desk.standing(&target).await.pending, Pending::None);
    let Doc::Page(now) = desk.draft(&target).await else {
        unreachable!()
    };
    assert_eq!((now.title, now.slug), ("Hours".into(), "hours".into()));
    assert!(now.tree.children.iter().any(|child| child.id == section));
    let kept = desk.kinds(&target).await;
    assert_eq!(kept[0], (VersionKind::Safety, versions::BEFORE_LIVE.into()));

    desk.undo(&target, &done.id).await;
    let again = desk.draft(&target).await;
    assert_eq!(again.node(), edited.node());
    let (Doc::Page(again), Doc::Page(edited)) = (again, edited) else {
        unreachable!()
    };
    assert_eq!((again.title, again.slug), ("Times".into(), "times".into()));
    assert_eq!(again.seo["title"], edited.seo["title"]);
    assert_eq!(desk.standing(&target).await.pending, Pending::Changes);
}

#[tokio::test]
async fn the_old_version_goes_back_online_and_forth() {
    let desk = Desk::new().await;
    let page = desk.page("hours").await;
    let target = Target::page(&page.id);
    let price = page.tree.children[1].id.clone();
    let err = desk.put_back(&target).await.unwrap_err();
    assert!(matches!(err, DbError::NotPublic), "{err:?}");
    // From an import or an earlier release: online, and without a version.
    let mut conn = desk.pool.acquire().await.unwrap();
    published::publish_page_in(&mut conn, &page.id, Approval::Required)
        .await
        .unwrap();
    drop(conn);
    let first = desk.live(&target).await;
    let err = desk.put_back(&target).await.unwrap_err();
    assert!(matches!(err, DbError::NoEarlier), "{err:?}");

    desk.save(&target, ANA, vec![set(&price, "text", "Coffee €14")])
        .await;
    desk.save(&target, BO, vec![set(&price, "text", "Coffee €15")])
        .await;
    let by = Author::user(ANA);
    pages::rename(&desk.pool, &page.id, Some("Times"), Some("times"), &by)
        .await
        .unwrap();
    let two = [(ANA.to_owned(), 2), (BO.to_owned(), 1)];
    assert_eq!(desk.authors(&target).await, two);
    let version = desk.publish(&target, ANA).await;
    assert_eq!(desk.authors(&target).await, []);
    let second = desk.live(&target).await;
    let draft = desk.draft(&target).await;

    let done = desk.put_back(&target).await.unwrap();
    let marked = versions::list(&desk.pool, &desk.site, &target, 200).await;
    let marked: Vec<_> = marked.unwrap().into_iter().map(|v| v.put_back).collect();
    assert_eq!(marked.iter().filter(|put_back| **put_back).count(), 1);
    assert!(marked[0], "the newest one was online before");
    assert_eq!(done.left, version);
    assert_eq!(desk.live(&target).await, first);
    assert_eq!(desk.draft(&target).await, draft, "the draft stays");
    let now = desk.standing(&target).await;
    assert_eq!((now.public, now.pending), (true, Pending::Changes));
    assert_eq!(desk.authors(&target).await, two, "whose changes wait again");
    // The address of the version that left leads to the page.
    let to: String = sqlx::query_scalar("SELECT target_id FROM redirects WHERE source = 'times'")
        .fetch_one(&desk.pool)
        .await
        .unwrap();
    assert_eq!(to, page.id);

    desk.put_back(&target).await.unwrap();
    assert_eq!(desk.live(&target).await, second);
    assert_eq!(desk.standing(&target).await.pending, Pending::None);
    assert_eq!(desk.authors(&target).await, []);

    // Something else took the old address in the meantime.
    let other = desk.page("news").await;
    pages::rename(&desk.pool, &other.id, None, Some("hours"), &by)
        .await
        .unwrap_or(other.clone());
    sqlx::query("UPDATE pages SET slug = 'hours' WHERE id = ?")
        .bind(&other.id)
        .execute(&desk.pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM redirects")
        .execute(&desk.pool)
        .await
        .unwrap();
    desk.publish(&Target::page(&other.id), ANA).await;
    let err = desk.put_back(&target).await.unwrap_err();
    let DbError::Address(found) = err else {
        panic!("{err:?}")
    };
    assert_eq!(found.id, Some(other.id));
    assert_eq!(desk.live(&target).await, second, "nothing half done");
}

/// Dark values, states, classes and variants come in later releases. What is
/// kept here takes them as they are, so none of it has to be rewritten then.
#[tokio::test]
async fn what_later_releases_write_goes_back_and_forth_too() {
    let desk = Desk::new().await;
    let mut page = desk.page("hours").await;
    let target = Target::page(&page.id);
    let price = page.tree.children[1].id.clone();
    let later = json!({
        "color": "#111", "dark:color": "#eee", "hover:color": "#c30",
        "mobile:hover:color": "#a20", "animation": "rise 0.4s",
    });
    page.tree.children[1].style = later.as_object().unwrap().clone();
    let props = json!({ "classes": ["card"], "variant": "wide", "values": { "title": "Hi" } });
    page.seo["import"]["nodes"][&price] = props;
    // As a later release writes it: the rules of this one do not know the names.
    let write = async |page: &Page| {
        sqlx::query("UPDATE pages SET tree_json = ?, seo_json = ?, updated_at = ? WHERE id = ?")
            .bind(serde_json::to_string(&page.tree).unwrap())
            .bind(serde_json::to_string(&page.seo).unwrap())
            .bind(crate::now_ms())
            .bind(&page.id)
            .execute(&desk.pool)
            .await
            .unwrap();
    };
    write(&page).await;
    desk.publish(&target, ANA).await;
    let first = desk.live(&target).await;
    for key in ["dark:color", "mobile:hover:color", "animation", "variant"] {
        assert!(first.contains(key), "{key} is published as it was written");
    }
    let style = &mut page.tree.children[1].style;
    style.insert("dark:color".into(), json!("#ddd"));
    write(&page).await;
    assert_eq!(desk.standing(&target).await.pending, Pending::Changes);
    desk.publish(&target, ANA).await;
    let second = desk.live(&target).await;
    assert_ne!(second, first);
    desk.put_back(&target).await.unwrap();
    assert_eq!(desk.live(&target).await, first);
    desk.put_back(&target).await.unwrap();
    assert_eq!(desk.live(&target).await, second);
    assert_eq!(desk.standing(&target).await.pending, Pending::None);

    let look = r##"{"revision":4,"dark":{"ink":"#fff"},"classes":[{"name":"card"}]}"##;
    let mut conn = desk.pool.acquire().await.unwrap();
    appearances::keep_in(&mut conn, &desk.site, VersionKind::Published, look, None)
        .await
        .unwrap();
    drop(conn);
    let id = &appearances::list(&desk.pool, &desk.site).await.unwrap()[0].id;
    let mut conn = desk.pool.acquire().await.unwrap();
    let stored = appearances::document(&mut conn, &desk.site, id).await;
    assert_eq!(stored.unwrap().unwrap(), look);
}

#[tokio::test]
async fn an_item_goes_back_too() {
    let posts = posts(vec![
        field("title", FieldType::Text, json!({})),
        field("body", FieldType::LongText, json!({})),
    ])
    .await;
    let one = posts
        .add("one", ItemStatus::Draft, json!({ "title": "One" }))
        .await;
    let target = Target::item(&one.id);
    let (pool, site) = (posts.pool.clone(), posts.collection.site_id.clone());
    let desk = Desk::of(pool, site).await;
    desk.publish(&target, ANA).await;
    let first = desk.live(&target).await;
    let saved = desk
        .save(&target, BO, vec![set(&one.id, "title", "Two")])
        .await;
    assert_eq!(desk.standing(&target).await.pending, Pending::Changes);
    desk.undo(&target, &saved.change.unwrap().id).await;
    assert_eq!(desk.standing(&target).await.pending, Pending::None);
    desk.save(&target, BO, vec![set(&one.id, "title", "Two")])
        .await;
    desk.publish(&target, BO).await;
    desk.put_back(&target).await.unwrap();
    assert_eq!(desk.live(&target).await, first);
    assert_eq!(desk.standing(&target).await.pending, Pending::Changes);
    assert_eq!(desk.authors(&target).await, [(BO.to_owned(), 1)]);
    let base = Base::default();
    let back = changes::back_to_live(
        &desk.pool,
        Asked::Here,
        &desk.site,
        &target,
        base,
        Some(BO),
        None,
    );
    back.await.unwrap().change.unwrap();
    assert_eq!(desk.standing(&target).await.pending, Pending::None);
}

#[tokio::test]
async fn full_named_versions_never_stop_an_automatic_one() {
    let desk = Desk::new().await;
    let page = desk.page("hours").await;
    let target = Target::page(&page.id);
    let price = page.tree.children[1].id.clone();
    let name = async |name: String| {
        let new = NewNamed {
            site_id: &desk.site,
            target: &target,
            name: &name,
            author_id: None,
            ip: None,
        };
        versions::save_named(&desk.pool, Asked::Here, new).await
    };
    for n in 0..MAX_PER_TARGET {
        name(format!("v{n}")).await.unwrap();
    }
    let err = name("one more".into()).await.unwrap_err();
    let full = DbError::Validation(ValidationError::TooLong("versions"));
    assert_eq!(err.to_string(), full.to_string());
    let first = versions::list(&desk.pool, &desk.site, &target, 200)
        .await
        .unwrap()[0]
        .id
        .clone();
    for n in 0..MAX_PUBLISHED + 5 {
        let text = format!("Coffee €{n}");
        desk.save(&target, ANA, vec![set(&price, "text", text)])
            .await;
        desk.publish(&target, ANA).await;
        desk.save(&target, ANA, vec![set(&price, "text", format!("Tea {n}"))])
            .await;
        let base = Base::default();
        versions::restore(
            &desk.pool,
            Asked::Here,
            &desk.site,
            &target,
            &first,
            base,
            Some(ANA),
            None,
        )
        .await
        .unwrap();
    }
    let kinds = desk.kinds(&target).await;
    let count = |kind| kinds.iter().filter(|(k, _)| *k == kind).count() as i64;
    assert_eq!(count(VersionKind::Named), MAX_PER_TARGET);
    assert_eq!(count(VersionKind::Published), MAX_PUBLISHED);
    assert_eq!(count(VersionKind::Safety), MAX_SAFETY);

    // What is live and what was before cannot be deleted.
    let all = versions::list(&desk.pool, &desk.site, &target, 200)
        .await
        .unwrap();
    let live: Vec<_> = all
        .iter()
        .filter(|v| v.kind == VersionKind::Published)
        .collect();
    for (n, version) in live.iter().take(3).enumerate() {
        let (site, id) = (&desk.site, &version.id);
        let gone =
            versions::delete_for(&desk.pool, Asked::Here, site, &target, id, None, None).await;
        assert_eq!(gone.is_ok(), n == 2, "{n}: {gone:?}");
    }
}

#[tokio::test]
async fn suggestions_kept_in_a_row_have_one_copy() {
    let desk = Desk::new().await;
    let page = desk.page("hours").await;
    let target = Target::page(&page.id);
    let [a, b] = [1, 2].map(|n| page.tree.children[0].children[n].id.clone());
    let price = page.tree.children[1].id.clone();
    let keep = async |id: &str, text: &str| {
        let new = NewChange {
            site_id: &desk.site,
            target: &target,
            source: ChangeSource::Ai,
            patch: vec![set(id, "text", text)],
            created_by: Some(ANA),
            ip: None,
            keep: false,
            built: &[],
            right: Right::Design,
        };
        let id = changes::record(&desk.pool, Asked::Here, new)
            .await
            .unwrap()
            .id;
        let key = Key {
            site_id: &desk.site,
            target: &target,
            id: &id,
        };
        let kept = changes::keep(
            &desk.pool,
            Asked::Here,
            key,
            Base::default(),
            Some(ANA),
            None,
            Right::Design,
        )
        .await;
        kept.unwrap();
        id
    };
    desk.publish(&target, ANA).await;
    desk.save(&target, ANA, vec![set(&price, "text", "Coffee €13")])
        .await;
    let first = keep(&a, "One").await;
    keep(&b, "Two").await;
    let copies = async || {
        let kinds = desk.kinds(&target).await;
        kinds
            .iter()
            .filter(|(k, _)| *k == VersionKind::Safety)
            .count()
    };
    assert_eq!(copies().await, 1);
    desk.save(&target, ANA, vec![set(&price, "text", "Coffee €14")])
        .await;
    keep(&a, "Three").await;
    assert_eq!(copies().await, 2);
    // Whoever keeps a suggestion is its author, and it can be told apart.
    let mut conn = desk.pool.acquire().await.unwrap();
    let authors = pending::authors_in(&mut conn, &target).await.unwrap();
    assert!(authors
        .iter()
        .all(|who| who.user_id == ANA && who.agent.is_empty()));
    assert!(authors.iter().any(|who| who.change_id == first));
}

#[tokio::test]
async fn what_an_agent_wrote_stays_its_own_until_a_person_keeps_it() {
    let desk = Desk::new().await;
    let page = desk.page("hours").await;
    let target = Target::page(&page.id);
    let mut conn = desk.pool.acquire().await.unwrap();
    let change = new_id();
    let by = Author {
        user: Some(ANA),
        agent: Some("Claude"),
        suggestion: Some(&change),
        ..Author::default()
    };
    let mut next = page.clone();
    next.tree.children[1].text = Some("Coffee €14".into());
    pages::update_by(&mut conn, &next, &by, Right::Design)
        .await
        .unwrap();
    pending::mark_unread_in(&mut conn, &target, "Claude", &change)
        .await
        .unwrap();
    let now = standing::of(&mut conn, &target).await.unwrap().unwrap();
    assert_eq!(now.unread_by.as_deref(), Some("Claude"));
    let who = |all: Vec<Who>| {
        all.into_iter()
            .map(|w| (w.user_id, w.agent))
            .collect::<Vec<_>>()
    };
    let written = pending::authors_in(&mut conn, &target).await.unwrap();
    assert_eq!(who(written), [(ANA.into(), "Claude".into())]);
    pending::kept_in(&mut conn, &target, &change, BO)
        .await
        .unwrap();
    let kept = pending::authors_in(&mut conn, &target).await.unwrap();
    assert_eq!(who(kept), [(BO.into(), String::new())]);
    let now = standing::of(&mut conn, &target).await.unwrap().unwrap();
    assert_eq!(now.unread_by, None);
}

/// Whoever brings a text back, and however: it stays the text of the person who
/// wrote it.
#[tokio::test]
async fn the_authors_come_back_with_the_text() {
    let desk = Desk::new().await;
    let page = desk.page("hours").await;
    let target = Target::page(&page.id);
    let price = page.tree.children[1].id.clone();
    let heading = page.tree.children[0].children[0].id.clone();
    let words = "Coffee €14, and a second cup for nothing until noon";
    desk.publish(&target, ANA).await;
    let named = async |who: &[&str], why: &str| {
        let all: Vec<_> = desk.authors(&target).await;
        let all: Vec<_> = all.iter().map(|(user, _)| user.as_str()).collect();
        assert_eq!(all, who, "{why}");
    };
    let back = async || {
        let base = Base::default();
        let done = changes::back_to_live(
            &desk.pool,
            Asked::Here,
            &desk.site,
            &target,
            base,
            Some(ANA),
            None,
        )
        .await;
        done.unwrap().change.unwrap().id
    };
    let restore = async |id: &str| {
        let (site, base) = (&desk.site, Base::default());
        let done = versions::restore(
            &desk.pool,
            Asked::Here,
            site,
            &target,
            id,
            base,
            Some(ANA),
            None,
        )
        .await;
        done.unwrap();
    };
    let versions = async || {
        let all = versions::list(&desk.pool, &desk.site, &target, 200).await;
        all.unwrap()
    };

    desk.save(&target, BO, vec![set(&price, "text", words)])
        .await;
    named(&[BO], "written").await;
    let change = back().await;
    named(&[], "back to live").await;
    // Ana goes on, and only then takes it back.
    desk.undo(&target, &change).await;
    named(&[ANA, BO], "back to live undone").await;

    // As an editor undoes: with a save like any other.
    let old = vec![set(&price, "text", "Coffee €12")];
    desk.save(&target, ANA, old.clone()).await;
    named(&[], "typed what is live").await;
    desk.save(&target, ANA, vec![set(&price, "text", words)])
        .await;
    named(&[ANA, BO], "redone").await;

    // The copy from before the change, and a version from before the publish.
    back().await;
    let copy = versions()
        .await
        .into_iter()
        .find(|v| v.kind == VersionKind::Safety);
    restore(&copy.unwrap().id).await;
    named(&[ANA, BO], "copy restored").await;
    desk.publish(&target, ANA).await;
    named(&[], "published").await;
    desk.save(&target, ANA, old).await;
    desk.publish(&target, ANA).await;
    let first = versions().await;
    let first = first
        .iter()
        .filter(|v| v.kind == VersionKind::Published)
        .nth(1);
    restore(&first.unwrap().id).await;
    named(&[ANA, BO], "published version restored").await;

    // Only what is left of it counts.
    back().await;
    desk.save(
        &target,
        BO,
        vec![set(&heading, "text", "Closed for the whole summer")],
    )
    .await;
    desk.save(&target, ANA, vec![set(&price, "text", "Tea €3")])
        .await;
    named(&[ANA, BO], "both").await;
    desk.save(&target, ANA, vec![set(&heading, "text", "Opening hours")])
        .await;
    named(&[ANA], "Bo's heading is gone").await;

    // A block that is taken away with his text in it, and comes back.
    desk.save(
        &target,
        BO,
        vec![set(&heading, "text", "Closed for the whole summer")],
    )
    .await;
    let gone = desk
        .save(&target, ANA, vec![Op::Remove { id: heading }])
        .await;
    named(&[ANA], "removed").await;
    desk.undo(&target, &gone.change.unwrap().id).await;
    named(&[ANA, BO], "removal undone").await;
}

#[tokio::test]
async fn a_person_is_named_for_a_draft_from_before_anybody_noted_places() {
    let desk = Desk::new().await;
    let page = desk.page("hours").await;
    let target = Target::page(&page.id);
    let price = page.tree.children[1].id.clone();
    desk.publish(&target, ANA).await;
    // Times are kept in milliseconds, and only what is later counts.
    tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    desk.save(&target, BO, vec![set(&price, "text", "Coffee €14")])
        .await;
    sqlx::query("DELETE FROM text_authors")
        .execute(&desk.pool)
        .await
        .unwrap();
    assert_eq!(desk.authors(&target).await, [(BO.to_owned(), 1)]);
    // Also when somebody else goes on with it.
    desk.save(&target, ANA, vec![set(&price, "text", "Coffee €15")])
        .await;
    assert_eq!(
        desk.authors(&target).await,
        [(ANA.to_owned(), 1), (BO.to_owned(), 1)]
    );
}

/// Also of an item that nobody touched after it was made.
/// An import, or an app that saves and publishes in one step: the text is
/// online from the start, and with the date it had elsewhere.
#[tokio::test]
async fn whoever_made_an_item_that_was_online_at_once_is_no_news() {
    let posts = posts(vec![field("title", FieldType::Text, json!({}))]).await;
    let site = posts.collection.site_id.clone();
    let desk = Desk::of(posts.pool.clone(), site).await;
    let data = json!({ "title": "Soup" }).as_object().unwrap().clone();
    let live = LiveItem {
        slug: "soup".into(),
        data: data.clone(),
        published_at: 1_700_000_000_000,
        first_published_at: 1_700_000_000_000,
        ..LiveItem::default()
    };
    let item = Item {
        id: new_id(),
        collection_id: posts.collection.id.clone(),
        slug: "soup".into(),
        data,
        status: ItemStatus::Published,
        created_by: Some(ANA.into()),
        live: Some(Box::new(live)),
        ..Item::default()
    };
    let item = crate::items::create(&desk.pool, item).await.unwrap();
    let target = Target::item(&item.id);
    desk.save(&target, BO, vec![set(&item.id, "title", "Leek soup")])
        .await;
    assert_eq!(desk.authors(&target).await, [(BO.to_owned(), 1)]);
}

#[tokio::test]
async fn whoever_made_an_item_is_named_after_the_upgrade() {
    let text = |key| field(key, FieldType::Text, json!({}));
    let posts = posts(vec![text("title"), text("body")]).await;
    let site = posts.collection.site_id.clone();
    let desk = Desk::of(posts.pool.clone(), site).await;
    let data = json!({ "title": "Soup", "body": "With leeks" });
    let item = posts.add("soup", ItemStatus::Draft, data).await;
    let target = Target::item(&item.id);
    for sql in [
        "UPDATE items SET created_by = ?",
        // As it was before anybody noted authors.
        "DELETE FROM text_authors WHERE ? <> ''",
    ] {
        sqlx::query(sql)
            .bind(ANA)
            .execute(&desk.pool)
            .await
            .unwrap();
    }
    assert_eq!(desk.authors(&target).await, [(ANA.to_owned(), 1)]);
    desk.save(&target, BO, vec![set(&item.id, "title", "Leek soup")])
        .await;
    let both = [(ANA.to_owned(), 1), (BO.to_owned(), 1)];
    assert_eq!(desk.authors(&target).await, both);
    desk.publish(&target, BO).await;
    desk.save(&target, BO, vec![set(&item.id, "title", "Soup of leeks")])
        .await;
    assert_eq!(desk.authors(&target).await, [(BO.to_owned(), 1)]);
}

/// The version before is the one that this publish replaced, not any older one.
#[tokio::test]
async fn nothing_goes_back_online_after_a_page_was_taken_down() {
    let desk = Desk::new().await;
    let page = desk.page("hours").await;
    let target = Target::page(&page.id);
    let price = page.tree.children[1].id.clone();
    let say = async |words: &str| {
        desk.save(&target, ANA, vec![set(&price, "text", words)])
            .await;
        desk.publish(&target, ANA).await
    };
    let can = async |id: &str| {
        let mut conn = desk.pool.acquire().await.unwrap();
        versions::can_put_back_in(&mut conn, id).await.unwrap()
    };
    desk.publish(&target, ANA).await;
    let second = say("Coffee €14").await;
    assert!(can(&second).await);
    let mut conn = desk.pool.acquire().await.unwrap();
    published::unpublish_in(&mut conn, &target).await.unwrap();
    drop(conn);
    // The same text again, and a new one.
    for words in ["Coffee €14", "Coffee €15"] {
        let mut conn = desk.pool.acquire().await.unwrap();
        published::unpublish_in(&mut conn, &target).await.unwrap();
        drop(conn);
        let version = say(words).await;
        assert!(!can(&version).await, "{words}");
        let err = desk.put_back(&target).await.unwrap_err();
        assert!(matches!(err, DbError::NoEarlier), "{words}: {err:?}");
    }
}

/// The page of an early release is written in the spelling of today with the
/// first edit, and an undo does not bring the old one back.
#[tokio::test]
async fn a_plan_is_about_the_draft_again_when_an_edit_is_undone() {
    let desk = Desk::new().await;
    let page = desk.page("hours").await;
    let target = Target::page(&page.id);
    let mut conn = desk.pool.acquire().await.unwrap();
    let at = "2099-01-01T00:00:00.000Z";
    schedules::set_in(&mut conn, &target, ANA, at, i64::MAX)
        .await
        .unwrap();
    drop(conn);
    let text = &page.tree.children[1].id;
    let saved = desk
        .save(&target, BO, vec![set(text, "text", "Coffee €14")])
        .await;
    assert!(desk.standing(&target).await.older_plan);
    desk.undo(&target, &saved.change.unwrap().id).await;
    let now = desk.standing(&target).await;
    assert_eq!((now.pending, now.older_plan), (Pending::Planned, false));
    // It puts exactly this online, and nothing waits afterwards.
    schedules::run_due(&desk.pool, i64::MAX, || ())
        .await
        .unwrap();
    let now = desk.standing(&target).await;
    assert_eq!((now.public, now.pending), (true, Pending::None));
}

/// Publishing early ends a plan. Taking that back brings it back.
#[tokio::test]
async fn a_plan_comes_back_with_the_old_version() {
    let desk = Desk::new().await;
    let page = desk.page("hours").await;
    let target = Target::page(&page.id);
    let price = page.tree.children[1].id.clone();
    let soon = "2099-01-01T00:00:00.000Z";
    let early = async |due: i64| {
        let mut conn = desk.pool.acquire().await.unwrap();
        schedules::set_in(&mut conn, &target, BO, soon, due)
            .await
            .unwrap();
        let version = published::publish_in(&mut conn, &target, Approval::Required, Some(ANA));
        let version = version.await.unwrap();
        schedules::keep_with_in(&mut conn, &target, &version)
            .await
            .unwrap();
        schedules::cancel_in(&mut conn, &target).await.unwrap();
    };
    let planned = async || {
        let mut conn = desk.pool.acquire().await.unwrap();
        schedules::plan_in(&mut conn, &target).await.unwrap()
    };
    desk.publish(&target, ANA).await;
    desk.save(&target, BO, vec![set(&price, "text", "Coffee €14")])
        .await;
    early(i64::MAX).await;
    assert_eq!(planned().await, None);
    let done = desk.put_back(&target).await.unwrap();
    assert_eq!(done.plan, Some(Again::Planned(soon.into())));
    let plan = planned().await.unwrap();
    assert_eq!(plan.actor.as_deref(), Some(BO));
    schedules::run_due(&desk.pool, i64::MAX, || ())
        .await
        .unwrap();
    assert!(desk.live(&target).await.contains("€14"));

    desk.save(&target, BO, vec![set(&price, "text", "Coffee €15")])
        .await;
    early(1).await;
    let done = desk.put_back(&target).await.unwrap();
    assert_eq!(done.plan, Some(Again::Over(soon.into())));
    assert_eq!(planned().await, None);
}

#[tokio::test]
async fn a_restored_version_is_one_change_with_its_name_and_settings() {
    let desk = Desk::new().await;
    let page = desk.page("hours").await;
    let target = Target::page(&page.id);
    let price = page.tree.children[1].id.clone();
    let heading = page.tree.children[0].children[0].id.clone();
    let new = NewNamed {
        site_id: &desk.site,
        target: &target,
        name: "First",
        author_id: Some(ANA),
        ip: None,
    };
    let first = versions::save_named(&desk.pool, Asked::Here, new)
        .await
        .unwrap()
        .id;
    let restore = async || {
        let (site, base) = (&desk.site, Base::default());
        let done = versions::restore(
            &desk.pool,
            Asked::Here,
            site,
            &target,
            &first,
            base,
            Some(ANA),
            None,
        )
        .await;
        done.unwrap().change.map(|change| change.id)
    };
    let settle = async |id: &str, keep: bool| {
        let key = Key {
            site_id: &desk.site,
            target: &target,
            id,
        };
        let (base, by) = (Base::default(), Some(ANA));
        match keep {
            true => {
                changes::keep(&desk.pool, Asked::Here, key, base, by, None, Right::Design).await
            }
            false => changes::undo(&desk.pool, Asked::Here, key, base, by, None).await,
        }
    };
    let now = async || {
        let Doc::Page(page) = desk.draft(&target).await else {
            unreachable!()
        };
        let node = Doc::Page(page.clone()).node();
        (page.title, page.seo["title"].clone(), node)
    };
    let describe = async |title: &str, seo: &str| {
        let mut page = pages::get(&desk.pool, &page.id).await.unwrap().unwrap();
        page.title = title.into();
        page.seo.insert("title".into(), json!(seo));
        pages::update(&desk.pool, &page).await.unwrap();
    };
    assert_eq!(restore().await, None, "it says so already");
    let before = now().await;

    // Only the name and a setting differ: no block does.
    describe("Contact us", "Mine").await;
    let mine = now().await;
    let change = restore().await.expect("a change of its own");
    assert_eq!(now().await, before);
    settle(&change, false).await.unwrap();
    assert_eq!(now().await, mine);
    settle(&change, true).await.unwrap();
    assert_eq!(now().await, before);
    settle(&change, false).await.unwrap();
    assert_eq!(now().await, mine);

    // Blocks as well, and something was written and taken back in between.
    desk.save(&target, ANA, vec![set(&heading, "text", "My words")])
        .await;
    let mine = now().await;
    let change = restore().await.unwrap();
    for text in ["Coffee €20", "Coffee €12"] {
        desk.save(&target, ANA, vec![set(&price, "text", text)])
            .await;
    }
    settle(&change, false).await.unwrap();
    assert_eq!(now().await, mine);

    // What was written since stays: another name, another block.
    let change = restore().await.unwrap();
    describe("Later", "Hours").await;
    desk.save(&target, BO, vec![set(&price, "text", "Coffee €30")])
        .await;
    settle(&change, false).await.unwrap();
    let (title, seo, node) = now().await;
    assert_eq!((title.as_str(), &seo), ("Later", &json!("Mine")));
    assert!(serde_json::to_string(&node).unwrap().contains("Coffee €30"));

    // Somebody wrote in the same place: nothing of it is lost.
    let change = restore().await.unwrap();
    desk.save(&target, BO, vec![set(&heading, "text", "Words of Bo")])
        .await;
    let theirs = now().await;
    let refused = settle(&change, false).await.unwrap_err();
    assert!(
        matches!(refused, SaveError::Db(DbError::Conflict)),
        "{refused:?}"
    );
    assert_eq!(now().await, theirs);
}

#[tokio::test]
async fn a_version_whose_field_was_deleted_was_not_put_back() {
    let posts = posts(vec![
        field("title", FieldType::Text, json!({})),
        field("mood", FieldType::Text, json!({})),
    ])
    .await;
    let data = json!({ "title": "One", "mood": "calm" });
    let one = posts.add("one", ItemStatus::Draft, data).await;
    let target = Target::item(&one.id);
    let (pool, site) = (posts.pool.clone(), posts.collection.site_id.clone());
    let desk = Desk::of(pool, site).await;
    desk.publish(&target, ANA).await;
    let fields = crate::collections::list_fields(&desk.pool, &posts.collection.id).await;
    let mood = fields.unwrap().into_iter().find(|f| f.key == "mood");
    crate::collections::delete_field(&desk.pool, &mood.unwrap().id)
        .await
        .unwrap();
    desk.save(&target, ANA, vec![set(&one.id, "title", "Two")])
        .await;
    desk.publish(&target, ANA).await;
    let marks = async || {
        let all = versions::list(&desk.pool, &desk.site, &target, 200).await;
        let all: Vec<_> = all.unwrap().into_iter().map(|v| v.put_back).collect();
        all
    };
    assert_eq!(marks().await, [false, false, false]);
    desk.put_back(&target).await.unwrap();
    assert_eq!(marks().await, [true, false, false, false]);
}
