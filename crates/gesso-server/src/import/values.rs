//! Values of CSS properties: variables filled in, sums worked out, and what
//! pages of today write turned into what styles here can hold.

use super::color::{split, Color};
use std::collections::BTreeMap;
use std::sync::Arc;

/// A variable in a variable in a variable.
const MAX_DEPTH: usize = 24;
/// Longer than any value that means something.
const MAX_VALUE: usize = 4096;

/// `var(…)` and `env(…)` filled in. `None` when one of them says nothing.
pub fn filled(
    value: &str,
    vars: &BTreeMap<String, Arc<str>>,
    initial: &BTreeMap<String, String>,
) -> Option<String> {
    if !value.contains("var(") && !value.contains("env(") {
        return Some(value.to_owned());
    }
    let mut budget = MAX_VALUE;
    let out = fill(value, vars, initial, 0, &mut budget)?;
    Some(out.trim().to_owned())
}

fn fill(
    value: &str,
    vars: &BTreeMap<String, Arc<str>>,
    initial: &BTreeMap<String, String>,
    depth: usize,
    budget: &mut usize,
) -> Option<String> {
    if depth > MAX_DEPTH {
        return None;
    }
    let mut out = String::new();
    let mut rest = value;
    while let Some(at) = ["var(", "env("].iter().filter_map(|f| rest.find(f)).min() {
        let (before, call) = rest.split_at(at);
        let inner = &call[4..];
        let end = close(inner)?;
        let (name, other) = match inner[..end].split_once(',') {
            Some((name, other)) => (name.trim(), Some(other)),
            None => (inner[..end].trim(), None),
        };
        let known = match call.starts_with("var(") {
            true => vars
                .get(name)
                .map(|v| &**v)
                .or_else(|| initial.get(name).map(String::as_str)),
            false => other.is_none().then_some("0px"),
        };
        let found = known.and_then(|v| fill(v, vars, initial, depth + 1, budget));
        let found = match (found, other) {
            (Some(found), _) => found,
            (None, Some(other)) => fill(other, vars, initial, depth + 1, budget)?,
            (None, None) => return None,
        };
        *budget = budget.checked_sub(before.len() + found.len() + 1)?;
        out.push_str(before);
        // `var(--a)var(--b)` are two words.
        if out.ends_with(|c: char| c.is_ascii_alphanumeric() || c == ')') {
            out.push(' ');
        }
        out.push_str(&found);
        rest = &inner[end + 1..];
        if rest.starts_with(|c: char| c.is_ascii_alphanumeric()) {
            out.push(' ');
        }
    }
    *budget = budget.checked_sub(rest.len())?;
    out.push_str(rest);
    Some(out)
}

/// Position of the bracket that closes one that is open already.
fn close(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return Some(i),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

/// One space between words, numbers that start with a digit, sums worked out
/// where they can be, and units that styles here know. `root` is `1rem`.
pub fn tidy(value: &str, root: f64) -> String {
    let deepest = value.chars().scan(0usize, |depth, c| {
        match c {
            '(' => *depth += 1,
            ')' => *depth = depth.saturating_sub(1),
            _ => {}
        }
        Some(*depth)
    });
    // Means nothing, and what follows goes into every bracket.
    if deepest.max().is_some_and(|depth| depth > MAX_DEPTH) {
        return String::new();
    }
    let words = split(value, ' ');
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    for word in words {
        let parts = split(word, ',');
        let parts: Vec<String> = parts.iter().map(|part| tidy_word(part, root)).collect();
        out.push(parts.join(","));
    }
    out.join(" ").replace(" ,", ",").trim().to_owned()
}

fn tidy_word(word: &str, root: f64) -> String {
    if word.starts_with(['"', '\'', '#']) || word.to_ascii_lowercase().starts_with("url(") {
        return word.to_owned();
    }
    if let Some((name, rest)) = word.split_once('(') {
        let Some(inner) = rest.strip_suffix(')') else {
            return word.to_owned();
        };
        let lower = name.to_ascii_lowercase();
        if lower == "calc" || lower == "-webkit-calc" {
            if let Some((n, unit)) = Sum::of(inner) {
                return tidy_word(&write(n, unit), root);
            }
        }
        // Signs of a sum need their spaces, which `tidy` keeps.
        let args: Vec<String> = split(inner, ',').iter().map(|a| tidy(a, root)).collect();
        return format!("{lower}({})", args.join(", "));
    }
    let Some((n, unit)) = number(word) else {
        return word.to_owned();
    };
    let unit = unit.to_ascii_lowercase();
    let (n, unit) = match unit.as_str() {
        "dvh" | "svh" | "lvh" | "vb" => (n, "vh"),
        "dvw" | "svw" | "lvw" | "vi" => (n, "vw"),
        "pt" => (n * 4.0 / 3.0, "px"),
        "rem" if root != 16.0 => (n * root, "px"),
        unit => (n, unit),
    };
    write(n, unit)
}

/// A number and what follows it.
fn number(word: &str) -> Option<(f64, &str)> {
    let end = word
        .char_indices()
        .find(|(i, c)| !(c.is_ascii_digit() || *c == '.' || (*i == 0 && matches!(c, '-' | '+'))))
        .map_or(word.len(), |(i, _)| i);
    let n = word[..end].parse::<f64>().ok()?;
    let unit = &word[end..];
    let is_unit = unit == "%" || unit.bytes().all(|b| b.is_ascii_alphabetic());
    (n.is_finite() && is_unit).then_some((n, unit))
}

fn write(n: f64, unit: &str) -> String {
    let n = (n.clamp(-99_999.0, 99_999.0) * 10_000.0).round() / 10_000.0;
    // Not `-0`.
    let n = if n == 0.0 { 0.0 } else { n };
    format!("{n}{unit}")
}

pub fn write_px(n: f64) -> String {
    write((n * 100.0).round() / 100.0, "px")
}

/// `calc(…)` whose parts all have the same unit.
struct Sum<'a> {
    rest: &'a str,
}

impl<'a> Sum<'a> {
    fn of(inner: &'a str) -> Option<(f64, &'a str)> {
        if inner.matches('(').count() > MAX_DEPTH {
            return None;
        }
        let mut sum = Sum { rest: inner };
        let out = sum.add()?;
        (sum.rest.trim().is_empty() && out.0.is_finite()).then_some(out)
    }

    fn sign(&mut self, signs: [char; 2]) -> Option<char> {
        let rest = self.rest.trim_start();
        let c = rest.chars().next().filter(|c| signs.contains(c))?;
        self.rest = &rest[1..];
        Some(c)
    }

    fn add(&mut self) -> Option<(f64, &'a str)> {
        let (mut n, mut unit) = self.multiply()?;
        while let Some(sign) = self.sign(['+', '-']) {
            let (m, other) = self.multiply()?;
            if unit != other {
                match (n == 0.0, m == 0.0) {
                    (true, _) => unit = other,
                    (_, true) => {}
                    _ => return None,
                }
            }
            n += if sign == '+' { m } else { -m };
        }
        Some((n, unit))
    }

    fn multiply(&mut self) -> Option<(f64, &'a str)> {
        let (mut n, mut unit) = self.value()?;
        while let Some(sign) = self.sign(['*', '/']) {
            let (m, other) = self.value()?;
            if sign == '/' {
                if !other.is_empty() || m == 0.0 {
                    return None;
                }
                n /= m;
                continue;
            }
            n *= m;
            unit = match (unit, other) {
                (unit, "") => unit,
                ("", unit) => unit,
                _ => return None,
            };
        }
        Some((n, unit))
    }

    fn value(&mut self) -> Option<(f64, &'a str)> {
        let rest = self.rest.trim_start();
        let inner = rest
            .strip_prefix("calc(")
            .or_else(|| rest.strip_prefix('('));
        if let Some(inner) = inner {
            self.rest = inner;
            let out = self.add()?;
            self.rest = self.rest.trim_start().strip_prefix(')')?;
            return Some(out);
        }
        if let Some(after) = rest.strip_prefix("infinity") {
            self.rest = after;
            return Some((9999.0, ""));
        }
        let end = rest
            .char_indices()
            .find(|(i, c)| match c {
                '-' | '+' => *i > 0,
                c => !(c.is_ascii_alphanumeric() || matches!(c, '.' | '%')),
            })
            .map_or(rest.len(), |(i, _)| i);
        self.rest = &rest[end..];
        number(&rest[..end])
    }
}

/// A length in pixels, if it is one that does not depend on the window.
/// `base` is the size of the letters.
pub fn px(value: &str, base: f64) -> Option<f64> {
    let (n, unit) = number(value)?;
    match unit {
        "px" => Some(n),
        "rem" => Some(n * 16.0),
        "em" => Some(n * base),
        "%" => Some(n / 100.0 * base),
        "" if n == 0.0 => Some(0.0),
        _ => None,
    }
}

pub fn font_size(value: &str, base: f64) -> Option<String> {
    let size = match value {
        "xx-small" => 9.0,
        "x-small" => 10.0,
        "small" => 13.0,
        "medium" => 16.0,
        "large" => 18.0,
        "x-large" => 24.0,
        "xx-large" => 32.0,
        "smaller" => base / 1.2,
        "larger" => base * 1.2,
        value if value.ends_with("rem") || value.ends_with("px") => return None,
        value => px(value, base)?,
    };
    Some(write_px(size))
}

const LINES: [&str; 8] = [
    "solid", "dashed", "dotted", "double", "none", "hidden", "groove", "ridge",
];

/// Splits a property into single ones. `false` when nothing here knows it and
/// somebody may miss it.
pub fn expand(name: &str, value: &str, set: &mut dyn FnMut(&str, &str)) -> bool {
    let words = split(value, ' ');
    let wide = matches!(
        value.to_ascii_lowercase().as_str(),
        "inherit" | "initial" | "unset" | "revert" | "revert-layer"
    );
    let mut sides = |names: [String; 4]| {
        let at = |i: usize| words.get(i).copied();
        let top = at(0).unwrap_or("0");
        let right = at(1).unwrap_or(top);
        let bottom = at(2).unwrap_or(top);
        let left = at(3).unwrap_or(right);
        for (name, value) in names.iter().zip([top, right, bottom, left]) {
            set(name, value);
        }
    };
    let around = |prefix: &str, suffix: &str| {
        ["top", "right", "bottom", "left"].map(|side| format!("{prefix}{side}{suffix}"))
    };
    match name {
        "margin" | "padding" => sides(around(&format!("{name}-"), "")),
        "inset" => sides(around("", "")),
        "border-width" | "border-style" | "border-color" => {
            sides(around("border-", &name["border".len()..]));
        }
        "border-radius" | "-webkit-border-radius" => {
            // The second radius of an oval corner.
            let words = split(split(value, '/')[0], ' ');
            let at = |i: usize| words.get(i).copied();
            let a = at(0).unwrap_or("0");
            let (b, c) = (at(1).unwrap_or(a), at(2).unwrap_or(a));
            let corners = [
                ("top-left", a),
                ("top-right", b),
                ("bottom-right", c),
                ("bottom-left", at(3).unwrap_or(b)),
            ];
            for (corner, value) in corners {
                set(&format!("border-{corner}-radius"), value);
            }
        }
        "border"
        | "border-top"
        | "border-right"
        | "border-bottom"
        | "border-left"
        | "border-inline"
        | "border-block"
        | "border-inline-start"
        | "border-inline-end"
        | "border-block-start"
        | "border-block-end" => {
            let (mut width, mut style, mut color) = ("3px", "none", "currentcolor".to_owned());
            if wide {
                (width, style, color) = (value, value, value.to_owned());
            }
            for word in words.iter().filter(|_| !wide) {
                match *word {
                    word if LINES.contains(&word) => style = word,
                    "thin" => width = "1px",
                    "medium" => width = "3px",
                    "thick" => width = "5px",
                    word if number(word).is_some() || word.starts_with("calc(") => width = word,
                    word => color = word.to_owned(),
                }
            }
            for side in sides_of(&name["border".len()..]) {
                set(&format!("border-{side}-width"), width);
                set(&format!("border-{side}-style"), style);
                set(&format!("border-{side}-color"), &color);
            }
        }
        "gap" | "grid-gap" => {
            let row = words.first().copied().unwrap_or("0");
            set("row-gap", row);
            set("column-gap", words.get(1).copied().unwrap_or(row));
        }
        "grid-row-gap" => set("row-gap", value),
        "grid-column-gap" | "-webkit-column-gap" => set("column-gap", value),
        "overflow" => {
            let x = words.first().copied().unwrap_or("visible");
            set("overflow-x", x);
            set("overflow-y", words.get(1).copied().unwrap_or(x));
        }
        "flex" | "-webkit-flex" => {
            let (grow, shrink, basis) = match words.as_slice() {
                _ if wide => (value, value, value),
                ["none"] => ("0", "0", "auto"),
                ["auto"] => ("1", "1", "auto"),
                [a] if number(a).is_some_and(|(_, unit)| unit.is_empty()) => (*a, "1", "0%"),
                [basis] => ("1", "1", *basis),
                [a, b] if number(b).is_some_and(|(_, unit)| unit.is_empty()) => (*a, *b, "0%"),
                [a, basis] => (*a, "1", *basis),
                [a, b, basis, ..] => (*a, *b, *basis),
                [] => return true,
            };
            set("flex-grow", grow);
            set("flex-shrink", shrink);
            set("flex-basis", basis);
        }
        "flex-flow" => {
            for word in &words {
                let is_wrap = word.contains("wrap");
                set(
                    if is_wrap {
                        "flex-wrap"
                    } else {
                        "flex-direction"
                    },
                    word,
                );
            }
        }
        "place-items" => {
            let first = words.first().copied().unwrap_or("stretch");
            set("align-items", first);
            set("justify-items", words.get(1).copied().unwrap_or(first));
        }
        "place-content" => {
            let last = words.last().copied().unwrap_or("flex-start");
            set("justify-content", last);
        }
        "place-self" => set("align-self", words.first().copied().unwrap_or("auto")),
        "font" if wide => {
            for name in [
                "font-family",
                "font-size",
                "font-style",
                "font-weight",
                "line-height",
            ] {
                set(name, value);
            }
        }
        "font" => {
            let is_size = |w: &&str| {
                let size = split(w, '/')[0];
                number(size).is_some_and(|(_, unit)| !unit.is_empty())
                    || size.contains('(')
                    || font_size(size, 16.0).is_some()
            };
            let Some(at) = words.iter().position(is_size) else {
                return true;
            };
            set("font-style", "normal");
            set("font-weight", "400");
            for word in &words[..at] {
                match *word {
                    "italic" | "oblique" => set("font-style", word),
                    "bold" | "bolder" | "lighter" => set("font-weight", word),
                    word if word.parse::<u16>().is_ok() => set("font-weight", word),
                    _ => {}
                }
            }
            let size = split(words[at], '/');
            set("font-size", size[0]);
            set("line-height", size.get(1).copied().unwrap_or("normal"));
            set("font-family", &words[at + 1..].join(" "));
        }
        "background" => background(value, wide, set),
        "background-position-x" | "background-position-y" => {}
        "-webkit-background-clip" => set("background-clip", value),
        "-webkit-text-fill-color" => set("text-fill", value),
        "text-decoration" | "text-decoration-line" | "-webkit-text-decoration" => {
            let line = |w: &&&str| matches!(**w, "underline" | "line-through" | "overline");
            let line = words.iter().find(line).copied();
            set(
                "text-decoration",
                if wide { value } else { line.unwrap_or("none") },
            );
        }
        "list-style" => {
            let word = words.iter().find(|w| !matches!(**w, "inside" | "outside"));
            set("list-style-type", word.copied().unwrap_or("disc"));
        }
        "grid-column-start" => set("grid-column", value),
        "grid-row-start" => set("grid-row", value),
        "inline-size" => set("width", value),
        "block-size" => set("height", value),
        "min-inline-size" => set("min-width", value),
        "max-inline-size" => set("max-width", value),
        "min-block-size" => set("min-height", value),
        "max-block-size" => set("max-height", value),
        _ if super::looks::single(name).is_some() => set(name, value),
        _ => {
            for (start, prefix) in [
                ("margin", "margin-"),
                ("padding", "padding-"),
                ("inset", ""),
            ] {
                let Some(rest) = name.strip_prefix(start).filter(|r| r.starts_with('-')) else {
                    continue;
                };
                let names = sides_of(rest);
                for (side, i) in names.iter().zip([0, 1]) {
                    let value = words.get(i).or(words.first()).copied().unwrap_or("0");
                    set(&format!("{prefix}{side}"), value);
                }
                return !names.is_empty();
            }
            if let Some(rest) = name.strip_prefix("border-") {
                if let Some((side, what)) = rest.rsplit_once('-') {
                    let corner = match side {
                        "start-start" => "top-left",
                        "start-end" => "top-right",
                        "end-end" => "bottom-right",
                        "end-start" => "bottom-left",
                        _ => "",
                    };
                    if !corner.is_empty() {
                        set(&format!("border-{corner}-radius"), value);
                        return true;
                    }
                    if matches!(what, "width" | "style" | "color") {
                        let names = sides_of(&format!("-{side}"));
                        for side in &names {
                            set(&format!("border-{side}-{what}"), value);
                        }
                        return !names.is_empty();
                    }
                }
            }
            return is_minor(name);
        }
    }
    true
}

/// The sides that a part of a name such as `-inline` or `-block-start` means,
/// in a language that reads from left to right.
fn sides_of(part: &str) -> Vec<&'static str> {
    match part {
        "" => vec!["top", "right", "bottom", "left"],
        "-top" | "-block-start" => vec!["top"],
        "-right" | "-inline-end" => vec!["right"],
        "-bottom" | "-block-end" => vec!["bottom"],
        "-left" | "-inline-start" => vec!["left"],
        "-inline" => vec!["left", "right"],
        "-block" => vec!["top", "bottom"],
        _ => Vec::new(),
    }
}

/// Properties that nobody misses on a page that stands still, or that only
/// work together with a script.
fn is_minor(name: &str) -> bool {
    const PARTS: [&str; 26] = [
        "-webkit-",
        "-moz-",
        "-ms-",
        "-o-",
        "animation",
        "transition",
        "outline",
        "will-change",
        "user-select",
        "pointer-events",
        "box-sizing",
        "scroll-",
        "scrollbar-",
        "appearance",
        "text-rendering",
        "text-size-adjust",
        "text-wrap",
        "text-underline",
        "text-decoration-",
        "content",
        "vertical-align",
        "font-feature",
        "font-variant",
        "font-variation",
        "font-smooth",
        "tab-size",
    ];
    const NAMES: [&str; 20] = [
        "accent-color",
        "align-content",
        "backface-visibility",
        "background-attachment",
        "background-origin",
        "border-collapse",
        "border-spacing",
        "caret-color",
        "color-scheme",
        "contain",
        "cursor",
        "float",
        "clear",
        "hyphens",
        "isolation",
        "justify-self",
        "list-style-position",
        "resize",
        "speak",
        "touch-action",
    ];
    name == "transition" || PARTS.iter().any(|p| name.starts_with(p)) || NAMES.contains(&name)
}

fn background(value: &str, wide: bool, set: &mut dyn FnMut(&str, &str)) {
    const ALL: [(&str, &str); 6] = [
        ("background-color", "transparent"),
        ("background-image", "none"),
        ("background-position", "0% 0%"),
        ("background-size", "auto"),
        ("background-repeat", "repeat"),
        ("background-clip", "border-box"),
    ];
    if wide {
        ALL.iter().for_each(|(name, _)| set(name, value));
        return;
    }
    let mut images = Vec::new();
    let (mut color, mut clip) = (None, None);
    let mut placed: Option<(String, String, String)> = None;
    for layer in split(value, ',') {
        let (mut place, mut size, mut repeat) = (Vec::new(), Vec::new(), "repeat");
        let mut is_size = false;
        let spaced = split(layer, '/').join(" / ");
        let mut has_picture = false;
        for word in split(&spaced, ' ') {
            let lower = word.to_ascii_lowercase();
            if word == "/" {
                is_size = true;
            } else if lower.starts_with("url(") || lower.contains("gradient(") {
                has_picture = has_picture || lower.starts_with("url(");
                images.push(word.to_owned());
            } else if lower.starts_with("repeat") || lower.starts_with("no-repeat") {
                repeat = word;
            } else if lower == "text" || lower.ends_with("-box") {
                clip = Some(lower);
            } else if matches!(lower.as_str(), "fixed" | "scroll" | "local" | "none") {
            } else if Color::read(word, Some(Color([0.0, 0.0, 0.0, 1.0]))).is_some() {
                color = Some(word.to_owned());
            } else if is_size {
                size.push(word);
            } else {
                place.push(word);
            }
        }
        if has_picture || (placed.is_none() && !size.is_empty()) {
            placed = Some((place.join(" "), size.join(" "), repeat.to_owned()));
        }
    }
    let or = |v: String, other: &str| if v.is_empty() { other.to_owned() } else { v };
    let (place, size, repeat) = placed.unwrap_or_default();
    set(
        "background-color",
        color.as_deref().unwrap_or("transparent"),
    );
    let images = images.join(", ");
    set("background-image", &or(images, "none"));
    set("background-position", &or(place, "0% 0%"));
    set("background-size", &or(size, "auto"));
    set("background-repeat", &or(repeat, "repeat"));
    set("background-clip", clip.as_deref().unwrap_or("border-box"));
}

/// The value as it counts here, or `None` when a browser would pass over it.
pub fn settled(name: &str, value: &str) -> Option<String> {
    let lower = value.to_ascii_lowercase();
    let is_color = name == "color" || name.ends_with("-color") || name == "text-fill";
    let out = match name {
        _ if is_color && lower == "currentcolor" => lower,
        // Mixed with the color of the words, which is known at the end.
        _ if is_color && lower.contains("currentcolor") => {
            Color::read(value, Some(Color([0.0, 0.0, 0.0, 1.0])))?;
            lower
        }
        _ if is_color => Color::read(value, None)?.write(),
        "font-family" | "background-image" | "box-shadow" => value.to_owned(),
        "font-weight" => match lower.as_str() {
            "normal" => "400".into(),
            "bold" => "700".into(),
            _ => lower,
        },
        "display" => match lower.as_str() {
            "table" | "table-row-group" | "table-header-group" | "list-item" | "flow-root"
            | "-webkit-box" => "block".into(),
            "inline-grid" | "-webkit-inline-flex" => "inline-flex".into(),
            "table-row" => "flex".into(),
            "-webkit-flex" | "-ms-flexbox" => "flex".into(),
            "table-cell" => "block".into(),
            "flex" | "grid" | "block" | "inline" | "inline-block" | "inline-flex" | "contents"
            | "none" => lower,
            _ => return None,
        },
        "position" if lower == "-webkit-sticky" => "sticky".into(),
        "align-items" | "align-self" | "justify-items" => match lower.as_str() {
            "normal" | "auto" => "stretch".into(),
            "self-start" => "start".into(),
            "self-end" => "end".into(),
            "left" => "start".into(),
            "right" => "end".into(),
            "first baseline" | "last baseline" => "baseline".into(),
            _ => lower.trim_start_matches("safe ").to_owned(),
        },
        "justify-content" => match lower.as_str() {
            "normal" | "stretch" | "left" => "flex-start".into(),
            "right" => "flex-end".into(),
            _ => lower.trim_start_matches("safe ").to_owned(),
        },
        "letter-spacing" if lower == "normal" => "0".into(),
        "row-gap" | "column-gap" if lower == "normal" => "0".into(),
        "text-align" if lower.ends_with("center") => "center".into(),
        "text-align" if lower == "match-parent" => return None,
        "white-space" if lower == "break-spaces" => "pre-wrap".into(),
        "white-space" if lower == "collapse" => "normal".into(),
        "opacity" => {
            let (n, unit) = number(&lower)?;
            let n = if unit == "%" { n / 100.0 } else { n };
            write(n.clamp(0.0, 1.0), "")
        }
        "max-width" | "max-height" | "min-width" | "min-height" | "width" | "height"
        | "flex-basis" => match lower.as_str() {
            // As wide as what is inside: a block is not told that here.
            "fit-content"
            | "max-content"
            | "min-content"
            | "stretch"
            | "-webkit-fill-available"
            | "content" => return None,
            _ => lower,
        },
        _ => lower,
    };
    Some(out)
}

/// What only comes out once everything else is known.
pub fn finish(
    get: &mut dyn FnMut(&str) -> Option<Arc<str>>,
    current: Option<Color>,
) -> Vec<(&'static str, Option<String>)> {
    let mut out = Vec::new();
    for name in [
        "background-color",
        "border-top-color",
        "border-right-color",
        "border-bottom-color",
        "border-left-color",
    ] {
        if let Some(mixed) = get(name).filter(|v| v.contains('(') && v.contains("currentcolor")) {
            out.push((name, Color::read(&mixed, current).map(Color::write)));
        }
    }
    let image = get("background-image").filter(|v| &**v != "none");
    let image = image.map(|v| recolored(&v, current));
    if get("background-clip").as_deref() == Some("text") {
        // Letters cut out of a gradient get its first color.
        let color = get("text-fill").or_else(|| get("color"));
        let is_clear = color.is_some_and(|c| &*c == "transparent");
        let first = image.as_deref().and_then(first_color);
        if let Some(first) = first.filter(|_| is_clear) {
            out.push(("color", Some(first.write())));
        }
        out.push(("background-image", None));
        out.push(("background-color", None));
    } else if let Some(image) = image {
        out.push(("background-image", Some(image)));
    }
    if let Some(shadow) = get("box-shadow") {
        out.push(("box-shadow", shadows(&shadow, current)));
    }
    // One thing in the middle of a grid.
    if get("display").as_deref() == Some("grid")
        && get("justify-items").as_deref() == Some("center")
        && get("grid-template-columns").is_none_or(|v| &*v == "none")
    {
        out.push(("display", Some("flex".into())));
        out.push(("flex-direction", Some("column".into())));
    }
    out
}

/// Colors inside of a gradient or a shadow, each as styles here write them.
fn recolored(value: &str, current: Option<Color>) -> String {
    let parts = split(value, ',').into_iter().map(|part| {
        let mut words = Vec::new();
        let mut list = split(part, ' ').into_iter();
        while let Some(word) = list.next() {
            if word == "in" {
                // The space that colors are mixed in.
                list.next();
                continue;
            }
            words.push(match Color::read(word, current) {
                Some(color) => color.write(),
                None => match word.split_once('(') {
                    Some((name, rest)) if name.ends_with("gradient") => {
                        let inner = rest.strip_suffix(')').unwrap_or(rest);
                        let inner = recolored(inner, current);
                        let inner = inner.trim_start_matches([',', ' ']);
                        format!("{name}({inner})")
                    }
                    _ => word.to_owned(),
                },
            });
        }
        words.join(" ")
    });
    parts.collect::<Vec<_>>().join(", ")
}

fn first_color(image: &str) -> Option<Color> {
    let (_, inner) = image.split_once('(')?;
    let parts = split(inner.strip_suffix(')').unwrap_or(inner), ',');
    let words = parts.into_iter().flat_map(|part| split(part, ' '));
    let mut colors = words.filter_map(|word| Color::read(word, None));
    colors.find(|c| c.alpha() > 0.5)
}

/// Shadows that can be seen. `None` when there is none.
fn shadows(value: &str, current: Option<Color>) -> Option<String> {
    let seen = split(value, ',').into_iter().filter_map(|layer| {
        let mut color = current.map(Color::write);
        let (mut inset, mut sizes) = ("", Vec::new());
        for word in split(layer, ' ') {
            match Color::read(word, current) {
                Some(c) if c.alpha() <= 0.0 => return None,
                Some(c) => color = Some(c.write()),
                None if word == "inset" => inset = "inset ",
                None => sizes.push(word),
            }
        }
        let is_there = sizes
            .iter()
            .any(|s| number(s).is_none_or(|(n, _)| n != 0.0));
        let known = (2..=4).contains(&sizes.len()) && is_there;
        known.then(|| format!("{inset}{} {}", sizes.join(" "), color.unwrap_or_default()))
    });
    let seen: Vec<String> = seen.collect();
    (!seen.is_empty()).then(|| seen.join(", "))
}

/// The same thing in the words that a style here accepts.
pub fn sayable(name: &str, value: &str) -> String {
    match (name, value) {
        ("line-height", "normal") => "1.2".into(),
        ("min-width" | "min-height", "0") => "0".into(),
        ("background-image", "none") => "linear-gradient(transparent, transparent)".into(),
        ("text-align", "start") => "left".into(),
        // Pictures become blocks of their own.
        ("background-image", v) if v.contains("url(") => {
            let layers = split(v, ',').into_iter().map(str::trim);
            let layers = layers.filter(|l| !l.starts_with("url("));
            layers.collect::<Vec<_>>().join(", ")
        }
        _ => value.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(list: &[(&str, &str)]) -> BTreeMap<String, Arc<str>> {
        let list = list.iter();
        list.map(|(k, v)| ((*k).to_owned(), Arc::from(*v)))
            .collect()
    }

    #[test]
    fn variables_are_filled_in_and_end() {
        let known = vars(&[
            ("--a", "1px"),
            ("--b", "calc(var(--a) * 2)"),
            ("--empty", ""),
            ("--loop", "var(--loop)"),
            ("--x", "var(--y)"),
            ("--y", "var(--x, red)"),
        ]);
        let initial = BTreeMap::from([("--i".to_owned(), "7px".to_owned())]);
        let fill = |v: &str| filled(v, &known, &initial);
        assert_eq!(fill("var(--a) solid").as_deref(), Some("1px solid"));
        assert_eq!(fill("var(--b)").as_deref(), Some("calc(1px * 2)"));
        assert_eq!(fill("var(--i)").as_deref(), Some("7px"));
        assert_eq!(fill("var(--no, 3px)").as_deref(), Some("3px"));
        assert_eq!(fill("var(--no,)0 1px").as_deref(), Some("0 1px"));
        assert_eq!(
            fill("var(--no, var(--no, rgb(1, 2, 3)))").as_deref(),
            Some("rgb(1, 2, 3)")
        );
        assert_eq!(fill("env(safe-area-inset-top)").as_deref(), Some("0px"));
        assert_eq!(fill("var(--no)"), None);
        assert_eq!(fill("var(--loop)"), None);
        assert_eq!(fill("var(--a"), None);
        let many: Vec<(String, String)> = (0..40)
            .map(|i| (format!("--v{i}"), format!("var(--v{0}) var(--v{0})", i + 1)))
            .collect();
        let many: Vec<(&str, &str)> = many.iter().map(|(a, b)| (&**a, &**b)).collect();
        assert_eq!(filled("var(--v0)", &vars(&many), &initial), None);
    }

    #[test]
    fn sums_and_units_become_plain_lengths() {
        for (raw, want) in [
            ("calc(.25rem*4)", "1rem"),
            ("calc(calc(1px + 2px) * -2)", "-6px"),
            ("calc(100% - 3rem)", "calc(100% - 3rem)"),
            ("min(1120px, 100% - 3rem)", "min(1120px, 100% - 3rem)"),
            ("calc(infinity*1px)", "9999px"),
            ("calc(1px / 0)", "calc(1px / 0)"),
            ("0  .5em", "0 0.5em"),
            ("100dvh", "100vh"),
            ("-.02em", "-0.02em"),
            ("repeat(3, minmax(0, 1fr))", "repeat(3, minmax(0, 1fr))"),
            ("calc(1.75/1.125)", "1.5556"),
            ("\"Two  Words\", serif", "\"Two  Words\", serif"),
        ] {
            assert_eq!(tidy(raw, 16.0), want, "{raw}");
        }
        assert_eq!(tidy("1.6rem", 10.0), "16px");
        let _ = tidy(&"calc(".repeat(3000), 16.0);
        let _ = tidy(&format!("{}1{}", "calc(".repeat(60), ")".repeat(60)), 16.0);
    }

    #[test]
    fn properties_that_say_many_things_are_taken_apart() {
        let told = |name: &str, value: &str| {
            let mut out = Vec::new();
            expand(name, value, &mut |n, v| out.push(format!("{n}:{v}")));
            out.join(";")
        };
        assert_eq!(
            told("margin", "0 auto 32px"),
            "margin-top:0;margin-right:auto;margin-bottom:32px;margin-left:auto"
        );
        assert_eq!(
            told("padding-inline", "1px 2px"),
            "padding-left:1px;padding-right:2px"
        );
        assert_eq!(told("inset-inline", "0"), "left:0;right:0");
        assert_eq!(
            told("border-bottom", "1px solid rgb(1 2 3)"),
            "border-bottom-width:1px;border-bottom-style:solid;border-bottom-color:rgb(1 2 3)"
        );
        assert_eq!(told("flex", "1"), "flex-grow:1;flex-shrink:1;flex-basis:0%");
        assert_eq!(
            told("font", "700 1rem/1.5 \"A B\", serif"),
            "font-style:normal;font-weight:400;font-weight:700;font-size:1rem;line-height:1.5;\
             font-family:\"A B\", serif"
        );
        assert_eq!(
            told("background", "url(\"/a.png\") center/cover no-repeat, #fff"),
            "background-color:#fff;background-image:url(\"/a.png\");background-position:center;\
             background-size:cover;background-repeat:no-repeat;background-clip:border-box"
        );
        assert!(!expand("zoom", "1", &mut |_, _| {}));
        assert!(expand("-webkit-font-smoothing", "auto", &mut |_, _| {}));
    }

    #[test]
    fn letters_cut_out_of_a_gradient_stay_readable() {
        let own = vars(&[
            (
                "background-image",
                "linear-gradient(90deg, oklch(1 0 0), #000)",
            ),
            ("background-clip", "text"),
            ("color", "transparent"),
        ]);
        let done = finish(&mut |n| own.get(n).cloned(), None);
        assert_eq!(done[0], ("color", Some("#ffffff".into())));
        assert_eq!(done[1], ("background-image", None));
    }

    #[test]
    fn shadows_nobody_sees_are_left_out() {
        assert_eq!(shadows("0 0 #0000, 0 0 #0000", None), None);
        assert_eq!(shadows("none", None), None);
        assert_eq!(
            shadows("0 0 #0000, 0 1px 2px 0 rgb(0 0 0/.05)", None).as_deref(),
            Some("0 1px 2px 0 rgba(0, 0, 0, 0.05)")
        );
    }
}
