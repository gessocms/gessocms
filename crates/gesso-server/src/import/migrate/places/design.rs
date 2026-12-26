//! One design for the pages of many places, made from their old pages.
//!
//! A section that most places have is there once. A sentence in it that says
//! something else at each place becomes a field, and a section of only a few
//! places stays with them as a text.

use super::facts::{lines_in, Line};
use super::mask::{fill, has_value, outline, Mask, VALUES};
use super::*;
use crate::import::migrate::blocks::{put, Style};
use crate::import::migrate::markup;
use crate::import::migrate::pieces::pieces;
use gesso_core::changes::NodeExtras;
use gesso_core::content::{new_id, Binding, ListConfig, Node};
use gesso_core::local::Section;
use gesso_core::values::Reads;
use serde_json::json;

/// Fields that sentences may take. A design with more is not the same design.
const MAX_SLOTS: usize = 40;
/// Sections of one page that are compared.
const MAX_SECTIONS: usize = 200;

pub struct Made {
    pub places: Vec<Place>,
    pub fields: Vec<FieldSpec>,
    pub template: Layout,
    pub decisions: Vec<Decision>,
}

/// Builds blocks beside those that were there.
#[derive(Default)]
struct Draw {
    extras: NodeExtras,
}

impl Draw {
    fn node(&mut self, kind: &str, look: &[(&str, &str)], children: Vec<Node>) -> Node {
        let mut style = Style::new();
        for (key, value) in look {
            put(&mut style, key, value);
        }
        Node {
            id: new_id(),
            kind: kind.to_owned(),
            style,
            text: None,
            binding: None,
            children,
        }
    }

    fn say(&mut self, node: &Node, key: &str, value: Value) {
        let own = self.extras.entry(node.id.clone()).or_default();
        own.insert(key.to_owned(), value);
    }

    fn heading(&mut self, level: u8, text: &str) -> Node {
        let mut node = self.node("heading", &[("margin", "0")], Vec::new());
        node.text = Some(text.to_owned());
        self.say(&node, "level", json!(level));
        node
    }

    fn shown(&mut self, kind: &str, field: &str, look: &[(&str, &str)]) -> Node {
        let mut node = self.node(kind, look, Vec::new());
        node.binding = Some(bound(Some(field), &[]));
        node
    }

    fn band(&mut self, width: &str, nodes: Vec<Node>) -> Node {
        let column = self.node(
            "container",
            &[
                ("display", "flex"),
                ("flex-direction", "column"),
                ("gap", "var(--site-space-l)"),
                ("width", "100%"),
                ("max-width", width),
                ("margin", "0 auto"),
            ],
            nodes,
        );
        self.node(
            "section",
            &[
                ("padding", "56px var(--site-gutter)"),
                ("mobile:padding", "36px var(--site-gutter)"),
            ],
            vec![column],
        )
    }
}

fn bound(field: Option<&str>, props: &[(&str, &str)]) -> Binding {
    Binding {
        collection: LOCATIONS.into(),
        field: field.map(str::to_owned),
        props: props
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        ..Binding::default()
    }
}

/// How to reach the place and when it is open, without a word of its own
/// besides the names of the fields.
fn reach(draw: &mut Draw, title: Option<&str>, hours: Option<&str>, words: &[String]) -> Node {
    let mut first: Vec<Node> = Vec::new();
    first.extend(title.map(|t| draw.heading(2, t)));
    first.push(draw.shown("text", "street", &[("margin", "0")]));
    let mut line = Vec::new();
    for field in ["postcode", "town", "region"] {
        line.push(draw.shown("text", field, &[("margin", "0")]));
    }
    first.push(draw.node(
        "container",
        &[("display", "flex"), ("flex-wrap", "wrap"), ("gap", "0 8px")],
        line,
    ));
    let phone = draw.shown("text", "phone", &[("margin", "0")]);
    first.push(phone);
    let mut mail = draw.shown("link", "email", &[]);
    mail.binding = Some(bound(Some("email"), &[("href", "email")]));
    first.push(mail);
    for html in words {
        let mut node = draw.node("text", &[("margin", "0")], Vec::new());
        node.text = Some(html.clone());
        draw.say(&node, "rich", json!(true));
        first.push(node);
    }
    let gap = [
        ("display", "flex"),
        ("flex-direction", "column"),
        ("gap", "6px"),
    ];
    let first = draw.node("container", &gap, first);
    let row = ["hours.day", "hours.opens", "hours.closes"]
        .map(|field| draw.shown("text", field, &[("margin", "0")]));
    let row = draw.node(
        "container",
        &[
            ("display", "grid"),
            ("grid-template-columns", "1fr auto auto"),
            ("gap", "0 16px"),
        ],
        row.into(),
    );
    let mut list = draw.node(
        "collection-list",
        &[
            ("display", "flex"),
            ("flex-direction", "column"),
            ("gap", "4px"),
            ("width", "100%"),
        ],
        vec![row],
    );
    let mut binding = bound(Some("hours"), &[]);
    binding.list = Some(ListConfig::default());
    list.binding = Some(binding);
    let mut second: Vec<Node> = Vec::new();
    second.extend(hours.map(|t| draw.heading(3, t)));
    second.push(list);
    let second = draw.node("container", &gap, second);
    let grid = draw.node(
        "container",
        &[
            ("display", "grid"),
            ("grid-template-columns", "1fr 1fr"),
            ("gap", "32px 64px"),
            ("mobile:grid-template-columns", "1fr"),
        ],
        vec![first, second],
    );
    let band = draw.band("var(--site-width-wide)", vec![grid]);
    draw.say(&band, "anchor", json!("contact"));
    band
}

/// The page of a location whose old website had only fields.
pub fn plain(of: &BundleCollection) -> Layout {
    let mut draw = Draw::default();
    let has = |key: &str| of.items.iter().any(|i| i.has(key));
    let mut top = Vec::new();
    let mut title = draw.heading(1, "");
    title.text = None;
    title.binding = Some(bound(Some("$title"), &[]));
    draw.say(&title, "look", json!("title"));
    top.push(title);
    if has(EXCERPT) {
        top.push(draw.shown(
            "text",
            EXCERPT,
            &[("margin", "0"), ("font-size", "1.25rem")],
        ));
    }
    if has(IMAGE) {
        let mut photo = draw.node(
            "image",
            &[
                ("width", "100%"),
                ("height", "auto"),
                ("border-radius", "8px"),
            ],
            Vec::new(),
        );
        photo.binding = Some(bound(None, &[("src", IMAGE), ("alt", "$title")]));
        top.push(photo);
    }
    if has(BODY) {
        top.push(draw.shown("text", BODY, &[]));
    }
    let known: BTreeSet<String> = standard().into_iter().map(|f| f.key).collect();
    for f in of
        .fields
        .iter()
        .filter(|f| !known.contains(&f.key) && f.key != BODY)
    {
        let is_text = matches!(
            f.kind,
            FieldKind::Text
                | FieldKind::LongText
                | FieldKind::RichText
                | FieldKind::Number
                | FieldKind::Select
        );
        if is_text && has(&f.key) {
            top.push(draw.shown("text", &f.key, &[("margin", "0")]));
        }
    }
    let mut bands = vec![draw.band("var(--site-width)", top)];
    bands.push(more(&mut draw, new_id()));
    if has("people") {
        bands.push(people(&mut draw));
    }
    bands.push(reach(&mut draw, None, None, &[]));
    let tree = draw.node("page", &[], bands);
    Layout {
        tree,
        extras: draw.extras,
    }
}

/// Where a location adds sections of its own. Without one it is not there.
fn more(draw: &mut Draw, id: String) -> Node {
    let mut node = draw.node("section", &[], Vec::new());
    node.id = id;
    draw.say(&node, "local", json!("place"));
    node
}

fn people(draw: &mut Draw) -> Node {
    let mut photo = draw.node(
        "image",
        &[
            ("width", "100%"),
            ("height", "auto"),
            ("aspect-ratio", "1 / 1"),
            ("object-fit", "cover"),
            ("border-radius", "8px"),
        ],
        Vec::new(),
    );
    photo.binding = Some(bound(
        None,
        &[("src", "people.photo"), ("alt", "people.name")],
    ));
    let mut name = draw.heading(3, "");
    name.text = None;
    name.binding = Some(bound(Some("people.name"), &[]));
    let job = draw.shown("text", "people.job", &[("margin", "0")]);
    let gap = [
        ("display", "flex"),
        ("flex-direction", "column"),
        ("gap", "6px"),
    ];
    let card = draw.node("container", &gap, vec![photo, name, job]);
    let mut list = draw.node(
        "collection-list",
        &[
            ("display", "grid"),
            ("grid-template-columns", "1fr 1fr 1fr"),
            ("gap", "24px 32px"),
            ("mobile:grid-template-columns", "1fr 1fr"),
        ],
        vec![card],
    );
    let mut binding = bound(Some("people"), &[]);
    binding.list = Some(ListConfig::default());
    list.binding = Some(binding);
    only_with(draw.band("var(--site-width-wide)", vec![list]), "people")
}

/// A place that has nothing in `field` does not get an empty stripe.
fn only_with(mut band: Node, field: &str) -> Node {
    band.binding = Some(bound(None, &[("shown", field)]));
    band
}

/// What the pages of all places said about a section that they share.
#[derive(Default)]
pub struct Around {
    /// Where a link of the old pages leads on the new one: `#contact`.
    pub links: BTreeMap<String, String>,
    /// Names of the old pages, for what this one shows in their place.
    pub contact: Option<String>,
    pub hours: Option<String>,
    pub words: Vec<String>,
    pub services: Option<String>,
    /// Whether they offer services that have pages.
    pub offers: bool,
}

/// A page that is a text, as blocks.
fn as_layout(page: &BundlePage) -> Layout {
    let mut draw = Draw::default();
    let mut nodes = vec![draw.heading(1, &markup::escape_text(&page.title))];
    let mut bands: Vec<Node> = Vec::new();
    for piece in pieces(&page.body).into_iter().take(1_000) {
        let is_heading = piece.starts_with("<h");
        if is_heading && !nodes.is_empty() {
            let nodes = std::mem::take(&mut nodes);
            bands.push(draw.band("42em", nodes));
        }
        let inner = piece
            .split_once('>')
            .and_then(|(_, rest)| rest.rsplit_once("</"));
        match (is_heading, inner) {
            (true, Some((text, _))) => {
                nodes.push(draw.heading(2, &markup::escape_text(&markup::plain(text))))
            }
            _ => {
                let mut node = draw.node("text", &[], Vec::new());
                node.text = Some(piece.to_owned());
                draw.say(&node, "rich", json!(true));
                nodes.push(node);
            }
        }
    }
    bands.push(draw.band("42em", nodes));
    bands.truncate(MAX_SECTIONS);
    let tree = draw.node("page", &[], bands);
    Layout {
        tree,
        extras: draw.extras,
    }
}

/// The page of a place, ready to be compared.
struct Side {
    layout: Layout,
    mask: Mask,
    /// By what each section is called, with a number for the second of a name.
    keys: Vec<String>,
}

fn first_heading(node: &Node) -> Option<&str> {
    match node.kind == "heading" {
        true => node.text.as_deref(),
        false => node.children.iter().find_map(first_heading),
    }
}

fn kinds(node: &Node, out: &mut String) {
    out.push_str(&node.kind);
    out.push('(');
    node.children.iter().for_each(|c| kinds(c, out));
    out.push(')');
}

impl Side {
    fn of(place: &Place) -> Option<Self> {
        let page = place.home.as_ref()?;
        let layout = page.layout.clone().unwrap_or_else(|| as_layout(page));
        let mask = Mask::new(&place.facts, place.base.as_deref());
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        let mut keys = Vec::new();
        for (i, section) in layout.tree.children.iter().take(MAX_SECTIONS).enumerate() {
            let key = match first_heading(section) {
                // The title of a page is another one at every place.
                Some(_) if i == 0 => "top".to_owned(),
                Some(text) => markup::plain(&mask.text(text)).to_lowercase(),
                None => {
                    let mut out = String::new();
                    kinds(section, &mut out);
                    out
                }
            };
            let count = seen.entry(key.clone()).or_default();
            *count += 1;
            keys.push(format!("{key}#{count}"));
        }
        Some(Self { layout, mask, keys })
    }

    fn section(&self, key: &str) -> Option<&Node> {
        let at = self.keys.iter().position(|k| k == key)?;
        self.layout.tree.children.get(at)
    }
}

/// Every block of `node` beside the same one of `other`, when both are built
/// the same way.
fn beside<'n>(node: &'n Node, other: &'n Node, out: &mut Vec<(&'n Node, &'n Node)>) -> bool {
    if node.kind != other.kind || node.children.len() != other.children.len() {
        return false;
    }
    out.push((node, other));
    let mut pairs = node.children.iter().zip(&other.children);
    pairs.all(|(a, b)| beside(a, b, out))
}

fn said<'l>(layout: &'l Layout, node: &Node, key: &str) -> Option<&'l str> {
    layout.extras.get(&node.id)?.get(key)?.as_str()
}

/// The part most sides agree on, when at least half of them do.
fn most(all: &[Option<String>]) -> Option<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for one in all.iter().flatten() {
        *counts.entry(one).or_default() += 1;
    }
    let known: usize = counts.values().sum();
    let (text, count) = counts.into_iter().rev().max_by_key(|(_, n)| *n)?;
    (count * 2 >= known && (count > 1 || known == 1)).then(|| text.to_owned())
}

/// The words of a section, for a place that keeps it as a text.
fn words_of(section: &Node, layout: &Layout) -> String {
    fn walk(node: &Node, layout: &Layout, out: &mut String) {
        let is_rich = layout.extras.get(&node.id).and_then(|s| s.get("rich")) == Some(&json!(true));
        let href = said(layout, node, "href");
        if let Some(text) = node.text.as_deref().filter(|t| !t.trim().is_empty()) {
            let html = match is_rich {
                true => text.to_owned(),
                false => markup::escape_text(text),
            };
            let is_block = [
                "<p",
                "<ul",
                "<ol",
                "<h",
                "<table",
                "<blockquote",
                "<pre",
                "<figure",
            ]
            .iter()
            .any(|t| html.starts_with(t));
            match (node.kind.as_str(), href) {
                ("heading", _) => out.push_str(&format!(
                    "<h2>{}</h2>",
                    markup::escape_text(&markup::plain(&html))
                )),
                (_, Some(href)) if !is_block => out.push_str(&format!(
                    "<p><a href=\"{}\">{html}</a></p>",
                    markup::escape_attr(href)
                )),
                _ if is_block => out.push_str(&html),
                _ => out.push_str(&format!("<p>{html}</p>")),
            }
        }
        node.children.iter().for_each(|c| walk(c, layout, out));
    }
    let mut out = String::new();
    walk(section, layout, &mut out);
    out
}

fn short(html: &str) -> String {
    let plain = markup::plain(html);
    let mut out: String = plain.chars().take(300).collect();
    if out.len() < plain.len() {
        out.push('…');
    }
    out
}

struct Work<'a> {
    places: &'a mut Vec<Place>,
    taken: Taken,
    fields: Vec<FieldSpec>,
    decisions: Vec<Decision>,
    /// What the ids of its blocks begin with, and how many there are.
    seed: String,
    blocks: usize,
    /// Id of the block where they add sections.
    more: String,
}

impl Work<'_> {
    fn block(&mut self) -> String {
        self.blocks += 1;
        steady_id(&format!("{} {}", self.seed, self.blocks))
    }

    fn field(&mut self, name: &str, kind: FieldKind) -> String {
        let key = field_key(name, &mut self.taken);
        self.fields.push(FieldSpec::new(&key, name, kind));
        key
    }

    fn put(&mut self, place: usize, key: &str, value: Option<FieldValue>) {
        if let (Some(place), Some(value)) = (self.places.get_mut(place), value) {
            place.values.insert(key.to_owned(), value);
        }
    }

    fn ask(
        &mut self,
        kind: DecisionKind,
        place: usize,
        what: &str,
        own: &str,
        common: &str,
        effect: Effect,
    ) {
        decide(
            &mut self.decisions,
            &self.places[place],
            kind,
            what,
            own,
            common,
            effect,
        );
    }
}

pub fn decide(
    decisions: &mut Vec<Decision>,
    place: &Place,
    kind: DecisionKind,
    what: &str,
    own: &str,
    common: &str,
    effect: Effect,
) {
    if decisions.len() >= MAX_DECISIONS {
        return;
    }
    let name = super::super::slug::slugify(what);
    let name: String = name.chars().take(40).collect();
    let kind_name = kind.name();
    let mut id = format!("{}:{kind_name}:{name}", place.slug);
    let same = decisions
        .iter()
        .filter(|d| d.id == id || d.id.starts_with(&format!("{id}-")))
        .count();
    if same > 0 {
        id = format!("{id}-{}", same + 1);
    }
    decisions.push(Decision {
        id,
        kind,
        place: place.slug.clone(),
        place_name: place.name.clone(),
        what: short(what),
        own: short(own),
        common: short(common),
        answer: Answer::Own,
        effect,
    });
}

/// Compare the pages of all places and make one design of them.
pub fn merge(mut places: Vec<Place>, around: &Around) -> Made {
    let sides: Vec<Option<Side>> = places.iter().map(Side::of).collect();
    let mut taken = Taken::default();
    for f in standard() {
        taken.reserve(&f.key.replace('_', "-"));
        taken.reserve(&f.rename.unwrap_or_default().replace('_', "-"));
    }
    for key in [ONLY_HERE, gesso_core::local::PARTS, BODY, AUTHOR] {
        taken.reserve(&key.replace('_', "-"));
    }
    let ids: Vec<&str> = places.iter().map(|p| p.id.as_str()).collect();
    let mut work = Work {
        more: steady_id(&format!("{} more", ids.join(" "))),
        seed: ids.join(" "),
        blocks: 0,
        places: &mut places,
        taken,
        fields: Vec::new(),
        decisions: Vec::new(),
    };
    let order = shared_sections(&sides);
    let mut draw = Draw::default();
    let mut bands = Vec::new();
    for (from, key) in &order {
        if let Some(band) = section(&mut work, &sides, *from, key, around, &mut draw) {
            bands.push(band);
        }
    }
    // What only a few of them have stays with them, as a text.
    let shared: BTreeSet<&str> = order.iter().map(|(_, key)| key.as_str()).collect();
    for (i, side) in sides.iter().enumerate() {
        let Some(side) = side else { continue };
        let own = side.keys.iter().zip(&side.layout.tree.children);
        for (_, node) in own.filter(|(key, _)| !shared.contains(key.as_str())) {
            let html = words_of(node, &side.layout);
            let what = first_heading(node).map_or_else(|| short(&html), markup::plain);
            only_here(&mut work, i, &html, &what, "");
        }
    }
    let has = |key: &str, places: &[Place]| places.iter().any(|p| p.values.contains_key(key));
    bands.push(more(&mut draw, work.more.clone()));
    if has(ONLY_HERE, work.places) {
        work.fields.push(FieldSpec::new(
            ONLY_HERE,
            "Only at this location",
            FieldKind::RichText,
        ));
        let node = draw.shown("text", ONLY_HERE, &[]);
        bands.push(only_with(draw.band("42em", vec![node]), ONLY_HERE));
    }
    if around.offers {
        bands.push(offered(&mut draw, around.services.as_deref()));
    }
    if has("people", work.places) {
        bands.push(people(&mut draw));
    }
    let reached = work
        .places
        .iter()
        .any(|p| p.facts.is_somewhere() || !p.facts.hours.is_empty());
    if reached {
        bands.push(reach(
            &mut draw,
            around.contact.as_deref(),
            around.hours.as_deref(),
            &around.words,
        ));
    }
    let tree = draw.node("page", &[], bands);
    let Work {
        fields, decisions, ..
    } = work;
    Made {
        fields,
        decisions,
        template: Layout {
            tree,
            extras: draw.extras,
        },
        places,
    }
}

fn only_here(work: &mut Work<'_>, place: usize, html: &str, what: &str, common: &str) {
    if html.is_empty() {
        return;
    }
    if let Some(ids) = own_sections(work, place, html) {
        let effect = Effect::Sections { ids };
        work.ask(DecisionKind::Section, place, what, html, common, effect);
        return;
    }
    let value = work.places[place].values.entry(ONLY_HERE.to_owned());
    let value = value.or_insert_with(|| FieldValue::RichText(String::new()));
    if let FieldValue::RichText(all) = value {
        if all.len() + html.len() > 400_000 {
            return;
        }
        all.push_str(html);
    }
    let effect = Effect::Cut {
        key: ONLY_HERE.into(),
        html: html.to_owned(),
    };
    work.ask(DecisionKind::Section, place, what, html, common, effect);
}

/// Give a place these words as sections, which it can go on with itself. `None`
/// when they have more than words in them, or there is no room.
fn own_sections(work: &mut Work<'_>, place: usize, html: &str) -> Option<Vec<String>> {
    let mut new: Vec<Section> = Vec::new();
    for piece in pieces(html) {
        let is_title = piece.starts_with("<h2>");
        let words = words_only(piece)?;
        match new.last_mut().filter(|_| !is_title) {
            Some(last) => {
                if !last.text.is_empty() {
                    last.text.push_str("\n\n");
                }
                last.text.push_str(&words);
            }
            None => new.push(Section {
                id: work.block(),
                at: work.more.clone(),
                title: if is_title {
                    words.clone()
                } else {
                    String::new()
                },
                text: if is_title { String::new() } else { words },
                ..Section::default()
            }),
        }
    }
    let mut parts = work.places[place].parts.clone();
    let ids: Vec<String> = new.iter().map(|section| section.id.clone()).collect();
    parts.added.extend(new);
    if ids.is_empty() || parts.check().is_err() {
        return None;
    }
    work.places[place].parts = parts;
    Some(ids)
}

/// What one paragraph or title says, when it is nothing but words.
fn words_only(html: &str) -> Option<String> {
    use markup::Node as Html;
    fn walk(nodes: &[Html], out: &mut String) -> Option<()> {
        for node in nodes {
            match node {
                Html::Text(text) => {
                    let words: Vec<&str> = text.split_whitespace().collect();
                    if text.starts_with(char::is_whitespace) && !out.ends_with(['\n', ' ']) {
                        out.push(' ');
                    }
                    out.push_str(&words.join(" "));
                    if text.ends_with(char::is_whitespace) && !words.is_empty() {
                        out.push(' ');
                    }
                }
                Html::Comment(_) => {}
                Html::Element(e) if e.tag == "br" => out.push('\n'),
                Html::Element(_) => return None,
            }
        }
        Some(())
    }
    let all = markup::parse(html);
    let [Html::Element(one)] = all.as_slice() else {
        return None;
    };
    if !matches!(one.tag.as_str(), "p" | "h2") || !one.attrs.is_empty() {
        return None;
    }
    let mut out = String::new();
    walk(&one.children, &mut out)?;
    let out = out.trim();
    (!out.is_empty()).then(|| out.to_owned())
}

/// Sections that at least half of the places have, in the order of the page
/// that has most of them, each with a place to take it from.
fn shared_sections(sides: &[Option<Side>]) -> Vec<(usize, String)> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let all = || {
        sides
            .iter()
            .enumerate()
            .filter_map(|(i, s)| Some((i, s.as_ref()?)))
    };
    for (_, side) in all() {
        for key in &side.keys {
            *counts.entry(key).or_default() += 1;
        }
    }
    let total = all().count();
    let is_shared = |key: &str| {
        let count = counts.get(key).copied().unwrap_or(0);
        count * 2 >= total && (count > 1 || total == 1)
    };
    let score = |side: &Side| side.keys.iter().filter(|k| is_shared(k)).count();
    let first = all().rev().max_by_key(|(_, side)| score(side));
    let Some((first, side)) = first else {
        return Vec::new();
    };
    let mut out: Vec<(usize, String)> = side
        .keys
        .iter()
        .filter(|k| is_shared(k))
        .map(|k| (first, k.clone()))
        .collect();
    for (i, side) in all() {
        for key in side.keys.iter().filter(|k| is_shared(k)) {
            if !out.iter().any(|(_, known)| known == key) {
                out.push((i, key.clone()));
            }
        }
    }
    out
}

/// One shared section, with fields where the places differ.
fn section(
    work: &mut Work<'_>,
    sides: &[Option<Side>],
    from: usize,
    key: &str,
    around: &Around,
    draw: &mut Draw,
) -> Option<Node> {
    let base_side = sides[from].as_ref()?;
    let base = base_side.section(key)?;
    let title = first_heading(base).map(|t| field_name(&base_side.mask.text(t)));
    let mut rows: Vec<(usize, Vec<(&Node, &Node)>)> = Vec::new();
    for (i, side) in sides.iter().enumerate() {
        let Some((side, own)) = side.as_ref().and_then(|s| Some((s, s.section(key)?))) else {
            continue;
        };
        let mut pairs = Vec::new();
        if beside(base, own, &mut pairs) {
            rows.push((i, pairs));
        } else {
            // It is built in another way there. Its words stay with it.
            let html = words_of(own, &side.layout);
            let common = short(&words_of(base, &base_side.layout));
            only_here(
                work,
                i,
                &html,
                title.as_deref().unwrap_or(&short(&html)),
                &common,
            );
        }
    }
    let mut made = base.clone();
    let mut at = 0;
    let shared = Shared {
        sides,
        rows: &rows,
        title: title.as_deref(),
    };
    slots(work, &shared, &mut made, &mut at, base_side, around, draw);
    Some(made)
}

struct Shared<'a> {
    sides: &'a [Option<Side>],
    /// Blocks of each place beside those of the section, in its order.
    rows: &'a [(usize, Vec<(&'a Node, &'a Node)>)],
    title: Option<&'a str>,
}

impl Shared<'_> {
    fn each(&self, at: usize) -> impl Iterator<Item = (usize, &Side, &Node)> {
        self.rows.iter().filter_map(move |(place, pairs)| {
            let side = self.sides[*place].as_ref()?;
            Some((*place, side, pairs.get(at)?.1))
        })
    }
}

fn slots(
    work: &mut Work<'_>,
    shared: &Shared<'_>,
    node: &mut Node,
    at: &mut usize,
    base: &Side,
    around: &Around,
    draw: &mut Draw,
) {
    let own = *at;
    *at += 1;
    let mut extras = base
        .layout
        .extras
        .get(&node.id)
        .cloned()
        .unwrap_or_default();
    node.id = work.block();
    let is_rich = extras.get("rich") == Some(&json!(true));
    let mut binding = Binding {
        collection: LOCATIONS.into(),
        ..Binding::default()
    };
    if node.text.is_some() {
        match text_slot(work, shared, own, is_rich, &node.id) {
            None => {}
            Some(Slot::Field(field)) => {
                node.text = None;
                extras.remove("rich");
                binding.field = Some(field);
            }
            Some(Slot::Words { text, is_free }) => {
                node.text = Some(text);
                if is_free {
                    extras.insert("local".into(), json!("free"));
                }
            }
        }
    }
    if extras.contains_key("href") {
        let masked =
            |side: &Side, n: &Node| said(&side.layout, n, "href").map(|h| side.mask.text(h));
        let all: Vec<Option<String>> = shared.each(own).map(|(_, s, n)| masked(s, n)).collect();
        let first = all.iter().flatten().next().cloned().unwrap_or_default();
        let is_same_link = all.iter().all(|h| h.as_deref() == Some(&first));
        let is_same = is_same_link && !has_value(&first);
        if let Some(new) = around
            .links
            .get(&first)
            .filter(|_| is_same || !has_value(&first))
        {
            extras.insert("href".into(), json!(new));
        } else if let Some(text) = shared_link(work, shared, own, &first).filter(|_| is_same_link) {
            extras.insert("href".into(), json!(text));
        } else if !is_same && work.fields.len() < MAX_SLOTS {
            let name = format!("{} (link)", shared.title.unwrap_or("Button"));
            let key = work.field(&name, FieldKind::Text);
            let own_links: Vec<(usize, Option<String>)> = shared
                .each(own)
                .map(|(i, s, n)| (i, said(&s.layout, n, "href").map(str::to_owned)))
                .collect();
            let common = most(&all);
            for (i, _) in work.places.clone().iter().enumerate() {
                let value = own_links
                    .iter()
                    .find(|(p, _)| *p == i)
                    .and_then(|(_, h)| h.clone());
                let value = value.or_else(|| fill(common.as_deref()?, &work.places[i].facts));
                work.put(i, &key, value.map(FieldValue::Text));
            }
            extras.remove("href");
            binding.props.insert("href".into(), key);
        }
    }
    if extras.contains_key("src") && node.kind == "image" {
        let name = |side: &Side, n: &Node| {
            said(&side.layout, n, "src").map(|s| mask::file_name(s).to_owned())
        };
        let all: Vec<Option<String>> = shared.each(own).map(|(_, s, n)| name(s, n)).collect();
        // `front.jpg` is another picture in each of their libraries.
        let keys: BTreeSet<&str> = shared
            .each(own)
            .filter_map(|(_, s, n)| said(&s.layout, n, "src"))
            .collect();
        let is_same = keys.len() < 2
            || most(&all).is_some_and(|_| all.iter().all(|n| *n == all[0]) && is_logo(&all));
        if !is_same && work.fields.len() < MAX_SLOTS {
            let is_first = work.places.iter().all(|p| p.image.is_none());
            let key = match is_first {
                true => IMAGE.to_owned(),
                false => work.field(shared.title.unwrap_or("Picture"), FieldKind::Image),
            };
            let own_pictures: Vec<(usize, MediaRef)> = shared
                .each(own)
                .filter_map(|(i, s, n)| {
                    let picture = MediaRef {
                        key: said(&s.layout, n, "src")?.to_owned(),
                        alt: said(&s.layout, n, "alt").unwrap_or("").to_owned(),
                    };
                    Some((i, picture))
                })
                .collect();
            for (i, picture) in own_pictures {
                match is_first {
                    true => work.places[i].image = Some(picture),
                    false => work.put(i, &key, Some(FieldValue::Media(picture))),
                }
            }
            extras.remove("src");
            extras.remove("alt");
            binding.props.insert("src".into(), key);
            binding.props.insert("alt".into(), "$title".into());
        }
    }
    if binding.field.is_some() || !binding.props.is_empty() {
        node.binding = Some(binding);
    }
    if !extras.is_empty() {
        draw.extras.insert(node.id.clone(), extras);
    }
    for child in &mut node.children {
        slots(work, shared, child, at, base, around, draw);
    }
}

/// The logo of a brand has one name and is the same file in every library.
fn is_logo(names: &[Option<String>]) -> bool {
    names
        .iter()
        .flatten()
        .all(|n| n.to_lowercase().contains("logo"))
}

/// A link that is the same everywhere but for what each place says of itself.
fn shared_link(work: &Work<'_>, shared: &Shared<'_>, at: usize, first: &str) -> Option<String> {
    let all: Vec<(&Facts, &str)> = shared
        .each(at)
        .filter_map(|(i, s, n)| Some((&work.places[i].facts, said(&s.layout, n, "href")?)))
        .collect();
    mask::pattern(first, &all, Reads::Link).filter(|_| has_value(first))
}

/// What becomes of a text that is not the same at every place.
enum Slot {
    /// Each has its own, in this field.
    Field(String),
    /// One text for all, which names what is different. When it is free, some
    /// places say it in other words.
    Words { text: String, is_free: bool },
}

/// One text for all of them, with the words of those that say something else.
/// `None` when that would lose something.
fn shared_words(
    work: &mut Work<'_>,
    texts: &[(usize, String, String)],
    common: &str,
    is_rich: bool,
) -> Option<(String, Vec<(usize, String)>)> {
    let reads = if is_rich { Reads::Html } else { Reads::Plain };
    let same: Vec<(&Facts, &str)> = texts
        .iter()
        .filter(|(_, masked, _)| masked == common)
        .map(|(i, _, text)| (&work.places[*i].facts, text.as_str()))
        .collect();
    let text = mask::pattern(common, &same, reads)?;
    let mut own = Vec::new();
    for (i, _, text) in texts.iter().filter(|(_, masked, _)| masked != common) {
        let words = match is_rich {
            true => {
                let words: Option<Vec<String>> = pieces(text).into_iter().map(words_only).collect();
                words?.join("\n\n")
            }
            false => text.clone(),
        };
        if words.trim().is_empty() {
            return None;
        }
        own.push((*i, words));
    }
    Some((text, own))
}

/// `None` when the text is the same everywhere.
fn text_slot(
    work: &mut Work<'_>,
    shared: &Shared<'_>,
    at: usize,
    is_rich: bool,
    block: &str,
) -> Option<Slot> {
    let texts: Vec<(usize, String, String)> = shared
        .each(at)
        .filter_map(|(i, side, n)| {
            let text = n.text.clone()?;
            Some((i, side.mask.text(&text), text))
        })
        .collect();
    let first = texts.first().map(|(_, masked, _)| masked.clone())?;
    let is_same = texts.iter().all(|(_, masked, _)| *masked == first);
    if is_same && !has_value(&first) {
        return None;
    }
    let plain = markup::plain(&first);
    if is_same {
        // A line that is nothing but the phone number.
        let only = VALUES.iter().find(|key| plain == format!("{{{key}}}"));
        if let Some(key) = only {
            return Some(Slot::Field((*key).to_owned()));
        }
    }
    let all: Vec<Option<String>> = texts
        .iter()
        .map(|(_, masked, _)| Some(masked.clone()))
        .collect();
    let common = most(&all);
    if let Some(common) = &common {
        if let Some((text, own)) = shared_words(work, &texts, common, is_rich) {
            let is_free = !own.is_empty();
            for (i, words) in own {
                let shown = fill(common, &work.places[i].facts).unwrap_or_default();
                let said = BTreeMap::from([("text".to_owned(), words.clone())]);
                work.places[i].parts.own.insert(block.to_owned(), said);
                let effect = Effect::Words {
                    block: block.to_owned(),
                };
                let what = shared
                    .title
                    .map_or_else(|| field_name(common), str::to_owned);
                work.ask(DecisionKind::Text, i, &what, &words, &shown, effect);
            }
            return Some(Slot::Words { text, is_free });
        }
    }
    if work.fields.len() >= MAX_SLOTS {
        return None;
    }
    let name = match &common {
        Some(pattern) => field_name(pattern),
        None => shared
            .title
            .map_or_else(|| "Text".to_owned(), str::to_owned),
    };
    let is_long = is_rich || texts.iter().any(|(_, _, t)| t.chars().count() > 200);
    let kind = match (is_rich, is_long) {
        (true, _) => FieldKind::RichText,
        (_, true) => FieldKind::LongText,
        _ => FieldKind::Text,
    };
    let value = |html: String| match is_rich {
        true => {
            let is_block =
                html.starts_with("<p") || html.starts_with("<ul") || html.starts_with("<ol");
            FieldValue::RichText(if is_block {
                html
            } else {
                format!("<p>{html}</p>")
            })
        }
        false => FieldValue::Text(html),
    };
    let key = work.field(&name, kind);
    for i in 0..work.places.len() {
        let filled = common
            .as_deref()
            .and_then(|c| fill(c, &work.places[i].facts));
        let own = texts.iter().find(|(p, _, _)| *p == i);
        let text = own
            .map(|(_, _, text)| text.clone())
            .or_else(|| filled.clone());
        work.put(i, &key, text.map(value));
        let (Some((_, masked, text)), Some(common)) = (own, &common) else {
            continue;
        };
        if masked != common {
            let shown = filled.clone().unwrap_or_default();
            let effect = Effect::Value {
                key: key.clone(),
                common: filled.map(value),
            };
            work.ask(
                DecisionKind::Text,
                i,
                shared.title.unwrap_or(&name),
                text,
                &shown,
                effect,
            );
        }
    }
    Some(Slot::Field(key))
}

/// What a place offers, each with a link to the page about it.
/// The add-on leaves out what a place does not offer, and puts in its price.
fn offered(draw: &mut Draw, title: Option<&str>) -> Node {
    let mut nodes: Vec<Node> = Vec::new();
    nodes.extend(title.map(|t| draw.heading(2, &markup::escape_text(t))));
    let of_service = |field: Option<&str>, props: &[(&str, &str)]| Binding {
        collection: SERVICES.into(),
        ..bound(field, props)
    };
    let mut name = draw.heading(3, "");
    name.text = None;
    name.binding = Some(of_service(Some("$title"), &[("href", "$url")]));
    let mut price = draw.node("text", &[("margin", "0")], Vec::new());
    price.binding = Some(of_service(Some("price"), &[]));
    let gap = [
        ("display", "flex"),
        ("flex-direction", "column"),
        ("gap", "4px"),
    ];
    let card = draw.node("container", &gap, vec![name, price]);
    let grid = [
        ("display", "grid"),
        ("grid-template-columns", "1fr 1fr 1fr"),
        ("gap", "24px 32px"),
        ("width", "100%"),
        ("mobile:grid-template-columns", "1fr"),
    ];
    let mut list = draw.node("collection-list", &grid, vec![card]);
    let mut binding = of_service(None, &[]);
    binding.list = Some(ListConfig::default());
    list.binding = Some(binding);
    nodes.push(list);
    draw.band("var(--site-width-wide)", nodes)
}

/// What two pages have to say alike to be the same page.
pub fn signature(page: &BundlePage, mask: &Mask) -> String {
    match &page.layout {
        Some(layout) => outline(&layout.tree, layout, mask),
        None => mask.text(&page.body),
    }
}

/// Lines of a page that are neither about the place nor its hours, as HTML.
pub fn other_words(page: &BundlePage, mask: &Mask) -> Vec<String> {
    let lines: Vec<Line> = match &page.layout {
        Some(layout) => lines_in(layout),
        None => lines_of_page(page),
    };
    let mut out = Vec::new();
    for line in lines.iter().filter(|l| !l.is_heading) {
        let masked = mask.text(&line.text);
        let is_fact =
            has_value(&masked) || !super::hours(std::iter::once(line.text.as_str())).is_empty();
        let is_label = masked.trim_end_matches(':').split_whitespace().count() < 4;
        if !is_fact && !is_label {
            out.push(format!("<p>{}</p>", markup::escape_text(&masked)));
        }
    }
    out
}
