//! What pages show from collections: checking new bindings against the fields
//! there are, and keeping them right when a field gets a new key.

use crate::revisions::Author;
use crate::rights::{Because, Right};
use crate::targets::Doc;
use crate::{collections, pages, DbError};
use gesso_core::blocks::{self, Looks};
use gesso_core::changes::{Node, Op};
use gesso_core::content::{Binding, Schema, Shape, Target};
use gesso_core::design::{self, Design};
use gesso_core::parts::SHARED;
use serde_json::{Map, Value};
use sqlx::SqliteConnection;
use std::collections::BTreeSet;

/// Every collection of a site with its fields.
pub async fn schema_in(conn: &mut SqliteConnection, site_id: &str) -> Result<Schema, DbError> {
    let mut out = Schema::default();
    for collection in collections::list_in(conn, site_id).await? {
        let fields = collections::list_fields_on(conn, &collection.id).await?;
        out.collections.push(Shape { collection, fields });
    }
    Ok(out)
}

/// Slug of the collection whose items this page lays out, if it is a template.
pub async fn template_of(
    conn: &mut SqliteConnection,
    page_id: &str,
) -> Result<Option<String>, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT c.slug FROM pages p JOIN collections c ON c.id = p.collection_id
         WHERE p.id = ? AND p.page_kind = 'item_template'",
    )
    .bind(page_id)
    .fetch_optional(conn)
    .await?)
}

/// Refuse a patch that connects a node to something that does not exist or
/// cannot be shown there. `doc` already has the patch applied. Bindings the
/// patch does not touch are not looked at: a field that was deleted since must
/// not stop work on the rest of the page.
pub async fn check_patch_in(
    conn: &mut SqliteConnection,
    doc: &Doc,
    patch: &[Op],
) -> Result<(), DbError> {
    let root = doc.node();
    let mut new: Vec<(&str, &Binding)> = Vec::new();
    for op in patch {
        match op {
            Op::SetBinding {
                id,
                binding: Some(binding),
            } => {
                let kind = find(&root, id).map_or("", |n| n.kind.as_str());
                new.push((kind, binding));
            }
            Op::Insert { node, .. } => collect(node, &mut new),
            _ => {}
        }
    }
    if new.is_empty() {
        return Ok(());
    }
    let refuse = |message| DbError::Refused {
        field: "binding",
        message,
    };
    let schema = schema_in(conn, doc.site_id()).await?;
    let template = template_of(conn, doc.id()).await?;
    for (kind, binding) in &new {
        schema
            .check(kind, binding, template.as_deref())
            .map_err(refuse)?;
    }
    let paginated = |b: &Binding| b.list.as_ref().is_some_and(|l| l.per_page.is_some());
    if new.iter().any(|(_, b)| paginated(b)) {
        let mut all = Vec::new();
        collect(&root, &mut all);
        if all.iter().filter(|(_, b)| paginated(b)).count() > 1 {
            return Err(refuse(
                "Another list on this page is already spread over several pages.".into(),
            ));
        }
    }
    Ok(())
}

/// Refuse a patch that uses a name the design of the site does not have: the
/// style would do nothing, and nobody would see why. `doc` is the draft before
/// it. What stands there already may be moved and copied.
pub async fn check_names_in(
    conn: &mut SqliteConnection,
    doc: &Doc,
    patch: &[Op],
) -> Result<(), DbError> {
    let mut new = Names::default();
    let mut looks = Vec::new();
    for op in patch {
        match op {
            Op::SetStyle { value, .. } => new.style(value),
            Op::Set { id, prop, value } if prop == "look" || prop == SHARED => {
                looks.push((id, prop, value));
            }
            Op::Set { prop, value, .. } if prop == "classes" => new.classes(value),
            Op::Insert { node, .. } => new.add(node),
            _ => {}
        }
    }
    if new.is_empty() && looks.is_empty() {
        return Ok(());
    }
    let root = doc.node();
    for (id, prop, value) in looks {
        let added = patch.iter().find_map(|op| match op {
            Op::Insert { node, .. } => find(node, id),
            _ => None,
        });
        if let Some(node) = find(&root, id).or(added) {
            match prop == SHARED {
                true => new.shared(&node.kind, value),
                false => new.look(&node.kind, value),
            }
        }
    }
    check_new_names_in(conn, doc.site_id(), new, Some(&root)).await
}

/// [`check_names_in`] for the blocks that a new draft starts with. Those that
/// stand in `source` may be copied as they are.
pub async fn check_copy_in(
    conn: &mut SqliteConnection,
    site: &str,
    blocks: &Node,
    source: Option<&Doc>,
) -> Result<(), DbError> {
    let mut new = Names::default();
    new.add(blocks);
    let source = source.map(Doc::node);
    check_new_names_in(conn, site, new, source.as_ref()).await
}

async fn check_new_names_in(
    conn: &mut SqliteConnection,
    site: &str,
    new: Names<'_>,
    there: Option<&Node>,
) -> Result<(), DbError> {
    if new.is_empty() {
        return Ok(());
    }
    let own: Option<String> = sqlx::query_scalar(
        "SELECT json_extract(document, '$.design') FROM site_appearance WHERE site_id = ?",
    )
    .bind(site)
    .fetch_optional(conn)
    .await?
    .flatten();
    let own: Design = match own {
        Some(own) => serde_json::from_str(&own)?,
        None => Design::default(),
    };
    let mut known = Names::default();
    if let Some(root) = there {
        known.add(root);
    }
    let mut variables = new.variables.difference(&known.variables);
    let mut looks = new.looks.difference(&known.looks);
    let gone = variables
        .find(|name| !own.names_variable(name))
        .map(|name| ("style", *name));
    let gone = gone.or_else(|| {
        let gone = looks.find(|(family, id)| own.look(*family, id).is_none());
        gone.map(|(family, id)| match family {
            Looks::Block => ("classes", *id),
            Looks::Text | Looks::Button => ("look", *id),
        })
    });
    match gone {
        Some((field, name)) => Err(DbError::Refused {
            field,
            message: format!("There is no \"{name}\" in the design of this site."),
        }),
        None => Ok(()),
    }
}

/// Names of the design that blocks use.
#[derive(Default)]
struct Names<'a> {
    variables: BTreeSet<&'a str>,
    /// Text, button and block styles.
    looks: BTreeSet<(Looks, &'a str)>,
}

impl<'a> Names<'a> {
    fn is_empty(&self) -> bool {
        self.variables.is_empty() && self.looks.is_empty()
    }

    fn style(&mut self, value: &'a Value) {
        let css = value.as_str().unwrap_or_default();
        self.variables.extend(design::variables(css));
    }

    fn look(&mut self, kind: &str, id: &'a Value) {
        let family = blocks::block(kind).and_then(|block| block.looks);
        self.looks.extend(family.zip(id.as_str()));
    }

    fn classes(&mut self, ids: &'a Value) {
        let ids = ids.as_str().unwrap_or_default().split(' ');
        let ids = ids.filter(|id| !id.is_empty());
        self.looks.extend(ids.map(|id| (Looks::Block, id)));
    }

    /// What a block of a shared part wears in the other looks of the part.
    fn shared(&mut self, kind: &str, shared: &'a Value) {
        for look in shared["looks"]
            .as_object()
            .into_iter()
            .flat_map(Map::values)
        {
            let style = look["style"].as_object().into_iter();
            style.flat_map(Map::values).for_each(|v| self.style(v));
            self.classes(&look["classes"]);
            self.look(kind, &look["look"]);
        }
    }

    fn add(&mut self, node: &'a Node) {
        if let Some(shared) = node.props.get(SHARED) {
            self.shared(&node.kind, shared);
        }
        node.style.values().for_each(|value| self.style(value));
        if let Some(classes) = node.props.get("classes") {
            self.classes(classes);
        }
        if let Some(look) = node.props.get("look") {
            self.look(&node.kind, look);
        }
        node.children.iter().for_each(|child| self.add(child));
    }
}

fn find<'a>(node: &'a Node, id: &str) -> Option<&'a Node> {
    if node.id == id {
        return Some(node);
    }
    node.children.iter().find_map(|c| find(c, id))
}

fn collect<'a>(node: &'a Node, out: &mut Vec<(&'a str, &'a Binding)>) {
    if let Some(binding) = &node.binding {
        out.push((&node.kind, binding));
    }
    for child in &node.children {
        collect(child, out);
    }
}

/// Change every binding inside stored JSON. True when one changed.
fn rewrite(value: &mut Value, change: &(dyn Fn(&mut Binding) -> bool + Sync)) -> bool {
    match value {
        Value::Object(map) => {
            let mut hit = false;
            for (key, value) in map {
                let binding = (key == "binding" && value.is_object())
                    .then(|| serde_json::from_value::<Binding>(value.clone()).ok())
                    .flatten();
                match binding {
                    Some(mut binding) => {
                        if change(&mut binding) {
                            if let Ok(next) = serde_json::to_value(&binding) {
                                *value = next;
                                hit = true;
                            }
                        }
                    }
                    None => hit |= rewrite(value, change),
                }
            }
            hit
        }
        Value::Array(list) => {
            list.iter_mut()
                .filter_map(|v| rewrite(v, change).then_some(()))
                .count()
                > 0
        }
        _ => false,
    }
}

/// The field `from` of a collection is called `to` now. Follow it in every
/// page: the draft, the live version, saved versions, and the header and
/// footer of the site. What visitors see does not change.
pub(crate) async fn rename_field_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    collection: &str,
    from: &str,
    to: &str,
    by: &Author<'_>,
) -> Result<(), DbError> {
    let schema = schema_in(conn, site_id).await?;
    // Fields of other collections that point into this one, by collection.
    let refs = |slug: &str| -> Vec<String> {
        let fields = schema.get(slug).map_or(&[][..], |s| &s.fields);
        let into = fields.iter().filter(|f| f.refers_to() == Some(collection));
        into.map(|f| f.key.clone()).collect()
    };
    let change = |b: &mut Binding| {
        let refs = refs(&b.collection);
        let refs: Vec<&str> = refs.iter().map(String::as_str).collect();
        b.rename_field(collection, &refs, from, to)
    };
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM pages WHERE site_id = ?
           AND (instr(tree_json, '\"binding\"') > 0
                OR instr(ifnull(published_tree_json, ''), '\"binding\"') > 0)",
    )
    .bind(site_id)
    .fetch_all(&mut *conn)
    .await?;
    for id in ids {
        let target = Target::page(&id);
        let review = crate::approvals::hold_in(conn, &target).await?;
        let live: Option<String> =
            sqlx::query_scalar("SELECT published_tree_json FROM pages WHERE id = ?")
                .bind(&id)
                .fetch_one(&mut *conn)
                .await?;
        if let Some(raw) = live {
            let mut tree: Value = serde_json::from_str(&raw)?;
            if rewrite(&mut tree, &change) {
                // Through the page's own type, so key order stays the same.
                let tree: gesso_core::content::Node = serde_json::from_value(tree)?;
                sqlx::query("UPDATE pages SET published_tree_json = ? WHERE id = ?")
                    .bind(serde_json::to_string(&tree)?)
                    .bind(&id)
                    .execute(&mut *conn)
                    .await?;
            }
        }
        if let Some(mut page) = pages::get_in(conn, &id).await? {
            let mut tree = serde_json::to_value(&page.tree)?;
            if rewrite(&mut tree, &change) {
                page.tree = serde_json::from_value(tree)?;
                // The same field under its new name.
                let right = Right::Allowed(Because::NoLook);
                pages::update_by(conn, &page, by, right).await?;
                crate::approvals::keep_in(conn, &target, review).await?;
            }
        }
    }
    rewrite_rows(
        conn,
        "SELECT id, snapshot_json FROM versions WHERE site_id = ? AND target_kind = 'page'
           AND instr(snapshot_json, '\"binding\"') > 0",
        "UPDATE versions SET snapshot_json = ? WHERE id = ?",
        site_id,
        &change,
    )
    .await?;
    rewrite_rows(
        conn,
        "SELECT id, snapshot_json FROM page_templates WHERE site_id = ?
           AND instr(snapshot_json, '\"binding\"') > 0",
        "UPDATE page_templates SET snapshot_json = ? WHERE id = ?",
        site_id,
        &change,
    )
    .await?;
    rewrite_rows(
        conn,
        "SELECT target_id, snapshot_json FROM schedules
         WHERE target_id IN (SELECT id FROM pages WHERE site_id = ?) AND target_kind = 'page'
           AND instr(snapshot_json, '\"binding\"') > 0",
        "UPDATE schedules SET snapshot_json = ? WHERE target_id = ?",
        site_id,
        &change,
    )
    .await?;
    rewrite_rows(
        conn,
        "SELECT id, plan_json FROM versions WHERE site_id = ? AND target_kind = 'page'
           AND instr(plan_json, '\"binding\"') > 0",
        "UPDATE versions SET plan_json = ? WHERE id = ?",
        site_id,
        &change,
    )
    .await?;
    rewrite_rows(
        conn,
        "SELECT site_id, document FROM site_appearance WHERE site_id = ?
           AND instr(document, '\"binding\"') > 0",
        "UPDATE site_appearance SET document = ? WHERE site_id = ?",
        site_id,
        &change,
    )
    .await?;
    rewrite_rows(
        conn,
        "SELECT id, document FROM appearance_versions WHERE site_id = ?
           AND instr(document, '\"binding\"') > 0",
        "UPDATE appearance_versions SET document = ? WHERE id = ?",
        site_id,
        &change,
    )
    .await
}

async fn rewrite_rows(
    conn: &mut SqliteConnection,
    select: &'static str,
    update: &'static str,
    site_id: &str,
    change: &(dyn Fn(&mut Binding) -> bool + Sync),
) -> Result<(), DbError> {
    let rows: Vec<(String, String)> = sqlx::query_as(select)
        .bind(site_id)
        .fetch_all(&mut *conn)
        .await?;
    for (id, raw) in rows {
        let mut value: Value = serde_json::from_str(&raw)?;
        if rewrite(&mut value, change) {
            sqlx::query(update)
                .bind(value.to_string())
                .bind(id)
                .execute(&mut *conn)
                .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{record, NewChange};
    use crate::items::tests::{field, posts, Posts};
    use gesso_core::changes::ChangeSource;
    use gesso_core::content::{new_id, FieldType, Page};
    use serde_json::{json, Map};

    async fn try_bind(
        posts: &Posts,
        page: &Page,
        node: &str,
        binding: Value,
    ) -> Result<(), String> {
        let new = NewChange {
            site_id: &page.site_id,
            target: &Target::page(&page.id),
            source: ChangeSource::User,
            patch: vec![Op::SetBinding {
                id: node.into(),
                binding: Some(serde_json::from_value(binding).unwrap()),
            }],
            created_by: None,
            ip: None,
            keep: true,
            built: &[],
            right: Right::Design,
        };
        match record(&posts.pool, crate::sessions::Asked::Here, new).await {
            Ok(_) => Ok(()),
            Err(DbError::Refused { message, .. }) => Err(message),
            Err(other) => Err(format!("{other:?}")),
        }
    }

    #[tokio::test]
    async fn a_patch_can_only_bind_what_exists() {
        let posts = posts(vec![field("title", FieldType::Text, json!({}))]).await;
        let mut tree = pages::sample_tree();
        let heading = tree.children[0].id.clone();
        let lists: Vec<String> = (0..2)
            .map(|_| {
                let mut list = tree.children[0].clone();
                list.id = new_id();
                list.kind = "collection-list".into();
                list.text = None;
                tree.children.push(list);
                tree.children.last().unwrap().id.clone()
            })
            .collect();
        let page = Page {
            id: new_id(),
            site_id: posts.collection.site_id.clone(),
            slug: "x".into(),
            title: "X".into(),
            tree,
            seo: Map::new(),
            updated_at: 0,
        };
        let page = pages::create(&posts.pool, page).await.unwrap();
        let title = |c: &str, f: &str| json!({ "collection": c, "field": f });
        for (binding, part) in [
            (title("nothing", "title"), "nothing"),
            (title("posts", "subtitle"), "subtitle"),
        ] {
            let err = try_bind(&posts, &page, &heading, binding).await;
            assert!(err.clone().unwrap_err().contains(part), "{err:?}");
        }
        let paged = json!({ "collection": "posts", "list": { "per_page": 10 } });
        try_bind(&posts, &page, &lists[0], paged.clone())
            .await
            .unwrap();
        let err = try_bind(&posts, &page, &lists[1], paged).await;
        assert!(err.unwrap_err().contains("several pages"));
    }
}
