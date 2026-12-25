//! What a program may make of a page.
//!
//! It gets what stands between `<body>` and `</body>`, and gives it back
//! changed. Its answer is taken only if everything in it is known to be
//! harmless: tags that were on the page before, letter by letter, or new ones
//! from a short list, with attributes from a short list. Scripts, styles, forms
//! and whatever comes from elsewhere stay as they are, in their order. So a
//! program can add words, links and boxes, move and remove what is there, and
//! nothing on the page runs or loads that did not before.

use std::collections::HashSet;

/// Elements that a page gets from here as one piece: a browser reads what is
/// in them by other rules.
const WHOLE: &[&str] = &[
    "script",
    "style",
    "iframe",
    "noscript",
    "textarea",
    "title",
    "svg",
    "math",
    "template",
    "object",
    "xmp",
    "noembed",
    "noframes",
    "plaintext",
    "select",
];

/// Tags that stay as they are, in their order.
const FIXED: &[&str] = &[
    "form", "input", "button", "embed", "base", "link", "meta", "audio", "video", "source",
    "track", "body", "html", "head", "frame", "frameset", "param",
];

/// What a program may add.
const NEW: &[&str] = &[
    "a",
    "abbr",
    "article",
    "aside",
    "b",
    "blockquote",
    "br",
    "cite",
    "code",
    "dd",
    "details",
    "div",
    "dl",
    "dt",
    "em",
    "figcaption",
    "figure",
    "footer",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "i",
    "kbd",
    "li",
    "mark",
    "ol",
    "p",
    "pre",
    "q",
    "s",
    "section",
    "small",
    "span",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "th",
    "thead",
    "time",
    "tr",
    "u",
    "ul",
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Piece<'a> {
    Text(&'a str),
    /// `<p class="a">`, with its name in small letters.
    Open(&'a str, &'a str),
    Close(&'a str),
    /// All of an element of [`WHOLE`], or a comment.
    Whole(&'a str),
}

/// Why an answer is not taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Refused(pub String);

fn refuse<T>(why: impl Into<String>) -> Result<T, Refused> {
    Err(Refused(why.into()))
}

/// Where the tag that begins at the start of `html` ends. A `>` in quotes does
/// not end it.
fn end_of_tag(html: &str) -> Option<usize> {
    let mut quote = None;
    for (at, byte) in html.bytes().enumerate() {
        match (quote, byte) {
            (None, b'>') => return Some(at + 1),
            (None, b'"' | b'\'') => quote = Some(byte),
            (Some(open), _) if open == byte => quote = None,
            _ => {}
        }
    }
    None
}

/// The next `<name` or `</name` in `html`.
fn find_tag(html: &str, start: &str, name: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = html[from..].find(start) {
        let at = from + at;
        let rest = &html.as_bytes()[at + start.len()..];
        let has_name = rest.len() > name.len()
            && rest[..name.len()].eq_ignore_ascii_case(name.as_bytes())
            && matches!(
                rest[name.len()],
                b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' | b'/' | b'>'
            );
        if has_name {
            return Some(at);
        }
        from = at + start.len();
    }
    None
}

/// Where the element that begins at the start of `html` ends.
fn end_of_element(html: &str, name: &str) -> Option<usize> {
    let mut at = end_of_tag(html)?;
    if html[..at].ends_with("/>") && matches!(name, "svg" | "math") {
        return Some(at);
    }
    let mut open = 1;
    // A script holds no scripts, a drawing can hold a drawing.
    let nests = matches!(name, "svg" | "math" | "template" | "object");
    while open > 0 {
        let close = at + find_tag(&html[at..], "</", name)?;
        let inner = nests
            .then(|| find_tag(&html[at..close], "<", name))
            .flatten();
        let next = match inner {
            Some(inner) => {
                let inner = at + inner;
                let end = inner + end_of_tag(&html[inner..])?;
                open += usize::from(!html[inner..end].ends_with("/>"));
                end
            }
            None => {
                open -= 1;
                close + end_of_tag(&html[close..])?
            }
        };
        at = next;
    }
    Some(at)
}

fn pieces(html: &str) -> Result<Vec<Piece<'_>>, Refused> {
    let mut out = Vec::new();
    let mut rest = html;
    let cut = || Refused("a tag does not end".to_owned());
    while !rest.is_empty() {
        let Some(at) = rest.find('<') else {
            out.push(Piece::Text(rest));
            break;
        };
        if at > 0 {
            out.push(Piece::Text(&rest[..at]));
            rest = &rest[at..];
        }
        if rest.starts_with("<!--") {
            let end = rest[4..].find("-->").ok_or_else(cut)? + 7;
            // Browsers end these two sooner.
            if rest.starts_with("<!-->") || rest.starts_with("<!--->") {
                return refuse("a comment is not one");
            }
            out.push(Piece::Whole(&rest[..end]));
            rest = &rest[end..];
            continue;
        }
        let closes = rest.starts_with("</");
        let named = &rest[1 + usize::from(closes)..];
        let end = named.find(|c: char| !c.is_ascii_alphanumeric() && c != '-');
        let name = &named[..end.ok_or_else(cut)?];
        if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            return refuse("a < stands where no tag begins");
        }
        let name_ends = matches!(
            named.as_bytes()[name.len()],
            b' ' | b'\t' | b'\n' | b'\r' | b'/' | b'>'
        );
        if !name_ends {
            return refuse("a tag has a strange name");
        }
        let lower = name.to_ascii_lowercase();
        let known = |list: &[&'static str]| list.iter().find(|one| **one == lower).copied();
        let end = match known(WHOLE) {
            Some(name) if !closes => {
                let end = end_of_element(rest, name).ok_or_else(cut)?;
                out.push(Piece::Whole(&rest[..end]));
                end
            }
            Some(name) => return refuse(format!("a </{name}> ends nothing")),
            None => {
                let end = end_of_tag(rest).ok_or_else(cut)?;
                out.push(match closes {
                    true => Piece::Close(name),
                    false => Piece::Open(name, &rest[..end]),
                });
                end
            }
        };
        rest = &rest[end..];
    }
    Ok(out)
}

fn has(list: &[&str], name: &str) -> bool {
    list.iter().any(|one| one.eq_ignore_ascii_case(name))
}

/// `name="value"` of a tag that was not on the page before.
fn attribute(tag: &str, name: &str, value: &str) -> bool {
    let line = value.len() <= 2000 && !value.contains(['<', '>', '"', '\0']);
    let number = value.len() <= 4 && value.bytes().all(|b| b.is_ascii_digit());
    line && match name {
        "class" | "title" | "lang" => true,
        "dir" => matches!(value, "ltr" | "rtl" | "auto"),
        // Another id could stand in the way of a script of the page.
        "id" => value
            .strip_prefix("x-")
            .is_some_and(|rest| !rest.is_empty()),
        "role" => value.bytes().all(|b| b.is_ascii_lowercase()),
        "href" => tag == "a" && is_link(value),
        "rel" => tag == "a",
        "target" => tag == "a" && value == "_blank",
        "datetime" => tag == "time",
        "open" => tag == "details" && value.is_empty(),
        "start" => tag == "ol" && number,
        "colspan" | "rowspan" => matches!(tag, "td" | "th") && number,
        "scope" => tag == "th" && matches!(value, "col" | "row"),
        _ => name
            .strip_prefix("aria-")
            .is_some_and(|rest| !rest.is_empty()),
    }
}

fn is_link(value: &str) -> bool {
    let plain = value.replace("&amp;", "&");
    // Any other way to write a character could hide what the address says.
    let hides = value.replace("&amp;", "").contains('&');
    // Browsers leave these out before they look for a scheme.
    let odd = plain.is_empty() || plain.contains(|c: char| c.is_control() || c.is_whitespace());
    let scheme = plain
        .find([':', '/', '?', '#'])
        .filter(|at| plain[*at..].starts_with(':'));
    let known = scheme.is_none_or(|at| {
        let scheme = plain[..at].to_ascii_lowercase();
        matches!(scheme.as_str(), "https" | "http" | "mailto" | "tel")
    });
    !hides && !odd && known
}

/// Whether a tag may be added: `<name a="b" c="d">` and nothing looser.
fn is_new(name: &str, raw: &str) -> bool {
    if !NEW.contains(&name) {
        return false;
    }
    let Some(mut rest) = raw.strip_prefix('<').and_then(|raw| raw.strip_prefix(name)) else {
        return false;
    };
    let mut seen = HashSet::new();
    loop {
        if rest == ">" {
            return true;
        }
        let Some(next) = rest.strip_prefix(' ') else {
            return false;
        };
        let Some((attr, value)) = next.split_once("=\"") else {
            return false;
        };
        let Some((value, after)) = value.split_once('"') else {
            return false;
        };
        let plain = attr.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
        if !plain || !seen.insert(attr) || !attribute(name, attr, value) {
            return false;
        }
        rest = after;
    }
}

/// Whether `after` may stand on the page in the place of `before`.
pub(super) fn check(before: &str, after: &str) -> Result<(), Refused> {
    if after.len() > before.len() * 2 + 200 * 1024 {
        return refuse("the page would be much longer than before");
    }
    let old = pieces(before).map_err(|Refused(why)| {
        Refused(format!(
            "this page has code of its own that cannot be read: {why}"
        ))
    })?;
    let new = pieces(after)?;
    let fixed = |piece: &Piece<'_>| match piece {
        Piece::Whole(_) => true,
        Piece::Open(name, _) | Piece::Close(name) => has(FIXED, name),
        Piece::Text(_) => false,
    };
    let stays = old.iter().filter(|piece| fixed(piece));
    if !stays.eq(new.iter().filter(|piece| fixed(piece))) {
        return refuse("scripts, styles, forms, drawings and videos have to stay as they are");
    }
    let tags: HashSet<&str> = old
        .iter()
        .filter_map(|piece| match piece {
            Piece::Open(_, raw) => Some(*raw),
            _ => None,
        })
        .collect();
    let names: HashSet<String> = old
        .iter()
        .filter_map(|piece| match piece {
            Piece::Open(name, _) => Some(name.to_ascii_lowercase()),
            _ => None,
        })
        .collect();
    for piece in &new {
        match piece {
            Piece::Open(name, raw) if !tags.contains(raw) && !is_new(name, raw) => {
                let shown: String = raw.chars().take(80).collect();
                return refuse(format!("{shown} cannot be added"));
            }
            Piece::Close(name)
                if !NEW.contains(name) && !names.contains(&name.to_ascii_lowercase()) =>
            {
                return refuse(format!("there is no <{name}> to end"));
            }
            _ => {}
        }
    }
    Ok(())
}

/// What stands before, in and after the body of a page.
pub(super) fn body_of(html: &str) -> Option<(&str, &str, &str)> {
    // What is in the head can have anything in it, also `<body`.
    let head = find_tag(html, "</", "head")?;
    let open = head + find_tag(&html[head..], "<", "body")?;
    let from = open + end_of_tag(&html[open..])?;
    let to = html.rfind("</body>")?;
    (from <= to).then(|| (&html[..from], &html[from..to], &html[to..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<main id="m"><h1 class="t">Soup &amp; bread</h1><p>Hot</p><img src="/media/a.webp" alt="a > b"><svg viewBox="0 0 1 1"><svg><title>x</title></svg><path d="M0"/></svg><form action="/f"><input name="mail"><button>Send</button></form><script src="/menu.js"></script></main>"#;

    fn change(from: &str, to: &str) -> Result<(), Refused> {
        assert!(PAGE.contains(from), "{from}");
        check(PAGE, &PAGE.replacen(from, to, 1))
    }

    #[test]
    fn words_and_plain_tags_can_change() {
        for (from, to) in [
            ("Hot", "Hot and <strong>fresh</strong>"),
            ("<p>Hot</p>", ""),
            (
                "<p>Hot</p>",
                r#"<p class="x"><a href="/a?b=1&amp;c=2" rel="nofollow">more</a></p>"#,
            ),
            (
                "<p>Hot</p>",
                r#"<section id="x-notes" aria-label="Notes"><br></section>"#,
            ),
            ("<h1", r#"<img src="/media/a.webp" alt="a > b"><h1"#),
        ] {
            assert_eq!(change(from, to), Ok(()), "{to}");
        }
    }

    #[test]
    fn nothing_that_runs_or_loads_can_be_added() {
        for to in [
            "<script>go()</script>",
            "<ScRiPt src=//a.example></sCrIpT>",
            r#"<img src="https://a.example/x.gif">"#,
            r#"<p onclick="go()">"#,
            r#"<p style="position:fixed">"#,
            r#"<a href="javascript:go()">"#,
            r#"<a href="java&#115;cript:go()">"#,
            r#"<a href="/a" href="javascript:go()">"#,
            r#"<a href='javascript:go()'>"#,
            r#"<p/onclick="go()">"#,
            "<p\u{c}onclick=go()>",
            r#"<div id="config">"#,
            "<iframe src=/a></iframe>",
            "<noscript><p title=\"</noscript><script>go()</script>\"></noscript>",
            "<style>*{display:none}</style>",
            "<svg><script>go()</script></svg>",
            "<!-- a -->",
            "<!--><script>go()</script>-->",
            "<!DOCTYPE html>",
            "<?php",
            "<link rel=\"stylesheet\" href=\"//a.example\">",
            "<meta http-equiv=\"refresh\" content=\"0\">",
            "<form action=\"//a.example\">",
            "<input name=\"password\">",
            "<x-widget>",
            "</main></body></html>",
            "a < b",
            "<p",
            "<p title=\"",
        ] {
            assert!(change("Hot", to).is_err(), "{to}");
        }
    }

    #[test]
    fn what_works_on_the_page_stays() {
        for from in [
            r#"<script src="/menu.js"></script>"#,
            r#"<input name="mail">"#,
            r#"<path d="M0"/>"#,
            r#"</form>"#,
        ] {
            assert!(change(from, "").is_err(), "{from}");
        }
        // The same field twice, or outside of its form.
        assert!(change("Hot", r#"<input name="mail">"#).is_err());
        assert!(check(PAGE, &"a".repeat(PAGE.len() * 2 + 300 * 1024)).is_err());
        assert!(check("<p>a < b</p>", "<p>c</p>").is_err());
    }

    #[test]
    fn the_body_is_found_behind_any_head() {
        let page = "<!DOCTYPE html><html><head><script>\"<body>\"</script></head><body class=\"a>b\"><p>x</p></body></html>";
        let (before, body, after) = body_of(page).unwrap();
        assert!(before.ends_with("\"a>b\">"), "{before}");
        assert_eq!((body, after), ("<p>x</p>", "</body></html>"));
        assert_eq!(body_of("<p>x</p>"), None);
    }
}
