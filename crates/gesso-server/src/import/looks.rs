//! What every element of an imported page looks like, and what of it a block
//! has to be told. A browser works out the same: the rules that match, in the
//! order they win, with variables filled in and what is inherited.

use super::color::Color;
use super::css::{ordered, parse_decls, Decl, Hit, RuleIndex, WINDOWS};
use super::html::Element;
use super::report::{Warning, Warnings};
use super::select::{Doc, State};
use super::values;
use gesso_core::css::sanitize_style;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

type Props = BTreeMap<&'static str, Arc<str>>;
type Vars = BTreeMap<String, Arc<str>>;

/// Single properties: whether children inherit them, and what they are when
/// nobody says anything. Every other property is made of these.
const SINGLE: &[(&str, bool, &str)] = &[
    ("align-items", false, "stretch"),
    ("align-self", false, "stretch"),
    ("aspect-ratio", false, "auto"),
    ("background-clip", false, "border-box"),
    ("background-color", false, "transparent"),
    ("background-image", false, "none"),
    ("background-position", false, "0% 0%"),
    ("background-repeat", false, "repeat"),
    ("background-size", false, "auto"),
    ("border-bottom-color", false, "currentcolor"),
    ("border-bottom-left-radius", false, "0"),
    ("border-bottom-right-radius", false, "0"),
    ("border-bottom-style", false, "none"),
    ("border-bottom-width", false, "0"),
    ("border-left-color", false, "currentcolor"),
    ("border-left-style", false, "none"),
    ("border-left-width", false, "0"),
    ("border-right-color", false, "currentcolor"),
    ("border-right-style", false, "none"),
    ("border-right-width", false, "0"),
    ("border-top-color", false, "currentcolor"),
    ("border-top-left-radius", false, "0"),
    ("border-top-right-radius", false, "0"),
    ("border-top-style", false, "none"),
    ("border-top-width", false, "0"),
    ("bottom", false, "auto"),
    ("box-shadow", false, "none"),
    ("color", true, "#000000"),
    ("column-gap", false, "0"),
    ("display", false, "inline"),
    ("flex-basis", false, "auto"),
    ("flex-direction", false, "row"),
    ("flex-grow", false, "0"),
    ("flex-shrink", false, "1"),
    ("flex-wrap", false, "nowrap"),
    ("font-family", true, ""),
    ("font-size", true, "16px"),
    ("font-style", true, "normal"),
    ("font-weight", true, "400"),
    ("grid-column", false, "auto"),
    ("grid-row", false, "auto"),
    ("grid-template-columns", false, "none"),
    ("grid-template-rows", false, "none"),
    ("height", false, "auto"),
    ("justify-content", false, "flex-start"),
    ("justify-items", false, "stretch"),
    ("left", false, "auto"),
    ("letter-spacing", true, "0"),
    ("line-height", true, "normal"),
    ("list-style-type", true, "disc"),
    ("margin-bottom", false, "0"),
    ("margin-left", false, "0"),
    ("margin-right", false, "0"),
    ("margin-top", false, "0"),
    ("max-height", false, "none"),
    ("max-width", false, "none"),
    ("min-height", false, "0"),
    ("min-width", false, "0"),
    ("object-fit", false, "fill"),
    ("object-position", false, "50% 50%"),
    ("opacity", false, "1"),
    ("order", false, "0"),
    ("overflow-wrap", true, "break-word"),
    ("overflow-x", false, "visible"),
    ("overflow-y", false, "visible"),
    ("padding-bottom", false, "0"),
    ("padding-left", false, "0"),
    ("padding-right", false, "0"),
    ("padding-top", false, "0"),
    ("position", false, "static"),
    ("right", false, "auto"),
    ("row-gap", false, "0"),
    ("text-align", true, "start"),
    ("text-decoration", false, "none"),
    ("text-fill", false, ""),
    ("text-overflow", false, "clip"),
    ("text-transform", true, "none"),
    ("top", false, "auto"),
    ("transform", false, "none"),
    ("visibility", true, "visible"),
    ("white-space", true, "normal"),
    ("width", false, "auto"),
    ("word-break", true, "normal"),
    ("z-index", false, "auto"),
];

/// Only used to work out something else.
const INNER: [&str; 4] = [
    "background-clip",
    "justify-items",
    "list-style-type",
    "text-fill",
];

pub fn single(name: &str) -> Option<(&'static str, bool, &'static str)> {
    let at = SINGLE.binary_search_by(|(n, ..)| (*n).cmp(name)).ok()?;
    Some(SINGLE[at])
}

fn initial(name: &str) -> &'static str {
    single(name).map_or("", |(.., initial)| initial)
}

/// How browsers show an element that nobody styled.
fn unstyled(tag: &str) -> &'static [(&'static str, &'static str)] {
    macro_rules! block {
        ($($name:literal: $value:literal),*) => {
            &[("display", "block") $(, ($name, $value))*]
        };
    }
    match tag {
        // What a block with rich text and one that folds out are published as.
        "rich" => block!("line-height": "1.65"),
        "fold" => {
            block!("border-bottom-width": "1px", "border-bottom-style": "solid", "border-bottom-color": "var(--site-line)")
        }
        "h1" => {
            block!("font-size": "2em", "font-weight": "700", "margin-top": "0.67em", "margin-bottom": "0.67em")
        }
        "h2" => {
            block!("font-size": "1.5em", "font-weight": "700", "margin-top": "0.83em", "margin-bottom": "0.83em")
        }
        "h3" => {
            block!("font-size": "1.17em", "font-weight": "700", "margin-top": "1em", "margin-bottom": "1em")
        }
        "h4" => {
            block!("font-weight": "700", "margin-top": "1.33em", "margin-bottom": "1.33em")
        }
        "h5" => {
            block!("font-size": "0.83em", "font-weight": "700", "margin-top": "1.67em", "margin-bottom": "1.67em")
        }
        "h6" => {
            block!("font-size": "0.67em", "font-weight": "700", "margin-top": "2.33em", "margin-bottom": "2.33em")
        }
        "p" | "dl" | "pre" => block!("margin-top": "1em", "margin-bottom": "1em"),
        "ul" | "ol" => block!("margin-top": "1em", "margin-bottom": "1em", "padding-left": "40px"),
        "blockquote" | "figure" => {
            block!("margin-top": "1em", "margin-bottom": "1em", "margin-left": "40px", "margin-right": "40px")
        }
        "dd" => block!("margin-left": "40px"),
        "address" => block!("font-style": "italic"),
        "center" => block!("text-align": "center"),
        "th" => {
            block!("font-weight": "700", "text-align": "center", "padding-top": "1px", "padding-bottom": "1px", "padding-left": "1px", "padding-right": "1px")
        }
        "a" => &[("color", "#0000ee"), ("text-decoration", "underline")],
        "b" | "strong" => &[("font-weight", "700")],
        "i" | "em" | "cite" | "dfn" | "var" => &[("font-style", "italic")],
        "small" => &[("font-size", "0.83em")],
        "u" | "ins" => &[("text-decoration", "underline")],
        "s" | "del" | "strike" => &[("text-decoration", "line-through")],
        "img" => &[("height", "auto"), ("max-width", "100%")],
        "button" => &[
            ("background-color", "#efefef"),
            ("color", "#000000"),
            ("display", "inline-block"),
            ("font-size", "13.333px"),
            ("font-weight", "400"),
            ("letter-spacing", "0"),
            ("line-height", "normal"),
            ("padding-bottom", "3px"),
            ("padding-left", "8px"),
            ("padding-right", "8px"),
            ("padding-top", "3px"),
            ("text-align", "center"),
            ("text-transform", "none"),
        ],
        "input" | "select" | "textarea" => &[("display", "inline-block")],
        "abbr" | "acronym" | "bdi" | "bdo" | "big" | "br" | "code" | "data" | "font" | "kbd"
        | "label" | "mark" | "q" | "samp" | "span" | "sub" | "sup" | "svg" | "time" | "tt"
        | "wbr" => &[],
        "head" | "script" | "style" | "template" | "title" => &[("display", "none")],
        _ => block!(),
    }
}

struct Look {
    /// What the element says itself, by [`WINDOWS`].
    own: [Arc<Props>; 3],
    /// Everything that is inherited, with what its parents say.
    passed: [Arc<Props>; 3],
    /// What changes while it is pointed at or has the focus, in a wide window.
    hover: Props,
    focus: Props,
}

pub struct Looks<'a> {
    doc: Doc<'a>,
    at: HashMap<usize, usize>,
    all: Vec<Look>,
    /// Whether anything on the page has a style. If not, blocks keep the look
    /// that they have here.
    pub styled: bool,
}

fn address(el: &Element) -> usize {
    std::ptr::from_ref(el) as usize
}

struct Sheets<'a> {
    rules: &'a RuleIndex,
    path: &'a str,
    /// Pixels of `1rem`.
    root: f64,
}

impl<'a> Looks<'a> {
    pub fn new(root: &'a Element, rules: &RuleIndex, path: &str, warnings: &mut Warnings) -> Self {
        let doc = Doc::new(root);
        let at = doc.all.iter().enumerate();
        let at = at.map(|(i, placed)| (address(placed.el), i)).collect();
        let is_styled = |el: &Element| el.attrs.contains_key("style");
        let styled = !rules.is_empty() || doc.all.iter().any(|p| is_styled(p.el));
        let mut looks = Self {
            at,
            all: Vec::with_capacity(doc.all.len()),
            doc,
            styled,
        };
        if !styled {
            return looks;
        }
        let mut sheets = Sheets {
            rules,
            path,
            root: 16.0,
        };
        let mut lost = BTreeSet::new();
        let mut vars: Vec<[Arc<Vars>; 3]> = Vec::with_capacity(looks.doc.all.len());
        for i in 0..looks.doc.all.len() {
            let (look, own) = looks.look(i, &mut sheets, &vars, &mut lost);
            looks.all.push(look);
            vars.push(own);
        }
        for name in lost {
            warnings.push(Warning::css(path, format!("dropped property {name}")));
        }
        if looks.doc.is_spent() {
            warnings.push(Warning::css(path, "too many rules for one page"));
        }
        looks
    }

    fn look(
        &self,
        i: usize,
        sheets: &mut Sheets<'_>,
        vars: &[[Arc<Vars>; 3]],
        lost: &mut BTreeSet<String>,
    ) -> (Look, [Arc<Vars>; 3]) {
        let placed = &self.doc.all[i];
        let el = placed.el;
        let about = |later: bool| -> Vec<Hit<'_>> {
            let known = sheets
                .rules
                .about(&el.tag, el.attrs.get("id"), self.doc.classes(i));
            known
                .filter(|hit| self.doc.matches(i, &hit.rule.selector, later))
                .collect()
        };
        let hits = about(false);
        let inline = el.attrs.get("style");
        let inline = inline.map_or_else(Vec::new, |css| parse_decls(css, sheets.path));
        let parent = placed.parent;
        let mut own: Vec<Arc<Props>> = Vec::with_capacity(3);
        let mut passed: Vec<Arc<Props>> = Vec::with_capacity(3);
        let mut mine: Vec<Arc<Vars>> = Vec::with_capacity(3);
        let steady = hits.iter().all(|h| h.rule.windows == 0b111);
        let work = |w: usize, state, hits: &[Hit<'_>], root, lost: &mut BTreeSet<String>| {
            let above = Above {
                own: parent.map(|p| &*self.all[p].own[w]),
                passed: parent.map(|p| &*self.all[p].passed[w]),
                vars: parent.map(|p| &vars[p][w]),
                initial: &sheets.rules.initial,
                root,
            };
            compute(el, &ordered(hits, w, state), &inline, &above, lost)
        };
        for w in 0..WINDOWS.len() {
            let same = |p: usize| {
                Arc::ptr_eq(&self.all[p].own[w], &self.all[p].own[w - 1])
                    && Arc::ptr_eq(&self.all[p].passed[w], &self.all[p].passed[w - 1])
                    && Arc::ptr_eq(&vars[p][w], &vars[p][w - 1])
            };
            if w > 0 && steady && parent.is_none_or(same) {
                own.push(Arc::clone(&own[w - 1]));
                passed.push(Arc::clone(&passed[w - 1]));
                mine.push(Arc::clone(&mine[w - 1]));
                continue;
            }
            let (o, p, v) = work(w, State::Rest, &hits, sheets.root, lost);
            own.push(Arc::new(o));
            passed.push(Arc::new(p));
            mine.push(v);
        }

        let faint = |props: &Props| {
            let clear = |name, value| props.get(name).is_some_and(|v: &Arc<str>| &**v == value);
            clear("opacity", "0") || clear("visibility", "hidden")
        };
        if faint(&own[0]) {
            // Pages of today start invisible and let a script add a class, or
            // an animation run, when the visitor gets there.
            let hits = about(true);
            for w in 0..WINDOWS.len() {
                let (later, later_passed, _) =
                    work(w, State::Rest, &hits, sheets.root, &mut BTreeSet::new());
                let moves = hits
                    .iter()
                    .flat_map(|h| &h.rule.decls)
                    .chain(&inline)
                    .any(|d| d.name.starts_with("animation") || &*d.name == "will-change");
                let scripted = inline.iter().any(|d| &*d.name == "opacity");
                let mut now = (*own[w]).clone();
                let mut told = (*passed[w]).clone();
                for name in ["opacity", "transform", "visibility"] {
                    let value = later.get(name).filter(|_| !faint(&later));
                    match value {
                        Some(value) => now.insert(name, Arc::clone(value)),
                        None if moves || scripted || !faint(&later) => now.remove(name),
                        None => continue,
                    };
                    if name == "visibility" {
                        let value = later_passed.get(name).filter(|_| !faint(&later));
                        told.insert(name, value.map_or_else(|| "visible".into(), Arc::clone));
                    }
                }
                own[w] = Arc::new(now);
                passed[w] = Arc::new(told);
            }
        }
        let mut change = |state| {
            if !hits.iter().any(|h| h.rule.selector.state == state) {
                return Props::new();
            }
            let (other, passes, _) = work(0, state, &hits, sheets.root, lost);
            let differs = |(name, value): &(&'static str, Arc<str>)| {
                let have = own[0].get(name).or_else(|| passed[0].get(name));
                have.map_or(initial(name), |v| &**v) != &**value
            };
            let gone = own[0].keys().filter(|k| !other.contains_key(*k));
            let gone: Vec<_> = gone.map(|k| (*k, initial(k).into())).collect();
            let color = passes.get("color").map(|v| ("color", Arc::clone(v)));
            let all = other.into_iter().chain(gone).chain(color);
            all.filter(differs).collect()
        };
        let (hover, focus) = (change(State::Hover), change(State::Focus));
        if el.tag == "html" {
            let size = passed[0].get("font-size").and_then(|v| values::px(v, 16.0));
            sheets.root = size.filter(|px| *px > 0.0).unwrap_or(16.0);
        }
        let three = |mut list: Vec<Arc<Props>>| {
            let last = list.pop().unwrap_or_default();
            let middle = list.pop().unwrap_or_default();
            [list.pop().unwrap_or_default(), middle, last]
        };
        let (last, middle) = (mine.pop(), mine.pop());
        let look = Look {
            own: three(own),
            passed: three(passed),
            hover,
            focus,
        };
        let vars = [mine.pop(), middle, last].map(Option::unwrap_or_default);
        (look, vars)
    }

    pub fn place(&self, el: &Element) -> Option<usize> {
        self.at.get(&address(el)).copied().filter(|_| self.styled)
    }

    pub fn parent(&self, at: usize) -> Option<usize> {
        self.doc.all[at].parent
    }

    /// What a property is in one of [`WINDOWS`].
    pub fn get(&self, at: usize, window: usize, name: &str) -> &str {
        let look = &self.all[at];
        let value = look.own[window]
            .get(name)
            .or_else(|| look.passed[window].get(name));
        value.map_or(initial(name), |v| v)
    }

    /// Whether the element puts its children next to each other as boxes.
    pub fn lines_up(&self, at: usize) -> bool {
        matches!(self.get(at, 0, "display"), "flex" | "grid" | "inline-flex")
    }

    /// Closed or hidden however wide the window is.
    pub fn is_closed(&self, at: usize) -> bool {
        (0..WINDOWS.len()).all(|w| {
            self.get(at, w, "display") == "none"
                || (matches!(self.get(at, w, "max-height"), "0" | "0px")
                    && self.get(at, w, "overflow-y") != "visible")
        })
    }

    /// Whether more of an inline element is seen than words of a sentence.
    pub fn is_box(&self, at: usize) -> bool {
        let parent = self.doc.all[at].parent;
        let is = |name: &str| self.get(at, 0, name) != initial(name);
        let sized = parent.is_some_and(|p| {
            let size = |i| values::px(self.get(i, 0, "font-size"), 16.0);
            size(p) != size(at)
        });
        parent.is_some_and(|p| self.lines_up(p))
            || !matches!(self.get(at, 0, "display"), "inline" | "contents")
            || is("position")
            || is("background-color")
            || is("border-top-style")
            || is("padding-left")
            || sized
    }

    /// Whether a link is drawn like something to press.
    pub fn is_pressable(&self, at: usize) -> bool {
        let is = |name: &str| self.get(at, 0, name) != initial(name);
        let filled = is("background-color") || is("background-image");
        let framed = is("border-top-style") && is("border-left-style");
        (filled || framed || is("box-shadow")) && is("padding-left") && is("padding-top")
    }

    /// The styles a block needs to look like `at`, when it is published as
    /// `target` inside of what stands for `from`. Without `at` it is a run of
    /// text that stands loose in `from`.
    pub fn style(
        &self,
        at: Option<usize>,
        target: &str,
        from: Option<usize>,
        warn: &mut dyn FnMut(String),
    ) -> Map<String, Value> {
        let mut out = Map::new();
        if !self.styled {
            return out;
        }
        let Some(source) = at.or(from) else {
            return out;
        };
        // Children of a box that lines them up are boxes, whatever they say.
        let blocky = from.is_some_and(|f| self.lines_up(f));
        let ground: Props = unstyled(target)
            .iter()
            .map(|(n, v)| (*n, (*v).into()))
            .collect();
        let mut shown: BTreeMap<&'static str, String> = BTreeMap::new();
        for (w, prefix) in ["", "tablet:", "mobile:"].into_iter().enumerate() {
            let above = from.map(|f| &self.all[f].passed[w]);
            let mut wanted: BTreeMap<&'static str, String> = BTreeMap::new();
            for (name, inherited, initial) in SINGLE {
                // Inside of a box that lines its children up, a block may only
                // have to come back where it was hidden above.
                let settled_above = *name == "display" && blocky && {
                    let display = self.get(source, w, "display");
                    let is_plain = matches!(display, "inline" | "inline-block" | "block");
                    let is_hidden = shown.get("display").is_some_and(|d| d == "none");
                    (at.is_none() || is_plain) && !is_hidden
                };
                if INNER.contains(name) || settled_above {
                    continue;
                }
                let have: &str = match (at, inherited) {
                    (Some(at), _) => self.get(at, w, name),
                    (None, true) => self.get(source, w, name),
                    (None, false) if *name == "display" => "block",
                    (None, false) => initial,
                };
                let higher = above.and_then(|a| a.get(name)).map_or(*initial, |v| v);
                let given: String = match (ground.get(name), inherited) {
                    (Some(value), _) if *name == "font-size" => {
                        let base = values::px(higher, 16.0).unwrap_or(16.0);
                        values::px(value, base).map_or_else(String::new, values::write_px)
                    }
                    (Some(value), _) => value.to_string(),
                    (None, true) => higher.to_owned(),
                    (None, false) => (*initial).to_owned(),
                };
                let now = shown.get(name).cloned().unwrap_or(given);
                if !same(name, have, &now) {
                    wanted.insert(name, have.to_owned());
                }
            }
            for (name, value) in &wanted {
                shown.insert(name, value.clone());
            }
            let all = |name: &str| self.told(at, w, name);
            for (name, value) in grouped(&wanted, &all) {
                put(&mut out, &format!("{prefix}{name}"), &value, warn);
            }
        }
        if let Some(look) = at.map(|at| &self.all[at]) {
            for (state, props) in [("hover:", &look.hover), ("focus:", &look.focus)] {
                let color = props.get("border-top-color").map(|v| ("border-color", v));
                let same_name = props.iter().map(|(name, value)| (*name, value));
                for (name, value) in same_name.chain(color) {
                    let known = gesso_core::css::style_prop(name).is_some_and(|p| p.states);
                    if known {
                        put(&mut out, &format!("{state}{name}"), value, warn);
                    }
                }
            }
        }
        out
    }

    fn told(&self, at: Option<usize>, w: usize, name: &str) -> String {
        match at {
            Some(at) => self.get(at, w, name).to_owned(),
            None => initial(name).to_owned(),
        }
    }
}

fn put(out: &mut Map<String, Value>, key: &str, value: &str, warn: &mut dyn FnMut(String)) {
    let value = values::sayable(key.rsplit(':').next().unwrap_or(key), value);
    if value.is_empty() {
        return;
    }
    match sanitize_style(key, &value) {
        Some(value) => {
            out.insert(key.to_owned(), Value::String(value.to_owned()));
        }
        None => warn(format!("dropped value {key}: {value}")),
    }
}

fn same(name: &str, a: &str, b: &str) -> bool {
    let zero = |v: &str| matches!(v, "0" | "0px" | "0%" | "0rem" | "0em");
    a == b
        || (zero(a) && zero(b))
        || match name {
            "text-align" => matches!((a, b), ("left", "start") | ("start", "left")),
            "min-width" | "min-height" => (zero(a) && b == "auto") || (a == "auto" && zero(b)),
            "font-size" => match (values::px(a, 0.0), values::px(b, 0.0)) {
                (Some(a), Some(b)) => (a - b).abs() < 0.05,
                _ => false,
            },
            _ => false,
        }
}

/// Four sides that all have to be said are one property. `all` tells what the
/// others are.
fn grouped(
    wanted: &BTreeMap<&'static str, String>,
    all: &dyn Fn(&str) -> String,
) -> Vec<(String, String)> {
    const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];
    const CORNERS: [&str; 4] = ["top-left", "top-right", "bottom-right", "bottom-left"];
    let mut rest = wanted.clone();
    let mut out = Vec::new();
    let mut whole = |group: &str, names: Vec<String>, always: bool| {
        let said = names
            .iter()
            .filter(|n| rest.contains_key(n.as_str()))
            .count();
        if said == names.len() || (always && said > 0) {
            let values: Vec<String> = names.iter().map(|n| all(n)).collect();
            rest.retain(|name, _| !names.iter().any(|n| n == name));
            out.push((group.to_owned(), values));
        }
    };
    for group in ["margin", "padding"] {
        let names = SIDES.map(|side| format!("{group}-{side}")).to_vec();
        whole(group, names, false);
    }
    let corners = CORNERS.map(|c| format!("border-{c}-radius")).to_vec();
    whole("border-radius", corners, true);
    whole("gap", vec!["row-gap".into(), "column-gap".into()], false);
    whole(
        "overflow",
        vec!["overflow-x".into(), "overflow-y".into()],
        false,
    );
    let flex = ["flex-grow", "flex-shrink", "flex-basis"].map(String::from);
    whole("flex", flex.to_vec(), false);
    let mut out: Vec<(String, String)> = out
        .into_iter()
        .map(|(group, v)| {
            let value = match v.as_slice() {
                _ if group == "flex" => v.join(" "),
                [a, rest @ ..] if rest.iter().all(|b| b == a) => a.clone(),
                [t, r, b, l] if t == b && r == l => format!("{t} {r}"),
                _ => v.join(" "),
            };
            (group, value)
        })
        .collect();

    let line =
        |side: &str| ["width", "style", "color"].map(|what| all(&format!("border-{side}-{what}")));
    let is_said = |side: &str| {
        rest.keys().any(|n| {
            n.strip_prefix("border-")
                .is_some_and(|n| n.starts_with(side))
        })
    };
    let said: Vec<&str> = SIDES.into_iter().filter(|side| is_said(side)).collect();
    let is_seen = |[width, style, _]: &[String; 3]| {
        !matches!(style.as_str(), "none" | "hidden") && !matches!(width.as_str(), "0" | "0px")
    };
    let lines = SIDES.map(line);
    if said.len() == 4 && lines.iter().all(|l| *l == lines[0]) {
        if is_seen(&lines[0]) {
            let [width, style, color] = &lines[0];
            out.push(("border-width".into(), width.clone()));
            out.push(("border-style".into(), style.clone()));
            out.push(("border-color".into(), color.clone()));
        } else {
            out.push(("border-style".into(), "none".into()));
        }
    } else {
        for side in said {
            let line = line(side);
            let value = match is_seen(&line) {
                true => line.join(" "),
                false => "none".into(),
            };
            out.push((format!("border-{side}"), value));
        }
    }
    rest.retain(|name, _| !name.starts_with("border-"));
    out.extend(
        rest.into_iter()
            .map(|(name, value)| (name.to_owned(), value)),
    );
    out
}

/// What an element gets from outside.
struct Above<'a> {
    own: Option<&'a Props>,
    passed: Option<&'a Props>,
    vars: Option<&'a Arc<Vars>>,
    initial: &'a BTreeMap<String, String>,
    root: f64,
}

fn compute(
    el: &Element,
    rules: &[&Decl],
    inline: &[Decl],
    above: &Above<'_>,
    lost: &mut BTreeSet<String>,
) -> (Props, Props, Arc<Vars>) {
    let (strong, weak): (Vec<&Decl>, Vec<&Decl>) = rules.iter().partition(|d| d.important);
    let (strong_inline, weak_inline): (Vec<&Decl>, Vec<&Decl>) =
        inline.iter().partition(|d| d.important);
    let all = [weak, weak_inline, strong, strong_inline].concat();

    let vars = variables(&all, above);
    let mut own = Props::new();
    for (name, value) in unstyled(&el.tag) {
        own.insert(name, (*value).into());
    }
    if el.tag == "img" {
        for side in ["width", "height"] {
            let px = el
                .attrs
                .get(side)
                .and_then(|v| v.trim().parse::<u32>().ok());
            if let (Some(px), Some((name, ..))) = (px, single(side)) {
                if side == "width" {
                    own.insert(name, format!("{px}px").into());
                }
            }
        }
    }
    if el.attrs.contains_key("hidden") {
        own.insert("display", "none".into());
    }
    let start = own.clone();
    for decl in all.iter().filter(|d| !d.name.starts_with("--")) {
        let Some(value) = values::filled(&decl.value, &vars, above.initial) else {
            continue;
        };
        let value = values::tidy(&value, above.root);
        let known = values::expand(&decl.name, &value, &mut |name, value| {
            let Some((name, inherited, _)) = single(name) else {
                return;
            };
            let higher = match inherited {
                true => above.passed.and_then(|p| p.get(name)),
                false => above.own.and_then(|p| p.get(name)),
            };
            match value.to_ascii_lowercase().as_str() {
                "inherit" => match higher {
                    Some(v) => own.insert(name, Arc::clone(v)),
                    None => own.remove(name),
                },
                "unset" => own.remove(name),
                "initial" => own.insert(name, initial(name).into()),
                "revert" | "revert-layer" => match start.get(name) {
                    Some(v) => own.insert(name, Arc::clone(v)),
                    None => own.remove(name),
                },
                _ => match values::settled(name, value) {
                    Some(value) => own.insert(name, value.into()),
                    None => None,
                },
            };
        });
        if !known {
            lost.insert(decl.name.to_string());
        }
    }

    let passed = |name: &str| -> Arc<str> {
        let value = above.passed.and_then(|p| p.get(name)).cloned();
        value.unwrap_or_else(|| initial(name).into())
    };
    let parent = values::px(&passed("font-size"), 16.0);
    let base = parent.unwrap_or(16.0);
    if let Some(size) = own.get("font-size").cloned() {
        if let Some(size) = values::font_size(&size, base) {
            own.insert("font-size", size.into());
        }
    }
    let size = own.get("font-size").cloned();
    let size = size.unwrap_or_else(|| passed("font-size"));
    let size = values::px(&size, base);
    if let Some(height) = own.get("line-height") {
        // What is inherited is the height, not the share.
        let share = height.ends_with('%') || height.ends_with("em") && !height.ends_with("rem");
        if let Some(px) = size.filter(|_| share).and_then(|s| values::px(height, s)) {
            own.insert("line-height", values::write_px(px).into());
        }
    }
    match own.get("font-weight").map(|w| &**w) {
        Some("bolder") => own.insert("font-weight", "700".into()),
        Some("lighter") => own.insert("font-weight", "300".into()),
        _ => None,
    };
    let color = own.get("color").cloned().unwrap_or_else(|| passed("color"));
    let current = Color::read(&color, None);
    values::finish(&mut |name| own.get(name).cloned(), current)
        .into_iter()
        .for_each(|(name, value)| {
            match value {
                Some(value) => own.insert(name, value.into()),
                None => own.remove(name),
            };
        });

    let mut passes = Props::new();
    for (name, inherited, _) in SINGLE {
        if *inherited {
            let value = own.get(name).cloned().unwrap_or_else(|| passed(name));
            passes.insert(name, value);
        }
    }
    let passes = passes;
    (own, passes, vars)
}

fn variables(all: &[&Decl], above: &Above<'_>) -> Arc<Vars> {
    let before = above.vars.cloned().unwrap_or_default();
    let mut said: BTreeMap<&str, &str> = BTreeMap::new();
    for decl in all.iter().filter(|d| d.name.starts_with("--")) {
        said.insert(&decl.name, &decl.value);
    }
    said.retain(|name, value| before.get(*name).map(|v| &**v) != Some(*value));
    if said.is_empty() {
        return before;
    }
    let mut mixed = (*before).clone();
    for (name, value) in &said {
        mixed.insert((*name).to_owned(), (*value).into());
    }
    let mut out = (*before).clone();
    for (name, value) in said {
        let value = match value.trim() {
            "initial" => None,
            "inherit" | "unset" => before.get(name).map(|v| v.to_string()),
            value => values::filled(value, &mixed, above.initial),
        };
        match value {
            Some(value) => out.insert(name.to_owned(), value.into()),
            None => out.remove(name),
        };
    }
    Arc::new(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn properties_are_in_order_and_known_to_styles() {
        assert!(SINGLE.is_sorted_by_key(|(name, ..)| *name));
        for (name, _, value) in SINGLE {
            let is_part = name.starts_with("border-") || INNER.contains(name);
            if is_part || value.is_empty() {
                continue;
            }
            assert!(gesso_core::css::style_prop(name).is_some(), "{name}");
            let said = values::sayable(name, value);
            assert!(sanitize_style(name, &said).is_some(), "{name}: {said}");
        }
    }
}
