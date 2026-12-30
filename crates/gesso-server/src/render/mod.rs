//! Maps stored, published content to the shared renderer (`gesso_render`).
//!
//! The editor canvas (`editor/src/canvas/runtime.ts`) draws the same tags with
//! the same base stylesheet; `e2e/tests/canvas-parity.e2e.ts` compares the two.
//!
//! | kind            | tag                                         |
//! |-----------------|---------------------------------------------|
//! | page / root     | `div`                                       |
//! | section         | `section`                                   |
//! | container       | `div`                                       |
//! | heading         | `h1`..`h6` (default `h1`)                   |
//! | text            | `p` (`div` when it holds rich text)         |
//! | button          | `a` when it has a safe href, else `button`  |
//! | link            | `a`                                         |
//! | image           | `img` (+ `srcset` from media variants)      |
//! | collection-list | `div`, children repeated per published item |
//! | embed           | `div.gesso-embed` around a provider iframe  |
//! | list            | `ul` or `ol`, a line is an `li`             |
//! | quote           | `figure` of `blockquote` and `figcaption`   |
//! | table           | `div` around a `table`                      |
//! | tabs            | `div` of `details`                          |
//!
//! The tree is read as JSON so both stored shapes work: core nodes (`style`,
//! `text`, `binding`) and editor nodes (`props`, `style`, `content`). Content
//! keys come from `props` (falling back to non-string `style` entries such as
//! `level: 2`). String `style` entries are CSS and pass through the renderer's
//! allowlist; numeric `padding`/`gap` become px like on the canvas.

pub(crate) mod bound;
pub(crate) mod canvas;
mod item_page;
mod items;
pub(crate) mod layout;

pub(crate) use canvas::editor_blocks;
use gesso_core::addons;
use gesso_core::changes::MAX_NODES;
use gesso_core::content::Binding;
use gesso_core::css::{normalize_prop, style_prop, Key};
use gesso_core::repeat::OPTIONAL;
use gesso_db::published::PublishedPage;
use gesso_render::addon::Given;
use gesso_render::local::LocalRule;
use gesso_render::{
    player_of, FileAsset, ImageAsset, Marks, Place, RenderNode, RenderNodeKind, RenderPage, Seo,
    Special, Style,
};
use items::rich_images;
use serde_json::{Map, Value};
use std::collections::BTreeMap;

pub(crate) use item_page::{Subject, Template};
use items::filter_keys;
pub(crate) use items::{
    addon_blocks, code_gone, collection, forms, hrefs, image_field_values, image_srcs, item,
    item_with, link_names, listed_collections, marks, media_field_values, media_values, reached,
    read_keys, searches, take_texts, LongText,
};

/// Deeper nodes are dropped (stored trees are capped at 32 levels anyway).
const MAX_DEPTH: usize = 64;

/// Image metadata for published `src` URLs: size and resized variants.
pub trait MediaSource: Send + Sync {
    /// Full asset for `src`, or `None` to render a plain `<img src>`.
    fn resolve(&self, src: &str) -> Option<ImageAsset>;

    /// The file with this id, to download.
    fn file(&self, id: &str) -> Option<FileAsset>;

    /// Whether `src` names a file that was deleted from the library. Visitors
    /// get no image then instead of a broken one.
    fn deleted(&self, _src: &str) -> bool {
        false
    }

    /// The fields of the form with this id, as HTML.
    fn form(&self, _id: &str) -> Option<String> {
        None
    }
}

/// No media lookups (plain `src`, no `srcset`).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoMedia;

impl MediaSource for NoMedia {
    fn resolve(&self, _src: &str) -> Option<ImageAsset> {
        None
    }

    fn file(&self, _id: &str) -> Option<FileAsset> {
        None
    }
}

/// Keys read as node content or attributes, never as CSS.
const ATTR_KEYS: &[&str] = &[
    "alt",
    "anchor",
    "collection",
    "format",
    "href",
    "label",
    "level",
    "rich",
    "src",
    "text",
];

/// JSON tree the renderer and public API should see: stored extras (`href`,
/// `src`, `alt`, `level`) copied onto each node's `props`.
pub fn tree_with_props(p: &PublishedPage) -> Value {
    gesso_core::changes::merge_extras_into_tree(&p.tree, &p.seo)
}

/// Clean the rich text blocks of `tree`, as on a published page.
pub fn clean_rich_text(tree: &mut Value) {
    if is_rich(tree) {
        let clean = |holder: &mut Value| {
            for key in ["text", "content"] {
                if let Some(Value::String(html)) = holder.get_mut(key) {
                    *html = gesso_render::sanitize_rich_text(html);
                }
            }
        };
        clean(tree);
        for key in ["props", "style"] {
            if let Some(holder) = tree.get_mut(key) {
                clean(holder);
            }
        }
    }
    if let Some(Value::Array(children)) = tree.get_mut("children") {
        children.iter_mut().for_each(clean_rich_text);
    }
}

/// Published page → renderer page.
pub fn page(p: &PublishedPage, media: &dyn MediaSource) -> RenderPage {
    let tree_json = tree_with_props(p);
    let mut budget = MAX_NODES;
    let tree = node(&tree_json, media, 0, &mut budget)
        .unwrap_or_else(|| RenderNode::new("root", RenderNodeKind::Unknown));
    let mut page = RenderPage::new(&*p.id, &*p.slug, &*p.title, tree);
    page.updated_at = Some(iso_date(p.published_at));
    page.seo = seo(&p.seo);
    page
}

fn is_rich(n: &Value) -> bool {
    n.get("kind").and_then(Value::as_str) == Some("rich-text")
        || matches!(attr(n, "rich"), Some(Value::Bool(true)))
}

fn text_of(n: &Value) -> Option<&str> {
    attr_str(n, "text")
        .or_else(|| n.get("text").and_then(Value::as_str))
        .or_else(|| n.get("content").and_then(Value::as_str))
        .filter(|s| !s.is_empty())
}

/// Nothing to read in it. An empty paragraph is what is left of a text that
/// somebody deleted.
fn says_nothing(text: &str) -> bool {
    let mut rest = text;
    while !rest.is_empty() {
        let next = ["<p>", "</p>", "<br>", "&nbsp;"]
            .iter()
            .find_map(|blank| rest.strip_prefix(blank))
            .or_else(|| rest.strip_prefix(char::is_whitespace));
        match next {
            Some(next) => rest = next,
            None => return false,
        }
    }
    true
}

/// Whether a block still waits for its words, link or picture, and was made to
/// stay away from visitors until it has them.
fn waits(n: &Value) -> bool {
    let kind = kind_of(n);
    let site = |icon| gesso_core::icons::icon(icon).is_some_and(|icon| !icon.sites.is_empty());
    let has = match kind {
        RenderNodeKind::Image | RenderNodeKind::Audio => attr_str(n, "src"),
        // The mark of another site is there to lead to it.
        RenderNodeKind::Icon => match attr_str(n, "icon") {
            Some(icon) if site(icon) => attr_str(n, "href"),
            icon => icon,
        },
        RenderNodeKind::Button => attr_str(n, "label").or_else(|| text_of(n)),
        _ => text_of(n),
    };
    matches!(attr(n, OPTIONAL), Some(Value::Bool(true)))
        && has.is_none_or(says_nothing)
        && binding(n).is_none()
        && (kind == RenderNodeKind::Accordion || children(n).is_empty())
}

/// Whether a visitor finds something in it: words, a picture, a list. A line or
/// a drawing beside them says nothing alone.
fn shows(node: &RenderNode) -> bool {
    let own = match node.kind {
        RenderNodeKind::Section
        | RenderNodeKind::Container
        | RenderNodeKind::Divider
        | RenderNodeKind::List
        | RenderNodeKind::Quote
        | RenderNodeKind::Table
        | RenderNodeKind::Tabs
        | RenderNodeKind::Unknown => node.text.is_some(),
        RenderNodeKind::Icon => node.text.is_some() || node.href.is_some(),
        _ => true,
    };
    own || node.binding.is_some() || node.children.iter().any(shows)
}

fn obj<'a>(v: &'a Value, key: &str) -> Option<&'a Map<String, Value>> {
    v.get(key).and_then(Value::as_object)
}

/// A content attribute: `props[key]`, else a non-CSS `style[key]`.
fn attr<'a>(n: &'a Value, key: &str) -> Option<&'a Value> {
    obj(n, "props")
        .and_then(|p| p.get(key))
        .or_else(|| obj(n, "style").and_then(|s| s.get(key)))
}

fn attr_str<'a>(n: &'a Value, key: &str) -> Option<&'a str> {
    attr(n, key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
}

fn kind_of(n: &Value) -> RenderNodeKind {
    match n.get("kind").and_then(Value::as_str).unwrap_or("") {
        "section" => RenderNodeKind::Section,
        "container" | "columns" | "button-group" | "gallery" | "social-links" | "spacer" => {
            RenderNodeKind::Container
        }
        "heading" => RenderNodeKind::Heading,
        "text" | "rich-text" => RenderNodeKind::Text,
        "image" => RenderNodeKind::Image,
        "button" => RenderNodeKind::Button,
        "link" => RenderNodeKind::Link,
        "collection-list" => RenderNodeKind::CollectionList,
        "embed" => RenderNodeKind::Embed,
        "icon" => RenderNodeKind::Icon,
        "video" => RenderNodeKind::Video,
        "divider" => RenderNodeKind::Divider,
        "accordion" => RenderNodeKind::Accordion,
        "form" => RenderNodeKind::Form,
        "logo" => RenderNodeKind::Logo,
        "menu" => RenderNodeKind::Menu,
        "list" => RenderNodeKind::List,
        "quote" => RenderNodeKind::Quote,
        "table" => RenderNodeKind::Table,
        "tabs" => RenderNodeKind::Tabs,
        "code" => RenderNodeKind::Code,
        "audio" => RenderNodeKind::Audio,
        "breadcrumbs" => RenderNodeKind::Breadcrumbs,
        "contents" => RenderNodeKind::Contents,
        "search" => RenderNodeKind::Search,
        "modes" => RenderNodeKind::Modes,
        "languages" => RenderNodeKind::Languages,
        addons::KIND => RenderNodeKind::Addon,
        // `page` (editor) and `root` (core) render as a div, like the canvas.
        _ => RenderNodeKind::Unknown,
    }
}

/// What a node other than a list shows from an item.
fn binding(n: &Value) -> Option<Binding> {
    serde_json::from_value(n.get("binding")?.clone()).ok()
}

/// What a list repeats. The editor once kept the collection in its props.
fn list_binding(n: &Value) -> Option<Binding> {
    if kind_of(n) != RenderNodeKind::CollectionList {
        return None;
    }
    binding(n).or_else(|| {
        Some(Binding {
            collection: attr_str(n, "collection")?.to_owned(),
            ..Binding::default()
        })
    })
}

fn children(n: &Value) -> &[Value] {
    n.get("children")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn any(n: &Value, of: &dyn Fn(&Value) -> bool) -> bool {
    of(n) || children(n).iter().any(|c| any(c, of))
}

fn is_decorative(n: &Value) -> bool {
    matches!(attr(n, "decorative"), Some(Value::Bool(true)))
}

fn push_new(out: &mut Vec<String>, value: &str) {
    if !out.iter().any(|o| o == value) {
        out.push(value.to_owned());
    }
}

fn walk(n: &Value, depth: usize, f: &mut dyn FnMut(&Value)) {
    if depth >= MAX_DEPTH || !n.is_object() {
        return;
    }
    f(n);
    for c in children(n) {
        walk(c, depth + 1, f);
    }
}

/// Whether an address is of a library file that was deleted.
fn leads_to_gone(href: &str, media: &dyn MediaSource) -> bool {
    gesso_render::linked_file(href).is_some_and(|(src, id)| {
        media.resolve(id).is_none()
            && media.resolve(src).is_none()
            && (media.deleted(src) || media.deleted(id))
    })
}

/// The picture that attribute `key` names, unless its file was deleted.
fn picture(n: &Value, key: &str, media: &dyn MediaSource) -> Option<ImageAsset> {
    let src = attr_str(n, key).filter(|src| !media.deleted(src))?;
    let found = media.resolve(src);
    Some(found.unwrap_or_else(|| ImageAsset::new(src, "")))
}

/// What somebody wrote into a block of an add-on, without what is gone.
fn addon(n: &Value, media: &dyn MediaSource) -> Option<Given> {
    let map = |key: &str| {
        let map = attr(n, key).and_then(Value::as_object);
        map.cloned().unwrap_or_default()
    };
    let mut fields = Value::Object(map(addons::FIELDS));
    let mut images = BTreeMap::new();
    addons::rewrite(&mut fields, &mut |key, value| {
        match key {
            "src" if value.is_empty() || media.deleted(value) => return None,
            "src" => {
                let found = media.resolve(value);
                let found = found.unwrap_or_else(|| ImageAsset::new(value, ""));
                images.insert(value.to_owned(), found);
            }
            "href" if leads_to_gone(value, media) => return None,
            _ => {}
        }
        Some(value.to_owned())
    });
    Some(Given {
        block: attr_str(n, addons::BLOCK)?.to_owned(),
        fields: fields.as_object().cloned().unwrap_or_default(),
        options: map(addons::OPTIONS),
        images,
    })
}

/// What only this kind of block has.
fn special(n: &Value, kind: RenderNodeKind, media: &dyn MediaSource) -> Option<Special> {
    let on = |key: &str| (attr(n, key) == Some(&Value::Bool(true))).then_some(Special::On);
    match kind {
        RenderNodeKind::Icon => Some(Special::Icon(attr_str(n, "icon")?.to_owned())),
        RenderNodeKind::Video => {
            // Only films of the library: others can disappear, and the policy
            // of the site does not let them load.
            attr_str(n, "src").filter(|src| player_of(src) == Some("video"))?;
            Some(Special::Film(Box::new(picture(n, "src", media)?)))
        }
        RenderNodeKind::Audio => {
            attr_str(n, "src").filter(|src| player_of(src) == Some("audio"))?;
            Some(Special::Film(Box::new(picture(n, "src", media)?)))
        }
        RenderNodeKind::Addon => Some(Special::Addon(Box::new(addon(n, media)?))),
        RenderNodeKind::Embed => on("ask"),
        RenderNodeKind::List => match attr_str(n, "marks")? {
            "numbers" => Some(Special::Marks(Marks::Numbers)),
            "ticks" => Some(Special::Marks(Marks::Ticks)),
            "none" => Some(Special::Marks(Marks::None)),
            _ => None,
        },
        RenderNodeKind::Form => media.form(attr_str(n, "form")?).map(Special::Form),
        RenderNodeKind::Accordion => on("open"),
        RenderNodeKind::Menu => on("stacked"),
        RenderNodeKind::Contents => on("here"),
        _ => None,
    }
}

/// `child` as one part of the block around it. Words become that part
/// themselves, anything else stands inside it.
fn placed(child: RenderNode, place: Place) -> RenderNode {
    let words = child.kind == RenderNodeKind::Text && child.children.is_empty();
    // A cell without a value would move the others.
    let own = match place {
        Place::Row => child.kind == RenderNodeKind::Container,
        Place::Cell | Place::ColumnHead | Place::RowHead => words && child.binding.is_none(),
        _ => words,
    };
    let part = match own {
        true => child,
        false => RenderNode::new("", RenderNodeKind::Container).with_child(child),
    };
    part.with_special(Special::Place(place))
}

/// Tell the children of a list, a quote or a table what they are in it. The
/// canvas follows the same rules, see `placed` in `editor/src/canvas/runtime.ts`.
fn give_places(out: &mut RenderNode, n: &Value) {
    let children = std::mem::take(&mut out.children);
    let last = children.len().saturating_sub(1);
    let on = |key: &str| attr(n, key) == Some(&Value::Bool(true));
    let (head, side) = (on("head"), on("side"));
    let each = children.into_iter();
    out.children = match out.kind {
        RenderNodeKind::List => each.map(|c| placed(c, Place::Line)).collect(),
        RenderNodeKind::Quote => each
            .enumerate()
            .map(|(i, c)| match i {
                0 => placed(c, Place::Words),
                i if i == last => placed(c, Place::Source),
                _ => c,
            })
            .collect(),
        RenderNodeKind::Table => each
            .enumerate()
            .map(|(y, row)| {
                let mut row = placed(row, Place::Row);
                let cells = std::mem::take(&mut row.children);
                let cells = cells.into_iter().enumerate().map(|(x, cell)| {
                    let place = match (y, x) {
                        (0, _) if head => Place::ColumnHead,
                        (_, 0) if side => Place::RowHead,
                        _ => Place::Cell,
                    };
                    placed(cell, place)
                });
                row.children = cells.collect();
                row
            })
            .collect(),
        _ => each.collect(),
    };
}

pub(crate) fn node(
    n: &Value,
    media: &dyn MediaSource,
    depth: usize,
    budget: &mut usize,
) -> Option<RenderNode> {
    if depth >= MAX_DEPTH || *budget == 0 || !n.is_object() || waits(n) {
        return None;
    }
    *budget -= 1;
    let kind = kind_of(n);
    let id = n.get("id").and_then(Value::as_str).unwrap_or("");
    let mut out = RenderNode::new(id, kind);
    out.style = style(n);
    out.look = attr_str(n, "look").map(str::to_owned);
    let classes = obj(n, "props")
        .into_iter()
        .flat_map(gesso_core::blocks::classes);
    out.classes = classes.map(str::to_owned).collect();
    out.rich = is_rich(n);
    out.local = LocalRule::of(attr(n, "where"), attr_str(n, "local")).map(Box::new);
    let text = text_of(n);
    if let Some(html) = text.filter(|_| out.rich) {
        out.text_images = rich_images(html, media);
    }
    let href = attr_str(n, "href").filter(|href| !leads_to_gone(href, media));
    out.anchor = attr_str(n, "anchor")
        .filter(|s| gesso_core::changes::looks_like_anchor(s))
        .map(str::to_owned);
    match kind {
        RenderNodeKind::Heading => {
            out.level = Some(
                attr(n, "level")
                    .and_then(Value::as_u64)
                    .filter(|l| (1..=6).contains(l))
                    .map_or(1, |l| l as u8),
            );
            out.text = text.map(str::to_owned);
        }
        RenderNodeKind::Button => {
            let label = attr_str(n, "label");
            out.text = Some(label.or(text).unwrap_or("Button").to_owned());
            out.href = href.map(str::to_owned);
        }
        RenderNodeKind::Link => {
            // Around blocks that say it, as on a card of an imported page.
            let is_said = attr(n, "label") == Some(&Value::from("")) && !children(n).is_empty();
            out.text = text.or(href.filter(|_| !is_said)).map(str::to_owned);
            out.href = href.map(str::to_owned);
        }
        RenderNodeKind::Image => {
            out.image = picture(n, "src", media);
            if let Some(img) = &mut out.image {
                if let Some(alt) = attr_str(n, "alt") {
                    img.alt = alt.to_owned();
                }
                // Readers pass over it, whatever the library says about the file.
                if is_decorative(n) {
                    img.alt.clear();
                }
            }
        }
        RenderNodeKind::CollectionList => {
            out.binding = list_binding(n);
            // Which collection it is about is not known, so there is nothing to repeat.
            if out.binding.is_none() {
                return Some(out);
            }
        }
        RenderNodeKind::Embed | RenderNodeKind::Icon => {
            out.href = href.map(str::to_owned);
            out.text = text.map(str::to_owned);
        }
        RenderNodeKind::Logo => out.image = picture(n, "src", media),
        RenderNodeKind::Contents => {
            out.level = attr(n, "depth")
                .and_then(Value::as_u64)
                .filter(|l| (2..=4).contains(l))
                .map(|l| l as u8);
        }
        RenderNodeKind::Video => {
            out.image = picture(n, "poster", media);
            out.text = text.map(str::to_owned);
        }
        _ => out.text = text.map(str::to_owned),
    }
    out.special = special(n, kind, media);
    if kind != RenderNodeKind::CollectionList {
        out.binding = binding(n);
        out.format = attr_str(n, "format").map(str::to_owned);
    }
    let mut waiting = false;
    for c in children(n) {
        match node(c, media, depth + 1, budget) {
            Some(child) => out.children.push(child),
            None => waiting |= any(c, &waits),
        }
    }
    // A card in which nobody has written anything yet.
    if waiting && !shows(&out) {
        return None;
    }
    if matches!(
        kind,
        RenderNodeKind::List | RenderNodeKind::Quote | RenderNodeKind::Table
    ) {
        give_places(&mut out, n);
    }
    Some(out)
}

fn style(n: &Value) -> Style {
    let mut base = Style::default();
    if let Some(map) = obj(n, "style") {
        for (key, value) in map {
            if ATTR_KEYS.contains(&key.as_str()) {
                continue;
            }
            if let Some(v) = css_value(Key::split(key).prop, value) {
                // The renderer normalizes names and drops anything off the allowlist.
                base.set(key, v);
            }
        }
    }
    // Editor props the canvas turns into CSS.
    if let Some(props) = obj(n, "props") {
        for key in ["padding", "gap"] {
            if let Some(v) = props.get(key).filter(|v| v.is_number()) {
                if let Some(v) = css_value(key, v) {
                    base.props.entry(key.to_owned()).or_insert(v);
                }
            }
        }
    }
    base
}

pub(crate) fn css_value(prop: &str, value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => {
            let f = n.as_f64().filter(|f| f.is_finite())?;
            // Same bounds the canvas applies.
            let max = match prop {
                "padding" => Some(256.0),
                "gap" => Some(128.0),
                _ => None,
            };
            if max.is_some_and(|max| !(0.0..=max).contains(&f)) {
                return None;
            }
            let num = if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{f:.0}")
            } else {
                format!("{f}")
            };
            let px =
                normalize_prop(prop).is_some_and(|prop| style_prop(&prop).is_some_and(|p| p.px));
            Some(if px && f != 0.0 { num + "px" } else { num })
        }
        _ => None,
    }
}

fn seo(map: &Map<String, Value>) -> Seo {
    let s = |k: &str| map.get(k).and_then(Value::as_str).map(str::to_owned);
    Seo {
        title: s("title"),
        social_title: s("social_title"),
        social_description: s("social_description"),
        social_image: s("social_image"),
        metadata_enabled: matches!(map.get("metadata_enabled"), Some(Value::Bool(true))),
        image: None,
        description: s("description"),
        canonical: s("canonical"),
        noindex: matches!(map.get("noindex"), Some(Value::Bool(true))),
    }
}

/// Unix milliseconds → `YYYY-MM-DD` (UTC), for sitemap `<lastmod>`.
pub fn iso_date(ms: i64) -> String {
    let days = ms.div_euclid(86_400_000);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod block_tests;
#[cfg(test)]
mod tests;
