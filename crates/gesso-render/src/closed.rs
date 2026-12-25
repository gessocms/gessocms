//! A page that asks no other computer for anything, not even for its name.
//!
//! [`SitePolicy::unread_preview`](crate::SitePolicy::unread_preview) stops what
//! a page loads. A browser still looks up and greets the computer behind a
//! frame or a hint before the policy speaks, and that alone would tell.

const FRAME: &str = "<iframe src=\"";
const HINT: &str = "<link rel=\"preconnect\"";
const BOX: &str = "position:absolute;inset:0;display:grid;place-content:center;margin:0;padding:16px;color:#fff;text-align:center;overflow-wrap:anywhere";

/// The page with the address of each embed where its frame would be, and
/// without hints for the browser.
pub fn closed(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(frame) = rest.strip_prefix(FRAME) {
            // Both are written by the renderer, so the address has no quotes.
            let src = frame.split('"').next().unwrap_or_default();
            out.push_str("<p style=\"");
            out.push_str(BOX);
            out.push_str("\">");
            out.push_str(src);
            out.push_str("</p>");
            rest = after(rest, "</iframe>");
        } else if rest.starts_with(HINT) {
            rest = after(rest, ">");
        } else {
            out.push('<');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

fn after<'a>(html: &'a str, end: &str) -> &'a str {
    html.split_once(end).map_or("", |(_, rest)| rest)
}

#[cfg(test)]
mod tests {
    use super::closed;

    #[test]
    fn names_a_video_instead_of_opening_it() {
        let page = "<link rel=\"preconnect\" href=\"https://a.test\" crossorigin><h1>É</h1><div class=\"gesso-embed\"><iframe src=\"https://b.test/?a=1&amp;b=2\" title=\"x\" allowfullscreen></iframe></div><p>&lt;iframe src=&quot;</p>";
        let shown = closed(page);
        assert!(shown.starts_with("<h1>É</h1><div class=\"gesso-embed\"><p style="));
        assert!(
            shown.ends_with("\">https://b.test/?a=1&amp;b=2</p></div><p>&lt;iframe src=&quot;</p>")
        );
        assert_eq!(closed("<p>1 < 2</p>"), "<p>1 < 2</p>");
    }
}
