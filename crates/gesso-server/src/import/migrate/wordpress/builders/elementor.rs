//! Elementor. A page is a tree of sections, columns and widgets as JSON in the
//! field `_elementor_data`, with the look of each in its `settings`.

use super::{at, number, sides, text_at, Hidden, Page};
use crate::import::migrate::blocks::{put, Style, Top};
use crate::import::migrate::markup;
use crate::import::migrate::wordpress::forms::{field, is_on, kind_of};
use gesso_core::content::Node;
use serde_json::{json, Value};

/// `{"unit": "px", "size": 20}`
fn size(value: &Value) -> Option<String> {
    let n = number(&value["size"])?;
    let unit = value["unit"].as_str().unwrap_or("px");
    matches!(unit, "px" | "em" | "rem" | "%" | "vh" | "vw").then(|| format!("{n}{unit}"))
}

fn box_of(style: &mut Style, key: &str, value: &Value) {
    let unit = value["unit"].as_str().unwrap_or("px");
    let side = |name: &str| {
        let n = number(&value[name]).or_else(|| value[name].is_string().then_some(0.0));
        n.map(|n| format!("{n}{unit}"))
    };
    let of = [side("top"), side("right"), side("bottom"), side("left")];
    if of
        .iter()
        .any(|s| s.as_deref().is_some_and(|s| !s.starts_with("0")))
    {
        sides(style, key, of);
    }
}

/// What it holds: widgets, or boxes with widgets.
fn children(element: &Value) -> &[Value] {
    element["elements"].as_array().map_or(&[], Vec::as_slice)
}

fn is_outer(element: &Value) -> bool {
    matches!(
        element["elType"].as_str(),
        Some("section" | "container" | "column" | "e-flexbox" | "e-div-block")
    )
}

impl Page<'_> {
    pub(super) fn elementor(&mut self, data: &Value) -> Vec<Top> {
        let elements = data.as_array().map_or(&[] as &[Value], Vec::as_slice);
        elements
            .iter()
            .flat_map(|e| self.elementor_top(e))
            .collect()
    }

    fn elementor_top(&mut self, element: &Value) -> Vec<Top> {
        if !is_outer(element) {
            let nodes = self.elementor_widget(element);
            return nodes.into_iter().map(super::placed).collect();
        }
        let settings = &element["settings"];
        let mut look = self.box_look(settings);
        let Some(hidden) = Hidden::of(
            !text_at(settings, &["hide_desktop"]).is_empty(),
            !text_at(settings, &["hide_tablet"]).is_empty(),
            !text_at(settings, &["hide_mobile"]).is_empty(),
        ) else {
            return Vec::new();
        };
        let Some(node) = self.elementor_box(element) else {
            return Vec::new();
        };
        let is_full = settings["layout"] == "full_width" || settings["content_width"] == "full";
        let width = size(&settings["boxed_width"]).or_else(|| size(&settings["content_width"]));
        let width = match is_full {
            true => "100%".to_owned(),
            false => width.unwrap_or_else(|| "var(--site-width-wide)".into()),
        };
        // The room on the sides is for phones; Elementor leaves it to the theme.
        if let Some(Value::String(all)) = look.remove("padding") {
            let of: Vec<&str> = all.split(' ').collect();
            if let [top, _, bottom, _] = of.as_slice() {
                put(
                    &mut look,
                    "padding",
                    &[*top, "var(--site-gutter)", *bottom].join(" "),
                );
                let small = "var(--site-space-l) var(--site-gutter)";
                put(&mut look, "mobile:padding", small);
            }
        }
        let height = size(&settings["min_height"]).or_else(|| size(&settings["custom_height"]));
        if let Some(height) = height {
            put(&mut look, "min-height", &height);
            for (key, value) in [
                ("display", "flex"),
                ("flex-direction", "column"),
                ("justify-content", "center"),
            ] {
                put(&mut look, key, value);
            }
        }
        let Some(mut band) = self.blocks.band(look, &width, vec![node]) else {
            return Vec::new();
        };
        self.ground_of(&mut band, settings);
        hidden.apply(&mut band.style);
        self.blocks
            .anchor(&band, text_at(settings, &["_element_id"]));
        vec![Top::Band(band)]
    }

    /// Colour, border and space of a box.
    fn box_look(&mut self, settings: &Value) -> Style {
        let mut style = Style::new();
        match text_at(settings, &["background_background"]) {
            "gradient" => {
                let from = self.told_color(settings, "background_color");
                let to = self.told_color(settings, "background_color_b");
                if let (Some(from), Some(to)) = (from, to) {
                    let angle =
                        number(&settings["background_gradient_angle"]["size"]).unwrap_or(180.0);
                    let value = format!("linear-gradient({angle}deg, {from}, {to})");
                    put(&mut style, "background-image", &value);
                }
            }
            _ => {
                if let Some(color) = self.told_color(settings, "background_color") {
                    put(&mut style, "background-color", &color);
                }
            }
        }
        if let Some(color) = self.told_color(settings, "color_text") {
            put(&mut style, "color", &color);
        }
        box_of(&mut style, "padding", &settings["padding"]);
        box_of(&mut style, "border-radius", &settings["border_radius"]);
        if matches!(
            text_at(settings, &["border_border"]),
            "solid" | "dashed" | "dotted" | "double"
        ) {
            put(
                &mut style,
                "border-style",
                text_at(settings, &["border_border"]),
            );
            box_of(&mut style, "border-width", &settings["border_width"]);
            style.entry("border-width").or_insert(json!("1px"));
            if let Some(color) = self.told_color(settings, "border_color") {
                put(&mut style, "border-color", &color);
            }
        }
        if is_on(&settings["box_shadow_box_shadow_type"]) {
            put(&mut style, "box-shadow", "var(--site-shadow-m)");
        }
        style
    }

    /// A colour of the settings, or the name of the site it points at.
    fn told_color(&self, settings: &Value, key: &str) -> Option<String> {
        let global = text_at(settings, &["__globals__", key]);
        if let Some((_, id)) = global.split_once("colors?id=") {
            if let Some(color) = self.blocks.theme.named(&format!("elementor-{id}")) {
                return Some(color);
            }
        }
        self.blocks.theme.color(settings[key].as_str()?)
    }

    fn ground_of(&mut self, node: &mut Node, settings: &Value) {
        let src = text_at(settings, &["background_image", "url"]).to_owned();
        if src.is_empty() || settings["background_background"] == "gradient" {
            return;
        }
        let over = self
            .told_color(settings, "background_overlay_color")
            .map(|color| {
                let share = number(&settings["background_overlay_opacity"]["size"]).unwrap_or(0.5);
                let share = (share.clamp(0.0, 1.0) * 100.0).round();
                format!("color-mix(in srgb, {color} {share}%, transparent)")
            });
        node.style.remove("background-color");
        self.blocks.behind(node, &src, over.as_deref());
    }

    /// What is in a section, column or container, without its own ground.
    fn elementor_box(&mut self, element: &Value) -> Option<Node> {
        let inner = children(element);
        let node = match element["elType"].as_str() {
            Some("section") => self.elementor_columns(inner),
            _ => self.elementor_flex(element),
        };
        node
    }

    fn elementor_columns(&mut self, columns: &[Value]) -> Option<Node> {
        let mut out = Vec::new();
        for column in columns {
            let settings = &column["settings"];
            let share =
                number(&settings["_inline_size"]).or_else(|| number(&settings["_column_size"]));
            if let Some(mut node) = self.elementor_flex(column) {
                node.style.extend(self.box_look(settings));
                self.ground_of(&mut node, settings);
                out.push((share.unwrap_or(100.0 / columns.len() as f64), node));
            }
        }
        self.blocks.columns(Style::new(), out)
    }

    fn elementor_flex(&mut self, element: &Value) -> Option<Node> {
        let settings = &element["settings"];
        let inner = children(element);
        let is_row = matches!(
            text_at(settings, &["flex_direction"]),
            "row" | "row-reverse"
        );
        let is_grid = settings["container_type"] == "grid";
        let mut nodes = Vec::new();
        let mut shares = Vec::new();
        for child in inner {
            let found = self.elementor_inner(child);
            let share = number(&child["settings"]["width"]["size"])
                .filter(|_| child["settings"]["width"]["unit"].as_str().unwrap_or("%") == "%");
            shares.extend(found.iter().map(|_| share));
            nodes.extend(found);
        }
        let mut look = Style::new();
        if let Some(gap) = number(&settings["flex_gap"]["column"])
            .or_else(|| number(&settings["flex_gap"]["size"]))
        {
            let unit = settings["flex_gap"]["unit"].as_str().unwrap_or("px");
            put(&mut look, "gap", &format!("{gap}{unit}"));
        }
        if is_grid {
            let columns = number(&settings["grid_columns_grid"]["size"]).unwrap_or(3.0);
            let columns = columns.clamp(1.0, 8.0) as usize;
            if nodes.len() <= columns {
                return self
                    .blocks
                    .columns(look, nodes.into_iter().map(|n| (1.0, n)).collect());
            }
            put(&mut look, "display", "grid");
            put(
                &mut look,
                "grid-template-columns",
                &format!("repeat({columns}, minmax(0, 1fr))"),
            );
            put(&mut look, "mobile:grid-template-columns", "minmax(0, 1fr)");
            return self.blocks.stack(look, nodes);
        }
        let is_even = shares.iter().all(Option::is_some) && !shares.is_empty();
        if is_row && (is_even || (nodes.len() > 1 && inner.iter().all(is_outer))) {
            let even = 100.0 / nodes.len().max(1) as f64;
            let total: f64 = shares.iter().map(|s| s.unwrap_or(even)).sum();
            if total <= 105.0 {
                let list = shares
                    .iter()
                    .map(|s| s.unwrap_or(even))
                    .zip(nodes)
                    .collect();
                return self.blocks.columns(look, list);
            }
            put(&mut look, "display", "flex");
            put(&mut look, "flex-direction", "row");
            put(&mut look, "flex-wrap", "wrap");
            return self.blocks.stack(look, nodes);
        }
        if is_row {
            put(&mut look, "display", "flex");
            put(&mut look, "flex-direction", "row");
            put(&mut look, "flex-wrap", "wrap");
        }
        for (key, name) in [
            ("justify-content", "flex_justify_content"),
            ("align-items", "flex_align_items"),
        ] {
            put(&mut look, key, text_at(settings, &[name]));
        }
        if nodes.len() == 1 && look.is_empty() && nodes[0].kind == "container" {
            return nodes.pop();
        }
        self.blocks.stack(look, nodes)
    }

    fn elementor_inner(&mut self, element: &Value) -> Vec<Node> {
        if !is_outer(element) {
            return self.elementor_widget(element);
        }
        let Some(mut node) = self.elementor_box(element) else {
            return Vec::new();
        };
        let settings = &element["settings"];
        let look = self.box_look(settings);
        node.style.extend(look);
        self.ground_of(&mut node, settings);
        vec![node]
    }

    fn letters(&self, settings: &Value, color: &str, prefix: &str) -> Style {
        let mut style = Style::new();
        if let Some(color) = self.told_color(settings, color) {
            put(&mut style, "color", &color);
        }
        let align = ["align", "text_align"]
            .iter()
            .find_map(|k| settings[*k].as_str());
        if let Some(align) = align.filter(|a| matches!(*a, "center" | "right" | "end")) {
            put(&mut style, "text-align", align);
        }
        let key = |name: &str| format!("{prefix}typography_{name}");
        if let Some(size) = size(&settings[key("font_size")]) {
            put(&mut style, "font-size", &size);
        }
        if let Some(small) = size(&settings[key("font_size_mobile")]) {
            put(&mut style, "mobile:font-size", &small);
        }
        put(
            &mut style,
            "font-weight",
            text_at(settings, &[&key("font_weight")]),
        );
        put(
            &mut style,
            "text-transform",
            text_at(settings, &[&key("text_transform")]),
        );
        style
    }

    fn elementor_picture(&mut self, image: &Value, style: Style) -> Option<Node> {
        let id = image["id"]
            .as_u64()
            .or_else(|| image["id"].as_str()?.parse().ok());
        let src = text_at(image, &["url"]);
        // Shown while nobody has chosen a picture.
        if src.ends_with("/elementor/assets/images/placeholder.png") {
            return None;
        }
        self.picture(id, src, text_at(image, &["alt"]), style)
    }

    fn led(&mut self, node: Node, link: &Value) -> Node {
        match text_at(link, &["url"]) {
            "" | "#" => node,
            href => self.blocks.leading(node, href),
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm for each widget")]
    fn elementor_widget(&mut self, element: &Value) -> Vec<Node> {
        let name = element["widgetType"].as_str().unwrap_or("");
        let settings = &element["settings"];
        let Some(hidden) = Hidden::of(
            !text_at(settings, &["hide_desktop"]).is_empty(),
            !text_at(settings, &["hide_tablet"]).is_empty(),
            !text_at(settings, &["hide_mobile"]).is_empty(),
        ) else {
            return Vec::new();
        };
        let own = |key: &str| text_at(settings, &[key]);
        let one = |node: Option<Node>| node.into_iter().collect::<Vec<_>>();
        let list = |key: &str| {
            settings[key]
                .as_array()
                .map_or(&[] as &[Value], Vec::as_slice)
        };
        let mut nodes = match name {
            "heading" | "animated-headline" | "theme-post-title" | "text-path" => {
                let title = match name {
                    "animated-headline" => format!(
                        "{} {} {}",
                        own("before_text"),
                        own("highlighted_text"),
                        own("after_text")
                    ),
                    "text-path" => own("text").to_owned(),
                    _ => own("title").to_owned(),
                };
                let look = self.letters(settings, "title_color", "");
                let level = crate::import::migrate::blocks::level_of(own("header_size"));
                let node = match (level, own("header_size")) {
                    (None, "div" | "span" | "p") => self.blocks.text(&title, None, look),
                    (level, _) => self.blocks.heading(level.unwrap_or(2), &title, look),
                };
                one(node.map(|n| self.led(n, &settings["link"])))
            }
            "text-editor" | "html" | "shortcode" | "theme-post-content" => {
                let source = ["editor", "html", "shortcode"]
                    .iter()
                    .find_map(|k| settings[*k].as_str());
                let look = self.letters(settings, "text_color", "");
                self.raw(source.unwrap_or(""), name != "html", &look)
            }
            "image" | "theme-site-logo" | "theme-post-featured-image" => {
                let mut look = Style::new();
                if let Some(width) = size(&settings["width"]) {
                    put(&mut look, "width", &width);
                }
                box_of(&mut look, "border-radius", &settings["image_border_radius"]);
                match own("align") {
                    "center" => put(&mut look, "margin", "0 auto"),
                    "right" => put(&mut look, "margin", "0 0 0 auto"),
                    _ => {}
                }
                let node = self.elementor_picture(&settings["image"], look);
                let node = node.map(|n| self.led(n, &settings["link"]));
                let caption = if own("caption_source") == "custom" {
                    own("caption")
                } else {
                    ""
                };
                one(node.map(|n| self.blocks.captioned(n, caption)))
            }
            "button" | "form-button" => {
                let mut look = Style::new();
                if let Some(color) = self.told_color(settings, "background_color") {
                    put(&mut look, "background-color", &color);
                }
                if let Some(color) = self.told_color(settings, "button_text_color") {
                    put(&mut look, "color", &color);
                }
                box_of(&mut look, "border-radius", &settings["border_radius"]);
                box_of(&mut look, "padding", &settings["text_padding"]);
                match own("align") {
                    "center" => put(&mut look, "align-self", "center"),
                    "right" => put(&mut look, "align-self", "flex-end"),
                    "justify" => put(&mut look, "align-self", "stretch"),
                    _ => {}
                }
                let href = text_at(settings, &["link", "url"]).to_owned();
                one(self.blocks.button(own("text"), &href, "main", look))
            }
            "icon" => one(self.elementor_icon(settings, "selected_icon")),
            "icon-box" | "image-box" | "call-to-action" | "flip-box" => {
                let mut inside = Vec::new();
                inside.extend(match name {
                    "image-box" => self.elementor_picture(&settings["image"], Style::new()),
                    "call-to-action" => self.elementor_picture(&settings["bg_image"], Style::new()),
                    _ => self.elementor_icon(settings, "selected_icon"),
                });
                let said = |keys: &[&str]| {
                    let found = keys.iter().map(|k| own(k)).find(|v| !v.is_empty());
                    found.unwrap_or("").to_owned()
                };
                let mut look = Style::new();
                if let Some(color) = self.told_color(settings, "title_color") {
                    put(&mut look, "color", &color);
                }
                let level =
                    crate::import::migrate::blocks::level_of(own("title_size")).unwrap_or(3);
                let title = said(&["title_text", "title", "title_text_a"]);
                let title = self.blocks.heading(level, &title, look);
                inside.extend(title.map(|t| self.led(t, &settings["link"])));
                let words = said(&["description_text", "description", "description_text_a"]);
                inside.extend(self.raw(&words, true, &Style::new()));
                if name == "flip-box" {
                    inside.extend(
                        self.blocks
                            .heading(level, own("title_text_b"), Style::new()),
                    );
                    inside.extend(self.raw(own("description_text_b"), true, &Style::new()));
                }
                let label = said(&["button", "button_text"]);
                let href = text_at(settings, &["link", "url"]).to_owned();
                if !label.is_empty() {
                    inside.extend(self.blocks.button(&label, &href, "main", Style::new()));
                }
                let mut look = Style::new();
                put(&mut look, "gap", "var(--site-space-s)");
                if own("position") != "left" && own("position") != "right" {
                    let align = if own("text_align").is_empty() {
                        "center"
                    } else {
                        own("text_align")
                    };
                    put(&mut look, "text-align", align);
                }
                one(self.blocks.stack(look, inside))
            }
            "icon-list" | "price-list" => {
                let lines: Vec<String> = match name {
                    "icon-list" => list("icon_list")
                        .iter()
                        .map(|i| {
                            let text = text_at(i, &["text"]);
                            match text_at(i, &["link", "url"]) {
                                "" => text.to_owned(),
                                href => {
                                    format!("<a href=\"{}\">{text}</a>", markup::escape_attr(href))
                                }
                            }
                        })
                        .collect(),
                    _ => list("price_list")
                        .iter()
                        .map(|i| {
                            let about = text_at(i, &["item_description"]);
                            let about = if about.is_empty() {
                                String::new()
                            } else {
                                format!("<br>{about}")
                            };
                            format!(
                                "<strong>{}</strong> {}{about}",
                                text_at(i, &["title"]),
                                text_at(i, &["price"])
                            )
                        })
                        .collect(),
                };
                let has_ticks = list("icon_list").iter().any(|i| {
                    i["selected_icon"]["value"]
                        .as_str()
                        .is_some_and(|v| v.contains("check"))
                });
                let marks = match (name, has_ticks) {
                    ("price-list", _) => "none",
                    (_, true) => "ticks",
                    _ => "points",
                };
                one(self.blocks.list(&lines, marks))
            }
            "testimonial" => {
                let by = [own("testimonial_name"), own("testimonial_job")];
                let by = by
                    .into_iter()
                    .filter(|b| !b.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut round = Style::new();
                for (key, value) in [
                    ("width", "60px"),
                    ("border-radius", "var(--site-radius-full)"),
                ] {
                    put(&mut round, key, value);
                }
                let picture = self.elementor_picture(&settings["testimonial_image"], round);
                one(self.blocks.quote(own("testimonial_content"), &by, picture))
            }
            "testimonial-carousel" | "reviews" => {
                let quotes: Vec<Node> = list("slides")
                    .iter()
                    .take(50)
                    .filter_map(|s| {
                        let by = [text_at(s, &["name"]), text_at(s, &["title"])];
                        let by = by
                            .into_iter()
                            .filter(|b| !b.is_empty())
                            .collect::<Vec<_>>()
                            .join(", ");
                        self.blocks.quote(text_at(s, &["content"]), &by, None)
                    })
                    .collect();
                self.blocks.lost(
                    name,
                    "It moved by itself. Its quotes stand below each other now.",
                );
                one(self.blocks.stack(Style::new(), quotes))
            }
            "accordion" | "toggle" => list("tabs")
                .iter()
                .take(200)
                .filter_map(|tab| {
                    let inside = self.raw(text_at(tab, &["tab_content"]), true, &Style::new());
                    self.blocks
                        .fold(text_at(tab, &["tab_title"]), false, inside)
                })
                .collect(),
            "tabs" => {
                let tabs = list("tabs")
                    .iter()
                    .take(50)
                    .filter_map(|tab| {
                        let inside = self.raw(text_at(tab, &["tab_content"]), true, &Style::new());
                        self.blocks
                            .fold(text_at(tab, &["tab_title"]), false, inside)
                    })
                    .collect();
                one(self.blocks.tabs(tabs))
            }
            "nested-accordion" | "nested-tabs" => {
                let key = if name == "nested-tabs" {
                    "tabs"
                } else {
                    "items"
                };
                let title = if name == "nested-tabs" {
                    "tab_title"
                } else {
                    "item_title"
                };
                let tabs: Vec<Node> = list(key)
                    .iter()
                    .zip(children(element))
                    .take(200)
                    .filter_map(|(tab, inner)| {
                        let inside = self.elementor_inner(inner);
                        self.blocks.fold(text_at(tab, &[title]), false, inside)
                    })
                    .collect();
                match name {
                    "nested-tabs" => one(self.blocks.tabs(tabs)),
                    _ => tabs,
                }
            }
            "image-gallery" | "image-carousel" | "gallery" | "media-carousel" => {
                let from = ["wp_gallery", "carousel", "gallery", "slides"]
                    .iter()
                    .map(|k| list(k))
                    .find(|l| !l.is_empty())
                    .unwrap_or(&[]);
                let pictures: Vec<Node> = from
                    .iter()
                    .take(500)
                    .filter_map(|i| {
                        let image = if i["image"].is_object() {
                            &i["image"]
                        } else {
                            i
                        };
                        self.elementor_picture(image, Style::new())
                    })
                    .collect();
                if name.ends_with("carousel") {
                    self.blocks.lost(
                        name,
                        "It moved by itself. Its pictures stand next to each other now.",
                    );
                }
                let columns = number(&settings["gallery_columns"])
                    .or_else(|| number(&settings["slides_to_show"]));
                one(self
                    .blocks
                    .gallery(pictures, columns.unwrap_or(4.0).clamp(1.0, 8.0) as usize))
            }
            "slides" => {
                self.blocks.lost(
                    name,
                    "It moved by itself. Its slides stand below each other now.",
                );
                let slides: Vec<Node> = list("slides")
                    .iter()
                    .take(30)
                    .filter_map(|s| {
                        let mut inside = Vec::new();
                        inside.extend(self.blocks.heading(
                            2,
                            text_at(s, &["heading"]),
                            Style::new(),
                        ));
                        inside.extend(self.raw(text_at(s, &["description"]), true, &Style::new()));
                        let href = text_at(s, &["link", "url"]).to_owned();
                        inside.extend(self.blocks.button(
                            text_at(s, &["button_text"]),
                            &href,
                            "main",
                            Style::new(),
                        ));
                        let mut look = Style::new();
                        put(
                            &mut look,
                            "padding",
                            "var(--site-space-xxl) var(--site-space-l)",
                        );
                        if let Some(color) = self.told_color(s, "background_color") {
                            put(&mut look, "background-color", &color);
                        }
                        let mut node = self.blocks.stack(look, inside)?;
                        let src = text_at(s, &["background_image", "url"]).to_owned();
                        if !src.is_empty() {
                            put(&mut node.style, "color", "#ffffff");
                            self.blocks
                                .behind(&mut node, &src, Some("rgba(0, 0, 0, 0.4)"));
                        }
                        Some(node)
                    })
                    .collect();
                one(self.blocks.stack(Style::new(), slides))
            }
            "video" => {
                let keys = [
                    "youtube_url",
                    "vimeo_url",
                    "dailymotion_url",
                    "external_url",
                ];
                let kind = own("video_type");
                let named = keys
                    .iter()
                    .find(|k| k.starts_with(kind) && !kind.is_empty())
                    .map(|k| own(k));
                let url = named.filter(|u| !u.is_empty());
                let url = url.or_else(|| {
                    Some(text_at(settings, &["hosted_url", "url"])).filter(|u| !u.is_empty())
                });
                let url = url.or_else(|| keys.iter().map(|k| own(k)).find(|u| !u.is_empty()));
                match url.map(|url| (url, self.blocks.embed(url, own("title")))) {
                    Some((_, Some(node))) => vec![node],
                    Some((url, None)) => {
                        let link = format!("<a href=\"{0}\">{0}</a>", markup::escape_attr(url));
                        one(self.blocks.text(&link, None, Style::new()))
                    }
                    None => Vec::new(),
                }
            }
            "google_maps" => one(self.blocks.map(own("address"))),
            "divider" => vec![self.blocks.divider()],
            "spacer" => {
                let height = size(&settings["space"]).unwrap_or_else(|| "50px".into());
                one(self.blocks.space(&height))
            }
            "social-icons" => {
                let icons: Vec<Node> = list("social_icon_list")
                    .iter()
                    .take(30)
                    .filter_map(|i| {
                        let icon = text_at(i, &["social_icon", "value"]).to_owned();
                        let href = text_at(i, &["link", "url"]).to_owned();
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
            "counter" | "progress" => {
                let (number, title) = match name {
                    "counter" => {
                        let end = &settings["ending_number"];
                        let end = end
                            .as_str()
                            .map(str::to_owned)
                            .unwrap_or_else(|| match end {
                                Value::Number(n) => n.to_string(),
                                _ => String::new(),
                            });
                        (
                            format!("{}{end}{}", own("prefix"), own("suffix")),
                            own("title"),
                        )
                    }
                    _ => {
                        let share = super::number(&settings["percent"]["size"]);
                        (
                            share.map_or(String::new(), |n| format!("{n}%")),
                            own("title"),
                        )
                    }
                };
                let mut inside = Vec::new();
                inside.extend(self.blocks.text(
                    &markup::escape_text(&number),
                    Some("heading"),
                    Style::new(),
                ));
                inside.extend(self.blocks.text(title, None, Style::new()));
                let mut look = Style::new();
                put(&mut look, "text-align", "center");
                put(&mut look, "gap", "var(--site-space-xs)");
                one(self.blocks.stack(look, inside))
            }
            "alert" => {
                let mut inside = Vec::new();
                let title = format!("<strong>{}</strong>", own("alert_title"));
                inside.extend(self.blocks.text(&title, None, Style::new()));
                inside.extend(self.raw(own("alert_description"), true, &Style::new()));
                let mut look = Style::new();
                put(&mut look, "padding", "var(--site-space-m)");
                put(&mut look, "background-color", "var(--site-surface)");
                one(self.blocks.stack(look, inside))
            }
            "price-table" => {
                let mut inside = Vec::new();
                inside.extend(self.blocks.heading(3, own("heading"), Style::new()));
                inside.extend(
                    self.blocks
                        .text(own("sub_heading"), Some("small"), Style::new()),
                );
                let sign = match own("currency_symbol") {
                    "dollar" => "$",
                    "euro" => "€",
                    "pound" => "£",
                    "custom" => own("currency_symbol_custom"),
                    _ => "",
                };
                let price = format!("{sign}{} {}", own("price"), own("period"));
                inside.extend(self.blocks.text(&price, Some("heading"), Style::new()));
                let lines: Vec<String> = list("features_list")
                    .iter()
                    .map(|f| text_at(f, &["item_text"]).to_owned())
                    .collect();
                inside.extend(self.blocks.list(&lines, "ticks"));
                let href = text_at(settings, &["link", "url"]).to_owned();
                inside.extend(
                    self.blocks
                        .button(own("button_text"), &href, "main", Style::new()),
                );
                inside.extend(self.blocks.text(
                    own("footer_additional_info"),
                    Some("small"),
                    Style::new(),
                ));
                one(self.blocks.stack(Style::new(), inside))
            }
            "blockquote" => {
                one(self
                    .blocks
                    .quote(own("blockquote_content"), own("author_name"), None))
            }
            "form" => {
                let fields = list("form_fields")
                    .iter()
                    .take(100)
                    .filter_map(|f| {
                        let kind = kind_of(text_at(f, &["field_type"]))?;
                        let label = [text_at(f, &["field_label"]), text_at(f, &["placeholder"])];
                        let label = label.into_iter().find(|l| !l.is_empty()).unwrap_or("");
                        let label = match text_at(f, &["acceptance_text"]) {
                            "" => label,
                            text => text,
                        };
                        let options = text_at(f, &["field_options"]).lines();
                        let options = options
                            .map(|o| o.split('|').next().unwrap_or("").to_owned())
                            .collect();
                        Some(field(label, kind, is_on(&f["required"]), options))
                    })
                    .collect();
                one(self.form(own("form_name"), fields))
            }
            "global" | "template" => {
                let id = &settings["template_id"];
                let id = element["templateID"]
                    .as_u64()
                    .or_else(|| number(id).map(|n| n as u64));
                let templates = self.templates;
                let tree = id
                    .and_then(|id| templates.get(&id))
                    .filter(|_| self.nested < 4);
                if let Some(Value::Array(inner)) = tree {
                    self.nested += 1;
                    let nodes = inner.iter().flat_map(|e| self.elementor_inner(e)).collect();
                    self.nested -= 1;
                    nodes
                } else {
                    self.blocks
                        .lost(name, "It shows a template that the export does not have.");
                    Vec::new()
                }
            }
            "search-form" | "search" => vec![self.blocks.node("search", Style::new(), Vec::new())],
            "theme-post-excerpt" | "menu-anchor" | "read-more" => Vec::new(),
            _ => self.elementor_unknown(name, settings),
        };
        for node in &mut nodes {
            hidden.apply(&mut node.style);
        }
        if let Some(first) = nodes.first() {
            self.blocks.anchor(first, own("_element_id"));
        }
        nodes
    }

    fn elementor_icon(&mut self, settings: &Value, key: &str) -> Option<Node> {
        let name = text_at(settings, &[key, "value"]);
        let name = if name.is_empty() {
            text_at(settings, &["icon"])
        } else {
            name
        };
        let mut style = Style::new();
        if let Some(color) = self.told_color(settings, "primary_color") {
            put(&mut style, "color", &color);
        }
        if let Some(size) = size(&settings["size"]).or_else(|| size(&settings["icon_size"])) {
            put(&mut style, "font-size", &size);
        }
        self.blocks.icon(name, "", style)
    }

    /// A widget of a plugin: its longer texts and its pictures, in their order.
    fn elementor_unknown(&mut self, name: &str, settings: &Value) -> Vec<Node> {
        let mut out = Vec::new();
        if let Value::Object(map) = settings {
            for (key, value) in map.iter().take(400) {
                let is_look = [
                    "_",
                    "typography",
                    "color",
                    "align",
                    "background",
                    "css",
                    "motion",
                ];
                if is_look.iter().any(|w| key.starts_with(w)) {
                    continue;
                }
                if at(value, &["url"]).is_string() && value["id"].is_number() {
                    out.extend(self.elementor_picture(value, Style::new()));
                    continue;
                }
                let is_said = [
                    "title",
                    "text",
                    "content",
                    "description",
                    "heading",
                    "caption",
                    "editor",
                ];
                let Some(text) = value
                    .as_str()
                    .filter(|_| is_said.iter().any(|w| key.contains(w)))
                else {
                    continue;
                };
                let is_text = text.contains(' ') || text.contains('<');
                if is_text {
                    out.extend(self.raw(text, true, &Style::new()));
                }
            }
        }
        let detail = match out.is_empty() {
            true => "There is no block like this one here, and it has no words of its own. It was left out.",
            false => "There is no block like this one here. Its words and pictures stay.",
        };
        self.blocks.lost(name, detail);
        out
    }
}
