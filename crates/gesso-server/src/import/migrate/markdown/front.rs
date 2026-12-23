//! The settings block at the top of a Markdown file, and site configuration:
//! YAML, TOML or JSON, all read into JSON values.

use saphyr_parser::{Event, Parser, ScalarStyle};
use serde_json::{Map, Value};

/// Bytes of one settings block or configuration file.
pub const MAX: usize = 512 * 1024;
const MAX_DEPTH: usize = 16;
const MAX_VALUES: usize = 50_000;

pub struct Front<'a> {
    pub values: Map<String, Value>,
    pub body: &'a str,
    /// The block had mistakes and was read line by line.
    pub repaired: bool,
}

/// Split a file into its settings and its text.
pub fn split(text: &str) -> Front<'_> {
    let text = text.trim_start_matches('\u{feff}');
    let start = text.trim_start();
    for (fence, read) in [
        ("---", yaml as fn(&str) -> Option<Value>),
        ("+++", toml as fn(&str) -> Option<Value>),
    ] {
        let Some((block, body)) = fenced(start, fence) else {
            continue;
        };
        if block.len() > MAX {
            break;
        }
        return match read(block) {
            Some(Value::Object(values)) => Front {
                values,
                body,
                repaired: false,
            },
            Some(Value::Null) => Front {
                values: Map::new(),
                body,
                repaired: false,
            },
            _ => Front {
                values: lines(block),
                body,
                repaired: true,
            },
        };
    }
    // Hugo also takes a JSON object without a fence.
    if start.starts_with('{') && !start.starts_with("{{") && !start.starts_with("{%") {
        let mut stream = serde_json::Deserializer::from_str(start).into_iter::<Value>();
        if let Some(Ok(Value::Object(values))) = stream.next() {
            return Front {
                values,
                body: &start[stream.byte_offset()..],
                repaired: false,
            };
        }
    }
    Front {
        values: Map::new(),
        body: text,
        repaired: false,
    }
}

fn fenced<'a>(text: &'a str, fence: &str) -> Option<(&'a str, &'a str)> {
    let rest = text.strip_prefix(fence)?;
    let (line, rest) = rest.split_once('\n')?;
    // `---` can also be a rule, or `----` a heading.
    if !line.trim().is_empty() {
        return None;
    }
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        let trimmed = line.trim_end();
        if trimmed == fence || (fence == "---" && trimmed == "...") {
            return Some((&rest[..at], &rest[at + line.len()..]));
        }
        at += line.len();
    }
    None
}

/// Read what can be read from `key: value` lines. A colon in an unquoted title
/// is the usual mistake.
fn lines(block: &str) -> Map<String, Value> {
    let mut map = Map::new();
    let mut last: Option<String> = None;
    for line in block.lines().take(2000) {
        let item = line.trim_start().strip_prefix("- ");
        if let (Some(item), Some(key)) = (item, &last) {
            let slot = map.entry(key.clone()).or_insert(Value::Null);
            if !slot.is_array() {
                *slot = Value::Array(Vec::new());
            }
            if let Value::Array(list) = slot {
                list.push(unquoted(item));
            }
            continue;
        }
        if line.starts_with([' ', '\t', '#']) {
            continue;
        }
        let Some(at) = line.find([':', '=']) else {
            continue;
        };
        let key = line[..at].trim().trim_matches(['"', '\'']);
        let is_key = !key.is_empty()
            && key
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' '));
        if !is_key {
            continue;
        }
        map.insert(key.to_owned(), unquoted(&line[at + 1..]));
        last = Some(key.to_owned());
    }
    map
}

/// One value, or a list of them. A list inside a list stays text.
fn unquoted(raw: &str) -> Value {
    let list = raw.trim().strip_prefix('[');
    match list.and_then(|r| r.strip_suffix(']')) {
        Some(list) => list
            .split(',')
            .map(single)
            .filter(|v| !v.is_null())
            .collect(),
        None => single(raw),
    }
}

fn single(raw: &str) -> Value {
    let raw = raw.trim();
    for quote in ['"', '\''] {
        let inner = raw.strip_prefix(quote).and_then(|r| r.strip_suffix(quote));
        if let Some(inner) = inner {
            return inner.into();
        }
    }
    scalar(raw)
}

/// A configuration file by its name.
pub fn config(name: &str, text: &str) -> Option<Value> {
    if text.len() > MAX {
        return None;
    }
    match name.rsplit('.').next()? {
        "yml" | "yaml" => yaml(text),
        "toml" => toml(text),
        "json" => serde_json::from_str(text).ok(),
        _ => None,
    }
}

pub fn toml(text: &str) -> Option<Value> {
    fn convert(value: toml::Value) -> Value {
        match value {
            toml::Value::String(s) => s.into(),
            toml::Value::Integer(n) => n.into(),
            toml::Value::Float(n) => n.into(),
            toml::Value::Boolean(b) => b.into(),
            toml::Value::Datetime(d) => d.to_string().into(),
            toml::Value::Array(list) => list.into_iter().map(convert).collect(),
            toml::Value::Table(table) => {
                Value::Object(table.into_iter().map(|(k, v)| (k, convert(v))).collect())
            }
        }
    }
    // The parser gives up at its own nesting limit, far from the stack's end.
    let table: toml::Table = text.parse().ok()?;
    Some(convert(toml::Value::Table(table)))
}

/// YAML without aliases: they are the way to make a small file huge.
pub fn yaml(text: &str) -> Option<Value> {
    enum Open {
        List(Vec<Value>),
        Map(Map<String, Value>, Option<String>),
    }
    let mut parser = Parser::new_from_str(text);
    let mut stack: Vec<Open> = Vec::new();
    let mut values = 0;
    while let Some(event) = parser.next_event() {
        let (event, _) = event.ok()?;
        let done = match event {
            Event::Scalar(text, style, _, tag) => {
                let is_text = tag.is_some_and(|t| t.is_yaml_core_schema() && t.suffix == "str");
                match style {
                    ScalarStyle::Plain if !is_text => scalar(&text),
                    _ => Value::String(text.into_owned()),
                }
            }
            Event::SequenceStart(..) => {
                stack.push(Open::List(Vec::new()));
                if stack.len() > MAX_DEPTH {
                    return None;
                }
                continue;
            }
            Event::MappingStart(..) => {
                stack.push(Open::Map(Map::new(), None));
                if stack.len() > MAX_DEPTH {
                    return None;
                }
                continue;
            }
            Event::SequenceEnd | Event::MappingEnd => match stack.pop()? {
                Open::List(list) => Value::Array(list),
                Open::Map(map, _) => Value::Object(map),
            },
            Event::Alias(_) => return None,
            // Only the first document of a file counts.
            Event::DocumentEnd | Event::StreamEnd => return Some(Value::Null),
            Event::Nothing | Event::StreamStart | Event::DocumentStart(_) => continue,
        };
        values += 1;
        if values > MAX_VALUES {
            return None;
        }
        match stack.last_mut() {
            None => return Some(done),
            Some(Open::List(list)) => list.push(done),
            Some(Open::Map(map, key)) => match key.take() {
                Some(key) => {
                    map.insert(key, done);
                }
                None => {
                    *key = Some(match done {
                        Value::String(s) => s,
                        other => other.to_string(),
                    });
                }
            },
        }
    }
    None
}

/// A plain YAML scalar. Dates stay text.
fn scalar(s: &str) -> Value {
    match s {
        "" | "~" | "null" | "Null" | "NULL" => return Value::Null,
        "true" | "True" | "TRUE" => return true.into(),
        "false" | "False" | "FALSE" => return false.into(),
        _ => {}
    }
    match crate::import::migrate::infer::number(s) {
        Some(n) => Value::Number(n),
        None => s.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn values(text: &str) -> Value {
        Value::Object(split(text).values)
    }

    #[test]
    fn three_notations_give_the_same_values() {
        let want = json!({
            "title": "Hello: world", "draft": false, "weight": 3, "zip": "007",
            "date": "2024-01-02T10:00:00Z", "tags": ["a", "b c"], "cover": {"image": "x.png"}
        });
        let yaml = "---\ntitle: \"Hello: world\"\ndraft: false\nweight: 3\nzip: 007\ndate: 2024-01-02T10:00:00Z # when\ntags:\n  - a\n  - b c\ncover: {image: x.png}\n---\nText\n";
        let toml = "+++\ntitle = \"Hello: world\"\ndraft = false\nweight = 3\nzip = \"007\"\ndate = 2024-01-02T10:00:00Z\ntags = [\"a\", \"b c\"]\n[cover]\nimage = \"x.png\"\n+++\nText\n";
        let json = "{\"title\":\"Hello: world\",\"draft\":false,\"weight\":3,\"zip\":\"007\",\"date\":\"2024-01-02T10:00:00Z\",\"tags\":[\"a\",\"b c\"],\"cover\":{\"image\":\"x.png\"}}\nText\n";
        for text in [yaml, toml, json] {
            assert_eq!(values(text), want, "{text}");
            assert_eq!(split(text).body.trim(), "Text");
            assert!(!split(text).repaired);
        }
        assert_eq!(
            values("---\r\na: >\r\n  long\r\n  line\r\n---\r\n"),
            json!({"a": "long line\n"})
        );
    }

    #[test]
    fn mistakes_do_not_lose_the_article() {
        let front = split("---\ntitle: One: two\ntags: [a, 'b']\nlist:\n- x\n  bad: [\n---\nText");
        assert!(front.repaired);
        assert_eq!(front.body, "Text");
        assert_eq!(front.values["title"], "One: two");
        assert_eq!(front.values["tags"], json!(["a", "b"]));
        assert_eq!(front.values["list"], json!(["x"]));
    }

    #[test]
    fn rules_and_plain_text_are_not_settings() {
        for text in [
            "---\n\nText",
            "Text\n---\na: b\n---\n",
            "--- x\na: b\n---\n",
            "{{< x >}}",
            "{ not json",
        ] {
            let front = split(text);
            assert!(front.values.is_empty(), "{text}");
            assert_eq!(front.body, text);
        }
    }

    #[test]
    fn lists_in_lists_do_not_go_down_without_end() {
        let n = 200_000;
        let deep = format!("a: {}{}", "[".repeat(n), "]".repeat(n));
        let file = format!("---\n{deep}\n---\nText");
        assert!(split(&file).repaired);
        let map = lines(&deep);
        assert_eq!(map["a"][0].as_str().map(str::len), Some(2 * n - 2));
        let map = lines(&format!("a:\n- {}{}", "[".repeat(n), "]".repeat(n)));
        assert_eq!(map["a"][0][0].as_str().map(str::len), Some(2 * n - 2));
    }

    #[test]
    fn hostile_settings_are_cut_short() {
        let bomb = "a: &a [x,x,x,x]\nb: &b [*a,*a,*a,*a]\nc: [*b,*b,*b]\n";
        assert_eq!(yaml(bomb), None);
        assert_eq!(yaml(&"[".repeat(100_000)), None);
        assert_eq!(yaml(&format!("{}x", "- ".repeat(10_000))), None);
        assert_eq!(
            toml(&format!("a = {}{}", "[".repeat(50_000), "]".repeat(50_000))),
            None
        );
        assert!(yaml(&"? ".repeat(10_000)).is_none());
    }
}
