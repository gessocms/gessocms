//! Blocks that an add-on brings. An app reads and writes their fields as a page
//! stores them, with the addresses of files and pages that it knows.

use super::names::Names;
use super::outline::seen;
use super::refusal::Problem;
use super::say::value as say;
use super::value::{file, link, string, wrong};
use gesso_core::addons::{self, BLOCK, FIELDS, KIND};
use gesso_core::blocks;
use gesso_core::changes::Node;
use gesso_db::DbError;
use gesso_render::addon::{Field, FieldType, Setting, SettingType};
use serde_json::{Map, Value};
use sqlx::SqliteConnection;
use std::fmt::Write as _;

/// What stands behind `addon` in an outline.
pub(super) fn shown(node: &Node, names: &Names) -> String {
    let block = node.props.get(BLOCK).and_then(Value::as_str);
    let mut out = format!(" {}", seen(block.unwrap_or_default().to_owned()));
    if let Some(fields) = node.props.get(FIELDS) {
        let mut fields = fields.clone();
        addons::rewrite(&mut fields, &mut |key, value| {
            Some(match key {
                "href" | "src" => names.shown(value).to_owned(),
                _ => value.to_owned(),
            })
        });
        let _ = write!(out, " {FIELDS}={}", seen(fields.to_string()));
    }
    out
}

/// The value of `fields` as it is stored. What is not named stays, and `null`
/// takes a field away. Which fields the block has is asked when it is stored.
pub(super) async fn said(
    conn: &mut SqliteConnection,
    names: &mut Names,
    node: &Node,
    value: &Value,
) -> Result<Value, Problem> {
    let shape = || wrong(FIELDS, value, say::ADDON_FIELDS);
    let given = value.as_object().ok_or_else(shape)?;
    let mut out = node.props.get(FIELDS).and_then(Value::as_object).cloned();
    let out = out.get_or_insert_default();
    for (id, value) in given {
        if value.is_null() {
            out.remove(id);
            continue;
        }
        let mut field = value.as_object().ok_or_else(shape)?.clone();
        match field.get_mut("list") {
            Some(Value::Array(entries)) => {
                for entry in entries {
                    let entry = entry.as_object_mut().ok_or_else(shape)?;
                    for value in entry.values_mut() {
                        one(conn, names, value.as_object_mut().ok_or_else(shape)?).await?;
                    }
                }
            }
            _ => one(conn, names, &mut field).await?,
        }
        out.insert(id.clone(), field.into());
    }
    let out = Value::Object(std::mem::take(out));
    match blocks::prop(KIND, FIELDS).is_some_and(|prop| prop.accepts(&out)) {
        true => Ok(out),
        false => Err(shape().into()),
    }
}

/// A value that is not a list, with its address as the site has it.
async fn one(
    conn: &mut SqliteConnection,
    names: &mut Names,
    field: &mut Map<String, Value>,
) -> Result<(), Problem> {
    for (key, value) in field.iter_mut() {
        match key.as_str() {
            "href" => *value = link(conn, names, string(key, value)?).await?.into(),
            "src" => *value = file(conn, names, key, value, Some("image")).await?.0.into(),
            "text" | "alt" => *value = string(key, value)?.trim().into(),
            _ => {}
        }
    }
    Ok(())
}

/// One line for each block that the add-ons of a site bring. Empty without any.
pub(crate) async fn told(conn: &mut SqliteConnection, site: &str) -> Result<String, DbError> {
    let all = gesso_db::addons::blocks_in(conn, site).await?;
    let mut out = String::new();
    for block in all.iter() {
        let spec = &block.spec;
        let name = &block.name;
        let _ = write!(out, "{KIND} block={name}: {}. {}", spec.name, spec.about);
        if !spec.fields.is_empty() {
            let _ = write!(out, " fields: {}.", fields(&spec.fields));
        }
        if !spec.options.is_empty() {
            let all: Vec<_> = spec.options.iter().map(option).collect();
            let _ = write!(out, " options: {}.", all.join(", "));
        }
        out.push('\n');
    }
    Ok(seen(out))
}

fn fields(all: &[Field]) -> String {
    let one = |field: &Field| {
        let id = &field.id;
        match field.kind {
            FieldType::Text => format!("{id} {{\"text\"}}"),
            FieldType::Link => format!("{id} {{\"href\"}}"),
            FieldType::Picture => format!("{id} {{\"src\", \"alt\"}}"),
            FieldType::Number => format!("{id} {{\"number\"}}"),
            FieldType::List => format!("{id} {{\"list\": [{{{}}}]}}", fields(&field.fields)),
        }
    };
    all.iter().map(one).collect::<Vec<_>>().join(", ")
}

fn option(one: &Setting) -> String {
    let takes = match one.kind {
        SettingType::Flag => "true or false".to_owned(),
        SettingType::Number => "a number".to_owned(),
        SettingType::Text => "text".to_owned(),
        SettingType::Choice => {
            let ids: Vec<&str> = one.choices.iter().map(|choice| &*choice.id).collect();
            ids.join(" | ")
        }
    };
    format!("{} ({takes})", one.id)
}
