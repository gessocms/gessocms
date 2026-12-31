//! `GET /api/editor/pages/{id}/canvas`: what a published page shows besides its
//! own tree, for the editor canvas.
//!
//! The canvas draws the draft itself. Everything around it (theme, web font,
//! header, menu, footer, extension output) comes from here, resolved by the
//! same code that publishes. What the nodes of the page show from the items of
//! collections comes from [`super::bound`].

use crate::appearance::Appearance;
use crate::auth::Part;
use crate::http::wire::Res;
use crate::http::{ApiError, AppState, Turn};
use crate::import::{convert, EditorNode};
use crate::publish::voices::Voices;
use axum::extract::{Path, State};
use axum::routing::get;
use axum::{Json, Router};
use gesso_core::changes::{to_content_tree, Node, NodeExtras};
use gesso_core::content::{validate_id, Page};
use gesso_core::reach::Reach;
use gesso_db::published::PublishedPage;
use gesso_db::{parts, translations, DbError};
use gesso_render::{
    draw_shell, page_extras, Alternate, RenderNode, RenderNodeKind, RenderPage, RenderSite,
    SiteShell, View,
};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

pub(crate) fn router() -> Router<AppState> {
    Router::new().route("/pages/{id}/canvas", get(read))
}

/// Something around the page: a block of the site, or the header or footer
/// that Gesso draws, as the HTML it publishes.
#[derive(Serialize)]
struct Region {
    /// `header` and `footer` are shared components. `nav`, `site-header` and
    /// `site-footer` are edited in Navigation.
    region: &'static str,
    #[serde(flatten)]
    content: Content,
    /// Node id → what it shows from a collection, as in [`super::bound`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    nodes: BTreeMap<String, View>,
    /// Node id → its HTML, as in [`super::bound`].
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    drawn: super::bound::Drawn,
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum Content {
    Node(Box<EditorNode>),
    Html(String),
}

#[derive(Serialize)]
struct Extras {
    css: String,
    parts: String,
    start: String,
    #[serde(rename = "afterHeading")]
    after_heading: String,
    end: String,
}

#[derive(Serialize)]
pub(crate) struct Canvas {
    #[serde(rename = "siteId")]
    site_id: String,
    /// The language of the page, when it is not the main one of the site.
    #[serde(skip_serializing_if = "Option::is_none")]
    lang: Option<String>,
    /// It is read in the other direction than its design was made for.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    mirrored: bool,
    /// Styles of the element around the page, or `null` when there is none.
    root: Option<BTreeMap<String, String>>,
    webfont: Option<String>,
    before: Vec<Region>,
    after: Vec<Region>,
    /// Theme colours and plugin output.
    extras: Extras,
}

async fn read(
    State(state): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Path(id): Path<String>,
) -> Res<Json<Canvas>> {
    let page = page(&state, &id).await?;
    let appearance = crate::appearance::load(&state.pool, &page.site_id).await?;
    Ok(Json(around(&state, &reach, &page, &appearance).await?))
}

/// The same with a look that is not stored, for a page of `site`.
pub(crate) async fn with_look(
    state: &AppState,
    site: &str,
    id: &str,
    look: &Appearance,
) -> Res<Canvas> {
    let page = page(state, id).await?;
    if page.site_id != site {
        return Err(ApiError::not_found().into());
    }
    around(state, &Reach::Everywhere, &page, look).await
}

async fn page(state: &AppState, id: &str) -> Res<Page> {
    validate_id(id).map_err(|_| ApiError::bad_request("invalid id"))?;
    let page = gesso_db::pages::get(&state.pool, id).await?;
    Ok(page.ok_or_else(ApiError::not_found)?)
}

async fn around(
    state: &AppState,
    reach: &Reach,
    page: &Page,
    appearance: &Appearance,
) -> Res<Canvas> {
    let mut draft = as_published(page)?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    parts::place_one(&mut conn, &mut draft, parts::Version::Draft).await?;
    let path = translations::place_of(&mut conn, &page.site_id, &page.id, &page.slug).await?;
    drop(conn);
    let runtime = crate::extensions::runtime_for_site(&state.pool, &draft.site_id).await?;
    let (site, globals, alternates) = spoken(state, appearance, page, &path).await?;
    let shell = &site.shell;
    let mut whole = super::page(&draft, &super::NoMedia);
    appearance.decorate(&mut whole, &globals, shell, &super::NoMedia);
    let drawn = draw_shell(&site, &page.slug, &alternates, &runtime);
    let extras = page_extras(&whole, &site.lang, &runtime);
    let mut before = regions(&globals.0, "header")?;
    let mut after = regions(&globals.1, "footer")?;
    let trees: Vec<&Value> = globals.0.iter().chain(&globals.1).collect();
    if trees.iter().any(|tree| asks(tree)) {
        let shown = super::bound::around(state, &page.site_id, &path, reach, &trees).await?;
        for (region, (nodes, drawn)) in before.iter_mut().chain(&mut after).zip(shown) {
            region.nodes = nodes;
            region.drawn = drawn;
        }
    }
    let html = |region, html: String| {
        (!html.is_empty()).then_some(Region {
            region,
            content: Content::Html(html),
            nodes: BTreeMap::new(),
            drawn: BTreeMap::new(),
        })
    };
    before.extend(html("site-header", drawn.header));
    after.extend(html("site-footer", drawn.footer));
    let has_shell = !before.is_empty() || !after.is_empty();
    // The tools around the page keep their direction.
    let turn = match gesso_core::languages::is_rtl(&site.lang) {
        true => "#page{direction:rtl}",
        false => "",
    };
    Ok(Canvas {
        site_id: page.site_id.clone(),
        lang: (!site.folder.is_empty()).then(|| site.lang.clone()),
        mirrored: site.mirrored,
        root: appearance
            .root_style()
            .or_else(|| has_shell.then(BTreeMap::new)),
        webfont: webfont(state, appearance).await,
        before,
        after,
        extras: Extras {
            css: drawn.css + &extras.css + turn,
            parts: drawn.parts,
            start: extras.start,
            after_heading: extras.after_heading,
            end: extras.end,
        },
    })
}

/// Blocks before and after a page.
type Globals = (Vec<Value>, Vec<Value>);

/// The site as it is around the page at `path`, in its language, with the parts
/// before and after it, and where else the page is. The menu here is complete:
/// what is still a draft is left out on the site.
async fn spoken(
    state: &AppState,
    appearance: &Appearance,
    page: &Page,
    path: &str,
) -> Result<(RenderSite, Globals, Vec<Alternate>), ApiError> {
    let (site, voices) = dressed(state, &page.site_id, appearance, path, Some(&page.id)).await?;
    let globals = voices.at(path).map(|voice| voice.globals.clone());
    let same = voices.alternates(&page.id, &page.slug);
    let site = voices.render(path, &site).clone();
    Ok((site, globals.unwrap_or_else(|| appearance.globals()), same))
}

async fn dressed(
    state: &AppState,
    site_id: &str,
    appearance: &Appearance,
    path: &str,
    id: Option<&str>,
) -> Result<(RenderSite, Voices), ApiError> {
    let shell = appearance.shell(&HashSet::new());
    let (mut site, found) = with_shell(state, site_id, shell).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    // The menu, and where else the page is. Nobody asks here for more.
    let version = parts::Version::Draft;
    let mut voices = Voices::near(&mut conn, &found, appearance, version, Some(path)).await?;
    voices.learn(&mut conn, appearance.addresses(), id).await?;
    if voices.several() {
        let mut homes = HashSet::new();
        for language in voices.listed(&|_| true) {
            let page = gesso_db::drafts::at(&mut conn, site_id, &language.folder).await?;
            homes.extend(page.map(|_| language.folder));
        }
        site.languages = voices.listed(&|folder| homes.contains(folder));
    }
    let (offline, led) = (HashSet::new(), HashMap::new());
    voices.dress(&site, appearance, (&offline, &led), &|_| Vec::new());
    Ok((site, voices))
}

/// The name, the menu and the look of a site, for blocks of the page at `path`.
pub(super) async fn site_of(
    state: &AppState,
    site_id: &str,
    path: &str,
) -> Result<RenderSite, ApiError> {
    let appearance = crate::appearance::load(&state.pool, site_id).await?;
    let (site, voices) = dressed(state, site_id, &appearance, path, None).await?;
    Ok(voices.render(path, &site).clone())
}

async fn with_shell(
    state: &AppState,
    site_id: &str,
    shell: SiteShell,
) -> Result<(RenderSite, gesso_core::content::Site), ApiError> {
    let found = gesso_db::sites::get(&state.pool, site_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let default_url = state.config.site_url.as_deref();
    let site = RenderSite {
        base_url: crate::publish::public_url(&found, None, default_url),
        lang: crate::publish::language(&found),
        name: found.name.clone(),
        shell,
        ..RenderSite::single(RenderPage::new(
            "",
            "",
            "",
            RenderNode::new("", RenderNodeKind::Unknown),
        ))
    };
    Ok((site, found))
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

/// Whether something in `tree` comes from [`super::bound`].
fn asks(tree: &Value) -> bool {
    let mut found = false;
    super::walk(tree, 0, &mut |n| {
        found |= super::list_binding(n)
            .or_else(|| super::binding(n))
            .is_some()
            || super::bound::is_drawn(super::kind_of(n));
    });
    found
}

fn regions(blocks: &[Value], region: &'static str) -> Result<Vec<Region>, ApiError> {
    blocks
        .iter()
        .map(|block| {
            let node = editor_block(block)?;
            Ok(Region {
                region: if node.id == "site-nav" { "nav" } else { region },
                content: Content::Node(Box::new(node)),
                nodes: BTreeMap::new(),
                drawn: BTreeMap::new(),
            })
        })
        .collect()
}

/// A stored block has its words in `text`, one of a change in `content`.
fn words_as_content(block: &mut Value) {
    let Some(block) = block.as_object_mut() else {
        return;
    };
    if let Some(words) = block.remove("text").filter(Value::is_string) {
        block.entry("content").or_insert(words);
    }
    let children = block.get_mut("children").and_then(Value::as_array_mut);
    children.into_iter().flatten().for_each(words_as_content);
}

/// A block with its properties in place, as the editor reads it.
fn editor_block(block: &Value) -> Result<EditorNode, ApiError> {
    let mut block = block.clone();
    words_as_content(&mut block);
    let node: Node = serde_json::from_value(block).map_err(|_| ApiError::internal())?;
    let mut extras = NodeExtras::new();
    collect_props(&node, &mut extras);
    Ok(convert(&to_content_tree(&node), &extras))
}

pub(crate) fn editor_blocks(blocks: &[Value]) -> Result<Vec<EditorNode>, ApiError> {
    blocks.iter().map(editor_block).collect()
}

fn collect_props(node: &Node, out: &mut NodeExtras) {
    let props = node.props.iter().map(|(k, v)| (k.clone(), v.clone()));
    out.insert(node.id.clone(), props.collect());
    for child in &node.children {
        collect_props(child, out);
    }
}
