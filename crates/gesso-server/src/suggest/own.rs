//! What a page says differently in a shared part, and the look that the part
//! has there. An app names the blocks of the part by the short names it reads
//! in the part itself.

use super::names::Names;
use super::outline::{form_of, is_rich, markdown, seen};
use super::refs::Refs;
use super::refusal::{Code, Problem, Refusal};
use super::say::value as say;
use super::value::{file, link, refuse, rich_text, string, wrong};
use gesso_core::blocks;
use gesso_core::changes::{node_text, Node};
use gesso_core::parts::{self, Parts, KIND, MAX_NESTED, SHARED};
use gesso_db::parts::{load_in, Version};
use gesso_db::DbError;
use serde_json::{Map, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet};

/// A block of a part, for the pages that show it.
#[derive(Debug, Clone)]
struct Field {
    short: String,
    kind: String,
    /// The formatted words it has in the part.
    rich: Option<String>,
    fixed: bool,
    hideable: bool,
}

/// What a page has to know about a part to say something differently in it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Part {
    /// By id and name, without the usual one.
    pub looks: Vec<(String, String)>,
    /// By the id that a page uses: with a dot behind each part around it.
    fields: BTreeMap<String, Field>,
}

/// Blocks of `node` that stand for a part, and whether the page says more than
/// which part it is.
pub(crate) fn used(node: &Node, out: &mut BTreeMap<String, bool>) {
    if node.kind == KIND {
        if let Some(id) = node.props.get("part").and_then(Value::as_str) {
            let more = ["own", "variant"]
                .iter()
                .any(|n| node.props.contains_key(*n));
            *out.entry(id.to_owned()).or_default() |= more;
        }
    }
    node.children.iter().for_each(|child| used(child, out));
}

impl Part {
    /// Every one of these parts, as its draft is now.
    pub(super) async fn load(
        conn: &mut SqliteConnection,
        site: &str,
        ids: BTreeSet<String>,
    ) -> Result<BTreeMap<String, Self>, DbError> {
        let wanted = ids.clone();
        let all = load_in(conn, site, ids, Version::Draft).await?;
        let part = |id: String| {
            let tree = all.get(&id)?;
            let mut fields = BTreeMap::new();
            walk(&all, &id, ("", ""), false, 0, &mut fields);
            let looks = parts::variants(tree);
            Some((id, Self { looks, fields }))
        };
        Ok(wanted.into_iter().filter_map(part).collect())
    }

    fn find(&self, name: &str) -> Option<(&str, &Field)> {
        let name = name.trim_matches(['[', ']', '#']);
        let same = |(id, field): &(&String, &Field)| {
            id.eq_ignore_ascii_case(name) || field.short.eq_ignore_ascii_case(name)
        };
        let found = self.fields.iter().find(same);
        found.map(|(id, field)| (id.as_str(), field))
    }
}

fn walk(
    all: &Parts,
    part: &str,
    (before, short): (&str, &str),
    fixed: bool,
    depth: usize,
    out: &mut BTreeMap<String, Field>,
) {
    let tree = all.get(part).filter(|_| depth < MAX_NESTED);
    let tree = tree.and_then(|tree| serde_json::from_value::<Node>(tree.clone()).ok());
    let Some(tree) = tree else { return };
    let refs = Refs::of(&tree);
    let mut left: Vec<&Node> = tree.children.iter().collect();
    while let Some(node) = left.pop() {
        left.extend(&node.children);
        let shared = node.props.get(SHARED).unwrap_or(&Value::Null);
        let fixed = fixed || shared["fixed"] == true;
        let id = format!("{before}{}", node.id);
        let short = format!("{short}{}", refs.short(&node.id));
        if node.kind == KIND {
            if let Some(inner) = node.props.get("part").and_then(Value::as_str) {
                let inside = (&*format!("{id}."), &*format!("{short}."));
                walk(all, inner, inside, fixed, depth + 1, out);
            }
        }
        let field = Field {
            short,
            kind: node.kind.clone(),
            rich: is_rich(node).then(|| node_text(node).unwrap_or_default()),
            fixed,
            hideable: shared["hideable"] == true,
        };
        out.insert(id, field);
    }
}

fn part_of(node: &Node) -> &str {
    let part = node.props.get("part").and_then(Value::as_str);
    part.unwrap_or_default()
}

/// What stands behind the name of a part in an outline.
pub(super) fn shown(node: &Node, names: &Names) -> String {
    let part = names.part(part_of(node));
    let mut out = String::new();
    let looks = part.map(|part| part.looks.as_slice()).unwrap_or_default();
    let of: Vec<&str> = looks.iter().map(|(id, _)| id.as_str()).collect();
    match node.props.get("variant").and_then(Value::as_str) {
        Some(look) => out.push_str(&format!(" variant={look}")),
        None if of.is_empty() => {}
        None => out.push_str(&format!(" {}", super::say::looks(&of))),
    }
    let Some(own) = node.props.get("own").and_then(Value::as_object) else {
        return out;
    };
    let own = own.iter().map(|(id, said)| {
        let field = part.and_then(|part| part.fields.get(id));
        let name = field.map_or(id.as_str(), |field| &field.short);
        let mut said = said.clone();
        for (key, value) in said.as_object_mut().into_iter().flatten() {
            let Some(text) = value.as_str() else { continue };
            let new = match key.as_str() {
                "href" | "src" => names.shown(text).to_owned(),
                "text" if field.is_some_and(|field| field.rich.is_some()) => {
                    markdown(text, form_of(&field.unwrap().kind), names)
                }
                _ => continue,
            };
            *value = new.into();
        }
        (name.to_owned(), said)
    });
    let own = Value::Object(own.collect());
    format!("{out} own={}", seen(own.to_string()))
}

/// The value of `own` as it is stored.
pub(super) async fn said(
    conn: &mut SqliteConnection,
    names: &mut Names,
    node: &Node,
    value: &Value,
) -> Result<Value, Problem> {
    let shape = || wrong("own", value, say::OWN);
    let given = value.as_object().ok_or_else(shape)?;
    let id = part_of(node);
    let part = names.learn_part(conn, id).await?;
    let address = names.other(id).map_or("part", |(address, _)| address);
    let address = address.to_owned();
    let mut out = Map::new();
    for (name, said) in given {
        let Some((full, field)) = part.find(name) else {
            return Err(refuse(Code::RefNotFound, say::own_block(&address, name))
                .allowed(say::OWN)
                .into());
        };
        if field.fixed {
            return Err(refuse(Code::ValueRefused, say::own_fixed(&field.short))
                .next(say::own_next(&address))
                .into());
        }
        let was = node.props.get("own").and_then(|own| own.get(full));
        let mut block = Map::new();
        for (key, value) in said.as_object().ok_or_else(shape)? {
            let new = match key.as_str() {
                "text" => match &field.rich {
                    Some(rich) => {
                        let old = was.and_then(|was| was["text"].as_str());
                        let old = old.unwrap_or(rich).to_owned();
                        let text = string(key, value)?.to_owned();
                        let form = form_of(&field.kind);
                        rich_text(conn, names, &text, &old, form).await?.into()
                    }
                    None => string(key, value)?.trim().into(),
                },
                "alt" => string(key, value)?.trim().into(),
                "href" => link(conn, names, string(key, value)?).await?.into(),
                "src" => {
                    let wants = match field.kind.as_str() {
                        kind @ ("video" | "audio") => kind,
                        _ => "image",
                    };
                    file(conn, names, key, value, Some(wants)).await?.0.into()
                }
                "hidden" if value == false => continue,
                "hidden" if !field.hideable => {
                    return Err(refuse(Code::ValueRefused, say::own_shown(&field.short))
                        .next(say::own_next(&address))
                        .into());
                }
                "hidden" => value.clone(),
                _ => return Err(shape().into()),
            };
            block.insert(key.clone(), new);
        }
        if !block.is_empty() {
            out.insert(full.to_owned(), Value::Object(block));
        }
    }
    let out = Value::Object(out);
    match blocks::prop(KIND, "own").is_some_and(|prop| prop.accepts(&out)) {
        true => Ok(out),
        false => Err(shape().into()),
    }
}

/// The id of the look that a part has here.
pub(super) async fn look(
    conn: &mut SqliteConnection,
    names: &mut Names,
    node: &Node,
    value: &Value,
) -> Result<String, Problem> {
    let wanted = string("variant", value)?.trim();
    let id = part_of(node);
    let part = names.learn_part(conn, id).await?;
    let same = |(id, name): &&(String, String)| id == wanted || name == wanted;
    if let Some((look, _)) = part.looks.iter().find(same) {
        return Ok(look.clone());
    }
    let all: Vec<&str> = part.looks.iter().map(|(id, _)| id.as_str()).collect();
    let address = names.other(id).map_or("part", |(address, _)| address);
    let refusal: Refusal = wrong("variant", value, "");
    Err(refusal
        .allowed(match all.is_empty() {
            true => say::no_looks(address),
            false => say::options(&all),
        })
        .into())
}
