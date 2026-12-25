//! `gesso types`: the collections of a site as types of TypeScript, for
//! `@gessocms/client`.

use super::api::Api;
use super::{schema, Done, Site};
use serde_json::Value;
use std::collections::BTreeSet;
use std::fmt::Write as _;

#[derive(Debug, Clone, clap::Args)]
pub struct TypesArgs {
    #[command(flatten)]
    pub site: Site,
    /// The file to write. Prints them without.
    #[arg(long, short)]
    pub out: Option<std::path::PathBuf>,
}

pub(super) async fn run(api: &Api, args: &TypesArgs) -> Done<String> {
    let text = typescript(&schema::all(api).await?);
    let Some(out) = &args.out else {
        return Ok(text);
    };
    let shown = out.display();
    // A tool that watches the file has nothing to do when it is the same.
    if std::fs::read_to_string(out).is_ok_and(|old| old == text) {
        return Ok(format!("{shown} is up to date\n"));
    }
    std::fs::write(out, text).map_err(|err| format!("{shown}: {err}"))?;
    Ok(format!("{shown} written\n"))
}

/// `opening-hours` as `OpeningHours`.
fn type_name(slug: &str) -> String {
    let words = slug.split(|c: char| !c.is_ascii_alphanumeric());
    let name: String = words
        .filter_map(|word| {
            let first = word.chars().next()?.to_ascii_uppercase();
            Some(format!("{first}{}", &word[1..]))
        })
        .collect();
    match name.chars().next() {
        Some(first) if first.is_ascii_alphabetic() => name,
        _ => format!("C{name}"),
    }
}

/// A name as a key, in quotes unless it is a plain word.
fn key(name: &str) -> String {
    let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && !name.is_empty();
    match plain {
        true => name.to_owned(),
        false => Value::from(name).to_string(),
    }
}

/// Text for a comment, which it cannot end.
fn comment(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.join(" ").replace("*/", "* /")
}

fn value_of(field: &Value, indent: &str) -> String {
    let options = &field["options"];
    let list = |one: &str| match one.contains('|') {
        true => format!("({one})[]"),
        false => format!("{one}[]"),
    };
    match field["type"].as_str().unwrap_or_default() {
        "number" => "number".to_owned(),
        "bool" => "boolean".to_owned(),
        "select" => {
            let all = options["options"].as_array().into_iter().flatten();
            let all: Vec<String> = all
                .filter(|one| one["value"].is_string())
                .map(|one| one["value"].to_string())
                .collect();
            let one = match all.is_empty() {
                true => "string".to_owned(),
                false => all.join(" | "),
            };
            match options["multiple"] == true {
                true => list(&one),
                false => one,
            }
        }
        "gallery" | "multiref" => "string[]".to_owned(),
        "repeater" => {
            let inner = format!("{indent}  ");
            format!("{{\n{}{indent}}}[]", fields(&options["fields"], &inner))
        }
        "json" => "unknown".to_owned(),
        _ => "string".to_owned(),
    }
}

/// What a field leads to, as `expand` follows it.
fn link_of(field: &Value) -> Option<&str> {
    match field["type"].as_str()? {
        "ref" | "multiref" => field["options"]["collection"].as_str(),
        "image" | "gallery" => Some("image"),
        "file" => Some("file"),
        _ => None,
    }
}

fn fields(all: &Value, indent: &str) -> String {
    let mut out = String::new();
    for field in all.as_array().into_iter().flatten() {
        let about = match (field["type"].as_str(), link_of(field)) {
            (Some("richtext"), _) => " HTML.".to_owned(),
            (Some("date"), _) => " As 2030-01-31.".to_owned(),
            (Some("datetime"), _) => " As 2030-01-31T09:00:00Z.".to_owned(),
            (Some("gallery"), _) => " Ids of images.".to_owned(),
            (Some("multiref"), Some(to)) => format!(" Ids of items of `{to}`."),
            (Some("ref"), Some(to)) => format!(" Id of an item of `{to}`."),
            (Some("image"), _) => " Id of an image.".to_owned(),
            (Some("file"), _) => " Id of a file.".to_owned(),
            _ => String::new(),
        };
        let name = comment(field["name"].as_str().unwrap_or_default());
        let _ = writeln!(out, "{indent}/** {name}.{about} */");
        // A draft can lack also what is required.
        let optional = if field["required"] == true { "" } else { "?" };
        let own = key(field["key"].as_str().unwrap_or_default());
        let _ = writeln!(out, "{indent}{own}{optional}: {};", value_of(field, indent));
    }
    out
}

fn typescript(all: &[Value]) -> String {
    let mut body = String::new();
    let mut map = String::new();
    let mut taken = BTreeSet::from(["Content".to_owned()]);
    for one in all {
        let slug = one["slug"].as_str().unwrap_or_default();
        let mut name = type_name(slug);
        while !taken.insert(name.clone()) {
            name.push('_');
        }
        let about = comment(one["name"].as_str().unwrap_or_default());
        let _ = write!(
            body,
            "/** {about} */\nexport interface {name} {{\n{}}}\n\n",
            fields(&one["fields"], "  ")
        );
        let links: String = one["fields"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|field| Some((field["key"].as_str()?, link_of(field)?)))
            .map(|(own, to)| format!(" {}: {};", key(own), Value::from(to)))
            .collect();
        let links = match links.is_empty() {
            true => "{}".to_owned(),
            false => format!("{{{links} }}"),
        };
        let _ = writeln!(map, "  {}: {{ data: {name}; links: {links} }};", key(slug));
    }
    format!(
        "// Made by `gesso types`. Run it again after the collections change.\n\n{body}/** Every collection by its slug, for `createClient<Content>()`. */\nexport interface Content {{\n{map}}}\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_collection_is_an_interface() {
        let field = |key: &str, kind: &str, options: Value| json!({ "key": key, "name": key, "type": kind, "required": key == "title", "options": options });
        let made = typescript(&[json!({
            "slug": "opening-hours", "name": "Hours */ of us",
            "fields": [
                field("title", "text", json!({})),
                field("day", "select", json!({ "options": [{ "value": "mon" }, { "value": "it's" }], "multiple": true })),
                field("photo", "image", json!({})),
                field("staff", "multiref", json!({ "collection": "people" })),
                field("breaks", "repeater", json!({ "fields": [{ "key": "from", "name": "From", "type": "date", "required": true }] })),
            ],
        })]);
        assert!(made.contains("/** Hours * / of us */\nexport interface OpeningHours {"));
        for line in [
            "  title: string;",
            "  day?: (\"mon\" | \"it's\")[];",
            "  /** photo. Id of an image. */\n  photo?: string;",
            "  staff?: string[];",
            "  breaks?: {\n    /** From. As 2030-01-31. */\n    from: string;\n  }[];",
            "  \"opening-hours\": { data: OpeningHours; links: { photo: \"image\"; staff: \"people\"; } };",
        ] {
            assert!(made.contains(line), "{line}\n{made}");
        }
    }

    #[test]
    fn names_are_words_of_the_language() {
        assert_eq!(type_name("a-b_c"), "ABC");
        assert_eq!(type_name("2024"), "C2024");
        assert_eq!(key("in"), "in");
        assert_eq!(key("2nd"), "\"2nd\"");
    }
}
