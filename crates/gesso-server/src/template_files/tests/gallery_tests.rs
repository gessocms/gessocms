//! Every template of `gallery/` can be used as it is, and keeps to its README.

use super::*;
use gesso_core::content::is_address;
use std::path::{Path, PathBuf};

/// Bytes of a whole folder.
const MAX_ENTRY: usize = 1024 * 1024;

fn folders() -> Vec<PathBuf> {
    let gallery = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../gallery");
    let all = std::fs::read_dir(gallery)
        .unwrap()
        .map(|e| e.unwrap().path());
    let mut all: Vec<_> = all.filter(|path| path.is_dir()).collect();
    all.sort();
    all
}

/// The folder as somebody would zip it, with itself at the top.
fn zip_of(folder: &Path) -> Vec<u8> {
    let name = folder.file_name().unwrap().to_str().unwrap();
    let mut files = Vec::new();
    for part in ["", "pictures"] {
        let Ok(entries) = std::fs::read_dir(folder.join(part)) else {
            continue;
        };
        for path in entries.map(|e| e.unwrap().path()).filter(|p| p.is_file()) {
            let file = path.strip_prefix(folder).unwrap().to_str().unwrap();
            let file = file.replace('\\', "/");
            files.push((format!("{name}/{file}"), std::fs::read(&path).unwrap()));
        }
    }
    files.sort();
    let all: Vec<_> = files.iter().map(|(n, b)| (n.as_str(), &b[..])).collect();
    zipped(&all)
}

fn styles(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Array(all) => all.iter().for_each(|value| styles(value, out)),
        Value::Object(map) => {
            for (key, value) in map {
                match (key.as_str(), value) {
                    ("style", Value::Object(css)) => {
                        out.extend(css.iter().map(|(k, v)| format!("{k}: {v}")));
                    }
                    (_, value) => styles(value, out),
                }
            }
        }
        _ => {}
    }
}

#[test]
fn every_template_of_the_gallery_can_be_used() {
    let folders = folders();
    assert!(!folders.is_empty());
    for folder in folders {
        let name = folder.file_name().unwrap().to_str().unwrap();
        assert!(is_address(name) && !name.contains('/'), "{name}");
        let zip = zip_of(&folder);
        assert!(zip.len() <= MAX_ENTRY, "{name} is too large");
        let mut notes = Notes::default();
        let opened = open(&zip, &limits(), &mut notes);
        let file = opened
            .unwrap_or_else(|why| panic!("{name}: {}", why.0))
            .file;
        let label = &file.template;
        for (what, text) in [
            ("about", &label.about),
            ("author", &label.author),
            ("licence", &label.licence),
        ] {
            assert!(!text.is_empty(), "{name} says no {what}");
        }
        for picture in &file.pictures {
            let said = !picture.alt.trim().is_empty();
            assert!(said, "{name}: nothing describes {}", picture.file);
        }
        let mut css = Vec::new();
        styles(&json!([file.pages, file.parts, file.collections]), &mut css);
        for line in css {
            let own = ["#", "rgb", "hsl", "font-family"].iter();
            let own = own.clone().any(|word| line.contains(word));
            assert!(!own, "{name} should leave this to the theme: {line}");
        }
        let (stored, notes) = taken(&zip).unwrap_or_else(|why| panic!("{name}: {why}"));
        assert_eq!(notes, [""; 0], "{name} leaves something out");
        assert!(stored.contains(r#""hosts":[]"#), "{name} links elsewhere");
    }
}
