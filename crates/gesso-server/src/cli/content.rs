//! `gesso content`.

use super::api::{is_missing, Api, Got, With};
use super::{pretty, read_json, Done};
use serde_json::{json, Map, Value};

#[derive(Debug, Clone, clap::Subcommand)]
pub enum ContentCommand {
    /// List pages, or the items of a collection.
    Ls {
        /// `pages`, or the slug of a collection.
        #[arg(default_value = "pages")]
        what: String,
        /// Only draft, live, published, changed, scheduled or trashed items.
        #[arg(long)]
        state: Option<String>,
        /// Only items that match, like `price[gte]=10` or `color=red`.
        #[arg(long)]
        filter: Vec<String>,
        /// A field, with `-` in front for the other way round.
        #[arg(long, allow_hyphen_values = true)]
        sort: Option<String>,
        /// Words to look for.
        #[arg(long, short)]
        query: Option<String>,
        /// The most to list.
        #[arg(long, default_value_t = 50)]
        limit: usize,
        /// Everything as JSON, one on a line.
        #[arg(long)]
        json: bool,
    },
    /// Print the draft of a page or an item as JSON.
    Get {
        /// Like `pages/about` or `posts/first`. `pages/index` is the home page.
        path: String,
    },
    /// Change a draft with a file of JSON, or make it when it is not there.
    ///
    /// The file can be what `get` printed. When somebody changed the draft
    /// since then, nothing is written.
    Set {
        /// Like `pages/about` or `posts/first`.
        path: String,
        /// `-` reads standard input.
        file: String,
        /// Put it online too.
        #[arg(long)]
        publish: bool,
    },
    /// Put drafts online.
    Publish {
        /// Like `pages/about` or `posts/first`.
        #[arg(required = true)]
        path: Vec<String>,
    },
}

/// The parts of the address of `posts/first` or `pages/docs/setup`.
struct Place<'a> {
    collection: Option<&'a str>,
    name: &'a str,
}

impl<'a> Place<'a> {
    fn parse(raw: &'a str) -> Done<Self> {
        let raw = raw.trim_matches('/');
        match raw.split_once('/') {
            Some(("pages", name)) => Ok(Self {
                collection: None,
                name,
            }),
            Some((collection, name)) if !name.contains('/') => Ok(Self {
                collection: Some(collection),
                name,
            }),
            _ => Err(format!("{raw}: write it like pages/about or posts/first.").into()),
        }
    }

    fn parts<'b>(&'b self, more: &[&'b str]) -> Vec<&'b str> {
        let mut parts = match self.collection {
            Some(collection) => vec!["collections", collection, "items", self.name],
            None => vec!["pages", self.name],
        };
        parts.extend(more);
        parts
    }
}

pub(super) async fn run(api: &Api, command: ContentCommand) -> Done<String> {
    match command {
        ContentCommand::Ls {
            what,
            state,
            filter,
            sort,
            query,
            limit,
            json,
        } => {
            let mut asked: Vec<(String, String)> = Vec::new();
            for one in filter {
                let (name, value) = one
                    .split_once('=')
                    .ok_or_else(|| format!("{one}: write a filter like price[gte]=10."))?;
                let (field, op) = name
                    .split_once('[')
                    .map_or((name, String::new()), |(f, op)| (f, format!("[{op}")));
                asked.push((format!("filter[{field}]{op}"), value.to_owned()));
            }
            let more = [("state", state), ("sort", sort), ("q", query)];
            asked.extend(
                more.into_iter()
                    .filter_map(|(name, value)| Some((name.to_owned(), value?))),
            );
            let found = list(api, &what, &asked, limit).await?;
            Ok(match json {
                true => found.iter().map(|one| format!("{one}\n")).collect(),
                false => table(&found),
            })
        }
        ContentCommand::Get { path } => {
            let place = Place::parse(&path)?;
            Ok(pretty(&api.get(&place.parts(&[])).await?.data()))
        }
        ContentCommand::Set {
            path,
            file,
            publish,
        } => {
            let place = Place::parse(&path)?;
            let Value::Object(body) = read_json(&file)? else {
                return Err(format!("{file} has to hold a JSON object.").into());
            };
            let done = match place.collection {
                Some(collection) => set_item(api, &place, collection, body).await?,
                None => set_page(api, &place, body).await?,
            };
            let Some(tag) = done.tag.filter(|_| publish) else {
                return Ok(format!("{path}: saved as a draft\n"));
            };
            let id = done.body["data"]["id"].as_str().unwrap_or(place.name);
            // Under its id, since the slug may be another one now.
            let now = Place { name: id, ..place };
            put_online(api, &path, &now, Some(&tag)).await
        }
        ContentCommand::Publish { path } => {
            let mut out = String::new();
            for path in &path {
                out += &put_online(api, path, &Place::parse(path)?, None).await?;
            }
            Ok(out)
        }
    }
}

async fn list(api: &Api, what: &str, asked: &[(String, String)], limit: usize) -> Done<Vec<Value>> {
    let path = match what {
        "pages" => vec!["pages"],
        collection => vec!["collections", collection, "items"],
    };
    let mut found = Vec::new();
    let mut cursor: Option<String> = None;
    while found.len() < limit {
        let part = (limit - found.len()).min(100).to_string();
        let mut query: Vec<(&str, String)> = asked
            .iter()
            .map(|(name, value)| (name.as_str(), value.clone()))
            .collect();
        query.push(("limit", part));
        query.extend(cursor.take().map(|cursor| ("cursor", cursor)));
        let with = With {
            query: &query,
            ..With::default()
        };
        let mut got = api.ask("GET", &path, with).await?.body;
        if let Value::Array(all) = got["data"].take() {
            found.extend(all);
        }
        cursor = got["page"]["nextCursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    Ok(found)
}

/// Columns as wide as their longest cell, for people.
fn table(rows: &[Value]) -> String {
    let cell = |row: &Value, key: &str| match (key, row[key].as_str()) {
        ("slug", Some("")) => "index".to_owned(),
        (_, text) => text.unwrap_or_default().to_owned(),
    };
    let width = |key: &str| rows.iter().map(|row| cell(row, key).chars().count()).max();
    let (slug, state) = (width("slug").unwrap_or(0), width("state").unwrap_or(0));
    let line = |row: &Value| {
        format!(
            "{:slug$}  {:state$}  {}\n",
            cell(row, "slug"),
            cell(row, "state"),
            cell(row, "title")
        )
    };
    rows.iter().map(line).collect()
}

/// Of what `get` prints, the parts that can be written.
fn some(body: &Map<String, Value>, keys: &[&str]) -> Map<String, Value> {
    let kept = keys
        .iter()
        .filter_map(|key| Some(((*key).to_owned(), body.get(*key)?.clone())));
    kept.collect()
}

/// The revision in a file that `get` wrote.
fn seen(body: &Map<String, Value>) -> Option<String> {
    let revision = body.get("revision")?.as_i64()?;
    Some(format!("\"{revision}\""))
}

/// The draft that is there, or `None`.
async fn there(api: &Api, place: &Place<'_>) -> Done<Option<Got>> {
    match api.get(&place.parts(&[])).await {
        Ok(got) => Ok(Some(got)),
        Err(err) if is_missing(err.as_ref()) => Ok(None),
        Err(err) => Err(err),
    }
}

async fn set_item(
    api: &Api,
    place: &Place<'_>,
    collection: &str,
    body: Map<String, Value>,
) -> Done<Got> {
    let seen = seen(&body);
    // A file with nothing but values is a short way to say `data`.
    let known = ["data", "seo"]
        .iter()
        .any(|key| body.get(*key).is_some_and(Value::is_object));
    let mut body = match known {
        true => some(&body, &["data", "seo", "slug"]),
        false => Map::from_iter([("data".to_owned(), Value::Object(body))]),
    };
    if there(api, place).await?.is_some() {
        let with = With {
            json: Some(&Value::Object(body)),
            seen: seen.as_deref(),
            ..With::default()
        };
        return api.ask("PATCH", &place.parts(&[]), with).await;
    }
    body.entry("slug").or_insert_with(|| json!(place.name));
    let path = ["collections", collection, "items"];
    api.send("POST", &path, &Value::Object(body)).await
}

async fn set_page(api: &Api, place: &Place<'_>, body: Map<String, Value>) -> Done<Got> {
    let mut tag = seen(&body);
    let mut done = match there(api, place).await? {
        Some(got) => got,
        None => {
            tag = None;
            let title = body
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or(place.name);
            let slug = if place.name == "index" {
                ""
            } else {
                place.name
            };
            let new = json!({ "title": title, "slug": slug });
            api.send("POST", &["pages"], &new).await?
        }
    };
    let id = done.body["data"]["id"]
        .as_str()
        .unwrap_or(place.name)
        .to_owned();
    let page = Place {
        collection: None,
        name: &id,
    };
    // Each is a step of its own in the history, and the first says whether
    // somebody else was faster.
    let was = done.body["data"].clone();
    for keys in [&["title", "slug"][..], &["seo"], &["content"]] {
        let part = some(&body, keys);
        if part.is_empty() || part.iter().all(|(key, value)| was[key] == *value) {
            continue;
        }
        let with = With {
            json: Some(&Value::Object(part)),
            seen: tag.as_deref().or(done.tag.as_deref()),
            ..With::default()
        };
        done = api.ask("PATCH", &page.parts(&[]), with).await?;
        tag = None;
    }
    Ok(done)
}

async fn put_online(api: &Api, path: &str, place: &Place<'_>, tag: Option<&str>) -> Done<String> {
    let with = With {
        seen: tag,
        ..With::default()
    };
    let done = api.ask("POST", &place.parts(&["publish"]), with).await;
    let done = done.map_err(|err| format!("{path}: {err}"))?.data();
    Ok(match done["url"].as_str() {
        Some(url) => format!("{path}: online at {url}\n"),
        None => format!("{path}: online\n"),
    })
}
