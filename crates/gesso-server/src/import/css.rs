//! Read stylesheets into rules: what they ask for, at which widths, and in
//! which order they win. [`super::looks`] works out what an element looks like
//! from them.

use super::color::split;
use super::html::resolve_local;
use super::report::{Warning, Warnings};
use super::select::{Key, Selector, State};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

pub const MAX_RULES: usize = 10_000;
pub const MAX_SELECTORS_PER_RULE: usize = 64;
/// Blocks within blocks.
const MAX_NESTING: usize = 16;
/// A selector with those it is nested in.
const MAX_SELECTOR: usize = 2048;

/// The widths of the window that a page is looked at in: a wide one, one of a
/// tablet and one of a phone. Styles here change at 768 and at 480 pixels.
/// Most pages change at 768 themselves, and what they show just below that
/// also fits the whole way down to 480.
pub const WINDOWS: [f64; 3] = [1440.0, 767.0, 390.0];
const HEIGHT: f64 = 900.0;
const EVERYWHERE: u8 = 0b111;

#[derive(Debug, Clone)]
pub struct Decl {
    /// Lowercase, except for the names of variables.
    pub name: Box<str>,
    pub value: Box<str>,
    pub important: bool,
    pub seq: u32,
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub selector: Selector,
    /// A bit for each of [`WINDOWS`].
    pub windows: u8,
    layer: u16,
    pub decls: Vec<Decl>,
}

#[derive(Debug, Clone)]
struct Entry {
    rule: Arc<Rule>,
    /// Rules of later sheets come after.
    after: u32,
    layer: u16,
}

/// A rule that may match an element, with what decides whether it wins.
#[derive(Clone, Copy)]
pub struct Hit<'a> {
    pub rule: &'a Rule,
    pub after: u32,
    /// Rules outside every layer win over those in one.
    pub layer: u16,
}

/// Rules by what they need, so that matching is not O(elements × rules).
#[derive(Debug, Clone, Default)]
pub struct RuleIndex {
    by_tag: HashMap<String, Vec<usize>>,
    by_class: HashMap<String, Vec<usize>>,
    by_id: HashMap<String, Vec<usize>>,
    others: Vec<usize>,
    rules: Vec<Entry>,
    /// Same selector, same condition: found again to merge them.
    same: HashMap<(String, u8, u16), usize>,
    layers: Vec<String>,
    /// Where variables start, from `@property`.
    pub initial: BTreeMap<String, String>,
    next_seq: u32,
}

const NO_LAYER: u16 = u16::MAX;

impl RuleIndex {
    pub fn is_empty(&self) -> bool {
        self.rules.is_empty()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    fn layer(&mut self, name: &str) -> u16 {
        let at = self.layers.iter().position(|l| l == name);
        let at = at.unwrap_or_else(|| {
            self.layers.push(name.to_owned());
            self.layers.len() - 1
        });
        at.min(usize::from(NO_LAYER) - 1) as u16
    }

    fn push(&mut self, text: &str, rule: Rule) {
        let key = (text.to_owned(), rule.windows, rule.layer);
        if let Some(at) = self.same.get(&key) {
            let known = &mut Arc::make_mut(&mut self.rules[*at].rule).decls;
            for decl in rule.decls {
                let is_same = |d: &Decl| d.name == decl.name && d.important == decl.important;
                match known.iter_mut().find(|d| is_same(d)) {
                    Some(old) => *old = decl,
                    None => known.push(decl),
                }
            }
            return;
        }
        self.same.insert(key, self.rules.len());
        let layer = rule.layer;
        self.add(Entry {
            rule: Arc::new(rule),
            after: 0,
            layer,
        });
    }

    fn add(&mut self, entry: Entry) {
        let at = self.rules.len();
        match entry.rule.selector.key() {
            Key::Id(id) => self.by_id.entry(id.to_owned()).or_default().push(at),
            Key::Class(class) => self.by_class.entry(class.to_owned()).or_default().push(at),
            Key::Tag(tag) => self.by_tag.entry(tag.to_owned()).or_default().push(at),
            Key::Any => self.others.push(at),
        }
        self.rules.push(entry);
    }

    pub fn extend_from(&mut self, other: &Self, budget: &mut usize) {
        let layers: Vec<u16> = other.layers.iter().map(|name| self.layer(name)).collect();
        for entry in &other.rules {
            if *budget == 0 {
                break;
            }
            *budget -= 1;
            self.add(Entry {
                rule: Arc::clone(&entry.rule),
                after: entry.after.saturating_add(self.next_seq),
                layer: *layers.get(usize::from(entry.layer)).unwrap_or(&NO_LAYER),
            });
        }
        let initial = other.initial.iter().map(|(k, v)| (k.clone(), v.clone()));
        self.initial.extend(initial);
        self.next_seq = self.next_seq.saturating_add(other.next_seq);
    }

    /// Every rule that may be about an element.
    pub fn about<'a>(
        &'a self,
        tag: &str,
        id: Option<&String>,
        classes: &'a [&str],
    ) -> impl Iterator<Item = Hit<'a>> + 'a {
        fn of(list: Option<&Vec<usize>>) -> &[usize] {
            list.map_or(&[], Vec::as_slice)
        }
        let first = [
            of(self.by_tag.get(tag)),
            of(id.and_then(|id| self.by_id.get(id))),
            &self.others,
        ];
        let classes = classes.iter().map(move |c| of(self.by_class.get(*c)));
        let all = first.into_iter().chain(classes).flatten();
        all.map(|at| {
            let entry = &self.rules[*at];
            Hit {
                rule: &entry.rule,
                after: entry.after,
                layer: entry.layer,
            }
        })
    }
}

/// Parse a stylesheet. What it asks for is checked where it is used.
pub fn parse_sheet(
    css: &str,
    path: &str,
    warnings: &mut Warnings,
    budget: &mut usize,
) -> RuleIndex {
    let css = without_comments(css);
    let mut sheet = Sheet {
        path,
        warnings,
        budget,
        idx: RuleIndex::default(),
        unnamed: 0,
    };
    let top = Within {
        selector: None,
        windows: EVERYWHERE,
        layer: String::new(),
        depth: 0,
    };
    sheet.block(&css, &top);
    sheet.idx
}

/// Where a block stands.
#[derive(Clone)]
struct Within {
    selector: Option<String>,
    windows: u8,
    layer: String,
    depth: usize,
}

struct Sheet<'a> {
    path: &'a str,
    warnings: &'a mut Warnings,
    budget: &'a mut usize,
    idx: RuleIndex,
    unnamed: usize,
}

impl Sheet<'_> {
    fn warn(&mut self, detail: impl Into<String>) {
        self.warnings.push(Warning::css(self.path, detail));
    }

    /// Rules, and declarations where they stand in the block of a rule.
    fn block(&mut self, css: &str, within: &Within) {
        let mut decls = Vec::new();
        let mut rest = css;
        loop {
            rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ';');
            if rest.is_empty() {
                break;
            }
            if *self.budget == 0 {
                self.warn("rule cap reached");
                break;
            }
            let end = until(rest, &['{', ';', '}']);
            let (head, sign) = (&rest[..end], rest[end..].chars().next());
            match sign {
                Some('{') => {
                    let body = &rest[end + 1..];
                    let close = closing(body);
                    rest = body.get(close + 1..).unwrap_or("");
                    let inner = Within {
                        depth: within.depth + 1,
                        ..within.clone()
                    };
                    // Rules in this block come before what follows it.
                    if inner.depth <= MAX_NESTING {
                        self.nested(head.trim(), &body[..close], inner);
                    }
                }
                sign => {
                    if let Some(at) = head.strip_prefix('@') {
                        self.statement(at.trim());
                    } else if within.selector.is_some() {
                        self.declare(head, &mut decls);
                    }
                    rest = &rest[end + usize::from(sign.is_some())..];
                }
            }
        }
        if let Some(selector) = within.selector.as_ref().filter(|_| !decls.is_empty()) {
            self.rule(selector, within, &decls);
        }
    }

    fn nested(&mut self, head: &str, body: &str, mut within: Within) {
        let Some(at) = head.strip_prefix('@') else {
            within.selector = match &within.selector {
                None => Some(head.to_owned()),
                Some(outer) => nest(outer, head),
            };
            if within.selector.is_some() {
                self.block(body, &within);
            }
            return;
        };
        let (name, about) = at
            .split_once(|c: char| c.is_ascii_whitespace() || c == '(')
            .map_or((at, ""), |(name, _)| (name, at[name.len()..].trim()));
        match name.to_ascii_lowercase().as_str() {
            "media" => {
                within.windows &= windows(about);
                if within.windows != 0 {
                    self.block(body, &within);
                }
            }
            "supports" if !about.to_ascii_lowercase().starts_with("not") => {
                self.block(body, &within);
            }
            "layer" => {
                let name = match about {
                    "" => {
                        self.unnamed += 1;
                        format!("{} {}", self.path, self.unnamed)
                    }
                    name => name.to_owned(),
                };
                within.layer = match within.layer.as_str() {
                    "" => name,
                    outer => format!("{outer}.{name}"),
                };
                self.idx.layer(&within.layer);
                self.block(body, &within);
            }
            "property" => {
                let mut decls = Vec::new();
                for part in split(body, ';') {
                    self.declare(part, &mut decls);
                }
                if let Some(d) = decls.iter().find(|d| &*d.name == "initial-value") {
                    let value = d.value.to_string();
                    self.idx.initial.insert(about.to_owned(), value);
                }
            }
            // The state without them is what a page without motion shows.
            "keyframes" | "-webkit-keyframes" | "supports" => {}
            "font-face" => self.warn("a font of its own"),
            _ => self.warn(format!("skipped at-rule @{}", clip(at))),
        }
    }

    fn statement(&mut self, at: &str) {
        if let Some(names) = at.strip_prefix("layer ") {
            for name in names.split(',') {
                self.idx.layer(name.trim());
            }
        } else if !at.starts_with("charset") {
            self.warn(format!("skipped at-rule @{}", clip(at)));
        }
    }

    fn declare(&mut self, raw: &str, out: &mut Vec<Decl>) {
        let decl = declaration(raw, self.path, self.idx.next_seq);
        if let Some(decl) = decl {
            self.idx.next_seq = self.idx.next_seq.saturating_add(1);
            out.push(decl);
        }
    }

    fn rule(&mut self, selectors: &str, within: &Within, decls: &[Decl]) {
        let layer = match within.layer.as_str() {
            "" => NO_LAYER,
            name => self.idx.layer(name),
        };
        for (n, text) in split(selectors, ',').into_iter().enumerate() {
            if n >= MAX_SELECTORS_PER_RULE {
                self.warn("too many selectors");
                break;
            }
            let text = text.trim();
            // What it is about does not exist here, such as `::selection`.
            let Some(selector) = Selector::read(text) else {
                continue;
            };
            if *self.budget == 0 {
                self.warn("rule cap reached");
                break;
            }
            *self.budget -= 1;
            let rule = Rule {
                selector,
                windows: within.windows,
                layer,
                decls: decls.to_vec(),
            };
            self.idx.push(text, rule);
        }
    }
}

/// Declarations of a `style=""` attribute, in their order.
pub fn parse_decls(body: &str, path: &str) -> Vec<Decl> {
    let body = without_comments(body);
    let parts = split(&body, ';').into_iter().enumerate();
    parts
        .filter_map(|(n, part)| declaration(part, path, n as u32))
        .collect()
}

fn declaration(raw: &str, path: &str, seq: u32) -> Option<Decl> {
    let (name, value) = raw.split_once(':')?;
    let name = name.trim();
    let name = match name.starts_with("--") {
        true => name.to_owned(),
        false => name.to_ascii_lowercase(),
    };
    let value = value.trim();
    let (value, important) = match value.rsplit_once('!') {
        Some((v, word)) if word.trim().eq_ignore_ascii_case("important") => (v.trim_end(), true),
        _ => (value, false),
    };
    if name.is_empty() || name.contains(|c: char| c.is_ascii_whitespace()) {
        return None;
    }
    Some(Decl {
        name: name.into(),
        value: with_addresses(value, path).into(),
        important,
        seq,
    })
}

/// `url(…)` relative to the stylesheet becomes `url("/path in the archive")`.
/// What stands in the stylesheet itself is dropped.
fn with_addresses(value: &str, path: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(at) = rest.to_ascii_lowercase().find("url(") {
        let inner = &rest[at + 4..];
        let end = until(inner, &[')']);
        let raw = inner[..end].trim().trim_matches(['"', '\'']);
        out.push_str(&rest[..at]);
        let address = match resolve_local(path, raw) {
            Some(local) => format!("/{local}"),
            None => raw.to_owned(),
        };
        let is_safe = !address.contains(['"', '\\', '\n', '(', ')']);
        if is_safe && !raw.starts_with("data:") {
            out.push_str(&format!("url(\"{address}\")"));
        } else {
            out.push_str("none");
        }
        rest = inner.get(end + 1..).unwrap_or("");
    }
    out.push_str(rest);
    out
}

/// Pictures that a stylesheet or a `style` attribute shows.
pub fn pictures(css: &str, path: &str) -> Vec<String> {
    const ENDINGS: [&str; 7] = [".png", ".jpg", ".jpeg", ".webp", ".gif", ".svg", ".avif"];
    let css = with_addresses(css, path);
    let parts = css.split("url(\"/").skip(1);
    parts
        .filter_map(|part| part.split_once('"'))
        .map(|(local, _)| local.to_owned())
        .filter(|local| ENDINGS.iter().any(|e| local.ends_with(e)))
        .collect()
}

/// A selector inside the block of another. A list stays one with `:is`.
fn nest(outer: &str, inner: &str) -> Option<String> {
    let outer = match split(outer, ',').len() {
        1 => outer.trim().to_owned(),
        _ => format!(":is({})", outer.trim()),
    };
    let parts: Vec<String> = split(inner, ',')
        .into_iter()
        .map(|part| match part.contains('&') {
            true => part.trim().replace('&', &outer),
            false => format!("{outer} {}", part.trim()),
        })
        .collect();
    let all = parts.join(",");
    (all.len() <= MAX_SELECTOR).then_some(all)
}

fn clip(s: &str) -> String {
    s.chars().take(40).collect()
}

fn without_comments(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut quote = None;
    let mut rest = css;
    while let Some(c) = rest.chars().next() {
        let mut len = c.len_utf8();
        match (quote, c) {
            (_, '\\') => len += rest[1..].chars().next().map_or(0, char::len_utf8),
            (Some(q), c) if c == q || c == '\n' => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '/') if rest.starts_with("/*") => {
                rest = rest[2..].split_once("*/").map_or("", |(_, after)| after);
                out.push(' ');
                continue;
            }
            _ => {}
        }
        out.push_str(&rest[..len]);
        rest = &rest[len..];
    }
    out
}

/// Position of the first of `signs` outside of quotes and brackets, or the end.
fn until(css: &str, signs: &[char]) -> usize {
    let (mut depth, mut quote) = (0usize, None);
    let mut chars = css.char_indices();
    while let Some((i, c)) = chars.next() {
        match (quote, c) {
            (_, '\\') => {
                chars.next();
            }
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, c) if depth == 0 && signs.contains(&c) => return i,
            (None, '(' | '[') => depth += 1,
            (None, ')' | ']') => depth = depth.saturating_sub(1),
            // A bracket that nobody closed ends with its block.
            (None, '{' | '}') => return i,
            _ => {}
        }
    }
    css.len()
}

/// Position of the `}` that closes a block that is open already.
fn closing(css: &str) -> usize {
    let (mut depth, mut quote) = (0usize, None);
    let mut chars = css.char_indices();
    while let Some((i, c)) = chars.next() {
        match (quote, c) {
            (_, '\\') => {
                chars.next();
            }
            (Some(q), c) if c == q || c == '\n' => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, '{') => depth += 1,
            (None, '}') if depth == 0 => return i,
            (None, '}') => depth -= 1,
            _ => {}
        }
    }
    css.len()
}

/// At which of [`WINDOWS`] a media query holds.
fn windows(query: &str) -> u8 {
    let query = query.to_ascii_lowercase();
    let holds = |i: &usize| split(&query, ',').iter().any(|q| holds(q.trim(), *i));
    (0..WINDOWS.len()).filter(holds).fold(0, |m, i| m | 1 << i)
}

fn holds(query: &str, window: usize) -> bool {
    if let Some(rest) = query.strip_prefix("not ") {
        return !holds(rest.trim(), window);
    }
    let query = query.strip_prefix("only ").unwrap_or(query);
    let ways: Vec<&str> = query.split(" or ").collect();
    ways.iter().any(|way| {
        way.split(" and ").all(|part| {
            let part = part.trim();
            match part.strip_prefix('(').and_then(|p| p.strip_suffix(')')) {
                Some(inner) if inner.starts_with('(') || inner.starts_with("not ") => {
                    holds(inner, window)
                }
                Some(inner) => feature(inner.trim(), window),
                None => matches!(part, "screen" | "all" | ""),
            }
        })
    })
}

fn feature(raw: &str, window: usize) -> bool {
    let width = WINDOWS[window];
    let px = |raw: &str| {
        let raw = raw.trim();
        let (n, unit) = match raw.strip_suffix("px") {
            Some(n) => (n, 1.0),
            None => match raw.strip_suffix("rem").or_else(|| raw.strip_suffix("em")) {
                Some(n) => (n, 16.0),
                None => (raw, 1.0),
            },
        };
        n.parse::<f64>().ok().map(|n| n * unit)
    };
    if let Some((name, value)) = raw.split_once(':') {
        let (name, value) = (name.trim(), value.trim());
        let size = |have: f64, more: bool| {
            px(value).is_some_and(|v| if more { have >= v } else { have <= v })
        };
        return match name {
            "min-width" | "min-device-width" => size(width, true),
            "max-width" | "max-device-width" => size(width, false),
            "min-height" => size(HEIGHT, true),
            "max-height" => size(HEIGHT, false),
            "hover" | "any-hover" => value == "hover",
            "pointer" | "any-pointer" => value == "fine",
            "orientation" => (value == "landscape") == (width > HEIGHT),
            "prefers-color-scheme" => value == "light",
            "prefers-reduced-motion" => value == "no-preference",
            _ => false,
        };
    }
    // `width >= 48rem` and `40rem <= width < 64rem`.
    let words = raw.replace("<=", " ≤ ").replace(">=", " ≥ ");
    let words = words.replace('<', " < ").replace('>', " > ");
    let words: Vec<&str> = words.split_ascii_whitespace().collect();
    if words.len() < 3 || words.len().is_multiple_of(2) {
        return matches!(raw, "hover" | "color");
    }
    words.windows(3).step_by(2).all(|part| {
        let of = |raw: &str| match raw {
            "width" => Some(width),
            "height" => Some(HEIGHT),
            raw => px(raw),
        };
        let (Some(a), Some(b)) = (of(part[0]), of(part[2])) else {
            return false;
        };
        match part[1] {
            "≤" => a <= b,
            "≥" => a >= b,
            "<" => a < b,
            ">" => a > b,
            _ => false,
        }
    })
}

/// The rules of an element from the weakest to the strongest, as pairs of what
/// decides and the declaration.
pub fn ordered<'a>(hits: &[Hit<'a>], window: usize, state: State) -> Vec<&'a Decl> {
    let bit = 1 << window;
    let mut all = Vec::new();
    for hit in hits {
        let is_now = hit.rule.selector.state == State::Rest || hit.rule.selector.state == state;
        if hit.rule.windows & bit == 0 || !is_now {
            continue;
        }
        for decl in &hit.rule.decls {
            let layer = match decl.important {
                true => NO_LAYER - hit.layer,
                false => hit.layer,
            };
            let seq = decl.seq.saturating_add(hit.after);
            all.push(((decl.important, layer, hit.rule.selector.weight, seq), decl));
        }
    }
    all.sort_by_key(|(key, _)| *key);
    all.into_iter().map(|(_, decl)| decl).collect()
}

#[cfg(test)]
mod tests {
    use super::super::report::MAX_WARNINGS;
    use super::*;

    fn parse(css: &str) -> (RuleIndex, Vec<Warning>) {
        let mut w = Warnings::default();
        let mut budget = MAX_RULES;
        let idx = parse_sheet(css, "css/a.css", &mut w, &mut budget);
        (idx, w.finish())
    }

    /// `class: windows name=value …` of every rule.
    fn told(css: &str) -> Vec<String> {
        let (idx, _) = parse(css);
        let rule = |e: &Entry| {
            let decls = e.rule.decls.iter();
            let decls: Vec<String> = decls.map(|d| format!("{}={}", d.name, d.value)).collect();
            let key = match e.rule.selector.key() {
                Key::Id(k) | Key::Class(k) | Key::Tag(k) => k,
                Key::Any => "*",
            };
            format!("{key}:{:03b} {}", e.rule.windows, decls.join(" "))
        };
        idx.rules.iter().map(rule).collect()
    }

    #[test]
    fn rules_in_other_rules_belong_to_what_they_stand_in() {
        assert_eq!(
            told(
                "@charset \"utf-8\";@layer base{p{color:red}}\
                 .a{color:red;&:hover{color:blue}& > .b{gap:1px;@media (max-width:600px){gap:0}} .c &{top:0}}\
                 @supports (display:grid){.d{display:grid}}@supports not (display:grid){.e{float:left}}\
                 @keyframes x{from{opacity:0}}"
            ),
            [
                "p:111 color=red",
                "a:111 color=blue",
                "b:100 gap=0",
                "b:111 gap=1px",
                "a:111 top=0",
                "a:111 color=red",
                "d:111 display=grid",
            ]
        );
    }

    #[test]
    fn media_queries_hold_at_the_widths_they_name() {
        for (query, want) in [
            ("(min-width: 768px)", 0b001),
            ("(max-width: 768px)", 0b110),
            ("only screen and (max-width: 480px)", 0b100),
            ("(min-width: 640px) and (max-width: 1023px)", 0b010),
            ("(width >= 48rem)", 0b001),
            ("(30rem <= width < 80rem)", 0b010),
            ("not all and (min-width: 768px)", 0b110),
            ("print", 0),
            ("print, (min-width: 1px)", 0b111),
            ("(prefers-color-scheme: dark)", 0),
            ("(prefers-reduced-motion: reduce)", 0),
            ("(hover: hover)", 0b111),
            ("(hover:hover) and (min-width:64rem)", 0b001),
            ("(something-new: 1)", 0),
        ] {
            assert_eq!(windows(query), want, "{query}");
        }
    }

    #[test]
    fn what_is_skipped_is_named() {
        let (idx, warnings) =
            parse("@import url(x.css); p { color: #000000 } @container (width>1px){p{top:0}}");
        assert_eq!(idx.len(), 1);
        let details: Vec<&str> = warnings.iter().map(|w| w.detail.as_str()).collect();
        assert_eq!(
            details,
            [
                "skipped at-rule @import url(x.css)",
                "skipped at-rule @container (width>1px)"
            ]
        );
    }

    #[test]
    fn pictures_are_found_from_the_place_of_the_stylesheet() {
        let css =
            "a{background:url(../img/A.png)}b{background:url('/b.jpg')}@font-face{src:url(c.woff2)}\
             c{background:url(https://example.com/c.png)}d{background:url(data:image/png;base64,xx)}";
        assert_eq!(pictures(css, "css/a.css"), ["img/a.png", "b.jpg"]);
        assert_eq!(
            told("a{background:url( '../x y.png' ) center}"),
            ["a:111 background=url(\"/x y.png\") center"]
        );
        assert_eq!(
            told("a{background:url(data:image/svg+xml;utf8,<svg/>)}"),
            ["a:111 background=none"]
        );
    }

    #[test]
    fn broken_css_neither_panics_nor_hides_what_follows() {
        for css in [
            "",
            "}",
            "{",
            "a{",
            "a{b",
            "a{color:red",
            "@",
            "@media",
            "@media{",
            "a{content:\"}",
            "/*",
            "\\",
            "a{b:url(",
            "é{ü:ö}",
        ] {
            let _ = parse(css);
        }
        assert_eq!(told("a{color:(red} b{top:0}").len(), 2);
        let deep = "a{".repeat(5000);
        let _ = parse(&deep);
        let wide = format!("{}{{x:y}}{}", "a,b{".repeat(12), "}".repeat(12));
        let _ = parse(&wide);
    }

    #[test]
    fn huge_stylesheet_is_capped() {
        let sheet = "a,a,a,a{color:#000000;zz:1}".repeat(20_000);
        let (idx, warnings) = parse(&sheet);
        assert_eq!(idx.len(), 1, "identical selectors must merge");
        assert!(warnings.len() <= MAX_WARNINGS + 1);
        let sheet: String = (0..20_000).map(|i| format!(".c{i}{{top:0}}")).collect();
        assert_eq!(parse(&sheet).0.len(), MAX_RULES);
    }
}
