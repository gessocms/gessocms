//! New blocks, from what an app sends: a kind with its values, or a ready-made
//! section with its texts. Every value goes through [`super::value`], as it
//! does when a block that is there is changed.

use super::address;
use super::names::Names;
use super::refusal::{Code, Problem, Refusal};
use super::say::block as say;
use super::told::texts_of;
use super::value::{self, refuse, Around};
use gesso_core::blocks::{self, PropType, Seed};
use gesso_core::changes::{apply_mut, Node, Op, MAX_OPS};
use gesso_core::content::new_id;
use gesso_core::guard;
use gesso_core::sections::{self, Said, SectionError, Texts};
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

/// Most blocks that one call may bring, and how deep they may stand in each
/// other.
const MAX_BLOCKS: usize = 1_000;
const MAX_DEPTH: usize = 12;

pub(crate) struct Built {
    pub node: Node,
    /// The server made it, from a ready-made section.
    pub section: bool,
    /// Texts of the section that still are its examples.
    pub examples: Option<String>,
}

/// Where a new block goes, as far as that decides how it is laid out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// Straight into a table: it is a row.
    Table,
    /// Into a row of a table: it is a cell.
    Row,
    /// Into a list: it is a point, with a mark in front.
    List,
    Free,
}

impl Place {
    /// What stands in a block of this kind that goes here.
    fn inside(self, kind: &str) -> Self {
        match (self, kind) {
            (_, "table") => Self::Table,
            (_, "list") => Self::List,
            (Self::Table, _) => Self::Row,
            _ => Self::Free,
        }
    }

    /// The place in the block `id` of a page.
    pub(crate) fn within(page: &Node, id: &str) -> Self {
        fn seek(node: &Node, id: &str, at: Place) -> Option<Place> {
            let inside = at.inside(&node.kind);
            if node.id == id {
                return Some(inside);
            }
            node.children
                .iter()
                .find_map(|child| seek(child, id, inside))
        }
        seek(page, id, Self::Free).unwrap_or(Self::Free)
    }
}

/// Space that the theme leaves between two blocks. See `spaced` in
/// `editor/src/layers/blocks.ts`.
const ROOM: &str = "var(--site-space-m)";

/// Leave room between a new block and its neighbours where their parent leaves
/// none, as the editor does.
pub(crate) fn spaced(parent: &Node, index: usize, mut node: Node) -> Node {
    let own = node.style.keys().any(|key| key.contains("margin"));
    if own || matches!(node.kind.as_str(), "section" | "part") {
        return node;
    }
    let words = matches!(node.kind.as_str(), "heading" | "text");
    if parent.style.contains_key("gap") || parent.props.contains_key("gap") {
        if words {
            node.style.insert("margin".into(), "0".into());
        }
        return node;
    }
    let before = if index > 0 { ROOM } else { "0" };
    let after = if index < parent.children.len() {
        ROOM
    } else {
        "0"
    };
    if !words && before == "0" && after == "0" {
        return node;
    }
    let style = |name: &str| parent.style.get(name).and_then(Value::as_str);
    let row = style("display") == Some("flex")
        && !style("flex-direction").is_some_and(|way| way.starts_with("column"));
    let side = match node.kind.as_str() {
        "button" | "link" => "12px",
        _ => "0",
    };
    let margin = match row {
        true => format!("0 {after} 0 {before}"),
        false => format!("{before} {side} {after} 0"),
    };
    let none = margin.chars().all(|c| matches!(c, '0' | ' '));
    let margin = if none { "0".to_owned() } else { margin };
    node.style.insert("margin".into(), margin.into());
    if node.kind == "link" && !row {
        node.style.insert("display".into(), "inline-block".into());
    }
    node
}

/// The blocks in `list`, in order.
pub(crate) async fn all(
    conn: &mut SqliteConnection,
    names: &mut Names,
    around: &Around,
    list: &[Value],
    place: Place,
) -> Result<Vec<Built>, Problem> {
    let mut left = MAX_BLOCKS;
    let mut out = Vec::with_capacity(list.len());
    for (at, value) in list.iter().enumerate() {
        let built = match value.get("section") {
            Some(_) => section(conn, names, around, value).await,
            None => {
                let node = block(conn, names, around, value, &mut left, (0, place)).await;
                node.map(|node| Built {
                    node,
                    section: false,
                    examples: None,
                })
            }
        };
        out.push(built.map_err(|problem| problem.before(&say::which(at + 1)))?);
    }
    Ok(out)
}

/// Kinds that an app may add, and ready-made sections that sound like `kind`.
fn unknown_kind(kind: &str) -> Refusal {
    let kinds = blocks::all().filter(|(_, block)| block.agent);
    let kinds: Vec<&str> = kinds.map(|(kind, _)| kind).collect();
    let want = kind.to_lowercase();
    let word = |text: &str| {
        let mut words = text.split(|c: char| !c.is_alphanumeric());
        words.any(|word| {
            let word = word.to_lowercase();
            word.len() > 3 && (word.starts_with(&want) || want.starts_with(&word))
        })
    };
    let like = sections::all().iter().filter(|(id, section)| {
        want.len() > 3 && (word(id) || word(&section.name) || word(&section.search))
    });
    let like: Vec<&str> = like.map(|(id, _)| id.as_str()).collect();
    refuse(Code::UnknownKind, say::unknown(kind))
        .allowed(say::kinds(&kinds, &like))
        .next(say::NEXT)
}

type Making<'a> = Pin<Box<dyn Future<Output = Result<Node, Problem>> + Send + 'a>>;

fn block<'a>(
    conn: &'a mut SqliteConnection,
    names: &'a mut Names,
    around: &'a Around,
    value: &'a Value,
    left: &'a mut usize,
    (depth, place): (usize, Place),
) -> Making<'a> {
    Box::pin(async move {
        let shape = || refuse(Code::ValueRefused, say::SHAPE);
        let object = value.as_object().ok_or_else(shape)?;
        let named = object.get("kind").and_then(Value::as_str);
        let named = named.ok_or_else(shape)?;
        *left = match left.checked_sub(1) {
            Some(left) if depth < MAX_DEPTH => left,
            _ => return Err(refuse(Code::ValueRefused, say::TOO_MANY).into()),
        };
        // As the outline calls them.
        let level = named.strip_prefix('h').and_then(|n| n.parse::<u64>().ok());
        let level = level.filter(|level| (1..=6).contains(level));
        let kind = match named {
            _ if level.is_some() => "heading",
            // Before there were lists of lines, it stood for one of entries.
            "list" if object.contains_key("binding") => "collection-list",
            named => named,
        };
        let known = blocks::block(kind).filter(|block| block.agent);
        let known = known.ok_or_else(|| unknown_kind(named))?;
        let mut node = empty(kind);
        // A box starts as a column. A row or a cell of a table and a point of a
        // list are laid out by those, and that would take it out of there.
        let none = Map::new();
        let style = match place {
            Place::Free => &known.start.style,
            Place::Table | Place::Row | Place::List => &none,
        };
        dress(&mut node, &known.start.props, style);
        if let Some(level) = level {
            node.props.insert("level".into(), level.into());
        }
        for (name, value) in object {
            match name.as_str() {
                "kind" | "blocks" => continue,
                "items" | "rows" | "text" | "texts"
                    if known.holds && (known.text.is_none() || name != "text") =>
                {
                    let what = super::say::value::no_name(named, name);
                    let next = match kind {
                        "list" => say::POINTS,
                        "collection-list" => say::ENTRIES,
                        "table" => say::ROWS,
                        _ => say::SHAPE,
                    };
                    return Err(refuse(Code::UnknownField, what).next(next).into());
                }
                "style" => {
                    let styles = value.as_object().ok_or_else(shape)?;
                    for (key, value) in styles {
                        let name = format!("style.{key}");
                        let name = Some(name.as_str());
                        let ops = value::set(conn, names, around, &node, name, value).await?;
                        put(&mut node, &ops)?;
                    }
                }
                name => {
                    let ops = value::set(conn, names, around, &node, Some(name), value).await?;
                    put(&mut node, &ops)?;
                }
            }
        }
        let inside = match object.get("blocks") {
            Some(Value::Array(list)) => list.as_slice(),
            Some(_) => return Err(shape().into()),
            None => {
                node.children = known.start.children.iter().map(grown).collect();
                &[]
            }
        };
        if !inside.is_empty() && !known.holds {
            let what = super::say::edit::cannot_hold(named);
            return Err(refuse(Code::ValueRefused, what).into());
        }
        for value in inside {
            if value.get("section").is_some() {
                return Err(shape().into());
            }
            let inside = place.inside(kind);
            let place = (depth + 1, inside);
            let child = block(&mut *conn, &mut *names, around, value, left, place).await?;
            let index = node.children.len();
            // The cells of a table have the room of the table.
            let child = match inside {
                Place::Free | Place::List => spaced(&node, index, child),
                Place::Table | Place::Row => child,
            };
            node.children.push(child);
        }
        if kind == "table" && !guard::is_even(&node) {
            return Err(refuse(Code::ValueRefused, say::UNEVEN)
                .next(say::ROWS)
                .into());
        }
        Ok(node)
    })
}

fn empty(kind: &str) -> Node {
    Node {
        id: new_id(),
        kind: kind.to_owned(),
        props: BTreeMap::new(),
        style: BTreeMap::new(),
        content: None,
        binding: None,
        children: Vec::new(),
    }
}

/// What stands in a new block from the start, however deep.
fn grown(seed: &Seed) -> Node {
    let mut node = empty(&seed.kind);
    dress(&mut node, &seed.props, &seed.style);
    node.children = seed.children.iter().map(grown).collect();
    node
}

/// What a new block starts with, without the example words.
fn dress(node: &mut Node, props: &Map<String, Value>, style: &Map<String, Value>) {
    let Some(block) = blocks::block(&node.kind) else {
        return;
    };
    for (name, value) in props {
        let content = block.props.get(name).is_some_and(|prop| prop.content);
        if !content || name == "icon" {
            node.props.insert(name.clone(), value.clone());
        }
    }
    for (name, prop) in &block.props {
        if prop.required && !node.props.contains_key(name) {
            if let Some(default) = &prop.default {
                node.props.insert(name.clone(), default.clone());
            }
        }
    }
    let style = style
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()));
    node.style.extend(style);
}

fn put(node: &mut Node, ops: &[Op]) -> Result<(), Refusal> {
    debug_assert!(ops.len() <= MAX_OPS);
    apply_mut(node, ops)
        .map(drop)
        .map_err(|error| super::change::steps_refused(error.reason()))
}

async fn section(
    conn: &mut SqliteConnection,
    names: &mut Names,
    around: &Around,
    value: &Value,
) -> Result<Built, Problem> {
    let shape = || refuse(Code::ValueRefused, say::SHAPE);
    let name = value["section"].as_str().ok_or_else(shape)?;
    let keys = value.as_object().into_iter().flat_map(Map::keys);
    if let Some(other) = keys
        .into_iter()
        .find(|key| !matches!(key.as_str(), "section" | "texts"))
    {
        let what = super::say::value::no_name("ready-made section", other);
        return Err(refuse(Code::UnknownField, what).allowed(say::SHAPE).into());
    }
    let Some(known) = sections::section(name) else {
        let all = sections::all().keys().map(String::as_str);
        let close = address::closest(name, all.clone(), 5);
        return Err(refuse(Code::UnknownKind, say::no_section(name))
            .allowed(match close.is_empty() {
                true => say::sections(&all.collect::<Vec<_>>()),
                false => super::say::closest(&close),
            })
            .next(say::NEXT)
            .into());
    };
    let texts = match value.get("texts") {
        None | Some(Value::Null) => Texts::new(),
        Some(Value::Object(all)) => {
            let mut texts = Texts::new();
            for (key, said) in all {
                let said = serde_json::from_value(said.clone()).map_err(|_| {
                    refuse(Code::ValueRefused, say::no_text(name, key))
                        .allowed(say::texts(&texts_of(known)))
                })?;
                texts.insert(key.clone(), said);
            }
            texts
        }
        Some(_) => return Err(shape().allowed(say::texts(&texts_of(known))).into()),
    };
    // What the app does not say is an example in the language of the site.
    let site = gesso_db::sites::get_in(conn, &names.site).await?;
    let site = site.ok_or(gesso_db::DbError::NotFound)?;
    let mut words = known.texts_in(crate::templates::spoken(&site.settings));
    words.extend(texts.clone());
    let mut node = known
        .build(&words, std::iter::repeat_with(new_id))
        .map_err(|error| match error {
            SectionError::Unknown(name) => refuse(Code::UnknownKind, say::no_section(&name)),
            SectionError::Text(text) => refuse(Code::UnknownField, say::no_text(name, &text))
                .allowed(say::texts(&texts_of(known))),
            SectionError::TooLarge => refuse(Code::ValueRefused, say::TOO_MANY),
        })?;
    let mut given = Vec::new();
    for said in texts.values() {
        match said {
            Said::Words(words) => given.push(words.clone()),
            Said::Entries(rows) => given.extend(rows.iter().flat_map(|row| row.values().cloned())),
        }
    }
    said(conn, names, around, &mut node, &given).await?;
    let left = known.texts.keys().filter(|key| !texts.contains_key(*key));
    let left: Vec<&str> = left.map(String::as_str).collect();
    let examples = (!left.is_empty()).then(|| say::examples(name, &super::say::list(&left)));
    Ok(Built {
        node,
        section: true,
        examples,
    })
}

/// Check the words, links and pictures that somebody gave to a section, and
/// bring them into the form that is stored.
fn said<'a>(
    conn: &'a mut SqliteConnection,
    names: &'a mut Names,
    around: &'a Around,
    node: &'a mut Node,
    given: &'a [String],
) -> Pin<Box<dyn Future<Output = Result<(), Problem>> + Send + 'a>> {
    Box::pin(async move {
        for (name, value) in node.props.clone() {
            let kind = blocks::prop(&node.kind, &name).map(|prop| prop.kind);
            let text = value
                .as_str()
                .filter(|text| given.iter().any(|said| said == text));
            let Some(text) = text else { continue };
            if !matches!(
                kind,
                Some(PropType::Text | PropType::Url | PropType::Picture | PropType::Icon)
            ) {
                continue;
            }
            // Nothing stood there before, so nothing can be lost.
            let mut bare = node.clone();
            bare.props.insert(name.clone(), "".into());
            let ops = value::set(conn, names, around, &bare, Some(&name), &json!(text)).await?;
            node.props.remove(&name);
            put(node, &ops)?;
        }
        for child in &mut node.children {
            said(&mut *conn, &mut *names, around, child, given).await?;
        }
        Ok(())
    })
}
