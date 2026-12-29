//! All facts of all locations in one table, as a file that a spreadsheet
//! opens, and back. A file says first what it would change.

use super::{head_only, Desk};
use crate::auth::doors::Part;
use crate::auth::AuthUser;
use crate::content::live::{self, Actor};
use crate::forms::csv::escape_cell;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{AppState, ClientIp};
use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json};
use gesso_core::content::address::slugify;
use gesso_core::content::value::{check_draft, is_date};
use gesso_core::content::{new_id, validate_slug, Field, FieldType, Item, ItemStatus};
use gesso_core::roles::Permission;
use gesso_db::changes::SaveError;
use gesso_db::locations::Entry;
use gesso_db::revisions::Base;
use gesso_db::{audit, items, DbError};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::{Connection, SqliteConnection};
use std::collections::{HashMap, HashSet};

const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];
/// Room for that many of them with every field filled in.
pub(super) const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ROWS: usize = 5_000;
/// Problems in an answer. More do not help anybody.
const TOLD: usize = 50;
/// Numbers of the lines that have the same problem.
const LINES: usize = 20;
/// The column with the last part of the address of a location's page. Files of
/// before call it `address`.
const WEB: &str = "web_address";
/// What other programs and languages call a column, small and without signs.
const ALSO: &[(&str, &[&str])] = &[
    (WEB, &["webaddress", "slug"]),
    (
        "name",
        &[
            "storename",
            "shopname",
            "locationname",
            "branchname",
            "store",
            "shop",
            "location",
            "branch",
            "nome",
            "nomedaloja",
            "loja",
            "nombre",
            "nombredelatienda",
            "tienda",
        ],
    ),
    (
        "street",
        &[
            "streetaddress",
            "address1",
            "addressline1",
            "streetandnumber",
            "endereço",
            "endereco",
            "rua",
            "dirección",
            "direccion",
            "calle",
        ],
    ),
    (
        "postcode",
        &[
            "zip",
            "zipcode",
            "postalcode",
            "cep",
            "códigopostal",
            "codigopostal",
        ],
    ),
    ("town", &["city", "cidade", "ciudad"]),
    (
        "region",
        &["state", "province", "county", "estado", "provincia"],
    ),
    ("country", &["país", "pais"]),
    (
        "phone",
        &[
            "phonenumber",
            "telephone",
            "tel",
            "telefone",
            "teléfono",
            "telefono",
        ],
    ),
    ("email", &["mail", "emailaddress"]),
    ("lat", &["latitude"]),
    ("lng", &["longitude", "lon", "long"]),
    ("mon", &["monday", "segunda", "segundafeira", "lunes"]),
    ("tue", &["tuesday", "terça", "terçafeira", "martes"]),
    ("wed", &["wednesday", "quarta", "quartafeira", "miércoles"]),
    ("thu", &["thursday", "quinta", "quintafeira", "jueves"]),
    ("fri", &["friday", "sexta", "sextafeira", "viernes"]),
    ("sat", &["saturday", "sábado", "sabado"]),
    ("sun", &["sunday", "domingo"]),
];
/// Rows that are written before others get their turn.
const AT_ONCE: usize = 100;

/// Fields with one plain value.
fn plain(field: &Field) -> bool {
    matches!(
        field.field_type,
        FieldType::Text
            | FieldType::LongText
            | FieldType::Email
            | FieldType::Url
            | FieldType::Number
            | FieldType::Date
            | FieldType::Bool
            | FieldType::Select
    )
}

fn has(desk: &Desk, key: &str) -> bool {
    desk.fields
        .iter()
        .any(|f| f.key == key && f.field_type == FieldType::Repeater)
}

fn columns(desk: &Desk) -> Vec<String> {
    let mut out = vec![WEB.to_owned()];
    out.extend(
        desk.fields
            .iter()
            .filter(|f| plain(f))
            .map(|f| f.key.clone()),
    );
    if has(desk, "groups") {
        out.push("groups".into());
    }
    if has(desk, "hours") {
        out.extend(DAYS.map(str::to_owned));
    }
    if has(desk, "special_hours") {
        out.push("special_hours".into());
    }
    out
}

fn rows_of<'a>(data: &'a Map<String, Value>, key: &str) -> impl Iterator<Item = &'a Value> {
    data.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn cell(entry: &Entry, column: &str) -> String {
    let of = |row: &Value, key: &str| -> String {
        row.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .trim()
            .to_owned()
    };
    if let Some(day) = DAYS.iter().find(|day| **day == column) {
        let open = rows_of(&entry.data, "hours").filter(|row| of(row, "day") == *day);
        let mut open: Vec<String> = open
            .map(|row| format!("{}-{}", of(row, "opens"), of(row, "closes")))
            .collect();
        open.sort();
        return open.join(", ");
    }
    match column {
        WEB => entry.slug.clone(),
        "groups" => {
            let names: Vec<String> = rows_of(&entry.data, "groups")
                .map(|r| of(r, "name"))
                .collect();
            names.join("; ")
        }
        "special_hours" => {
            let days = rows_of(&entry.data, "special_hours").map(|row| {
                let (from, until) = (of(row, "from"), of(row, "until"));
                let days = match until.is_empty() || until == from {
                    true => from,
                    false => [&from, " to ", &until].concat(),
                };
                let open = match (of(row, "opens"), of(row, "closes")) {
                    (opens, closes) if !opens.is_empty() && !closes.is_empty() => {
                        format!("{opens}-{closes}")
                    }
                    _ => "closed".to_owned(),
                };
                format!("{days} {open} {}", of(row, "note"))
                    .trim()
                    .to_owned()
            });
            days.collect::<Vec<_>>().join("; ")
        }
        key => match entry.data.get(key) {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Null) | None => String::new(),
            Some(value) => value.to_string(),
        },
    }
}

pub(super) async fn export(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
) -> Res<Response> {
    let reach = user.0.reach();
    head_only(&reach)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let desk = Desk::open(&mut conn, &site).await?;
    let all = desk.entries(&mut conn, &reach).await?;
    drop(conn);
    let columns = columns(&desk);
    let line = |cells: Vec<String>| {
        let cells: Vec<String> = cells.iter().map(|cell| escape_cell(cell)).collect();
        cells.join(",") + "\r\n"
    };
    // Spreadsheets read letters with accents right after this mark.
    let mut out = String::from("\u{feff}");
    out.push_str(&line(columns.clone()));
    for entry in &all {
        out.push_str(&line(
            columns.iter().map(|column| cell(entry, column)).collect(),
        ));
    }
    let ip = ip.to_string();
    let by = Some(user.0.user_id.as_str());
    let detail = format!("{} locations", all.len());
    let id = Some(desk.collection.id.as_str());
    let mut tx = gesso_db::turn(&state.pool).await?;
    audit::record(&mut *tx, "item.export", by, id, Some(&ip), Some(&detail)).await?;
    drop(tx);
    let name = format!("attachment; filename=\"{}.csv\"", desk.collection.slug);
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
            (header::CONTENT_DISPOSITION, name),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        out,
    )
        .into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct File {
    csv: String,
    /// Write it. Without, the answer says what would change.
    #[serde(default)]
    apply: bool,
    /// What somebody said a column is, by the name in the first line: a key, or
    /// nothing to leave it out. The others are recognised by their names.
    #[serde(default)]
    columns: HashMap<String, String>,
}

impl WireBody for File {
    const MAX_BYTES: usize = 8 * 1024 * 1024;
    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// The cells of a CSV file, with commas or semicolons between them. Cells in
/// quotation marks can go over several lines. Each row has the number that the
/// spreadsheet shows beside it, also below rows that are empty.
fn read_csv(text: &str) -> Vec<(usize, Vec<String>)> {
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().next().unwrap_or_default();
    let by = match first.matches(';').count() > first.matches(',').count() {
        true => ';',
        false => ',',
    };
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            c if quoted => cell.push(c),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c if c == by => row.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    let filled = |row: &Vec<String>| row.iter().any(|cell| !cell.trim().is_empty());
    let rows = rows.into_iter().enumerate();
    rows.map(|(n, row)| (n + 1, row))
        .filter(|(_, row)| filled(row))
        .collect()
}

/// `9:00-12:30` as two times with two digits each.
fn span(text: &str) -> Option<(String, String)> {
    let (opens, closes) = text.split_once(['-', '–'])?;
    let time = |raw: &str| {
        let (hour, minute) = raw.trim().split_once(':').unwrap_or((raw.trim(), "00"));
        let (hour, minute): (u32, u32) = (hour.parse().ok()?, minute.parse().ok()?);
        (hour < 24 && minute < 60).then(|| format!("{hour:02}:{minute:02}"))
    };
    Some((time(opens)?, time(closes)?))
}

fn other_day(text: &str) -> Option<Value> {
    let (days, rest) = match text.split_once(" to ") {
        Some((from, rest)) => {
            let (until, rest) = rest.trim().split_once(' ').unwrap_or((rest.trim(), ""));
            ((from.trim(), Some(until)), rest)
        }
        None => {
            let (from, rest) = text.trim().split_once(' ').unwrap_or((text.trim(), ""));
            ((from, None), rest)
        }
    };
    let (from, until) = days;
    if !is_date(from) || until.is_some_and(|until| !is_date(until) || until < from) {
        return None;
    }
    let (open, note) = rest.trim().split_once(' ').unwrap_or((rest.trim(), ""));
    let mut out = Map::new();
    out.insert("from".into(), from.into());
    out.extend(until.map(|until| ("until".to_owned(), until.into())));
    match (open, span(open)) {
        ("closed" | "", _) => {}
        (_, Some((opens, closes))) => {
            out.insert("opens".into(), opens.into());
            out.insert("closes".into(), closes.into());
        }
        _ => return None,
    }
    if !note.trim().is_empty() {
        out.insert("note".into(), note.trim().into());
    }
    Some(Value::Object(out))
}

fn parts_of(text: &str, by: char) -> impl Iterator<Item = &str> {
    text.split(by)
        .map(str::trim)
        .filter(|part| !part.is_empty())
}

/// The key behind each name in the first line, each key once. What somebody
/// chose comes first, then the names that Gesso itself uses, then other words.
fn assign(
    desk: &Desk,
    known: &[String],
    head: &[String],
    rows: &[(usize, Vec<String>)],
    chosen: &HashMap<String, String>,
) -> Vec<Option<String>> {
    let mut out: Vec<Option<String>> = vec![None; head.len()];
    let mut taken: HashSet<String> = HashSet::new();
    let mut put = |at: usize, key: &str| {
        if out[at].is_none() && taken.insert(key.to_owned()) {
            out[at] = Some(key.to_owned());
        }
    };
    let named = |at: usize| head[at].trim();
    let open: Vec<usize> = (0..head.len())
        .filter(|at| !named(*at).is_empty() && !chosen.contains_key(named(*at)))
        .collect();
    for at in 0..head.len() {
        if let Some(key) = chosen.get(named(at)).filter(|key| !key.is_empty()) {
            put(at, key);
        }
    }
    // For many people the address is the street. Files of before mean the page.
    let is_page = |at: usize| {
        let cells = rows.iter().filter_map(|(_, row)| row.get(at));
        cells
            .map(|cell| cell.trim())
            .filter(|cell| !cell.is_empty())
            .all(|cell| validate_slug(cell, false).is_ok())
    };
    for &at in &open {
        let name = named(at);
        let same = known.iter().find(|key| key.eq_ignore_ascii_case(name));
        let field = desk
            .fields
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(name) && known.contains(&f.key));
        if let Some(key) = same.or(field.map(|f| &f.key)) {
            put(at, key);
        } else if name.eq_ignore_ascii_case("address") {
            let key = if is_page(at) { WEB } else { "street" };
            if known.iter().any(|one| one == key) {
                put(at, key);
            }
        }
    }
    for at in open {
        let name: String = named(at)
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        let other = ALSO.iter().find(|(_, also)| also.contains(&name.as_str()));
        let title = desk.collection.title_field.as_deref();
        let key = other.map(|(key, _)| match *key {
            "name" => title.unwrap_or(key),
            key => key,
        });
        if let Some(key) = key.filter(|key| known.iter().any(|one| one == key)) {
            put(at, key);
        }
    }
    out
}

/// One entry for all lines with the same problem.
struct Problems {
    /// Lines that have one.
    count: usize,
    /// The field, what is wrong, and the lines.
    list: Vec<(String, String, Vec<usize>, usize)>,
    /// Where each is in the list.
    places: HashMap<(String, String), usize>,
}

impl Problems {
    fn new() -> Self {
        Self {
            count: 0,
            list: Vec::new(),
            places: HashMap::new(),
        }
    }

    fn add(&mut self, line: usize, field: &str, message: &str) {
        self.count += 1;
        let key = (field.to_owned(), message.to_owned());
        let next = self.list.len();
        let at = *self.places.entry(key).or_insert(next);
        if at == next {
            let (field, message) = (field.to_owned(), message.to_owned());
            self.list.push((field, message, Vec::new(), 0));
        }
        let (_, _, lines, count) = &mut self.list[at];
        *count += 1;
        if lines.len() < LINES {
            lines.push(line);
        }
    }

    fn told(&self) -> Vec<Value> {
        let told = self.list.iter().take(TOLD);
        told.map(|(field, message, lines, count)| {
            let mut one = json!({ "row": lines[0], "field": field, "message": message });
            if *count > 1 {
                one["rows"] = json!(lines);
                one["count"] = json!(count);
            }
            one
        })
        .collect()
    }
}

/// Put the cells of a row into the values of a location.
fn put_row(
    desk: &Desk,
    columns: &[Option<String>],
    row: &[String],
    data: &mut Map<String, Value>,
) -> Result<(), (String, &'static str)> {
    let mut week: Option<Vec<Value>> = None;
    for (column, cell) in columns.iter().zip(row) {
        let (Some(column), cell) = (column, cell.trim()) else {
            continue;
        };
        // A spreadsheet keeps this mark in front of what could be a formula.
        let cell = match cell.strip_prefix('\'') {
            Some(rest) if rest.starts_with(['=', '+', '-', '@']) => rest,
            _ => cell,
        };
        if let Some(day) = DAYS.iter().find(|day| *day == column) {
            let week = week.get_or_insert_with(|| {
                let named = |row: &&Value| {
                    let day = row.get("day").and_then(Value::as_str).unwrap_or_default();
                    !columns.iter().flatten().any(|column| column == day)
                };
                rows_of(data, "hours").filter(named).cloned().collect()
            });
            for part in parts_of(cell, ',').filter(|part| !part.eq_ignore_ascii_case("closed")) {
                let (opens, closes) =
                    span(part).ok_or_else(|| (column.clone(), "Write hours like 09:00-18:00."))?;
                week.push(json!({ "day": day, "opens": opens, "closes": closes }));
            }
            continue;
        }
        let value = match column.as_str() {
            WEB => continue,
            "groups" => parts_of(cell, ';')
                .map(|name| json!({ "name": name }))
                .collect(),
            "special_hours" => {
                let days: Option<Vec<Value>> = parts_of(cell, ';').map(other_day).collect();
                Value::Array(days.ok_or_else(|| {
                    (
                        column.clone(),
                        "Write days like 2027-12-24 to 2027-12-26 closed.",
                    )
                })?)
            }
            key => {
                let field = desk.fields.iter().find(|f| f.key == key);
                match field.map(|f| f.field_type) {
                    _ if cell.is_empty() => Value::Null,
                    Some(FieldType::Number) => {
                        let number = cell.replace(',', ".").parse::<f64>();
                        json!(number.map_err(|_| (column.clone(), "This is not a number."))?)
                    }
                    Some(FieldType::Bool) => {
                        json!(["true", "yes", "1", "x"].contains(&cell.to_lowercase().as_str()))
                    }
                    _ => json!(cell),
                }
            }
        };
        let empty = value.is_null() || value.as_array().is_some_and(Vec::is_empty);
        match empty {
            true => drop(data.remove(column)),
            false => drop(data.insert(column.clone(), value)),
        }
    }
    if let Some(week) = week {
        match week.is_empty() {
            true => drop(data.remove("hours")),
            false => drop(data.insert("hours".into(), week.into())),
        }
    }
    Ok(())
}

/// What becomes of a line, with its number in the file.
enum Row<'f> {
    New(usize, String, Map<String, Value>),
    /// Only its cells count: the rest of the entry is read again when it is
    /// written, so that nobody loses what they saved in between.
    Changed(usize, String, &'f [String]),
}

fn fail_of(status: StatusCode, body: Value) -> Fail {
    Fail::Body(status, Box::new(body))
}

/// Write one line. Returns the entry, unless it is gone or says the same.
async fn write_row(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    (desk, columns): (&Desk, &[Option<String>]),
    row: &Row<'_>,
) -> Res<Option<String>> {
    match row {
        Row::Changed(_, id, cells) => {
            let Some(before) = items::get_in(conn, id).await? else {
                return Ok(None);
            };
            let mut next = before.clone();
            put_row(desk, columns, cells, &mut next.data)
                .map_err(|(field, message)| Fail::field(field, message))?;
            if next.data == before.data {
                return Ok(None);
            }
            let patch = before.patch_to(&next);
            match live::save_item(conn, actor, &before, patch, Base::default()).await {
                Ok(_) => Ok(Some(id.clone())),
                Err(SaveError::Db(error)) => Err(error.into()),
                Err(SaveError::Clash(_)) => Err(DbError::Conflict.into()),
            }
        }
        Row::New(_, slug, data) => {
            let item = Item {
                id: new_id(),
                collection_id: desk.collection.id.clone(),
                slug: slug.clone(),
                data: data.clone(),
                status: ItemStatus::Draft,
                updated_at: 0,
                seo: Map::new(),
                position: 0,
                revision: 0,
                created_at: 0,
                created_by: None,
                deleted_at: None,
                first_published_at: None,
                live: None,
            };
            let item = live::create_item(conn, state, actor, item).await?;
            Ok(Some(item.id))
        }
    }
}

pub(super) async fn import(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Part(reach): Part,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(body): Wire<File>,
) -> Res<Json<Value>> {
    user.require(Permission::Edit)?;
    head_only(&reach)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let desk = Desk::open(&mut conn, &site).await?;
    let all = desk.entries(&mut conn, &reach).await?;
    let mut rows = read_csv(&body.csv).into_iter();
    let (_, head) = rows.next().unwrap_or_default();
    let rows: Vec<(usize, Vec<String>)> = rows.collect();
    if rows.is_empty() || rows.len() > MAX_ROWS {
        return Err(Fail::field(
            "csv",
            "Choose a table with 1 to 5,000 locations below its first line.",
        ));
    }
    let known = self::columns(&desk);
    if (body.columns.values()).any(|key| !key.is_empty() && !known.contains(key)) {
        return Err(Fail::field("columns", "There is no such column."));
    }
    let columns = assign(&desk, &known, &head, &rows, &body.columns);
    let named = head.iter().map(|name| name.trim()).zip(&columns);
    let unknown: Vec<&str> = named
        .filter(|(name, key)| !name.is_empty() && key.is_none())
        .map(|(name, _)| name)
        .collect();
    // The first line below the names shows whether each is read as it was meant.
    let example = rows.first();
    let name_of = |key: &str| desk.fields.iter().find(|f| f.key == key).map(|f| &f.name);
    let read: Vec<Value> = head
        .iter()
        .zip(&columns)
        .enumerate()
        .filter_map(|(at, (named, key))| {
            let cell = example.and_then(|(_, row)| row.get(at)).map_or("", |c| c.trim());
            let (column, key) = (named.trim(), key.as_deref());
            (!column.is_empty()).then(
                || json!({ "column": column, "key": key, "name": key.and_then(name_of), "example": cell }),
            )
        })
        .collect();
    let choices: Vec<Value> = known
        .iter()
        .map(|key| json!({ "key": key, "name": name_of(key) }))
        .collect();
    let title = desk.collection.title_field.clone().unwrap_or_default();
    let place = |key: &str| columns.iter().position(|c| c.as_deref() == Some(key));
    let (address, name) = (place(WEB), place(&title));
    // Nothing can be compared yet. The answer has what is needed to say which it is.
    let nameless = address.is_none() && name.is_none();
    if nameless && body.apply {
        return Err(Fail::field(
            "csv",
            "Say which column has the name of the location, or its web address.",
        ));
    }
    let by_slug: HashMap<&str, &Entry> = all.iter().map(|e| (e.slug.as_str(), e)).collect();
    let mut taken: HashSet<String> = HashSet::new();
    let mut problems = Problems::new();
    let mut out = Vec::new();
    let compared = if nameless { &[] } else { rows.as_slice() };
    for (line, row) in compared {
        let at = |place: Option<usize>| place.and_then(|at| row.get(at)).map_or("", |c| c.trim());
        let slug = match at(address) {
            "" => slugify(at(name)),
            slug => slug.to_owned(),
        };
        let mut wrong = |field: &str, message: &str| problems.add(*line, field, message);
        if validate_slug(&slug, false).is_err() {
            match (at(address), at(name)) {
                ("", "") => wrong(&title, "This line has no name."),
                ("", _) => wrong(&title, "This name makes no web address. Give this line one in a column web_address, such as main-street."),
                _ => wrong(WEB, "This is no web address. Write small letters, digits and hyphens, such as main-street."),
            }
            continue;
        }
        if !taken.insert(slug.clone()) {
            wrong(WEB, "Another line has the same web address or name.");
            continue;
        }
        let old = by_slug.get(slug.as_str());
        let mut data = old.map(|old| old.data.clone()).unwrap_or_default();
        if let Err((field, message)) = put_row(&desk, &columns, row, &mut data) {
            wrong(&field, message);
            continue;
        }
        if data.get(&title).is_none() {
            data.insert(title.clone(), slug.clone().into());
        }
        if let Some(problem) = check_draft(&desk.fields, &data).first() {
            wrong(&problem.field, &problem.message);
            continue;
        }
        match old {
            Some(old) if old.data == data => {}
            Some(old) => out.push(Row::Changed(*line, old.id.clone(), row)),
            None => {
                let taken = items::slug_in_the_way(&mut conn, &desk.collection, &slug, None);
                // One in the trash gives way.
                let taken = taken.await?.filter(|taken| !taken.trashed);
                if let Some(taken) = taken {
                    let why = format!("“{}” has this address already.", taken.title);
                    wrong(WEB, &why);
                    continue;
                }
                out.push(Row::New(*line, slug, data));
            }
        }
    }
    drop(conn);
    let new = out.iter().filter(|row| matches!(row, Row::New(..))).count();
    let mut changed: Vec<String> = Vec::new();
    // Nothing is written while a line has a problem. Others work between the
    // pieces of a long table, so a line that cannot be written any more is
    // named, and the rest is saved. The same file again changes only that one.
    if body.apply && problems.count == 0 {
        let ip = ip.to_string();
        let actor = Actor::of(&user, &ip);
        let mut tx = user.begin(&state.pool).await?;
        for (n, row) in out.iter().enumerate() {
            if n > 0 && n % AT_ONCE == 0 {
                tx = user.pass(tx, &state.pool).await?;
            }
            let mut step = tx.begin().await.map_err(DbError::from)?;
            match write_row(&mut step, &state, actor, (&desk, &columns), row).await {
                Ok(id) => {
                    step.commit().await.map_err(DbError::from)?;
                    changed.extend(id);
                }
                Err(fail) => {
                    step.rollback().await.map_err(DbError::from)?;
                    let (status, body) = fail.body();
                    if status.is_server_error() {
                        return Err(fail_of(status, body));
                    }
                    let (Row::New(line, ..) | Row::Changed(line, ..)) = row;
                    let text = |key: &str| body[key].as_str().unwrap_or_default();
                    problems.add(*line, text("field"), text("message"));
                }
            }
        }
        tx.commit().await.map_err(DbError::from)?;
        crate::webhooks::wake(&state);
    }
    Ok(Json(json!({
        "rows": rows.len(), "new": new, "changed": out.len() - new, "problems": problems.told(),
        "problem_count": problems.count, "unknown": unknown, "read": read, "choices": choices,
        "nameless": nameless, "written": changed,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_of_a_spreadsheet_is_read_with_either_sign_between_cells() {
        let read = read_csv("\u{feff}name;mon\r\n\"Hill; \"\"St\"\"\";09:00-12:00\r\n\r\nB;\n");
        assert_eq!(
            read,
            [
                (1, vec!["name".to_owned(), "mon".to_owned()]),
                (2, vec!["Hill; \"St\"".to_owned(), "09:00-12:00".to_owned()]),
                // The empty row above it counts, as it does in the spreadsheet.
                (4, vec!["B".to_owned(), String::new()])
            ]
        );
        assert_eq!(read_csv("a,b\n\"1\n2\",3")[1].1, ["1\n2", "3"]);
    }

    #[test]
    fn hours_and_other_days_are_written_as_people_do() {
        assert_eq!(span("9-17:30"), Some(("09:00".into(), "17:30".into())));
        assert_eq!(span("9-25"), None);
        let day = other_day("2027-12-24 to 2027-12-26 closed Christmas").unwrap();
        assert_eq!(
            day,
            json!({ "from": "2027-12-24", "until": "2027-12-26", "note": "Christmas" })
        );
        let day = other_day("2027-12-31 10:00-13:00").unwrap();
        assert_eq!(
            day,
            json!({ "from": "2027-12-31", "opens": "10:00", "closes": "13:00" })
        );
        assert_eq!(other_day("tomorrow closed"), None);
    }
}
