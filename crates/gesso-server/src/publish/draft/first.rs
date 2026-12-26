//! Where a page that somebody looks at differs from the one that visitors have.

/// The address of that place within the page.
const AT: &str = "gesso-changed";
const STYLE: &str = "<style>[data-gesso-changed]{outline:3px solid #1a73e8!important;outline-offset:4px}#gesso-changed{position:absolute;scroll-margin-top:30vh}</style>";

/// A tag or a text, with where it begins.
fn pieces(body: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let rest = body.get(at..).filter(|rest| !rest.is_empty())?;
        let end = match rest.starts_with('<') {
            true => rest.find('>').map_or(rest.len(), |end| end + 1),
            false => rest.find('<').unwrap_or(rest.len()),
        };
        let piece = (at, &rest[..end]);
        at += end;
        Some(piece)
    })
}

/// A tag without its classes, whose names depend on all the others.
fn plain(piece: &str) -> (&str, &str) {
    let classes = Some(piece).filter(|piece| piece.starts_with('<'));
    let around = classes.and_then(|piece| {
        let (before, rest) = piece.split_once(" class=\"")?;
        Some((before, rest.split_once('"')?.1))
    });
    around.unwrap_or((piece, ""))
}

/// `now` with a frame around the first thing that `before` does not have there.
pub(super) fn marked(before: &str, now: String) -> String {
    let body = |html: &str| html.find("<body").unwrap_or(html.len());
    let (from, head) = (body(&now), now.find("</head>"));
    let old = pieces(&before[body(before)..]).map(|(_, piece)| plain(piece));
    let mut old = old.fuse();
    let mut last = None;
    let mut found = None;
    for (at, piece) in pieces(&now[from..]) {
        let opens = piece.starts_with('<') && !piece.starts_with("</") && !piece.starts_with("<!");
        if opens && !piece.starts_with("<body") && !piece.starts_with("<br") {
            last = Some(from + at);
        }
        if old.next() != Some(plain(piece)) {
            found = last;
            break;
        }
    }
    let (Some(at), Some(head)) = (found, head) else {
        return now;
    };
    let name = now[at + 1..].find(|c: char| !c.is_ascii_alphanumeric() && c != '-');
    let name = at + 1 + name.unwrap_or(0);
    let mut out = String::with_capacity(now.len() + STYLE.len() + 64);
    out.push_str(&now[..head]);
    out.push_str(STYLE);
    out.push_str(&now[head..at]);
    out.push_str(&format!("<a id=\"{AT}\"></a>"));
    out.push_str(&now[at..name]);
    out.push_str(" data-gesso-changed");
    out.push_str(&now[name..]);
    out
}

#[cfg(test)]
mod tests {
    use super::marked;

    fn page(body: &str) -> String {
        format!("<html><head><title>T</title></head><body>{body}</body></html>")
    }

    #[test]
    fn the_first_thing_that_is_new_has_a_frame() {
        let old = page("<h1 class=\"a\">Shop</h1><p class=\"b\">Call 1</p><p>End</p>");
        let said = |new: &str| {
            let new = marked(&old, page(new));
            let body = new.split_once("<body>").unwrap().1.to_owned();
            assert_eq!(new.contains("<style>"), body.contains("data-gesso-changed"));
            body
        };
        // Other classes are no change.
        let same = said("<h1 class=\"b\">Shop</h1><p class=\"c\">Call 1</p><p>End</p>");
        assert!(!same.contains("gesso-changed"));
        let words = said("<h1 class=\"b\">Shop</h1><p class=\"c\">Call 2</p><p>End</p>");
        assert!(words.contains(
            "</h1><a id=\"gesso-changed\"></a><p data-gesso-changed class=\"c\">Call 2</p>"
        ));
        let more = said("<h1 class=\"a\">Shop</h1><section class=\"n\"><h2>New</h2></section><p class=\"b\">Call 1</p><p>End</p>");
        assert!(
            more.contains("<section data-gesso-changed class=\"n\">"),
            "{more}"
        );
        let less = said("<h1 class=\"a\">Shop</h1><p>End</p>");
        assert!(less.contains("<p data-gesso-changed>End"), "{less}");
    }
}
