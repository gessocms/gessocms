//! Pages drawn with the block editor or a page builder, as blocks of ours.
//!
//! Each reader knows how one tool writes its pages down. What they find goes
//! through [`Blocks`], which knows ours. Everything here is data from a
//! stranger: sizes have limits, addresses and scripts go through the same
//! cleaning as any text, and nothing is ever run.

mod bricks;
mod codes;
mod custom;
mod elementor;
mod gutenberg;

use super::forms::{self, Forms};
use super::php;
use super::shortcodes::{self, Library};
use super::RawPost;
use crate::forms::fields::Field;
use crate::import::migrate::assets::Assets;
use crate::import::migrate::blocks::{put, Blocks, Style, Top};
use crate::import::migrate::bundle::{FieldSpec, FieldValue, Layout};
use crate::import::migrate::theme::Theme;
use gesso_core::content::Node;
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// Trees of Elementor that several pages show, by their id.
pub type Templates = BTreeMap<u64, Value>;

/// A tree larger than this is no page.
const MAX_TREE: usize = 8 * 1024 * 1024;

pub fn templates(posts: &[RawPost]) -> Templates {
    let all = posts.iter().filter(|p| p.kind == "elementor_library");
    let trees = all.filter_map(|p| Some((p.id, elementor_tree(p)?)));
    trees.take(500).collect()
}

fn elementor_tree(post: &RawPost) -> Option<Value> {
    let data = post
        .meta("_elementor_data")
        .filter(|d| d.len() <= MAX_TREE)?;
    let tree: Value = serde_json::from_str(data).ok()?;
    tree.as_array()
        .is_some_and(|t| !t.is_empty())
        .then_some(tree)
}

/// What a reader has to know about the site around the page.
pub struct Around<'a> {
    pub library: &'a dyn Library,
    pub theme: &'a Theme,
    pub templates: &'a Templates,
}

struct Page<'a> {
    blocks: Blocks<'a>,
    library: &'a dyn Library,
    templates: &'a Templates,
    forms: &'a mut Forms,
    /// Templates that show other templates.
    nested: usize,
}

/// The page as blocks, when it is more than a text. `title` is what stands
/// above it, unless it says so itself. `own` are the fields of the page.
pub fn page(
    post: &RawPost,
    content: &str,
    own: &[(FieldSpec, FieldValue)],
    title: Option<&str>,
    around: &Around<'_>,
    forms: &mut Forms,
    assets: &mut Assets,
) -> Option<Layout> {
    let mut page = Page {
        blocks: Blocks::new(assets, around.theme),
        library: around.library,
        templates: around.templates,
        forms,
        nested: 0,
    };
    let elementor = post.meta("_elementor_edit_mode") == Some("builder");
    let elementor = elementor.then(|| elementor_tree(post)).flatten();
    let bricks = ["_bricks_page_content_2", "_bricks_page_content"];
    let bricks = bricks.iter().find_map(|k| post.meta(k));
    let bricks = bricks.filter(|_| post.meta("_bricks_editor_mode") != Some("wordpress"));
    let bricks = bricks.and_then(|raw| match raw.starts_with('[') {
        true => serde_json::from_str(raw).ok(),
        false => php::unserialize(raw),
    });
    let mut tops = if let Some(tree) = elementor {
        page.elementor(&tree)
    } else if let Some(list) = bricks.filter(|b| !b.is_null()) {
        page.bricks(&list)
    } else if codes::is_drawn(content) {
        page.codes(content)
    } else if gutenberg::is_drawn(content) || page.has_form(content) {
        page.gutenberg(content)
    } else if !own.is_empty() {
        let all = page.raw(content, true, &Style::new());
        all.into_iter().map(Top::Loose).collect()
    } else {
        return None;
    };
    tops.extend(page.custom(own));
    page.blocks.page(title, tops)
}

/// Where a shortcode that shows a form begins.
fn form_at(html: &str) -> Option<usize> {
    let names = ["[contact-form", "[wpforms", "[gravityform"];
    names.iter().filter_map(|name| html.find(name)).min()
}

impl Page<'_> {
    /// HTML as people typed it, also with shortcodes in it.
    fn raw(&mut self, html: &str, autop: bool, style: &Style) -> Vec<Node> {
        if html.trim().is_empty() {
            return Vec::new();
        }
        if !html.contains('[') {
            return self.blocks.flow(html, autop, style);
        }
        let mut out = Vec::new();
        let mut rest = html;
        while let Some(at) = form_at(rest) {
            let Some(code) = shortcodes::parse(&rest[at..]) else {
                break;
            };
            out.extend(self.codeless(&rest[..at], autop, style));
            match forms::of_shortcode(&rest[at..], self.forms) {
                Some(key) => out.push(self.blocks.form(&key)),
                None => self.blocks.lost(
                    "form",
                    "The form is not in the export. Build it again and put it here.",
                ),
            }
            rest = &rest[at + code.len..];
        }
        out.extend(self.codeless(rest, autop, style));
        out
    }

    fn codeless(&mut self, html: &str, autop: bool, style: &Style) -> Vec<Node> {
        let html = shortcodes::expand(html, self.library, self.blocks.assets);
        self.blocks.flow(&html, autop, style)
    }

    fn has_form(&self, content: &str) -> bool {
        form_at(content).is_some_and(|at| shortcodes::parse(&content[at..]).is_some())
    }

    /// A form that is drawn on the page itself.
    fn form(&mut self, title: &str, fields: Vec<Field>) -> Option<Node> {
        let title = match title.trim() {
            "" | "New Form" => "Contact",
            title => title,
        };
        let key = self.forms.draw(title, fields);
        if key.is_none() {
            self.blocks
                .lost("form", "The form asks nothing that a form here can ask.");
        }
        key.map(|key| self.blocks.form(&key))
    }

    fn picture(&mut self, id: Option<u64>, src: &str, alt: &str, style: Style) -> Option<Node> {
        let known = id.and_then(|id| self.library.upload(id));
        let (src, alt) = match known {
            // The library has the picture in its full size.
            Some((url, known, _)) => (url, if alt.is_empty() { known } else { alt }),
            None => (src, alt),
        };
        self.blocks.image(src, alt, style)
    }
}

/// The value at `path`, when it is there.
fn at<'v>(value: &'v Value, path: &[&str]) -> &'v Value {
    path.iter().fold(value, |v, key| &v[*key])
}

pub(super) fn text_at<'v>(value: &'v Value, path: &[&str]) -> &'v str {
    at(value, path).as_str().unwrap_or("").trim()
}

/// A number, also one that is written as a text.
fn number(value: &Value) -> Option<f64> {
    let n = match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().trim_end_matches(['%', 'p', 'x']).parse().ok(),
        _ => None,
    };
    n.filter(|n| n.is_finite())
}

/// `10px`, for a number or a text that may have its unit.
fn length(value: &Value) -> Option<String> {
    match value {
        Value::Number(n) => Some(format!("{n}px")),
        Value::String(s) if s.trim().parse::<f64>().is_ok() => Some(format!("{}px", s.trim())),
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        _ => None,
    }
}

/// Four sides as one value, as long as every side is a length.
fn sides(style: &mut Style, key: &str, of: [Option<String>; 4]) {
    const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];
    if let [Some(top), Some(right), Some(bottom), Some(left)] = &of {
        put(style, key, &format!("{top} {right} {bottom} {left}"));
        return;
    }
    for (side, value) in SIDES.iter().zip(of) {
        if let Some(value) = value {
            put(style, &format!("{key}-{side}"), &value);
        }
    }
}

/// Whether something stands behind the block, so that it is a band of its own.
fn has_ground(node: &Node) -> bool {
    node.style.keys().any(|k| k.starts_with("background"))
        || node
            .children
            .first()
            .is_some_and(|c| c.style.get("z-index").is_some_and(|z| z == "-1"))
}

/// Bands for boxes, and texts that share one.
fn placed(node: Node) -> Top {
    match node.kind == "section" {
        true => Top::Band(node),
        false => Top::Loose(node),
    }
}

/// On which screens a block is not shown.
#[derive(Clone, Copy)]
struct Hidden {
    desktop: bool,
    tablet: bool,
    phone: bool,
}

impl Hidden {
    /// `None` for what nobody sees anywhere.
    fn of(desktop: bool, tablet: bool, phone: bool) -> Option<Self> {
        (!(desktop && tablet && phone)).then_some(Self {
            desktop,
            tablet,
            phone,
        })
    }

    fn apply(self, style: &mut Style) {
        let Self {
            desktop,
            tablet,
            phone,
        } = self;
        if !desktop && !tablet && !phone {
            return;
        }
        let shown = style
            .get("display")
            .cloned()
            .unwrap_or_else(|| json!("block"));
        let own = |hidden: bool| if hidden { json!("none") } else { shown.clone() };
        style.insert("display".into(), own(desktop));
        if tablet != desktop {
            style.insert("tablet:display".into(), own(tablet));
        }
        if phone != tablet {
            style.insert("mobile:display".into(), own(phone));
        }
    }
}
