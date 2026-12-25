//! What can be written into a block of an add-on, and how its look can change.

use super::file::{line, Problem};
use crate::sanitize::{sanitize_url, UrlKind};
use gesso_core::addons::{is_key, MAX_ENTRIES};
use gesso_core::blocks::is_name;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;

const MAX_CHOICES: usize = 30;
/// Characters of one text.
const MAX_TEXT: usize = 5000;

/// A word, link, picture, number or list. `start` is what a new block has.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: FieldType,
    /// A text of several lines.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lines: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<Value>,
    /// Of each entry of a list.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    Text,
    Link,
    Picture,
    Number,
    List,
}

/// Something that is switched, chosen or counted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: SettingType,
    pub start: Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SettingType {
    Flag,
    Choice,
    Number,
    /// Only for a program.
    Text,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub id: String,
    pub name: String,
}

pub(super) fn check_fields(fields: &[Field], outer: bool) -> Result<(), Problem> {
    let mut seen = BTreeSet::new();
    for field in fields {
        let wrong = |message: &str| Err(Problem::new(&field.id, message));
        key(&field.id, &mut seen)?;
        line(&field.id, &field.name, 60)?;
        let is_list = field.kind == FieldType::List;
        if is_list && !outer {
            return wrong("A list cannot stand in a list.");
        }
        if is_list == field.fields.is_empty() {
            return wrong("A list needs the fields of its entries, and nothing else has them.");
        }
        if field.lines && field.kind != FieldType::Text {
            return wrong("Only a text has lines.");
        }
        check_fields(&field.fields, false).map_err(|problem| problem.within(&field.id))?;
        if let Some(start) = &field.start {
            if field.kind == FieldType::Picture {
                return wrong("A picture cannot be there from the start: a new block has none.");
            }
            if field
                .started()
                .and_then(|value| field.problem(&value))
                .is_some()
                || field.started().is_none()
            {
                return wrong(&format!("The block cannot start with {start}."));
            }
        }
    }
    Ok(())
}

pub(super) fn check_settings(settings: &[Setting], program: bool) -> Result<(), Problem> {
    let mut seen = BTreeSet::new();
    for one in settings {
        let wrong = |message: &str| Err(Problem::new(&one.id, message));
        key(&one.id, &mut seen)?;
        line(&one.id, &one.name, 60)?;
        if one.kind == SettingType::Text && !program {
            return wrong("Words of a block are a field, so that writing may change them.");
        }
        if (one.kind == SettingType::Choice) == one.choices.is_empty()
            || one.choices.len() > MAX_CHOICES
        {
            return wrong("A choice needs up to 30 choices, and nothing else has them.");
        }
        let mut ids = BTreeSet::new();
        for choice in &one.choices {
            line(&one.id, &choice.name, 60)?;
            if !is_name(&choice.id) || !ids.insert(&choice.id) {
                return wrong("Each choice needs an id of its own, such as two-columns.");
            }
        }
        let limits = one.min.is_some() || one.max.is_some();
        if limits && (one.kind != SettingType::Number || one.min > one.max && one.max.is_some()) {
            return wrong("Only a number has a smallest and a largest value.");
        }
        if !one.takes(&one.start) {
            return wrong("It cannot start with this value.");
        }
    }
    Ok(())
}

fn key<'a>(id: &'a str, seen: &mut BTreeSet<&'a str>) -> Result<(), Problem> {
    if !is_key(id) || super::expr::RESERVED.contains(&id) {
        return Err(Problem::new(
            id,
            "Use an id of small letters, digits and _ that no function has.",
        ));
    }
    match seen.insert(id) {
        true => Ok(()),
        false => Err(Problem::new(id, "Two have this id.")),
    }
}

impl Field {
    /// `start` as a page stores it.
    #[must_use]
    pub fn started(&self) -> Option<Value> {
        let start = self.start.as_ref()?;
        Some(match self.kind {
            FieldType::Text => json!({"text": start}),
            FieldType::Link => json!({"href": start}),
            FieldType::Number => json!({"number": start}),
            FieldType::Picture => return None,
            FieldType::List => {
                let entry = |entry: &Value| -> Option<Value> {
                    let given = entry.as_object()?;
                    let mut out = Map::new();
                    for (id, start) in given {
                        let field = self.fields.iter().find(|field| field.id == *id)?;
                        let field = Self {
                            start: Some(start.clone()),
                            ..field.clone()
                        };
                        out.insert(id.clone(), field.started()?);
                    }
                    Some(Value::Object(out))
                };
                let entries: Option<Vec<_>> = start.as_array()?.iter().map(entry).collect();
                json!({"list": entries?})
            }
        })
    }

    /// What is wrong with `value` as it is stored.
    #[must_use]
    pub fn problem(&self, value: &Value) -> Option<String> {
        let name = &self.name;
        let get = |key: &str| value.get(key).and_then(Value::as_str);
        let wrong = match self.kind {
            FieldType::Text => match get("text") {
                None => format!("{name} takes text."),
                Some(text) if text.chars().count() > MAX_TEXT => {
                    format!("{name} takes at most {MAX_TEXT} characters.")
                }
                Some(text) if !self.lines && text.contains('\n') => {
                    format!("{name} takes one line.")
                }
                Some(_) => return None,
            },
            FieldType::Link => match get("href") {
                Some(href) if href.is_empty() || sanitize_url(href, UrlKind::Link).is_some() => {
                    return None
                }
                _ => format!("{name} takes a link."),
            },
            FieldType::Picture => match get("src") {
                Some(src) if src.is_empty() || sanitize_url(src, UrlKind::Resource).is_some() => {
                    return None
                }
                _ => format!("{name} takes a picture."),
            },
            FieldType::Number => match value.get("number").and_then(Value::as_f64) {
                Some(number) if number.abs() <= 1e12 => return None,
                _ => format!("{name} takes a number."),
            },
            FieldType::List => match value.get("list").and_then(Value::as_array) {
                Some(entries) if entries.len() <= MAX_ENTRIES => {
                    return entries.iter().find_map(|entry| {
                        let entry = entry.as_object()?;
                        problem_in(&self.fields, entry, &Map::new())
                    })
                }
                Some(_) => format!("{name} takes at most {MAX_ENTRIES} entries."),
                None => format!("{name} takes a list."),
            },
        };
        Some(wrong)
    }
}

/// What is wrong with stored values. One that `before` has as well may stay:
/// an add-on that was updated can ask for something else than it did.
#[must_use]
pub fn problem_in(
    fields: &[Field],
    values: &Map<String, Value>,
    before: &Map<String, Value>,
) -> Option<String> {
    let changed = values
        .iter()
        .filter(|(id, value)| before.get(*id) != Some(value));
    changed.into_iter().find_map(
        |(id, value)| match fields.iter().find(|field| field.id == **id) {
            Some(field) => field.problem(value),
            None => Some(format!("This block has no field called {id}.")),
        },
    )
}

impl Setting {
    #[must_use]
    pub fn takes(&self, value: &Value) -> bool {
        match self.kind {
            SettingType::Flag => value.is_boolean(),
            SettingType::Choice => value
                .as_str()
                .is_some_and(|id| self.choices.iter().any(|choice| choice.id == id)),
            SettingType::Number => value.as_f64().is_some_and(|number| {
                number.abs() <= 1e12
                    && self.min.is_none_or(|min| number >= min)
                    && self.max.is_none_or(|max| number <= max)
            }),
            SettingType::Text => value
                .as_str()
                .is_some_and(|text| text.chars().count() <= MAX_TEXT),
        }
    }

    /// The value in `values`, or the one it starts with.
    #[must_use]
    pub fn of<'a>(&'a self, values: Option<&'a Value>) -> &'a Value {
        let chosen = values.and_then(|values| values.get(&self.id));
        chosen
            .filter(|value| self.takes(value))
            .unwrap_or(&self.start)
    }
}

/// The same as [`problem_in`] for the look of a block or the settings of a program.
#[must_use]
pub fn problem_with(
    settings: &[Setting],
    values: &Map<String, Value>,
    before: &Map<String, Value>,
) -> Option<String> {
    let changed = values
        .iter()
        .filter(|(id, value)| before.get(*id) != Some(value));
    changed.into_iter().find_map(
        |(id, value)| match settings.iter().find(|one| one.id == **id) {
            Some(one) if one.takes(value) => None,
            Some(one) => Some(format!("{} does not take this value.", one.name)),
            None => Some(format!("There is nothing called {id} here.")),
        },
    )
}
