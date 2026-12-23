//! `GET /api/editor/pages/{id}/canvas`: what a published page shows besides its
//! own tree, for the editor canvas.
//!
//! The canvas draws the draft itself. Everything around it (theme, web font,
//! header, menu, footer, extension output) and the items of its collection
//! lists come from here, resolved by the same code that publishes. What single
//! nodes show from an item comes from [`super::bound`].

use crate::appearance::Appearance;
use crate::http::wire::Res;
use crate::http::{ApiError, AppState};
use crate::import::{convert, EditorNode};
use crate::publish::media::MediaFiles;
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use gesso_core::changes::{to_content_tree, Node, NodeExtras};
use gesso_core::content::{validate_id, ListConfig, Page, MAX_LIST_ITEMS};
use gesso_db::published::{self, PublishedPage};
use gesso_db::DbError;
use gesso_render::{
    draw_shell, page_extras, sanitize_rich_text, DrawnShell, ExtensionRuntime, FieldValue,
    RenderNode, RenderNodeKind, RenderPage, RenderSite, Resolver, SiteShell,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// Distinct `collection.field` names one page may ask for.
const MAX_FIELDS: usize = 200;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/pages/{id}/canvas", get(read))
        .merge(super::bound::router())
}

#[derive(Deserialize)]
struct Ask {
    /// `posts.title,posts.cover,people`: what the lists in the open draft use.
    /// Without it, the lists of the stored draft.
    fields: Option<String>,
}

/// Collection slug → field keys its bound nodes read.
type Wanted = BTreeMap<String, BTreeSet<String>>;

/// Something around the page: a block of the site, or the header or footer
/// that Gesso draws, as the HTML it publishes.
#[derive(Serialize)]
struct Region {
    /// `header` and `footer` are shared components. `nav`, `site-header` and
    /// `site-footer` are edited in Navigation.
    region: &'static str,
    #[serde(flatten)]
    content: Content,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Content {
    Node(Box<EditorNode>),
    Html(String),
}

#[derive(Serialize)]
struct List {
    name: String,
    /// One object per published item, in list order: field key → value. Text
    /// and references are a string, rich text `{html}`, an image `{src, alt}`,
    /// anything else `{text}`, which cannot be the address of a link.
    items: Vec<Map<String, Value>>,
}

#[derive(Serialize)]
struct Extras {
    css: String,
    start: String,
    #[serde(rename = "afterHeading")]
    after_heading: String,
    end: String,
}

#[derive(Serialize)]
struct Canvas {
    /// Styles of the element around the page, or `null` when there is none.
    root: Option<BTreeMap<String, String>>,
    webfont: Option<String>,
    before: Vec<Region>,
    after: Vec<Region>,
    lists: BTreeMap<String, List>,
    /// Theme colours and plugin output.
    extras: Extras,
}

async fn read(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(ask): Query<Ask>,
) -> Res<Json<Canvas>> {
    validate_id(&id).map_err(|_| ApiError::bad_request("invalid id"))?;
    let page = gesso_db::pages::get(&state.pool, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let draft = as_published(&page)?;
    let appearance = crate::appearance::load(&state.pool, &page.site_id).await?;
    let globals = appearance.globals();
    let mut wanted = match ask.fields.as_deref() {
        Some(raw) => parse_fields(raw)?,
        None => {
            let mut wanted = Wanted::new();
            bound_fields(&draft.tree, None, &mut wanted);
            wanted
        }
    };
    for tree in globals.0.iter().chain(&globals.1) {
        bound_fields(tree, None, &mut wanted);
    }
    let lists = lists(&state, &page.site_id, &wanted).await?;
    let runtime = crate::extensions::runtime_for_site(&state.pool, &draft.site_id).await?;
    // The menu here is complete. What is still a draft is left out on the site.
    let shell = appearance.shell(&HashSet::new());
    let mut whole = super::page(&draft, &super::NoMedia);
    appearance.decorate(&mut whole, &globals, &shell, &super::NoMedia);
    let (drawn, lang) = drawn(&state, &page.site_id, &page.slug, shell, &runtime).await?;
    let extras = page_extras(&whole, &lang, &runtime);
    let mut before = regions(&globals.0, "header")?;
    let mut after = regions(&globals.1, "footer")?;
    let html = |region, html: String| {
        (!html.is_empty()).then_some(Region {
            region,
            content: Content::Html(html),
        })
    };
    before.extend(html("site-header", drawn.header));
    after.extend(html("site-footer", drawn.footer));
    let has_shell = !before.is_empty() || !after.is_empty();
    Ok(Json(Canvas {
        root: appearance
            .root_style()
            .or_else(|| has_shell.then(BTreeMap::new)),
        webfont: webfont(&state, &appearance).await,
        before,
        after,
        lists,
        extras: Extras {
            css: drawn.css + &extras.css,
            start: extras.start,
            after_heading: extras.after_heading,
            end: extras.end,
        },
    }))
}

/// The header and footer of the site around the page at `slug`, as published,
/// and the language of the site.
async fn drawn(
    state: &AppState,
    site_id: &str,
    slug: &str,
    shell: SiteShell,
    runtime: &ExtensionRuntime,
) -> Result<(DrawnShell, String), ApiError> {
    let found = gesso_db::sites::get(&state.pool, site_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let default_url = state.config.site_url.as_deref();
    let site = RenderSite {
        base_url: crate::publish::public_url(&found, None, default_url),
        lang: crate::publish::language(&found),
        name: found.name,
        shell,
        ..RenderSite::single(RenderPage::new(
            "",
            slug,
            "",
            RenderNode::new("", RenderNodeKind::Unknown),
        ))
    };
    Ok((draw_shell(&site, slug, runtime), site.lang))
}

/// The stylesheet pages use: the site's own when it has the files, as
/// published, else the font service's.
async fn webfont(state: &AppState, appearance: &Appearance) -> Option<String> {
    if let Some(css) = appearance.hosted_font().map(str::to_owned) {
        let dir = state.media_dir.clone();
        let own = tokio::task::spawn_blocking(move || {
            crate::site::font_asset(&dir, &css).map(|_| crate::site::stylesheet_href(&css))
        });
        if let Ok(Some(href)) = own.await {
            return Some(href);
        }
    }
    appearance.webfont_href()
}

pub(super) fn as_published(page: &Page) -> Result<PublishedPage, ApiError> {
    let draft = PublishedPage {
        id: page.id.clone(),
        site_id: page.site_id.clone(),
        slug: page.slug.clone(),
        title: page.title.clone(),
        tree: serde_json::to_value(&page.tree).map_err(|_| ApiError::internal())?,
        seo: page.seo.clone(),
        published_at: page.updated_at,
    };
    Ok(draft)
}

fn parse_fields(raw: &str) -> Result<Wanted, ApiError> {
    let bad = || ApiError::bad_request("invalid fields");
    let mut out = Wanted::new();
    let mut count = 0;
    for part in raw.split(',').filter(|p| !p.is_empty()) {
        count += 1;
        let (slug, key) = part.split_once('.').unwrap_or((part, ""));
        gesso_core::content::validate_slug(slug, false).map_err(|_| bad())?;
        let keys = out.entry(slug.to_owned()).or_default();
        if !key.is_empty() {
            gesso_core::content::validate_field_key(key).map_err(|_| bad())?;
            keys.insert(key.to_owned());
        }
    }
    if count > MAX_FIELDS {
        return Err(bad());
    }
    Ok(out)
}

/// The fields read inside each list, by the collection of the list around them
/// (that is what publishing resolves, whatever the node itself names).
fn bound_fields(n: &Value, list: Option<&str>, out: &mut Wanted) {
    let own = super::list_binding(n).map(|b| b.collection);
    if let Some(slug) = &own {
        out.entry(slug.clone()).or_default();
    } else if let Some(keys) = list.and_then(|slug| out.get_mut(slug)) {
        if let Some(binding) = super::binding(n) {
            keys.extend(binding.sources().into_iter().map(str::to_owned));
        }
    }
    for child in super::children(n) {
        bound_fields(child, own.as_deref().or(list), out);
    }
}

async fn lists(
    state: &AppState,
    site_id: &str,
    wanted: &Wanted,
) -> Result<BTreeMap<String, List>, ApiError> {
    let mut out = BTreeMap::new();
    if wanted.is_empty() {
        return Ok(out);
    }
    let mut loaded = Vec::new();
    let schema = published::site_schema(&state.pool, site_id).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    for shape in schema {
        if let Some(keys) = wanted.get(&shape.collection.slug) {
            let items = published::all_items(&mut conn, &shape.collection.id).await?;
            loaded.push((shape, keys, items));
        }
    }
    drop(conn);
    for (shape, keys, items) in loaded {
        let shown = shape.fields.iter().filter(|f| keys.contains(&f.key));
        let shown: Vec<_> = shown.cloned().collect();
        let mut ids = Vec::new();
        super::image_field_values(&shown, &items, &mut ids);
        let media = MediaFiles::load(&state.pool, &state.media_dir, &[], &ids).await?;
        let collections = [super::collection(&shape, &items, false, &media)];
        let resolver = Resolver::new(&collections, "");
        let slug = &shape.collection.slug;
        let most = ListConfig {
            limit: Some(MAX_LIST_ITEMS),
            ..ListConfig::default()
        };
        let items = resolver.list(slug, &most, None).into_iter().map(|item| {
            let shown = item.data.iter().filter(|(key, _)| keys.contains(*key));
            shown.map(|(k, v)| (k.clone(), field_json(v))).collect()
        });
        let list = List {
            name: shape.collection.name.clone(),
            items: items.collect(),
        };
        out.insert(slug.clone(), list);
    }
    Ok(out)
}

fn field_json(value: &FieldValue) -> Value {
    match value {
        FieldValue::Image(img) => json!({ "src": img.src, "alt": img.alt }),
        FieldValue::RichText(html) => json!({ "html": sanitize_rich_text(html) }),
        FieldValue::Text(s) | FieldValue::Ref(s) => Value::String(s.clone()),
        other => json!({ "text": other.display() }),
    }
}

fn regions(blocks: &[Value], region: &'static str) -> Result<Vec<Region>, ApiError> {
    blocks
        .iter()
        .map(|block| {
            let node: Node =
                serde_json::from_value(block.clone()).map_err(|_| ApiError::internal())?;
            let mut extras = NodeExtras::new();
            collect_props(&node, &mut extras);
            Ok(Region {
                region: if node.id == "site-nav" { "nav" } else { region },
                content: Content::Node(Box::new(convert(&to_content_tree(&node), &extras))),
            })
        })
        .collect()
}

fn collect_props(node: &Node, out: &mut NodeExtras) {
    let props = node.props.iter().map(|(k, v)| (k.clone(), v.clone()));
    out.insert(node.id.clone(), props.collect());
    for child in &node.children {
        collect_props(child, out);
    }
}
