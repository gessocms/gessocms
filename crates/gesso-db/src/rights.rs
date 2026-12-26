//! On what grounds a page may be written.
//!
//! Every function that writes blocks takes a [`Right`], and there is no
//! default: a new way to write a page does not compile until somebody has
//! decided who may change its design that way. The rules are in
//! [`gesso_core::guard`].

use crate::DbError;
use futures_util::TryStreamExt;
use gesso_core::changes::{editor_page_tree, Node, Op, Patch};
use gesso_core::content::Page;
use gesso_core::guard::{self, NeedsDesign, Past};
use gesso_core::roles::{Access, Permission};
use sqlx::SqliteConnection;

#[derive(Debug, Clone, Copy)]
pub enum Right<'a> {
    /// The person may change the design. Nothing is compared.
    Design,
    /// The person may write. The page as it is stored is compared with the page
    /// as it would be.
    Content(Given<'a>),
    /// Whoever it is, for this reason. Nothing is compared.
    Allowed(Because),
}

/// What is known about a change besides its result.
#[derive(Debug, Clone, Copy, Default)]
pub struct Given<'a> {
    /// Ready-made sections that the server built for it.
    pub built: &'a [Node],
    /// Its steps.
    pub patch: &'a [Op],
}

/// Why nobody has to be asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Because {
    /// Title, address, settings or another file in the same place.
    NoLook,
    /// This page looked like this before.
    WasHere,
    /// The server made the blocks, from a layout of ours or a page of the site.
    ServerMade,
    /// It belongs to the header, the footer and the theme, which ask for
    /// [`Permission::ManageAppearance`].
    Appearance,
    /// It comes from the head office that the site belongs to. See
    /// [`crate::brand`].
    Brand,
    /// Tests, and data that a new installation starts with.
    Setup,
}

impl Right<'static> {
    /// What this person may do with the design.
    #[must_use]
    pub fn of(access: Access) -> Self {
        match access.can(Permission::Design) {
            true => Self::Design,
            false => Self::Content(Given::default()),
        }
    }
}

impl<'a> Right<'a> {
    /// The same right with what is known about one change.
    #[must_use]
    pub fn given(self, given: Given<'a>) -> Self {
        match self {
            Self::Content(_) => Self::Content(given),
            other => other,
        }
    }

    /// Whether a page may be stored that comes with its blocks.
    pub(crate) fn check_new(self, page: &Page) -> Result<(), DbError> {
        match self {
            Self::Design | Self::Allowed(_) => Ok(()),
            Self::Content(_) => Err(NeedsDesign::page(&page.id, &page.title).into()),
        }
    }

    /// Whether `before`, which is stored now, may become `after`.
    pub(crate) async fn check_in(
        self,
        conn: &mut SqliteConnection,
        before: &Page,
        after: &Page,
    ) -> Result<(), DbError> {
        let Self::Content(given) = self else {
            return Ok(());
        };
        if (&before.tree, before.seo.get("import")) == (&after.tree, after.seo.get("import")) {
            return Ok(());
        }
        let tree = |page: &Page| editor_page_tree(&page.id, &page.tree, &page.seo);
        let (before, after) = (tree(before), tree(after));
        let mut known = Past::built(given.built);
        let judge =
            |known: &Past| guard::needs_design_in_steps(&before, &after, given.patch, known);
        let Some(why) = judge(&known) else {
            return Ok(());
        };
        // Something is new here. It may have been on this page at another time.
        let mut open = guard::unexplained(&before, &after, &known);
        for step in given.patch {
            if let Op::Insert { node, .. } = step {
                ids_of(node, &mut open);
            }
        }
        // Newest first and one by one: what comes back mostly went just now.
        let mut kept = sqlx::query_scalar::<_, String>(
            "SELECT inverse_json FROM changes
             WHERE target_id = ? AND kept_seq IS NOT NULL ORDER BY kept_seq DESC",
        )
        .bind(&before.id)
        .fetch(&mut *conn);
        while let Some(raw) = kept.try_next().await? {
            if !open.iter().any(|id| raw.contains(id.as_str())) {
                continue;
            }
            let inverse: Patch = serde_json::from_str(&raw)?;
            let mut learned = false;
            for (parent, node) in guard::taken_away(&inverse) {
                learned |= known.learn(Some(&parent), &node, Some(&open));
            }
            if learned && judge(&known).is_none() {
                return Ok(());
            }
        }
        drop(kept);
        let mut versions = sqlx::query_scalar::<_, String>(
            "SELECT snapshot_json FROM versions
             WHERE target_kind = 'page' AND target_id = ? ORDER BY created_at DESC, id DESC",
        )
        .bind(&before.id)
        .fetch(conn);
        while let Some(raw) = versions.try_next().await? {
            if !open.iter().any(|id| raw.contains(id.as_str())) {
                continue;
            }
            let Some(tree) = version_tree(&before.id, &raw) else {
                continue;
            };
            if known.learn(None, &tree, Some(&open)) && judge(&known).is_none() {
                return Ok(());
            }
        }
        Err(why.into())
    }
}

fn ids_of(node: &Node, out: &mut std::collections::HashSet<String>) {
    out.insert(node.id.clone());
    for child in &node.children {
        ids_of(child, out);
    }
}

/// The blocks of a saved version. The oldest ones are the bare tree. `None` for
/// one that no longer reads as a page.
fn version_tree(page: &str, raw: &str) -> Option<Node> {
    let snapshot: serde_json::Map<String, serde_json::Value> = serde_json::from_str(raw).ok()?;
    let seo = snapshot.get("seo").and_then(serde_json::Value::as_object);
    let tree = match snapshot.get("tree") {
        Some(tree) => tree.clone(),
        None => serde_json::Value::Object(snapshot.clone()),
    };
    let tree = serde_json::from_value(tree).ok()?;
    Some(editor_page_tree(
        page,
        &tree,
        &seo.cloned().unwrap_or_default(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{self, Key, NewChange, SaveError};
    use crate::pages::{self, get, sample_tree};
    use crate::revisions::Base;
    use crate::sessions::Asked;
    use crate::{sites, test_pool, versions};
    use gesso_core::changes::ChangeSource;
    use gesso_core::content::{new_id, Site, Target};
    use serde_json::{json, Value};
    use sqlx::SqlitePool;

    const ROOT: &str = "01HSTVD10AAAAAAAAAAAAAAAT0";
    const TOP: &str = "01HSTVD10AAAAAAAAAAAAAAAT1";
    const TITLE: &str = "01HSTVD10AAAAAAAAAAAAAAAT2";
    const LEAD: &str = "01HSTVD10AAAAAAAAAAAAAAAT3";
    const END: &str = "01HSTVD10AAAAAAAAAAAAAAAT4";

    struct Desk {
        pool: SqlitePool,
        site: String,
        page: Target,
    }

    const WRITER: Right<'static> = Right::Content(Given {
        built: &[],
        patch: &[],
    });

    impl Desk {
        async fn new() -> Self {
            let pool = test_pool().await;
            let site = Site {
                id: new_id(),
                name: "Studio".into(),
                domain: "studio.test".into(),
                settings: Default::default(),
                created_at: 0,
            };
            let site = sites::create(&pool, site).await.unwrap().id;
            let tree = serde_json::from_value(json!({"id": ROOT, "kind": "page", "children": [
                {"id": TOP, "kind": "section", "style": {"padding": "64px"}, "children": [
                    {"id": TITLE, "kind": "heading", "style": {"color": "#112233"}, "text": "Hi"},
                    {"id": LEAD, "kind": "text", "text": "Bread"},
                ]},
                {"id": END, "kind": "section"},
            ]}));
            let page = Page {
                id: new_id(),
                site_id: site.clone(),
                slug: "about".into(),
                title: "About".into(),
                tree: tree.unwrap(),
                seo: Default::default(),
                updated_at: 0,
            };
            let page = Target::page(&pages::create(&pool, page).await.unwrap().id);
            Self { pool, site, page }
        }

        fn change<'a>(&'a self, right: Right<'a>, ops: Value) -> NewChange<'a> {
            // `$page` stands for the page, whose id is another one each time.
            let ops = ops.to_string().replace("$page", &self.page.id);
            NewChange {
                site_id: &self.site,
                target: &self.page,
                source: ChangeSource::User,
                patch: serde_json::from_str(&ops).unwrap(),
                built: &[],
                created_by: None,
                ip: None,
                keep: true,
                right,
            }
        }

        async fn save(&self, right: Right<'_>, ops: Value) -> Result<String, String> {
            let new = self.change(right, ops);
            match changes::save(&self.pool, Asked::Here, new, Base::default()).await {
                Ok(saved) => Ok(saved.change.unwrap().id),
                Err(SaveError::Db(err @ DbError::NeedsDesign(_))) => Err(err.to_string()),
                Err(err) => panic!("{err:?}"),
            }
        }

        async fn tree(&self) -> Value {
            let page = get(&self.pool, &self.page.id).await.unwrap().unwrap();
            serde_json::to_value(page.tree).unwrap()
        }

        /// A block at the top of the page, as an edit holds it.
        async fn block(&self, id: &str) -> Node {
            let page = get(&self.pool, &self.page.id).await.unwrap().unwrap();
            let tree = editor_page_tree(&page.id, &page.tree, &page.seo);
            tree.children
                .into_iter()
                .find(|node| node.id == id)
                .unwrap()
        }

        fn key<'a>(&'a self, id: &'a str) -> Key<'a> {
            Key {
                site_id: &self.site,
                target: &self.page,
                id,
            }
        }
    }

    fn red(id: &str) -> Value {
        json!({"op": "set_style", "id": id, "prop": "color", "value": "#ff0000"})
    }

    #[tokio::test]
    async fn a_refused_change_leaves_no_trace() {
        let desk = Desk::new().await;
        let before = desk.tree().await;
        let err = desk.save(WRITER, json!([red(TITLE)])).await.unwrap_err();
        assert!(err.contains("change how this looks: Heading “Hi”"), "{err}");
        assert_eq!(desk.tree().await, before);
        let left: i64 = sqlx::query_scalar(
            "SELECT (SELECT count(*) FROM changes) + (SELECT count(*) FROM audit_log)",
        )
        .fetch_one(&desk.pool)
        .await
        .unwrap();
        assert_eq!(left, 0);
        desk.save(Right::Design, json!([red(TITLE)])).await.unwrap();
    }

    #[tokio::test]
    async fn what_a_writer_took_away_can_come_back() {
        let desk = Desk::new().await;
        let node = desk.block(TOP).await;
        let old = get(&desk.pool, &desk.page.id).await.unwrap().unwrap();
        let away = json!([{"op": "remove", "id": TOP}]);
        let back = json!([{"op": "insert", "parent": "$page", "index": 0, "node": node}]);
        desk.save(WRITER, away.clone()).await.unwrap();
        desk.save(WRITER, back.clone()).await.unwrap();
        // The log forgets, the versions do not.
        desk.save(WRITER, away).await.unwrap();
        sqlx::query("DELETE FROM changes")
            .execute(&desk.pool)
            .await
            .unwrap();
        let err = desk.save(WRITER, back.clone()).await.unwrap_err();
        assert!(err.contains("add this here: Section “Hi”"), "{err}");
        let page = get(&desk.pool, &desk.page.id).await.unwrap().unwrap();
        let mut conn = desk.pool.acquire().await.unwrap();
        pages::update_by(&mut conn, &old, &Default::default(), Right::Design)
            .await
            .unwrap();
        versions::safety_in(&mut conn, &desk.site, &desk.page, None, "Before")
            .await
            .unwrap();
        pages::update_by(&mut conn, &page, &Default::default(), Right::Design)
            .await
            .unwrap();
        drop(conn);
        desk.save(WRITER, back).await.unwrap();
    }

    /// The inverse of a change passes through states that were never stored.
    #[tokio::test]
    async fn the_history_cannot_be_given_a_look() {
        let desk = Desk::new().await;
        let mut node = desk.block(TOP).await;
        // As a whole, this only takes a section away.
        desk.save(WRITER, json!([red(TOP), {"op": "remove", "id": TOP}]))
            .await
            .unwrap();
        // A suggestion that nobody kept says nothing about the page.
        let mut new = desk.change(WRITER, json!([red(END), {"op": "remove", "id": END}]));
        new.keep = false;
        changes::record(&desk.pool, Asked::Here, new).await.unwrap();
        node.style.insert("color".into(), json!("#ff0000"));
        let back = json!([{"op": "insert", "parent": "$page", "index": 0, "node": node}]);
        desk.save(WRITER, back).await.unwrap_err();
        desk.save(WRITER, json!([{"op": "remove", "id": END}]))
            .await
            .unwrap();
        let end = json!({"id": END, "kind": "section", "style": {"color": "#ff0000"}});
        let back = json!([{"op": "insert", "parent": "$page", "index": 0, "node": end}]);
        desk.save(WRITER, back).await.unwrap_err();
    }

    #[tokio::test]
    async fn keeping_asks_for_the_right_of_whoever_keeps() {
        let desk = Desk::new().await;
        let desk = &desk;
        let suggest = |ops: Value| {
            let mut new = desk.change(Right::Design, ops);
            new.keep = false;
            async move { changes::record(&desk.pool, Asked::Here, new).await }
        };
        let keep = |id: String, right| async move {
            let key = desk.key(&id);
            changes::keep(
                &desk.pool,
                Asked::Here,
                key,
                Base::default(),
                None,
                None,
                right,
            )
            .await
        };
        let id = suggest(json!([red(TITLE)])).await.unwrap().id;
        let err = keep(id.clone(), WRITER).await.unwrap_err();
        assert!(
            matches!(err, SaveError::Db(DbError::NeedsDesign(_))),
            "{err:?}"
        );
        keep(id.clone(), Right::Design).await.unwrap();
        // This look was accepted, so whoever may write can go back from it.
        let undone = changes::undo(
            &desk.pool,
            Asked::Here,
            desk.key(&id),
            Base::default(),
            None,
            None,
        );
        undone.await.unwrap();
        // A ready-made section stays known until somebody keeps it.
        let built = gesso_core::sections::all()["opening"]
            .build(&Default::default(), std::iter::empty())
            .unwrap();
        for known in [true, false] {
            let insert = json!([{"op": "insert", "parent": "$page", "index": 0, "node": built}]);
            let mut new = desk.change(WRITER, insert);
            new.keep = false;
            let one = std::slice::from_ref(&built);
            new.built = if known { one } else { &[] };
            let id = changes::record(&desk.pool, Asked::Here, new)
                .await
                .unwrap()
                .id;
            let kept = keep(id.clone(), WRITER).await;
            assert_eq!(kept.is_ok(), known, "{kept:?}");
            if known {
                desk.save(WRITER, json!([{"op": "remove", "id": built.id}]))
                    .await
                    .unwrap();
                sqlx::query("DELETE FROM changes")
                    .execute(&desk.pool)
                    .await
                    .unwrap();
            }
        }
    }

    #[tokio::test]
    async fn a_page_with_blocks_of_its_own_needs_the_right() {
        let desk = Desk::new().await;
        let page = Page {
            id: new_id(),
            slug: "new".into(),
            title: "New".into(),
            tree: sample_tree(),
            ..get(&desk.pool, &desk.page.id).await.unwrap().unwrap()
        };
        let mut conn = desk.pool.acquire().await.unwrap();
        let err = pages::create_in(&mut conn, page.clone(), WRITER)
            .await
            .unwrap_err();
        assert!(matches!(err, DbError::NeedsDesign(_)));
        let made = Right::Allowed(Because::ServerMade);
        pages::create_in(&mut conn, page, made).await.unwrap();
    }
}
