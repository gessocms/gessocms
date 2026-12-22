//! Validate extension config against a JSON Schema subset.

use serde_json::{Map, Value};

/// Why a config object was rejected. `field` is empty for a whole-object error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    pub field: String,
    pub message: &'static str,
}

impl ConfigError {
    fn field(field: impl Into<String>, message: &'static str) -> Self {
        Self {
            field: field.into(),
            message,
        }
    }
}

/// Merge `input` onto `default`, checking types and bounds in `schema`.
///
/// Unknown keys fail. Missing keys keep the default. The result is always an
/// object that could be stored.
pub fn merge_config(schema: &Value, default: &Value, input: &Value) -> Result<Value, ConfigError> {
    let props = properties(schema)?;
    let mut out = match default {
        Value::Object(map) => map.clone(),
        _ => Map::new(),
    };
    let input = match input {
        Value::Object(map) => map,
        _ => return Err(ConfigError::field("config", "must be an object")),
    };
    if input.len() > 32 {
        return Err(ConfigError::field("config", "too many fields"));
    }
    for (key, value) in input {
        let Some(prop) = props.get(key) else {
            return Err(ConfigError::field(key.clone(), "unknown field"));
        };
        out.insert(key.clone(), check_prop(key, prop, value)?);
    }
    for (key, prop) in props {
        if let Some(value) = out.get(key).cloned() {
            out.insert(key.clone(), check_prop(key, prop, &value)?);
        }
    }
    Ok(Value::Object(out))
}

fn properties(schema: &Value) -> Result<&Map<String, Value>, ConfigError> {
    schema
        .as_object()
        .and_then(|obj| obj.get("properties"))
        .and_then(Value::as_object)
        .ok_or_else(|| ConfigError::field("config", "invalid schema"))
}

fn check_prop(key: &str, spec: &Value, value: &Value) -> Result<Value, ConfigError> {
    let spec = spec
        .as_object()
        .ok_or_else(|| ConfigError::field(key, "invalid schema"))?;
    let kind = spec.get("type").and_then(Value::as_str).unwrap_or("string");
    match kind {
        "integer" => Ok(Value::from(check_int(key, spec, value)?)),
        "boolean" => {
            if value.is_boolean() {
                Ok(value.clone())
            } else {
                Err(ConfigError::field(key, "must be a boolean"))
            }
        }
        "string" => {
            check_string(key, spec, value)?;
            Ok(value.clone())
        }
        _ => Err(ConfigError::field(key, "invalid schema")),
    }
}

fn check_int(key: &str, spec: &Map<String, Value>, value: &Value) -> Result<i64, ConfigError> {
    let n = match value {
        Value::Number(n) if n.is_i64() => n.as_i64().unwrap(),
        Value::Number(n) => {
            let f = n.as_f64().unwrap_or(f64::NAN);
            if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 {
                f as i64
            } else {
                return Err(ConfigError::field(key, "must be an integer"));
            }
        }
        _ => return Err(ConfigError::field(key, "must be an integer")),
    };
    if let Some(min) = spec.get("minimum").and_then(Value::as_i64) {
        if n < min {
            return Err(ConfigError::field(key, "too small"));
        }
    }
    if let Some(max) = spec.get("maximum").and_then(Value::as_i64) {
        if n > max {
            return Err(ConfigError::field(key, "too large"));
        }
    }
    Ok(n)
}

fn check_string(key: &str, spec: &Map<String, Value>, value: &Value) -> Result<(), ConfigError> {
    let s = value
        .as_str()
        .ok_or_else(|| ConfigError::field(key, "must be a string"))?;
    if s.chars().any(|c| c.is_control()) {
        return Err(ConfigError::field(key, "invalid value"));
    }
    let max_len = spec.get("maxLength").and_then(Value::as_u64).unwrap_or(256) as usize;
    if s.len() > max_len {
        return Err(ConfigError::field(key, "too long"));
    }
    if let Some(options) = spec.get("enum").and_then(Value::as_array) {
        let ok = options.iter().any(|v| v.as_str() == Some(s));
        if !ok {
            return Err(ConfigError::field(key, "invalid value"));
        }
    }
    match spec.get("format").and_then(Value::as_str) {
        Some("uri") => check_https(key, s),
        Some("href") => check_href(key, s),
        _ => Ok(()),
    }
}

fn unsafe_url_char(c: char) -> bool {
    c.is_control() || matches!(c, ' ' | '\t' | '<' | '>' | '"' | '\'' | '\\')
}

fn check_https(key: &str, s: &str) -> Result<(), ConfigError> {
    if s.is_empty() {
        return Ok(());
    }
    let url = url::Url::parse(s)
        .ok()
        .filter(|_| s.starts_with("https://") && !s.chars().any(unsafe_url_char))
        .filter(|url| crate::paths::plain_origin(url).is_some())
        .ok_or_else(|| ConfigError::field(key, "must be an https URL"))?;
    // The address ends up in the page, where everybody can read it.
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ConfigError::field(
            key,
            "must not hold a user name or password",
        ));
    }
    Ok(())
}

fn check_href(key: &str, s: &str) -> Result<(), ConfigError> {
    if s.is_empty() {
        return Err(ConfigError::field(key, "required"));
    }
    if s.starts_with('/') && !s.starts_with("//") {
        if s.chars().any(unsafe_url_char) {
            return Err(ConfigError::field(key, "invalid value"));
        }
        return Ok(());
    }
    check_https(key, s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn schema() -> Value {
        json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "wordsPerMinute": { "type": "integer", "minimum": 60, "maximum": 400 },
                "label": { "type": "string", "maxLength": 40 },
                "href": { "type": "string", "format": "href", "maxLength": 2048 },
                "newTab": { "type": "boolean" },
                "action": { "type": "string", "format": "uri", "maxLength": 2048 },
                "method": { "type": "string", "enum": ["get", "post"] }
            }
        })
    }

    #[test]
    fn fills_defaults_and_accepts_a_patch() {
        let default = json!({"wordsPerMinute": 228, "label": "Home"});
        let got = merge_config(&schema(), &default, &json!({"wordsPerMinute": 180})).unwrap();
        assert_eq!(got["wordsPerMinute"], 180);
        assert_eq!(got["label"], "Home");
    }

    #[test]
    fn rejects_unknown_keys_and_bad_types() {
        let default = json!({});
        let err = merge_config(&schema(), &default, &json!({"nope": 1})).unwrap_err();
        assert_eq!(err.field, "nope");
        let err = merge_config(&schema(), &default, &json!({"newTab": "yes"})).unwrap_err();
        assert_eq!(err.field, "newTab");
        let err = merge_config(&schema(), &default, &json!({"wordsPerMinute": 10})).unwrap_err();
        assert_eq!(err.message, "too small");
    }

    #[test]
    fn https_and_href_rules() {
        let default = json!({});
        assert!(merge_config(
            &schema(),
            &default,
            &json!({"action": "https://forms.example.com/in"})
        )
        .is_ok());
        assert!(merge_config(&schema(), &default, &json!({"action": "http://x"})).is_err());
        assert!(merge_config(&schema(), &default, &json!({"href": "/"})).is_ok());
        assert!(
            merge_config(&schema(), &default, &json!({"href": "javascript:alert(1)"})).is_err()
        );
        assert!(merge_config(&schema(), &default, &json!({"href": "/\\evil.com"})).is_err());
        assert!(merge_config(&schema(), &default, &json!({"href": "//evil.com"})).is_err());
        assert!(merge_config(&schema(), &default, &json!({"href": "/a b"})).is_err());
        assert!(merge_config(&schema(), &default, &json!({"href": "/a<b>"})).is_err());
        assert!(merge_config(
            &schema(),
            &default,
            &json!({"action": "https://x.com/a\\b"})
        )
        .is_err());
        for bad in [
            "https://*/f",
            "https://a.test;x/f",
            "https://*.test/f",
            "https://a..test/f",
            "https://user:pw@a.test/f",
            "https://user@a.test/f",
        ] {
            for field in ["action", "href"] {
                let got = merge_config(&schema(), &default, &json!({ field: bad }));
                assert!(got.is_err(), "{field} {bad}");
            }
        }
        for ok in [
            "https://a.test/f;v=1?to=a,b",
            "https://forms_1.example.com:8443/f",
        ] {
            assert!(merge_config(&schema(), &default, &json!({ "action": ok })).is_ok());
        }
        assert!(merge_config(&schema(), &default, &json!({"method": "post"})).is_ok());
        assert!(merge_config(&schema(), &default, &json!({"method": "put"})).is_err());
    }

    #[test]
    fn whole_number_floats_are_stored_as_integers() {
        let default = json!({"wordsPerMinute": 228});
        let input: Value = serde_json::from_str(r#"{"wordsPerMinute": 180.0}"#).unwrap();
        let got = merge_config(&schema(), &default, &input).unwrap();
        assert_eq!(got["wordsPerMinute"].as_i64(), Some(180));
        let rt = crate::ext::ExtensionRuntime::load([("reading-time", &got)]);
        assert_eq!(rt.int("reading-time", "wordsPerMinute", 0), 180);
    }
}
