//! Versioned site presentation. Library copies stay private until explicitly placed.
use crate::auth::AuthUser;
use crate::http::{
    wire::{Fail, Res, Wire, WireBody},
    ApiError, AppState,
};
use axum::{
    extract::{Path, State},
    routing::{get, post},
    Extension, Json, Router,
};
use gesso_core::changes::{apply_mut, looks_like_href, Node, Op};
use gesso_core::roles::Role;
use gesso_render::{
    check_head_html, sanitize_favicon, sanitize_head_html, sanitize_webfont_family,
    sanitize_webfont_href, webfont_host, AnalyticsProvider, AnalyticsTag, RemovedTag,
    MAX_ANALYTICS_TAGS, MAX_HEAD_HTML,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::SqlitePool;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site_id}/appearance", get(read).put(save))
        .route(
            "/sites/{site_id}/appearance/webfont",
            post(store_webfont_again),
        )
        .route(
            "/sites/{site_id}/analytics/providers",
            get(read_analytics).put(save_analytics),
        )
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Appearance {
    revision: u32,
    components: Vec<Component>,
    links: Vec<Link>,
    theme: Option<Theme>,
    /// Legacy appearance plugins. Accepted on read/write, migrated into
    /// `site_extensions` once, then stripped from the stored document.
    #[serde(default, skip_serializing)]
    plugins: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    favicon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    head_html: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    webfont_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    webfont_family: Option<String>,
    /// How the web font reaches visitors. Set by the server; ignored on write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    webfont: Option<Webfont>,
    /// Providers from the Analytics page. Owner only; absent keeps them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    analytics: Option<Vec<AnalyticsTag>>,
    /// Head tags the last save left out. In replies only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    removed: Vec<RemovedTag>,
}

/// Where the web font's files come from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Webfont {
    /// Stylesheet hash when the site serves the font itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    css: Option<String>,
    #[serde(default)]
    files: usize,
    #[serde(default)]
    bytes: usize,
    /// Why visitors still load it from the font service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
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
            | "embed"
    ) && n.children.iter().all(valid_node)
}
impl Appearance {
    fn valid(&self) -> bool {
        if self.plugins.len() > 16 || self.components.len() > 20 || self.links.len() > 40 {
            return false;
        }
        if let Some(icon) = self.favicon.as_deref().filter(|s| !s.is_empty()) {
            if sanitize_favicon(icon).is_none() {
                return false;
            }
        }
        if let Some(html) = self.head_html.as_deref() {
            if html.len() > MAX_HEAD_HTML || sanitize_head_html(html).is_none() {
                return false;
            }
        }
        if let Some(family) = self.webfont_family.as_deref().filter(|s| !s.is_empty()) {
            if sanitize_webfont_family(family).is_none() {
                return false;
            }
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

    pub fn favicon(&self) -> Option<String> {
        self.favicon
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(sanitize_favicon)
    }

    pub fn webfont_href(&self) -> Option<String> {
        self.webfont_url
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(sanitize_webfont_href)
    }

    pub fn webfont_family(&self) -> Option<String> {
        self.webfont_family
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(sanitize_webfont_family)
    }

    /// Hash of the stored stylesheet when the site serves its font itself.
    pub fn hosted_font(&self) -> Option<&str> {
        self.webfont_href()?;
        self.webfont.as_ref()?.css.as_deref()
    }

    pub fn analytics(&self) -> Vec<AnalyticsTag> {
        self.analytics.clone().unwrap_or_default()
    }

    pub fn head_html(&self) -> Option<String> {
        self.head_html
            .as_deref()
            .and_then(sanitize_head_html)
            .filter(|s| !s.is_empty())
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
        let family = self.webfont_family();
        if self.theme.is_none() && family.is_none() && globals.0.is_empty() && globals.1.is_empty()
        {
            return;
        }
        let mut root =
            gesso_render::RenderNode::new("site-root", gesso_render::RenderNodeKind::Container);
        if let Some(t) = &self.theme {
            let font = family.clone().unwrap_or_else(|| {
                match t.font.as_str() {
                    "serif" => "serif",
                    "mono" => "monospace",
                    _ => "system-ui",
                }
                .into()
            });
            root.style.props.extend([
                ("font-family".into(), font),
                ("color".into(), t.ink.clone()),
                ("background-color".into(), t.paper.clone()),
                ("padding".into(), format!("{}px", t.spacing)),
            ]);
        } else if let Some(font) = family {
            root.style.props.insert("font-family".into(), font);
        }
        let block = |v: &Value| crate::render::node(v, media, 0, &mut 4096);
        root.children.extend(globals.0.iter().filter_map(block));
        std::mem::swap(&mut page.tree, &mut root);
        page.tree.children.push(root);
        page.tree
            .children
            .extend(globals.1.iter().filter_map(block));
    }
}

async fn migrate_legacy_plugins(
    pool: &SqlitePool,
    site_id: &str,
    plugins: &[String],
) -> Result<(), gesso_db::DbError> {
    for plugin in plugins {
        let (extension_id, config): (&str, Map<String, Value>) = match plugin.as_str() {
            "reading-time" => (
                "reading-time",
                json!({ "wordsPerMinute": 200 })
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
            ),
            "home-link" => (
                "home-link",
                json!({ "label": "Back to home", "href": "/" })
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
            ),
            _ => continue,
        };
        let now = gesso_db::now_ms();
        let config_json = serde_json::to_string(&config)?;
        sqlx::query(
            "INSERT INTO site_extensions (site_id, extension_id, enabled, config_json, updated_at)
             VALUES (?, ?, 1, ?, ?)
             ON CONFLICT(site_id, extension_id) DO NOTHING",
        )
        .bind(site_id)
        .bind(extension_id)
        .bind(config_json)
        .bind(now)
        .execute(pool)
        .await?;
    }
    Ok(())
}

pub async fn load(pool: &SqlitePool, id: &str) -> Result<Appearance, gesso_db::DbError> {
    let doc: Option<String> =
        sqlx::query_scalar("SELECT document FROM site_appearance WHERE site_id=?")
            .bind(id)
            .fetch_optional(pool)
            .await?;
    let mut appearance: Appearance = doc
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .unwrap_or_default();
    if !appearance.plugins.is_empty() {
        migrate_legacy_plugins(pool, id, &appearance.plugins).await?;
        appearance.plugins.clear();
        let body = serde_json::to_string(&appearance)?;
        sqlx::query("UPDATE site_appearance SET document=? WHERE site_id=?")
            .bind(body)
            .bind(id)
            .execute(pool)
            .await?;
    }
    Ok(appearance)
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
    user: Option<Extension<AuthUser>>,
    Wire(mut doc): Wire<Appearance>,
) -> Res<Json<Appearance>> {
    gesso_db::sites::get(&s.pool, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let previous = load(&s.pool, &id).await?;
    let owner = user
        .as_ref()
        .is_some_and(|Extension(u)| u.0.role == Role::Owner);
    let removed = apply_head_html(&mut doc, &previous, owner)?;
    apply_analytics(&mut doc, &previous, owner)?;
    doc.favicon = doc
        .favicon
        .take()
        .filter(|s| !s.is_empty())
        .and_then(|s| sanitize_favicon(&s));
    apply_webfont(&s, &mut doc, &previous).await?;
    if !doc.plugins.is_empty() {
        migrate_legacy_plugins(&s.pool, &id, &doc.plugins).await?;
        doc.plugins.clear();
    }
    doc.removed.clear();
    store(&s.pool, &id, &mut doc).await?;
    crate::publish::export_and_deploy(&s).await;
    doc.removed = removed;
    Ok(Json(doc))
}

/// Write `doc` over the revision it was read at, and move it to the next.
async fn store(pool: &SqlitePool, id: &str, doc: &mut Appearance) -> Res<()> {
    let previous = doc.revision;
    doc.revision = previous.checked_add(1).ok_or_else(ApiError::internal)?;
    let body = serde_json::to_string(doc).map_err(|_| ApiError::internal())?;
    let result = if previous == 0 {
        sqlx::query("INSERT INTO site_appearance(site_id,revision,document) VALUES(?,1,?) ON CONFLICT(site_id) DO NOTHING")
            .bind(id)
            .bind(body)
            .execute(pool)
            .await
    } else {
        sqlx::query("UPDATE site_appearance SET revision=revision+1,document=? WHERE site_id=? AND revision=?")
            .bind(body)
            .bind(id)
            .bind(previous)
            .execute(pool)
            .await
    }
    .map_err(gesso_db::DbError::from)?;
    if result.rows_affected() != 1 {
        return Err(ApiError::conflict("Reload to see newer site changes.").into());
    }
    Ok(())
}

/// Returns the tags that were left out.
fn apply_head_html(
    doc: &mut Appearance,
    previous: &Appearance,
    owner: bool,
) -> Res<Vec<RemovedTag>> {
    if doc.head_html.is_none() {
        doc.head_html = previous.head_html.clone();
    } else if !owner {
        if doc.head_html != previous.head_html {
            return Err(ApiError::forbidden("only the owner can edit custom head HTML").into());
        }
    } else if let Some(head) = doc.head_html.take().and_then(|raw| check_head_html(&raw)) {
        doc.head_html = Some(head.html).filter(|s| !s.is_empty());
        return Ok(head.removed);
    }
    Ok(Vec::new())
}

fn apply_analytics(doc: &mut Appearance, previous: &Appearance, owner: bool) -> Res<()> {
    let Some(tags) = doc.analytics.take() else {
        doc.analytics = previous.analytics.clone();
        return Ok(());
    };
    let tags = checked_tags(&tags)?;
    if !owner && tags != previous.analytics() {
        return Err(ApiError::forbidden("only the owner can change analytics").into());
    }
    doc.analytics = Some(tags).filter(|t| !t.is_empty());
    Ok(())
}

fn checked_tags(tags: &[AnalyticsTag]) -> Res<Vec<AnalyticsTag>> {
    if tags.len() > MAX_ANALYTICS_TAGS {
        return Err(Fail::field(
            "tags",
            "A site can have at most 8 analytics tags.",
        ));
    }
    let mut out: Vec<AnalyticsTag> = Vec::with_capacity(tags.len());
    for (i, tag) in tags.iter().enumerate() {
        let tag = tag
            .normalize()
            .map_err(|message| Fail::field(format!("tags.{i}"), message))?;
        if !out.contains(&tag) {
            out.push(tag);
        }
    }
    Ok(out)
}

/// Check the font settings, and store the files when the address is new.
async fn apply_webfont(s: &AppState, doc: &mut Appearance, previous: &Appearance) -> Res<()> {
    let family = doc.webfont_family.take().filter(|f| !f.trim().is_empty());
    doc.webfont_family = family.and_then(|f| sanitize_webfont_family(&quote_families(&f)));
    doc.webfont = None;
    let Some(raw) = doc.webfont_url.take().filter(|url| !url.trim().is_empty()) else {
        return Ok(());
    };
    let Some(url) = sanitize_webfont_href(&raw) else {
        // A saved address from before the list existed must not block
        // unrelated changes, so it is dropped instead of refused.
        if previous.webfont_url.as_deref() == Some(raw.as_str()) {
            return Ok(());
        }
        return Err(Fail::field("webfont_url", UNSUPPORTED_FONT));
    };
    let same = previous.webfont_url.as_deref() == Some(url.as_str());
    doc.webfont_url = Some(url);
    match &previous.webfont {
        Some(kept) if same => doc.webfont = Some(kept.clone()),
        _ => fetch_webfont(s, doc).await,
    }
    Ok(())
}

const UNSUPPORTED_FONT: &str = "Paste the https:// stylesheet address from Google Fonts, Bunny Fonts, Fontshare or Adobe Fonts.";

/// Store the font's files, or note why the page links to the service.
async fn fetch_webfont(s: &AppState, doc: &mut Appearance) {
    let Some(url) = doc.webfont_href() else {
        return;
    };
    let stored = crate::site::store_font(
        &url,
        &s.media_dir,
        s.config.webfont_test_base_url.as_deref(),
    )
    .await;
    let name = match &stored {
        Ok(font) => Some(font.family.clone()),
        Err(_) => crate::site::family_in_address(&url),
    };
    if doc.webfont_family.is_none() {
        doc.webfont_family = name.and_then(|name| {
            let generic = if name.ends_with("Mono") || name.ends_with("Code") {
                "monospace"
            } else if name.contains("Serif") && !name.contains("Sans") {
                "serif"
            } else {
                "sans-serif"
            };
            sanitize_webfont_family(&format!("\"{name}\", {generic}"))
        });
    }
    doc.webfont = Some(match stored {
        Ok(font) => Webfont {
            css: Some(font.css),
            files: font.files,
            bytes: font.bytes,
            reason: None,
        },
        Err(reason) => {
            let host = webfont_host(&url).map_or("", |h| h.host);
            tracing::warn!(host, reason, "web font is linked, not stored");
            Webfont {
                reason: Some(reason),
                ..Webfont::default()
            }
        }
    });
}

/// `Source Serif 4, serif` is not valid CSS without quotes: a bare name may
/// not have a word that starts with a digit. Quote every name with a space.
fn quote_families(list: &str) -> String {
    list.split(',')
        .map(str::trim)
        .map(|name| {
            if name.contains(' ') && !name.contains(['"', '\'']) {
                format!("\"{name}\"")
            } else {
                name.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Fetch the saved font again, after the service or the network was down.
async fn store_webfont_again(
    State(s): State<AppState>,
    Path(id): Path<String>,
) -> Res<Json<Appearance>> {
    let mut doc = load_site(&s, &id).await?;
    if doc.webfont_href().is_none() {
        return Err(ApiError::bad_request("This site has no web font.").into());
    }
    fetch_webfont(&s, &mut doc).await;
    store(&s.pool, &id, &mut doc).await?;
    crate::publish::export_and_deploy(&s).await;
    Ok(Json(doc))
}

async fn load_site(s: &AppState, id: &str) -> Res<Appearance> {
    gesso_db::sites::get(&s.pool, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(load(&s.pool, id).await?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Analytics {
    tags: Vec<AnalyticsTag>,
}

impl WireBody for Analytics {
    const MAX_BYTES: usize = 16 * 1024;
    fn validate(&self) -> Res<()> {
        checked_tags(&self.tags).map(|_| ())
    }
}

fn analytics_json(doc: &Appearance) -> Value {
    let providers: Vec<Value> = AnalyticsProvider::ALL
        .iter()
        .map(|p| json!({ "id": p, "label": p.label() }))
        .collect();
    json!({ "tags": doc.analytics(), "providers": providers })
}

async fn read_analytics(State(s): State<AppState>, Path(id): Path<String>) -> Res<Json<Value>> {
    Ok(Json(analytics_json(&load_site(&s, &id).await?)))
}

async fn save_analytics(
    State(s): State<AppState>,
    Path(id): Path<String>,
    user: Option<Extension<AuthUser>>,
    Wire(body): Wire<Analytics>,
) -> Res<Json<Value>> {
    if !user.is_some_and(|Extension(u)| u.0.role == Role::Owner) {
        return Err(ApiError::forbidden("only the owner can change analytics").into());
    }
    let mut doc = load_site(&s, &id).await?;
    doc.analytics = Some(checked_tags(&body.tags)?).filter(|t| !t.is_empty());
    store(&s.pool, &id, &mut doc).await?;
    let mut reply = analytics_json(&doc);
    reply["staticExport"] = crate::publish::export_and_deploy(&s).await.into();
    Ok(Json(reply))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gesso_core::content::{new_id, Site};
    use serde_json::json;

    const HEAD: &str = r#"<meta name="google-site-verification" content="abc">"#;

    async fn site(pool: &SqlitePool) -> String {
        gesso_db::sites::create(
            pool,
            Site {
                id: new_id(),
                name: "Acme".into(),
                domain: "acme.test".into(),
                settings: Default::default(),
                created_at: 0,
            },
        )
        .await
        .unwrap()
        .id
    }

    #[test]
    fn owner_empty_string_clears_saved_head_html() {
        let previous = Appearance {
            head_html: Some(HEAD.into()),
            ..Appearance::default()
        };
        let mut doc = Appearance {
            head_html: Some(String::new()),
            ..Appearance::default()
        };
        assert!(apply_head_html(&mut doc, &previous, true).is_ok());
        assert!(doc.head_html.is_none());
    }

    #[test]
    fn missing_head_html_keeps_the_previous_value() {
        let previous = Appearance {
            head_html: Some(HEAD.into()),
            ..Appearance::default()
        };
        let mut doc = Appearance::default();
        assert!(apply_head_html(&mut doc, &previous, true).is_ok());
        assert_eq!(doc.head_html.as_deref(), Some(HEAD));
    }

    #[tokio::test]
    async fn disabling_a_migrated_extension_survives_reload() {
        let pool = crate::http::test_pool().await;
        let site_id = site(&pool).await;
        let doc = json!({
            "revision": 1,
            "plugins": ["reading-time", "home-link"],
            "components": [],
            "links": []
        });
        sqlx::query("INSERT INTO site_appearance(site_id,revision,document) VALUES(?,1,?)")
            .bind(&site_id)
            .bind(doc.to_string())
            .execute(&pool)
            .await
            .unwrap();

        load(&pool, &site_id).await.unwrap();
        let reading = gesso_db::extensions::get(&pool, &site_id, "reading-time")
            .await
            .unwrap()
            .unwrap();
        assert!(reading.enabled);
        gesso_db::extensions::set_enabled(&pool, &site_id, "reading-time", false)
            .await
            .unwrap();

        load(&pool, &site_id).await.unwrap();
        let reading = gesso_db::extensions::get(&pool, &site_id, "reading-time")
            .await
            .unwrap()
            .unwrap();
        assert!(
            !reading.enabled,
            "a later load must not turn a disabled migrated extension back on"
        );
        let home = gesso_db::extensions::get(&pool, &site_id, "home-link")
            .await
            .unwrap()
            .unwrap();
        assert!(home.enabled);
        let stored: String =
            sqlx::query_scalar("SELECT document FROM site_appearance WHERE site_id=?")
                .bind(&site_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(
            !stored.contains("plugins"),
            "legacy plugins must be stripped from the stored document: {stored}"
        );
    }
}
