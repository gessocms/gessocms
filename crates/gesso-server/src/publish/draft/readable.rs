//! Text that is lost on the colour behind it. `readable.ts` in the editor says
//! the same while somebody chooses a theme.

use super::{Finding, Level};
use gesso_core::blocks::{self, Looks};
use gesso_core::changes::Node;
use gesso_core::design::{Design, Group};
use gesso_render::{contrast_between, theme_colors, SiteTheme};
use serde_json::Value;
use std::collections::BTreeMap;

/// Lowest contrast of text in WCAG 2.2 AA, and of large text.
const PLAIN: f64 = 4.5;
const LARGE: f64 = 3.0;
/// Longest text that is named whole.
const NAMED: usize = 40;

/// `#rrggbb`, or nothing for what cannot be told without drawing the page.
type Color = Option<String>;

struct Reader<'a> {
    design: &'a Design,
    /// What a name of the site stands for, by its custom property.
    values: BTreeMap<String, String>,
    ids: Vec<String>,
    texts: Vec<String>,
}

pub(super) fn hard_to_read(
    root: &Node,
    theme: Option<&SiteTheme>,
    design: &Design,
) -> Option<Finding> {
    let plain = SiteTheme::default();
    let mut values = BTreeMap::new();
    for group in [Group::Color, Group::Type] {
        let names = design.all_names(group).into_iter();
        values.extend(names.filter_map(|n| {
            let value = design.value(group, &n.id)?.to_owned();
            Some((group.variable(&n.id), value))
        }));
    }
    let colors = theme_colors(theme.unwrap_or(&plain), design).into_iter();
    values.extend(colors.map(|(id, value)| (Group::Color.variable(id), value)));
    let named = |id: &str| values.get(&Group::Color.variable(id)).cloned();
    let (ink, paper) = (named("ink"), named("paper"));
    let mut reader = Reader {
        design,
        values,
        ids: Vec::new(),
        texts: Vec::new(),
    };
    reader.visit(root, &ink, &paper);
    let verb = match reader.texts.len() {
        0 => return None,
        1 => "is",
        _ => "are",
    };
    let names = super::quoted(reader.texts.iter().map(String::as_str));
    let message = format!("{names} {verb} hard to read against the color behind.");
    Some(Finding::new(Level::Warn, "contrast", "Readable text", message).nodes(reader.ids))
}

impl Reader<'_> {
    /// The value behind a name of the site, or the text as it is.
    fn meant<'v>(&'v self, value: &'v str) -> &'v str {
        let value = value.trim();
        let name = value.strip_prefix("var(").and_then(|v| v.strip_suffix(')'));
        name.and_then(|name| self.values.get(name))
            .map_or(value, String::as_str)
    }

    fn read(&self, value: &str) -> Color {
        let v = self.meant(value).to_ascii_lowercase();
        match v.as_str() {
            "white" => Some("#ffffff".into()),
            "black" => Some("#000000".into()),
            _ => {
                let digits = v.strip_prefix('#')?;
                let hex = digits.bytes().all(|b| b.is_ascii_hexdigit());
                match digits.len() {
                    6 if hex => Some(v),
                    3 if hex => Some(digits.chars().flat_map(|c| [c, c]).fold(
                        "#".to_owned(),
                        |mut out, c| {
                            out.push(c);
                            out
                        },
                    )),
                    _ => None,
                }
            }
        }
    }

    fn visit(&mut self, node: &Node, color: &Color, back: &Color) {
        let look = (blocks::block(&node.kind).and_then(|block| block.looks))
            .zip(node.props.get("look").and_then(Value::as_str))
            .and_then(|(family, id)| self.design.look(family, id));
        let worn: Vec<&str> = blocks::classes(&node.props).collect();
        let classes = self.design.looks(Looks::Block).iter().rev();
        let classes: Vec<_> = classes.filter(|one| worn.contains(&&*one.id)).collect();
        // What the block says itself wins over the styles it wears.
        let style = |key: &str| {
            let own = node.style.get(key).and_then(Value::as_str);
            let worn = || classes.iter().find_map(|one| one.style.get(key));
            own.or_else(|| Some(worn().or_else(|| look?.style.get(key))?.as_str()))
        };
        if style("display") == Some("none") {
            return;
        }
        let (mut color, mut back) = (color.clone(), back.clone());
        // It may lie on top of anything.
        if matches!(style("position"), Some("absolute" | "fixed")) {
            back = None;
        }
        let paint = style("background-color").or_else(|| style("background"));
        if let Some(paint) =
            paint.filter(|p| !matches!(*p, "" | "none" | "transparent" | "inherit"))
        {
            back = self.read(paint);
        }
        if style("background-image").is_some_and(|image| image != "none") {
            back = None;
        }
        match style("color") {
            Some(own) if own != "inherit" => color = self.read(own),
            // Links have the color of the theme, whatever is around them.
            None if matches!(node.kind.as_str(), "link" | "button") => {
                color = self.read("var(--site-link)");
            }
            _ => {}
        }
        let words = words_of(node);
        let enough = if is_large(node, style("font-size").map(|size| self.meant(size))) {
            LARGE
        } else {
            PLAIN
        };
        let between = (color.as_deref().zip(back.as_deref()))
            .and_then(|(color, back)| contrast_between(color, back));
        if node.kind != "embed" && !words.is_empty() && between.is_some_and(|found| found < enough)
        {
            self.ids.push(node.id.clone());
            self.texts.push(words);
        }
        for child in &node.children {
            self.visit(child, &color, &back);
        }
    }
}

/// What the block says, without tags, and cut when it is long.
fn words_of(node: &Node) -> String {
    let text = node.props.get("text").or_else(|| node.props.get("label"));
    let mut plain = String::new();
    let mut tag = false;
    for c in text.and_then(Value::as_str).unwrap_or_default().chars() {
        match c {
            '<' => tag = true,
            '>' if tag => {
                tag = false;
                plain.push(' ');
            }
            _ if !tag => plain.push(c),
            _ => {}
        }
    }
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    match plain.chars().count() > NAMED {
        true => {
            let cut: String = plain.chars().take(NAMED - 1).collect();
            format!("{}…", cut.trim_end())
        }
        false => plain,
    }
}

fn is_large(node: &Node, size: Option<&str>) -> bool {
    let size = size.unwrap_or_default();
    for (unit, px) in [("rem", 16.0), ("em", 16.0), ("px", 1.0)] {
        if let Some(count) = size.strip_suffix(unit).and_then(|n| n.parse::<f64>().ok()) {
            return count * px >= 24.0;
        }
    }
    let level = node.props.get("level").and_then(Value::as_u64);
    node.kind == "heading" && level.unwrap_or(1) <= 3
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn node(kind: &str, text: &str, style: Value, children: Vec<Value>) -> Value {
        json!({ "id": text, "kind": kind, "props": { "text": text }, "style": style,
            "children": children })
    }

    fn found(root: Value, theme: Option<(&str, &str)>) -> Vec<String> {
        let theme = theme.map(|(ink, paper)| SiteTheme {
            ink: ink.into(),
            paper: paper.into(),
            accent: None,
        });
        let root = serde_json::from_value(root).unwrap();
        hard_to_read(&root, theme.as_ref(), &Design::default())
            .map_or_else(Vec::new, |found| found.nodes)
    }

    #[test]
    fn knows_the_names_and_styles_of_the_site() {
        let design = |own: Value| serde_json::from_value::<Design>(own).unwrap();
        let block = |id: &str, kind: &str, props: Value, style: Value| {
            let mut block = node(kind, id, style, vec![]);
            let all = block["props"].as_object_mut().unwrap();
            all.extend(props.as_object().unwrap().clone());
            block
        };
        let look =
            |id: &str, kind: &str, look: &str| block(id, kind, json!({ "look": look }), json!({}));
        let root = node(
            "page",
            "",
            json!({}),
            vec![
                look("Go", "button", "main"),
                look("Said quietly", "text", "note"),
                block("Worn", "text", json!({ "classes": "faint" }), json!({})),
                block(
                    "The later style wins",
                    "text",
                    json!({ "classes": "firm faint" }),
                    json!({}),
                ),
                block(
                    "Sand",
                    "text",
                    json!({}),
                    json!({ "color": "var(--site-c-sand)" }),
                ),
                block(
                    "Own",
                    "text",
                    json!({ "look": "note" }),
                    json!({ "color": "#000" }),
                ),
                block(
                    "Big sand",
                    "text",
                    json!({}),
                    json!({ "color": "#8a8a8a", "font-size": "var(--site-text-heading-l)" }),
                ),
            ],
        );
        let root = serde_json::from_value(root).unwrap();
        let found = |own: Value| {
            hard_to_read(&root, None, &design(own)).map_or_else(Vec::new, |found| found.nodes)
        };
        assert!(found(json!({})).is_empty());
        let own = json!({
            "colors": [{ "id": "sand", "name": "Sand", "value": "#eeddcc" },
                       { "id": "on-accent", "name": "On accent", "value": "#222222" }],
            "classes": [{ "id": "faint", "name": "Faint", "style": { "color": "#eeeeee" } },
                        { "id": "firm", "name": "Firm", "style": { "color": "#111111" } }],
            "text": [{ "id": "note", "name": "Note", "style": { "color": "var(--site-c-sand)" } }],
        });
        assert_eq!(found(own), ["Go", "Said quietly", "Worn", "Sand"]);
    }

    #[test]
    fn says_what_the_editor_says_about_a_theme() {
        const NAVY: Option<(&str, &str)> = Some(("#f2f2f0", "#1b2430"));
        let text = |text: &str, style| node("text", text, style, vec![]);
        let page = |inside: Vec<Value>| node("page", "", json!({}), inside);
        let own = page(vec![
            node(
                "heading",
                "Our story",
                json!({ "color": "#0a5c36" }),
                vec![],
            ),
            text("Fine as it is", json!({})),
        ]);
        assert_eq!(found(own.clone(), NAVY), ["Our story"]);
        assert!(found(own, None).is_empty());

        let pale = json!({ "color": "#eee" });
        let over = |style: Value| {
            page(vec![node(
                "section",
                "",
                style,
                vec![text("Pale", pale.clone())],
            )])
        };
        for style in [
            json!({ "background-color": "white" }),
            json!({ "background": "var(--site-ink)" }),
        ] {
            assert_eq!(found(over(style), NAVY), ["Pale"]);
        }
        for style in [
            json!({ "background-color": "#000" }),
            json!({ "background-image": "url(/media/a.png)" }),
            json!({ "position": "absolute" }),
            json!({ "display": "none" }),
            json!({ "background-color": "rebeccapurple" }),
        ] {
            assert!(found(over(style.clone()), None).is_empty(), "{style}");
        }

        let grey = json!({ "color": "#8a8a8a" });
        let sizes = page(vec![
            node("heading", "Large", grey.clone(), vec![]),
            text("Small", grey),
            text(
                "Set large",
                json!({ "color": "#8a8a8a", "font-size": "2rem" }),
            ),
        ]);
        assert_eq!(found(sizes, None), ["Small"]);
    }
}
