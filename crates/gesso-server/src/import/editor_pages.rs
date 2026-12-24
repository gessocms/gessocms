//! Adapter so the editor can load imported (and other) stored pages.
//!
//! The editor's `GET /api/editor/pages` client expects `{ pages: [{id, name}], next? }`
//! and a page whose `root` uses `props` (not the stored `text` field). Every
//! style the publisher would keep is sent, so the canvas shows the same page.

use crate::http::wire::Res;
use crate::http::{ApiError, AppState};
use axum::extract::{Path, Query, State};
use axum::Json;
use gesso_core::changes::{
    block_kind, extras_from_seo, looks_like_anchor, looks_like_href, looks_like_img, NodeExtras,
};
use gesso_core::content::Target;
use gesso_core::content::{validate_id, validate_path, Binding, Node, Page};
use gesso_core::css::{normalize_style_key, sanitize_style, split_breakpoint};
use gesso_db::standing::{self, Pending, Standing};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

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
    /// `page`, or `item_template` for the layout of the items of a collection.
    pub kind: &'static str,
    pub name: String,
    /// Path of the page. `null` for a template: its items have addresses.
    pub slug: Option<String>,
    /// Whose items a template lays out.
    #[serde(rename = "collectionId", skip_serializing_if = "Option::is_none")]
    pub collection_id: Option<String>,
    #[serde(rename = "siteId")]
    pub site_id: String,
    pub root: EditorNode,
    /// Unix milliseconds, or `null` while the page is a draft.
    #[serde(rename = "publishedAt")]
    pub published_at: Option<i64>,
    /// What visitors see, and what waits. Absent on previews of old versions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standing: Option<Standing>,
    /// True when it is live and the draft says something else.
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binding: Option<Binding>,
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
    let mut conn = pool.acquire().await.map_err(gesso_db::DbError::from)?;
    let standing = standing::of(&mut conn, &Target::page(id)).await?;
    editor.has_unpublished_edits =
        (standing.as_ref()).is_some_and(|now| now.public && now.pending != Pending::None);
    editor.standing = standing;
    editor.revision = Some(draft.revision);
    editor.collection_id = draft.collection_id;
    Ok(editor)
}

pub fn to_editor(page: &Page) -> EditorPage {
    let extras = extras_from_seo(&page.seo);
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
            binding: None,
            children: vec![convert(&page.tree, &extras)],
        }
    };
    EditorPage {
        id: page.id.clone(),
        kind: if page.is_template() {
            "item_template"
        } else {
            "page"
        },
        name: page.title.clone(),
        slug: (!page.is_template()).then(|| page.slug.clone()),
        collection_id: None,
        site_id: page.site_id.clone(),
        root,
        published_at: None,
        standing: None,
        has_unpublished_edits: false,
        revision: None,
    }
}

fn parse_after(after: &str) -> Result<(String, String), ApiError> {
    let (slug, id) = after
        .rsplit_once('.')
        .ok_or_else(|| ApiError::bad_request("invalid cursor"))?;
    validate_path(slug, true).map_err(|_| ApiError::bad_request("invalid cursor"))?;
    validate_id(id).map_err(|_| ApiError::bad_request("invalid cursor"))?;
    Ok((slug.to_owned(), id.to_owned()))
}

fn encode_after(slug: &str, id: &str) -> String {
    format!("{slug}.{id}")
}

pub(crate) fn convert(node: &Node, extras: &NodeExtras) -> EditorNode {
    let extra = extras.get(&node.id);
    let (kind, rich) = block_kind(&node.kind);
    let mut props = props_for(kind, node.text.as_deref(), extra);
    if rich {
        props.insert("rich".into(), Value::Bool(true));
    }
    EditorNode {
        id: node.id.clone(),
        kind: editor_kind(kind),
        props,
        style: filter_style(&node.style),
        binding: node.binding.clone(),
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
            // Without an address this publishes as a plain button, not a link.
            if let Some(href) = extra
                .and_then(|e| e.get("href"))
                .and_then(Value::as_str)
                .filter(|s| looks_like_href(s))
            {
                props.insert("href".into(), Value::String(href.into()));
            }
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
        let lengths: &[&str] = if kind == "container" {
            &["padding", "gap"]
        } else {
            &["padding"]
        };
        for key in lengths {
            if let Some(v) = extra.and_then(|e| e.get(*key)).filter(|v| v.is_number()) {
                props.insert((*key).into(), v.clone());
            }
        }
    }
    if let Some(format) = extra.and_then(|e| e.get("format")) {
        props.insert("format".into(), format.clone());
    }
    if matches!(kind, "heading" | "text")
        && extra.and_then(|e| e.get("rich")) == Some(&Value::Bool(true))
    {
        props.insert("rich".into(), Value::Bool(true));
    }
    props
}

/// Styles as the publisher reads them: one spelling per property, bare numbers
/// as lengths, and nothing its allowlist drops.
pub(crate) fn filter_style(style: &Map<String, Value>) -> Map<String, Value> {
    style
        .iter()
        .filter_map(|(k, v)| {
            let key = normalize_style_key(k)?;
            let value = crate::render::css_value(split_breakpoint(&key).1, v)?;
            sanitize_style(&key, &value)?;
            Some((key, Value::String(value)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gesso_core::content::new_id;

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

    #[test]
    fn a_rich_text_block_keeps_its_text_and_is_stored_as_a_text_block() {
        let block = Node {
            id: new_id(),
            kind: "rich-text".into(),
            style: Map::new(),
            text: Some("<p>One</p><ul><li>Two</li></ul>".into()),
            binding: None,
            children: vec![],
        };
        let page = Page {
            id: new_id(),
            site_id: new_id(),
            slug: String::new(),
            title: "Home".into(),
            tree: Node {
                id: new_id(),
                kind: "section".into(),
                children: vec![block.clone()],
                text: None,
                ..block.clone()
            },
            seo: Map::new(),
            updated_at: 0,
        };
        let shown = &to_editor(&page).root.children[0].children[0];
        assert_eq!(shown.kind, "text");
        assert_eq!(shown.props["rich"], true);
        assert_eq!(shown.props["text"], "<p>One</p><ul><li>Two</li></ul>");

        // An edit starts from what the editor showed, and saves that form.
        let patch = [gesso_core::changes::Op::Set {
            id: block.id.clone(),
            prop: "text".into(),
            value: "<p>Three</p>".into(),
        }];
        let (tree, seo, _) =
            gesso_core::changes::apply_to_editor_page(&page.id, &page.tree, &page.seo, &patch)
                .unwrap();
        assert_eq!(tree.children[0].kind, "text");
        assert_eq!(tree.children[0].text.as_deref(), Some("<p>Three</p>"));
        assert_eq!(extras_from_seo(&seo)[&block.id]["rich"], true);
    }
}
