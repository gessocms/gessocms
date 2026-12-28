//! Whole exports, through the public functions.

mod builders;
mod columns;
mod fetch;
mod fuzz;
mod ghost;
// The commands of the guides are for bash.
#[cfg(unix)]
mod guides;
mod markdown;
mod nesting;
mod plan;
mod scale;
mod tables;
mod webpages;
mod wordpress;

use super::*;
use gesso_core::changes::NodeExtras;
use serde_json::Value;
use std::io::Cursor;

fn fixture_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/import")
        .join(name)
}

/// An export from `tests/fixtures/import`.
fn fixture(name: &str) -> Vec<u8> {
    let path = fixture_path(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut out = ::zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        out.start_file(*name, ::zip::write::SimpleFileOptions::default())
            .unwrap();
        out.write_all(bytes).unwrap();
    }
    out.finish().unwrap().into_inner()
}

/// A folder of `tests/fixtures/import` as an archive.
fn folder(name: &str) -> Vec<u8> {
    nested("", name)
}

fn nested(prefix: &str, name: &str) -> Vec<u8> {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            match path.is_dir() {
                true => walk(&path, out),
                false => out.push(path),
            }
        }
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/import")
        .join(name);
    let mut paths = Vec::new();
    walk(&root, &mut paths);
    paths.sort();
    let files: Vec<(String, Vec<u8>)> = paths
        .iter()
        .map(|p| {
            let name = p.strip_prefix(&root).unwrap().to_str().unwrap();
            let name = name.replace(std::path::MAIN_SEPARATOR, "/");
            (format!("{prefix}{name}"), std::fs::read(p).unwrap())
        })
        .collect();
    let files: Vec<(&str, &[u8])> = files.iter().map(|(n, b)| (n.as_str(), &b[..])).collect();
    zip(&files)
}

fn read(name: &str, bytes: &[u8]) -> Result<ImportBundle, ParseError> {
    parse(name, Cursor::new(bytes), &ParseOptions::default())
}

/// Parse and check what every bundle has to keep, whatever the format.
fn bundle(name: &str, bytes: &[u8]) -> ImportBundle {
    let bundle = read(name, bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
    check(&bundle).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(
        numbered(read(name, bytes).unwrap()),
        numbered(bundle.clone()),
        "same input, same bundle"
    );
    bundle
}

/// Blocks get an id by chance. Here they count.
fn numbered(mut bundle: ImportBundle) -> ImportBundle {
    fn walk(node: &mut gesso_core::content::Node, extras: &mut NodeExtras, next: &mut usize) {
        *next += 1;
        let id = next.to_string();
        if let Some(own) = extras.remove(&node.id) {
            extras.insert(id.clone(), own);
        }
        node.id = id;
        for child in &mut node.children {
            walk(child, extras, next);
        }
    }
    let pages = bundle.pages.iter_mut().filter_map(|p| p.layout.as_mut());
    let templates = bundle
        .collections
        .iter_mut()
        .filter_map(|c| c.template.as_mut());
    for layout in pages.chain(templates) {
        walk(&mut layout.tree, &mut layout.extras, &mut 0);
    }
    bundle
}

/// What a page of blocks has to keep.
fn check_layout(
    layout: &Layout,
    rich: &dyn Fn(&str) -> Result<(), String>,
    media: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    use gesso_core::content::Node;
    fn all<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
        out.push(node);
        node.children.iter().for_each(|c| all(c, out));
    }
    // The run puts the id of the form that it made here.
    let mut ready = layout.extras.clone();
    for form in ready.values_mut().filter_map(|said| said.get_mut("form")) {
        *form = Value::String(gesso_core::content::new_id());
    }
    let mut seo = serde_json::Map::new();
    gesso_core::changes::extras_into_seo(&mut seo, &ready);
    let whole = gesso_core::changes::editor_page_tree("page-1", &layout.tree, &seo);
    let mut nodes = Vec::new();
    all(&layout.tree, &mut nodes);
    let ids: std::collections::BTreeSet<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
    if layout.extras.keys().any(|id| !ids.contains(id.as_str())) {
        return Err("something is said about a block that is not there".into());
    }
    for node in nodes {
        for (key, value) in &node.style {
            let value = value.as_str().unwrap_or("");
            if gesso_core::css::sanitize_style(key, value).is_none() {
                return Err(format!("bad style {key}: {value}"));
            }
            let state = gesso_core::css::Key::split(key).when();
            let block = gesso_core::blocks::block(&node.kind);
            if !block.is_some_and(|b| b.styled && state.is_none_or(|s| b.has_state(s))) {
                return Err(format!("{} takes no {key}", node.kind));
            }
        }
        let empty = serde_json::Map::new();
        let said = layout.extras.get(&node.id).unwrap_or(&empty);
        for (key, value) in said {
            if key == "form" {
                continue;
            }
            let known = gesso_core::blocks::prop(&node.kind, key);
            if !known.is_some_and(|p| p.accepts(value)) {
                return Err(format!("{} does not take {key} = {value}", node.kind));
            }
        }
        if let Some(src) = said.get("src").and_then(Value::as_str) {
            if !media(src) {
                return Err(format!("unknown file {src}"));
            }
        }
        let href = said.get("href").and_then(Value::as_str).unwrap_or("/");
        let is_fine = [
            "/", "#", "https://", "http://", "mailto:", "tel:", "archive:",
        ];
        if !is_fine.iter().any(|p| href.starts_with(p)) {
            return Err(format!("bad address {href}"));
        }
        if said.contains_key("rich") {
            let html = node.text.as_deref().unwrap_or("");
            let is_line = ![
                "<p>",
                "<ul",
                "<ol",
                "<h",
                "<blockquote",
                "<pre",
                "<table",
                "<figure",
            ]
            .iter()
            .any(|t| html.starts_with(t));
            match is_line {
                true => rich(&format!("<p>{html}</p>"))?,
                false => rich(html)?,
            }
        }
    }
    gesso_core::changes::check_page(&whole).map_err(|e| format!("{e:?}"))
}

fn check(bundle: &ImportBundle) -> Result<(), String> {
    use std::collections::BTreeSet;
    let media: BTreeSet<&str> = bundle.media.iter().map(|m| m.key.as_str()).collect();
    if media.len() != bundle.media.len() {
        return Err("two files share a key".into());
    }
    let rich = |html: &str| -> Result<(), String> {
        richtext::check(html).map_err(|e| format!("{e} in {html}"))?;
        let mut missing = None;
        rewrite(html, &mut |_| Change::Keep, &mut |src| {
            if !media.contains(src) {
                missing = Some(src.to_owned());
            }
            Change::Keep
        });
        missing.map_or(Ok(()), |m| Err(format!("unknown picture {m}")))
    };
    let picture = |m: &MediaRef| match media.contains(m.key.as_str()) {
        true => Ok(()),
        false => Err(format!("unknown file {}", m.key)),
    };
    let slugs: BTreeSet<(&str, &str)> = bundle
        .collections
        .iter()
        .flat_map(|c| c.items.iter().map(|i| (c.key.as_str(), i.slug.as_str())))
        .collect();
    let paths: BTreeSet<&str> = bundle.pages.iter().map(|p| p.path.as_str()).collect();
    if paths.len() != bundle.pages.len() {
        return Err("two pages share an address".into());
    }
    if slugs.len()
        != bundle
            .collections
            .iter()
            .map(|c| c.items.len())
            .sum::<usize>()
    {
        return Err("two items share an address".into());
    }
    let slug = |s: &str| gesso_core::content::validate_slug(s, false).is_ok();
    for page in &bundle.pages {
        if !page.path.is_empty() && !is_path(&page.path) {
            return Err(format!("bad path {:?}", page.path));
        }
        rich(&page.body)?;
        if let Some(layout) = page
            .layout
            .as_ref()
            .filter(|_| bundle.format == Format::WordPress)
        {
            check_layout(layout, &rich, &|key| media.contains(key))
                .map_err(|e| format!("{}: {e}", page.path))?;
        }
    }
    for (c, template) in bundle
        .collections
        .iter()
        .filter_map(|c| Some((c, c.template.as_ref()?)))
    {
        check_layout(template, &rich, &|key| media.contains(key))
            .map_err(|e| format!("the page of each of {}: {e}", c.key))?;
    }
    for c in &bundle.collections {
        if !slug(&c.key) {
            return Err(format!("bad collection key {:?}", c.key));
        }
        let fields: BTreeSet<&str> = c.fields.iter().map(|f| f.key.as_str()).collect();
        if fields.len() != c.fields.len() {
            return Err(format!("{}: two fields share a key", c.key));
        }
        for item in &c.items {
            let at = format!("{}/{}", c.key, item.slug);
            if !slug(&item.slug) {
                return Err(format!("bad slug {at}"));
            }
            if let Some(body) = &item.body {
                rich(body)?;
            }
            if let Some(unknown) = item.values.keys().find(|k| !fields.contains(k.as_str())) {
                return Err(format!("{at}: value without a field {unknown}"));
            }
            for f in &c.fields {
                let Some(value) = item.value(&f.key) else {
                    continue;
                };
                let fits = match (&value, f.kind) {
                    (FieldValue::RichText(html), FieldKind::RichText) => {
                        rich(html)?;
                        true
                    }
                    (
                        FieldValue::Text(_),
                        FieldKind::Text
                        | FieldKind::LongText
                        | FieldKind::Url
                        | FieldKind::Email
                        | FieldKind::Color,
                    ) => true,
                    (FieldValue::Text(v), FieldKind::Select) => f.choices.contains(v),
                    (FieldValue::Choices(v), FieldKind::Select) => {
                        f.multiple && v.iter().all(|v| f.choices.contains(v))
                    }
                    (FieldValue::Number(_), FieldKind::Number)
                    | (FieldValue::Bool(_), FieldKind::Bool)
                    | (FieldValue::DateTime(_), FieldKind::DateTime)
                    | (FieldValue::Json(_), FieldKind::Json) => true,
                    (FieldValue::Date(d), FieldKind::Date) => dates::parse(d).is_some(),
                    (FieldValue::Media(m), FieldKind::Image | FieldKind::File) => {
                        picture(m)?;
                        true
                    }
                    (FieldValue::Gallery(list), FieldKind::Gallery) => {
                        list.iter().try_for_each(picture)?;
                        true
                    }
                    (FieldValue::Refs(list), FieldKind::Ref | FieldKind::MultiRef) => {
                        let target = f.target.as_deref().ok_or("ref without a target")?;
                        (f.kind == FieldKind::MultiRef || list.len() == 1)
                            && list.iter().all(|s| slugs.contains(&(target, s)))
                    }
                    (FieldValue::Rows(rows), FieldKind::Repeater) => {
                        let known = |key: &String| f.fields.iter().any(|sub| sub.key == *key);
                        rows.iter().all(|row| row.keys().all(known))
                    }
                    _ => false,
                };
                if !fits {
                    return Err(format!(
                        "{at}: {} is {:?} but holds {value:?}",
                        f.key, f.kind
                    ));
                }
            }
        }
    }
    let target = |t: &Target| match t {
        Target::Page(p) => paths.contains(p.as_str()),
        Target::Item { collection, slug } => slugs.contains(&(collection, slug)),
        Target::Url(_) => true,
    };
    fn walk<'a>(items: &'a [MenuItem], out: &mut Vec<&'a Target>) {
        for item in items {
            out.push(&item.target);
            walk(&item.children, out);
        }
    }
    let mut targets: Vec<&Target> = bundle.redirects.iter().map(|r| &r.to).collect();
    for menu in &bundle.menus {
        walk(&menu.items, &mut targets);
    }
    match targets.into_iter().find(|t| !target(t)) {
        Some(t) => Err(format!("leads nowhere: {t:?}")),
        None => Ok(()),
    }
}

fn collection<'a>(bundle: &'a ImportBundle, key: &str) -> &'a BundleCollection {
    bundle
        .collections
        .iter()
        .find(|c| c.key == key)
        .unwrap_or_else(|| panic!("no collection {key}"))
}

fn item<'a>(bundle: &'a ImportBundle, key: &str, slug: &str) -> &'a BundleItem {
    collection(bundle, key)
        .items
        .iter()
        .find(|i| i.slug == slug)
        .unwrap_or_else(|| panic!("no item {key}/{slug}"))
}

/// `key: Kind` of every field.
fn field_kinds(collection: &BundleCollection) -> Vec<String> {
    collection
        .fields
        .iter()
        .map(|f| match &f.target {
            Some(t) => format!("{}: {:?} {t}", f.key, f.kind),
            None => format!("{}: {:?}", f.key, f.kind),
        })
        .collect()
}

/// `kind/name ×count` of every note.
fn note_lines(bundle: &ImportBundle) -> Vec<String> {
    bundle
        .notes
        .iter()
        .map(|n| format!("{:?}/{} ×{}", n.kind, n.name, n.count))
        .collect()
}

/// Run on hostile input. A busy machine is slow too, so the best of three
/// runs counts. Work that grows with the square of the input takes minutes
/// and fails at once.
pub(super) fn in_time<T>(what: &str, mut run: impl FnMut() -> T) -> T {
    let mut best = std::time::Duration::MAX;
    for _ in 0..3 {
        let start = std::time::Instant::now();
        let out = run();
        let took = start.elapsed();
        best = best.min(took);
        if best.as_secs() < 4 {
            println!("{what:?}: {best:?}");
            return out;
        }
        if took.as_secs() > 40 {
            break;
        }
    }
    panic!("{what:?}: {best:?}");
}
