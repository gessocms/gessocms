//! Cleaned HTML in pieces: its blocks one by one, and long texts cut in parts.

use crate::import::jobs::clip;

/// Cut cleaned HTML into pieces of at most `max` bytes, between blocks where
/// that is possible and inside of one only when it is larger than that itself.
pub fn split(html: &str, max: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for piece in pieces(html) {
        let mut parts = vec![piece.to_owned()];
        if piece.len() > max {
            parts = cut(piece, max);
        }
        for part in parts {
            match out.last_mut() {
                Some(last) if last.len() + part.len() <= max => last.push_str(&part),
                _ if part.trim().is_empty() => {}
                _ => out.push(part),
            }
        }
    }
    out
}

/// Split one element into several of its kind, or a text at a space.
fn cut(piece: &str, max: usize) -> Vec<String> {
    let inside = piece
        .strip_prefix('<')
        .and_then(|rest| rest.split_once('>'))
        .and_then(|(open, rest)| {
            let name = open.split_whitespace().next()?;
            let close = format!("</{name}>");
            Some((
                format!("<{open}>"),
                rest.strip_suffix(&close)?,
                close.clone(),
            ))
        });
    if let Some((open, inner, close)) = inside {
        let room = max.saturating_sub(open.len() + close.len()).max(64);
        return split(inner, room)
            .into_iter()
            .map(|part| format!("{open}{part}{close}"))
            .collect();
    }
    let mut out = Vec::new();
    let mut rest = piece;
    while rest.len() > max {
        let head = clip(rest, max);
        let at = head
            .rfind(char::is_whitespace)
            .map_or(head.len(), |i| i + 1);
        let (first, after) = rest.split_at(at.max(1).min(rest.len()));
        out.push(first.to_owned());
        rest = after;
    }
    out.push(rest.to_owned());
    out
}

/// The elements and texts at the top of a piece of cleaned HTML, which closes
/// everything it opens.
pub fn pieces(html: &str) -> Vec<&str> {
    const EMPTY: &[&str] = &["br", "hr", "img", "wbr", "col", "source"];
    let mut out = Vec::new();
    let (mut depth, mut from, mut at) = (0usize, 0, 0);
    while let Some(open) = html[at..].find('<').map(|i| at + i) {
        let Some(end) = html[open..].find('>').map(|i| open + i + 1) else {
            break;
        };
        let tag = &html[open + 1..end - 1];
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        let is_empty = EMPTY.contains(&name);
        if depth == 0 && !tag.starts_with('/') && open > from {
            out.push(&html[from..open]);
            from = open;
        }
        match (tag.starts_with('/'), is_empty) {
            (true, _) => depth = depth.saturating_sub(1),
            (false, true) => {}
            (false, false) => depth += 1,
        }
        at = end;
        if depth == 0 {
            out.push(&html[from..end]);
            from = end;
        }
    }
    if from < html.len() {
        out.push(&html[from..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_is_cut_between_its_blocks() {
        let p = |c: &str, n: usize| format!("<p>{}</p>", c.repeat(n));
        let html = format!("{}{}<hr>{}", p("a", 40), p("b", 40), p("c", 40));
        assert_eq!(split(&html, 1000), std::slice::from_ref(&html));
        assert_eq!(
            split(&html, 100),
            [format!("{}{}<hr>", p("a", 40), p("b", 40)), p("c", 40)]
        );
        assert_eq!(split("", 100), Vec::<String>::new());
        assert_eq!(split(" plain ", 100), [" plain "]);
    }

    #[test]
    fn a_block_that_is_too_long_becomes_several() {
        let item = |n: usize| format!("<li>number <strong>{n:03}</strong></li>");
        let list: String = (0..20).map(item).collect();
        let parts = split(&format!("<p>Before</p><ol start=\"3\">{list}</ol>"), 200);
        assert!(parts.len() > 3, "{parts:?}");
        assert!(parts.iter().all(|p| p.len() <= 200), "{parts:?}");
        assert!(parts[1].starts_with("<ol start=\"3\"><li>") && parts[1].ends_with("</li></ol>"));
        let joined = parts.concat();
        for n in 0..20 {
            assert_eq!(joined.matches(&item(n)).count(), 1, "{n}");
        }
        let words = "word &amp; ".repeat(100);
        let parts = split(&format!("<p>{words}</p>"), 120);
        assert!(parts.iter().all(|p| p.len() <= 120 && p.starts_with("<p>")));
        let text = parts.concat().replace("</p><p>", "");
        assert_eq!(text, format!("<p>{words}</p>"));
        assert!(!parts.iter().any(|p| p.ends_with("&am</p>")));
    }
}
