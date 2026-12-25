use super::build::build;
use super::fit::Site;
use super::open::open;
use super::{Notes, TemplateFile, MAX_FILE};
use crate::testkit::{App, Person};
use gesso_core::content::new_id;
use gesso_core::design::Design;
use serde_json::{json, Value};
use std::io::Write;
use zip::write::SimpleFileOptions;

mod gallery_tests;
mod hostile_tests;
mod site_tests;
mod weight_tests;

/// A zip with these files.
fn zipped(files: &[(&str, &[u8])]) -> Vec<u8> {
    packed(files, zip::CompressionMethod::Stored)
}

fn packed(files: &[(&str, &[u8])], how: zip::CompressionMethod) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(how);
    for (name, bytes) in files {
        zip.start_file(*name, options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn limits() -> crate::media::Limits {
    crate::media::Limits {
        max_bytes: 10 << 20,
        max_document_bytes: 10 << 20,
        max_av_bytes: 10 << 20,
        max_dimension: 8192,
        max_pixels: 24_000_000,
        max_gif_frames: 100,
        max_alloc: 256 << 20,
    }
}

fn png(shade: u8) -> Vec<u8> {
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_pixel(8, 8, image::Rgb([shade; 3]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    png.into_inner()
}

/// A template with one page around these blocks.
fn with_blocks(blocks: Value) -> Value {
    json!({
        "gesso": 1,
        "template": { "name": "Test" },
        "pages": [{
            "slug": "offer",
            "title": "Offer",
            "tree": { "id": "page", "kind": "page", "children": blocks },
        }],
    })
}

fn file_of(document: &Value) -> Vec<u8> {
    zipped(&[("template.json", document.to_string().as_bytes())])
}

/// A small template, with a page at this address.
pub(crate) fn sample_file(slug: &str) -> Vec<u8> {
    let mut document = with_blocks(json!([{ "id": "a", "kind": "text", "text": "Hi" }]));
    document["pages"][0]["slug"] = slug.into();
    file_of(&document)
}

/// What a site without anything would store for this file, as one text, and
/// the notes. Or the sentence that refuses it.
fn taken(bytes: &[u8]) -> Result<(String, Vec<String>), String> {
    let limits = limits();
    let mut notes = Notes::default();
    let opened = open(bytes, &limits, &mut notes).map_err(|refused| refused.0)?;
    let design = opened.file.design.clone();
    design.check(&Design::default())?;
    let site = Site {
        id: new_id(),
        design: Design::default(),
        shapes: Vec::new(),
        addons: Default::default(),
    };
    let built = build(opened, &site, &design, &mut notes).map_err(|refused| refused.0)?;
    let stored = json!({
        "pages": built.pages, "parts": built.parts, "items": built.items,
        "forms": built.forms, "hosts": built.leads_to,
    });
    let notes = notes.list().into_iter();
    let notes = notes.map(|note| format!("{} {} {}", json!(note.left), note.what, note.count));
    Ok((stored.to_string(), notes.collect()))
}
