//! Whole exports, through the public functions.

mod columns;
mod fetch;
mod fuzz;
mod ghost;
mod markdown;
mod nesting;
mod plan;
mod scale;
mod tables;
mod webpages;
mod wordpress;

use super::*;
use std::io::Cursor;

/// An export from `tests/fixtures/import`.
fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/import")
        .join(name);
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
        read(name, bytes).unwrap(),
        bundle,
        "same input, same bundle"
    );
    bundle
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
