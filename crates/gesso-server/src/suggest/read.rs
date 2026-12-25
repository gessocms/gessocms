//! One page, entry or file as an app reads it.

use super::address::{self, Thing};
use super::names::{File, Names};
use super::outline::{others_in, quoted, Outline, View};
use super::own;
use super::refusal::{Code, Problem, Refusal};
use super::say::read as say;
use crate::notify::readable;
use crate::publish;
use gesso_core::changes::Node;
use gesso_core::content::{Field, FieldType, Page, Target};
use gesso_core::languages::Languages;
use gesso_db::standing::{self, Pending, Standing};
use gesso_db::targets::Doc;
use gesso_db::{revisions, sites, DbError};
use serde_json::Value;
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet};

/// What to read.
pub(crate) struct Read<'a> {
    /// `/pricing`, `posts/my-post`, `media/4k2p6x`, and `#ref` behind it for a
    /// part.
    pub at: &'a str,
    pub view: View,
    /// What visitors see, instead of the draft.
    pub live: bool,
}

/// The fields of the collection that an entry belongs to.
pub(crate) fn fields_of<'a>(names: &'a Names, doc: &Doc) -> &'a [Field] {
    let Doc::Item { item, .. } = doc else {
        return &[];
    };
    let mut shapes = names.schema.collections.iter();
    let shape = shapes.find(|shape| shape.collection.id == item.collection_id);
    shape.map_or(&[], |shape| &shape.fields)
}

/// Look up everything that this page or entry mentions.
pub(crate) async fn learn(
    conn: &mut SqliteConnection,
    names: &mut Names,
    doc: &Doc,
    node: &Node,
) -> Result<(), DbError> {
    names.learn(conn, &serde_json::to_string(node)?).await?;
    let mut ids = BTreeSet::new();
    others_in(node, &mut ids);
    for field in fields_of(names, doc) {
        if !matches!(field.field_type, FieldType::Reference | FieldType::MultiRef) {
            continue;
        }
        match node.props.get(&field.key) {
            Some(Value::Array(all)) => {
                ids.extend(all.iter().filter_map(Value::as_str).map(str::to_owned));
            }
            Some(Value::String(one)) => drop(ids.insert(one.clone())),
            _ => {}
        }
    }
    names.learn_ids(conn, &ids).await?;
    let mut parts = BTreeMap::new();
    own::used(node, &mut parts);
    names.learn_parts(conn, parts).await
}

/// The answer to `read_content`.
pub(crate) async fn read(
    conn: &mut SqliteConnection,
    names: &mut Names,
    read: Read<'_>,
) -> Result<String, Problem> {
    let parsed = address::parse(read.at);
    let target = match address::find(conn, names, parsed.thing).await? {
        Thing::File(id) => return Ok(file(names, &id)),
        Thing::Doc(target) => target,
    };
    let site = names.site.clone();
    let doc = Doc::get_in_site(conn, &site, &target).await?;
    let draft = doc.ok_or(DbError::NotFound)?;
    let address = address::of(conn, &draft).await?;
    let doc = match read.live {
        false => draft,
        true => match draft.live_in(conn).await? {
            Some(live) => live,
            None => {
                return Err(Refusal::new(Code::NotPublic, say::not_public(&address))
                    .next(say::NOT_PUBLIC_NEXT)
                    .into())
            }
        },
    };
    let node = doc.node();
    learn(conn, names, &doc, &node).await?;
    let head = head(conn, names, &doc, &address, read.live).await?;
    let outline = match &doc {
        Doc::Page(_) => Outline::of_page(&node, names, read.view),
        Doc::Item { .. } => Outline::of_item(&node, fields_of(names, &doc), names),
    };
    // The head costs little, and says how fresh this is.
    Ok(outline.text(&address, &head, parsed.part, read.view)?)
}

fn file(names: &Names, id: &str) -> String {
    let Some(file) = names.file(id) else {
        return String::new();
    };
    let alt = match (file.kind.as_str(), file.alt.as_str(), &file.waits) {
        ("image", "", None) => format!("\n[alt] \"\" {}", super::say::NO_ALT),
        ("image", "", Some(_)) => format!("\n[alt] \"\" {}", super::say::DECORATION),
        ("image", alt, _) => format!("\n[alt] {}", quoted(alt)),
        _ => String::new(),
    };
    format!("{}{alt}", file_line(file))
}

/// `media/4k2p6x  image "Garden.jpg"  1200x800`.
pub(super) fn file_line(file: &File) -> String {
    let mut line = format!("{}  {} {}", file.address, file.kind, quoted(&file.name));
    if let Some((width, height)) = file.size {
        line = format!("{line}  {width}x{height}");
    }
    if file.waits.is_some() {
        line = format!("{line}  {}", super::say::NOT_LOADED);
    }
    line
}

/// `Live. Changes not published`, as the editor says it.
pub(crate) fn state(standing: &Standing, zone: &gesso_core::zone::Zone) -> String {
    let at = standing.goes_live_at.as_deref();
    let at = at.map(|at| readable(at, zone)).unwrap_or_default();
    let mut said = match (standing.public, standing.pending) {
        (false, Pending::Planned) => say::scheduled(&at),
        (false, _) => say::DRAFT.to_owned(),
        (true, Pending::None) => say::LIVE.to_owned(),
        (true, Pending::Changes) => say::CHANGED.to_owned(),
        (true, Pending::Planned) => say::planned(&at),
    };
    let review = match standing.review.as_deref() {
        Some("in_review") => Some(say::IN_REVIEW),
        Some("changes_requested") => Some(say::CHANGES_REQUESTED),
        Some("approved") => Some(say::APPROVED),
        _ => None,
    };
    if let Some(review) = review {
        said = format!("{said}, {review}");
    }
    if let Some(app) = &standing.unread_by {
        said = format!("{said}, {}", say::unread(app));
    }
    said
}

/// A design of a collection, a shared part, or a page of its own.
fn kind_of(page: &Page) -> &'static str {
    if gesso_core::content::is_part_slug(&page.slug) {
        say::PART
    } else if page.has_address() {
        say::PAGE
    } else {
        say::DESIGN
    }
}

async fn head(
    conn: &mut SqliteConnection,
    names: &Names,
    doc: &Doc,
    address: &str,
    live: bool,
) -> Result<String, DbError> {
    let target = doc.target();
    let site = sites::get_in(conn, &names.site).await?;
    let site = site.ok_or(DbError::NotFound)?;
    let standing = standing::of(conn, &target).await?.unwrap_or_default();
    let state = state(&standing, &site.time_zone());
    let (kind, title, seo, fields) = match doc {
        Doc::Page(page) => {
            let kind = kind_of(page).to_owned();
            (kind, page.title.clone(), &page.seo, page.has_address())
        }
        Doc::Item { item, .. } => {
            let mut all = names.schema.collections.iter();
            let shape = all.find(|shape| shape.collection.id == item.collection_id);
            let collection = shape.map(|shape| &shape.collection);
            let title = collection.map(|collection| item.title(collection));
            let name = collection.map(|collection| collection.name.clone());
            let kind = say::entry(&name.unwrap_or_default());
            (kind, title.unwrap_or_default(), &item.seo, true)
        }
    };
    let mut head = format!("{address}  {kind} {}  {state}", quoted(&title));
    if live {
        head = format!("{head}  {}", say::AS_VISITORS);
    } else {
        // What an app sends back to say what it has read.
        let revision = revisions::current_in(conn, &target).await?;
        head = format!("{head}  rev {revision}");
    }
    let all = Languages::of(&site.settings);
    let spoken = super::translate::about(conn, &all, &target, doc).await?;
    let (lang, others) = spoken.unwrap_or_else(|| (publish::language(&site).into(), Vec::new()));
    head = format!("{head}  lang {lang}");
    if let Doc::Item { .. } = doc {
        if let Some(at) = address::link_to(conn, &target).await? {
            head = format!("{head}  {}", say::at(&at));
        }
    }
    if fields {
        let text = |name: &str| seo.get(name).and_then(Value::as_str).unwrap_or_default();
        let description = match text("description") {
            "" => super::say::NO_DESCRIPTION.to_owned(),
            said => quoted(said),
        };
        head = format!("{head}\ndescription: {description}");
        if !text("title").is_empty() {
            head = format!("{head}\nsearch_title: {}", quoted(text("title")));
        }
    }
    for line in others {
        head = format!("{head}\n{line}");
    }
    Ok(head)
}

/// Address and title of a page or an entry, for lists.
pub(crate) async fn called(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<(String, String)>, DbError> {
    let Some(doc) = Doc::get_in(conn, target).await? else {
        return Ok(None);
    };
    let info = gesso_db::targets::info_in(conn, target).await?;
    let title = info.map(|info| info.title).unwrap_or_default();
    Ok(Some((address::of(conn, &doc).await?, title)))
}
