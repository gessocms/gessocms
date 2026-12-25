//! `gesso schema`: the collections of a site and their fields as a file, to
//! keep with the code of a site and to bring to another one.

use super::api::{Api, With};
use super::{pretty, read_json, Done};
use serde_json::{json, Map, Value};

const FILE: &str = "gesso.schema.json";

#[derive(Debug, Clone, clap::Subcommand)]
pub enum SchemaCommand {
    /// Write the collections of the site into a file.
    Pull {
        /// `-` prints it.
        #[arg(default_value = FILE)]
        file: String,
    },
    /// Show what is different in a file, ask, and change the site.
    Push {
        /// `-` reads standard input, and needs `--yes`.
        #[arg(default_value = FILE)]
        file: String,
        /// Do not ask.
        #[arg(long)]
        yes: bool,
        /// Only show what is different. Ends with 1 when something is.
        #[arg(long, conflicts_with = "yes")]
        check: bool,
        /// Also delete collections and fields that the file does not have,
        /// with everything in them.
        #[arg(long)]
        delete: bool,
        /// Go on when changing the type of a field loses values.
        #[arg(long)]
        accept_loss: bool,
    },
}

/// What a file says about a collection, in this order.
const COLLECTION: [&str; 6] = [
    "name",
    "singularName",
    "description",
    "route",
    "titleField",
    "settings",
];
const FIELD: [&str; 5] = ["name", "type", "required", "help", "options"];

fn default_of(key: &str) -> Value {
    match key {
        "singularName" | "description" | "help" => json!(""),
        "required" => json!(false),
        "settings" | "options" => json!({}),
        "type" => json!("text"),
        _ => Value::Null,
    }
}

pub(super) async fn all(api: &Api) -> Done<Vec<Value>> {
    Ok(match api.get(&["collections"]).await?.data() {
        Value::Array(all) => all,
        _ => Vec::new(),
    })
}

/// The schema as the file has it: without ids, counts and what is as always.
fn file_of(all: &[Value]) -> Value {
    let kept = |first: &str, keys: &[&str], from: &Value| {
        let mut out = Map::new();
        out.insert(first.to_owned(), from[first].clone());
        for key in keys {
            if from[*key] != default_of(key) || matches!(*key, "name" | "type" | "titleField") {
                out.insert((*key).to_owned(), from[*key].clone());
            }
        }
        out
    };
    let collection = |from: &Value| {
        let mut out = kept("slug", &COLLECTION, from);
        let fields = from["fields"].as_array().into_iter().flatten();
        let fields = fields.map(|field| Value::Object(kept("key", &FIELD, field)));
        out.insert("fields".to_owned(), fields.collect());
        Value::Object(out)
    };
    json!({ "version": 1, "collections": all.iter().map(collection).collect::<Vec<_>>() })
}

/// One change of the site, with the line that people read.
#[derive(Debug, PartialEq)]
struct Step {
    line: String,
    method: &'static str,
    path: Vec<String>,
    body: Option<Value>,
}

/// What to do so that the site is as in the file.
fn steps(site: &[Value], file: &Value, delete: bool) -> Done<Vec<Step>> {
    if file["version"] != 1 {
        return Err("This file is from another version of Gesso, or no schema.".into());
    }
    let wanted = file["collections"]
        .as_array()
        .ok_or("The file has no list of collections.")?;
    let by = |all: &[Value], key: &str, name: &Value| -> Option<Value> {
        all.iter().find(|one| one[key] == *name).cloned()
    };
    let list = |one: &Value| one["fields"].as_array().cloned().unwrap_or_default();
    let text = |one: &Value, key: &str| -> Done<String> {
        let text = one[key].as_str().filter(|text| !text.is_empty());
        Ok(text
            .ok_or_else(|| format!("Something in the file has no \"{key}\"."))?
            .to_owned())
    };
    let value = |one: &Value, key: &str| match one.get(key) {
        Some(value) => value.clone(),
        None => default_of(key),
    };
    let settings = |one: &Value| {
        // Those that are missing are as in a new collection.
        let mut all = json!({ "feed": false, "feedFull": false, "publicApi": true, "seo": {} });
        for (key, value) in one["settings"].as_object().into_iter().flatten() {
            all[key] = value.clone();
        }
        all
    };
    // Collections come first and deleting last, because fields can point at a
    // collection, and the settings of one name its fields.
    let (mut make, mut fields, mut last, mut gone) = (vec![], vec![], vec![], vec![]);
    for want in wanted {
        let slug = text(want, "slug")?;
        let at = |more: &[&str]| -> Vec<String> {
            let start = ["collections", slug.as_str()];
            start
                .iter()
                .chain(more)
                .map(|part| (*part).to_owned())
                .collect()
        };
        let have = by(site, "slug", &want["slug"]);
        if have.is_none() {
            let mut body = json!({ "slug": slug });
            for key in ["name", "singularName", "description", "route"] {
                body[key] = value(want, key);
            }
            make.push(Step {
                line: format!("+ {slug}"),
                method: "POST",
                path: vec!["collections".to_owned()],
                body: Some(body),
            });
        }
        // A new one has this field from the start.
        let first = json!({ "key": "title", "name": "Title", "type": "text", "required": true, "help": "", "options": {}, "position": 0 });
        let there = have.as_ref().map_or_else(|| vec![first], &list);
        let wanted = list(want);
        for (position, want) in wanted.iter().enumerate() {
            let key = text(want, "key")?;
            let name = format!("{slug}.{key}");
            let Some(have) = by(&there, "key", &want["key"]) else {
                let mut body = json!({ "key": key, "position": position });
                for key in FIELD {
                    body[key] = value(want, key);
                }
                fields.push(Step {
                    line: format!("+ {name} ({})", value(want, "type").as_str().unwrap_or("?")),
                    method: "POST",
                    path: at(&["fields"]),
                    body: Some(body),
                });
                continue;
            };
            let mut body = Map::new();
            let mut said = Vec::new();
            for key in FIELD {
                let (was, now) = (value(&have, key), value(want, key));
                if was != now {
                    said.push(match key {
                        "options" | "help" => key.to_owned(),
                        key => format!("{key} {was} to {now}"),
                    });
                    body.insert(key.to_owned(), now);
                }
            }
            if have["position"] != position {
                said.push("place".to_owned());
                body.insert("position".to_owned(), json!(position));
            }
            if !body.is_empty() {
                fields.push(Step {
                    line: format!("~ {name}: {}", said.join(", ")),
                    method: "PATCH",
                    path: at(&["fields", &key]),
                    body: Some(Value::Object(body)),
                });
            }
        }
        for one in there
            .iter()
            .filter(|one| by(&wanted, "key", &one["key"]).is_none())
        {
            let key = text(one, "key")?;
            gone.push(Step {
                line: format!("- {slug}.{key}"),
                method: "DELETE",
                path: at(&["fields", &key]),
                body: None,
            });
        }
        let new = json!({ "titleField": "title" });
        let was = have.as_ref().unwrap_or(&new);
        let mut body = Map::new();
        let keys: &[&str] = if have.is_some() {
            &COLLECTION
        } else {
            &["titleField"]
        };
        for key in keys.iter().filter(|key| **key != "settings") {
            // Who does not say which field is the title leaves it as it is.
            if *key == "titleField" && want.get(key).is_none() {
                continue;
            }
            let now = value(want, key);
            if value(was, key) != now {
                body.insert((*key).to_owned(), now);
            }
        }
        if settings(was) != settings(want) {
            body.insert("settings".to_owned(), settings(want));
        }
        if !body.is_empty() {
            let names: Vec<&str> = body.keys().map(String::as_str).collect();
            last.push(Step {
                line: format!("~ {slug}: {}", names.join(", ")),
                method: "PATCH",
                path: at(&[]),
                body: Some(Value::Object(body)),
            });
        }
    }
    for one in site
        .iter()
        .filter(|one| by(wanted, "slug", &one["slug"]).is_none())
    {
        let slug = text(one, "slug")?;
        let line = match one["items"].as_i64() {
            Some(1) => format!("- {slug}, with 1 item"),
            Some(n @ 2..) => format!("- {slug}, with {n} items"),
            _ => format!("- {slug}"),
        };
        gone.push(Step {
            line,
            method: "DELETE",
            path: vec!["collections".to_owned(), slug],
            body: None,
        });
    }
    let mut all = make;
    all.extend(fields);
    all.extend(last);
    all.extend(gone.into_iter().filter(|_| delete));
    Ok(all)
}

pub(super) async fn run(
    api: &Api,
    command: SchemaCommand,
    ask: &dyn Fn(&str) -> bool,
) -> Done<String> {
    let (file, yes, check, delete, accept_loss) = match command {
        SchemaCommand::Pull { file } => {
            let schema = file_of(&all(api).await?);
            let count = schema["collections"].as_array().map_or(0, Vec::len);
            if file == "-" {
                return Ok(pretty(&schema));
            }
            std::fs::write(&file, pretty(&schema)).map_err(|err| format!("{file}: {err}"))?;
            return Ok(match count {
                1 => format!("{file}: 1 collection\n"),
                n => format!("{file}: {n} collections\n"),
            });
        }
        SchemaCommand::Push {
            file,
            yes,
            check,
            delete,
            accept_loss,
        } => (file, yes, check, delete, accept_loss),
    };
    let wanted = read_json(&file)?;
    let site = all(api).await?;
    let steps = steps(&site, &wanted, delete)?;
    if steps.is_empty() {
        return Ok("The site is as in the file.\n".to_owned());
    }
    let lines: String = steps
        .iter()
        .map(|step| format!("{}\n", step.line))
        .collect();
    if check {
        return Err(format!("The site is not as in the file.\n{lines}").into());
    }
    eprint!("{lines}");
    if !yes && !ask("Change the site?") {
        return Err(
            "Nothing was changed. Run it again with --yes to go on without a question.".into(),
        );
    }
    for (done, step) in steps.iter().enumerate() {
        let path: Vec<&str> = step.path.iter().map(String::as_str).collect();
        let mut body = step.body.clone();
        if let Some(body) = body.as_mut().filter(|_| accept_loss && path.len() == 4) {
            body["acceptLoss"] = json!(true);
        }
        let with = With {
            json: body.as_ref(),
            ..With::default()
        };
        let sent = api.ask(step.method, &path, with).await;
        sent.map_err(|err| {
            format!(
                "{}\n{err}\nStopped after {done} of {} changes. Run it again to go on.",
                step.line,
                steps.len()
            )
        })?;
    }
    Ok(match steps.len() {
        1 => "1 change made\n".to_owned(),
        n => format!("{n} changes made\n"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(site: &[Value], file: &Value, delete: bool) -> Vec<String> {
        let steps = steps(site, file, delete).unwrap();
        steps.into_iter().map(|step| step.line).collect()
    }

    #[test]
    fn only_what_is_different_is_changed() {
        let title = json!({ "id": "1", "key": "title", "name": "Title", "type": "text", "required": true, "help": "", "options": {}, "position": 0 });
        let price = json!({ "id": "2", "key": "price", "name": "Price", "type": "number", "required": false, "help": "", "options": {}, "position": 1 });
        let site = [json!({
            "id": "3", "slug": "things", "name": "Things", "singularName": "", "description": "", "route": null,
            "titleField": "title", "items": 4, "fields": [title, price],
            "settings": { "feed": false, "feedFull": false, "publicApi": true, "seo": {} },
        })];
        let mut file = file_of(&site);
        assert!(lines(&site, &file, true).is_empty());
        assert_eq!(
            file["collections"][0]["fields"][1],
            json!({ "key": "price", "name": "Price", "type": "number" })
        );

        file["collections"][0]["fields"][1]["type"] = json!("text");
        file["collections"][0]["route"] = json!("things");
        file["collections"].as_array_mut().unwrap().insert(
            0,
            json!({ "slug": "makers", "name": "Makers", "fields": [{ "key": "title", "name": "Name", "type": "text", "required": true }, { "key": "best", "name": "Best", "type": "ref", "options": { "collection": "things" } }] }),
        );
        assert_eq!(
            lines(&site, &file, false),
            [
                "+ makers",
                "~ makers.title: name \"Title\" to \"Name\"",
                "+ makers.best (ref)",
                "~ things.price: type \"number\" to \"text\"",
                "~ things: route",
            ]
        );

        let fewer = json!({ "version": 1, "collections": [] });
        assert!(lines(&site, &fewer, false).is_empty());
        assert_eq!(lines(&site, &fewer, true), ["- things, with 4 items"]);
        assert!(steps(&site, &json!({}), false).is_err());
    }
}
