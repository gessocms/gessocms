//! CSS selectors, matched against the elements of one page.
//!
//! Anything that is not understood does not match, so a rule is never applied
//! to more than it was written for.

use super::html::{Child, Element};
use std::cell::Cell;
use std::collections::HashSet;

/// Comparisons for one page. A page written to be slow loses styles, not time.
const MAX_STEPS: u32 = 30_000_000;
/// `:is(:not(:is(…)))`.
const MAX_NESTING: usize = 8;

#[derive(Debug, Clone, PartialEq)]
struct Attr {
    name: String,
    /// `=`, `~`, `|`, `^`, `$`, `*`, or a space when it only has to be there.
    how: char,
    value: String,
    any_case: bool,
}

#[derive(Debug, Clone, PartialEq)]
enum Pseudo {
    Is(Vec<Selector>),
    Not(Vec<Selector>),
    Nth {
        a: i64,
        b: i64,
        last: bool,
        of_type: bool,
    },
    Root,
    Empty,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Compound {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    attrs: Vec<Attr>,
    pseudos: Vec<Pseudo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    Rest,
    Hover,
    Focus,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Selector {
    /// From left to right, each with how it follows the one before.
    parts: Vec<(char, Compound)>,
    pub state: State,
    pub weight: u32,
}

/// What an element needs at least to be matched, to look only at few rules.
#[derive(Debug, PartialEq)]
pub enum Key<'a> {
    Id(&'a str),
    Class(&'a str),
    Tag(&'a str),
    Any,
}

impl Selector {
    /// `None` for what does not fit any element here, such as `::before`,
    /// `:checked` or something that shows only while another element is hovered.
    pub fn read(raw: &str) -> Option<Self> {
        Reader { src: raw, at: 0 }.whole(0)
    }

    pub fn key(&self) -> Key<'_> {
        let Some((_, last)) = self.parts.last() else {
            return Key::Any;
        };
        match (&last.id, last.classes.first(), &last.tag) {
            (Some(id), _, _) => Key::Id(id),
            (_, Some(class), _) => Key::Class(class),
            (_, _, Some(tag)) => Key::Tag(tag),
            _ => Key::Any,
        }
    }
}

struct Reader<'a> {
    src: &'a str,
    at: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<char> {
        self.src[self.at..].chars().next()
    }

    fn take(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += c.len_utf8();
        Some(c)
    }

    fn eat(&mut self, c: char) -> bool {
        let is = self.peek() == Some(c);
        if is {
            self.at += c.len_utf8();
        }
        is
    }

    fn space(&mut self) -> bool {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_whitespace()) {
            self.at += 1;
        }
        self.at > start
    }

    fn name(&mut self) -> Option<String> {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || !c.is_ascii() {
                self.take();
                out.push(c);
            } else if c == '\\' {
                self.take();
                out.push(self.escaped()?);
            } else {
                break;
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// `\:` is a colon, and `\3 1` a one.
    fn escaped(&mut self) -> Option<char> {
        let mut code = 0;
        let mut digits = 0;
        while let Some(d) = self.peek().and_then(|c| c.to_digit(16)) {
            if digits == 6 {
                break;
            }
            code = code * 16 + d;
            digits += 1;
            self.take();
        }
        if digits == 0 {
            return self.take();
        }
        if self.peek().is_some_and(|c| c.is_ascii_whitespace()) {
            self.take();
        }
        char::from_u32(code)
    }

    /// Everything up to the bracket that closes the open one.
    fn inside(&mut self, close: char) -> Option<String> {
        let rest = &self.src[self.at..];
        let (mut depth, mut quote) = (0, None);
        let mut chars = rest.char_indices();
        while let Some((i, c)) = chars.next() {
            match (quote, c) {
                (_, '\\') => {
                    chars.next();
                }
                (Some(q), c) if c == q => quote = None,
                (Some(_), _) => {}
                (None, c) if depth == 0 && c == close => {
                    self.at += i + c.len_utf8();
                    return Some(rest[..i].to_owned());
                }
                (None, '"' | '\'') => quote = Some(c),
                (None, '(' | '[') => depth += 1,
                (None, ')' | ']') => depth -= 1,
                _ => {}
            }
        }
        None
    }

    fn whole(mut self, nesting: usize) -> Option<Selector> {
        let mut parts = Vec::new();
        let (mut state, mut weight) = (State::Rest, 0u32);
        self.space();
        let mut how = match self.peek() {
            Some(c @ ('>' | '+' | '~')) if nesting > 0 => {
                self.take();
                self.space();
                c
            }
            _ => ' ',
        };
        loop {
            // What another element being hovered changes cannot be shown.
            if state != State::Rest {
                return None;
            }
            let (compound, now) = self.compound(nesting, &mut weight)?;
            state = now;
            parts.push((how, compound));
            let spaced = self.space();
            how = match self.peek() {
                None => break,
                Some(c @ ('>' | '+' | '~')) => {
                    self.take();
                    self.space();
                    c
                }
                Some(_) if spaced => ' ',
                Some(_) => return None,
            };
        }
        Some(Selector {
            parts,
            state,
            weight,
        })
    }

    fn compound(&mut self, nesting: usize, weight: &mut u32) -> Option<(Compound, State)> {
        const ID: u32 = 1 << 20;
        const CLASS: u32 = 1 << 10;
        let mut out = Compound::default();
        let mut state = State::Rest;
        let start = self.at;
        if !self.eat('*') && self.peek().is_some_and(|c| !".#[:".contains(c)) {
            out.tag = Some(self.name()?.to_ascii_lowercase());
            *weight = weight.saturating_add(1);
        }
        while let Some(c) = self.peek() {
            match c {
                '.' => {
                    self.take();
                    out.classes.push(self.name()?);
                    *weight = weight.saturating_add(CLASS);
                }
                '#' => {
                    self.take();
                    out.id = Some(self.name()?);
                    *weight = weight.saturating_add(ID);
                }
                '[' => {
                    self.take();
                    out.attrs.push(attr(&self.inside(']')?)?);
                    *weight = weight.saturating_add(CLASS);
                }
                ':' => {
                    self.take();
                    if self.eat(':') {
                        return None;
                    }
                    let name = self.name()?.to_ascii_lowercase();
                    let inner = match self.eat('(') {
                        true => Some(self.inside(')')?),
                        false => None,
                    };
                    let list = || -> Option<Vec<Selector>> {
                        if nesting >= MAX_NESTING {
                            return None;
                        }
                        let parts = super::color::split(inner.as_deref()?, ',');
                        let read = |raw: &&str| Reader { src: raw, at: 0 }.whole(nesting + 1);
                        Some(parts.iter().filter_map(read).collect())
                    };
                    let nth = |last, of_type| {
                        let (a, b) = nth(inner.as_deref()?)?;
                        Some(Pseudo::Nth {
                            a,
                            b,
                            last,
                            of_type,
                        })
                    };
                    let at = |b, last, of_type| Pseudo::Nth {
                        a: 0,
                        b,
                        last,
                        of_type,
                    };
                    let heaviest = |list: &[Selector]| list.iter().map(|s| s.weight).max();
                    match name.as_str() {
                        "hover" => state = State::Hover,
                        "focus" | "focus-visible" => state = State::Focus,
                        "is" | "matches" | "-webkit-any" | "where" => {
                            let list = list()?;
                            if list.iter().any(|s| s.state != State::Rest) {
                                return None;
                            }
                            if name != "where" {
                                *weight = weight.saturating_add(heaviest(&list).unwrap_or(0));
                            }
                            out.pseudos.push(Pseudo::Is(list));
                            continue;
                        }
                        "not" => {
                            let list = list()?;
                            *weight = weight.saturating_add(heaviest(&list).unwrap_or(0));
                            // An element at rest is not hovered.
                            let at_rest = |s: &Selector| s.state == State::Rest;
                            out.pseudos
                                .push(Pseudo::Not(list.into_iter().filter(at_rest).collect()));
                            continue;
                        }
                        "first-child" => out.pseudos.push(at(1, false, false)),
                        "last-child" => out.pseudos.push(at(1, true, false)),
                        "only-child" => {
                            out.pseudos.push(at(1, false, false));
                            out.pseudos.push(at(1, true, false));
                        }
                        "first-of-type" => out.pseudos.push(at(1, false, true)),
                        "last-of-type" => out.pseudos.push(at(1, true, true)),
                        "nth-child" => out.pseudos.push(nth(false, false)?),
                        "nth-last-child" => out.pseudos.push(nth(true, false)?),
                        "nth-of-type" => out.pseudos.push(nth(false, true)?),
                        "nth-last-of-type" => out.pseudos.push(nth(true, true)?),
                        "root" => out.pseudos.push(Pseudo::Root),
                        "empty" => out.pseudos.push(Pseudo::Empty),
                        "link" | "any-link" => out.attrs.push(attr("href")?),
                        "enabled" => {}
                        _ => return None,
                    }
                    *weight = weight.saturating_add(CLASS);
                }
                _ => break,
            }
        }
        (self.at > start).then_some((out, state))
    }
}

fn attr(inner: &str) -> Option<Attr> {
    let mut r = Reader { src: inner, at: 0 };
    r.space();
    let name = r.name()?.to_ascii_lowercase();
    r.space();
    let how = match r.take() {
        None => {
            return Some(Attr {
                name,
                how: ' ',
                value: String::new(),
                any_case: false,
            })
        }
        Some('=') => '=',
        Some(c @ ('~' | '|' | '^' | '$' | '*')) if r.eat('=') => c,
        _ => return None,
    };
    r.space();
    let value = match r.peek()? {
        q @ ('"' | '\'') => {
            r.take();
            r.inside(q)?
        }
        _ => r.name()?,
    };
    r.space();
    let any_case = matches!(r.peek(), Some('i' | 'I'));
    Some(Attr {
        name,
        how,
        value,
        any_case,
    })
}

/// `2n+1`, `odd`, `-n+3`, `4`.
fn nth(raw: &str) -> Option<(i64, i64)> {
    let raw = raw.to_ascii_lowercase().replace(' ', "");
    match raw.as_str() {
        "odd" => return Some((2, 1)),
        "even" => return Some((2, 0)),
        _ => {}
    }
    let small = |n: &str| {
        let n = n.strip_prefix('+').unwrap_or(n).parse::<i64>().ok()?;
        (n.abs() < 1_000_000).then_some(n)
    };
    match raw.split_once('n') {
        None => Some((0, small(&raw)?)),
        Some((a, b)) => {
            let a = match a {
                "" | "+" => 1,
                "-" => -1,
                a => small(a)?,
            };
            Some((a, if b.is_empty() { 0 } else { small(b)? }))
        }
    }
}

pub struct Placed<'a> {
    pub el: &'a Element,
    pub parent: Option<usize>,
    before: Option<usize>,
    classes: Vec<&'a str>,
    /// From the front and from the back, among all and among those of its kind.
    place: [[i64; 2]; 2],
}

/// Every element of a page with its neighbours, parents before children.
pub struct Doc<'a> {
    pub all: Vec<Placed<'a>>,
    known: HashSet<&'a str>,
    steps: Cell<u32>,
}

impl<'a> Doc<'a> {
    pub fn new(root: &'a Element) -> Self {
        let mut doc = Self {
            all: Vec::new(),
            known: HashSet::new(),
            steps: Cell::new(MAX_STEPS),
        };
        doc.add(root, None);
        doc
    }

    /// The children of `el`, which stands at `at`. The document itself has no
    /// place, because it is no element.
    fn add(&mut self, el: &'a Element, at: Option<usize>) {
        let elements = || {
            el.children.iter().filter_map(|c| match c {
                Child::Element(e) => Some(e),
                Child::Text(_) => None,
            })
        };
        let total = elements().count() as i64;
        let mut of_type: Vec<(&str, i64, i64)> = Vec::new();
        for e in elements() {
            match of_type.iter_mut().find(|(tag, ..)| *tag == e.tag) {
                Some((_, total, _)) => *total += 1,
                None => of_type.push((&e.tag, 1, 0)),
            }
        }
        let mut before = None;
        for (i, e) in elements().enumerate() {
            let classes: Vec<&str> = match e.attrs.get("class") {
                Some(class) => {
                    let mut classes: Vec<&str> = class.split_ascii_whitespace().collect();
                    classes.sort_unstable();
                    classes.dedup();
                    classes
                }
                None => Vec::new(),
            };
            self.known.extend(&classes);
            let mut kind = [0, 0];
            if let Some((_, total, seen)) = of_type.iter_mut().find(|(tag, ..)| *tag == e.tag) {
                *seen += 1;
                kind = [*seen, *total - *seen + 1];
            }
            let i = i as i64;
            self.all.push(Placed {
                el: e,
                parent: at,
                before,
                classes,
                place: [[i + 1, total - i], kind],
            });
            before = Some(self.all.len() - 1);
            self.add(e, before);
        }
    }

    pub fn classes(&self, at: usize) -> &[&'a str] {
        &self.all[at].classes
    }

    pub fn is_spent(&self) -> bool {
        self.steps.get() == 0
    }

    /// `later` also takes what a script would add: classes that no element of
    /// the page has, and what `data-` and `aria-` attributes say.
    pub fn matches(&self, at: usize, selector: &Selector, later: bool) -> bool {
        self.fits(at, &selector.parts, later)
    }

    fn fits(&self, at: usize, parts: &[(char, Compound)], later: bool) -> bool {
        let left = self.steps.get();
        if left == 0 {
            return false;
        }
        self.steps.set(left - 1);
        let Some(((how, compound), rest)) = parts.split_last() else {
            return true;
        };
        if !self.is(at, compound, later) {
            return false;
        }
        if rest.is_empty() {
            return *how == ' ';
        }
        let me = &self.all[at];
        let follow = |mut next: Option<usize>, step: fn(&Placed<'_>) -> Option<usize>| {
            while let Some(i) = next {
                if self.fits(i, rest, later) {
                    return true;
                }
                next = step(&self.all[i]);
            }
            false
        };
        match how {
            '>' => me.parent.is_some_and(|i| self.fits(i, rest, later)),
            '+' => me.before.is_some_and(|i| self.fits(i, rest, later)),
            '~' => follow(me.before, |p| p.before),
            _ => follow(me.parent, |p| p.parent),
        }
    }

    fn is(&self, at: usize, want: &Compound, later: bool) -> bool {
        let me = &self.all[at];
        let has = |class: &String| {
            me.classes.binary_search(&class.as_str()).is_ok()
                || (later && !self.known.contains(class.as_str()))
        };
        want.tag.as_ref().is_none_or(|tag| *tag == me.el.tag)
            && want
                .id
                .as_ref()
                .is_none_or(|id| me.el.attrs.get("id") == Some(id))
            && want.classes.iter().all(has)
            && want.attrs.iter().all(|attr| {
                fits_attr(me.el, attr)
                    || (later && (attr.name.starts_with("data-") || attr.name.starts_with("aria-")))
            })
            && want.pseudos.iter().all(|pseudo| match pseudo {
                Pseudo::Is(list) => list.iter().any(|s| self.matches(at, s, later)),
                Pseudo::Not(list) => !list.iter().any(|s| self.matches(at, s, false)),
                Pseudo::Nth {
                    a,
                    b,
                    last,
                    of_type,
                } => {
                    let n = me.place[usize::from(*of_type)][usize::from(*last)] - b;
                    match a {
                        0 => n == 0,
                        a => n % a == 0 && n / a >= 0,
                    }
                }
                Pseudo::Root => me.el.tag == "html",
                Pseudo::Empty => me.el.children.is_empty(),
            })
    }
}

fn fits_attr(el: &Element, want: &Attr) -> bool {
    let Some(have) = el.attrs.get(&want.name) else {
        return false;
    };
    let (have, value) = match want.any_case {
        true => (have.to_ascii_lowercase(), want.value.to_ascii_lowercase()),
        false => (have.clone(), want.value.clone()),
    };
    match want.how {
        ' ' => true,
        '=' => have == value,
        _ if value.is_empty() => false,
        '~' => have.split_ascii_whitespace().any(|w| w == value),
        '|' => {
            have == value
                || have
                    .strip_prefix(value.as_str())
                    .is_some_and(|r| r.starts_with('-'))
        }
        '^' => have.starts_with(&value),
        '$' => have.ends_with(&value),
        _ => have.contains(&value),
    }
}

#[cfg(test)]
mod tests {
    use super::super::html::parse_document;
    use super::*;

    /// The texts of the elements that `selector` finds.
    fn found(html: &str, selector: &str) -> String {
        let root = parse_document(html);
        let doc = Doc::new(&root);
        let Some(selector) = Selector::read(selector) else {
            return "unread".into();
        };
        let ids = (0..doc.all.len()).filter(|i| doc.matches(*i, &selector, false));
        let id = |i: usize| doc.all[i].el.attrs.get("id").map_or("?", String::as_str);
        ids.map(id).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn selectors_find_what_a_browser_finds() {
        let html = r#"<main id=m class="page"><ul id=u><li id=a class="x">1<li-end></li-end></li><li id=b class="x md:w-1/2">2</li><li id=c data-kind="big one">3</li></ul><p id=p><a id=l href="/x">l</a></p><p id=q></p></main>"#;
        for (selector, want) in [
            ("li", "a b c"),
            (".x", "a b"),
            ("li.x:not(:first-child)", "b"),
            (".page li:last-child", "c"),
            ("main > ul > li:nth-child(odd)", "a c"),
            ("main > li", ""),
            ("ul + p", "p"),
            ("ul ~ p", "p q"),
            (".md\\:w-1\\/2", "b"),
            ("[data-kind~=big]", "c"),
            ("a[href^='/']", "l"),
            (":is(#a, #c)", "a c"),
            (":where(ul, ol) > :nth-last-child(-n + 2)", "b c"),
            ("p:empty", "q"),
            ("p:nth-of-type(2)", "q"),
            ("p a", "l"),
            ("li::before", "unread"),
            ("ul:hover li", "unread"),
            ("input:checked", "unread"),
            ("li,", "unread"),
            ("..x", "unread"),
        ] {
            assert_eq!(found(html, selector), want, "{selector}");
        }
    }

    #[test]
    fn a_hovered_element_is_told_apart_and_weight_follows_the_rules() {
        let weight = |s: &str| Selector::read(s).unwrap().weight;
        assert_eq!(Selector::read("a:hover").unwrap().state, State::Hover);
        assert_eq!(
            Selector::read("a:focus-visible").unwrap().state,
            State::Focus
        );
        assert!(weight("#a") > weight(".a.b.c li"));
        assert!(weight(".a") > weight("html body ul li"));
        assert_eq!(weight(":where(#a) li"), weight("li"));
        assert_eq!(weight(":is(#a, li)"), weight("#a"));
    }

    #[test]
    fn a_selector_written_to_be_slow_ends() {
        let html = "<div class=a>".repeat(200) + &"</div>".repeat(200);
        let root = parse_document(&html);
        let doc = Doc::new(&root);
        let slow = Selector::read(&(".a ".repeat(60) + ".b > .a")).unwrap();
        let start = std::time::Instant::now();
        for i in 0..doc.all.len() {
            assert!(!doc.matches(i, &slow, false));
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(10));
    }
}
