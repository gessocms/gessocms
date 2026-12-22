//! Pages with a font or colours of their own hide the theme. These routes list
//! them and, when asked, make them follow it.

use super::{load_in, load_site, Theme};
use crate::auth::AuthUser;
use crate::http::{
    wire::{Fail, Res, Wire, WireBody},
    ApiError, AppState, ClientIp,
};
use axum::{
    extract::{Path, State},
    routing::get,
    Extension, Json, Router,
};
use gesso_core::content::{validate_id, Node, Page, Target};
use gesso_core::roles::Permission;
use gesso_db::revisions::Author;
use gesso_db::versions::{self, NewNamed};
use gesso_db::{pages, DbError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub fn router() -> Router<AppState> {
    Router::new().route(
        "/sites/{site_id}/appearance/overrides",
        get(read).post(follow_theme),
    )
}

/// Saved versions of the pages carry this name, so that people can go back.
const VERSION_NAME: &str = "Before following the site theme";
const MAX_PAGES: usize = 500;

const FONT: &[&str] = &["font-family"];
const INK: &[&str] = &["color"];
const PAPER: &[&str] = &["background-color", "background"];

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Override {
    id: String,
    title: String,
    /// `None` for an item template.
    slug: Option<String>,
    font: bool,
    colors: bool,
}

#[derive(Serialize)]
struct Overrides {
    pages: Vec<Override>,
    /// Font and colours of the home page, to start a theme from.
    #[serde(skip_serializing_if = "Option::is_none")]
    home: Option<Theme>,
}

/// Name of the property without the screen size it is for.
fn property(key: &str) -> &str {
    key.rsplit(':').next().unwrap_or(key)
}

/// A value of the page itself, not one that already follows the theme.
fn own<'a>(node: &'a Node, names: &[&str]) -> Option<&'a str> {
    let value = names.iter().find_map(|name| node.style.get(*name))?;
    let value = value.as_str()?.trim();
    let follows = value.contains("var(--site-") || matches!(value, "inherit" | "transparent");
    (!follows && !value.contains("url(") && !value.contains("gradient(")).then_some(value)
}

/// The blocks that together cover the page: the outermost one, what fills it
/// alone, and the sections at the point where the page branches.
fn outer(root: &Node) -> Vec<Vec<&Node>> {
    let mut levels = vec![vec![root]];
    let mut only = root;
    loop {
        let next: Vec<&Node> = only.children.iter().collect();
        let boxes = next
            .iter()
            .all(|n| matches!(n.kind.as_str(), "section" | "container"));
        if next.is_empty() || !boxes {
            return levels;
        }
        levels.push(next.clone());
        match next.as_slice() {
            [one] => only = one,
            _ => return levels,
        }
    }
}

/// What the whole page is set to. Sections that differ are a design, not a
/// theme of the page, so a value counts only when all of them share it.
fn whole<'a>(root: &'a Node, names: &[&str]) -> Option<&'a str> {
    outer(root).iter().rev().find_map(|level| {
        let first = own(level[0], names)?;
        let shared = level.iter().all(|node| own(node, names) == Some(first));
        shared.then_some(first)
    })
}

type Rgb = [f64; 3];

fn rgb(value: &str) -> Option<Rgb> {
    let hex = match value {
        "white" => "fff",
        "black" => "000",
        _ => value.strip_prefix('#')?,
    };
    let full = match hex.len() {
        3 => hex.chars().flat_map(|c| [c, c]).collect(),
        6 => hex.to_owned(),
        _ => return None,
    };
    let n = u32::from_str_radix(&full, 16).ok()?;
    Some([16, 8, 0].map(|shift| f64::from(n >> shift & 0xff)))
}

fn to_hex(value: &str) -> Option<String> {
    let [r, g, b] = rgb(value)?;
    Some(format!("#{:02x}{:02x}{:02x}", r as u8, g as u8, b as u8))
}

/// How far `color` is on the way from `paper` (0) to `ink` (1), or `None` for a
/// colour that is not one of the shades between them, like an accent.
fn shade(color: Rgb, ink: Rgb, paper: Rgb) -> Option<f64> {
    const OFF: f64 = 28.0;
    let span = [0, 1, 2].map(|i| ink[i] - paper[i]);
    let length: f64 = span.iter().map(|d| d * d).sum();
    if length < 1.0 {
        return None;
    }
    let along: f64 = (0..3).map(|i| (color[i] - paper[i]) * span[i]).sum();
    let at = (along / length).clamp(0.0, 1.0);
    let off: f64 = (0..3)
        .map(|i| (color[i] - paper[i] - at * span[i]).powi(2))
        .sum();
    (off.sqrt() <= OFF).then_some(at)
}

/// The colours a page had, and what stands behind the block that is being
/// changed.
#[derive(Clone, Copy)]
struct Old {
    ink: Rgb,
    paper: Rgb,
    on_ink: bool,
}

impl Old {
    fn text(&self, color: Rgb) -> Option<&'static str> {
        let at = shade(color, self.ink, self.paper)?;
        Some(match at {
            _ if self.on_ink && at < 0.75 => "var(--site-paper)",
            _ if at > 0.85 => "var(--site-ink)",
            _ if at > 0.25 => "var(--site-muted)",
            _ if at < 0.04 => "var(--site-paper)",
            // So faint that it is an ornament.
            _ => "var(--site-line)",
        })
    }

    fn fill(&self, color: Rgb) -> Option<&'static str> {
        let at = shade(color, self.ink, self.paper)?;
        Some(match at {
            _ if at > 0.85 => "var(--site-ink)",
            _ if at < 0.02 => "var(--site-paper)",
            _ if at < 0.12 => "var(--site-surface)",
            _ if at < 0.3 => "var(--site-line)",
            _ => return None,
        })
    }

    fn line(&self, color: Rgb) -> Option<&'static str> {
        let at = shade(color, self.ink, self.paper)?;
        Some(match at {
            _ if self.on_ink => "var(--site-muted)",
            _ if at > 0.85 => "var(--site-ink)",
            _ => "var(--site-line)",
        })
    }
}

/// Make shades of the old colours follow the new ones. Accents stay as they
/// are, and so does everything on top of one: its text was chosen for it.
fn recolor(node: &mut Node, mut old: Old) {
    for (key, value) in &node.style {
        if !PAPER.contains(&key.as_str()) {
            continue;
        }
        let Some(text) = value.as_str() else { continue };
        let known = matches!(text, "none" | "transparent" | "inherit") || text.contains("--site-");
        match rgb(text).and_then(|color| old.fill(color)) {
            Some(fill) => old.on_ink = fill == "var(--site-ink)",
            None if known => {}
            None => return,
        }
    }
    for (key, value) in &mut node.style {
        let name = property(key);
        let Some(text) = value.as_str() else { continue };
        let new = if INK.contains(&name) {
            rgb(text).and_then(|c| old.text(c)).map(str::to_owned)
        } else if PAPER.contains(&name) {
            rgb(text).and_then(|c| old.fill(c)).map(str::to_owned)
        } else if name.starts_with("border") || name.starts_with("outline") {
            let mut changed = false;
            let words: Vec<&str> = text
                .split(' ')
                .map(|word| match rgb(word).and_then(|c| old.line(c)) {
                    Some(line) => {
                        changed = true;
                        line
                    }
                    None => word,
                })
                .collect();
            changed.then(|| words.join(" "))
        } else {
            None
        };
        if let Some(new) = new {
            *value = Value::String(new);
        }
    }
    for child in &mut node.children {
        recolor(child, old);
    }
}

/// Which parts of the theme a page is held back from.
#[derive(Clone, Copy)]
struct Parts {
    font: bool,
    colors: bool,
}

fn overridden(root: &Node) -> Parts {
    Parts {
        font: whole(root, FONT).is_some(),
        colors: whole(root, INK).is_some() || whole(root, PAPER).is_some(),
    }
}

/// Take the font and colours off the blocks around the page. False when there
/// were none.
fn follow(root: &mut Node, parts: Parts) -> bool {
    let has = overridden(root);
    let (font, colors) = (parts.font && has.font, parts.colors && has.colors);
    if !font && !colors {
        return false;
    }
    let read = |names: &[&str], fallback: &str| whole(root, names).and_then(rgb).or(rgb(fallback));
    let old = read(INK, "#000")
        .zip(read(PAPER, "#fff"))
        .map(|(ink, paper)| Old {
            ink,
            paper,
            on_ink: false,
        });
    // Only properties the whole page shares come off, level by level.
    let mut gone: Vec<&[&str]> = Vec::new();
    if font {
        gone.push(FONT);
    }
    if colors {
        gone.extend(
            [INK, PAPER]
                .iter()
                .filter(|names| whole(root, names).is_some()),
        );
    }
    strip(vec![root], &gone, if colors { old } else { None });
    true
}

/// Walks the levels of [`outer`]. Below them the colours are translated.
fn strip(level: Vec<&mut Node>, gone: &[&[&str]], old: Option<Old>) {
    let shared: Vec<&[&str]> = gone
        .iter()
        .filter(|names| {
            let first = own(level[0], names);
            first.is_some() && level.iter().all(|node| own(node, names) == first)
        })
        .copied()
        .collect();
    let branches = level.len() > 1;
    for node in level {
        node.style
            .retain(|key, _| !shared.iter().any(|names| names.contains(&property(key))));
        let boxes = node
            .children
            .iter()
            .all(|n| matches!(n.kind.as_str(), "section" | "container"));
        if boxes && !branches && !node.children.is_empty() {
            strip(node.children.iter_mut().collect(), gone, old);
        } else if let Some(old) = old {
            recolor(node, old);
        }
    }
}

fn home_theme(page: &Page) -> Option<Theme> {
    let font = whole(&page.tree, FONT).map(|family| {
        [("georgia", "georgia"), ("mono", "code"), ("serif", "serif")]
            .into_iter()
            .find(|(name, _)| {
                let first = family.split(',').next().unwrap_or_default();
                first.to_ascii_lowercase().contains(name)
            })
            .map_or("system", |(_, id)| id)
    });
    let ink = whole(&page.tree, INK).and_then(to_hex);
    let paper = whole(&page.tree, PAPER).and_then(to_hex);
    if font.is_none() && ink.is_none() && paper.is_none() {
        return None;
    }
    Some(Theme {
        font: font.unwrap_or("system").into(),
        ink: ink.unwrap_or_else(|| "#18181b".into()),
        paper: paper.unwrap_or_else(|| "#ffffff".into()),
        spacing: 0,
        accent: None,
    })
}

fn describe(all: &[Page], parts: Parts) -> Overrides {
    let found = all.iter().filter_map(|page| {
        let has = overridden(&page.tree);
        let (font, colors) = (has.font && parts.font, has.colors && parts.colors);
        (font || colors).then(|| Override {
            id: page.id.clone(),
            title: page.title.clone(),
            slug: (!page.is_template()).then(|| page.slug.clone()),
            font,
            colors,
        })
    });
    let home = all.iter().find(|page| page.slug.is_empty());
    Overrides {
        pages: found.collect(),
        home: home.and_then(home_theme),
    }
}

/// Before a site has a theme, everything a page sets would hide a new one.
const ALL: Parts = Parts {
    font: true,
    colors: true,
};

/// Every page of the site, and the templates of its collections.
async fn drafts(pool: &sqlx::SqlitePool, site: &str) -> Result<Vec<Page>, DbError> {
    let mut all = pages::list(pool, site).await?;
    let mut conn = pool.acquire().await?;
    for template in pages::templates_in(&mut conn, site, None).await? {
        all.extend(pages::get_in(&mut conn, &template.id).await?);
    }
    Ok(all)
}

async fn read(State(s): State<AppState>, Path(id): Path<String>) -> Res<Json<Overrides>> {
    let doc = load_site(&s, &id).await?;
    let parts = if doc.theme.is_none() && doc.webfont_family().is_some() {
        Parts {
            colors: false,
            ..ALL
        }
    } else {
        ALL
    };
    let all = drafts(&s.pool, &id).await?;
    Ok(Json(describe(&all, parts)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Follow {
    pages: Vec<String>,
}

impl WireBody for Follow {
    const MAX_BYTES: usize = 32 * 1024;
    fn validate(&self) -> Res<()> {
        if self.pages.is_empty() || self.pages.len() > MAX_PAGES {
            return Err(Fail::field("pages", "Choose 1 to 500 pages."));
        }
        if self.pages.iter().any(|id| validate_id(id).is_err()) {
            return Err(Fail::field("pages", "This is not a page."));
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct Followed {
    changed: usize,
    pages: Vec<Override>,
}

async fn follow_theme(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Wire(ask): Wire<Follow>,
) -> Res<Json<Followed>> {
    user.require(Permission::ManageAppearance)?;
    user.require(Permission::Edit)?;
    load_site(&s, &id).await?;
    let actor = user.0.user_id.as_str();
    let ip = ip.to_string();
    let mut tx = gesso_db::begin_immediate(&s.pool).await?;
    let doc = load_in(&mut tx, &id).await?;
    let parts = Parts {
        font: doc.theme.is_some() || doc.webfont_family().is_some(),
        colors: doc.theme.is_some(),
    };
    if !parts.font {
        return Err(ApiError::bad_request(
            "Save a theme first, so that the pages have one to follow.",
        )
        .into());
    }
    let mut changed = 0;
    for (i, page_id) in ask.pages.iter().enumerate() {
        let mut page = pages::get_in_site(&mut tx, &id, page_id)
            .await?
            .ok_or_else(ApiError::not_found)?;
        if !follow(&mut page.tree, parts) {
            continue;
        }
        let version = NewNamed {
            site_id: &id,
            target: &Target::page(page_id),
            name: VERSION_NAME,
            author_id: Some(actor),
            ip: Some(&ip),
        };
        versions::save_named_in(&mut tx, version)
            .await
            .map_err(|err| match err {
                DbError::Validation(_) => Fail::field(
                    format!("pages.{i}"),
                    "A page has no room for another saved version. Delete one of its versions first.",
                ),
                other => other.into(),
            })?;
        pages::update_by(&mut tx, &page, &Author::user(actor)).await?;
        changed += 1;
    }
    if changed > 0 {
        let detail = gesso_db::audit::counted(changed, "page");
        gesso_db::audit::record(
            &mut *tx,
            "appearance.follow_theme",
            Some(actor),
            Some(&id),
            Some(&ip),
            Some(&detail),
        )
        .await?;
    }
    tx.commit().await.map_err(DbError::from)?;
    let all = drafts(&s.pool, &id).await?;
    let pages = describe(&all, parts).pages;
    Ok(Json(Followed { changed, pages }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{App, Person, SITE};
    use gesso_db::targets::Doc;
    use serde_json::json;

    const OLD: &str = include_str!("../publish/tests/before_themes/page.json");
    const PATH: &str = "/sites/01HSTVD10AAAAAAAAAAAAAAAAA/appearance/overrides";

    fn tree(value: Value) -> Node {
        fn number(node: &mut Value, next: &mut usize) {
            *next += 1;
            node["id"] = json!(format!("n{next}"));
            let children = node.get_mut("children").and_then(Value::as_array_mut);
            for child in children.into_iter().flatten() {
                number(child, next);
            }
        }
        let mut value = value;
        number(&mut value, &mut 0);
        serde_json::from_value(value).unwrap()
    }

    fn block(style: Value, children: Value) -> Value {
        json!({ "kind": "container", "style": style, "children": children })
    }

    fn words(style: Value) -> Value {
        json!({ "kind": "text", "text": "Hi", "style": style })
    }

    #[test]
    fn a_page_overrides_the_theme_only_when_all_of_it_does() {
        let look = json!({ "font-family": "Georgia", "color": "#111111" });
        let has = |value| {
            let parts = overridden(&tree(value));
            (parts.font, parts.colors)
        };
        let text = json!([words(json!({}))]);
        assert_eq!(has(block(look.clone(), text.clone())), (true, true));
        // A wrapper around the block that is styled.
        let wrapped = block(json!({}), json!([block(look.clone(), text.clone())]));
        assert_eq!(has(wrapped), (true, true));
        let same = json!([
            block(look.clone(), text.clone()),
            block(look.clone(), text.clone())
        ]);
        assert_eq!(has(block(json!({}), same)), (true, true));

        // One dark section in between, and a single red word, are design.
        let mixed = json!([
            block(look, text.clone()),
            block(
                json!({ "background-color": "#111111", "font-family": "Georgia" }),
                text.clone()
            )
        ]);
        assert_eq!(has(block(json!({}), mixed)), (true, false));
        let red = json!([words(json!({ "color": "#ff0000" }))]);
        assert_eq!(has(block(json!({}), red)), (false, false));
        let themed = json!({ "background-color": "var(--site-accent)", "color": "inherit" });
        assert_eq!(has(block(themed, text)), (false, false));
    }

    #[test]
    fn following_the_theme_translates_the_shades_and_keeps_accents() {
        let mut page: Node = serde_json::from_str(OLD).unwrap();
        page.children.push(tree(block(
            json!({ "background-color": "#c2410c" }),
            json!([words(json!({ "color": "#f6f3ee" }))]),
        )));
        page.children.push(tree(block(
            json!({ "background-color": "#1a1916" }),
            json!([words(
                json!({ "color": "#a8a196", "border": "1px solid #6b645a" })
            )]),
        )));
        assert!(follow(&mut page, ALL));
        let style = |node: &Node, key: &str| node.style.get(key).cloned().unwrap_or_default();
        for key in ["font-family", "color", "background-color"] {
            assert_eq!(style(&page, key), Value::Null, "{key}");
        }
        assert_eq!(style(&page, "padding"), "40px 8%");
        let [nav, text, button, accent, dark] = page.children.as_slice() else {
            panic!("{page:?}");
        };
        assert_eq!(style(nav, "border-bottom"), "1px solid var(--site-line)");
        assert_eq!(style(&nav.children[1], "color"), "var(--site-ink)");
        assert_eq!(style(text, "color"), "var(--site-muted)");
        assert_eq!(style(button, "background-color"), "var(--site-ink)");
        assert_eq!(style(button, "color"), "var(--site-paper)");
        assert_eq!(style(accent, "background-color"), "#c2410c");
        assert_eq!(style(&accent.children[0], "color"), "#f6f3ee");
        // Grey on a dark band has to stay readable there.
        assert_eq!(style(dark, "background-color"), "var(--site-ink)");
        assert_eq!(style(&dark.children[0], "color"), "var(--site-paper)");
        assert_eq!(
            style(&dark.children[0], "border"),
            "1px solid var(--site-muted)"
        );
        assert!(page.children.iter().all(|n| {
            n.style.iter().all(|(key, value)| {
                gesso_core::css::sanitize_css(property(key), value.as_str().unwrap()).is_some()
            })
        }));
        assert!(!follow(&mut page, ALL), "a second time changes nothing");
    }

    #[test]
    fn a_web_font_alone_leaves_the_colours() {
        let mut page: Node = serde_json::from_str(OLD).unwrap();
        let before = page.clone();
        let font = Parts {
            font: true,
            colors: false,
        };
        assert!(follow(&mut page, font));
        assert!(!page.style.contains_key("font-family"));
        assert_eq!(page.style["color"], before.style["color"]);
        assert_eq!(page.children, before.children);
    }

    async fn old_page(app: &App) -> String {
        let id = app.page("").await;
        sqlx::query("UPDATE pages SET title = 'Home', tree_json = ? WHERE id = ?")
            .bind(OLD)
            .bind(&id)
            .execute(&app.pool)
            .await
            .unwrap();
        id
    }

    async fn save_theme(person: &Person) {
        let theme =
            json!({ "font": "georgia", "ink": "#222222", "paper": "#ffffff", "spacing": 0 });
        let doc = json!({ "revision": 0, "components": [], "links": [], "theme": theme });
        let path = format!("/sites/{SITE}/appearance");
        person.put(&path, doc).await.expect(200);
    }

    #[tokio::test]
    async fn pages_follow_the_theme_after_asking_and_can_go_back() {
        let app = App::new().await;
        let owner = app.person("olga", "owner").await;
        let id = old_page(&app).await;
        let found = owner.get(PATH).await.expect(200).json();
        assert_eq!(found["pages"][0]["id"], id);
        assert_eq!(found["pages"][0]["font"], true);
        assert_eq!(found["home"]["font"], "georgia");
        assert_eq!(found["home"]["paper"], "#f6f3ee");

        let ask = json!({ "pages": [id] });
        owner.post(PATH, ask.clone()).await.expect(400);
        save_theme(&owner).await;
        let done = owner.post(PATH, ask.clone()).await.expect(200).json();
        assert_eq!(done, json!({ "changed": 1, "pages": [] }));
        let logged = app.audit("appearance.follow_theme").await;
        assert_eq!(logged.len(), 1);
        assert_eq!(logged[0].2.as_deref(), Some("1 page"));

        let read = || async { gesso_db::pages::get(&app.pool, &id).await.unwrap().unwrap() };
        assert!(!read().await.tree.style.contains_key("font-family"));
        let saved = versions::list(&app.pool, SITE, &Target::page(&id), 10)
            .await
            .unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].name, VERSION_NAME);
        let old: Node = serde_json::from_str(OLD).unwrap();
        let doc = Doc::Page(Box::new(read().await));
        let version = versions::preview(&app.pool, doc, &saved[0].id).await;
        let Doc::Page(page) = version.unwrap() else {
            panic!("a page")
        };
        assert_eq!(page.tree, old);

        // Asking again writes nothing.
        let again = owner.post(PATH, ask).await.expect(200).json();
        assert_eq!(again["changed"], 0);
        assert_eq!(app.audit("appearance.follow_theme").await.len(), 1);
    }

    #[tokio::test]
    async fn a_template_follows_the_theme_too() {
        let app = App::new().await;
        let owner = app.person("olga", "owner").await;
        let id = old_page(&app).await;
        let named = json!({ "name": "Posts" });
        let posts = owner
            .post(&format!("/sites/{SITE}/collections"), named)
            .await
            .expect(201)
            .json();
        let path = format!("/collections/{}/templates", posts["id"].as_str().unwrap());
        let copy = json!({ "copy_of": id });
        let template = owner.post(&path, copy).await.expect(201).json();
        save_theme(&owner).await;
        let found = owner.get(PATH).await.expect(200).json();
        assert_eq!(found["pages"][1]["id"], template["id"]);
        assert_eq!(found["pages"][1]["slug"], Value::Null);
        let both = json!({ "pages": [id, template["id"]] });
        let done = owner.post(PATH, both).await.expect(200).json();
        assert_eq!(done, json!({ "changed": 2, "pages": [] }));
    }

    #[tokio::test]
    async fn only_people_who_design_the_site_can_change_its_pages() {
        let app = App::new().await;
        let owner = app.person("olga", "owner").await;
        let id = old_page(&app).await;
        save_theme(&owner).await;
        let ask = json!({ "pages": [id] });
        for role in ["viewer", "contributor", "reviewer"] {
            let person = app.person(role, role).await;
            person.post(PATH, ask.clone()).await.expect(403);
        }
        for pages in [json!([]), json!(["nope"])] {
            owner
                .post(PATH, json!({ "pages": pages }))
                .await
                .expect(422);
        }
        let stranger = json!({ "pages": [gesso_core::content::new_id()] });
        owner.post(PATH, stranger).await.expect(404);
    }
}
