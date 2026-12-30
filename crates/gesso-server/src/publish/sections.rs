//! The ready-made sections in the look of a site, to choose one from:
//! `GET /sites/{id}/sections` says what the site fills in by itself, and
//! `/sites/{id}/sections/{name}/preview` shows one before it is on a page.

use super::blocking;
use super::draft::broken;
use super::nearby::Nearby;
use super::site::{Ask, Instead, Row, Shown, Site, Which};
use crate::http::wire::Res;
use crate::http::{ApiError, AppState, Turn};
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderName, HeaderValue};
use axum::response::Html;
use axum::routing::get;
use axum::{Json, Router};
use gesso_core::changes::{to_stored, Node};
use gesso_core::content::{new_id, Shape};
use gesso_core::design::Dark;
use gesso_core::hours;
use gesso_core::languages::SPOKEN;
use gesso_core::sections::{self, Fact, Said, Section, Texts};
use gesso_db::published::{self, PublishedRow};
use gesso_db::DbError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Stands for a form while the site has none. No real one has this id.
const SAMPLE_FORM: &str = "00000000000000000000000000";

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/sites/{id}/sections", get(own_texts))
        .route("/sites/{id}/sections/{name}/preview", get(preview))
}

#[derive(Serialize)]
struct Own {
    /// By section: what to send with it.
    texts: BTreeMap<&'static str, Texts>,
    /// Sections that show nothing on this site until it has what they list.
    missing: Vec<&'static str>,
}

const MAIL: &str = "Your mail address";

/// Whether a section says this where a mail address belongs, in any language.
pub(crate) fn asks_for_mail(text: &str) -> bool {
    let langs = [None].into_iter().chain(SPOKEN.map(Some));
    let mut said = langs.map(|lang| sections::say(lang, MAIL));
    said.any(|said| said == text.trim())
}

/// How it says so in `lang`.
pub(crate) fn mail_in(lang: Option<&str>) -> &'static str {
    sections::say(lang, MAIL)
}

/// Where a section asks for a detail that the owner may have given already.
const ASKS: [(&str, Fact); 5] = [
    ("Your telephone number", Fact::Phone),
    (MAIL, Fact::Mail),
    ("Your street and town", Fact::Address),
    ("Street and number, town", Fact::Address),
    ("Your opening hours", Fact::Hours),
];

/// What the site has for a section that shows posts, a form or a detail.
#[derive(Default)]
struct Has {
    /// Slug of the list of posts.
    posts: Option<String>,
    /// Id of a form that takes messages.
    form: Option<String>,
    /// One's own details.
    known: BTreeMap<Fact, String>,
    /// The language that its first words are in. English without one.
    lang: Option<&'static str>,
}

impl Has {
    async fn of(conn: &mut sqlx::SqliteConnection, site: &str) -> Result<Self, DbError> {
        let schema = published::site_schema_in(conn, site).await?;
        let form =
            "SELECT id FROM forms WHERE site_id = ? AND active = 1 ORDER BY created_at, id LIMIT 1";
        let form = sqlx::query_scalar(form).bind(site);
        let found = gesso_db::sites::get_in(conn, site).await?;
        Ok(Self {
            lang: found.and_then(|site| crate::templates::spoken(&site.settings)),
            posts: posts(&schema),
            form: form.fetch_optional(&mut *conn).await?,
            known: crate::start::known(conn, site).await?,
        })
    }

    fn texts(&self, section: &Section) -> Texts {
        let own = [("posts", &self.posts), ("form", &self.form)];
        let own = own
            .into_iter()
            .filter(|(name, _)| section.texts.contains_key(*name));
        let mut out = section.texts_in(self.lang);
        out.extend(
            own.filter_map(|(name, value)| Some((name.to_owned(), Said::Words(value.clone()?)))),
        );
        for (name, text) in &section.texts {
            match &text.default {
                Said::Words(words) => {
                    let Some((what, own)) = self.known(words) else {
                        continue;
                    };
                    out.insert(name.clone(), Said::Words(own.to_owned()));
                    let link = format!("{name}_link");
                    if let Some(to) = opens(what, own).filter(|_| section.texts.contains_key(&link))
                    {
                        out.insert(link, Said::Words(to));
                    }
                }
                Said::Entries(entries) => {
                    let week = |entry: &BTreeMap<String, String>| {
                        entry.contains_key("day") && entry.contains_key("time")
                    };
                    let own = self.known.get(&Fact::Hours);
                    if let Some(own) = own.filter(|_| entries.iter().all(week)) {
                        out.insert(name.clone(), Said::Entries(days(own)));
                        continue;
                    }
                    // The first place is the one that is known.
                    let first = entries.first().into_iter().flatten();
                    let found: Vec<_> = first
                        .filter_map(|(key, said)| Some((key, self.known(said)?.1)))
                        .collect();
                    if found.is_empty() {
                        continue;
                    }
                    let said = out
                        .entry(name.clone())
                        .or_insert_with(|| text.default.clone());
                    if let Said::Entries(entries) = said {
                        for (key, own) in found {
                            entries[0].insert(key.clone(), own.to_owned());
                        }
                    }
                }
            }
        }
        out
    }

    /// The detail that a text of a section asks for.
    fn known(&self, text: &str) -> Option<(Fact, &str)> {
        let (_, what) = ASKS.iter().find(|(asks, _)| *asks == text)?;
        Some((*what, self.known.get(what)?))
    }
}

/// A page made of these sections, with what the site has for them. The heading
/// of the first one becomes the title of the page.
pub(crate) async fn page_of(
    conn: &mut sqlx::SqliteConnection,
    site: &str,
    title: &str,
    names: &[&str],
) -> Res<Node> {
    let has = Has::of(conn, site).await?;
    let mut children = Vec::with_capacity(names.len());
    for name in names {
        let section = sections::section(name).ok_or_else(ApiError::internal)?;
        let built = section.build(&has.texts(section), std::iter::empty());
        children.push(built.map_err(|_| ApiError::internal())?);
    }
    // People can call, so the page is whole without an address that nobody gave.
    if has.known.contains_key(&Fact::Phone) && !has.known.contains_key(&Fact::Mail) {
        children.iter_mut().for_each(without_mail);
    }
    // It says more about the page that this one is.
    if let Some(first) = children.first_mut() {
        without_link(first, sections::say(has.lang, "/about"));
    }
    if let Some(heading) = children.first_mut().and_then(first_heading) {
        heading.props.insert("text".into(), json!(title));
        heading.props.insert("level".into(), json!(1));
        heading.props.insert("look".into(), json!("title"));
    }
    Ok(Node {
        id: new_id(),
        kind: "page".into(),
        props: Default::default(),
        style: Default::default(),
        content: None,
        binding: None,
        children,
    })
}

fn first_heading(node: &mut Node) -> Option<&mut Node> {
    if node.kind == "heading" {
        return Some(node);
    }
    node.children.iter_mut().find_map(first_heading)
}

fn without_link(node: &mut Node, to: &str) {
    let leads = |child: &Node| child.props.get("href").is_some_and(|href| href == to);
    node.children.retain(|child| !leads(child));
    for child in &mut node.children {
        without_link(child, to);
    }
}

/// Take out the line that asks for a mail address, with the icon beside it.
fn without_mail(node: &mut Node) {
    let asks = |child: &Node| {
        let text = child.props.get("text").and_then(Value::as_str);
        text.is_some_and(asks_for_mail)
    };
    node.children.retain(|child| match &child.children[..] {
        [icon, text] if icon.kind == "icon" => !asks(text),
        _ => !asks(child),
    });
    node.children.iter_mut().for_each(without_mail);
}

/// The address of a link with this detail.
fn opens(what: Fact, own: &str) -> Option<String> {
    match what {
        Fact::Phone => {
            let number = own.chars().filter(|c| c.is_ascii_digit() || *c == '+');
            let number: String = number.collect();
            (!number.is_empty()).then(|| format!("tel:{number}"))
        }
        Fact::Mail => Some(format!("mailto:{own}")),
        _ => None,
    }
}

/// Opening hours as a list of days. What cannot be read is one line, and no
/// time is made up beside it.
fn days(line: &str) -> Vec<BTreeMap<String, String>> {
    let entry = |day: &str, time: &str| {
        BTreeMap::from([
            ("day".to_owned(), begin(day)),
            ("time".to_owned(), begin(time)),
        ])
    };
    match hours::read(line) {
        Some(spans) => (spans.iter())
            .map(|span| entry(&span.said.0, &span.said.1))
            .collect(),
        None => vec![entry(line, "")],
    }
}

/// With a capital letter, as the days and "Closed" stand alone.
fn begin(text: &str) -> String {
    let mut rest = text.chars();
    let first = rest.next().map(char::to_uppercase);
    first.into_iter().flatten().chain(rest).collect()
}

/// The list that is most likely the blog: one called so, or else the first
/// whose entries have pages.
fn posts(schema: &[Shape]) -> Option<String> {
    let paged = || schema.iter().filter(|s| s.collection.route.is_some());
    let named = |s: &&Shape| matches!(s.collection.slug.as_str(), "posts" | "blog" | "news");
    let found = paged().find(named).or_else(|| paged().next());
    found.map(|shape| shape.collection.slug.clone())
}

async fn own_texts(State(state): State<AppState>, Path(site): Path<String>) -> Res<Json<Own>> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    gesso_db::sites::get_in(&mut conn, &site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let has = Has::of(&mut conn, &site).await?;
    let mut own = Own {
        texts: BTreeMap::new(),
        missing: Vec::new(),
    };
    for (name, section) in sections::all() {
        let texts = has.texts(section);
        if section.texts.contains_key("posts") && has.posts.is_none() {
            own.missing.push(name);
        } else if !texts.is_empty() {
            own.texts.insert(name, texts);
        }
    }
    Ok(Json(own))
}

#[derive(Deserialize)]
struct Look {
    /// The canvas beside it shows dark mode.
    #[serde(default)]
    dark: bool,
}

async fn preview(
    State(state): State<AppState>,
    _turn: Turn,
    Path((site, name)): Path<(String, String)>,
    Query(look): Query<Look>,
) -> Res<([(HeaderName, HeaderValue); 3], Html<String>)> {
    let section = sections::section(&name).ok_or_else(ApiError::not_found)?;
    let pool = &state.pool;
    let mut conn = pool.acquire().await.map_err(DbError::from)?;
    let found = gesso_db::sites::get_in(&mut conn, &site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let has = Has::of(&mut conn, &site).await?;
    drop(conn);
    let mut node = section
        .build(&has.texts(section), std::iter::empty())
        .map_err(|_| ApiError::internal())?;
    fill_in(&mut node, has.posts.is_some(), has.lang);
    let (tree, seo) = to_stored(&node);
    let row = Row::new(PublishedRow {
        id: node.id.clone(),
        site_id: site,
        slug: String::new(),
        title: section.name.clone(),
        tree_json: serde_json::to_string(&tree).map_err(DbError::from)?,
        seo_json: serde_json::to_string(&seo).map_err(DbError::from)?,
        published_at: 0,
    })
    .map(Arc::new)
    .map_err(broken)?;
    let only = [&row.uses];
    let ask = Ask {
        base_url: None,
        default_url: state.config.site_url.as_deref(),
        pretty: false,
        media_dir: Some(&state.media_dir),
        only: Some(&only),
        drafts: Vec::new(),
        stand_ins: true,
        all_drafts: false,
        out: None,
        near: Some(Nearby::new(&found.id, false, None)),
        part: None,
        instead: Instead::default(),
    };
    let site = Site::load(pool, found, &[], &[], ask)
        .await
        .map_err(broken)?;
    let mut site = site.without_shell();
    // As the canvas beside it, whatever the device of whoever looks prefers.
    let design = &mut site.render.shell.design;
    design.dark = design.dark.filter(|_| look.dark).map(|_| Dark::Choice);
    let script = gesso_render::modes_script(&site.render.shell);
    let form = crate::forms::sample(SAMPLE_FORM, &site.render.lang);
    site.media.forms.insert(SAMPLE_FORM.to_owned(), form);
    let shown = Shown {
        what: Which::Page(row),
        path: String::new(),
        number: 1,
    };
    let (site, mut filled) = site.fill(vec![shown], Vec::new()).await.map_err(broken)?;
    let page = filled.pop().flatten().ok_or_else(ApiError::not_found)?.page;
    let shown = blocking(move || Ok((site.html(&page)?, site.preview_policy(&page))));
    let (mut html, policy) = shown.await.map_err(broken)?;
    if let Some(src) = script {
        // It runs no script, so the choice is made here.
        html = html
            .replacen("<html ", "<html data-mode=\"dark\" ", 1)
            .replacen(&format!("<script src=\"{src}\"></script>"), "", 1);
    }
    let policy = HeaderValue::from_str(&policy).map_err(|_| ApiError::internal())?;
    let headers = [
        (header::CONTENT_SECURITY_POLICY, policy),
        (
            header::X_FRAME_OPTIONS,
            HeaderValue::from_static("SAMEORIGIN"),
        ),
        // Scrolling through the sections again should not make them again.
        (
            header::CACHE_CONTROL,
            HeaderValue::from_static("private, max-age=60"),
        ),
    ];
    Ok((headers, Html(html)))
}

/// Put something in the places that somebody fills later: a tinted box for a
/// picture and for a map, a form, and posts when there are none.
fn fill_in(node: &mut Node, has_posts: bool, lang: Option<&str>) {
    let empty = |prop: &str| !node.props.contains_key(prop);
    match node.kind.as_str() {
        "image" if empty("src") => stand_in(node, "auto"),
        "embed" if empty("href") => stand_in(node, "16 / 9"),
        "form" if empty("form") => {
            node.props.insert("form".into(), json!(SAMPLE_FORM));
        }
        "collection-list" if !has_posts => {
            node.kind = "columns".into();
            let list = node.binding.take().and_then(|binding| binding.list);
            let most = list.and_then(|list| list.limit).unwrap_or(3);
            let entry = std::mem::take(&mut node.children);
            for _ in 0..most.min(3) {
                node.children
                    .extend(entry.iter().map(|node| unbound(node, lang)));
            }
        }
        _ => {}
    }
    for child in &mut node.children {
        fill_in(child, has_posts, lang);
    }
}

fn stand_in(node: &mut Node, ratio: &str) {
    node.kind = "container".into();
    node.props.clear();
    let style = &mut node.style;
    // Only a picture has a width of its own.
    if style.get("width") == Some(&json!("auto")) {
        style.insert("width".into(), json!("120px"));
    }
    style.entry("aspect-ratio".into()).or_insert(json!(ratio));
    let tint = json!("var(--site-line)");
    style.insert("background-color".into(), tint);
}

/// `node` as it looks with a post in it.
fn unbound(node: &Node, lang: Option<&str>) -> Node {
    let mut node = node.clone();
    node.id = gesso_core::content::new_id();
    let bound = node.binding.take();
    if let Some(field) = bound.and_then(|binding| binding.field) {
        let (title, day) = match lang {
            Some("pt-BR") => ("O título de um post", "4 de março de 2026"),
            Some("es") => ("El título de una entrada", "4 de marzo de 2026"),
            _ => ("The title of a post", "4 March 2026"),
        };
        let words = match field.as_str() {
            "$title" => title,
            _ => day,
        };
        node.props.remove("format");
        node.props.insert("text".into(), Value::from(words));
    }
    node.children = node
        .children
        .iter()
        .map(|child| unbound(child, lang))
        .collect();
    node
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::App;

    #[tokio::test]
    async fn every_section_is_shown_in_the_look_of_the_site() {
        let app = App::new().await;
        let person = app.person("edna", "editor").await;
        let own = person.get("/sites/s/sections").await.expect(200).json();
        assert_eq!(
            own["missing"],
            json!(["front-page", "latest", "posts-list"])
        );
        for name in sections::all().keys() {
            let url = format!("/sites/s/sections/{name}/preview");
            let shown = person.get(&url).await.expect(200);
            let policy = shown.headers[header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap();
            assert!(policy.contains("sandbox allow-same-origin"), "{policy}");
            let html = shown.text;
            assert!(!html.contains("<script"), "{name}");
            assert!(!html.contains("<header"), "{name}");
            assert!(html.contains("--site-gutter"), "{name}");
            let pictures = sections::section(name)
                .unwrap()
                .texts
                .contains_key("picture");
            assert!(!pictures || html.contains("var(--site-line)"), "{name}");
        }
        let form = person.get("/sites/s/sections/contact/preview").await;
        assert!(form.text.contains(SAMPLE_FORM));

        // Light or dark as the canvas is, and not as the device of whoever looks.
        let url = "/sites/s/appearance";
        let mut look = person.get(url).await.expect(200).json();
        look.as_object_mut().unwrap().remove("offline");
        look["theme"] =
            json!({ "ink": "#20304a", "paper": "#fdfaf3", "spacing": 24, "font": "serif" });
        person.put(url, look).await.expect(200);
        let url = "/sites/s/design";
        let was = person.get(url).await.expect(200).json();
        let own = json!({ "revision": was["revision"], "own": { "dark": "choice" } });
        person.put(url, own).await.expect(200);
        let light = person.get("/sites/s/sections/opening/preview").await.text;
        assert!(!light.contains("prefers-color-scheme") && !light.contains("data-mode"));
        let dark = "/sites/s/sections/opening/preview?dark=true";
        let dark = person.get(dark).await.expect(200).text;
        assert!(dark.contains("<html data-mode=\"dark\" lang="), "{dark}");
        assert!(dark.contains("[data-mode=dark]") && !dark.contains("<script"));
        let latest = person.get("/sites/s/sections/latest/preview").await;
        assert_eq!(latest.text.matches("The title of a post").count(), 3);
        person
            .get("/sites/s/sections/nothing/preview")
            .await
            .expect(404);
        person.get("/sites/other/sections").await.expect(404);
    }

    #[tokio::test]
    async fn a_section_takes_the_posts_and_the_form_of_the_site() {
        let app = App::new().await;
        let owner = app.person("olive", "owner").await;
        let list = json!({ "name": "Blog", "slug": "blog", "route": "blog" });
        owner.post("/sites/s/collections", list).await.expect(201);
        let form = json!({ "title": "Orders", "fields": [
            { "label": "Which cake", "kind": "text", "required": true },
        ] });
        let form = owner.post("/sites/s/forms", form).await.expect(201).json();
        let own = owner.get("/sites/s/sections").await.expect(200).json();
        let (posts, form) = (json!({ "posts": "blog" }), json!({ "form": form["id"] }));
        let texts = json!({
            "front-page": posts, "latest": posts, "posts-list": posts,
            "contact": form, "opening-form": form,
        });
        assert_eq!(own, json!({ "texts": texts, "missing": [] }));
        let shown = owner.get("/sites/s/sections/contact/preview").await;
        assert!(shown.text.contains("Which cake"));
    }

    #[test]
    fn a_section_that_asks_for_a_detail_gets_the_one_that_is_known() {
        let asked: Vec<&str> = (sections::all().values())
            .flat_map(|section| section.samples.iter().map(|sample| &*sample.text))
            .collect();
        for (text, _) in ASKS {
            assert!(asked.contains(&text), "no section says {text}");
        }
        let has = |hours: &str| Has {
            known: BTreeMap::from([
                (Fact::Phone, "+49 30 1234567".into()),
                (Fact::Mail, "rosa@flowers.test".into()),
                (Fact::Address, "Oak Street 5, Bath".into()),
                (Fact::Hours, hours.into()),
            ]),
            ..Has::default()
        };
        let texts = |hours: &str, name: &str| {
            let texts = has(hours).texts(sections::section(name).unwrap());
            serde_json::to_value(texts).unwrap()
        };
        let line = "Monday to Friday, 8:00 to 17:00; Saturday closed";
        assert_eq!(
            texts(line, "hours"),
            json!({ "days": [
                { "day": "Monday to Friday", "time": "8:00 to 17:00" },
                { "day": "Saturday", "time": "Closed" },
            ] })
        );
        // Nothing of the example stays beside what nobody can read.
        assert_eq!(
            texts("By appointment", "hours"),
            json!({ "days": [{ "day": "By appointment", "time": "" }] })
        );
        assert_eq!(
            texts(line, "contact"),
            json!({
                "phone": "+49 30 1234567", "phone_link": "tel:+49301234567",
                "mail": "rosa@flowers.test", "mail_link": "mailto:rosa@flowers.test",
            })
        );
        assert_eq!(texts(line, "address")["address"], "Oak Street 5, Bath");
        let places = texts(line, "places");
        assert_eq!(places["places"][0]["hours"], line);
        assert_eq!(places["places"][1]["hours"], "Your opening hours");
        for (name, section) in sections::all() {
            let built = section.build(&has(line).texts(section), std::iter::empty());
            assert!(built.is_ok(), "{name}");
        }
        assert_eq!(
            Has::default().texts(sections::section("hours").unwrap()),
            Texts::new()
        );
    }
}
