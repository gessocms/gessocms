//! Versioned site presentation. Library copies stay private until explicitly placed.
use crate::http::{
    wire::{Res, Wire, WireBody},
    ApiError, AppState,
};
use axum::{
    extract::{Path, State},
    routing::get,
    Json, Router,
};
use gesso_core::changes::{apply_mut, looks_like_href, Node, Op};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqlitePool;

pub fn router() -> Router<AppState> {
    Router::new().route("/sites/{site_id}/appearance", get(read).put(save))
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Appearance {
    revision: u32,
    components: Vec<Component>,
    links: Vec<Link>,
    theme: Option<Theme>,
    #[serde(default)]
    plugins: Vec<Plugin>,
}
#[derive(Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
enum Plugin {
    HomeLink,
    ReadingTime,
}

fn word_count(node: &gesso_render::RenderNode) -> usize {
    node.text
        .as_deref()
        .unwrap_or_default()
        .split_whitespace()
        .count()
        + node.children.iter().map(word_count).sum::<usize>()
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Component {
    name: String,
    node: Node,
    placement: String,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Link {
    label: String,
    href: String,
    depth: u8,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Theme {
    font: String,
    ink: String,
    paper: String,
    spacing: u8,
}
impl WireBody for Appearance {
    const MAX_BYTES: usize = 256 * 1024;
    fn validate(&self) -> Res<()> {
        if self.valid() {
            Ok(())
        } else {
            Err(ApiError::bad_request("Invalid component, link or theme.").into())
        }
    }
}

fn label(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= 60 && !s.chars().any(char::is_control)
}
fn color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}
fn valid_node(n: &Node) -> bool {
    matches!(
        n.kind.as_str(),
        "section"
            | "container"
            | "heading"
            | "text"
            | "button"
            | "link"
            | "image"
            | "collection-list"
    ) && n.children.iter().all(valid_node)
}
impl Appearance {
    fn valid(&self) -> bool {
        if self.plugins.len() > 2 || self.components.len() > 20 || self.links.len() > 40 {
            return false;
        }
        for c in &self.components {
            if !label(&c.name)
                || !matches!(c.placement.as_str(), "library" | "header" | "footer")
                || !valid_node(&c.node)
            {
                return false;
            }
            let mut root = Node {
                id: "component-root".into(),
                kind: "page".into(),
                props: Default::default(),
                style: Default::default(),
                content: None,
                children: vec![],
            };
            if apply_mut(
                &mut root,
                &[Op::Insert {
                    parent: "component-root".into(),
                    index: 0,
                    node: c.node.clone(),
                }],
            )
            .is_err()
            {
                return false;
            }
        }
        self.links.iter().enumerate().all(|(i, l)| {
            label(&l.label)
                && l.depth <= 1
                && (i > 0 || l.depth == 0)
                && l.href.len() <= 2048
                && looks_like_href(&l.href)
                && (l.href.starts_with('/')
                    || (l.href.starts_with("https://") && url::Url::parse(&l.href).is_ok()))
        }) && self.theme.as_ref().is_none_or(|t| {
            matches!(t.font.as_str(), "system" | "serif" | "mono")
                && color(&t.ink)
                && color(&t.paper)
                && t.spacing <= 96
        })
    }

    // Use the same rendering, URL and CSS policies as the page body.
    pub fn globals(&self) -> (Vec<Value>, Vec<Value>) {
        let mut before = Vec::new();
        let mut after = Vec::new();
        for c in &self.components {
            match c.placement.as_str() {
                "header" => before.push(json!(c.node)),
                "footer" => after.push(json!(c.node)),
                _ => {}
            }
        }
        if !self.links.is_empty() {
            let mut groups: Vec<Value> = vec![];
            for (i, l) in self.links.iter().enumerate() {
                let link = json!({"id":format!("nav-link-{i}"),"kind":"link","props":{"text":l.label,"href":l.href},"children":[]});
                if l.depth == 0 {
                    groups.push(json!({"id":format!("nav-group-{i}"),"kind":"container","style":{"display":"flex","flex-direction":"column","gap":"8px"},"children":[link]}));
                } else if let Some(children) =
                    groups.last_mut().and_then(|v| v["children"].as_array_mut())
                {
                    children.push(link)
                }
            }
            before.push(json!({"id":"site-nav","kind":"container","style":{"display":"flex","flex-wrap":"wrap","gap":"24px","padding":"16px"},"children":groups}));
        }
        (before, after)
    }

    pub fn decorate(
        &self,
        page: &mut gesso_render::RenderPage,
        globals: &(Vec<Value>, Vec<Value>),
        media: &dyn crate::render::MediaSource,
    ) {
        if self.plugins.is_empty()
            && self.theme.is_none()
            && globals.0.is_empty()
            && globals.1.is_empty()
        {
            return;
        }
        let mut root =
            gesso_render::RenderNode::new("site-root", gesso_render::RenderNodeKind::Container);
        if let Some(t) = &self.theme {
            let font = match t.font.as_str() {
                "serif" => "serif",
                "mono" => "monospace",
                _ => "system-ui",
            };
            root.style.props.extend([
                ("font-family".into(), font.into()),
                ("color".into(), t.ink.clone()),
                ("background-color".into(), t.paper.clone()),
                ("padding".into(), format!("{}px", t.spacing)),
            ]);
        }
        let block = |v: &Value| crate::render::node(v, media, 0, &mut 4096);
        root.children.extend(globals.0.iter().filter_map(block));
        use gesso_render::{RenderNode, RenderNodeKind};
        if self.plugins.contains(&Plugin::ReadingTime) {
            let minutes = word_count(&page.tree).div_ceil(200);
            if minutes > 0 {
                root.children.push(
                    RenderNode::new("reading-time", RenderNodeKind::Text)
                        .with_text(format!("{minutes} min read")),
                );
            }
        }
        std::mem::swap(&mut page.tree, &mut root);
        page.tree.children.push(root);
        if self.plugins.contains(&Plugin::HomeLink)
            && !matches!(page.slug.as_str(), "" | "/" | "index")
        {
            page.tree.children.push(
                RenderNode::new("home-link", RenderNodeKind::Link)
                    .with_href("/")
                    .with_text("Back to home"),
            );
        }
        page.tree
            .children
            .extend(globals.1.iter().filter_map(block));
    }
}

pub async fn load(pool: &SqlitePool, id: &str) -> Result<Appearance, gesso_db::DbError> {
    let doc: Option<String> =
        sqlx::query_scalar("SELECT document FROM site_appearance WHERE site_id=?")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    Ok(doc
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .unwrap_or_default())
}
async fn read(State(s): State<AppState>, Path(id): Path<String>) -> Res<Json<Appearance>> {
    gesso_db::sites::get(&s.pool, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(Json(load(&s.pool, &id).await?))
}
async fn save(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Wire(mut doc): Wire<Appearance>,
) -> Res<Json<Appearance>> {
    gesso_db::sites::get(&s.pool, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let previous = doc.revision;
    doc.revision = previous.checked_add(1).ok_or_else(ApiError::internal)?;
    let body = serde_json::to_string(&doc).map_err(|_| ApiError::internal())?;
    let result=if previous==0{
        sqlx::query("INSERT INTO site_appearance(site_id,revision,document) VALUES(?,1,?) ON CONFLICT(site_id) DO NOTHING").bind(id).bind(body).execute(&s.pool).await
    }else{
        sqlx::query("UPDATE site_appearance SET revision=revision+1,document=? WHERE site_id=? AND revision=?").bind(body).bind(id).bind(previous).execute(&s.pool).await
    }.map_err(gesso_db::DbError::from)?;
    if result.rows_affected() != 1 {
        return Err(ApiError::conflict("Reload to see newer site changes.").into());
    }
    crate::publish::export_and_deploy(&s).await;
    Ok(Json(doc))
}
