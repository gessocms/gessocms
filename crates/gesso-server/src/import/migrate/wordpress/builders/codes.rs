//! Builders that write their pages as shortcodes: Divi (`[et_pb_…]`) and
//! WPBakery (`[vc_…]`), whose modules hold each other like elements.

use super::{sides, Hidden, Page};
use crate::import::migrate::blocks::{level_of, put, Style, Top};
use crate::import::migrate::markup;
use crate::import::migrate::slug::percent_decode;
use crate::import::migrate::wordpress::forms::{field, kind_of};
use crate::import::migrate::wordpress::shortcodes::{self, Code};
use gesso_core::content::Node;
use serde_json::json;

const MAX_DEPTH: usize = 40;

enum Item<'a> {
    Text(&'a str),
    Module(Module<'a>),
}

struct Module<'a> {
    code: Code<'a>,
    source: &'a str,
    inner: Vec<Item<'a>>,
}

impl<'a> Module<'a> {
    fn modules(&self) -> impl Iterator<Item = &Module<'a>> {
        self.inner.iter().filter_map(|item| match item {
            Item::Module(module) => Some(module),
            Item::Text(_) => None,
        })
    }

    /// A setting as people typed it.
    fn told(&self, keys: &[&str]) -> String {
        let raw = self.code.attr(keys).unwrap_or("");
        match raw.contains('%') {
            // Brackets and quotes would end the shortcode.
            true => raw
                .replace("%22", "\"")
                .replace("%91", "[")
                .replace("%93", "]")
                .replace("%92", "\\"),
            false => raw.to_owned(),
        }
    }

    fn is_on(&self, key: &str) -> bool {
        matches!(self.code.attr(&[key]), Some("on" | "true" | "yes" | "1"))
    }
}

pub fn is_drawn(content: &str) -> bool {
    ["[et_pb_section", "[vc_row", "[vc_section"]
        .iter()
        .any(|start| content.contains(start))
}

fn is_module(name: &str) -> bool {
    name.starts_with("et_pb_") || name.starts_with("vc_")
}

struct Open<'a> {
    module: Module<'a>,
    from: usize,
}

fn parse(source: &str) -> Vec<Item<'_>> {
    let last = shortcodes::closings(source);
    let mut top = Vec::new();
    let mut open: Vec<Open<'_>> = Vec::new();
    let (mut at, mut shown) = (0, 0);
    while let Some(start) = source[at..].find('[').map(|i| at + i) {
        at = start + 1;
        let rest = &source[start..];
        if let Some(name) = shortcodes::closing(rest).filter(|name| is_module(name)) {
            let after = start + name.len() + 3;
            say(&mut open, &mut top, &source[shown..start]);
            if let Some(depth) = open.iter().rposition(|o| o.module.code.name == name) {
                while open.len() > depth {
                    close(&mut open, &mut top, source, start);
                }
            }
            (at, shown) = (after, after);
            continue;
        }
        if !rest.starts_with("[et_pb_") && !rest.starts_with("[vc_") {
            continue;
        }
        let Some(code) = shortcodes::parse(rest) else {
            continue;
        };
        say(&mut open, &mut top, &source[shown..start]);
        let after = start + code.len;
        (at, shown) = (after, after);
        let holds = !code.self_closing && last.get(code.name).is_some_and(|end| *end > start);
        let module = Module {
            code,
            source: "",
            inner: Vec::new(),
        };
        if holds && open.len() < MAX_DEPTH {
            open.push(Open {
                module,
                from: after,
            });
        } else {
            let into = open.last_mut().map_or(&mut top, |o| &mut o.module.inner);
            into.push(Item::Module(module));
        }
    }
    say(&mut open, &mut top, &source[shown..]);
    while !open.is_empty() {
        close(&mut open, &mut top, source, source.len());
    }
    top
}

fn say<'a>(open: &mut [Open<'a>], top: &mut Vec<Item<'a>>, text: &'a str) {
    if !text.trim().is_empty() {
        let into = open.last_mut().map_or(top, |o| &mut o.module.inner);
        into.push(Item::Text(text));
    }
}

fn close<'a>(open: &mut Vec<Open<'a>>, top: &mut Vec<Item<'a>>, source: &'a str, end: usize) {
    if let Some(mut done) = open.pop() {
        done.module.source = source.get(done.from..end).unwrap_or("");
        let into = open.last_mut().map_or(top, |o| &mut o.module.inner);
        into.push(Item::Module(done.module));
    }
}

/// `1_3` and `1/3` as parts of a hundred.
fn share(raw: &str) -> Option<f64> {
    let (a, b) = raw.split_once(['_', '/'])?;
    let (a, b) = (a.trim().parse::<f64>().ok()?, b.trim().parse::<f64>().ok()?);
    (b > 0.0 && a > 0.0 && a <= b).then(|| a / b * 100.0)
}

/// The parts of `url:https%3A%2F%2F…|title:Read%20on`.
fn packed(raw: &str, key: &str) -> String {
    let part = raw
        .split('|')
        .find_map(|p| p.strip_prefix(key)?.strip_prefix(':'));
    percent_decode(part.unwrap_or("")).trim().to_owned()
}

fn link_of(raw: &str) -> String {
    match raw.contains("url:") {
        true => packed(raw, "url"),
        false => raw.to_owned(),
    }
}

/// `IyMgIDxwPg==`: WPBakery keeps raw HTML this way.
fn unpacked(raw: &str) -> String {
    use base64::Engine;
    let raw = raw.trim().trim_start_matches("#E-8_");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(raw)
        .unwrap_or_default();
    let text = String::from_utf8(bytes).unwrap_or_default();
    percent_decode(&text).into_owned()
}

/// What is behind and around a module.
#[derive(Default)]
struct Look {
    style: Style,
    picture: String,
    over: Option<String>,
}

impl Page<'_> {
    pub(super) fn codes(&mut self, content: &str) -> Vec<Top> {
        let items = parse(content);
        let mut out = Vec::new();
        for item in &items {
            match item {
                Item::Text(text) => {
                    let nodes = self.raw(text, true, &Style::new());
                    out.extend(nodes.into_iter().map(Top::Loose));
                }
                Item::Module(module) => out.extend(self.code_top(module)),
            }
        }
        out
    }

    fn code_top(&mut self, module: &Module<'_>) -> Vec<Top> {
        let is_band = matches!(
            module.code.name,
            "et_pb_section" | "vc_section" | "vc_row" | "et_pb_row"
        );
        if !is_band {
            return self.module(module).into_iter().map(super::placed).collect();
        }
        let look = self.module_look(module);
        let Some(hidden) = hidden_of(module) else {
            return Vec::new();
        };
        // A section of rows with colours of their own is as many bands.
        let has_own = look.style.contains_key("background-color")
            || look.style.contains_key("background-image")
            || !look.picture.is_empty();
        if module.code.name == "vc_section" && !has_own {
            let bands = module.modules().flat_map(|m| self.code_top(m)).collect();
            return bands;
        }
        let nodes = match module.code.name {
            "vc_row" | "et_pb_row" => self.code_columns(module).into_iter().collect(),
            _ => self.code_inside(module),
        };
        let mut style = look.style;
        if let Some(padding) = style.remove("padding").as_ref().and_then(|p| p.as_str()) {
            let of: Vec<&str> = padding.split(' ').collect();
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
        let width = "var(--site-width-wide)";
        let Some(mut band) = self.blocks.band(style, width, nodes) else {
            return Vec::new();
        };
        if !look.picture.is_empty() {
            self.blocks
                .behind(&mut band, &look.picture, look.over.as_deref());
        }
        hidden.apply(&mut band.style);
        self.blocks
            .anchor(&band, &module.told(&["module_id", "el_id"]));
        vec![Top::Band(band)]
    }

    fn code_color(&self, raw: &str) -> Option<String> {
        let theme = self.blocks.theme;
        match raw.starts_with("gcid-") {
            true => theme.named(&format!("divi-{raw}")),
            false => theme.color(raw),
        }
    }

    fn module_look(&mut self, module: &Module<'_>) -> Look {
        let mut look = Look::default();
        let color = module.told(&["background_color"]);
        let is_used = module.code.attr(&["use_background_color"]) != Some("off");
        if let Some(color) = self.code_color(&color).filter(|_| is_used) {
            put(&mut look.style, "background-color", &color);
        }
        if module.is_on("use_background_color_gradient") {
            let stops = module.told(&["background_color_gradient_stops"]);
            let from = module.told(&["background_color_gradient_start"]);
            let to = module.told(&["background_color_gradient_end"]);
            let stops = match stops.is_empty() {
                true => format!("{from}, {to}"),
                false => stops.replace('|', ", "),
            };
            let turn = module.told(&["background_color_gradient_direction"]);
            let turn = if turn.is_empty() {
                "180deg".to_owned()
            } else {
                turn
            };
            put(
                &mut look.style,
                "background-image",
                &format!("linear-gradient({turn}, {stops})"),
            );
        }
        look.picture = module.told(&["background_image"]);
        let padding = module.told(&["custom_padding"]);
        if !padding.is_empty() {
            let mut of = padding.split('|').map(|side| match side.trim() {
                "" => Some("0px".to_owned()),
                side => Some(side.to_owned()),
            });
            let of = [of.next(), of.next(), of.next(), of.next()]
                .map(|s| s.flatten().or_else(|| Some("0px".into())));
            sides(&mut look.style, "padding", of);
        }
        if module.code.attr(&["background_layout"]) == Some("dark") {
            put(&mut look.style, "color", "#ffffff");
        }
        self.css_of(&module.told(&["css"]), &mut look);
        look
    }

    /// `.vc_custom_1{background-color: #fff !important;}`
    fn css_of(&mut self, css: &str, look: &mut Look) {
        let Some(body) = css.split_once('{').and_then(|(_, r)| r.split_once('}')) else {
            return;
        };
        for part in body.0.split(';').take(60) {
            let Some((key, value)) = part.split_once(':') else {
                continue;
            };
            let value = value.replace("!important", "");
            let (key, value) = (key.trim(), value.trim());
            if let Some((before, rest)) = value.split_once("url(") {
                let url = rest
                    .split(')')
                    .next()
                    .unwrap_or("")
                    .trim_matches(['"', '\'']);
                url.split("?id=")
                    .next()
                    .unwrap_or("")
                    .clone_into(&mut look.picture);
                if let Some(color) = self.blocks.theme.color(before) {
                    put(&mut look.style, "background-color", &color);
                }
                continue;
            }
            match key {
                "background" | "background-color" | "border-color" => {
                    if let Some(color) = self.blocks.theme.color(value) {
                        let key = if key == "background" {
                            "background-color"
                        } else {
                            key
                        };
                        put(&mut look.style, key, &color);
                    }
                }
                _ if key.starts_with("margin") => {}
                _ => put(&mut look.style, key, value),
            }
        }
        let side = |s: &str| {
            look.style
                .get(&format!("padding-{s}"))
                .and_then(|v| v.as_str())
                .map(str::to_owned)
        };
        let of = [side("top"), side("right"), side("bottom"), side("left")];
        if of[0].is_some() && of[2].is_some() {
            let of = of.map(|s| s.or_else(|| Some("0px".into())));
            for s in ["top", "right", "bottom", "left"] {
                look.style.remove(&format!("padding-{s}"));
            }
            sides(&mut look.style, "padding", of);
        }
    }

    fn code_columns(&mut self, row: &Module<'_>) -> Option<Node> {
        let is_column =
            |m: &&Module<'_>| m.code.name.contains("column") && !m.code.name.ends_with("_text");
        let total = row.modules().filter(is_column).count().max(1) as f64;
        let mut columns = Vec::new();
        for column in row.modules().filter(is_column) {
            let share = share(&column.told(&["type", "width"])).unwrap_or(100.0 / total);
            let look = self.module_look(column);
            let nodes = self.code_inside(column);
            let node = self.blocks.stack(look.style, nodes);
            let mut node =
                node.unwrap_or_else(|| self.blocks.node("container", Style::new(), Vec::new()));
            if !look.picture.is_empty() {
                self.blocks
                    .behind(&mut node, &look.picture, look.over.as_deref());
            }
            columns.push((share, node));
        }
        if columns.is_empty() {
            let nodes = self.code_inside(row);
            return self.blocks.stack(Style::new(), nodes);
        }
        if columns.iter().all(|(_, n)| n.children.is_empty()) {
            return None;
        }
        self.blocks.columns(Style::new(), columns)
    }

    fn code_inside(&mut self, module: &Module<'_>) -> Vec<Node> {
        let mut out = Vec::new();
        for item in &module.inner {
            match item {
                Item::Text(text) => out.extend(self.raw(text, true, &Style::new())),
                Item::Module(module) => out.extend(self.module(module)),
            }
        }
        out
    }

    fn code_picture(&mut self, module: &Module<'_>, keys: &[&str], style: Style) -> Option<Node> {
        let raw = module.told(keys);
        let id = raw.split(',').next().and_then(|id| id.trim().parse().ok());
        let src = if id.is_some() { "" } else { raw.as_str() };
        let alt = module.told(&["alt"]);
        self.picture(id, src, &alt, style)
    }

    fn code_gallery(&mut self, module: &Module<'_>, keys: &[&str]) -> Option<Node> {
        let ids = module.code.ids(keys);
        let pictures: Vec<Node> = ids
            .iter()
            .filter_map(|id| self.picture(Some(*id), "", "", Style::new()))
            .collect();
        self.blocks.gallery(pictures, 4)
    }

    /// Letters of Divi modules.
    fn code_letters(&self, module: &Module<'_>, part: &str) -> Style {
        let mut style = Style::new();
        let color = module.told(&[&format!("{part}_text_color")]);
        if let Some(color) = self.code_color(&color) {
            put(&mut style, "color", &color);
        }
        put(
            &mut style,
            "font-size",
            &module.told(&[&format!("{part}_font_size")]),
        );
        put(
            &mut style,
            "mobile:font-size",
            &module.told(&[&format!("{part}_font_size_phone")]),
        );
        let align = module.told(&[&format!("{part}_text_align"), "text_orientation"]);
        if matches!(align.as_str(), "center" | "right") {
            put(&mut style, "text-align", &align);
        }
        style
    }

    #[allow(clippy::too_many_lines, reason = "one arm for each module")]
    fn module(&mut self, module: &Module<'_>) -> Vec<Node> {
        let name = module.code.name;
        let one = |node: Option<Node>| node.into_iter().collect::<Vec<_>>();
        let Some(hidden) = hidden_of(module) else {
            return Vec::new();
        };
        let told = |keys: &[&str]| module.told(keys);
        let title = || markup::escape_text(&module.told(&["title"]));
        let mut nodes = match name {
            "et_pb_row" | "et_pb_row_inner" | "vc_row" | "vc_row_inner" => {
                let look = self.module_look(module);
                let node = self.code_columns(module);
                one(node.map(|mut node| {
                    node.style.extend(look.style);
                    if !look.picture.is_empty() {
                        self.blocks
                            .behind(&mut node, &look.picture, look.over.as_deref());
                    }
                    node
                }))
            }
            "et_pb_section" | "vc_section" | "et_pb_column" | "et_pb_column_inner"
            | "vc_column" | "vc_column_inner" => {
                let nodes = self.code_inside(module);
                one(self.blocks.stack(Style::new(), nodes))
            }
            "et_pb_text"
            | "vc_column_text"
            | "vc_message"
            | "et_pb_code"
            | "et_pb_fullwidth_code" => {
                let mut look = self.module_look(module).style;
                look.extend(self.code_letters(module, "text"));
                if look.contains_key("background-color") {
                    look.entry("padding")
                        .or_insert(json!("var(--site-space-m)"));
                }
                self.raw(module.source, true, &look)
            }
            "et_pb_heading" => {
                let level = level_of(&told(&["title_level"])).unwrap_or(2);
                let look = self.code_letters(module, "title");
                one(self.blocks.heading(level, &title(), look))
            }
            "vc_custom_heading" => {
                let font = told(&["font_container"]);
                let mut look = Style::new();
                let align = packed(&font, "text_align");
                if matches!(align.as_str(), "center" | "right") {
                    put(&mut look, "text-align", &align);
                }
                if let Some(color) = self.blocks.theme.color(&packed(&font, "color")) {
                    put(&mut look, "color", &color);
                }
                put(&mut look, "font-size", &packed(&font, "font_size"));
                let tag = packed(&font, "tag");
                let text = markup::escape_text(&told(&["text"]));
                let node = match level_of(&tag) {
                    None if matches!(tag.as_str(), "p" | "div") => {
                        self.blocks.text(&text, None, look)
                    }
                    level => self.blocks.heading(level.unwrap_or(2), &text, look),
                };
                let href = link_of(&told(&["link"]));
                one(node.map(|n| self.blocks.leading(n, &href)))
            }
            "et_pb_image" | "et_pb_fullwidth_image" | "vc_single_image" => {
                let mut look = Style::new();
                match told(&["align", "alignment"]).as_str() {
                    "center" => put(&mut look, "margin", "0 auto"),
                    "right" => put(&mut look, "margin", "0 0 0 auto"),
                    _ => {}
                }
                let node = self.code_picture(module, &["src", "image", "custom_src"], look);
                let href = link_of(&told(&["url", "link", "img_link"]));
                one(node.map(|n| self.blocks.leading(n, &href)))
            }
            "et_pb_gallery" => one(self.code_gallery(module, &["gallery_ids"])),
            "vc_gallery" | "vc_images_carousel" => one(self.code_gallery(module, &["images"])),
            "et_pb_button" | "vc_btn" | "vc_button" | "vc_button2" => {
                let label = markup::escape_text(&told(&["button_text", "title"]));
                let href = link_of(&told(&["button_url", "link", "href"]));
                let mut look = Style::new();
                let color = told(&["button_bg_color", "custom_background"]);
                if let Some(color) = self.code_color(&color) {
                    put(&mut look, "background-color", &color);
                }
                let color = told(&["button_text_color", "custom_text"]);
                if let Some(color) = self.code_color(&color) {
                    put(&mut look, "color", &color);
                }
                put(&mut look, "border-radius", &told(&["button_border_radius"]));
                if told(&["button_alignment", "align"]) == "center" {
                    put(&mut look, "align-self", "center");
                }
                one(self.blocks.button(&label, &href, "main", look))
            }
            "et_pb_button_group" => {
                let nodes = self.code_inside(module);
                one(self.blocks.row(nodes, None))
            }
            "et_pb_blurb"
            | "et_pb_cta"
            | "et_pb_team_member"
            | "vc_cta"
            | "et_pb_slide"
            | "et_pb_fullwidth_header"
            | "vc_text_separator"
            | "et_pb_pricing_table" => one(self.card(module)),
            "et_pb_slider" | "et_pb_fullwidth_slider" => {
                self.blocks.lost(
                    name,
                    "It moved by itself. Its slides stand below each other now.",
                );
                let slides = self.code_inside(module);
                one(self.blocks.stack(Style::new(), slides))
            }
            "et_pb_pricing_tables" | "et_pb_counters" => {
                let cards = self.code_inside(module);
                one(self.blocks.columns(
                    Style::new(),
                    cards.into_iter().take(12).map(|c| (1.0, c)).collect(),
                ))
            }
            "et_pb_accordion" | "vc_accordion" | "vc_tta_accordion" => self.code_inside(module),
            "et_pb_toggle"
            | "et_pb_accordion_item"
            | "vc_toggle"
            | "vc_accordion_tab"
            | "et_pb_tab"
            | "vc_tab"
            | "vc_tta_section" => {
                let inside = self.code_inside(module);
                one(self.blocks.fold(&title(), module.is_on("open"), inside))
            }
            "et_pb_tabs" | "vc_tabs" | "vc_tta_tabs" | "vc_tour" | "vc_tta_tour" => {
                let tabs = self.code_inside(module);
                let tabs = tabs.into_iter().filter(|n| n.kind == "accordion").collect();
                one(self.blocks.tabs(tabs))
            }
            "et_pb_testimonial" => {
                let by = [
                    told(&["author"]),
                    told(&["job_title"]),
                    told(&["company_name"]),
                ];
                let by = by
                    .into_iter()
                    .filter(|b| !b.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut round = Style::new();
                put(&mut round, "width", "90px");
                put(&mut round, "border-radius", "var(--site-radius-full)");
                let picture = self.code_picture(module, &["portrait_url"], round);
                one(self
                    .blocks
                    .quote(module.source, &markup::escape_text(&by), picture))
            }
            "et_pb_video" | "vc_video" => {
                let url = told(&["src", "link"]);
                one(self.blocks.embed(&url, ""))
            }
            "et_pb_audio" => one(self.blocks.embed(&told(&["audio"]), "")),
            "et_pb_map" | "et_pb_fullwidth_map" => one(self.blocks.map(&told(&["address"]))),
            "vc_gmaps" => {
                let html = unpacked(&told(&["link"]));
                self.blocks.flow(&html, false, &Style::new())
            }
            "vc_raw_html" => {
                let html = unpacked(module.source);
                self.raw(&html, false, &Style::new())
            }
            "vc_raw_js" => {
                self.blocks
                    .lost(name, "Scripts of the old site are left out.");
                Vec::new()
            }
            "et_pb_divider" | "vc_separator" | "vc_zigzag" => vec![self.blocks.divider()],
            "vc_empty_space" => {
                let height = told(&["height"]);
                let height = if height.is_empty() {
                    "32px".to_owned()
                } else {
                    height
                };
                one(self.blocks.space(&height))
            }
            "vc_icon" => {
                let name = told(&["icon_fontawesome", "icon_openiconic", "icon_typicons"]);
                let href = link_of(&told(&["link"]));
                one(self.blocks.icon(&name, &href, Style::new()))
            }
            "et_pb_number_counter" | "et_pb_circle_counter" | "et_pb_counter" | "vc_pie" => {
                let sign = if module.code.attr(&["percent_sign"]) == Some("off") {
                    ""
                } else {
                    "%"
                };
                let number = format!(
                    "{}{sign}",
                    told(&["number", "percent", "value"]).trim_end_matches('%')
                );
                let mut inside = Vec::new();
                inside.extend(self.blocks.text(&number, Some("heading"), Style::new()));
                let words = if name == "et_pb_counter" {
                    module.source.to_owned()
                } else {
                    title()
                };
                inside.extend(self.blocks.text(&words, None, Style::new()));
                let mut look = Style::new();
                put(&mut look, "text-align", "center");
                put(&mut look, "gap", "var(--site-space-xs)");
                one(self.blocks.stack(look, inside))
            }
            "et_pb_social_media_follow" => {
                let icons: Vec<Node> = module
                    .modules()
                    .filter_map(|m| {
                        let mut style = Style::new();
                        put(&mut style, "font-size", "24px");
                        self.blocks
                            .icon(&m.told(&["social_network"]), &m.told(&["url"]), style)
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
            "et_pb_contact_form" => {
                let fields = module
                    .modules()
                    .filter_map(|m| {
                        let kind = kind_of(match m.told(&["field_type"]).as_str() {
                            "" | "input" => "text",
                            "text" => "textarea",
                            "booleancheckbox" => "checkbox",
                            "email" => "email",
                            "select" | "radio" => "select",
                            "checkbox" => "checkbox",
                            _ => "text",
                        })?;
                        let options =
                            m.told(&["select_options", "radio_options", "checkbox_options"]);
                        let options: Vec<serde_json::Value> =
                            serde_json::from_str(&options).unwrap_or_default();
                        let options = options
                            .iter()
                            .map(|o| super::text_at(o, &["value"]).to_owned())
                            .collect();
                        let is_required = m.code.attr(&["required_mark"]) != Some("off");
                        Some(field(
                            &m.told(&["field_title", "field_id"]),
                            kind,
                            is_required,
                            options,
                        ))
                    })
                    .collect();
                one(self.form(&module.told(&["title"]), fields))
            }
            "et_pb_search" | "vc_wp_search" => {
                vec![self.blocks.node("search", Style::new(), Vec::new())]
            }
            "et_pb_post_title" => Vec::new(),
            _ => {
                let nodes = self.code_inside(module);
                let detail = match nodes.is_empty() {
                    true => "There is no block like this one here, and it has no words of its own. It was left out.",
                    false => "There is no block like this one here. Its words and pictures stay.",
                };
                self.blocks.lost(name, detail);
                nodes
            }
        };
        for node in &mut nodes {
            hidden.apply(&mut node.style);
        }
        nodes
    }

    /// A picture or an icon, a title, some words and a button.
    fn card(&mut self, module: &Module<'_>) -> Option<Node> {
        let told = |keys: &[&str]| module.told(keys);
        let mut look = self.module_look(module);
        let mut inside = Vec::new();
        let picture = ["image", "image_url", "header_image_url"];
        if module.is_on("use_icon") || !told(&["i_icon_fontawesome"]).is_empty() {
            // Divi names its icons by a letter of its own font.
            let icon = told(&["i_icon_fontawesome", "font_icon"]);
            let icon = if icon.contains("fa-") {
                icon
            } else {
                String::new()
            };
            inside.extend(self.blocks.icon(&icon, "", Style::new()));
        } else {
            inside.extend(self.code_picture(module, &picture, Style::new()));
        }
        let is_hero = matches!(module.code.name, "et_pb_fullwidth_header" | "et_pb_slide");
        let title = markup::escape_text(&told(&["title", "heading", "name", "h2"]));
        let level = level_of(&told(&["header_level", "title_level"]));
        let level = level.unwrap_or(if is_hero { 2 } else { 3 });
        let letters = self.code_letters(module, "header");
        let heading = self.blocks.heading(level, &title, letters);
        inside.extend(heading.map(|h| self.blocks.leading(h, &told(&["url"]))));
        let sub = markup::escape_text(&told(&["subhead", "subtitle", "position", "h4"]));
        inside.extend(self.blocks.text(&sub, Some("lead"), Style::new()));
        if module.code.name == "et_pb_pricing_table" {
            let price = format!(
                "{}{} {}",
                told(&["currency"]),
                told(&["sum"]),
                told(&["per"])
            );
            inside.extend(self.blocks.text(
                &markup::escape_text(&price),
                Some("heading"),
                Style::new(),
            ));
            let words = markup::plain(&module.source.replace("<br />", "\n").replace("<br>", "\n"));
            let lines: Vec<String> = words
                .lines()
                .map(|l| markup::escape_text(l.trim_start_matches(['+', '-', ' '])))
                .collect();
            inside.extend(self.blocks.list(&lines, "ticks"));
        } else {
            inside.extend(self.code_inside(module));
        }
        let mut buttons = Vec::new();
        for (label, href, kind) in [
            (
                ["button_text", "button_one_text", "btn_title"],
                ["button_url", "button_link", "button_one_url", "btn_link"],
                "main",
            ),
            (
                ["button_two_text", "", ""],
                ["button_two_url", "", "", ""],
                "second",
            ),
        ] {
            let label = markup::escape_text(&told(&label));
            let href = link_of(&told(&href));
            buttons.extend(self.blocks.button(&label, &href, kind, Style::new()));
        }
        let align = told(&["text_orientation", "txt_align"]);
        let centred =
            align == "center" || (is_hero && align.is_empty()) || module.code.name == "et_pb_cta";
        if centred {
            put(&mut look.style, "text-align", "center");
        }
        let buttons = (!buttons.is_empty()).then_some(buttons);
        let row = |b| self.blocks.row(b, centred.then_some("center"));
        inside.extend(buttons.and_then(row));
        if is_hero || look.style.contains_key("background-color") || !look.picture.is_empty() {
            look.style
                .entry("padding")
                .or_insert(json!("var(--site-space-xl) var(--site-space-l)"));
        }
        if !look.picture.is_empty() {
            look.style.entry("color").or_insert(json!("#ffffff"));
        }
        let mut node = self.blocks.stack(look.style, inside)?;
        if !look.picture.is_empty() {
            self.blocks
                .behind(&mut node, &look.picture, Some("rgba(0, 0, 0, 0.4)"));
        }
        Some(node)
    }
}

/// `disabled_on="on|on|off"`: phone, tablet, desktop.
fn hidden_of(module: &Module<'_>) -> Option<Hidden> {
    if module.is_on("disabled") || module.is_on("disable_element") {
        return None;
    }
    let raw = module.told(&["disabled_on"]);
    let of: Vec<bool> = raw.split('|').map(|part| part == "on").collect();
    match of.as_slice() {
        [phone, tablet, desktop] => Hidden::of(*desktop, *tablet, *phone),
        _ => Hidden::of(false, false, false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(items: &[Item<'_>]) -> String {
        let one = |item: &Item<'_>| match item {
            Item::Text(text) => format!("'{}'", text.trim()),
            Item::Module(m) => format!("{}({})", m.code.name, told(&m.inner)),
        };
        items.iter().map(one).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn modules_hold_each_other() {
        let source = "[vc_row][vc_column width=\"1/2\"]Hello [b] [vc_empty_space][vc_column_text]a[/vc_column_text]\
                      [/vc_column][vc_column]open[/vc_row] after [/vc_row] [et_pb_x";
        assert_eq!(
            told(&parse(source)),
            "vc_row(vc_column('Hello [b]' vc_empty_space() vc_column_text('a')) vc_column() 'open') 'after' '[et_pb_x'"
        );
    }

    #[test]
    fn hostile_nesting_stays_cheap() {
        let deep = "[vc_row]".repeat(50_000) + &"[/vc_row]".repeat(50_000);
        assert!(!parse(&deep).is_empty());
        let wide = "[et_pb_image src=\"a\"]".repeat(20_000);
        assert_eq!(parse(&wide).len(), 20_000);
    }

    #[test]
    fn packed_settings_are_opened() {
        assert_eq!(
            link_of("url:https%3A%2F%2Fa.example%2Fb|title:Go"),
            "https://a.example/b"
        );
        assert_eq!(link_of("/contact"), "/contact");
        assert_eq!(unpacked("JTNDcCUzRWhpJTNDJTJGcCUzRQ=="), "<p>hi</p>");
        assert_eq!(unpacked("no base64 at all"), "");
        assert_eq!(share("1_4"), Some(25.0));
        assert_eq!(share("1/0"), None);
    }
}
