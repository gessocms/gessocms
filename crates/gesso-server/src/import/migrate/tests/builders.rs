//! Pages of page builders, as the blocks they become.

use super::*;
use gesso_core::content::Node;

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

/// Every block on a line of its own, with what it says and where it leads.
pub fn outline(page: &BundlePage) -> String {
    let mut out = String::new();
    match &page.layout {
        Some(layout) => walk(&layout.tree, layout, 0, &mut out),
        None => out.push_str(&page.body),
    }
    out
}

fn site(name: &str) -> ImportBundle {
    let name = format!("{name}.xml");
    bundle(&name, &fixture(&format!("builders/{name}")))
}

/// Everything a person would look at after reading an export.
pub fn whole(b: &ImportBundle) -> String {
    let mut out = format!("theme {:?}\n", b.theme);
    for p in &b.pages {
        let seo = p.seo.title.iter().chain(&p.seo.description);
        let seo: Vec<&str> = seo.map(String::as_str).collect();
        out.push_str(&format!(
            "\n/{} {:?} {seo:?}\n{}",
            p.path,
            p.title,
            outline(p)
        ));
        if !out.ends_with('\n') {
            out.push('\n');
        }
    }
    for form in &b.forms {
        out.push_str(&format!(
            "\nform {} {:?} on {}\n",
            form.key, form.title, form.uses
        ));
        for f in &form.fields {
            let must = if f.required { " *" } else { "" };
            out.push_str(&format!(
                "  {:?} {:?}{must} {:?}\n",
                f.kind, f.label, f.options
            ));
        }
    }
    for c in b.collections.iter().filter(|c| c.key != AUTHORS) {
        out.push_str(&format!("\ncollection {} {:?}\n", c.key, c.route));
        for f in &c.fields {
            out.push_str(&format!("  {} {:?} {:?}", f.key, f.kind, f.name));
            for sub in &f.fields {
                out.push_str(&format!(" {}:{:?}", sub.key, sub.kind));
            }
            out.push('\n');
        }
        for item in &c.items {
            out.push_str(&format!("  - {} {:?}\n", item.slug, item.title));
            let own = c.fields.iter().filter(|f| f.key != TITLE);
            for (key, value) in own.filter_map(|f| Some((&f.key, item.value(&f.key)?))) {
                let value: String = format!("{value:?}").chars().take(240).collect();
                out.push_str(&format!("      {key}: {value}\n"));
            }
        }
        if let Some(template) = &c.template {
            out.push_str("  page of each\n");
            walk(&template.tree, template, 2, &mut out);
        }
    }
    if let Some(all) = &b.places {
        out.push_str("\nlocations\n");
        for (service, at) in &all.offers {
            let price = all.prices.get(service);
            out.push_str(&format!("  {service} at {at:?}, own prices {price:?}\n"));
        }
        for (place, parts) in &all.parts {
            out.push_str(&format!("  {place}\n"));
            for said in parts.own.values() {
                out.push_str(&format!("    says {said:?}\n"));
            }
            for one in &parts.added {
                out.push_str(&format!("    added {:?} {:?}\n", one.title, one.text));
            }
        }
    }
    for one in &b.decisions {
        out.push_str(&format!(
            "\ndecide {:?} {:?} {:?}\n  own {:?}\n  others {:?}\n",
            one.kind, one.place_name, one.what, one.own, one.common
        ));
    }
    if !b.redirects.is_empty() {
        out.push_str("\nold addresses\n");
    }
    for r in &b.redirects {
        out.push_str(&format!("  {} -> {:?}\n", r.from, r.to));
    }
    out.push_str("\nnotes\n");
    for line in note_lines(b) {
        out.push_str(&format!("  {line}\n"));
    }
    out
}

/// Compare with what somebody read and found right. `GESSO_WRITE_OUTLINES=1`
/// writes it anew, to be read again.
pub fn expect(name: &str, b: &ImportBundle) {
    let file = fixture_path(&format!("{name}.txt"));
    let now = whole(b);
    if std::env::var_os("GESSO_WRITE_OUTLINES").is_some() {
        std::fs::write(&file, &now).unwrap();
    }
    let was = std::fs::read_to_string(&file).unwrap_or_default();
    let pairs = was.lines().zip(now.lines()).enumerate();
    if let Some((at, (was, now))) = pairs.clone().find(|(_, (was, now))| was != now) {
        panic!("{name}.txt, line {}:\n  was {was}\n  now {now}", at + 1);
    }
    assert_eq!(was.lines().count(), now.lines().count(), "{name}.txt");
}

macro_rules! builders {
    ($($name:ident)*) => {$(
        #[test]
        fn $name() {
            let name = stringify!($name);
            expect(&format!("builders/{name}"), &site(name));
        }
    )*};
}
builders!(gutenberg elementor divi wpbakery bricks acf);

#[test]
fn a_network_becomes_one_site_with_locations() {
    let b = bundle("network.zip", &folder("network"));
    expect("network", &b);
}

#[test]
fn a_block_that_only_names_its_form_shows_it() {
    let file = String::from_utf8(fixture("builders/gutenberg.xml")).unwrap();
    let start = file
        .find("<!-- wp:contact-form-7/contact-form-selector")
        .unwrap();
    let end = "<!-- /wp:contact-form-7/contact-form-selector -->";
    let after = file[start..].find(end).unwrap() + start + end.len();
    let block = "<!-- wp:contact-form-7/contact-form-selector {\"id\":\"40\"} /-->";
    let file = format!("{}{block}{}", &file[..start], &file[after..]);
    let bundle = read("rye.xml", file.as_bytes()).unwrap();
    let order = bundle.pages.iter().find(|p| p.path == "order").unwrap();
    assert!(outline(order).contains("form form="), "{}", outline(order));
    let about_forms = |n: &&super::super::Note| n.name.contains("form");
    assert_eq!(bundle.notes.iter().find(about_forms), None);
}
