//! Adapter so the editor can load imported (and other) stored pages.
//!
//! The editor's `GET /api/editor/pages` client expects `{ pages: [{id, name}], next? }`
//! and a page whose `root` uses `props` (not the stored `text` field). Style
//! keys are filtered to the Design tab allowlist so `isNode` accepts the tree.

use crate::http::wire::Res;
use crate::http::{ApiError, AppState};
use axum::extract::{Path, Query, State};
use axum::Json;
use gesso_core::changes::{looks_like_anchor, looks_like_href, looks_like_img};
use gesso_core::content::{validate_id, validate_slug, Node, Page};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

const EDITOR_STYLE: &[&str] = &[
    "align-items",
    "background-color",
    "border",
    "border-bottom",
    "border-color",
    "border-radius",
    "border-style",
    "border-top",
    "border-width",
    "box-shadow",
    "color",
    "column-gap",
    "display",
    "flex",
    "flex-direction",
    "flex-wrap",
    "font-family",
    "font-size",
    "font-weight",
    "gap",
    "height",
    "justify-content",
    "letter-spacing",
    "line-height",
    "margin",
    "margin-bottom",
    "margin-left",
    "margin-right",
    "margin-top",
    "max-height",
    "max-width",
    "min-height",
    "min-width",
    "opacity",
    "padding",
    "padding-bottom",
    "padding-left",
    "padding-right",
    "padding-top",
    "row-gap",
    "text-align",
    "width",
];

const LIST_DEFAULT: i64 = 200;
const LIST_MAX: i64 = 200;

#[derive(Serialize)]
pub struct Summary {
    pub slug: String,
    #[serde(rename = "updatedAt")]
    pub updated_at: i64,
    pub id: String,
    pub name: String,
}

#[derive(Serialize)]
pub struct PageList {
    pub pages: Vec<Summary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

#[derive(Deserialize)]
pub struct ListQuery {
    pub site_id: Option<String>,
    pub after: Option<String>,
    pub limit: Option<i64>,
}

#[derive(Serialize)]
pub struct EditorPage {
    pub id: String,
    pub name: String,
    pub slug: String,
    #[serde(rename = "siteId")]
    pub site_id: String,
    pub root: EditorNode,
    /// Unix milliseconds, or `null` while the page is a draft.
    #[serde(rename = "publishedAt")]
    pub published_at: Option<i64>,
    /// True when a live snapshot exists and the draft is newer.
    #[serde(rename = "hasUnpublishedEdits")]
    pub has_unpublished_edits: bool,
    /// Draft revision this tree belongs to. Absent on previews of old versions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<i64>,
}

#[derive(Serialize)]
pub struct EditorNode {
    pub id: String,
    pub kind: String,
    pub props: Map<String, Value>,
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub style: Map<String, Value>,
    pub children: Vec<EditorNode>,
}

pub async fn list_pages(
    State(state): State<AppState>,
    Query(q): Query<ListQuery>,
) -> Res<Json<PageList>> {
    if let Some(id) = &q.site_id {
        validate_id(id).map_err(|_| ApiError::bad_request("invalid id"))?;
    }
    let after = match q.after.as_deref() {
        Some(cursor) => Some(parse_after(cursor)?),
        None => None,
    };
    let limit = match q.limit {
        Some(n) if n > 0 => n.min(LIST_MAX),
        _ => LIST_DEFAULT,
    };
    let rows = gesso_db::pages::list_all_summaries(
        &state.pool,
        q.site_id.as_deref(),
        after.as_ref().map(|(slug, _)| slug.as_str()),
        after.as_ref().map(|(_, id)| id.as_str()),
        limit + 1,
    )
    .await?;
    let next = if rows.len() as i64 > limit {
        rows.get(limit as usize - 1)
            .map(|p| encode_after(&p.slug, &p.id))
    } else {
        None
    };
    let pages = rows
        .into_iter()
        .take(limit as usize)
        .map(|p| Summary {
            id: p.id,
            name: p.title,
            slug: p.slug,
            updated_at: p.updated_at,
        })
        .collect();
    Ok(Json(PageList { pages, next }))
}

pub async fn get_page(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Res<Json<EditorPage>> {
    validate_id(&id).map_err(|_| ApiError::bad_request("invalid id"))?;
    Ok(Json(load_editor_by_id(&state.pool, &id).await?))
}

pub async fn load_editor(pool: &sqlx::SqlitePool, page: &Page) -> Result<EditorPage, ApiError> {
    load_editor_by_id(pool, &page.id).await
}

/// The stored draft with its revision and publish state, from one read.
pub async fn load_editor_by_id(pool: &sqlx::SqlitePool, id: &str) -> Result<EditorPage, ApiError> {
    let draft = gesso_db::pages::draft(pool, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let mut editor = to_editor(&draft.page);
    editor.published_at = draft.published_at;
    editor.has_unpublished_edits = draft
        .published_at
        .is_some_and(|at| draft.page.updated_at > at);
    editor.revision = Some(draft.revision);
    Ok(editor)
}

pub fn to_editor(page: &Page) -> EditorPage {
    let extras = extras_of(&page.seo);
    let root = if page.tree.kind == "page" {
        let mut n = convert(&page.tree, &extras);
        n.id = page.id.clone();
        n.kind = "page".into();
        n
    } else {
        EditorNode {
            id: page.id.clone(),
            kind: "page".into(),
            props: Map::new(),
            style: Map::new(),
            children: vec![convert(&page.tree, &extras)],
        }
    };
    EditorPage {
        id: page.id.clone(),
        name: page.title.clone(),
        slug: page.slug.clone(),
        site_id: page.site_id.clone(),
        root,
        published_at: None,
        has_unpublished_edits: false,
        revision: None,
    }
}

fn parse_after(after: &str) -> Result<(String, String), ApiError> {
    let (slug, id) = after
        .rsplit_once('.')
        .ok_or_else(|| ApiError::bad_request("invalid cursor"))?;
    validate_slug(slug, true).map_err(|_| ApiError::bad_request("invalid cursor"))?;
    validate_id(id).map_err(|_| ApiError::bad_request("invalid cursor"))?;
    Ok((slug.to_owned(), id.to_owned()))
}

fn encode_after(slug: &str, id: &str) -> String {
    format!("{slug}.{id}")
}

fn extras_of(seo: &Map<String, Value>) -> BTreeMap<String, Map<String, Value>> {
    let mut out = BTreeMap::new();
    let Some(Value::Object(import)) = seo.get("import") else {
        return out;
    };
    let Some(Value::Object(nodes)) = import.get("nodes") else {
        return out;
    };
    for (id, value) in nodes {
        if let Value::Object(props) = value {
            out.insert(id.clone(), props.clone());
        }
    }
    out
}

fn convert(node: &Node, extras: &BTreeMap<String, Map<String, Value>>) -> EditorNode {
    let extra = extras.get(&node.id);
    let props = props_for(&node.kind, node.text.as_deref(), extra);
    EditorNode {
        id: node.id.clone(),
        kind: editor_kind(&node.kind),
        props,
        style: filter_style(&node.style),
        children: node.children.iter().map(|c| convert(c, extras)).collect(),
    }
}

fn editor_kind(kind: &str) -> String {
    match kind {
        "section" | "container" | "heading" | "text" | "image" | "button" | "link"
        | "collection-list" | "embed" | "page" => kind.to_owned(),
        _ => "container".into(),
    }
}

fn props_for(
    kind: &str,
    text: Option<&str>,
    extra: Option<&Map<String, Value>>,
) -> Map<String, Value> {
    let mut props = Map::new();
    let text = text.unwrap_or("");
    match kind {
        "heading" => {
            props.insert("text".into(), Value::String(text.into()));
            let level = extra
                .and_then(|e| e.get("level"))
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .clamp(1, 6);
            props.insert("level".into(), Value::from(level));
        }
        "text" => {
            props.insert("text".into(), Value::String(text.into()));
        }
        "button" => {
            props.insert("label".into(), Value::String(text.into()));
            let href = extra
                .and_then(|e| e.get("href"))
                .and_then(Value::as_str)
                .filter(|s| looks_like_href(s))
                .unwrap_or("#");
            props.insert("href".into(), Value::String(href.into()));
        }
        "link" => {
            props.insert("text".into(), Value::String(text.into()));
            if let Some(href) = extra
                .and_then(|e| e.get("href"))
                .and_then(Value::as_str)
                .filter(|s| looks_like_href(s))
            {
                props.insert("href".into(), Value::String(href.into()));
            }
        }
        "image" => {
            let src = extra
                .and_then(|e| e.get("src"))
                .and_then(Value::as_str)
                .or(Some(text).filter(|s| !s.is_empty()));
            if let Some(src) = src.filter(|s| looks_like_img(s)) {
                props.insert("src".into(), Value::String(src.into()));
            }
            if let Some(alt) = extra.and_then(|e| e.get("alt")).and_then(Value::as_str) {
                props.insert("alt".into(), Value::String(alt.into()));
            }
        }
        "embed" => {
            if let Some(href) = extra
                .and_then(|e| e.get("href"))
                .and_then(Value::as_str)
                .filter(|s| looks_like_href(s))
            {
                props.insert("href".into(), Value::String(href.into()));
            }
            if !text.is_empty() {
                props.insert("text".into(), Value::String(text.into()));
            }
        }
        _ => {}
    }
    if matches!(kind, "section" | "container") {
        if let Some(anchor) = extra
            .and_then(|e| e.get("anchor"))
            .and_then(Value::as_str)
            .filter(|s| looks_like_anchor(s))
        {
            props.insert("anchor".into(), Value::String(anchor.into()));
        }
    }
    props
}

fn filter_style(style: &Map<String, Value>) -> Map<String, Value> {
    style
        .iter()
        .filter(|(k, v)| {
            EDITOR_STYLE.binary_search(&k.as_str()).is_ok()
                && v.as_str().is_some_and(|s| {
                    gesso_core::css::normalize_prop(k)
                        .is_some_and(|p| gesso_core::css::sanitize_css(&p, s).is_some())
                })
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gesso_core::content::new_id;

    #[test]
    fn editor_style_keys_are_sorted() {
        let mut sorted = EDITOR_STYLE.to_vec();
        sorted.sort_unstable();
        assert_eq!(EDITOR_STYLE, sorted.as_slice());
    }

    #[test]
    fn heading_gets_text_and_level() {
        let page = Page {
            id: new_id(),
            site_id: new_id(),
            slug: String::new(),
            title: "Home".into(),
            tree: Node {
                id: new_id(),
                kind: "heading".into(),
                style: Map::new(),
                text: Some("Imported welcome".into()),
                binding: None,
                children: vec![],
            },
            seo: Map::new(),
            updated_at: 0,
        };
        let ed = to_editor(&page);
        assert_eq!(ed.root.kind, "page");
        assert_eq!(ed.root.children[0].kind, "heading");
        assert_eq!(
            ed.root.children[0]
                .props
                .get("text")
                .and_then(Value::as_str),
            Some("Imported welcome")
        );
        assert_eq!(
            ed.root.children[0]
                .props
                .get("level")
                .and_then(Value::as_u64),
            Some(1)
        );
    }

    #[test]
    fn container_anchor_reaches_the_editor() {
        let id = new_id();
        let mut seo = Map::new();
        let mut import = Map::new();
        let mut nodes = Map::new();
        let mut props = Map::new();
        props.insert("anchor".into(), Value::String("pricing".into()));
        nodes.insert(id.clone(), Value::Object(props));
        import.insert("nodes".into(), Value::Object(nodes));
        seo.insert("import".into(), Value::Object(import));
        let page = Page {
            id: new_id(),
            site_id: new_id(),
            slug: String::new(),
            title: "Home".into(),
            tree: Node {
                id,
                kind: "container".into(),
                style: Map::new(),
                text: None,
                binding: None,
                children: vec![],
            },
            seo,
            updated_at: 0,
        };
        let ed = to_editor(&page);
        assert_eq!(
            ed.root.children[0]
                .props
                .get("anchor")
                .and_then(Value::as_str),
            Some("pricing")
        );
    }
}
