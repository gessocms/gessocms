//! Items made to test a design: the same item with much longer values, with
//! the shortest ones, and with nothing but what it must have.

use super::field::{Field, FieldType, Spec};
use super::value::{is_empty, plain_text, Data};
use serde::Deserialize;
use serde_json::{json, Value};

/// Entries a long gallery, list or repeater has.
const MANY: usize = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Extreme {
    Long,
    Short,
    /// Only the fields an item cannot be published without, and its title.
    Empty,
}

/// `data` with other values in it. What the item lacks comes from `others`,
/// items of the same collection, so a long page has its pictures too.
pub fn extreme(
    fields: &[Field],
    title_field: Option<&str>,
    data: &Data,
    others: &[&Data],
    how: Extreme,
) -> Data {
    let mut out = Data::new();
    for field in fields {
        let own = filled(&field.spec(), data.get(&field.key));
        let is_title = title_field == Some(field.key.as_str());
        let value = match how {
            Extreme::Empty if field.required || is_title => own.cloned(),
            Extreme::Empty => None,
            Extreme::Short => own.map(|value| short(&field.spec(), value)),
            Extreme::Long => {
                let borrowed = || {
                    let others = others.iter().map(|other| other.get(&field.key));
                    others.flat_map(|v| filled(&field.spec(), v)).next()
                };
                long(&field.spec(), &field.name, own.or_else(borrowed))
            }
        };
        if let Some(value) = value {
            out.insert(field.key.clone(), value);
        }
    }
    out
}

fn filled<'v>(field: &Spec<'_>, value: Option<&'v Value>) -> Option<&'v Value> {
    value.filter(|v| !is_empty(field.field_type, v))
}

fn short(field: &Spec<'_>, value: &Value) -> Value {
    use FieldType as T;
    let word = |s: &str| s.split_whitespace().next().unwrap_or_default().to_owned();
    match (field.field_type, value) {
        (T::Text | T::LongText, Value::String(s)) => json!(word(s)),
        (T::RichText, Value::String(s)) => {
            json!(format!("<p>{}</p>", escaped(&word(&plain_text(s)))))
        }
        (T::Repeater, Value::Array(rows)) => {
            let row = rows.first().and_then(Value::as_object);
            json!([rows_of(field, row, &|spec, _, v| v.map(|v| short(spec, v)))])
        }
        (_, Value::Array(list)) => json!(list.iter().take(1).collect::<Vec<_>>()),
        _ => value.clone(),
    }
}

fn long(field: &Spec<'_>, name: &str, value: Option<&Value>) -> Option<Value> {
    use FieldType as T;
    let options = field.options;
    let most = options.max.as_ref().and_then(serde_json::Number::as_u64);
    let limit = |wanted: usize| most.map_or(wanted, |max| wanted.min(max as usize));
    let text = value.and_then(Value::as_str);
    let words = text.unwrap_or(name);
    let many = |list: &[Value]| -> Vec<Value> {
        let len = list.len().max(limit(MANY));
        list.iter().cycle().take(len).cloned().collect()
    };
    let list = value.and_then(Value::as_array).map(Vec::as_slice);
    match field.field_type {
        T::Text => Some(json!(stretch(words, limit(140)))),
        T::LongText => Some(json!(stretch(words, limit(700)))),
        T::RichText => Some(json!(article(text, name))),
        T::Number => Some(match (most, value) {
            (Some(max), _) => json!(max),
            (None, Some(v)) if v.as_f64().is_some_and(|n| n.abs() >= 1e6) => v.clone(),
            _ => json!(1_234_567.89),
        }),
        T::Select if options.multiple => {
            let all: Vec<_> = options.options.iter().map(|c| &c.value).collect();
            Some(json!(all))
        }
        T::Select => {
            let label = |c: &&super::Choice| c.label.len().max(c.value.len());
            let longest = options.options.iter().max_by_key(label);
            longest.map(|c| json!(c.value))
        }
        T::Gallery | T::MultiRef => list.map(|list| json!(many(list))),
        T::Repeater => {
            let row = list.and_then(|rows| rows.first()?.as_object());
            Some(json!(many(&[rows_of(field, row, &long)])))
        }
        // September has the longest name in most languages.
        T::Date => Some(json!("2026-09-30")),
        T::DateTime => Some(json!("2026-09-30T22:30:00Z")),
        T::Bool => Some(json!(true)),
        _ => value.cloned(),
    }
}

type Change<'c> = &'c dyn Fn(&Spec<'_>, &str, Option<&Value>) -> Option<Value>;

fn rows_of(field: &Spec<'_>, row: Option<&Data>, change: Change<'_>) -> Value {
    let fields = &field.options.fields;
    let row = fields.iter().filter_map(|sub| {
        let own = filled(&sub.spec(), row.and_then(|row| row.get(&sub.key)));
        Some((sub.key.clone(), change(&sub.spec(), &sub.name, own)?))
    });
    Value::Object(row.collect())
}

/// `words` over and over until it has `len` characters. Whole words, unless
/// there is only one.
fn stretch(words: &str, len: usize) -> String {
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.is_empty() || words.chars().count() >= len {
        return words;
    }
    let mut out = words.clone();
    while out.chars().count() < len {
        out.push(' ');
        out.push_str(&words);
    }
    let cut: String = out.chars().take(len).collect();
    let inside = out.chars().nth(len).is_some_and(|next| next != ' ');
    let end = cut.rfind(' ').filter(|_| inside).unwrap_or(cut.len());
    cut[..end].to_owned()
}

/// Everything rich text can hold, around the text there is.
fn article(html: Option<&str>, name: &str) -> String {
    let words = html.map(plain_text).unwrap_or_default();
    let words = if words.trim().is_empty() {
        name
    } else {
        &words
    };
    let say = |len| escaped(&stretch(&words.chars().take(len).collect::<String>(), len));
    let own = html.map_or_else(|| format!("<p>{}</p>", say(600)), str::to_owned);
    let item = say(90);
    let unbroken: String = say(400).split_whitespace().collect::<Vec<_>>().join("_");
    format!(
        "{own}<h2>{}</h2><p>{}</p><ul><li><p>{item}</p></li><li><p>{item}</p><ul><li><p>{item}</p></li></ul></li></ul>\
         <h3>{}</h3><blockquote><p>{}</p></blockquote>\
         <table><thead><tr><th>{item}</th><th>1</th><th>{item}</th><th>2</th></tr></thead>\
         <tbody><tr><td>{item}</td><td>1</td><td>{item}</td><td>2</td></tr></tbody></table>\
         <pre><code>{unbroken}</code></pre><p>{}</p>",
        say(110),
        say(900),
        say(80),
        say(240),
        say(600),
    )
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(key: &str, field_type: FieldType, required: bool, options: Value) -> Field {
        Field {
            name: key.to_uppercase(),
            key: key.into(),
            field_type,
            required,
            options: serde_json::from_value(options).unwrap(),
            ..Field::default()
        }
    }

    fn fields() -> Vec<Field> {
        use FieldType as T;
        vec![
            field("title", T::Text, false, json!({ "max": 40 })),
            field("body", T::RichText, true, json!({})),
            field("intro", T::LongText, false, json!({})),
            field("cover", T::Image, false, json!({})),
            field(
                "tags",
                T::Select,
                false,
                json!({ "multiple": true, "options": [{ "value": "a" }, { "value": "b" }] }),
            ),
            field(
                "steps",
                T::Repeater,
                false,
                json!({ "fields": [{ "key": "do", "name": "Do", "type": "text" }] }),
            ),
        ]
    }

    fn data(value: Value) -> Data {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn long_items_fill_every_field_and_keep_to_the_rules() {
        let cover = "a".repeat(64);
        let mine = data(json!({ "title": "Fish & chips", "steps": [{ "do": "Fry" }] }));
        let other = data(json!({ "title": "Soup", "cover": cover }));
        let out = extreme(&fields(), Some("title"), &mine, &[&other], Extreme::Long);
        assert_eq!(super::super::value::check_item(&fields(), &out), vec![]);
        let title = out["title"].as_str().unwrap();
        assert!(
            title.len() > 24 && title.starts_with("Fish & chips Fish"),
            "{title}"
        );
        assert_eq!(out["cover"], json!(cover));
        assert_eq!(out["tags"], json!(["a", "b"]));
        assert_eq!(out["steps"].as_array().unwrap().len(), MANY);
        assert!(out["intro"].as_str().unwrap().len() > 600);
        let body = out["body"].as_str().unwrap();
        assert!(body.contains("<table>") && body.contains("BODY"), "{body}");
    }

    #[test]
    fn short_items_have_a_word_of_each_text() {
        let mine = data(json!({
            "title": "Fish & chips", "body": "<h2>&lt;Tea&gt; time</h2><p>More</p>",
            "tags": ["a", "b"], "steps": [{ "do": "Fry it" }, { "do": "Eat" }],
        }));
        let out = extreme(&fields(), Some("title"), &mine, &[], Extreme::Short);
        let wanted = json!({
            "title": "Fish", "body": "<p>&lt;Tea&gt;</p>", "tags": ["a"], "steps": [{ "do": "Fry" }],
        });
        assert_eq!(Value::Object(out), wanted);
    }

    #[test]
    fn empty_items_have_only_what_they_must() {
        let mine = data(json!({ "title": "Tea", "body": "<p>Hot</p>", "intro": "Now" }));
        let out = extreme(&fields(), Some("title"), &mine, &[], Extreme::Empty);
        let wanted = json!({ "title": "Tea", "body": "<p>Hot</p>" });
        assert_eq!(Value::Object(out), wanted);
    }

    #[test]
    fn text_is_cut_between_words() {
        assert_eq!(stretch("ab cd", 9), "ab cd ab");
        assert_eq!(stretch("ab cd", 8), "ab cd ab");
        assert_eq!(stretch("é", 5), "é é é");
        assert_eq!(stretch("", 5), "");
        assert_eq!(stretch("long enough", 4), "long enough");
    }
}
