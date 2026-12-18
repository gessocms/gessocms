//! Typed extension manifest: identity, permissions, and config schema.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Marketplace category. Keep in sync with the editor filters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Seo,
    Content,
    Publishing,
    Analytics,
    Security,
}

/// Permission scopes an extension may exercise at render/export time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Permission {
    #[serde(rename = "render:html")]
    RenderHtml,
    #[serde(rename = "seo:meta")]
    SeoMeta,
    #[serde(rename = "forms:hook")]
    FormsHook,
    #[serde(rename = "analytics:read")]
    AnalyticsRead,
}

/// Filter chips in the marketplace, including All.
pub const CATEGORIES: &[&str] = &[
    "all",
    "seo",
    "content",
    "publishing",
    "analytics",
    "security",
];

/// First-party extension description. `config_schema` is a JSON Schema object.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub category: Category,
    pub summary: String,
    pub author: String,
    pub verified: bool,
    pub permissions: Vec<Permission>,
    pub config_schema: Value,
    pub default_config: Value,
}

impl Manifest {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        id: &str,
        name: &str,
        version: &str,
        category: Category,
        summary: &str,
        permissions: &[Permission],
        config_schema: Value,
        default_config: Value,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            version: version.into(),
            category,
            summary: summary.into(),
            author: "Gesso".into(),
            verified: true,
            permissions: permissions.to_vec(),
            config_schema,
            default_config,
        }
    }
}

impl Category {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Seo => "seo",
            Self::Content => "content",
            Self::Publishing => "publishing",
            Self::Analytics => "analytics",
            Self::Security => "security",
        }
    }
}

impl Permission {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RenderHtml => "render:html",
            Self::SeoMeta => "seo:meta",
            Self::FormsHook => "forms:hook",
            Self::AnalyticsRead => "analytics:read",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serde_names_match_the_api() {
        assert_eq!(
            serde_json::to_value(Permission::RenderHtml).unwrap(),
            "render:html"
        );
        assert_eq!(serde_json::to_value(Category::Seo).unwrap(), "seo");
    }
}
