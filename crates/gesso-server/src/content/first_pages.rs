//! The pages a new collection starts with: the design of its items, and a page
//! that lists them.

use super::kits::Language;
use super::live::Actor;
use crate::http::wire::Res;
use crate::http::{ApiError, AppState};
use crate::publish::Cleared;
use crate::render::layout::{self, Layout};
use gesso_core::changes::{extras_into_seo, Node as EditorNode};
use gesso_core::content::{new_id, Collection, Page, Shape, Target, TargetKind};
use gesso_db::published::Approval;
use gesso_db::Right;
use gesso_db::{approvals, audit, pages, published, DbError};
use serde_json::Map;
use sqlx::SqliteConnection;

/// What a template is called until somebody names it.
pub(super) fn template_title(collection: &Collection, language: Language) -> String {
    let mut name = collection.singular().to_owned();
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    language.say("{name} page").replace("{name}", &name)
}

pub(super) fn page_of(collection: &Collection, title: String, tree: &EditorNode) -> Page {
    let (tree, extras) = layout::stored(tree);
    let mut seo = Map::new();
    extras_into_seo(&mut seo, &extras);
    Page {
        id: new_id(),
        site_id: collection.site_id.clone(),
        slug: String::new(),
        title,
        tree,
        seo,
        updated_at: 0,
    }
}

/// `aligned`: for a collection that is new. One that exists already may have
/// items online, and a design made for them changes nothing by itself.
fn layout_of<'a>(schema: &'a [Shape], id: &str, aligned: bool) -> Res<Layout<'a>> {
    let shape = schema.iter().find(|s| s.collection.id == id);
    Ok(Layout {
        schema,
        shape: shape.ok_or_else(ApiError::not_found)?,
        item: None,
        aligned,
    })
}

/// The design made from the fields of a collection. It looks like the layout
/// its items have without one.
pub(super) async fn from_fields(conn: &mut SqliteConnection, of: &Collection) -> Res<Page> {
    let schema = published::site_schema_in(conn, &of.site_id).await?;
    let tree = layout_of(&schema, &of.id, false)?.tree(&mut new_id);
    Ok(page_of(of, template_title(of, Language::default()), &tree))
}

/// Give a new collection its design and a page that lists its items. `groups`
/// are new collections it points into, such as tags, whose designs list what
/// belongs to them.
///
/// With `publish` the designs go live at once, because nobody sees one before
/// there is an item. The list stays a draft that goes out with the first item,
/// so visitors do not find an empty page.
pub(super) async fn create_in(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    (collection, groups, language): (&str, &[String], Language),
    publish: bool,
    right: Right<'_>,
) -> Res<()> {
    let Some(site) = gesso_db::collections::get_in(conn, collection).await? else {
        return Err(ApiError::not_found().into());
    };
    let schema = published::site_schema_in(conn, &site.site_id).await?;
    let main = layout_of(&schema, collection, true)?;
    for id in groups.iter().map(String::as_str).chain([collection]) {
        let of = layout_of(&schema, id, true)?;
        let about = &of.shape.collection;
        if about.route.is_none() {
            continue;
        }
        let tree = match id == collection {
            true => of.tree(&mut new_id),
            false => of.group_tree(&main, &mut new_id),
        };
        let page = page_of(about, template_title(about, language), &tree);
        let page = pages::create_template_in(conn, id, page, right).await?;
        record(conn, actor, "template.create", &page.id, Some(id)).await?;
        let target = Target {
            kind: TargetKind::Page,
            id: page.id,
        };
        approvals::note_editor(conn, &target, actor.user).await?;
        if publish && approvals::check(conn, &target).await.is_ok() {
            let admitted = (Approval::Required, Cleared::own());
            crate::publish::go_live(conn, state, actor, &target, admitted).await?;
        }
    }
    let about = &main.shape.collection;
    if let Some(route) = &about.route {
        let tree = main.list_page(&mut new_id);
        let page = Page {
            slug: route.clone(),
            ..page_of(about, about.name.clone(), &tree)
        };
        match pages::create_in(conn, page, right).await {
            Ok(page) => {
                approvals::note_editor(conn, &Target::page(&page.id), actor.user).await?;
                record(conn, actor, "page.create", &page.id, None).await?;
            }
            // Another page is there already.
            Err(DbError::Address(_)) => {}
            Err(err) => return Err(err.into()),
        }
    }
    Ok(())
}

async fn record(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    event: &str,
    id: &str,
    detail: Option<&str>,
) -> Result<(), DbError> {
    audit::record(conn, event, Some(actor.user), Some(id), actor.ip, detail).await
}
