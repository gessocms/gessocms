//! Text that is lost on the colour behind it. `readable.ts` in the editor says
//! the same while somebody chooses a theme.

use super::{Finding, Level};
use gesso_core::changes::Node;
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

struct Reader {
    colors: BTreeMap<&'static str, String>,
    ids: Vec<String>,
    texts: Vec<String>,
}

pub(super) fn hard_to_read(root: &Node, theme: Option<SiteTheme>) -> Option<Finding> {
    let colors: BTreeMap<_, _> = theme_colors(&theme.unwrap_or_default()).into();
    let (ink, paper) = (colors.get("ink").cloned(), colors.get("paper").cloned());
    let mut reader = Reader {
        colors,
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

impl Reader {
    fn read(&self, value: &str) -> Color {
        let v = value.trim().to_ascii_lowercase();
        let token = v
            .strip_prefix("var(--site-")
            .and_then(|v| v.strip_suffix(')'));
        match v.as_str() {
            "white" => Some("#ffffff".into()),
            "black" => Some("#000000".into()),
            _ if token.is_some() => self.colors.get(token?).cloned(),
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
        let style = |key: &str| node.style.get(key).and_then(Value::as_str);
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
                color = self.colors.get("link").cloned();
            }
            _ => {}
        }
        let words = words_of(node);
        let enough = if is_large(node, style("font-size")) {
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
        hard_to_read(&root, theme).map_or_else(Vec::new, |found| found.nodes)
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
