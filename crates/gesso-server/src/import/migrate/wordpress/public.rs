//! A WordPress site as anybody can read it at its address. What comes back is
//! what visitors see: published pages, without the marks of the block editor,
//! which are put back here from the classes it writes.
//!
//! The file has one JSON value in each line, `{"part": "posts", "list": […]}`.
//! The server that fetched it wrote the lines, a stranger what is in them.

use super::builders::text_at;
use super::forms;
use super::{keep_first, Export, RawAuthor, RawPost, RawTerm};
use crate::forms::fields::{Field, Kind};
use crate::import::migrate::build::Budget;
use crate::import::migrate::markup::{self, Element, Node};
use crate::import::migrate::{Limits, ParseError};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::io::{BufRead, Read};
use std::sync::LazyLock;

/// The first bytes of the file.
pub const START: &str = "{\"gesso_site\":";
const MAX_LINE: u64 = 64 * 1024 * 1024;
/// A little more than the server fetches of one site.
const MAX_ALL: u64 = 192 * 1024 * 1024;
/// Elements in each other that are looked at for blocks.
const MAX_DEPTH: usize = 60;

static NAMES: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"--(?:wp--preset--(?P<group>color|font-size)--(?P<slug>[a-z0-9-]{1,60})|e-global-color-(?P<kit>[a-z0-9]{1,20}))\s*:\s*(?P<value>[^;{}<>]{1,100})[;}]").ok()
});

impl Export {
    pub fn read_public<R: Read>(
        &mut self,
        input: R,
        limits: &Limits,
        budget: &mut Budget,
    ) -> Result<(), ParseError> {
        let mut input = std::io::BufReader::new(input.take(limits.max_unpacked.min(MAX_ALL)));
        let mut posts: Vec<Value> = Vec::new();
        let mut terms: BTreeMap<(String, u64), (String, String)> = BTreeMap::new();
        let mut taxonomies: Vec<(String, String)> = Vec::new();
        let mut users: BTreeMap<u64, String> = BTreeMap::new();
        loop {
            let mut line = Vec::new();
            let read = input.by_ref().take(MAX_LINE).read_until(b'\n', &mut line);
            if read.map_err(|e| ParseError::from_io(&e))? == 0 {
                break;
            }
            let Ok(value) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            let list = value["list"].as_array().map_or(&[][..], Vec::as_slice);
            match value["part"].as_str().unwrap_or("site") {
                "site" => {
                    keep_first(&mut self.title, markup::plain(text_at(&value, &["name"])));
                    keep_first(
                        &mut self.description,
                        markup::plain(text_at(&value, &["description"])),
                    );
                    keep_first(
                        &mut self.language,
                        text_at(&value, &["language"]).to_owned(),
                    );
                    let home = text_at(&value, &["home"]);
                    keep_first(&mut self.link, home.to_owned());
                    keep_first(&mut self.blog_url, home.to_owned());
                    self.theme_json.extend(presets(text_at(&value, &["css"])));
                }
                "taxonomies" => taxonomies.extend(list.iter().map(|t| {
                    (
                        text_at(t, &["rest_base"]).to_owned(),
                        text_at(t, &["slug"]).to_owned(),
                    )
                })),
                "terms" => {
                    let taxonomy = text_at(&value, &["taxonomy"]).to_owned();
                    let names: BTreeMap<u64, &str> = list
                        .iter()
                        .filter_map(|t| Some((t["id"].as_u64()?, text_at(t, &["slug"]))))
                        .collect();
                    for term in list {
                        budget.item()?;
                        let id = term["id"].as_u64().unwrap_or(0);
                        let slug = text_at(term, &["slug"]).to_owned();
                        let name = markup::plain(text_at(term, &["name"]));
                        terms.insert((taxonomy.clone(), id), (slug.clone(), name.clone()));
                        self.terms.push(RawTerm {
                            id,
                            taxonomy: taxonomy.clone(),
                            slug,
                            parent: term["parent"]
                                .as_u64()
                                .and_then(|p| names.get(&p))
                                .map_or(String::new(), |s| (*s).to_owned()),
                            name,
                            description: text_at(term, &["description"]).to_owned(),
                        });
                    }
                }
                "users" => {
                    for user in list {
                        budget.item()?;
                        let login = text_at(user, &["slug"]).to_owned();
                        if let Some(id) = user["id"].as_u64().filter(|_| !login.is_empty()) {
                            users.insert(id, login.clone());
                            self.authors.push(RawAuthor {
                                login,
                                name: markup::plain(text_at(user, &["name"])),
                                ..RawAuthor::default()
                            });
                        }
                    }
                }
                "media" => {
                    for one in list {
                        let mut post = RawPost {
                            id: one["id"].as_u64().unwrap_or(0),
                            kind: "attachment".into(),
                            title: text_at(one, &["title", "rendered"]).to_owned(),
                            status: "inherit".into(),
                            upload: text_at(one, &["source_url"]).to_owned(),
                            ..RawPost::default()
                        };
                        let alt = text_at(one, &["alt_text"]);
                        if !alt.is_empty() {
                            post.meta
                                .push(("_wp_attachment_image_alt".into(), alt.to_owned()));
                        }
                        self.keep(post, budget)?;
                    }
                }
                // Terms and writers can come after them.
                "cut" => self.is_cut = true,
                "posts" => posts.extend(list.iter().cloned()),
                _ => {}
            }
        }
        for post in posts {
            let post = self.public_post(&post, &taxonomies, &terms, &users);
            self.keep(post, budget)?;
        }
        Ok(())
    }

    fn public_post(
        &self,
        post: &Value,
        taxonomies: &[(String, String)],
        terms: &BTreeMap<(String, u64), (String, String)>,
        users: &BTreeMap<u64, String>,
    ) -> RawPost {
        let day = |key: &str| {
            let text = text_at(post, &[key]);
            crate::import::migrate::dates::millis(&format!("{}Z", text.trim_end_matches('Z')))
        };
        let mut meta: Vec<(String, String)> = Vec::new();
        let seo = &post["yoast_head_json"];
        for (key, own) in [
            ("title", "_yoast_wpseo_title"),
            ("description", "_yoast_wpseo_metadesc"),
        ] {
            let text = text_at(seo, &[key]);
            if !text.is_empty() {
                meta.push((own.into(), markup::plain(text)));
            }
        }
        if let Some(id) = post["featured_media"].as_u64().filter(|id| *id > 0) {
            meta.push(("_thumbnail_id".into(), id.to_string()));
        }
        // What the owner shows of the fields of ACF, as far as it is plain.
        for (key, value) in post["acf"].as_object().into_iter().flatten().take(200) {
            let text = match value {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                _ => continue,
            };
            if super::fields::is_kept(key, &text) && !key.starts_with('_') {
                meta.push((format!("_{key}"), "field_public".into()));
                meta.push((key.clone(), text));
            }
        }
        meta.sort();
        let mut own_terms = Vec::new();
        for (base, slug) in taxonomies {
            for id in post[base.as_str()]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_u64)
            {
                if let Some((term, name)) = terms.get(&(slug.clone(), id)) {
                    own_terms.push((slug.clone(), term.clone(), name.clone()));
                }
            }
        }
        RawPost {
            id: post["id"].as_u64().unwrap_or(0),
            kind: text_at(post, &["type"]).to_owned(),
            title: text_at(post, &["title", "rendered"]).to_owned(),
            link: text_at(post, &["link"]).to_owned(),
            creator: post["author"]
                .as_u64()
                .and_then(|id| users.get(&id))
                .cloned()
                .unwrap_or_default(),
            content: marked(text_at(post, &["content", "rendered"])),
            excerpt: match text_at(post, &["excerpt", "rendered"]) {
                // WordPress makes one of the first words when nobody wrote any.
                made if made.contains("[&hellip;]") || made.contains("more-link") => String::new(),
                own => own.to_owned(),
            },
            created: day("date_gmt"),
            updated: day("modified_gmt"),
            name: text_at(post, &["slug"]).to_owned(),
            status: "publish".into(),
            parent: post["parent"].as_u64().unwrap_or(0),
            order: post["menu_order"].as_i64().unwrap_or(0),
            has_password: post["content"]["protected"] == true,
            sticky: post["sticky"] == true,
            terms: own_terms,
            meta,
            ..RawPost::default()
        }
    }
}

/// Colours and sizes that a page declares, as a `theme.json` says them.
fn presets(css: &str) -> Option<Value> {
    let mut colors = Vec::new();
    let mut sizes = Vec::new();
    for found in NAMES.as_ref()?.captures_iter(css).take(300) {
        let value = found["value"].trim();
        let slug = match (found.name("slug"), found.name("kit")) {
            (Some(slug), _) => slug.as_str().to_owned(),
            (None, Some(kit)) => format!("elementor-{}", kit.as_str()),
            (None, None) => continue,
        };
        // WordPress adds its own colours to every page.
        let is_own = [
            "black",
            "white",
            "cyan-bluish-gray",
            "pale-",
            "vivid-",
            "luminous-",
        ];
        if is_own.iter().any(|w| slug.starts_with(w)) {
            continue;
        }
        match found.name("group").map(|g| g.as_str()) {
            Some("font-size") => sizes.push(json!({ "slug": slug, "size": value })),
            _ => colors.push(json!({ "slug": slug, "color": value })),
        }
    }
    (!colors.is_empty() || !sizes.is_empty()).then(|| {
        json!({ "settings": { "color": { "palette": colors }, "typography": { "fontSizes": sizes } } })
    })
}

/// HTML of the block editor with the comments that name its blocks.
fn marked(html: &str) -> String {
    if !html.contains("wp-block-") && !html.contains("<form") {
        return html.to_owned();
    }
    let nodes = markup::parse(html);
    let mut out = String::with_capacity(html.len());
    mark_all(&nodes, 0, &mut out);
    out
}

fn mark_all(nodes: &[Node], depth: usize, out: &mut String) {
    for node in nodes {
        match node {
            Node::Text(text) => out.push_str(&markup::escape_text(text)),
            Node::Comment(_) => {}
            Node::Element(e) => mark_one(e, depth, out),
        }
    }
}

fn mark_one(e: &Element, depth: usize, out: &mut String) {
    if e.tag == "form" {
        let fields = asked(e);
        if !fields.is_empty() {
            push_comment("gesso/form", &json!({ "fields": fields }), true, out);
        }
        return;
    }
    let name = match e.tag.as_str() {
        "p" => Some("paragraph"),
        "ul" | "ol" => Some("list"),
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => Some("heading"),
        _ => block_of(e),
    };
    let name = name.filter(|_| depth < MAX_DEPTH);
    if let Some(name) = name {
        push_comment(name, &attrs_of(name, e), false, out);
    }
    out.push('<');
    out.push_str(&e.tag);
    for (key, value) in &e.attrs {
        out.push_str(&format!(" {key}=\"{}\"", markup::escape_attr(value)));
    }
    out.push('>');
    let is_box = matches!(
        name,
        None | Some(
            "columns" | "column" | "group" | "cover" | "media-text" | "buttons" | "details"
        )
    );
    match is_box && depth < 4 * MAX_DEPTH {
        true => mark_all(&e.children, depth + 1, out),
        false => out.push_str(&crate::import::migrate::blocks::html_of(&e.children)),
    }
    if !matches!(e.tag.as_str(), "br" | "img" | "hr" | "input") {
        out.push_str(&format!("</{}>", e.tag));
    }
    if let Some(name) = name {
        out.push_str(&format!("<!-- /wp:{name} -->"));
    }
}

fn push_comment(name: &str, attrs: &Value, is_empty: bool, out: &mut String) {
    // A comment ends at the first `-->`, so nothing in it may look like one.
    let attrs = attrs.to_string().replace("--", "\\u002d\\u002d");
    let end = if is_empty { " /" } else { "" };
    out.push_str(&format!("<!-- wp:{name} {attrs}{end} -->"));
}

fn block_of(e: &Element) -> Option<&'static str> {
    const KNOWN: &[&str] = &[
        "columns",
        "column",
        "group",
        "cover",
        "media-text",
        "buttons",
        "button",
        "image",
        "gallery",
        "quote",
        "pullquote",
        "separator",
        "spacer",
        "details",
        "embed",
        "video",
        "audio",
        "file",
        "table",
        "code",
        "preformatted",
        "verse",
        "search",
    ];
    let class = e.attr("class")?;
    // `wp-block-group__inner-container` is no block.
    let own = class
        .split_whitespace()
        .filter_map(|c| c.strip_prefix("wp-block-"));
    let own = own.filter_map(|c| KNOWN.iter().find(|k| **k == c)).next();
    own.copied()
}

fn declared(e: &Element, name: &str) -> Option<String> {
    let style = e.attr("style")?;
    let found = style
        .split(';')
        .filter_map(|d| d.split_once(':'))
        .find(|(k, _)| k.trim() == name)?;
    Some(found.1.trim().to_owned())
}

/// The settings of a block that its classes and styles show.
fn attrs_of(name: &str, e: &Element) -> Value {
    let mut out = Map::new();
    let class = e.attr("class").unwrap_or("");
    let classes = || class.split_whitespace();
    let named = |end: &str| {
        let all = classes().filter_map(|c| c.strip_prefix("has-")?.strip_suffix(end));
        let mut all = all.filter(|c| !matches!(*c, "" | "text" | "link" | "inline"));
        all.find(|c| !c.ends_with("-background") || end.starts_with("-background"))
            .map(str::to_owned)
    };
    if let Some(slug) = named("-background-color") {
        out.insert("backgroundColor".into(), json!(slug));
    }
    if let Some(slug) =
        named("-color").filter(|s| !s.ends_with("-background") && !s.ends_with("-border"))
    {
        out.insert("textColor".into(), json!(slug));
    }
    if let Some(slug) = named("-font-size") {
        out.insert("fontSize".into(), json!(slug));
    }
    for align in ["center", "right"] {
        if class.contains(&format!("has-text-align-{align}")) {
            out.insert("align".into(), json!(align));
        }
    }
    for align in ["wide", "full"] {
        if classes().any(|c| c.strip_prefix("align") == Some(align)) {
            out.insert("align".into(), json!(align));
        }
    }
    let style = json!({
        "color": {
            "background": declared(e, "background-color").or_else(|| declared(e, "background").filter(|b| b.starts_with('#'))),
            "text": declared(e, "color"),
        },
        "typography": { "fontSize": declared(e, "font-size"), "fontWeight": declared(e, "font-weight") },
        "spacing": { "padding": {
            "top": declared(e, "padding-top"), "right": declared(e, "padding-right"),
            "bottom": declared(e, "padding-bottom"), "left": declared(e, "padding-left"),
        } },
        "border": { "radius": declared(e, "border-radius") },
    });
    out.insert("style".into(), style);
    let justify = ["center", "right", "space-between"]
        .iter()
        .find(|j| class.contains(&format!("is-content-justification-{j}")));
    if classes().any(|c| c == "is-layout-grid") {
        out.insert("layout".into(), json!({ "type": "grid" }));
    } else if classes().any(|c| c == "is-layout-flex") {
        let is_down = classes().any(|c| c == "is-vertical");
        let orientation = if is_down { "vertical" } else { "horizontal" };
        out.insert(
            "layout".into(),
            json!({ "type": "flex", "orientation": orientation, "justifyContent": justify }),
        );
    }
    match name {
        "column" => {
            out.insert("width".into(), json!(declared(e, "flex-basis")));
        }
        "cover" => {
            let height = declared(e, "min-height").and_then(|h| {
                let digits: String = h
                    .chars()
                    .take_while(|c| c.is_ascii_digit() || *c == '.')
                    .collect();
                Some((
                    digits.parse::<f64>().ok()?,
                    h.get(digits.len()..)?.to_owned(),
                ))
            });
            if let Some((height, unit)) = height {
                out.insert("minHeight".into(), json!(height));
                out.insert("minHeightUnit".into(), json!(unit));
            }
            // The layer over the picture is an element of its own.
            let over = e.children.iter().find_map(|n| match n {
                Node::Element(over) if over.has_class("wp-block-cover__background") => Some(over),
                _ => None,
            });
            if let Some(over) = over {
                let class = over.attr("class").unwrap_or("");
                let dim = class
                    .split_whitespace()
                    .find_map(|c| c.strip_prefix("has-background-dim-"));
                out.insert(
                    "dimRatio".into(),
                    json!(dim.and_then(|d| d.parse::<u32>().ok()).unwrap_or(50)),
                );
                let color = class
                    .split_whitespace()
                    .find_map(|c| c.strip_prefix("has-")?.strip_suffix("-background-color"));
                out.insert("overlayColor".into(), json!(color));
                out.insert(
                    "customOverlayColor".into(),
                    json!(declared(over, "background-color")),
                );
            }
            if class.contains("is-light") {
                out.insert("isDark".into(), json!(false));
            }
        }
        "media-text" if class.contains("has-media-on-the-right") => {
            out.insert("mediaPosition".into(), json!("right"));
        }
        "gallery" => {
            let columns = classes().find_map(|c| c.strip_prefix("columns-")?.parse::<u32>().ok());
            out.insert("columns".into(), json!(columns));
        }
        "spacer" => {
            out.insert("height".into(), json!(declared(e, "height")));
        }
        "embed" => {
            let frame = crate::import::migrate::blocks::first(&e.children, &|e| e.tag == "iframe");
            out.insert("url".into(), json!(frame.and_then(|f| f.attr("src"))));
        }
        "details" => {
            out.insert("showContent".into(), json!(e.attr("open").is_some()));
        }
        _ => {}
    }
    Value::Object(out)
}

/// What a form of any plugin asks, from its HTML.
fn asked(form: &Element) -> Vec<Field> {
    if form.attr("role") == Some("search")
        || form.has_class("search-form")
        || form.has_class("wp-block-search")
    {
        return Vec::new();
    }
    #[derive(Default)]
    struct Seen {
        labels: BTreeMap<String, String>,
        /// Words right before a control, or around it.
        near: String,
        out: Vec<Field>,
    }
    fn walk(nodes: &[Node], depth: usize, seen: &mut Seen) {
        for node in nodes {
            let e = match node {
                Node::Element(e) => e,
                Node::Text(text) => {
                    let text = text.trim();
                    if !text.is_empty() && text.len() < 200 {
                        seen.near = text.trim_end_matches(['*', ':', ' ']).to_owned();
                    }
                    continue;
                }
                Node::Comment(_) => continue,
            };
            let kind = match (e.tag.as_str(), e.attr("type").unwrap_or("text")) {
                ("textarea", _) => Some(Kind::Textarea),
                ("select", _) => Some(Kind::Select),
                (
                    "input",
                    "hidden" | "submit" | "button" | "reset" | "file" | "password" | "image"
                    | "radio",
                ) => None,
                ("input", kind) => forms::kind_of(kind).or(Some(Kind::Text)),
                _ => None,
            };
            let Some(kind) = kind else {
                if e.tag == "label" {
                    let words = markup::text_of(&e.children)
                        .trim()
                        .trim_end_matches(['*', ':', ' '])
                        .to_owned();
                    if let Some(of) = e.attr("for") {
                        seen.labels.insert(of.to_owned(), words.clone());
                    }
                    if !words.is_empty() {
                        seen.near = words;
                    }
                }
                if depth < 60 {
                    walk(&e.children, depth + 1, seen);
                }
                continue;
            };
            let label = e.attr("id").and_then(|id| seen.labels.get(id)).cloned();
            let label = label
                .filter(|l| !l.is_empty())
                .or_else(|| Some(std::mem::take(&mut seen.near)).filter(|n| !n.is_empty()));
            let label = label.or_else(|| {
                Some(
                    e.attr("placeholder")
                        .or_else(|| e.attr("aria-label"))?
                        .to_owned(),
                )
            });
            let hidden = e.attr("tabindex") == Some("-1") || e.attr("aria-hidden") == Some("true");
            let Some(label) = label.filter(|_| !hidden && seen.out.len() < 30) else {
                // A trap for robots, or nothing says what it is.
                continue;
            };
            let options = e.children.iter().filter_map(|n| match n {
                Node::Element(o) if o.tag == "option" && o.attr("value") != Some("") => {
                    Some(markup::text_of(&o.children).trim().to_owned())
                }
                _ => None,
            });
            let required = e.attr("required").is_some() || e.attr("aria-required") == Some("true");
            seen.out
                .push(forms::field(&label, kind, required, options.collect()));
            seen.near.clear();
        }
    }
    let mut seen = Seen::default();
    walk(&form.children, 0, &mut seen);
    seen.out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_get_their_marks_back() {
        let html = r#"<div class="wp-block-columns"><div class="wp-block-column has-sand-background-color has-background" style="flex-basis:33.33%"><p class="has-text-align-center">Hi --&gt; there</p></div></div>"#;
        let out = marked(html);
        assert!(out.contains("<!-- wp:columns "), "{out}");
        assert!(out.contains(r#""width":"33.33%""#), "{out}");
        assert!(out.contains(r#""backgroundColor":"sand""#), "{out}");
        assert!(!out.contains(r#""textColor":"sand"#), "{out}");
        assert!(out.contains(r#""align":"center""#), "{out}");
        assert!(out.contains("<!-- /wp:column -->"), "{out}");
    }

    #[test]
    fn nothing_in_a_class_ends_the_mark() {
        let html =
            r#"<div class="wp-block-group" style="padding-top:--> <script>x</script>">a</div>"#;
        let out = marked(html);
        assert_eq!(out.matches("-->").count(), 2, "{out}");
    }

    #[test]
    fn a_form_is_read_from_its_page() {
        let html = r#"<form class="wpcf7-form"><input type="hidden" name="_x"><p><label>Your name<br><input type="text" aria-required="true"></label></p><label for="m">Email *</label><input id="m" type="email"><select id="s" aria-label="Topic"><option value="">-</option><option>Rent</option></select><input type="submit" value="Send"></form>"#;
        let nodes = markup::parse(html);
        let Node::Element(form) = &nodes[0] else {
            panic!()
        };
        let fields = asked(form);
        let said: Vec<(&str, Kind, bool)> = fields
            .iter()
            .map(|f| (f.label.as_str(), f.kind, f.required))
            .collect();
        assert_eq!(
            said,
            [
                ("Your name", Kind::Text, true),
                ("Email", Kind::Email, false),
                ("Topic", Kind::Select, false)
            ]
        );
    }

    #[test]
    fn colours_come_from_the_page() {
        let found = presets(":root{--wp--preset--color--black: #000000;--wp--preset--color--moss: #35524a;--wp--preset--font-size--big: 3rem;}").unwrap();
        assert_eq!(
            found["settings"]["color"]["palette"],
            json!([{ "slug": "moss", "color": "#35524a" }])
        );
        assert_eq!(
            found["settings"]["typography"]["fontSizes"][0]["size"],
            "3rem"
        );
    }
}
