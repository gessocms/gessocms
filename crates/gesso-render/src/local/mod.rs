//! One layout for many locations: what a page leaves out, says differently or
//! has more of at one of them, and the blocks that show what a location says
//! about itself.
//!
//! [`fit`] makes the tree of one page from the layout, before its bindings are
//! filled in. [`fill_values`] puts values such as `{town}` into its texts, after
//! that. [`Local`] is what lists and references look like there.

use crate::addon::{Addon, Block, Blocks, Given};
use crate::blocks::Special;
use crate::format::Formats;
use crate::model::{
    CollectionItem, FieldValue, ImageAsset, RenderNode, RenderNodeKind, RenderPage,
};
use crate::resolve::Current;
use gesso_core::local::{Kind, Parts, Section};
use gesso_core::places::{self, How, Spot, Where};
use gesso_core::values::Reads;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, LazyLock};

mod about;
pub use about::{about, address_of, clock, hours_of, position_of, spans, Hours, OtherDay};

/// Whether a location may change a block and what is in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Open {
    /// It may say it in its own words.
    Free,
    /// It may add sections there.
    Place,
}

/// What a block of a layout says about locations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalRule {
    /// The locations that have it. All of them without.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Where>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<Open>,
}

impl LocalRule {
    /// From the properties of a block.
    #[must_use]
    pub fn of(at: Option<&Value>, open: Option<&str>) -> Option<Self> {
        let rule = Self {
            at: at
                .and_then(|at| Where::deserialize(at).ok())
                .filter(|at| at.how != How::All && at.is_said()),
            open: open.and_then(|open| match open {
                "free" => Some(Open::Free),
                "place" => Some(Open::Place),
                _ => None,
            }),
        };
        (rule.at.is_some() || rule.open.is_some()).then_some(rule)
    }
}

/// Which items of a collection the lists of a page leave out.
pub trait Sees: Sync {
    /// `false` when a page has all items of the collection at this place.
    fn cares(&self, collection: usize) -> bool;
    fn sees(&self, collection: usize, item: usize) -> bool;
}

/// How the items of a site look from one page.
pub struct Local<'v> {
    pub sees: &'v (dyn Sees + 'v),
    /// Items that are different there, by their ids: another address or price.
    pub own: HashMap<String, CollectionItem>,
    /// The location of the page, which its bindings can read.
    pub place: Option<Current<'v>>,
}

/// What [`fit`] knows about the page.
pub struct Visit<'v> {
    /// `None` on a page that belongs to no location.
    pub spot: Option<&'v Spot>,
    pub parts: Option<&'v Parts>,
    /// Sections of head office at a place where locations may add some.
    pub shared: &'v [(String, Section)],
    /// The picture at an address of the library.
    pub picture: &'v dyn Fn(&str) -> ImageAsset,
    /// What a block of this module shows, by its name.
    pub given: &'v dyn Fn(&str) -> Option<Given>,
}

/// `node` as the page has it. `None` when it is not for this location.
#[must_use]
pub fn fit(node: RenderNode, visit: &Visit<'_>) -> Option<RenderNode> {
    fit_in(node, visit, false, false)
}

/// Whether [`fit`] would change anything about it.
#[must_use]
pub fn is_local(node: &RenderNode) -> bool {
    let own = match &node.special {
        Some(Special::Addon(given)) => is_block(&given.block),
        _ => false,
    };
    own || node.local.is_some() || node.children.iter().any(is_local)
}

/// Whether an element keeps its content away from the sides of the screen.
fn has_sides(node: &RenderNode) -> bool {
    let of = |key: &str| node.style.props.get(key).map(String::as_str);
    let is_room = |value: &str| !matches!(value.trim(), "" | "0" | "0px");
    let alone = ["padding-left", "padding-inline", "padding-inline-start"];
    if alone.iter().any(|key| of(key).is_some_and(is_room)) {
        return true;
    }
    // `1px calc(50% - 560px) 0` has three values.
    let mut depth = 0;
    let values = of("padding").unwrap_or_default().split(|c: char| {
        depth += i32::from(c == '(') - i32::from(c == ')');
        c == ' ' && depth == 0
    });
    let values: Vec<&str> = values.filter(|value| !value.is_empty()).collect();
    let side = values.get(1).or(values.first());
    side.is_some_and(|value| is_room(value))
}

/// `inside`: something around it keeps it away from the sides already.
fn fit_in(mut node: RenderNode, visit: &Visit<'_>, free: bool, inside: bool) -> Option<RenderNode> {
    let rule = node.local.take();
    if let Some(at) = rule.as_ref().and_then(|rule| rule.at.as_ref()) {
        let has = match visit.spot {
            Some(spot) => at.has(spot),
            // The page about a service that is not at a location.
            None => at.how != How::Only,
        };
        if !has {
            return None;
        }
    }
    let open = rule.as_ref().and_then(|rule| rule.open);
    let free = free || open == Some(Open::Free);
    if let Some(own) = visit
        .parts
        .filter(|_| free)
        .and_then(|p| p.own.get(&node.id))
    {
        say(&mut node, own, visit.picture);
    }
    if let Some(Special::Addon(given)) = &mut node.special {
        if is_block(&given.block) {
            let more = (visit.given)(&given.block)?;
            given.fields = more.fields;
            given.images = more.images;
        }
    }
    let inside = inside || has_sides(&node);
    let children = std::mem::take(&mut node.children);
    node.children = (children.into_iter())
        .filter_map(|child| fit_in(child, visit, free, inside))
        .collect();
    if open == Some(Open::Place) {
        let shared = visit.shared.iter();
        let shared = shared.filter(|(at, _)| *at == node.id).map(|(_, own)| own);
        let own = visit.parts.iter().flat_map(|parts| &parts.added);
        let own = own.filter(|section| section.at == node.id);
        // In line with the rest of the page, whoever drew the place.
        let room = match (inside, node.style.props.contains_key("gap")) {
            (false, _) => ROOM,
            (true, true) => "0",
            (true, false) => "var(--site-space-l) 0",
        };
        let new: Vec<_> = (shared.chain(own))
            .filter(|section| section.says())
            .map(|section| {
                let mut new = section_node(section, visit.picture);
                new.style.set("padding", room.into());
                new
            })
            .collect();
        node.children.extend(new);
        if node.children.is_empty() && node.text.is_none() {
            return None;
        }
    }
    Some(node)
}

/// Take the choices called one of `names` out of the lists in the forms. A list
/// that would have none left stays as it is, or nobody could send the form.
pub fn without_choices(node: &mut RenderNode, names: &[&str]) {
    if names.is_empty() || !crate::shell::has(node, RenderNodeKind::Form) {
        return;
    }
    let names: Vec<String> = (names.iter())
        .map(|name| {
            let mut out = String::new();
            crate::escape::escape_attr_into(name.trim(), &mut out);
            out
        })
        .collect();
    drop_choices(node, &names);
}

fn drop_choices(node: &mut RenderNode, names: &[String]) {
    if let Some(Special::Form(html)) = &mut node.special {
        let mut kept = String::with_capacity(html.len());
        let mut rest = html.as_str();
        while let Some((before, list)) = rest.split_once("<select") {
            let end = list.find("</select>").unwrap_or(list.len());
            let (list, after) = list.split_at(end);
            let mut lines = list.split_inclusive("</option>");
            let first = lines.next().unwrap_or_default();
            let mut left: Vec<&str> = lines.collect();
            let all = left.len();
            left.retain(|line| {
                let value = line.strip_prefix("<option value=\"");
                let value = value.and_then(|line| line.split_once('"'));
                value.is_none_or(|(value, _)| !names.iter().any(|name| name == value))
            });
            kept.push_str(before);
            kept.push_str("<select");
            kept.push_str(first);
            match left.is_empty() && all > 0 {
                true => kept.push_str(&list[first.len()..]),
                false => kept.extend(left),
            }
            rest = after;
        }
        kept.push_str(rest);
        *html = kept;
    }
    for child in &mut node.children {
        drop_choices(child, names);
    }
}

/// The words of a location in the place of those of the layout.
fn say(
    node: &mut RenderNode,
    own: &BTreeMap<String, String>,
    picture: &dyn Fn(&str) -> ImageAsset,
) {
    let of = |key: &str| own.get(key).map(String::as_str);
    if let Some(text) = of("label").or(of("text")) {
        node.text = Some(match node.rich {
            true => paragraphs(text),
            false => text.to_owned(),
        });
        node.text_images.clear();
        node.binding = None;
    }
    if let Some(href) = of("href") {
        node.href = Some(href.to_owned());
    }
    if let Some(src) = of("src").filter(|_| node.kind == RenderNodeKind::Image) {
        node.image = Some(picture(src));
        node.binding = None;
    }
    if let (Some(alt), Some(image)) = (of("alt"), &mut node.image) {
        alt.clone_into(&mut image.alt);
    }
}

/// Plain text as HTML. An empty line begins a paragraph.
fn paragraphs(text: &str) -> String {
    let mut out = String::new();
    for part in text.replace("\r\n", "\n").split("\n\n") {
        if part.trim().is_empty() {
            continue;
        }
        out.push_str("<p>");
        for (at, line) in part.trim().lines().enumerate() {
            if at > 0 {
                out.push_str("<br>");
            }
            crate::escape::escape_text_into(line, &mut out);
        }
        out.push_str("</p>");
    }
    out
}

fn styled(kind: RenderNodeKind, id: &str, style: &[(&str, &str)]) -> RenderNode {
    let mut node = RenderNode::new(id, kind);
    for (key, value) in style {
        node.style.set(key, (*value).to_owned());
    }
    node
}

/// Around a section that stands on its own.
const ROOM: &str = "var(--site-space-xl) var(--site-gutter)";

/// A section of a location, in the styles that the site has.
#[must_use]
pub fn section_node(section: &Section, picture: &dyn Fn(&str) -> ImageAsset) -> RenderNode {
    let id = |part: &str| format!("{}-{part}", section.id);
    let mut words = Vec::new();
    if !section.title.trim().is_empty() {
        let mut title = styled(RenderNodeKind::Heading, &id("title"), &[("margin", "0")]);
        title.look = Some("heading".into());
        title.level = Some(2);
        title.text = Some(section.title.trim().to_owned());
        words.push(title);
    }
    if !section.text.trim().is_empty() && section.kind != Kind::Picture {
        let style = [("margin", "0"), ("max-width", "38em")];
        let mut text = styled(RenderNodeKind::Text, &id("text"), &style);
        text.look = Some("body".into());
        words.push(text.with_rich(paragraphs(&section.text)));
    }
    if !section.href.is_empty() && !section.label.trim().is_empty() {
        let mut button = styled(RenderNodeKind::Button, &id("button"), &[]);
        button.look = Some("main".into());
        button.text = Some(section.label.trim().to_owned());
        button.href = Some(section.href.clone());
        words.push(button);
    }
    let shown = matches!(section.kind, Kind::Picture | Kind::Both | Kind::Text);
    let image = (shown && !section.src.is_empty()).then(|| {
        let style = [
            ("width", "100%"),
            ("height", "auto"),
            ("border-radius", "var(--site-radius-l)"),
        ];
        let mut node = styled(RenderNodeKind::Image, &id("picture"), &style);
        let mut image = picture(&section.src);
        if !section.alt.is_empty() {
            image.alt.clone_from(&section.alt);
        }
        node.image = Some(image);
        node
    });
    let column = [
        ("display", "flex"),
        ("flex-direction", "column"),
        ("gap", "var(--site-space-m)"),
        ("align-items", "flex-start"),
    ];
    let mut out = styled(RenderNodeKind::Section, &section.id, &[("padding", ROOM)]);
    let framed = section.kind == Kind::Notice;
    let beside = section.kind == Kind::Both && image.is_some() && !words.is_empty();
    if beside {
        for (key, value) in [
            ("display", "grid"),
            ("grid-template-columns", "minmax(0, 1fr) minmax(0, 1fr)"),
            ("tablet:grid-template-columns", "minmax(0, 1fr)"),
            ("gap", "var(--site-space-xl)"),
            ("align-items", "center"),
        ] {
            out.style.set(key, value.to_owned());
        }
        let mut inner = styled(RenderNodeKind::Container, &id("words"), &column);
        inner.children = words;
        out.children = std::iter::once(inner).chain(image).collect();
    } else if framed {
        let mut inner = styled(RenderNodeKind::Container, &id("words"), &column);
        inner.style.set("padding", "var(--site-space-l)".into());
        inner
            .style
            .set("background-color", "var(--site-surface)".into());
        inner
            .style
            .set("border-radius", "var(--site-radius-m)".into());
        inner.children = words;
        out.children = vec![inner];
    } else {
        for (key, value) in column {
            out.style.set(key, value.to_owned());
        }
        out.children = words.into_iter().chain(image).collect();
    }
    out
}

// ---------------------------------------------------------------- values in texts

/// A text that a page leaves out because a location has no such value.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Missing {
    pub node: String,
    pub name: String,
}

/// Put the values of a location into every text of `page`. A text that names
/// one the location does not have is left out, and named in the answer. `value`
/// gives `None` for a name that is no value at all: such a text stays.
pub fn fill_values(
    page: &mut RenderPage,
    value: &dyn Fn(&str) -> Option<String>,
) -> BTreeSet<Missing> {
    let mut missing = BTreeSet::new();
    fill_node(&mut page.tree, value, &mut missing);
    for (at, text) in [
        ("title", &mut page.seo.title),
        ("description", &mut page.seo.description),
    ] {
        let filled = text
            .as_deref()
            .map(|text| filled(text, Reads::Plain, value));
        match filled {
            Some(Ok(Some(new))) => *text = Some(new),
            Some(Err(names)) => {
                *text = None;
                missing.extend(names.into_iter().map(|name| Missing {
                    node: at.to_owned(),
                    name,
                }));
            }
            _ => {}
        }
    }
    missing
}

/// `None` when there is nothing to fill in.
fn filled(
    text: &str,
    reads: Reads,
    value: &dyn Fn(&str) -> Option<String>,
) -> Result<Option<String>, Vec<String>> {
    if !text.contains('{') || !places::names(text).any(|name| value(name).is_some()) {
        return Ok(None);
    }
    let known = |name: &str| value(name).or_else(|| Some(format!("{{{name}}}")));
    places::filled_as(text, reads, known).map(Some)
}

/// Whether the node stays.
fn fill_node(
    node: &mut RenderNode,
    value: &dyn Fn(&str) -> Option<String>,
    missing: &mut BTreeSet<Missing>,
) -> bool {
    if node.kind == RenderNodeKind::Code {
        return true;
    }
    let mut stays = true;
    let id = node.id.clone();
    let mut lacks = |names: Vec<String>| {
        missing.extend(names.into_iter().map(|name| Missing {
            node: id.clone(),
            name,
        }));
    };
    if let Some(text) = &mut node.text {
        let new = match node.rich {
            true => rich(text, value, &mut lacks),
            false => filled(text, Reads::Plain, value).unwrap_or_else(|names| {
                lacks(names);
                stays = false;
                None
            }),
        };
        if let Some(new) = new {
            *text = new;
        }
    }
    if let Some(href) = &mut node.href {
        match filled(href, Reads::Link, value) {
            Ok(Some(new)) => *href = new,
            Ok(None) => {}
            Err(names) => {
                lacks(names);
                stays = false;
            }
        }
    }
    if let Some(image) = &mut node.image {
        match filled(&image.alt, Reads::Plain, value) {
            Ok(Some(new)) => image.alt = new,
            Ok(None) => {}
            Err(_) => image.alt.clear(),
        }
    }
    if !stays {
        return false;
    }
    let before = node.children.len();
    node.children
        .retain_mut(|child| fill_node(child, value, missing));
    // A box that had nothing but such a text.
    before == 0 || !node.children.is_empty() || node.text.is_some()
}

/// The same for HTML. Only the paragraph or the line with the text goes.
fn rich(
    html: &str,
    value: &dyn Fn(&str) -> Option<String>,
    lacks: &mut dyn FnMut(Vec<String>),
) -> Option<String> {
    if !html.contains('{') {
        return None;
    }
    let mut out = String::with_capacity(html.len());
    let mut changed = false;
    let mut rest = html;
    while !rest.is_empty() {
        let end = BLOCKS
            .iter()
            .filter_map(|tag| Some(rest.find(tag)? + tag.len()))
            .min();
        let (part, more) = rest.split_at(end.unwrap_or(rest.len()));
        rest = more;
        match filled(part, Reads::Html, value) {
            Ok(Some(new)) => {
                out.push_str(&new);
                changed = true;
            }
            Ok(None) => out.push_str(part),
            Err(names) => {
                lacks(names);
                changed = true;
                // What was open before it stays open.
                let from = OPENS.iter().filter_map(|tag| part.rfind(tag)).max();
                out.push_str(&part[..from.unwrap_or(0)]);
            }
        }
    }
    changed.then_some(out)
}

const BLOCKS: [&str; 7] = ["</p>", "</li>", "</h2>", "</h3>", "</h4>", "</h5>", "</h6>"];
const OPENS: [&str; 7] = ["<p", "<li", "<h2", "<h3", "<h4", "<h5", "<h6"];

// ---------------------------------------------------------------- the blocks

/// In front of the names of the blocks in this module.
const OWN: &str = "gesso-locations/";
pub const HOURS: &str = "gesso-locations/hours";
pub const CONTACT: &str = "gesso-locations/contact";
pub const MAP: &str = "gesso-locations/map";
pub const PRICES: &str = "gesso-locations/prices";
pub const FINDER: &str = "gesso-locations/finder";
/// Where the finder reads all locations.
pub const FINDER_FILE: &str = "locations.json";
/// Most locations that stand in the page of the finder itself.
pub const FINDER_LISTED: usize = 300;

/// What a block about locations shows. `None` for any other block.
pub fn shown_in(node: &mut RenderNode) -> Option<&mut Given> {
    match &mut node.special {
        Some(Special::Addon(given)) if is_block(&given.block) => Some(given),
        _ => None,
    }
}

#[must_use]
pub fn is_block(name: &str) -> bool {
    name.starts_with(OWN)
}

static ADDON: LazyLock<(Addon, Vec<Arc<Block>>)> = LazyLock::new(|| {
    let addon = Addon::read(include_bytes!("blocks.json")).expect("blocks.json is an add-on");
    let blocks = Blocks::of(&addon);
    (addon, blocks)
});

/// The blocks that show what a location says about itself.
#[must_use]
pub fn own_blocks() -> &'static [Arc<Block>] {
    &ADDON.1
}

/// What the blocks say in a language.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Words {
    /// From Monday on.
    pub days: [String; 7],
    pub hours: String,
    pub closed: String,
    pub special: String,
    pub contact: String,
    pub way: String,
    pub book: String,
    pub prices: String,
    pub find: String,
    pub asks: String,
    pub here: String,
    pub nothing: String,
    pub all: String,
    pub map: String,
}

static WORDS: LazyLock<HashMap<String, Words>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("words.json")).expect("words.json has every word")
});

/// The words in the language `lang`, or in English.
#[must_use]
pub fn local_words(lang: &str) -> &'static Words {
    let lang = lang.to_ascii_lowercase();
    let primary = match lang.split(['-', '_']).next().unwrap_or_default() {
        "nb" | "nn" => "no",
        primary => primary,
    };
    WORDS.get(primary).unwrap_or_else(|| &WORDS["en"])
}

/// One more line in the list of prices.
#[derive(Debug, Clone, Default)]
pub struct Priced {
    pub name: String,
    pub page: Option<String>,
    /// Its own sentence, or the summary.
    pub about: String,
    pub price: String,
}

fn text(value: &str) -> Value {
    json!({ "text": value })
}

fn link(value: &str) -> Value {
    json!({ "href": value })
}

fn list(rows: Vec<Value>) -> Value {
    json!({ "list": rows })
}

fn fields(all: Vec<(&str, Value)>) -> Map<String, Value> {
    all.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

fn shown<'i>(item: &'i CollectionItem, key: &str) -> &'i str {
    match item.data.get(key) {
        Some(
            FieldValue::Text(text)
            | FieldValue::LongText(text)
            | FieldValue::Email(text)
            | FieldValue::Date(text),
        ) => text.trim(),
        _ => "",
    }
}

/// What the block `name` shows at `place`. `today` is `2027-01-31`.
#[must_use]
pub fn given(
    name: &str,
    place: &CollectionItem,
    priced: &dyn Fn() -> Vec<Priced>,
    lang: &str,
    today: &str,
) -> Option<Given> {
    let words = local_words(lang);
    let mut images = BTreeMap::new();
    let all = match name {
        HOURS => {
            let hours = hours_of(place);
            let days = about::week(&hours, lang);
            let special: Vec<_> = hours
                .other
                .iter()
                .filter(|day| day.until.as_str() >= today)
                .collect();
            if days.is_empty() && special.is_empty() {
                return None;
            }
            let formats = Formats::new(lang);
            let days = days
                .into_iter()
                .map(|(day, hours)| json!({ "day": text(&day), "hours": text(&hours) }));
            let special = special.into_iter().map(|day| {
                let date = |d: &str| formats.date("date:long", d).unwrap_or_else(|| d.to_owned());
                let days = match day.from == day.until {
                    true => date(&day.from),
                    false => format!("{} – {}", date(&day.from), date(&day.until)),
                };
                let hours = match &day.times {
                    Some((opens, closes)) => about::span(opens, closes, lang),
                    None => words.closed.clone(),
                };
                json!({ "day": text(&days), "hours": text(&hours), "note": text(&day.note) })
            });
            fields(vec![
                ("title", text(&words.hours)),
                ("more", text(&words.special)),
                ("days", list(days.collect())),
                ("special", list(special.collect())),
            ])
        }
        CONTACT => {
            let of = |key| shown(place, key);
            let town = [of("postcode"), of("town")].join(" ");
            let (phone, email, book) = (of("phone"), of("email"), of("book"));
            let route = about::route(place).unwrap_or_default();
            if [of("street"), town.trim(), phone, email, book]
                .iter()
                .all(|v| v.is_empty())
            {
                return None;
            }
            let call: String = phone
                .chars()
                .filter(|c| c.is_ascii_digit() || *c == '+')
                .collect();
            let mut all = vec![
                ("title", text(&words.contact)),
                ("street", text(of("street"))),
                ("town", text(town.trim())),
                ("region", text(of("region"))),
                ("phone", text(phone)),
                ("email", text(email)),
                ("way", text(&words.way)),
                ("book", text(&words.book)),
            ];
            if !call.is_empty() {
                all.push(("call", link(&format!("tel:{call}"))));
            }
            if !email.is_empty() {
                all.push(("write", link(&format!("mailto:{email}"))));
            }
            if !route.is_empty() {
                all.push(("route", link(&route)));
            }
            if !book.is_empty() {
                all.push(("booking", link(book)));
            }
            fields(all)
        }
        MAP => {
            let Some(FieldValue::Image(map)) = place.data.get("map") else {
                return None;
            };
            let mut map = map.clone();
            if map.alt.trim().is_empty() {
                map.alt = format!("{}: {}", words.map, address_of(place));
            }
            let mut all = vec![
                ("picture", json!({ "src": map.src, "alt": map.alt })),
                ("way", text(&words.way)),
            ];
            if let Some(route) = about::route(place) {
                all.push(("route", link(&route)));
            }
            images.insert(map.src.clone(), map);
            fields(all)
        }
        PRICES => {
            let rows: Vec<Value> = priced()
                .into_iter()
                .map(|one| {
                    let mut row = json!({
                        "name": text(&one.name), "about": text(&one.about), "price": text(&one.price),
                    });
                    if let Some(page) = &one.page {
                        row["page"] = link(page);
                    }
                    row
                })
                .collect();
            if rows.is_empty() {
                return None;
            }
            fields(vec![
                ("title", text(&words.prices)),
                ("services", list(rows)),
            ])
        }
        _ => return None,
    };
    Some(Given {
        block: name.to_owned(),
        fields: all,
        options: Map::new(),
        images,
    })
}

/// What the finder shows of these locations. `service` is the id of the one
/// thing that all of them offer, on a page about it.
#[must_use]
pub fn finder(places: &[&CollectionItem], service: Option<&str>, lang: &str) -> Given {
    let words = local_words(lang);
    let mut sorted: Vec<&&CollectionItem> = places.iter().collect();
    let key = |p: &CollectionItem| {
        let by = |key| shown(p, key).to_lowercase();
        (by("region"), by("town"), p.title.to_lowercase())
    };
    sorted.sort_by_cached_key(|place| key(place));
    let mut last = "";
    let rows = sorted.into_iter().take(FINDER_LISTED).map(|place| {
        let region = shown(place, "region");
        let phone = shown(place, "phone");
        let call: String = phone
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == '+')
            .collect();
        let mut row = json!({
            "name": text(&place.title),
            "address": text(&address_of(place)),
            "phone": text(phone),
            "region": text(if region == last { "" } else { region }),
        });
        last = region;
        if let Some(url) = &place.url {
            row["page"] = link(url);
        }
        if !call.is_empty() {
            row["call"] = link(&format!("tel:{call}"));
        }
        row
    });
    let rows = rows.collect();
    Given {
        block: FINDER.to_owned(),
        fields: fields(vec![
            ("title", text(&words.find)),
            ("asks", text(&words.asks)),
            ("here", text(&words.here)),
            ("nothing", text(&words.nothing)),
            ("service", text(service.unwrap_or_default())),
            ("places", list(rows)),
        ]),
        options: Map::new(),
        images: BTreeMap::new(),
    }
}

/// `html` of the finder with the box above its list. Blocks have no forms of
/// their own, and this one does nothing without the script of the finder, so
/// its styles leave it out where there are none.
#[must_use]
pub fn with_box(html: String, given: &Given) -> String {
    let Some(at) = html.find("x-finder\"") else {
        return html;
    };
    let Some(end) = html[at..].find('>') else {
        return html;
    };
    let (before, after) = html.split_at(at + end + 1);
    let mut out = String::with_capacity(html.len() + 200);
    out.push_str(before);
    let words = |key: &str| given.fields.get(key).and_then(|f| f["text"].as_str());
    let words = |key: &str| words(key).unwrap_or_default();
    out.push_str(
        "<form class=\"x-find\" role=\"search\"><input class=\"x-box\" type=\"search\" name=\"place\" autocomplete=\"postal-code\"",
    );
    for name in [" placeholder", " aria-label"] {
        out.push_str(name);
        out.push_str("=\"");
        crate::escape::escape_attr_into(words("asks"), &mut out);
        out.push('"');
    }
    out.push('>');
    if given.options.get("position") != Some(&Value::Bool(false)) {
        out.push_str("<button class=\"x-go\" type=\"button\">");
        crate::escape::escape_text_into(words("here"), &mut out);
        out.push_str("</button>");
    }
    out.push_str("</form>");
    out.push_str(after);
    out
}

/// Whether visitors can look for a location in `tree`, and with their position.
#[must_use]
pub fn finds(tree: &RenderNode) -> Option<bool> {
    let mut found = None;
    crate::blocks::addons(tree, &mut |given| {
        if given.block == FINDER {
            let asks = given.options.get("position") != Some(&Value::Bool(false));
            found = Some(found.unwrap_or(false) || asks);
        }
    });
    found
}

#[cfg(test)]
mod tests;
