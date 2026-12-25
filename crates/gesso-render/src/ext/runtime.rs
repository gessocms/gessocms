//! Enabled extensions plus their merged config, used while rendering.

use super::catalog::manifest;
use super::config::merge_config;
use crate::addon::Blocks;
use serde_json::Value;
use std::collections::BTreeMap;

/// Installed, enabled extensions for one site. Unknown ids are ignored.
#[derive(Clone, Default, PartialEq)]
pub struct ExtensionRuntime {
    pub(crate) enabled: BTreeMap<String, Value>,
    /// Those of the add-ons of this site.
    pub blocks: Blocks,
}

/// The key of every page is made from this. A block counts for the pages that
/// show it, so it is not here.
impl std::fmt::Debug for ExtensionRuntime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExtensionRuntime")
            .field("enabled", &self.enabled)
            .finish()
    }
}

impl ExtensionRuntime {
    /// Empty set: render output matches the pre-extension baseline.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// `ids` are catalog ids that should run; `config` is raw stored JSON.
    /// Invalid stored config falls back to the extension default.
    #[must_use]
    pub fn load<'a, I>(installed: I) -> Self
    where
        I: IntoIterator<Item = (&'a str, &'a Value)>,
    {
        let mut enabled = BTreeMap::new();
        for (id, config) in installed {
            let Some(m) = manifest(id) else {
                continue;
            };
            let merged = merge_config(&m.config_schema, &m.default_config, config)
                .unwrap_or_else(|_| m.default_config.clone());
            enabled.insert(id.to_owned(), merged);
        }
        Self {
            enabled,
            blocks: Blocks::default(),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.enabled.is_empty() && self.blocks.is_empty()
    }

    #[must_use]
    pub fn is_enabled(&self, id: &str) -> bool {
        self.enabled.contains_key(id)
    }

    #[must_use]
    pub fn config(&self, id: &str) -> &Value {
        self.enabled.get(id).unwrap_or(&Value::Null)
    }

    #[must_use]
    pub fn int(&self, id: &str, key: &str, fallback: i64) -> i64 {
        self.config(id)
            .get(key)
            .and_then(Value::as_i64)
            .unwrap_or(fallback)
    }

    #[must_use]
    pub fn bool(&self, id: &str, key: &str, fallback: bool) -> bool {
        self.config(id)
            .get(key)
            .and_then(Value::as_bool)
            .unwrap_or(fallback)
    }

    #[must_use]
    pub fn str<'a>(&'a self, id: &str, key: &str, fallback: &'a str) -> &'a str {
        self.config(id)
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unknown_ids_are_dropped_and_bad_config_uses_defaults() {
        let bad = json!({ "wordsPerMinute": 1 });
        let rt =
            ExtensionRuntime::load([("reading-time", &bad), ("not-a-real-extension", &json!({}))]);
        assert!(rt.is_enabled("reading-time"));
        assert!(!rt.is_enabled("not-a-real-extension"));
        assert_eq!(rt.int("reading-time", "wordsPerMinute", 0), 228);
    }
}
