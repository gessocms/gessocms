//! Exports made of plain rows: CSV (Webflow's or anybody's) and JSON.

use super::assets::Assets;
use super::build::{Budget, Parts};
use super::bundle::*;
use super::csv::Reader;
use super::json::{broken, Guard};
use super::notes::{NoteKind, Origin};
use super::table::{self, columns, weight, Row, Table};
use super::{Limits, ParseError};
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};
use std::cell::Cell;
use std::io::{BufReader, Read};
use std::rc::Rc;

/// Columns kept of one table while reading. The field limit applies later.
const MAX_NAMES: usize = 1000;
/// Bytes one JSON row may take.
const MAX_ROW: u64 = 16 * 1024 * 1024;

/// Tables collected from one or several files.
#[derive(Default)]
pub struct Tables {
    list: Vec<Table>,
    is_webflow: bool,
    is_json: bool,
}

impl Tables {
    pub fn read_csv<R: Read>(
        &mut self,
        name: &str,
        head: &str,
        input: R,
        limits: &Limits,
        budget: &mut Budget,
        assets: &mut Assets,
    ) -> Result<(), ParseError> {
        let mut reader = Reader::new(input, head, limits);
        let Some(header) = reader.next()? else {
            return Ok(());
        };
        let names = unique_names(header.cells);
        let has = |n: &str| names.iter().any(|c| c.eq_ignore_ascii_case(n));
        let is_webflow = has("Slug") && has("Collection ID") && has("Item ID");
        let at = |n: &str| names.iter().position(|c| c.eq_ignore_ascii_case(n));
        let (published, item) = (at("Published On"), at("Item ID"));
        let mut rows = Vec::new();
        let mut long = 0;
        while let Some(record) = reader.next()? {
            if rows.len() >= limits.max_items {
                return Err(ParseError::TooLarge("number of items"));
            }
            budget.text(record.cells.iter().map(|c| c.len() + 32).sum())?;
            let mut cells = record.cells;
            if cells.len() > names.len() {
                long += 1;
                cells.truncate(names.len());
            }
            let cell = |i: Option<usize>| i.and_then(|i| cells.get(i)).filter(|c| !c.is_empty());
            rows.push(Row {
                id: match cell(item) {
                    Some(id) if is_webflow => id.clone(),
                    _ => format!("line {}", record.line),
                },
                // Webflow leaves the date empty for what never went live.
                is_draft: is_webflow && published.is_some() && cell(published).is_none(),
                cells: cells.into_iter().map(Value::String).collect(),
                ..Row::default()
            });
        }
        let table = file_table(name);
        let origin = Origin {
            collection: String::new(),
            id: name.to_owned(),
            title: name.to_owned(),
        };
        if long > 0 || reader.stray_quotes > 0 {
            assets.notes.add_many(
                NoteKind::File,
                "rows",
                "Some rows have more cells than the first line has names, or quotes in the wrong place. Please check them.",
                Some(&origin),
                long + reader.stray_quotes,
            );
        }
        if reader.repaired() {
            assets.notes.add(
                NoteKind::File,
                "encoding",
                "Some characters were not valid UTF-8 and were read as Windows-1252.",
                Some(&origin),
            );
        }
        self.is_webflow |= is_webflow;
        self.list.push(Table {
            kind: kind_of(&table),
            folder: is_webflow.then(|| super::slug::slugify(&table)),
            name: table,
            names,
            rows,
            status: if is_webflow {
                Status::Published
            } else {
                Status::Draft
            },
        });
        Ok(())
    }

    /// A list of objects, an object of such lists, or one object per line.
    pub fn read_json<R: Read>(
        &mut self,
        name: &str,
        input: R,
        limits: &Limits,
        budget: &mut Budget,
    ) -> Result<(), ParseError> {
        let guard = Guard::new(input, limits);
        let mut collect = Collect {
            row_cap: guard.row_cap(),
            tables: Vec::new(),
            loose: Vec::new(),
            budget,
            max_items: limits.max_items,
            error: None,
        };
        let mut json = serde_json::Deserializer::from_reader(BufReader::new(guard));
        loop {
            let result = (&mut collect).deserialize(&mut json);
            if let Some(e) = collect.error.take() {
                return Err(e);
            }
            result.map_err(|e| broken(&e))?;
            // Another object may follow on the next line.
            collect.row_cap.set(MAX_ROW);
            match json.end() {
                Ok(()) => break,
                Err(e) if e.is_io() => return Err(broken(&e)),
                Err(_) => {}
            }
        }
        let main = file_table(name);
        let Collect { tables, loose, .. } = collect;
        let loose = (!loose.is_empty()).then(|| (String::new(), loose));
        for (key, rows) in tables.into_iter().chain(loose) {
            // `{"data": […]}` is only a wrapper around the one list.
            let wrapper = [
                "", "data", "items", "results", "entries", "rows", "records", "docs", "nodes",
            ];
            let table = match wrapper.contains(&key.to_lowercase().as_str()) {
                true => main.clone(),
                false => super::build::label(&key),
            };
            let rows = rows
                .into_iter()
                .enumerate()
                .map(|(i, map)| {
                    let row = Row {
                        id: format!("row {}", i + 1),
                        ..Row::default()
                    };
                    (row, map)
                })
                .collect();
            let (names, rows) = columns(rows, MAX_NAMES);
            self.list.push(Table {
                kind: kind_of(&table),
                name: table,
                names,
                rows,
                status: Status::Draft,
                folder: None,
            });
        }
        self.is_json = true;
        Ok(())
    }

    pub fn convert(
        self,
        limits: &Limits,
        budget: &mut Budget,
        mut assets: Assets,
    ) -> Result<ImportBundle, ParseError> {
        let format = match (self.is_webflow, self.is_json) {
            (true, _) => Format::Webflow,
            (_, true) => Format::Json,
            _ => Format::Csv,
        };
        let mut parts = Parts::new(format);
        parts.site.url = assets
            .site()
            .map(|u| u.as_str().trim_end_matches('/').to_owned());
        table::convert(self.list, &mut parts, limits, budget, &mut assets)?;
        if !self.is_webflow {
            let drafts = parts
                .collections
                .iter()
                .filter(|c| c.kind != CollectionKind::Terms && c.kind != CollectionKind::Authors)
                .flat_map(|c| &c.items)
                .filter(|i| i.status == Status::Draft)
                .count();
            if drafts > 0 {
                assets.notes.add_many(
                    NoteKind::Visibility,
                    "draft",
                    "The file does not say that these are published. They come in as drafts.",
                    None,
                    drafts,
                );
            }
        }
        parts.finish(assets)
    }
}

/// Reads tables out of JSON of a shape that is only known once it is seen.
struct Collect<'a> {
    row_cap: Rc<Cell<u64>>,
    tables: Vec<(String, Vec<Map<String, Value>>)>,
    /// Objects that stand on their own.
    loose: Vec<Map<String, Value>>,
    budget: &'a mut Budget,
    max_items: usize,
    /// The reason of a stop, which serde can only carry as text.
    error: Option<ParseError>,
}

impl Collect<'_> {
    fn keep<E: serde::de::Error>(
        &mut self,
        name: Option<&str>,
        map: Map<String, Value>,
    ) -> Result<(), E> {
        let weight: usize = map.iter().map(|(k, v)| 32 + k.len() + weight(v)).sum();
        let rows = match name {
            None => &mut self.loose,
            Some(name) => {
                if self.tables.last().is_none_or(|(n, _)| n != name) {
                    self.tables.push((name.to_owned(), Vec::new()));
                }
                match self.tables.last_mut() {
                    Some((_, rows)) => rows,
                    None => return Ok(()),
                }
            }
        };
        rows.push(flat(map));
        let too_many = rows.len() > self.max_items || self.tables.len() > 200;
        let result = match too_many {
            true => Err(ParseError::TooLarge("number of items")),
            false => self.budget.text(weight),
        };
        self.row_cap.set(MAX_ROW);
        result.map_err(|e| {
            self.error = Some(e);
            E::custom("over the limit")
        })
    }
}

impl<'de> DeserializeSeed<'de> for &mut Collect<'_> {
    type Value = ();

    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
        self.row_cap.set(MAX_ROW);
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for &mut Collect<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a list of objects")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<(), A::Error> {
        List {
            name: "",
            collect: self,
        }
        .visit_seq(seq)
        .map(|_| ())
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        // Lists of objects are tables. With none of those the object itself
        // is a row.
        let mut own = Map::new();
        let before = self.tables.len();
        while let Some(key) = map.next_key::<String>()? {
            let value = map.next_value_seed(List {
                name: &key,
                collect: self,
            })?;
            if let Some(value) = value {
                own.insert(key, value);
            }
        }
        if self.tables.len() == before && !own.is_empty() {
            self.keep(None, own)?;
        }
        Ok(())
    }
}

/// Rows of the table `name`. Returns the value when it is not a table.
struct List<'a, 'b> {
    name: &'a str,
    collect: &'a mut Collect<'b>,
}

impl<'de> DeserializeSeed<'de> for List<'_, '_> {
    type Value = Option<Value>;

    fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<Self::Value, D::Error> {
        d.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for List<'_, '_> {
    type Value = Option<Value>;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a value")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut rest: Vec<Value> = Vec::new();
        while let Some(value) = seq.next_element::<Value>()? {
            match value {
                Value::Object(map) => self.collect.keep(Some(self.name), map)?,
                other if rest.len() < 1000 => rest.push(other),
                _ => {}
            }
        }
        Ok((!rest.is_empty()).then_some(Value::Array(rest)))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        // One wrapper more, as in `{"data": {"posts": […]}}`.
        let mut own = Map::new();
        while let Some(key) = map.next_key::<String>()? {
            let value: Value = map.next_value()?;
            match value {
                Value::Array(list) if !list.is_empty() && list.iter().all(Value::is_object) => {
                    for row in list {
                        if let Value::Object(row) = row {
                            self.collect.keep(Some(&key), row)?;
                        }
                    }
                }
                other => {
                    own.insert(key, other);
                }
            }
        }
        Ok((!own.is_empty()).then_some(Value::Object(own)))
    }

    fn visit_bool<E>(self, v: bool) -> Result<Self::Value, E> {
        Ok(Some(v.into()))
    }

    fn visit_i64<E>(self, v: i64) -> Result<Self::Value, E> {
        Ok(Some(v.into()))
    }

    fn visit_u64<E>(self, v: u64) -> Result<Self::Value, E> {
        Ok(Some(v.into()))
    }

    fn visit_f64<E>(self, v: f64) -> Result<Self::Value, E> {
        Ok(Some(v.into()))
    }

    fn visit_str<E>(self, v: &str) -> Result<Self::Value, E> {
        Ok(Some(v.into()))
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(None)
    }
}

/// Undo wrappers around the values: `{"attributes": {…}}` of Strapi,
/// `{"fields": {…}}` of Airtable and `{"rendered": "…"}` of WordPress.
fn flat(map: Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    let single = |v: Value| match v {
        Value::Object(mut inner) if inner.contains_key("rendered") => {
            inner.remove("rendered").unwrap_or_default()
        }
        other => other,
    };
    for (key, value) in map {
        match value {
            Value::Object(inner) if key == "attributes" || key == "fields" => {
                for (key, value) in inner {
                    out.entry(key).or_insert_with(|| single(value));
                }
            }
            value => {
                out.insert(key, single(value));
            }
        }
    }
    out
}

fn unique_names(cells: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    cells
        .into_iter()
        .enumerate()
        .map(|(i, name)| {
            let name = name.trim().trim_matches('"');
            let name = match name.is_empty() {
                true => format!("Column {}", i + 1),
                false => name.to_owned(),
            };
            match seen.insert(name.clone()) {
                true => name,
                false => format!("{name} {}", i + 1),
            }
        })
        .collect()
}

/// `exports/Harbour Oak - Blog Posts - 65f0c1a2b3.csv` → `Blog Posts`.
fn file_table(path: &str) -> String {
    let file = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    let parts: Vec<&str> = stem.split(" - ").map(str::trim).collect();
    let is_id = |s: &str| s.len() >= 20 && s.bytes().all(|b| b.is_ascii_hexdigit());
    let name = match parts.as_slice() {
        [.., name, id] if is_id(id) => name,
        [_, name] => name,
        _ => stem,
    };
    match super::build::label(name) {
        name if name.is_empty() => "Items".into(),
        name => name,
    }
}

fn kind_of(name: &str) -> CollectionKind {
    let name = name.to_lowercase();
    let articles = ["post", "article", "blog", "news", "stories"];
    match articles.iter().any(|a| name.contains(a)) {
        true => CollectionKind::Posts,
        false => CollectionKind::Other,
    }
}
