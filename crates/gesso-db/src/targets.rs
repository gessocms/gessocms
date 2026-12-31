//! Pages and items behind one face. History, reviews, schedules, comments and
//! conflict handling work on a [`Doc`] and do not ask which of the two it is.

use crate::revisions::Author;
use crate::{items, pages, DbError, Right};
use gesso_core::changes::{
    apply_inverse_mut, apply_inverse_to_editor_page, apply_mut, apply_to_editor_page,
    editor_page_tree, same_page, ChangeError, Node, Op, Patch,
};
use gesso_core::content::value::MAX_TEXT;
use gesso_core::content::{Item, Page, Problem, Target, TargetKind, ValidationError};
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::collections::HashSet;

/// SQL for what an item is called, with `i` as the item and `c` as its
/// collection: the text of the title field, or else the slug.
macro_rules! item_title {
    () => {
        "coalesce(nullif(trim(json_extract(i.data_json, '$.' || c.title_field)), ''), i.slug)"
    };
}
pub(crate) use item_title;

/// The same from a row `d` of `draft_items`, which is found without a look at
/// long texts. It has `{}` for a value that is too long for it.
macro_rules! short_title {
    () => {
        "coalesce(nullif(trim(iif(
             json_extract(d.short_json, '$.' || c.title_field) = '{}',
             (SELECT json_extract(i.data_json, '$.' || c.title_field)
              FROM items i WHERE i.id = d.item_id),
             json_extract(d.short_json, '$.' || c.title_field))), ''), d.slug)"
    };
}
pub(crate) use short_title;

/// The same of what visitors see.
macro_rules! live_title {
    () => {
        "coalesce(nullif(trim(json_extract(i.published_data_json, '$.' || c.title_field)), ''),
                  i.published_slug)"
    };
}
pub(crate) use live_title;

/// SQL for the pages and items whose ids the query `of` selects, with the site
/// they belong to and what they are called, for `WITH targets AS (…)`. It looks
/// up each of these ids, so it costs by them and not by the size of the site:
/// the plus signs keep SQLite from going through a whole site for a condition
/// on these columns.
pub fn targets(of: &str) -> String {
    format!(
        "SELECT 'page' AS kind, id, +site_id AS site_id, +collection_id AS collection_id, title,
                updated_at, +deleted_at AS deleted_at
         FROM pages WHERE id IN ({of})
         UNION ALL
         SELECT 'item', i.id, c.site_id, +i.collection_id, {}, i.updated_at, +i.deleted_at
         FROM items i CROSS JOIN collections c ON c.id = i.collection_id WHERE i.id IN ({of})",
        item_title!()
    )
}

/// The stored draft of a page or an item.
#[derive(Debug, Clone, PartialEq)]
pub enum Doc {
    Page(Box<Page>),
    Item { site_id: String, item: Box<Item> },
}

/// What lists and messages say about a page or an item.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct Info {
    pub site_id: String,
    pub collection_id: Option<String>,
    pub slug: String,
    pub title: String,
    pub published: bool,
    pub deleted: bool,
    pub revision: i64,
}

/// Also finds what is in the trash.
pub async fn info_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<Info>, DbError> {
    let sql = match target.kind {
        TargetKind::Page => {
            "SELECT site_id, collection_id, slug, title, published_at IS NOT NULL AS published,
                    deleted_at IS NOT NULL AS deleted, revision
             FROM pages WHERE id = ?"
        }
        TargetKind::Item => concat!(
            "SELECT c.site_id, i.collection_id, i.slug, ",
            item_title!(),
            " AS title, i.published_at IS NOT NULL AS published,
                    i.deleted_at IS NOT NULL AS deleted, i.revision
             FROM items i JOIN collections c ON c.id = i.collection_id WHERE i.id = ?"
        ),
    };
    Ok(sqlx::query_as(sql)
        .bind(&target.id)
        .fetch_optional(conn)
        .await?)
}

/// Whether `id` is a page or an item. `None` when it is neither.
pub async fn find_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Target>, DbError> {
    let kind: Option<String> = sqlx::query_scalar(
        "SELECT 'page' FROM pages WHERE id = ?1 UNION ALL SELECT 'item' FROM items WHERE id = ?1",
    )
    .bind(id)
    .fetch_optional(conn)
    .await?;
    kind.map(|kind| {
        Ok(Target {
            kind: kind.parse()?,
            id: id.to_owned(),
        })
    })
    .transpose()
}

impl Doc {
    /// `None` when it does not exist or is in the trash.
    pub async fn get_in(
        conn: &mut SqliteConnection,
        target: &Target,
    ) -> Result<Option<Self>, DbError> {
        match target.kind {
            TargetKind::Page => Ok(pages::get_in(conn, &target.id)
                .await?
                .map(|p| Self::Page(Box::new(p)))),
            TargetKind::Item => {
                let Some(item) = items::get_in(conn, &target.id).await? else {
                    return Ok(None);
                };
                let site_id = sqlx::query_scalar("SELECT site_id FROM collections WHERE id = ?")
                    .bind(&item.collection_id)
                    .fetch_one(conn)
                    .await?;
                let item = Box::new(item);
                Ok(Some(Self::Item { site_id, item }))
            }
        }
    }

    /// [`Doc::get_in`], or `None` when it belongs to another site.
    pub async fn get_in_site(
        conn: &mut SqliteConnection,
        site_id: &str,
        target: &Target,
    ) -> Result<Option<Self>, DbError> {
        let doc = Self::get_in(conn, target).await?;
        Ok(doc.filter(|d| d.site_id() == site_id))
    }

    pub fn target(&self) -> Target {
        match self {
            Self::Page(p) => Target::page(&p.id),
            Self::Item { item, .. } => Target::item(&item.id),
        }
    }

    pub fn id(&self) -> &str {
        match self {
            Self::Page(p) => &p.id,
            Self::Item { item, .. } => &item.id,
        }
    }

    pub fn site_id(&self) -> &str {
        match self {
            Self::Page(p) => &p.site_id,
            Self::Item { site_id, .. } => site_id,
        }
    }

    /// The tree that patches are written for.
    pub fn node(&self) -> Node {
        match self {
            Self::Page(p) => editor_page_tree(&p.id, &p.tree, &p.seo),
            Self::Item { item, .. } => item.node(),
        }
    }

    /// Apply a patch from an editor and return its inverse. A patch whose
    /// inverse fails structure checks could never be undone (and would block
    /// the undo of every earlier change), so it is refused.
    pub fn apply(&mut self, ops: &[Op]) -> Result<Patch, DbError> {
        match self {
            Self::Page(p) => {
                let (tree, seo, inverse) =
                    apply_to_editor_page(&p.id, &p.tree, &p.seo, ops).map_err(patch_err)?;
                apply_inverse_to_editor_page(&p.id, &tree, &seo, &inverse).map_err(patch_err)?;
                (p.tree, p.seo) = (tree, seo);
                Ok(inverse)
            }
            Self::Item { item, .. } => {
                let mut node = item.node();
                let inverse = apply_mut(&mut node, ops).map_err(|err| item_patch_err(err, ops))?;
                item.set_node(&node);
                Ok(inverse)
            }
        }
    }

    /// Apply a stored inverse. Its content was here before, so the caps on what
    /// a person can send do not apply.
    pub fn apply_inverse(&mut self, ops: &[Op]) -> Result<Patch, DbError> {
        match self {
            Self::Page(p) => {
                let (tree, seo, inverse) =
                    apply_inverse_to_editor_page(&p.id, &p.tree, &p.seo, ops).map_err(patch_err)?;
                (p.tree, p.seo) = (tree, seo);
                Ok(inverse)
            }
            Self::Item { item, .. } => {
                let mut node = item.node();
                let inverse = apply_inverse_mut(&mut node, ops).map_err(patch_err)?;
                item.set_node(&node);
                Ok(inverse)
            }
        }
    }

    /// Whether this draft could be stored.
    pub async fn check_in(&self, conn: &mut SqliteConnection) -> Result<(), DbError> {
        match self {
            Self::Page(p) => Ok(p.validate()?),
            Self::Item { item, .. } => items::check_in(conn, item).await,
        }
    }

    /// Whether this could take the place of `before`, which is what is stored:
    /// what storing it asks, with nothing written.
    pub async fn could_replace_in(
        &self,
        conn: &mut SqliteConnection,
        before: &Self,
    ) -> Result<(), DbError> {
        self.check_in(conn).await?;
        match (self, before) {
            (Self::Page(page), Self::Page(before)) => {
                crate::parts::check_in(conn, page, Some(before)).await?;
                crate::addons::check_in(conn, page, Some(before)).await
            }
            _ => Ok(()),
        }
    }

    /// Replace the stored draft and record who did it. `self` must have been
    /// read on `conn` in the same transaction. The fields of an item hold no
    /// look, so `right` is only for pages.
    pub async fn update_in(
        &self,
        conn: &mut SqliteConnection,
        by: &Author<'_>,
        right: Right<'_>,
    ) -> Result<Self, DbError> {
        Ok(match self {
            Self::Page(p) => Self::Page(Box::new(pages::update_by(conn, p, by, right).await?)),
            Self::Item { site_id, item } => Self::Item {
                site_id: site_id.clone(),
                item: Box::new(items::update_by(conn, item, by).await?),
            },
        })
    }

    /// This with the content that visitors see. `None` when they see nothing.
    pub async fn live_in(&self, conn: &mut SqliteConnection) -> Result<Option<Self>, DbError> {
        Ok(match self {
            Self::Page(p) => {
                let Some(live) = crate::published::page_in(conn, &p.id).await? else {
                    return Ok(None);
                };
                Some(Self::Page(Box::new(Page {
                    slug: live.slug,
                    title: live.title,
                    tree: serde_json::from_value(live.tree)?,
                    seo: live.seo,
                    ..(**p).clone()
                })))
            }
            Self::Item { site_id, item } => item.live.as_ref().map(|live| Self::Item {
                site_id: site_id.clone(),
                item: Box::new(Item {
                    slug: live.slug.clone(),
                    data: live.data.clone(),
                    seo: live.seo.clone(),
                    ..(**item).clone()
                }),
            }),
        })
    }

    /// The patch that gives this the blocks or fields of `to`.
    pub fn patch_to(&self, to: &Self) -> Patch {
        match (self, to) {
            (Self::Item { item, .. }, Self::Item { item: to, .. }) => item.patch_to(to),
            _ => gesso_core::changes::patch_to(&self.node(), &to.node()),
        }
    }

    /// This with the blocks or fields `ids` as `then` has them.
    pub(crate) fn with(&self, then: &Self, ids: &[String]) -> Result<Self, DbError> {
        let (now, then) = (self.node(), then.node());
        let ids: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let next = match self {
            Self::Page(_) => gesso_core::pick::put_back(&now, &then, &ids),
            Self::Item { .. } => {
                let mut next = now.clone();
                next.props.retain(|key, _| !ids.contains(key.as_str()));
                let back = then.props.into_iter();
                next.props
                    .extend(back.filter(|(key, _)| ids.contains(key.as_str())));
                next
            }
        };
        let mut out = self.clone();
        if next != now {
            out.apply_inverse(&gesso_core::changes::patch_to(&now, &next))?;
        }
        Ok(out)
    }

    /// What a patch of a page does not reach: its name, address and settings.
    /// Everything about an item is in its patches.
    pub(crate) fn beside(&self) -> Option<Value> {
        match self {
            Self::Page(p) => Some(json!({ "title": p.title, "slug": p.slug, "seo": p.seo })),
            Self::Item { .. } => None,
        }
    }

    /// Take over what [`Doc::beside`] gave. The settings of single blocks stay.
    pub(crate) fn set_beside(&mut self, beside: Value) {
        let Self::Page(p) = self else { return };
        if let Some(title) = beside["title"].as_str() {
            p.title = title.to_owned();
        }
        if let Some(slug) = beside["slug"].as_str() {
            p.slug = slug.to_owned();
        }
        if let Value::Object(mut seo) = beside["seo"].clone() {
            let blocks = gesso_core::changes::extras_from_seo(&p.seo);
            gesso_core::changes::extras_into_seo(&mut seo, &blocks);
            p.seo = seo;
        }
    }

    /// Put `to` in the place of `from`, both from [`Doc::beside`]. What says
    /// something else than `from` by now was written since, and stays.
    pub(crate) fn swap_beside(&mut self, from: &Value, to: &Value) {
        let Self::Page(p) = self else { return };
        for (field, key) in [(&mut p.title, "title"), (&mut p.slug, "slug")] {
            if let (true, Some(value)) = (from[key] == **field, to[key].as_str()) {
                *field = value.to_owned();
            }
        }
        // The settings of single blocks belong to the blocks.
        let blocks = gesso_core::changes::extras_from_seo(&p.seo);
        let own = |seo: &Value| {
            let mut seo = seo.as_object().cloned().unwrap_or_default();
            gesso_core::changes::extras_into_seo(&mut seo, &Default::default());
            seo
        };
        let mut seo = own(&Value::Object(std::mem::take(&mut p.seo)));
        let (from, to) = (own(&from["seo"]), own(&to["seo"]));
        for key in from.keys().chain(to.keys()) {
            if seo.get(key) == from.get(key) {
                match to.get(key) {
                    Some(value) => seo.insert(key.clone(), value.clone()),
                    None => seo.remove(key),
                };
            }
        }
        gesso_core::changes::extras_into_seo(&mut seo, &blocks);
        p.seo = seo;
    }

    /// Content of a saved version.
    pub fn snapshot(&self) -> Value {
        match self {
            Self::Page(p) => pages::snapshot(p),
            Self::Item { item, .. } => items::snapshot(item),
        }
    }

    /// Whether a stored snapshot says the same, in whatever spelling.
    pub(crate) fn says(&self, snapshot: &Value) -> bool {
        let Self::Page(page) = self else {
            return self.snapshot() == *snapshot;
        };
        let tree = snapshot.get("tree").map(serde::Deserialize::deserialize);
        let (Some(Ok(tree)), Some(Value::Object(seo))) = (tree, snapshot.get("seo")) else {
            return false;
        };
        let is = |key: &str, own: &str| snapshot.get(key).and_then(Value::as_str) == Some(own);
        is("title", &page.title)
            && is("slug", &page.slug)
            && same_page(&page.id, (&tree, seo), (&page.tree, &page.seo))
    }

    /// Take over the content of a saved version. The address stays as it is.
    /// Fields that the collection no longer has are left out.
    pub async fn load_in(
        &mut self,
        conn: &mut SqliteConnection,
        snapshot: Value,
    ) -> Result<(), DbError> {
        let Value::Object(mut map) = snapshot else {
            return Err(bad_snapshot());
        };
        let title = match (&map.get("tree"), map.get("title")) {
            (Some(_), Some(Value::String(title))) => Some(title.clone()),
            _ => None,
        };
        let mut object = |key| match map.remove(key) {
            Some(Value::Object(map)) => Ok(Some(map)),
            None => Ok(None),
            Some(_) => Err(bad_snapshot()),
        };
        match self {
            Self::Page(p) => {
                p.seo = object("seo")?.unwrap_or_default();
                // The oldest snapshots are the bare tree.
                let tree = object("tree")?.unwrap_or(map);
                p.tree = serde_json::from_value(Value::Object(tree))?;
                // Snapshots from before 0055 do not have it.
                p.title = title.unwrap_or_else(|| p.title.clone());
                p.validate()?;
            }
            Self::Item { item, .. } => {
                item.seo = object("seo")?.unwrap_or_default();
                let mut data: Map<String, Value> = object("data")?.ok_or_else(bad_snapshot)?;
                let fields = crate::collections::list_fields_on(conn, &item.collection_id).await?;
                data.retain(|key, value| {
                    fields.iter().any(|f| {
                        f.key == *key
                            && gesso_core::content::value::check_draft(
                                std::slice::from_ref(f),
                                &Map::from_iter([(key.clone(), value.clone())]),
                            )
                            .is_empty()
                    })
                });
                item.data = data;
            }
        }
        Ok(())
    }
}

fn bad_snapshot() -> DbError {
    DbError::Validation(ValidationError::Empty("snapshot"))
}

/// Like [`patch_err`], but says which field holds too much.
fn item_patch_err(err: ChangeError, ops: &[Op]) -> DbError {
    let long = ops.iter().find_map(|op| match op {
        Op::Set { prop, value, .. } if value.as_str().is_some_and(|s| s.len() > MAX_TEXT) => {
            Some(prop)
        }
        _ => None,
    });
    match long {
        Some(field) => DbError::Validation(ValidationError::Item(vec![Problem::new(
            field.trim_start_matches('$'),
            "too_long",
            "This text is too long.",
        )])),
        None => patch_err(err),
    }
}

fn patch_err(err: ChangeError) -> DbError {
    DbError::Validation(ValidationError::InvalidPatch(err.reason()))
}
