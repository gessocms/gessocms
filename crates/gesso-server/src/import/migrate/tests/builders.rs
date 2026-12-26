//! Pages of page builders, as the blocks they become.

use super::*;
use gesso_core::content::Node;

/// Every block on a line of its own, with what it says and where it leads.
pub fn outline(page: &BundlePage) -> String {
    fn walk(node: &Node, layout: &Layout, depth: usize, out: &mut String) {
        out.push_str(&"  ".repeat(depth));
        out.push_str(&node.kind);
        let said = layout.extras.get(&node.id).cloned().unwrap_or_default();
        if let Some(level) = said.get("level") {
            out.push_str(&level.to_string());
        }
        if let Some(text) = &node.text {
            out.push_str(&format!(" {text:?}"));
        }
        for key in ["href", "src", "icon", "marks", "form", "anchor"] {
            if let Some(value) = said.get(key).and_then(Value::as_str) {
                let short = value.rsplit("/2024/05/").next().unwrap_or(value);
                out.push_str(&format!(" {key}={short}"));
            }
        }
        let shown = [
            "background-color",
            "color",
            "grid-template-columns",
            "text-align",
            "min-height",
            "mobile:display",
        ];
        for key in shown {
            if let Some(value) = node.style.get(key).and_then(Value::as_str) {
                out.push_str(&format!(" [{key}: {value}]"));
            }
        }
        out.push('\n');
        for child in &node.children {
            walk(child, layout, depth + 1, out);
        }
    }
    let mut out = String::new();
    match &page.layout {
        Some(layout) => walk(&layout.tree, layout, 0, &mut out),
        None => out.push_str(&page.body),
    }
    out
}

pub fn page<'a>(bundle: &'a ImportBundle, path: &str) -> &'a BundlePage {
    let found = bundle.pages.iter().find(|p| p.path == path);
    found.unwrap_or_else(|| panic!("no page {path:?}"))
}

fn site(name: &str) -> ImportBundle {
    let name = format!("{name}.xml");
    bundle(&name, &fixture(&format!("builders/{name}")))
}

#[test]
fn show_all() {
    for name in [
        "gutenberg",
        "elementor",
        "divi",
        "wpbakery",
        "bricks",
        "acf",
    ] {
        let b = site(name);
        println!("===== {name} {:?}", b.theme);
        for p in &b.pages {
            println!(
                "--- {:?} {:?} {:?}\n{}",
                p.path,
                p.title,
                p.seo.title,
                outline(p)
            );
        }
        println!("{:#?}", b.forms);
        println!("{:#?}", note_lines(&b));
    }
}
