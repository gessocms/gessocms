//! Pages whose style is written by a script while they load, from class names
//! such as `px-4 md:flex`. Nobody runs that script here, so this writes the
//! same rules for the names that a page uses.
//!
//! The names, sizes and colors are those of Tailwind CSS 3 (MIT License,
//! copyright Tailwind Labs, Inc.). The colors are in `tailwind.json`.

use super::html::{raw_text, Child, Element};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// Different names on one page.
const MAX_NAMES: usize = 3000;

/// What the script starts with: no margins, no marks, no sizes of its own.
const START: &str = "*{border:0 solid #e5e7eb}html{line-height:1.5;font-family:ui-sans-serif,\
system-ui,sans-serif}body,blockquote,dl,dd,h1,h2,h3,h4,h5,h6,hr,figure,p,pre{margin:0}\
h1,h2,h3,h4,h5,h6{font-size:inherit;font-weight:inherit}a{color:inherit;text-decoration:inherit}\
b,strong{font-weight:bolder}ol,ul,menu{list-style:none;margin:0;padding:0}\
button{font-family:inherit;font-size:100%;font-weight:inherit;line-height:inherit;color:inherit;\
letter-spacing:inherit;padding:0;background-color:transparent;text-transform:none}\
img,svg,video,iframe{display:block}img,video{max-width:100%;height:auto}[hidden]{display:none}";

const WINDOWS: [(&str, u32); 5] = [
    ("sm", 640),
    ("md", 768),
    ("lg", 1024),
    ("xl", 1280),
    ("2xl", 1536),
];

/// The stylesheet that the script of a page would write, if it has one.
pub fn written(root: &Element) -> Option<String> {
    let mut page = Page::default();
    page.read(root);
    if !page.has_script {
        return None;
    }
    let own = page.config.as_deref().map(own_colors).unwrap_or_default();
    // In the order that the script writes them: first what every width shares.
    let mut parts: Vec<(usize, usize, String)> = Vec::new();
    for name in &page.names {
        parts.extend(rule(name, &own));
    }
    parts.sort();
    let mut out = String::from(START);
    if page.names.contains("container") {
        out.push_str(".container{width:100%}");
        for (_, px) in WINDOWS {
            out.push_str(&format!(
                "@media(min-width:{px}px){{.container{{max-width:{px}px}}}}"
            ));
        }
    }
    parts.iter().for_each(|(.., rule)| out.push_str(rule));
    Some(out)
}

#[derive(Default)]
struct Page {
    has_script: bool,
    config: Option<String>,
    names: BTreeSet<String>,
}

impl Page {
    fn read(&mut self, el: &Element) {
        if el.tag == "script" {
            let src = el.attrs.get("src").map(String::as_str).unwrap_or_default();
            let known = ["cdn.tailwindcss.com", "@tailwindcss/browser"];
            self.has_script = self.has_script || known.iter().any(|k| src.contains(k));
            let code = raw_text(el);
            if code.contains("tailwind.config") {
                self.config = Some(code);
            }
        }
        for class in el
            .attrs
            .get("class")
            .iter()
            .flat_map(|c| c.split_whitespace())
        {
            if self.names.len() < MAX_NAMES {
                self.names.insert(class.to_owned());
            }
        }
        for child in &el.children {
            if let Child::Element(e) = child {
                self.read(e);
            }
        }
    }
}

type Colors = BTreeMap<String, String>;

/// `colors: { brand: '#e11d48', night: { DEFAULT: '#000', light: '#111' } }`,
/// read as text. The script it stands in is never run.
fn own_colors(code: &str) -> Colors {
    let mut out = Colors::new();
    let Some((_, code)) = code.split_once("colors") else {
        return out;
    };
    let Some(open) = code.find('{') else {
        return out;
    };
    let mut path: Vec<String> = Vec::new();
    let mut last: Option<String> = None;
    let mut chars = code[open + 1..].char_indices().peekable();
    let code = &code[open + 1..];
    let mut is_value = false;
    while let Some((i, c)) = chars.next() {
        let word = match c {
            '\'' | '"' | '`' => {
                let rest = &code[i + 1..];
                let Some(end) = rest.find(c) else { break };
                while chars.next_if(|(at, _)| *at <= i + 1 + end).is_some() {}
                rest[..end].to_owned()
            }
            c if c.is_ascii_alphanumeric() => {
                let rest = &code[i..];
                let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'));
                let end = end.unwrap_or(rest.len());
                while chars.next_if(|(at, _)| *at < i + end).is_some() {}
                rest[..end].to_owned()
            }
            '{' => {
                path.push(last.take().unwrap_or_default());
                is_value = false;
                continue;
            }
            '}' if path.pop().is_none() => break,
            ':' => {
                is_value = true;
                continue;
            }
            ',' | '}' => {
                is_value = false;
                continue;
            }
            _ => continue,
        };
        if !is_value {
            last = Some(word);
        } else if let Some(name) = last.take() {
            let mut name = [path.as_slice(), &[name]].concat();
            name.retain(|part| part != "DEFAULT" && !part.is_empty());
            out.insert(name.join("-"), word);
        }
    }
    out
}

fn color(name: &str, own: &Colors) -> Option<String> {
    static PALETTE: LazyLock<BTreeMap<String, String>> = LazyLock::new(|| {
        serde_json::from_str(include_str!("tailwind.json")).expect("tailwind.json holds colors")
    });
    const STEPS: [&str; 11] = [
        "50", "100", "200", "300", "400", "500", "600", "700", "800", "900", "950",
    ];
    let (name, alpha) = match name.split_once('/') {
        Some((name, alpha)) => (name, Some(alpha)),
        None => (name, None),
    };
    let found = match name {
        "white" => "#ffffff".to_owned(),
        "black" => "#000000".to_owned(),
        "transparent" => "transparent".to_owned(),
        "current" => "currentcolor".to_owned(),
        name if own.contains_key(name) => own[name].clone(),
        name if bracket(name).is_some() => {
            let raw = bracket(name)?;
            super::color::Color::read(&raw, None)?.write()
        }
        name => {
            let (family, step) = name.rsplit_once('-')?;
            let at = STEPS.iter().position(|s| *s == step)?;
            format!("#{}", PALETTE.get(family)?.split(' ').nth(at)?)
        }
    };
    let Some(alpha) = alpha else {
        return Some(found);
    };
    let alpha = match bracket(alpha) {
        Some(alpha) => alpha.parse::<f64>().ok()?,
        None => alpha.parse::<f64>().ok()? / 100.0,
    };
    let mut color = super::color::Color::read(&found, None)?;
    color.0[3] = alpha.clamp(0.0, 1.0);
    Some(color.write())
}

/// `[32px]`, with `_` for a space. Nothing that could end a declaration.
fn bracket(raw: &str) -> Option<String> {
    let inner = raw.strip_prefix('[')?.strip_suffix(']')?;
    let is_ok = !inner.is_empty() && !inner.contains(['{', '}', ';', '<', '\\', '"', '\'']);
    is_ok.then(|| inner.replace('_', " "))
}

/// Where the rule stands, and the rule.
fn rule(name: &str, own: &Colors) -> Option<(usize, usize, String)> {
    let (mut windows, mut state, mut dark) = ((0, String::new()), "", false);
    let mut rest = name;
    // A colon in brackets belongs to the value.
    while let Some((before, after)) = rest.split_once(':').filter(|(b, _)| !b.contains('[')) {
        let window = |n: &str| WINDOWS.iter().position(|(name, _)| *name == n);
        if let Some(i) = window(before) {
            windows = (i + 1, format!("(min-width:{}px)", WINDOWS[i].1));
        } else if let Some(i) = before.strip_prefix("max-").and_then(window) {
            windows = (
                WINDOWS.len() + 1,
                format!("(max-width:{}px)", WINDOWS[i].1 - 1),
            );
        } else {
            match before {
                "hover" => state = ":hover",
                "focus" | "focus-visible" => state = ":focus-visible",
                "first" => state = ":first-child",
                "last" => state = ":last-child",
                "odd" => state = ":nth-child(odd)",
                "even" => state = ":nth-child(even)",
                "dark" => dark = true,
                _ => return None,
            }
        }
        rest = after;
    }
    if dark {
        return None;
    }
    let (rest, important) = match rest.strip_prefix('!') {
        Some(rest) => (rest, "!important"),
        None => (rest, ""),
    };
    let (order, between, decls) = said(rest, own)?;
    let mut class = String::from(".");
    for c in name.chars() {
        if !(c.is_ascii_alphanumeric() || c == '-' || c == '_')
            || (class.len() == 1 && !c.is_ascii_alphabetic())
        {
            class.push_str(&format!("\\{:x} ", u32::from(c)));
        } else {
            class.push(c);
        }
    }
    let between = if between { ">*+*" } else { "" };
    let decls: Vec<String> = decls.iter().map(|d| format!("{d}{important}")).collect();
    let rule = format!("{class}{state}{between}{{{}}}", decls.join(";"));
    let rule = match windows.1.as_str() {
        "" => rule,
        query => format!("@media{query}{{{rule}}}"),
    };
    Some((windows.0, order, rule))
}

/// `4` is `1rem`.
fn space(raw: &str, minus: bool) -> Option<String> {
    let sign = if minus { "-" } else { "" };
    match raw {
        "px" => Some(format!("{sign}1px")),
        "full" => Some(format!("{sign}100%")),
        "auto" if !minus => Some("auto".into()),
        raw => {
            if let Some(value) = bracket(raw) {
                return Some(format!("{sign}{value}"));
            }
            if let Some((a, b)) = raw.split_once('/') {
                let (a, b) = (a.parse::<f64>().ok()?, b.parse::<f64>().ok()?);
                return (b > 0.0).then(|| format!("{sign}{:.4}%", a / b * 100.0));
            }
            let n = raw
                .parse::<f64>()
                .ok()
                .filter(|n| (0.0..=1000.0).contains(n))?;
            Some(format!("{sign}{}rem", n / 4.0))
        }
    }
}

/// Order, whether it is about the space between children, and declarations.
fn said(name: &str, own: &Colors) -> Option<(usize, bool, Vec<String>)> {
    if let Some(decls) = whole(name) {
        let order = usize::from(name.starts_with("leading") || name.starts_with("tracking"));
        return Some((order * 6, false, vec![decls.to_owned()]));
    }
    let (minus, name) = match name.strip_prefix('-') {
        Some(name) => (true, name),
        None => (false, name),
    };
    // From the longest name of a kind to the shortest.
    let cuts: Vec<usize> = name.match_indices('-').map(|(i, _)| i).collect();
    for cut in cuts.into_iter().rev() {
        let (kind, value) = (&name[..cut], &name[cut + 1..]);
        if value.contains(']') != value.contains('[') {
            continue;
        }
        if let Some((order, between, decls)) = part(kind, value, minus, own) {
            return Some((order, between, decls));
        }
    }
    None
}

fn part(kind: &str, value: &str, minus: bool, own: &Colors) -> Option<(usize, bool, Vec<String>)> {
    const WIDTHS: [(&str, u32); 11] = [
        ("xs", 20),
        ("sm", 24),
        ("md", 28),
        ("lg", 32),
        ("xl", 36),
        ("2xl", 42),
        ("3xl", 48),
        ("4xl", 56),
        ("5xl", 64),
        ("6xl", 72),
        ("7xl", 80),
    ];
    const LETTERS: [(&str, &str, &str); 13] = [
        ("xs", "0.75rem", "1rem"),
        ("sm", "0.875rem", "1.25rem"),
        ("base", "1rem", "1.5rem"),
        ("lg", "1.125rem", "1.75rem"),
        ("xl", "1.25rem", "1.75rem"),
        ("2xl", "1.5rem", "2rem"),
        ("3xl", "1.875rem", "2.25rem"),
        ("4xl", "2.25rem", "2.5rem"),
        ("5xl", "3rem", "1"),
        ("6xl", "3.75rem", "1"),
        ("7xl", "4.5rem", "1"),
        ("8xl", "6rem", "1"),
        ("9xl", "8rem", "1"),
    ];
    let one = |order: usize, decl: String| Some((order, false, vec![decl]));
    let all = |order: usize, names: &[&str], value: String| {
        let decls = names.iter().map(|n| format!("{n}:{value}")).collect();
        Some((order, false, decls))
    };
    // General before special, so that `pt-0` wins over `p-6`.
    let sides = |what: &str, side: &str, value: String| {
        let (order, sides): (usize, &[&str]) = match side {
            "" => return one(1, format!("{what}:{value}")),
            "x" => (2, &["left", "right"]),
            "y" => (2, &["top", "bottom"]),
            "t" => (3, &["top"]),
            "r" | "e" => (3, &["right"]),
            "b" => (3, &["bottom"]),
            "l" | "s" => (3, &["left"]),
            _ => return None,
        };
        let names: Vec<String> = sides.iter().map(|s| format!("{what}-{s}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        all(order, &names, value)
    };
    let count = || bracket(value).or_else(|| Some(value.parse::<u16>().ok()?.to_string()));
    match kind {
        "p" | "px" | "py" | "pt" | "pr" | "pb" | "pl" | "ps" | "pe" if !minus => {
            sides("padding", &kind[1..], space(value, false)?)
        }
        "m" | "mx" | "my" | "mt" | "mr" | "mb" | "ml" | "ms" | "me" => {
            sides("margin", &kind[1..], space(value, minus)?)
        }
        "inset" => one(1, format!("inset:{}", space(value, minus)?)),
        "inset-x" => all(2, &["left", "right"], space(value, minus)?),
        "inset-y" => all(2, &["top", "bottom"], space(value, minus)?),
        "top" | "right" | "bottom" | "left" => one(3, format!("{kind}:{}", space(value, minus)?)),
        "space-x" => Some((
            4,
            true,
            vec![format!("margin-left:{}", space(value, minus)?)],
        )),
        "space-y" => Some((
            4,
            true,
            vec![format!("margin-top:{}", space(value, minus)?)],
        )),
        "gap" => one(1, format!("gap:{}", space(value, false)?)),
        "gap-x" => one(2, format!("column-gap:{}", space(value, false)?)),
        "gap-y" => one(2, format!("row-gap:{}", space(value, false)?)),
        "w" | "h" | "size" | "min-w" | "min-h" | "max-h" | "max-w" => {
            let named = WIDTHS.iter().find(|(name, _)| *name == value);
            let value = match (kind, value, named) {
                (_, "screen", _) => if kind.ends_with('h') {
                    "100vh"
                } else {
                    "100vw"
                }
                .into(),
                ("h" | "min-h" | "max-h", "dvh" | "svh" | "lvh", _) => "100vh".into(),
                (_, "none", _) => "none".into(),
                ("max-w", "prose", _) => "65ch".into(),
                ("max-w", value, _) if value.starts_with("screen-") => {
                    let name = &value["screen-".len()..];
                    let found = WINDOWS.iter().find(|(n, _)| *n == name)?;
                    format!("{}px", found.1)
                }
                ("max-w" | "w", _, Some((_, rem))) => format!("{rem}rem"),
                (_, value, _) => space(value, false)?,
            };
            let names: &[&str] = match kind {
                "w" => &["width"],
                "h" => &["height"],
                "size" => &["width", "height"],
                "min-w" => &["min-width"],
                "min-h" => &["min-height"],
                "max-h" => &["max-height"],
                _ => &["max-width"],
            };
            all(1, names, value)
        }
        "text" => {
            let (size, line) = value.split_once('/').unwrap_or((value, ""));
            if let Some((_, size, usual)) = LETTERS.iter().find(|(name, ..)| *name == size) {
                let line = space(line, false).unwrap_or_else(|| (*usual).to_owned());
                return Some((
                    5,
                    false,
                    vec![format!("font-size:{size}"), format!("line-height:{line}")],
                ));
            }
            if let Some(color) = color(value, own) {
                return one(5, format!("color:{color}"));
            }
            one(5, format!("font-size:{}", bracket(value)?))
        }
        "leading" => one(6, format!("line-height:{}", space(value, false)?)),
        "tracking" => one(6, format!("letter-spacing:{}", bracket(value)?)),
        "bg" => {
            if let Some(url) = bracket(value).filter(|v| v.starts_with("url(")) {
                return one(5, format!("background-image:{url}"));
            }
            one(5, format!("background-color:{}", color(value, own)?))
        }
        "from" => {
            let color = color(value, own)?;
            one(
                5,
                format!("--from:{color};--stops:{color},var(--to,transparent)"),
            )
        }
        "via" => {
            let color = color(value, own)?;
            one(
                6,
                format!("--stops:var(--from,transparent),{color},var(--to,transparent)"),
            )
        }
        "to" => one(5, format!("--to:{}", color(value, own)?)),
        "border" => match color(value, own) {
            Some(color) => one(5, format!("border-color:{color}")),
            None => one(1, format!("border-width:{}", width(value)?)),
        },
        "border-t" | "border-r" | "border-b" | "border-l" | "border-x" | "border-y" => {
            let names: &[&str] = match kind {
                "border-t" => &["border-top"],
                "border-r" => &["border-right"],
                "border-b" => &["border-bottom"],
                "border-l" => &["border-left"],
                "border-x" => &["border-left", "border-right"],
                _ => &["border-top", "border-bottom"],
            };
            let (what, value) = match color(value, own) {
                Some(color) => ("color", color),
                None => ("width", width(value)?),
            };
            let decls = names
                .iter()
                .map(|n| format!("{n}-{what}:{value}"))
                .collect();
            Some((3, false, decls))
        }
        "divide" => Some((
            5,
            true,
            vec![format!("border-color:{}", color(value, own)?)],
        )),
        "ring" => match color(value, own) {
            Some(color) => one(5, format!("--ring:{color}")),
            None => one(
                4,
                format!("box-shadow:0 0 0 {} var(--ring,#3b82f680)", width(value)?),
            ),
        },
        "rounded" => one(1, format!("border-radius:{}", round(value)?)),
        "rounded-t" | "rounded-b" | "rounded-l" | "rounded-r" => {
            let names: &[&str] = match kind {
                "rounded-t" => &["border-top-left-radius", "border-top-right-radius"],
                "rounded-b" => &["border-bottom-left-radius", "border-bottom-right-radius"],
                "rounded-l" => &["border-top-left-radius", "border-bottom-left-radius"],
                _ => &["border-top-right-radius", "border-bottom-right-radius"],
            };
            all(2, names, round(value)?)
        }
        "opacity" => one(5, format!("opacity:{}%", value.parse::<u8>().ok()?)),
        "z" => one(
            5,
            format!("z-index:{}{}", if minus { "-" } else { "" }, count()?),
        ),
        "order" => one(5, format!("order:{}", count()?)),
        "grid-cols" => match value.parse::<u8>() {
            Ok(n) => one(
                1,
                format!("grid-template-columns:repeat({n},minmax(0,1fr))"),
            ),
            Err(_) => one(1, format!("grid-template-columns:{}", bracket(value)?)),
        },
        "grid-rows" => {
            let n = value.parse::<u8>().ok()?;
            one(1, format!("grid-template-rows:repeat({n},minmax(0,1fr))"))
        }
        "col-span" | "row-span" => {
            let name = if kind == "col-span" { "column" } else { "row" };
            match value {
                "full" => one(1, format!("grid-{name}:1 / -1")),
                n => {
                    let n = n.parse::<u8>().ok()?;
                    one(1, format!("grid-{name}:span {n} / span {n}"))
                }
            }
        }
        "col-start" => one(2, format!("grid-column:{}", value.parse::<u8>().ok()?)),
        "aspect" => one(1, format!("aspect-ratio:{}", bracket(value)?)),
        "basis" => one(2, format!("flex-basis:{}", space(value, false)?)),
        "shadow" => one(4, format!("box-shadow:{}", bracket(value)?)),
        "font" => one(
            6,
            format!("font-weight:{}", bracket(value)?.parse::<u16>().ok()?),
        ),
        _ => None,
    }
}

fn width(value: &str) -> Option<String> {
    bracket(value).or_else(|| Some(format!("{}px", value.parse::<u8>().ok()?)))
}

fn round(value: &str) -> Option<String> {
    let known = match value {
        "none" => "0",
        "sm" => "0.125rem",
        "md" => "0.375rem",
        "lg" => "0.5rem",
        "xl" => "0.75rem",
        "2xl" => "1rem",
        "3xl" => "1.5rem",
        "full" => "9999px",
        value => return bracket(value),
    };
    Some(known.into())
}

/// Names that stand for themselves.
fn whole(name: &str) -> Option<&'static str> {
    Some(match name {
        "flex" => "display:flex",
        "inline-flex" => "display:inline-flex",
        "grid" => "display:grid",
        "block" => "display:block",
        "inline-block" => "display:inline-block",
        "inline" => "display:inline",
        "hidden" => "display:none",
        "contents" => "display:contents",
        "relative" => "position:relative",
        "absolute" => "position:absolute",
        "fixed" => "position:fixed",
        "sticky" => "position:sticky",
        "static" => "position:static",
        "flex-row" => "flex-direction:row",
        "flex-row-reverse" => "flex-direction:row-reverse",
        "flex-col" => "flex-direction:column",
        "flex-col-reverse" => "flex-direction:column-reverse",
        "flex-wrap" => "flex-wrap:wrap",
        "flex-nowrap" => "flex-wrap:nowrap",
        "flex-1" => "flex:1 1 0%",
        "flex-auto" => "flex:1 1 auto",
        "flex-none" => "flex:none",
        "grow" | "flex-grow" => "flex-grow:1",
        "grow-0" => "flex-grow:0",
        "shrink" | "flex-shrink" => "flex-shrink:1",
        "shrink-0" | "flex-shrink-0" => "flex-shrink:0",
        "items-start" => "align-items:flex-start",
        "items-center" => "align-items:center",
        "items-end" => "align-items:flex-end",
        "items-baseline" => "align-items:baseline",
        "items-stretch" => "align-items:stretch",
        "self-start" => "align-self:flex-start",
        "self-center" => "align-self:center",
        "self-end" => "align-self:flex-end",
        "self-stretch" => "align-self:stretch",
        "justify-start" => "justify-content:flex-start",
        "justify-center" => "justify-content:center",
        "justify-end" => "justify-content:flex-end",
        "justify-between" => "justify-content:space-between",
        "justify-around" => "justify-content:space-around",
        "justify-evenly" => "justify-content:space-evenly",
        "place-items-center" => "place-items:center",
        "text-left" => "text-align:left",
        "text-center" => "text-align:center",
        "text-right" => "text-align:right",
        "text-justify" => "text-align:justify",
        "uppercase" => "text-transform:uppercase",
        "lowercase" => "text-transform:lowercase",
        "capitalize" => "text-transform:capitalize",
        "normal-case" => "text-transform:none",
        "italic" => "font-style:italic",
        "not-italic" => "font-style:normal",
        "underline" => "text-decoration:underline",
        "line-through" => "text-decoration:line-through",
        "no-underline" => "text-decoration:none",
        "font-thin" => "font-weight:100",
        "font-extralight" => "font-weight:200",
        "font-light" => "font-weight:300",
        "font-normal" => "font-weight:400",
        "font-medium" => "font-weight:500",
        "font-semibold" => "font-weight:600",
        "font-bold" => "font-weight:700",
        "font-extrabold" => "font-weight:800",
        "font-black" => "font-weight:900",
        "font-sans" => "font-family:ui-sans-serif,system-ui,sans-serif",
        "font-serif" => "font-family:ui-serif,Georgia,serif",
        "font-mono" => "font-family:ui-monospace,Menlo,monospace",
        "leading-none" => "line-height:1",
        "leading-tight" => "line-height:1.25",
        "leading-snug" => "line-height:1.375",
        "leading-normal" => "line-height:1.5",
        "leading-relaxed" => "line-height:1.625",
        "leading-loose" => "line-height:2",
        "tracking-tighter" => "letter-spacing:-0.05em",
        "tracking-tight" => "letter-spacing:-0.025em",
        "tracking-normal" => "letter-spacing:0",
        "tracking-wide" => "letter-spacing:0.025em",
        "tracking-wider" => "letter-spacing:0.05em",
        "tracking-widest" => "letter-spacing:0.1em",
        "whitespace-nowrap" => "white-space:nowrap",
        "whitespace-pre-line" => "white-space:pre-line",
        "break-words" => "overflow-wrap:break-word",
        "truncate" => "overflow:hidden;text-overflow:ellipsis;white-space:nowrap",
        "overflow-hidden" => "overflow:hidden",
        "overflow-auto" => "overflow:auto",
        "overflow-x-auto" => "overflow-x:auto",
        "overflow-x-hidden" => "overflow-x:hidden",
        "list-none" => "list-style-type:none",
        "list-disc" => "list-style-type:disc",
        "list-decimal" => "list-style-type:decimal",
        "object-cover" => "object-fit:cover",
        "object-contain" => "object-fit:contain",
        "object-top" => "object-position:top",
        "aspect-square" => "aspect-ratio:1 / 1",
        "aspect-video" => "aspect-ratio:16 / 9",
        "border" => "border-width:1px",
        "border-t" => "border-top-width:1px",
        "border-r" => "border-right-width:1px",
        "border-b" => "border-bottom-width:1px",
        "border-l" => "border-left-width:1px",
        "border-x" => "border-left-width:1px;border-right-width:1px",
        "border-y" => "border-top-width:1px;border-bottom-width:1px",
        "border-none" => "border-style:none",
        "border-dashed" => "border-style:dashed",
        "rounded" => "border-radius:0.25rem",
        "ring" => "box-shadow:0 0 0 3px var(--ring,#3b82f680)",
        "shadow-sm" => "box-shadow:0 1px 2px 0 rgb(0 0 0/.05)",
        "shadow" => "box-shadow:0 1px 3px 0 rgb(0 0 0/.1),0 1px 2px -1px rgb(0 0 0/.1)",
        "shadow-md" => "box-shadow:0 4px 6px -1px rgb(0 0 0/.1),0 2px 4px -2px rgb(0 0 0/.1)",
        "shadow-lg" => "box-shadow:0 10px 15px -3px rgb(0 0 0/.1),0 4px 6px -4px rgb(0 0 0/.1)",
        "shadow-xl" => "box-shadow:0 20px 25px -5px rgb(0 0 0/.1),0 8px 10px -6px rgb(0 0 0/.1)",
        "shadow-2xl" => "box-shadow:0 25px 50px -12px rgb(0 0 0/.25)",
        "shadow-none" => "box-shadow:none",
        "bg-cover" => "background-size:cover",
        "bg-contain" => "background-size:contain",
        "bg-center" => "background-position:center",
        "bg-no-repeat" => "background-repeat:no-repeat",
        "bg-clip-text" => "background-clip:text",
        "bg-gradient-to-t" => "background-image:linear-gradient(to top,var(--stops))",
        "bg-gradient-to-tr" => "background-image:linear-gradient(to top right,var(--stops))",
        "bg-gradient-to-r" => "background-image:linear-gradient(to right,var(--stops))",
        "bg-gradient-to-br" => "background-image:linear-gradient(to bottom right,var(--stops))",
        "bg-gradient-to-b" => "background-image:linear-gradient(to bottom,var(--stops))",
        "bg-gradient-to-bl" => "background-image:linear-gradient(to bottom left,var(--stops))",
        "bg-gradient-to-l" => "background-image:linear-gradient(to left,var(--stops))",
        "bg-gradient-to-tl" => "background-image:linear-gradient(to top left,var(--stops))",
        "visible" => "visibility:visible",
        "invisible" => "visibility:hidden",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::super::html::parse_document;
    use super::*;

    const SCRIPT: &str = r#"<script src="https://cdn.tailwindcss.com"></script>"#;

    /// The rules for the names in `class`, without what a page starts with.
    fn rules(class: &str, config: &str) -> String {
        let html = format!("{SCRIPT}<script>{config}</script><p class=\"{class}\">x</p>");
        let css = written(&parse_document(&html)).unwrap();
        css[START.len()..].to_owned()
    }

    #[test]
    fn only_a_page_with_the_script_gets_a_stylesheet() {
        assert!(written(&parse_document(r#"<p class="px-4">x</p>"#)).is_none());
        assert!(written(&parse_document(SCRIPT)).is_some());
    }

    #[test]
    fn names_say_what_they_say_with_the_script() {
        for (class, want) in [
            ("flex", ".flex{display:flex}"),
            ("px-4", ".px-4{padding-left:1rem;padding-right:1rem}"),
            ("-top-3", ".\\2d top-3{top:-0.75rem}"),
            ("mx-auto", ".mx-auto{margin-left:auto;margin-right:auto}"),
            ("w-1/2", ".w-1\\2f 2{width:50.0000%}"),
            (
                "md:flex",
                "@media(min-width:768px){.md\\3a flex{display:flex}}",
            ),
            ("bg-rose-600", ".bg-rose-600{background-color:#e11d48}"),
            (
                "text-white/50",
                ".text-white\\2f 50{color:rgba(255, 255, 255, 0.5)}",
            ),
            ("space-y-3", ".space-y-3>*+*{margin-top:0.75rem}"),
            (
                "hover:underline",
                ".hover\\3a underline:hover{text-decoration:underline}",
            ),
            ("text-[17px]", ".text-\\5b 17px\\5d {font-size:17px}"),
            ("dark:bg-black", ""),
            ("bg-[url(x);}*{color:red]", ""),
            ("nobody-knows-1", ""),
        ] {
            assert_eq!(rules(class, ""), want, "{class}");
        }
        assert_eq!(
            rules("pt-0 p-6", ""),
            ".p-6{padding:1.5rem}.pt-0{padding-top:0rem}"
        );
    }

    #[test]
    fn colors_of_the_page_are_read_and_nothing_is_run() {
        let config = "tailwind.config = { theme: { extend: { colors: { brand: '#123456', \
                      'deep-sea': \"#001122\", night: { DEFAULT: '#000011', light: '#111122' } }, \
                      spacing: { x: '1' } } } }";
        let colors = own_colors(config);
        let told: Vec<String> = colors.iter().map(|(k, v)| format!("{k}={v}")).collect();
        assert_eq!(
            told,
            [
                "brand=#123456",
                "deep-sea=#001122",
                "night=#000011",
                "night-light=#111122"
            ]
        );
        assert_eq!(
            rules("bg-brand", config),
            ".bg-brand{background-color:#123456}"
        );
        for broken in [
            "",
            "colors",
            "colors:{",
            "colors:{a:'",
            "colors:{a:{b:{",
            "colors:{'é':'ü'}}}}",
        ] {
            let _ = own_colors(broken);
        }
    }
}
