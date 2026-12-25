//! The styles of a block, kept inside it.
//!
//! Each selector gets the class of the block in front and each class in it the
//! prefix that the template writes, so a rule meets nothing else on the page.
//! Only what is known here is let through: no address, no import and no font,
//! so styles load nothing.

use super::file::Problem;
use super::template::{is_element, CLASS};
use std::collections::BTreeSet;
use std::fmt::Write as _;

const MAX_DEPTH: usize = 6;

const FUNCTIONS: &[&str] = &[
    "var",
    "calc",
    "min",
    "max",
    "clamp",
    "minmax",
    "repeat",
    "fit-content",
    "rgb",
    "rgba",
    "hsl",
    "hsla",
    "hwb",
    "lab",
    "lch",
    "oklab",
    "oklch",
    "color",
    "color-mix",
    "light-dark",
    "linear-gradient",
    "radial-gradient",
    "conic-gradient",
    "repeating-linear-gradient",
    "repeating-radial-gradient",
    "repeating-conic-gradient",
    "translate",
    "translatex",
    "translatey",
    "translatez",
    "translate3d",
    "rotate",
    "rotatex",
    "rotatey",
    "rotatez",
    "scale",
    "scalex",
    "scaley",
    "skew",
    "skewx",
    "skewy",
    "matrix",
    "perspective",
    "cubic-bezier",
    "steps",
    "blur",
    "brightness",
    "contrast",
    "drop-shadow",
    "grayscale",
    "hue-rotate",
    "invert",
    "opacity",
    "saturate",
    "sepia",
    "circle",
    "ellipse",
    "inset",
    "polygon",
    "counter",
    "counters",
    "attr",
    "round",
    "mod",
    "rem",
    "abs",
    "sign",
];

/// Pseudo-classes and elements without anything in brackets.
const PSEUDO: &[&str] = &[
    "hover",
    "focus",
    "focus-visible",
    "focus-within",
    "active",
    "visited",
    "link",
    "first-child",
    "last-child",
    "only-child",
    "first-of-type",
    "last-of-type",
    "only-of-type",
    "empty",
    "open",
    ":before",
    ":after",
    ":marker",
    ":first-letter",
    ":first-line",
    ":selection",
];
/// With a list of selectors in them.
const PSEUDO_OF: &[&str] = &["not", "is", "where", "has"];
const PSEUDO_NTH: &[&str] = &[
    "nth-child",
    "nth-last-child",
    "nth-of-type",
    "nth-last-of-type",
];

/// What a block may set on the element around it. It cannot leave its place on
/// the page or cover what stands beside it.
const OF_BOX: &[&str] = &[
    "color",
    "opacity",
    "display",
    "gap",
    "row-gap",
    "column-gap",
    "padding",
    "border",
    "border-radius",
    "background",
    "font",
    "line-height",
    "letter-spacing",
    "word-spacing",
    "text-align",
    "text-wrap",
    "max-width",
    "min-height",
    "aspect-ratio",
    "align-items",
    "align-content",
    "justify-items",
    "justify-content",
    "place-items",
    "place-content",
    "flex-direction",
    "flex-wrap",
    "flex-flow",
    "grid-template-columns",
    "grid-template-rows",
    "grid-template-areas",
    "grid-auto-flow",
    "grid-auto-rows",
    "grid-auto-columns",
    "container-type",
    "container-name",
    "container",
    "counter-reset",
    "transition",
];

/// `css` for elements inside `.class` only.
pub(super) fn scope(css: &str, class: &str) -> Result<String, Problem> {
    let mut plain = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(at) = rest.find("/*") {
        plain.push_str(&rest[..at]);
        // As many lines as before, so that a message names the right one.
        let end = rest[at..].find("*/").map_or(rest.len(), |end| at + end + 2);
        plain.push(' ');
        plain.extend(rest[at..end].chars().filter(|c| *c == '\n'));
        rest = &rest[end..];
    }
    plain.push_str(rest);
    let mut sheet = Sheet {
        all: &plain,
        at: 0,
        class,
        moves: BTreeSet::new(),
    };
    if let Some(c) = plain
        .chars()
        .find(|c| matches!(c, '\\' | '<' | '!') || (c.is_control() && !c.is_ascii_whitespace()))
    {
        sheet.at = plain.find(c).unwrap_or(0);
        return Err(sheet.wrong(format!("{} cannot be used here.", c.escape_debug())));
    }
    for (at, _) in plain.match_indices("@keyframes") {
        let name = plain[at + 10..].trim_start();
        let name = &name[..name.find(|c| !in_name(c)).unwrap_or(name.len())];
        sheet.moves.insert(name.to_owned());
    }
    let mut out = String::new();
    sheet.rules(&mut out, 0)?;
    match sheet.rest().is_empty() {
        true => Ok(out),
        false => Err(sheet.wrong("} closes nothing.")),
    }
}

struct Sheet<'s> {
    all: &'s str,
    at: usize,
    class: &'s str,
    /// Names of its own keyframes.
    moves: BTreeSet<String>,
}

impl<'s> Sheet<'s> {
    fn wrong(&self, message: impl Into<String>) -> Problem {
        let line = 1 + self.all[..self.at].matches('\n').count();
        Problem::new(format!("line {line}"), message)
    }

    fn rest(&self) -> &'s str {
        &self.all[self.at..]
    }

    /// Skip space, and give what stands before the next of `ends`, which must
    /// not be in quotes or brackets.
    fn until(&mut self, ends: &[char]) -> Result<(&'s str, char), Problem> {
        let rest = self.rest();
        self.at += rest.len() - rest.trim_start().len();
        let rest = self.rest();
        let mut quote = None;
        let mut open = 0_i32;
        for (at, c) in rest.char_indices() {
            if let Some(q) = quote {
                if c == '\n' {
                    return Err(self.wrong("A quote is missing."));
                }
                if c == q {
                    quote = None;
                }
                continue;
            }
            match c {
                '"' | '\'' => quote = Some(c),
                '(' | '[' => open += 1,
                ')' | ']' => open -= 1,
                _ if open == 0 && ends.contains(&c) => {
                    self.at += at + c.len_utf8();
                    return Ok((rest[..at].trim(), c));
                }
                // Brackets do not reach over the end of a rule.
                '{' | '}' | ';' => break,
                _ => {}
            }
        }
        Err(self.wrong("A bracket, a quote or a semicolon is missing."))
    }

    fn rules(&mut self, out: &mut String, depth: usize) -> Result<(), Problem> {
        if depth > MAX_DEPTH {
            return Err(self.wrong("This is nested too deeply."));
        }
        loop {
            let rest = self.rest();
            self.at += rest.len() - rest.trim_start().len();
            let rest = self.rest();
            if rest.is_empty() || rest.starts_with('}') {
                return Ok(());
            }
            let start = self.at;
            let (head, _) = self.until(&['{'])?;
            let after = std::mem::replace(&mut self.at, start);
            if let Some(at) = head.strip_prefix('@') {
                let (name, of) = at.split_once(char::is_whitespace).unwrap_or((at, ""));
                let of = of.trim();
                match name {
                    "media" | "supports" | "container" => {
                        let good =
                            |c: char| c.is_ascii_alphanumeric() || " -.:()>=/,%\n".contains(c);
                        if of.is_empty() || !of.chars().all(good) || of.contains("url") {
                            return Err(self.wrong(format!("@{name} does not take this.")));
                        }
                        let _ = write!(out, "@{name} {}{{", spaced(of));
                        self.at = after;
                        self.rules(out, depth + 1)?;
                    }
                    "keyframes" => {
                        if of.is_empty() || !of.chars().all(in_name) {
                            return Err(self.wrong("Name the keyframes with letters and hyphens."));
                        }
                        let _ = write!(out, "@keyframes {}-{of}{{", self.class);
                        self.at = after;
                        self.frames(out)?;
                    }
                    _ => return Err(self.wrong(format!("@{name} cannot be used here."))),
                }
                if !self.rest().starts_with('}') {
                    return Err(self.wrong("} is missing."));
                }
                self.at += 1;
                out.push('}');
                continue;
            }
            let mut of_box = false;
            let mut all = Vec::new();
            for one in split(head, ',') {
                let (selector, is_box) = self.selector(one)?;
                of_box |= is_box;
                all.push(selector);
            }
            out.push_str(&all.join(","));
            self.at = after;
            self.declarations(out, of_box)?;
        }
    }

    fn frames(&mut self, out: &mut String) -> Result<(), Problem> {
        loop {
            let rest = self.rest();
            self.at += rest.len() - rest.trim_start().len();
            if self.rest().is_empty() || self.rest().starts_with('}') {
                return Ok(());
            }
            let (when, _) = self.until(&['{'])?;
            let part = |part: &str| {
                matches!(part, "from" | "to")
                    || part
                        .strip_suffix('%')
                        .is_some_and(|n| n.parse::<f64>().is_ok())
            };
            if !when.split(',').all(|one| part(one.trim())) {
                return Err(self.wrong("Use from, to or a percentage."));
            }
            out.push_str(&when.split_whitespace().collect::<String>());
            self.declarations(out, false)?;
        }
    }

    /// What stands between the brackets of a rule. The `{` was read.
    fn declarations(&mut self, out: &mut String, of_box: bool) -> Result<(), Problem> {
        out.push('{');
        let mut more = false;
        loop {
            let rest = self.rest();
            self.at += rest.len() - rest.trim_start().len();
            if self.rest().starts_with('}') {
                self.at += 1;
                out.push('}');
                return Ok(());
            }
            let start = self.at;
            let (one, end) = self.until(&[';', '}'])?;
            let after = std::mem::replace(&mut self.at, start);
            if !one.is_empty() {
                let found = one.split_once(':');
                let (name, value) = found.ok_or_else(|| self.wrong("A : is missing."))?;
                let (name, value) = (name.trim(), value.trim());
                self.property(name, value, of_box)?;
                if more {
                    out.push(';');
                }
                more = true;
                let _ = write!(out, "{name}:{}", self.value(name, value)?);
            }
            // The next turn sees the closing bracket.
            self.at = after - usize::from(end == '}');
        }
    }

    fn property(&self, name: &str, value: &str, of_box: bool) -> Result<(), Problem> {
        let good = |c: char| c.is_ascii_lowercase() || c == '-' || (c.is_ascii_digit());
        if name.is_empty() || !name.chars().all(good) || value.is_empty() {
            return Err(self.wrong("Write it as color: red."));
        }
        if name == "behavior" || name.ends_with("-binding") {
            return Err(self.wrong(format!("{name} cannot be used here.")));
        }
        if name == "position" && !matches!(value, "relative" | "absolute" | "static") {
            return Err(self.wrong("position can be relative, absolute or static."));
        }
        // Any other has no edges to keep its content in.
        let boxes = [
            "block",
            "flex",
            "grid",
            "flow-root",
            "inline-block",
            "inline-flex",
            "inline-grid",
        ];
        if of_box && name == "display" && !boxes.contains(&value) {
            return Err(self.wrong(format!("The block itself can be {}.", boxes.join(", "))));
        }
        // `padding-left` is one of `padding`.
        let known = OF_BOX.iter().any(|known| {
            let rest = name.strip_prefix(known);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
        });
        if of_box && !known && !name.starts_with("--") {
            return Err(self.wrong(format!(
                "{name} cannot be set on the block itself, only on what is in it."
            )));
        }
        Ok(())
    }

    fn value(&self, name: &str, value: &str) -> Result<String, Problem> {
        let mut out = String::with_capacity(value.len());
        let mut word = String::new();
        let mut quote = None;
        let is_move = matches!(name, "animation" | "animation-name");
        let flush = |word: &mut String, out: &mut String| {
            if is_move && self.moves.contains(word.as_str()) {
                out.push_str(self.class);
                out.push('-');
            }
            out.push_str(word);
            word.clear();
        };
        for c in value.chars() {
            if let Some(q) = quote {
                out.push(c);
                if c == q {
                    quote = None;
                }
                continue;
            }
            if in_name(c) {
                word.push(c);
                continue;
            }
            if c == '(' && !word.is_empty() && !FUNCTIONS.contains(&&*word.to_ascii_lowercase()) {
                return Err(self.wrong(format!("{word}() cannot be used here.")));
            }
            flush(&mut word, &mut out);
            match c {
                '"' | '\'' => {
                    if !matches!(
                        name,
                        "content" | "quotes" | "grid-template-areas" | "font-feature-settings"
                    ) {
                        return Err(self.wrong(format!("{name} takes no text in quotes.")));
                    }
                    quote = Some(c);
                    out.push(c);
                }
                c if c.is_ascii_whitespace() => {
                    if !out.ends_with(' ') {
                        out.push(' ');
                    }
                }
                '(' | ')' | ',' | '.' | '%' | '#' | '+' | '*' | '/' => out.push(c),
                c => return Err(self.wrong(format!("{c} cannot be used here."))),
            }
        }
        flush(&mut word, &mut out);
        Ok(out)
    }

    /// One selector for this block only, and whether it means the block itself.
    fn selector(&self, raw: &str) -> Result<(String, bool), Problem> {
        let raw = raw.trim();
        let Some(of_box) = raw.strip_prefix('&') else {
            let mut out = format!(".{} ", self.class);
            self.compound(raw, &mut out, 0)?;
            return Ok((out, false));
        };
        let mut out = format!(".{}", self.class);
        let end = of_box.find(|c: char| c.is_ascii_whitespace() || c == '>');
        let (own, inner) = of_box.split_at(end.unwrap_or(of_box.len()));
        if !own.is_empty() && !own.starts_with(':') {
            return Err(
                self.wrong("After & comes a state such as :hover, or what is in the block.")
            );
        }
        if !own.is_empty() {
            self.compound(own, &mut out, 0)?;
        }
        let inner = inner.trim();
        if inner.is_empty() {
            // A mark on the block stands in it.
            return Ok((out, true));
        }
        if inner.starts_with(['+', '~']) {
            return Err(self.wrong("Styles reach only what is in the block."));
        }
        match inner.strip_prefix('>') {
            Some(inner) => {
                out.push('>');
                self.compound(inner.trim(), &mut out, 0)?;
            }
            None => {
                out.push(' ');
                self.compound(inner, &mut out, 0)?;
            }
        }
        Ok((out, false))
    }

    /// Simple selectors and what stands between them.
    fn compound(&self, raw: &str, out: &mut String, depth: usize) -> Result<(), Problem> {
        let wrong = || Err(self.wrong(format!("This selector cannot be used here: {raw}.")));
        if raw.is_empty() || depth > 2 || raw.starts_with(['>', '+', '~']) {
            return wrong();
        }
        let mut rest = raw;
        while let Some(c) = rest.chars().next() {
            let name = |from: &'_ str| {
                let end = from.find(|c| !in_name(c)).unwrap_or(from.len());
                from[..end].to_owned()
            };
            let used = match c {
                '*' => {
                    out.push('*');
                    1
                }
                '.' => {
                    let name = name(&rest[1..]);
                    if name.is_empty() {
                        return wrong();
                    }
                    let _ = write!(out, ".{CLASS}{name}");
                    1 + name.len()
                }
                '>' | '+' | '~' => {
                    out.push(c);
                    let after = rest[1..].trim_start();
                    if after.is_empty() || after.starts_with(['>', '+', '~']) {
                        return wrong();
                    }
                    rest.len() - after.len()
                }
                c if c.is_ascii_whitespace() => {
                    let after = rest.trim_start();
                    if !after.starts_with(['>', '+', '~']) {
                        out.push(' ');
                    }
                    rest.len() - after.len()
                }
                '[' => {
                    let end = rest.find(']').map_or(rest.len(), |end| end + 1);
                    let inside = rest.get(1..end - 1).unwrap_or("");
                    let (attribute, value) = inside.split_once('=').unwrap_or((inside, "\"\""));
                    let known = |c: char| in_name(c) || c == ' ' || c == '.';
                    let value = value.strip_prefix('"').and_then(|v| v.strip_suffix('"'));
                    if attribute.is_empty()
                        || !attribute.chars().all(in_name)
                        // Classes have another name on the page.
                        || attribute == "class"
                        || !value.is_some_and(|value| value.chars().all(known))
                    {
                        return wrong();
                    }
                    out.push_str(&rest[..end]);
                    end
                }
                ':' => {
                    let double = rest[1..].starts_with(':');
                    let word = name(&rest[1 + usize::from(double)..]);
                    let whole = if double {
                        format!(":{word}")
                    } else {
                        word.clone()
                    };
                    let used = 1 + whole.len();
                    let brackets = rest[used..].starts_with('(');
                    let _ = write!(out, ":{whole}");
                    if !brackets {
                        if !PSEUDO.contains(&&*whole) {
                            return wrong();
                        }
                        used
                    } else {
                        let end = closing(&rest[used..]);
                        let end = end.ok_or_else(|| self.wrong(") is missing."))?;
                        let inside = &rest[used + 1..used + end];
                        out.push('(');
                        if PSEUDO_NTH.contains(&&*whole) {
                            let nth = |c: char| c.is_ascii_digit() || "n+- oddev".contains(c);
                            if inside.is_empty() || !inside.chars().all(nth) {
                                return wrong();
                            }
                            out.push_str(inside);
                        } else if PSEUDO_OF.contains(&&*whole) {
                            for (i, one) in split(inside, ',').into_iter().enumerate() {
                                if i > 0 {
                                    out.push(',');
                                }
                                self.compound(one.trim(), out, depth + 1)?;
                            }
                        } else {
                            return wrong();
                        }
                        out.push(')');
                        used + end + 1
                    }
                }
                c if c.is_ascii_alphabetic() => {
                    let name = name(rest);
                    if !is_element(&name) && !matches!(&*name, "img" | "picture") {
                        return wrong();
                    }
                    out.push_str(&name);
                    name.len()
                }
                _ => return wrong(),
            };
            rest = &rest[used..];
        }
        Ok(())
    }
}

fn in_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_')
}

fn spaced(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Where the bracket that `text` starts with is closed.
fn closing(text: &str) -> Option<usize> {
    let mut open = 0;
    for (at, c) in text.char_indices() {
        open += match c {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        if open == 0 {
            return Some(at);
        }
    }
    None
}

/// At `by`, but not where it stands in brackets.
fn split(text: &str, by: char) -> Vec<&str> {
    let (mut out, mut open, mut from) = (Vec::new(), 0_i32, 0);
    for (at, c) in text.char_indices() {
        match c {
            '(' | '[' => open += 1,
            ')' | ']' => open -= 1,
            c if c == by && open == 0 => {
                out.push(&text[from..at]);
                from = at + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&text[from..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_rule_is_for_this_block_only() {
        for (css, out) in [
            (".row{color:red}", ".ga .x-row{color:red}"),
            (
                "& { padding : 1rem ; }\n&:hover .row > h3, li:not(.a, .b)::before { margin: 0 }",
                ".ga{padding:1rem}.ga:hover .x-row>h3,.ga li:not(.x-a,.x-b)::before{margin:0}",
            ),
            (
                "@media (min-width: 40rem) { .row { display: grid; gap: calc(1rem + 2px) } }",
                "@media (min-width: 40rem){.ga .x-row{display:grid;gap:calc(1rem + 2px)}}",
            ),
            (
                "@keyframes in { from { opacity: 0 } 50%, to { opacity: 1 } } .row { animation: in 1s ease }",
                "@keyframes ga-in{from{opacity:0}50%,to{opacity:1}}.ga .x-row{animation:ga-in 1s ease}",
            ),
            (
                "/* a */ details[open] summary { color: var(--site-accent) } .q::before { content: \"a;}b\" }",
                ".ga details[open] summary{color:var(--site-accent)}.ga .x-q::before{content:\"a;}b\"}",
            ),
            ("", ""),
        ] {
            assert_eq!(scope(css, "ga").unwrap(), out, "{css}");
        }
    }

    #[test]
    fn nothing_leaves_the_block_or_loads_something() {
        for css in [
            "body{color:red}",
            "#id{color:red}",
            "&+.row{color:red}",
            "& ~ *{color:red}",
            "&.row{color:red}",
            ":root{color:red}",
            ".a{background:url(https://a.example/x.png)}",
            ".a{background:URL('/x.png')}",
            ".a{background:image-set('/x.png' 1x)}",
            ".a{background:u\\72l(/x.png)}",
            ".a{--x:\"/x.png\"}",
            "@import '/x.css';",
            "@import url(/x.css);",
            "@font-face{font-family:a}",
            "@layer a{.a{color:red}}",
            ".a{position:fixed}",
            ".a{position:sticky}",
            "&{position:relative}",
            "&{margin:-100px}",
            "&{transform:translate(0)}",
            "&{contain:none}",
            "&{display:contents}",
            "&{display:var(--x)}",
            "&{animation:in 1s}",
            ".a{color:red}}body{color:red",
            ".a{color:red",
            ".a{color:red}/* open ",
            ".a{color:red</style>",
            ".a{color:red!important}",
            ".a{content:\"open}",
            ".a[class=\"b\"]{color:red}",
            "} body {color:red}",
            ".a:is(){color:red}",
            "body .a{color:red}",
            ".a{color:red;} @media x{ .b{color:red}",
            "@media print{.a{color:red}} } .b{color:red}",
        ] {
            let done = scope(css, "ga");
            // What an open comment swallows is no rule.
            if let (true, Ok(done)) = (css.contains("open "), &done) {
                assert_eq!(done, ".ga .x-a{color:red}");
                continue;
            }
            assert!(done.is_err(), "{css}: {done:?}");
        }
    }

    #[test]
    fn a_message_names_the_line() {
        let problem = scope(".a{color:red}\n/* one\ntwo */\n#b{color:red}", "ga").unwrap_err();
        assert_eq!(problem.at, "line 4");
    }
}
