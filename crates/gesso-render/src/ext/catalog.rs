//! Curated first-party catalog. Every entry is implemented in this crate.

use super::manifest::{Category, Manifest, Permission};
use serde_json::{json, Value};
use std::sync::OnceLock;

/// All first-party extensions, in marketplace display order.
pub fn catalog() -> &'static [Manifest] {
    static CATALOG: OnceLock<Vec<Manifest>> = OnceLock::new();
    CATALOG.get_or_init(build)
}

/// Look up a catalog entry by id.
pub fn manifest(id: &str) -> Option<&'static Manifest> {
    catalog().iter().find(|m| m.id == id)
}

fn build() -> Vec<Manifest> {
    vec![
        Manifest::new(
            "reading-time",
            "Reading time",
            "1.0.0",
            Category::Content,
            "Estimate minutes to read from the page text and show it after the first heading.",
            &[Permission::RenderHtml],
            object(&[("wordsPerMinute", integer("Words per minute", 60, 400, 228))]),
            json!({ "wordsPerMinute": 228 }),
        ),
        Manifest::new(
            "home-link",
            "Home link",
            "1.0.0",
            Category::Content,
            "Add a link to the home page above the content of every other page. Sites with a header have one already: their name.",
            &[Permission::RenderHtml],
            object(&[
                ("label", string("Label", 40, "Home")),
                ("href", href("Link", "/")),
            ]),
            json!({ "label": "Home", "href": "/" }),
        ),
        Manifest::new(
            "table-of-contents",
            "Table of contents",
            "1.0.0",
            Category::Content,
            "List the headings of a page under its first heading, as links that open with a click. Left out on the home page and on pages with fewer than two such headings. No JavaScript.",
            &[Permission::RenderHtml],
            object(&[
                ("minLevel", integer("Minimum heading level", 2, 6, 2)),
                ("maxLevel", integer("Maximum heading level", 2, 6, 3)),
                ("open", boolean("Show it open", false)),
            ]),
            json!({ "minLevel": 2, "maxLevel": 3, "open": false }),
        ),
        Manifest::new(
            "external-links-noopener",
            "External links",
            "1.0.0",
            Category::Security,
            "Add rel=\"noopener noreferrer\" on off-site http(s) links. Optional new tab.",
            &[Permission::RenderHtml],
            object(&[("newTab", boolean("Open in a new tab", false))]),
            json!({ "newTab": false }),
        ),
        Manifest::new(
            "locations",
            "Locations",
            "1.0.0",
            Category::Publishing,
            "For shops, offices or practices with one design. Each location has a page with its address, opening hours and prices, and head office changes something once for all of them, for a group or for a few.",
            &[Permission::RenderHtml],
            object(&[]),
            json!({}),
        ),
        Manifest::new(
            "rss-feed",
            "RSS feed",
            "1.0.0",
            Category::Publishing,
            "Write /feed.xml for published pages and link it from each document head.",
            &[Permission::SeoMeta],
            object(&[
                ("title", string("Feed title", 120, "")),
                ("description", string("Feed description", 240, "")),
                ("limit", integer("Maximum items", 1, 100, 20)),
            ]),
            json!({ "title": "", "description": "", "limit": 20 }),
        ),
        Manifest::new(
            "llms-txt",
            "llms.txt",
            "1.0.0",
            Category::Seo,
            "Publish /llms.txt so language models can list your pages and summaries.",
            &[Permission::SeoMeta],
            object(&[(
                "includeSummaries",
                boolean("Include page descriptions", true),
            )]),
            json!({ "includeSummaries": true }),
        ),
        Manifest::new(
            "json-ld-article",
            "JSON-LD Article",
            "1.0.0",
            Category::Seo,
            "Add a schema.org Article data block in the page head (not executable script).",
            &[Permission::SeoMeta],
            object(&[]),
            json!({}),
        ),
        Manifest::new(
            "contact-form",
            "Contact form",
            "1.0.0",
            Category::Publishing,
            "Add a static HTML form after the content of every page, above the footer. It posts to your HTTPS endpoint. No JavaScript.",
            &[Permission::FormsHook],
            object(&[
                ("action", uri("Form action URL", "")),
                ("method", enum_str("Method", &["post", "get"], "post")),
                ("emailName", string("Email field name", 40, "email")),
                ("submitLabel", string("Submit label", 40, "Send")),
            ]),
            json!({
                "action": "",
                "method": "post",
                "emailName": "email",
                "submitLabel": "Send"
            }),
        ),
        Manifest::new(
            "publish-stats",
            "Publish stats",
            "1.0.0",
            Category::Analytics,
            "Write /analytics.json with per-page word and heading counts at export time.",
            &[Permission::AnalyticsRead],
            object(&[]),
            json!({}),
        ),
        Manifest::new(
            "brand",
            "Brand network",
            "1.0.0",
            Category::Publishing,
            "One head office, a website for each location. Share pages, services and the look, send a change to all of them at once, and keep what is local.",
            &[],
            object(&[]),
            json!({}),
        ),
    ]
}

fn object(fields: &[(&str, Value)]) -> Value {
    let mut properties = serde_json::Map::new();
    for (key, spec) in fields {
        properties.insert((*key).into(), spec.clone());
    }
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": properties
    })
}

fn integer(title: &str, min: i64, max: i64, default: i64) -> Value {
    json!({
        "type": "integer",
        "title": title,
        "minimum": min,
        "maximum": max,
        "default": default
    })
}

fn string(title: &str, max_len: u32, default: &str) -> Value {
    json!({
        "type": "string",
        "title": title,
        "maxLength": max_len,
        "default": default
    })
}

fn boolean(title: &str, default: bool) -> Value {
    json!({
        "type": "boolean",
        "title": title,
        "default": default
    })
}

fn uri(title: &str, default: &str) -> Value {
    json!({
        "type": "string",
        "title": title,
        "format": "uri",
        "maxLength": 2048,
        "default": default
    })
}

fn href(title: &str, default: &str) -> Value {
    json!({
        "type": "string",
        "title": title,
        "format": "href",
        "maxLength": 2048,
        "default": default
    })
}

fn enum_str(title: &str, options: &[&str], default: &str) -> Value {
    json!({
        "type": "string",
        "title": title,
        "enum": options,
        "default": default
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ext::merge_config;

    #[test]
    fn catalog_ids_are_unique_and_kebab() {
        let mut seen = std::collections::BTreeSet::new();
        for m in catalog() {
            assert!(seen.insert(m.id.as_str()), "duplicate {}", m.id);
            assert!(m
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'));
            assert!(m.verified);
            assert_eq!(m.author, "Gesso");
            // Pages know nothing of the brand network, so it asks for nothing.
            assert!(!m.permissions.is_empty() || m.id == "brand");
            merge_config(&m.config_schema, &m.default_config, &m.default_config).unwrap();
        }
        assert!(manifest("reading-time").is_some());
        assert!(manifest("home-link").is_some());
        assert!(manifest("missing").is_none());
        assert!(catalog().len() >= 7);
    }

    /// The docs list them in one place and say nowhere how many there are.
    #[test]
    fn the_docs_name_each_of_them() {
        let docs = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs-site/content/run");
        let page = std::fs::read_to_string(format!("{docs}/addons.md")).unwrap();
        for m in catalog() {
            let here = page.contains(&format!("\n| `{}` |", m.id));
            assert!(here || m.id == "locations", "{} is not in the table", m.id);
        }
    }

    #[test]
    fn every_category_and_scope_is_used() {
        let mut cats = std::collections::BTreeSet::new();
        let mut perms = std::collections::BTreeSet::new();
        for m in catalog() {
            cats.insert(m.category);
            perms.extend(m.permissions.iter().copied());
        }
        assert_eq!(cats.len(), 5);
        assert_eq!(perms.len(), 4);
    }
}
