//! Bricks. A page is a flat list of elements that name their parent and their
//! children, kept as serialized PHP. It is read as data only, see
//! [`super::super::php`].

use super::{at, sides, text_at, Page};
use crate::import::migrate::blocks::{level_of, put, Style, Top};
use crate::import::migrate::markup;
use crate::import::migrate::wordpress::forms::{field, is_on, kind_of};
use gesso_core::content::Node;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

const MAX_ELEMENTS: usize = 5000;
const MAX_DEPTH: usize = 40;

struct Tree<'a> {
    by_id: BTreeMap<String, &'a Value>,
    roots: Vec<String>,
    /// Every element stands in one place, whatever the lists of children say.
    seen: RefCell<BTreeSet<String>>,
}

fn id_of(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn list(value: &Value) -> Vec<&Value> {
    match value {
        Value::Array(list) => list.iter().collect(),
        Value::Object(map) => map.values().collect(),
        _ => Vec::new(),
    }
}

impl<'a> Tree<'a> {
    fn read(data: &'a Value) -> Self {
        let mut tree = Self {
            by_id: BTreeMap::new(),
            roots: Vec::new(),
            seen: RefCell::default(),
        };
        for element in list(data).into_iter().take(MAX_ELEMENTS) {
            let id = id_of(&element["id"]);
            if id.is_empty() {
                continue;
            }
            if matches!(id_of(&element["parent"]).as_str(), "" | "0") {
                tree.roots.push(id.clone());
            }
            tree.by_id.insert(id, element);
        }
        tree
    }

    fn below(&self, element: &Value) -> Vec<&'a Value> {
        let ids = list(&element["children"]).into_iter().map(id_of);
        ids.filter(|id| self.seen.borrow_mut().insert(id.clone()))
            .filter_map(|id| self.by_id.get(&id).copied())
            .collect()
    }
}

/// `{"top": "20", "right": …}`, where a number alone is pixels.
fn spaced(style: &mut Style, key: &str, value: &Value) {
    let side = |name: &str| super::length(&value[name]);
    let of = [side("top"), side("right"), side("bottom"), side("left")];
    if of.iter().any(Option::is_some) {
        sides(style, key, of);
    }
}

impl Page<'_> {
    pub(super) fn bricks(&mut self, data: &Value) -> Vec<Top> {
        let tree = Tree::read(data);
        let mut out = Vec::new();
        for id in &tree.roots {
            if !tree.seen.borrow_mut().insert(id.clone()) {
                continue;
            }
            let Some(element) = tree.by_id.get(id) else {
                continue;
            };
            let is_box = matches!(
                element["name"].as_str(),
                Some("section" | "container" | "block" | "div")
            );
            if !is_box {
                out.extend(self.brick(&tree, element, 0).into_iter().map(super::placed));
                continue;
            }
            let look = self.brick_look(&element["settings"]);
            let mut nodes = Vec::new();
            for child in tree.below(element) {
                nodes.extend(self.brick(&tree, child, 1));
            }
            let mut style = look;
            if let Some(Value::String(all)) = style.remove("padding") {
                let of: Vec<&str> = all.split(' ').collect();
                if let [top, _, bottom, _] = of.as_slice() {
                    put(
                        &mut style,
                        "padding",
                        &[*top, "var(--site-gutter)", *bottom].join(" "),
                    );
                    put(
                        &mut style,
                        "mobile:padding",
                        "var(--site-space-l) var(--site-gutter)",
                    );
                }
            }
            if let Some(mut band) = self.blocks.band(style, "var(--site-width-wide)", nodes) {
                self.brick_ground(&mut band, &element["settings"]);
                self.blocks
                    .anchor(&band, text_at(element, &["settings", "_cssId"]));
                out.push(Top::Band(band));
            }
        }
        out
    }

    fn brick_color(&self, color: &Value) -> Option<String> {
        let theme = self.blocks.theme;
        let named = text_at(color, &["raw"]);
        let named = named
            .strip_prefix("var(--")
            .and_then(|r| r.strip_suffix(')'));
        named
            .and_then(|n| theme.named(&format!("bricks-{n}")))
            .or_else(|| {
                ["hex", "rgb", "hsl"]
                    .iter()
                    .find_map(|k| theme.color(color[*k].as_str()?))
            })
    }

    fn brick_look(&self, settings: &Value) -> Style {
        let mut style = Style::new();
        if let Some(color) = self.brick_color(at(settings, &["_background", "color"])) {
            put(&mut style, "background-color", &color);
        }
        let letters = &settings["_typography"];
        if let Some(color) = self.brick_color(&letters["color"]) {
            put(&mut style, "color", &color);
        }
        for key in ["font-size", "font-weight", "text-align", "text-transform"] {
            let value = match super::length(&letters[key]) {
                Some(value) if key == "font-size" => value,
                _ => text_at(letters, &[key]).to_owned(),
            };
            put(&mut style, key, &value);
        }
        spaced(&mut style, "padding", &settings["_padding"]);
        let radius = at(settings, &["_border", "radius"]);
        spaced_corners(&mut style, radius);
        style
    }

    fn brick_ground(&mut self, node: &mut Node, settings: &Value) {
        let src = text_at(settings, &["_background", "image", "url"]).to_owned();
        if !src.is_empty() {
            self.blocks.behind(node, &src, None);
        }
    }

    fn brick_box(&mut self, tree: &Tree<'_>, element: &Value, depth: usize) -> Option<Node> {
        let settings = &element["settings"];
        let mut look = self.brick_look(settings);
        let below = tree.below(element);
        let mut nodes = Vec::new();
        let mut shares = Vec::new();
        for child in below {
            let found = self.brick(tree, child, depth + 1);
            let share = child["settings"]["_width"]
                .as_str()
                .and_then(|w| w.strip_suffix('%')?.parse::<f64>().ok());
            shares.extend(found.iter().map(|_| share));
            nodes.extend(found);
        }
        if let Some(gap) =
            super::length(&settings["_columnGap"]).or_else(|| super::length(&settings["_gridGap"]))
        {
            put(&mut look, "gap", &gap);
        }
        let grid = text_at(settings, &["_gridTemplateColumns"]);
        if settings["_display"] == "grid" && !grid.is_empty() {
            put(&mut look, "display", "grid");
            put(&mut look, "grid-template-columns", grid);
            put(&mut look, "mobile:grid-template-columns", "minmax(0, 1fr)");
        } else if settings["_direction"] == "row" {
            if nodes.len() > 1 && shares.iter().all(Option::is_some) {
                let list = shares.into_iter().flatten().zip(nodes).collect();
                let mut node = self.blocks.columns(look, list)?;
                self.brick_ground(&mut node, settings);
                return Some(node);
            }
            put(&mut look, "display", "flex");
            put(&mut look, "flex-direction", "row");
            put(&mut look, "flex-wrap", "wrap");
        }
        put(
            &mut look,
            "align-items",
            text_at(settings, &["_alignItems"]),
        );
        put(
            &mut look,
            "justify-content",
            text_at(settings, &["_justifyContent"]),
        );
        let mut node = self.blocks.stack(look, nodes)?;
        self.brick_ground(&mut node, settings);
        Some(node)
    }

    fn brick_picture(&mut self, image: &Value, style: Style) -> Option<Node> {
        let id = super::number(&image["id"]).map(|n| n as u64);
        let src = ["full", "url"]
            .iter()
            .map(|k| text_at(image, &[k]))
            .find(|s| !s.is_empty());
        self.picture(id, src.unwrap_or(""), "", style)
    }

    fn brick_link(settings: &Value) -> String {
        text_at(settings, &["link", "url"]).to_owned()
    }

    #[allow(clippy::too_many_lines, reason = "one arm for each element")]
    fn brick(&mut self, tree: &Tree<'_>, element: &Value, depth: usize) -> Vec<Node> {
        if depth > MAX_DEPTH {
            return Vec::new();
        }
        let name = element["name"].as_str().unwrap_or("");
        let settings = &element["settings"];
        let own = |key: &str| text_at(settings, &[key]);
        let one = |node: Option<Node>| node.into_iter().collect::<Vec<_>>();
        let href = Self::brick_link(settings);
        match name {
            "section" | "container" | "block" | "div" => one(self.brick_box(tree, element, depth)),
            "heading" | "post-title" => {
                let look = self.brick_look(settings);
                let level = level_of(own("tag")).unwrap_or(3);
                let node = self.blocks.heading(level, own("text"), look);
                one(node.map(|n| self.blocks.leading(n, &href)))
            }
            "text-basic" | "text" | "rich-text" | "html" | "shortcode" | "alert" => {
                let look = self.brick_look(settings);
                let source = ["text", "content", "html", "shortcode"]
                    .iter()
                    .map(|k| own(k))
                    .find(|s| !s.is_empty());
                self.raw(source.unwrap_or(""), true, &look)
            }
            "text-link" => {
                let link = format!(
                    "<a href=\"{}\">{}</a>",
                    markup::escape_attr(&href),
                    own("text")
                );
                one(self.blocks.text(&link, None, Style::new()))
            }
            "button" => {
                let look = self.brick_look(settings);
                let kind = if own("style") == "secondary" || is_on(&settings["outline"]) {
                    "second"
                } else {
                    "main"
                };
                one(self.blocks.button(own("text"), &href, kind, look))
            }
            "image" => {
                let node = self.brick_picture(&settings["image"], self.brick_look(settings));
                let node = node.map(|n| self.blocks.leading(n, &href));
                one(node.map(|n| self.blocks.captioned(n, own("caption"))))
            }
            "image-gallery" | "carousel" => {
                let from = at(settings, &["items", "images"]);
                let pictures: Vec<Node> = list(from)
                    .into_iter()
                    .take(500)
                    .filter_map(|i| self.brick_picture(i, Style::new()))
                    .collect();
                let columns = super::number(&settings["columns"])
                    .unwrap_or(3.0)
                    .clamp(1.0, 8.0) as usize;
                one(self.blocks.gallery(pictures, columns))
            }
            "icon" => {
                one(self
                    .blocks
                    .icon(text_at(settings, &["icon", "icon"]), &href, Style::new()))
            }
            "icon-box" => {
                let mut inside = Vec::new();
                inside.extend(self.blocks.icon(
                    text_at(settings, &["icon", "icon"]),
                    "",
                    Style::new(),
                ));
                inside.extend(self.raw(own("content"), true, &Style::new()));
                one(self.blocks.stack(Style::new(), inside))
            }
            "list" => {
                let lines: Vec<String> = list(&settings["items"])
                    .into_iter()
                    .map(|i| {
                        let words = [
                            text_at(i, &["title"]),
                            text_at(i, &["meta"]),
                            text_at(i, &["description"]),
                        ];
                        words
                            .into_iter()
                            .filter(|w| !w.is_empty())
                            .collect::<Vec<_>>()
                            .join(" – ")
                    })
                    .collect();
                one(self.blocks.list(&lines, "points"))
            }
            "accordion" | "tabs" => {
                let from = if name == "tabs" {
                    &settings["tabs"]
                } else {
                    &settings["accordions"]
                };
                let folds: Vec<Node> = list(from)
                    .into_iter()
                    .take(200)
                    .filter_map(|i| {
                        let inside = self.raw(text_at(i, &["content"]), true, &Style::new());
                        self.blocks.fold(text_at(i, &["title"]), false, inside)
                    })
                    .collect();
                match name {
                    "tabs" => one(self.blocks.tabs(folds)),
                    _ => folds,
                }
            }
            "accordion-nested" => {
                // Each entry is a box whose first box is the title.
                let mut out = Vec::new();
                for item in tree.below(element) {
                    let parts = tree.below(item);
                    let Some((title, rest)) = parts.split_first() else {
                        continue;
                    };
                    let title = words_below(tree, title, 0);
                    let inside = rest
                        .iter()
                        .flat_map(|p| self.brick(tree, p, depth + 2))
                        .collect();
                    out.extend(self.blocks.fold(&title, false, inside));
                }
                out
            }
            "testimonials" => {
                let quotes: Vec<Node> = list(&settings["items"])
                    .into_iter()
                    .take(50)
                    .filter_map(|i| {
                        let by = [text_at(i, &["name"]), text_at(i, &["title"])];
                        let by = by
                            .into_iter()
                            .filter(|b| !b.is_empty())
                            .collect::<Vec<_>>()
                            .join(", ");
                        self.blocks.quote(text_at(i, &["content"]), &by, None)
                    })
                    .collect();
                one(self.blocks.stack(Style::new(), quotes))
            }
            "video" => {
                let url = match own("videoType") {
                    "vimeo" => format!("https://vimeo.com/{}", own("vimeoId")),
                    "media" => text_at(settings, &["media", "url"]).to_owned(),
                    "file" => own("fileUrl").to_owned(),
                    _ => format!(
                        "https://www.youtube.com/watch?v={}",
                        own("ytId").rsplit(['/', '=']).next().unwrap_or("")
                    ),
                };
                one(self.blocks.embed(&url, ""))
            }
            "map" => {
                let address = list(&settings["addresses"])
                    .into_iter()
                    .map(|a| text_at(a, &["address"]))
                    .find(|a| !a.is_empty());
                one(self.blocks.map(address.unwrap_or(own("address"))))
            }
            "divider" => vec![self.blocks.divider()],
            "counter" => {
                let number = format!(
                    "{}{}{}",
                    own("prefix"),
                    id_of(&settings["countTo"]),
                    own("suffix")
                );
                one(self
                    .blocks
                    .text(&markup::escape_text(&number), Some("heading"), Style::new()))
            }
            "social-icons" => {
                let icons: Vec<Node> = list(&settings["icons"])
                    .into_iter()
                    .take(30)
                    .filter_map(|i| {
                        let icon = text_at(i, &["icon", "icon"]).to_owned();
                        let href = Self::brick_link(i);
                        let mut style = Style::new();
                        put(&mut style, "font-size", "24px");
                        self.blocks.icon(&icon, &href, style)
                    })
                    .collect();
                if icons.is_empty() {
                    return Vec::new();
                }
                let mut style = Style::new();
                for (key, value) in [
                    ("display", "flex"),
                    ("flex-wrap", "wrap"),
                    ("gap", "var(--site-space-m)"),
                ] {
                    put(&mut style, key, value);
                }
                vec![self.blocks.node("social-links", style, icons)]
            }
            "form" => {
                let fields = list(&settings["fields"])
                    .into_iter()
                    .take(100)
                    .filter_map(|f| {
                        let kind = kind_of(text_at(f, &["type"]))?;
                        let label = [text_at(f, &["label"]), text_at(f, &["placeholder"])];
                        let label = label.into_iter().find(|l| !l.is_empty()).unwrap_or("");
                        let options = text_at(f, &["options"])
                            .lines()
                            .map(str::to_owned)
                            .collect();
                        Some(field(label, kind, is_on(&f["required"]), options))
                    })
                    .collect();
                one(self.form(text_at(element, &["label"]), fields))
            }
            "search" => vec![self.blocks.node("search", Style::new(), Vec::new())],
            _ => {
                let mut nodes: Vec<Node> = tree
                    .below(element)
                    .into_iter()
                    .flat_map(|c| self.brick(tree, c, depth + 1))
                    .collect();
                for key in ["title", "text", "content", "description"] {
                    nodes.extend(self.raw(own(key), true, &Style::new()));
                }
                let detail = match nodes.is_empty() {
                    true => "There is no block like this one here, and it has no words of its own. It was left out.",
                    false => "There is no block like this one here. Its words and pictures stay.",
                };
                self.blocks.lost(name, detail);
                nodes
            }
        }
    }
}

fn words_below(tree: &Tree<'_>, element: &Value, depth: usize) -> String {
    if depth > 5 {
        return String::new();
    }
    let own = text_at(element, &["settings", "text"]);
    if !own.is_empty() {
        return own.to_owned();
    }
    let below = tree
        .below(element)
        .into_iter()
        .map(|c| words_below(tree, c, depth + 1));
    below
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn spaced_corners(style: &mut Style, radius: &Value) {
    let corner = |name: &str| super::length(&radius[name]);
    if let Some(first) = corner("top") {
        put(style, "border-radius", &first);
    }
    if style.contains_key("border-radius") {
        style.entry("overflow").or_insert(json!("hidden"));
    }
}
