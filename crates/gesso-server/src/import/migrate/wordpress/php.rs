//! PHP's `serialize` format, which WordPress uses for lists in post fields.
//! Only plain data is read. Objects are refused, never built.

use serde_json::{Map, Value};

const MAX_DEPTH: usize = 16;
const MAX_VALUES: usize = 20_000;

pub fn looks_serialized(s: &str) -> bool {
    let b = s.trim().as_bytes();
    b.len() > 3 && b[1] == b':' && matches!(b[0], b'a' | b's' | b'i' | b'b' | b'd' | b'O')
}

/// `None` for anything that is not complete and plain.
pub fn unserialize(s: &str) -> Option<Value> {
    let mut reader = Reader {
        rest: s.trim().as_bytes(),
        values: 0,
    };
    let value = reader.value(0)?;
    reader.rest.is_empty().then_some(value)
}

/// The scalar values of a list, in order.
pub fn list(s: &str) -> Vec<String> {
    let text = |v: Value| match v {
        Value::String(s) => Some(s),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    };
    match unserialize(s) {
        Some(Value::Array(list)) => list.into_iter().filter_map(text).collect(),
        Some(Value::Object(map)) => map.into_iter().filter_map(|(_, v)| text(v)).collect(),
        Some(v) => text(v).into_iter().collect(),
        None => Vec::new(),
    }
}

struct Reader<'a> {
    rest: &'a [u8],
    values: usize,
}

impl Reader<'_> {
    fn eat(&mut self, want: &[u8]) -> Option<()> {
        self.rest = self.rest.strip_prefix(want)?;
        Some(())
    }

    /// Text up to `end`, which is dropped.
    fn until(&mut self, end: u8) -> Option<&str> {
        let at = self.rest.iter().take(64).position(|b| *b == end)?;
        let (text, rest) = self.rest.split_at(at);
        self.rest = &rest[1..];
        std::str::from_utf8(text).ok()
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        self.values += 1;
        if depth > MAX_DEPTH || self.values > MAX_VALUES {
            return None;
        }
        let kind = *self.rest.first()?;
        self.rest = &self.rest[1..];
        if kind == b'N' {
            self.eat(b";")?;
            return Some(Value::Null);
        }
        self.eat(b":")?;
        match kind {
            b'b' => Some(Value::Bool(self.until(b';')? == "1")),
            b'i' => Some(self.until(b';')?.parse::<i64>().ok()?.into()),
            b'd' => {
                let n = self.until(b';')?.parse::<f64>().ok()?;
                serde_json::Number::from_f64(n).map(Value::Number)
            }
            b's' => {
                let len = self.until(b':')?.parse::<usize>().ok()?;
                self.eat(b"\"")?;
                let text = self.rest.get(..len)?;
                let text = std::str::from_utf8(text).ok()?.to_owned();
                self.rest = &self.rest[len..];
                self.eat(b"\";")?;
                Some(Value::String(text))
            }
            b'a' => {
                let len = self.until(b':')?.parse::<usize>().ok()?;
                self.eat(b"{")?;
                let mut pairs = Vec::new();
                for _ in 0..len {
                    let key = match self.value(depth + 1)? {
                        Value::String(s) => s,
                        Value::Number(n) => n.to_string(),
                        _ => return None,
                    };
                    pairs.push((key, self.value(depth + 1)?));
                }
                self.eat(b"}")?;
                let is_list = pairs
                    .iter()
                    .enumerate()
                    .all(|(i, (k, _))| k.parse() == Ok(i));
                Some(if is_list {
                    Value::Array(pairs.into_iter().map(|(_, v)| v).collect())
                } else {
                    Value::Object(pairs.into_iter().collect::<Map<_, _>>())
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn plain_data_is_read() {
        for (raw, want) in [
            ("i:-5;", json!(-5)),
            ("b:1;", json!(true)),
            ("d:1.5;", json!(1.5)),
            ("N;", json!(null)),
            ("s:5:\"é\";\"\";", json!("é\";\"")),
            ("a:2:{i:0;s:1:\"a\";i:1;s:1:\"b\";}", json!(["a", "b"])),
            ("a:1:{s:3:\"url\";s:2:\"/x\";}", json!({"url": "/x"})),
            ("a:0:{}", json!([])),
        ] {
            assert_eq!(unserialize(raw), Some(want), "{raw}");
        }
        assert_eq!(list("a:2:{i:0;s:2:\"12\";i:1;i:7;}"), ["12", "7"]);
    }

    #[test]
    fn objects_and_damage_are_refused() {
        let deep = format!("{}N;{}", "a:1:{i:0;".repeat(200), "}".repeat(200));
        for raw in [
            "O:8:\"stdClass\":0:{}",
            "s:99:\"a\";",
            "s:18446744073709551615:\"a\";",
            "s:1:\"é\";",
            "a:999999999:{i:0;i:1;}",
            "a:1:{i:0;i:1;",
            "i:1;x",
            "i:x;",
            "",
            &deep,
        ] {
            assert_eq!(unserialize(raw), None, "{raw}");
        }
    }
}
