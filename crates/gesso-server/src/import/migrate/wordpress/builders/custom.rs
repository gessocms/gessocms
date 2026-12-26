//! Fields that a theme showed somewhere on a page: ACF and its like. The theme
//! decided where, and it is not in the export. So texts and pictures follow
//! the text of the page in the order of the form, each group of rows as a
//! section, and everything else is listed.

use super::{placed, Page};
use crate::import::migrate::blocks::{Style, Top};
use crate::import::migrate::bundle::{FieldKind, FieldSpec, FieldValue};
use crate::import::migrate::markup;
use crate::import::migrate::notes::NoteKind;
use gesso_core::content::Node;
use std::collections::BTreeMap;

/// Rows that become blocks. Nobody reads more on one page.
const MAX_ROWS: usize = 60;

/// Whether a field is what stands above the others.
fn is_heading(spec: &FieldSpec) -> bool {
    let key = spec.key.to_lowercase();
    let last = key.rsplit('_').next().unwrap_or(&key);
    matches!(
        last,
        "title" | "heading" | "headline" | "titel" | "ueberschrift" | "titulo" | "titre"
    )
}

fn is_link(spec: &FieldSpec) -> bool {
    let key = spec.key.to_lowercase();
    ["button", "link", "url", "cta"]
        .iter()
        .any(|w| key.contains(w))
}

impl Page<'_> {
    pub fn custom(&mut self, fields: &[(FieldSpec, FieldValue)]) -> Vec<Top> {
        let mut out = Vec::new();
        let mut loose: Vec<Node> = Vec::new();
        for (spec, value) in fields {
            let FieldValue::Rows(rows) = value else {
                loose.extend(self.one(spec, value, 2));
                continue;
            };
            out.extend(loose.drain(..).map(Top::Loose));
            // Sections somebody put together, or many of the same.
            let is_mixed = spec.fields.iter().any(|f| f.key == "layout");
            let mut cards = Vec::new();
            for row in rows.iter().take(MAX_ROWS) {
                let level = if is_mixed { 2 } else { 3 };
                let nodes = self.of_row(spec, row, level);
                match is_mixed {
                    true => out.extend(
                        self.blocks
                            .band(Style::new(), "var(--site-width-wide)", nodes)
                            .map(placed),
                    ),
                    false => cards.extend(self.blocks.stack(Style::new(), nodes)),
                }
            }
            let columns = cards.len().clamp(1, 3);
            for some in cards.chunks(columns) {
                let mut row: Vec<(f64, Node)> = some.iter().map(|n| (1.0, n.clone())).collect();
                while row.len() < columns {
                    let empty = self.blocks.node("container", Style::new(), Vec::new());
                    row.push((1.0, empty));
                }
                out.extend(self.blocks.columns(Style::new(), row).map(Top::Loose));
            }
        }
        out.extend(loose.into_iter().map(Top::Loose));
        out
    }

    fn of_row(
        &mut self,
        spec: &FieldSpec,
        row: &BTreeMap<String, FieldValue>,
        level: u8,
    ) -> Vec<Node> {
        let mut out = Vec::new();
        for field in spec.fields.iter().filter(|f| f.key != "layout") {
            if let Some(value) = row.get(&field.key) {
                out.extend(self.one(field, value, level));
            }
        }
        out
    }

    fn one(&mut self, spec: &FieldSpec, value: &FieldValue, level: u8) -> Vec<Node> {
        let none = Style::new();
        match value {
            FieldValue::RichText(html) => self.blocks.flow(html, false, &none),
            FieldValue::Text(text)
                if spec.kind == FieldKind::Url || is_link(spec) && text.starts_with(['/', 'h']) =>
            {
                self.blocks
                    .button(&markup::escape_text(&spec.name), text, "main", none)
                    .into_iter()
                    .collect()
            }
            FieldValue::Text(text)
                if matches!(spec.kind, FieldKind::Text | FieldKind::LongText) =>
            {
                let html = markup::escape_text(text);
                let one = match is_heading(spec) {
                    true => self.blocks.heading(level, &html, none),
                    false => self.blocks.text(&html.replace('\n', "<br>"), None, none),
                };
                one.into_iter().collect()
            }
            FieldValue::Media(one) => vec![self.blocks.picture(one.key.clone(), &one.alt, none)],
            FieldValue::Gallery(all) => {
                let pictures = all
                    .iter()
                    .take(200)
                    .map(|m| self.blocks.picture(m.key.clone(), &m.alt, Style::new()));
                let pictures = pictures.collect();
                self.blocks.gallery(pictures, 3).into_iter().collect()
            }
            _ => {
                self.blocks.assets.note(
                    NoteKind::Field,
                    &spec.source,
                    "The old theme showed this on the page, or used it as a setting. It is not a text or a picture, so it was left out.",
                );
                Vec::new()
            }
        }
    }
}
