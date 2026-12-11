//! SVG sanitizer: a strict allow-list over a real XML parser.
//!
//! The file is parsed with quick-xml and written back out element by element.
//! Only allow-listed elements and attributes are re-emitted, so anything we do
//! not know is dropped by construction rather than matched by pattern:
//!
//! - `<script>`, `<foreignObject>`, `<style>`, `<a>`, `<image>`, `<iframe>`,
//!   animation elements (`<set>`/`<animate*>` can rewrite an `href` into
//!   `javascript:`) and everything else not listed lose their whole subtree.
//! - `on*` handlers, `style` values with `url()`/`@import`/escapes, external
//!   `href`/`xlink:href` (only `#fragment` references stay) and any
//!   `javascript:`/`data:` value are dropped.
//! - A `<!DOCTYPE>` (entities, XXE, billion laughs) rejects the file, as does
//!   any entity other than the five predefined ones and numeric references.
//! - Comments and processing instructions (`<?xml-stylesheet?>`) are dropped.
//!
//! The server additionally serves SVG under a sandboxing CSP, so even a
//! sanitizer bug could not run script from the media origin.

use super::MediaError;
use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion};
use std::borrow::Cow;

const SVG_NS: &str = "http://www.w3.org/2000/svg";
const XLINK_NS: &str = "http://www.w3.org/1999/xlink";

const MAX_DEPTH: usize = 64;
const MAX_ELEMENTS: usize = 20_000;

const ELEMENTS: &[&str] = &[
    "svg",
    "g",
    "defs",
    "symbol",
    "use",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "title",
    "desc",
    "linearGradient",
    "radialGradient",
    "stop",
    "clipPath",
    "mask",
    "pattern",
    "marker",
    "filter",
    "feBlend",
    "feColorMatrix",
    "feComposite",
    "feFlood",
    "feGaussianBlur",
    "feMerge",
    "feMergeNode",
    "feOffset",
];

/// Elements whose `href` may point at a `#fragment` in the same document.
const HREF_ELEMENTS: &[&str] = &["use", "linearGradient", "radialGradient", "pattern"];

const ATTRS: &[&str] = &[
    "id",
    "x",
    "y",
    "width",
    "height",
    "cx",
    "cy",
    "r",
    "rx",
    "ry",
    "x1",
    "y1",
    "x2",
    "y2",
    "fx",
    "fy",
    "d",
    "points",
    "transform",
    "viewBox",
    "preserveAspectRatio",
    "version",
    "fill",
    "fill-opacity",
    "fill-rule",
    "stroke",
    "stroke-width",
    "stroke-opacity",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-dasharray",
    "stroke-dashoffset",
    "opacity",
    "color",
    "clip-path",
    "clip-rule",
    "mask",
    "filter",
    "marker-start",
    "marker-mid",
    "marker-end",
    "display",
    "visibility",
    "overflow",
    "vector-effect",
    "stop-color",
    "stop-opacity",
    "offset",
    "gradientUnits",
    "gradientTransform",
    "spreadMethod",
    "clipPathUnits",
    "maskUnits",
    "maskContentUnits",
    "patternUnits",
    "patternContentUnits",
    "patternTransform",
    "markerWidth",
    "markerHeight",
    "markerUnits",
    "refX",
    "refY",
    "orient",
    "font-family",
    "font-size",
    "font-style",
    "font-weight",
    "letter-spacing",
    "text-anchor",
    "text-decoration",
    "dominant-baseline",
    "dx",
    "dy",
    "rotate",
    "lengthAdjust",
    "textLength",
    "stdDeviation",
    "in",
    "in2",
    "result",
    "mode",
    "operator",
    "type",
    "values",
    "flood-color",
    "flood-opacity",
    "filterUnits",
    "primitiveUnits",
    "k1",
    "k2",
    "k3",
    "k4",
    "role",
    "aria-label",
    "aria-hidden",
    "aria-labelledby",
    "aria-describedby",
    "focusable",
];

pub struct Sanitized {
    pub bytes: Vec<u8>,
    /// 0 when the file declares no usable size.
    pub width: u32,
    pub height: u32,
}

pub fn sanitize(data: &[u8]) -> Result<Sanitized, MediaError> {
    let invalid = |m| MediaError::Invalid(m);
    let text = std::str::from_utf8(data).map_err(|_| invalid("the SVG must be UTF-8"))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);

    let mut reader = Reader::from_str(text);
    let mut out = String::with_capacity(text.len());
    let mut stack: Vec<String> = Vec::new();
    let mut skip = 0usize; // depth inside a dropped subtree
    let mut elements = 0usize;
    let mut root_seen = false;
    let mut root_done = false;
    let (mut width, mut height) = (0u32, 0u32);

    loop {
        let event = reader
            .read_event()
            .map_err(|_| invalid("the SVG is not well-formed XML"))?;
        if matches!(event, Event::Start(_) | Event::Empty(_)) {
            elements += 1;
            if elements > MAX_ELEMENTS {
                return Err(invalid("the SVG has too many elements"));
            }
        }
        match event {
            Event::Eof => break,
            Event::DocType(_) => return Err(invalid("SVG with a DOCTYPE is not accepted")),
            Event::Decl(d) => {
                // Only UTF-8 is allowed, and it was validated above.
                if let Some(Ok(enc)) = d.encoding() {
                    if !enc.eq_ignore_ascii_case("utf-8") {
                        return Err(invalid("the SVG must be UTF-8"));
                    }
                }
            }
            Event::Comment(_) | Event::PI(_) => {}
            Event::Start(_) if skip > 0 => skip += 1,
            Event::Empty(_) if skip > 0 => {}
            Event::Start(e) => {
                let name = element_name(&e)?;
                if root_done || (!root_seen && name != "svg") {
                    return Err(invalid("not an SVG document"));
                }
                if !ELEMENTS.contains(&name.as_str()) {
                    skip = 1;
                    continue;
                }
                if stack.len() >= MAX_DEPTH {
                    return Err(invalid("the SVG is nested too deeply"));
                }
                let is_root = !root_seen;
                root_seen = true;
                if is_root {
                    (width, height) = root_size(&e);
                }
                open_tag(&mut out, &name, &e, is_root)?;
                out.push('>');
                stack.push(name);
            }
            Event::Empty(e) => {
                let name = element_name(&e)?;
                if root_done || (!root_seen && name != "svg") {
                    return Err(invalid("not an SVG document"));
                }
                if !ELEMENTS.contains(&name.as_str()) {
                    continue;
                }
                let is_root = !root_seen;
                root_seen = true;
                if is_root {
                    (width, height) = root_size(&e);
                    root_done = true;
                }
                open_tag(&mut out, &name, &e, is_root)?;
                out.push_str("/>");
            }
            Event::End(_) => {
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                let name = stack
                    .pop()
                    .ok_or(invalid("the SVG is not well-formed XML"))?;
                out.push_str("</");
                out.push_str(&name);
                out.push('>');
                if stack.is_empty() {
                    root_done = true;
                }
            }
            Event::Text(t) => {
                let s: &str = &t;
                if skip > 0 {
                    continue;
                }
                if stack.is_empty() {
                    if !s.trim().is_empty() {
                        return Err(invalid("not an SVG document"));
                    }
                    continue;
                }
                push_escaped(&mut out, s, false);
            }
            Event::CData(c) => {
                if skip > 0 {
                    continue;
                }
                if stack.is_empty() {
                    return Err(invalid("not an SVG document"));
                }
                let s: &str = &c;
                push_escaped(&mut out, s, false);
            }
            Event::GeneralRef(r) => {
                // Only `&amp; &lt; &gt; &quot; &apos;` and `&#NN;` / `&#xNN;`.
                let resolved = if let Ok(Some(ch)) = r.resolve_char_ref() {
                    ch
                } else {
                    match &*r {
                        "amp" => '&',
                        "lt" => '<',
                        "gt" => '>',
                        "quot" => '"',
                        "apos" => '\'',
                        _ => return Err(invalid("the SVG uses an unsupported entity")),
                    }
                };
                if skip > 0 {
                    continue;
                }
                if stack.is_empty() {
                    return Err(invalid("not an SVG document"));
                }
                if resolved.is_control() && !matches!(resolved, '\t' | '\n' | '\r') {
                    return Err(invalid("the SVG contains control characters"));
                }
                let mut buf = [0u8; 4];
                push_escaped(&mut out, resolved.encode_utf8(&mut buf), false);
            }
        }
    }
    if !root_seen || !stack.is_empty() || skip > 0 {
        return Err(invalid("not an SVG document"));
    }
    Ok(Sanitized {
        bytes: out.into_bytes(),
        width,
        height,
    })
}

fn element_name(e: &BytesStart<'_>) -> Result<String, MediaError> {
    Ok(e.name().as_ref().to_owned())
}

fn open_tag(
    out: &mut String,
    name: &str,
    e: &BytesStart<'_>,
    is_root: bool,
) -> Result<(), MediaError> {
    out.push('<');
    out.push_str(name);
    if is_root {
        out.push_str(" xmlns=\"");
        out.push_str(SVG_NS);
        out.push_str("\" xmlns:xlink=\"");
        out.push_str(XLINK_NS);
        out.push('"');
    }
    for attr in e.attributes() {
        let attr = attr.map_err(|_| MediaError::Invalid("the SVG is not well-formed XML"))?;
        let key: &str = attr.key.as_ref();
        let Ok(value) = attr.normalized_value(XmlVersion::Implicit1_0) else {
            return Err(MediaError::Invalid("the SVG uses an unsupported entity"));
        };
        if key == "xmlns" {
            // A root in some other namespace is not an SVG.
            if is_root && value != SVG_NS {
                return Err(MediaError::Invalid("not an SVG document"));
            }
            continue;
        }
        if key.starts_with("xmlns:") {
            continue;
        }
        let Some(value) = clean_attr(name, key, &value) else {
            continue;
        };
        out.push(' ');
        out.push_str(key);
        out.push_str("=\"");
        push_escaped(out, &value, true);
        out.push('"');
    }
    Ok(())
}

/// The value to emit for an allowed attribute, or `None` to drop it.
fn clean_attr<'a>(element: &str, key: &str, value: &'a str) -> Option<Cow<'a, str>> {
    if value
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
    {
        return None;
    }
    match key {
        "href" | "xlink:href" => {
            let id = value.strip_prefix('#')?;
            (HREF_ELEMENTS.contains(&element) && is_ident(id)).then_some(Cow::Borrowed(value))
        }
        "xml:space" => matches!(value, "default" | "preserve").then_some(Cow::Borrowed(value)),
        "style" => css_ok(value).then_some(Cow::Borrowed(value)),
        "id" => is_ident(value).then_some(Cow::Borrowed(value)),
        k if ATTRS.contains(&k) => value_ok(value).then_some(Cow::Borrowed(value)),
        _ => None,
    }
}

fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b':'))
}

/// Presentation values: no script schemes, no backslash escapes, and `url()`
/// only ever pointing at a `#fragment`.
fn value_ok(v: &str) -> bool {
    if v.contains('\\') {
        return false;
    }
    let lower = v.to_ascii_lowercase();
    for bad in [
        "javascript:",
        "vbscript:",
        "data:",
        "expression(",
        "@import",
    ] {
        if lower.contains(bad) {
            return false;
        }
    }
    urls_are_local(&lower)
}

fn urls_are_local(lower: &str) -> bool {
    let mut rest = lower;
    while let Some(i) = rest.find("url") {
        rest = &rest[i + 3..];
        let after = rest.trim_start();
        if let Some(inner) = after.strip_prefix('(') {
            let inner = inner.trim_start().trim_start_matches(['"', '\'']);
            if !inner.starts_with('#') {
                return false;
            }
        }
    }
    true
}

/// Inline `style` attributes: plain declarations only.
fn css_ok(v: &str) -> bool {
    let lower = v.to_ascii_lowercase();
    value_ok(v)
        && !lower.contains("/*")
        && !lower.contains("image-set")
        && !lower.contains("behavior")
        && !lower.contains("-moz-binding")
        && !lower.contains("src(")
        && !lower.contains('@')
        && !lower.contains("url") // attributes may use url(#id); inline styles may not
}

fn push_escaped(out: &mut String, s: &str, attr: bool) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attr => out.push_str("&quot;"),
            '\n' if attr => out.push_str("&#10;"),
            '\r' if attr => out.push_str("&#13;"),
            '\t' if attr => out.push_str("&#9;"),
            c => out.push(c),
        }
    }
}

/// Pixel size from `width`/`height`, else from the `viewBox`; 0 if unknown.
fn root_size(e: &BytesStart<'_>) -> (u32, u32) {
    let (mut w, mut h, mut vb) = (None, None, None);
    for a in e.attributes().flatten() {
        let Ok(v) = a.normalized_value(XmlVersion::Implicit1_0) else {
            continue;
        };
        match a.key.as_ref() {
            "width" => w = px(&v),
            "height" => h = px(&v),
            "viewBox" => vb = view_box(&v),
            _ => {}
        }
    }
    match (w, h, vb) {
        (Some(w), Some(h), _) => (w, h),
        (_, _, Some((w, h))) => (w, h),
        _ => (0, 0),
    }
}

fn px(v: &str) -> Option<u32> {
    let v = v.trim();
    let v = v.strip_suffix("px").unwrap_or(v);
    let f: f64 = v.parse().ok()?;
    clamp_dim(f)
}

fn view_box(v: &str) -> Option<(u32, u32)> {
    let mut parts = v
        .split(|c: char| c.is_ascii_whitespace() || c == ',')
        .filter(|p| !p.is_empty())
        .map(str::parse::<f64>);
    let (_, _, w, h) = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    Some((clamp_dim(w)?, clamp_dim(h)?))
}

fn clamp_dim(f: f64) -> Option<u32> {
    (1.0..=100_000.0).contains(&f).then(|| f.round() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(src: &str) -> String {
        String::from_utf8(sanitize(src.as_bytes()).unwrap().bytes).unwrap()
    }

    fn rejected(src: &str) {
        assert!(sanitize(src.as_bytes()).is_err(), "must reject: {src}");
    }

    const WRAP: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="20">"#;

    #[test]
    fn keeps_ordinary_vector_art() {
        let out = clean(&format!(
            r##"{WRAP}<defs><linearGradient id="g"><stop offset="0" stop-color="#f00"/></linearGradient></defs><g transform="scale(2)"><rect x="1" y="2" width="3" height="4" fill="url(#g)"/><path d="M0 0L5 5"/><text x="1">Hi &amp; bye</text></g></svg>"##
        ));
        for keep in [
            "<rect",
            "fill=\"url(#g)\"",
            "<path d=\"M0 0L5 5\"",
            "Hi &amp; bye",
            "<stop",
            "linearGradient",
        ] {
            assert!(out.contains(keep), "lost {keep}: {out}");
        }
        assert!(out.starts_with("<svg xmlns=\"http://www.w3.org/2000/svg\""));
    }

    #[test]
    fn reports_the_declared_size() {
        let s = sanitize(format!("{WRAP}</svg>").as_bytes()).unwrap();
        assert_eq!((s.width, s.height), (10, 20));
        let s = sanitize(br#"<svg viewBox="0 0 300.4 150"></svg>"#).unwrap();
        assert_eq!((s.width, s.height), (300, 150));
        let s = sanitize(b"<svg/>").unwrap();
        assert_eq!((s.width, s.height), (0, 0));
    }

    #[test]
    fn strips_script_elements_and_their_text() {
        let out = clean(&format!(
            "{WRAP}<script>alert(1)</script><rect/><script src='x.js'/></svg>"
        ));
        assert!(!out.contains("script") && !out.contains("alert"));
        assert!(out.contains("<rect/>"));
        let out = clean(&format!(
            "{WRAP}<g><script><![CDATA[alert(1)]]></script></g></svg>"
        ));
        assert!(!out.contains("alert"));
    }

    #[test]
    fn strips_event_handlers() {
        let out = clean(
            r#"<svg xmlns="http://www.w3.org/2000/svg" onload="alert(1)"><rect onclick="x()" onmouseover='y()' width="1"/></svg>"#,
        );
        assert!(!out.contains("alert"));
        assert!(
            !out.contains("onload") && !out.contains("onclick") && !out.contains("onmouseover")
        );
        assert!(out.contains("width=\"1\""));
    }

    #[test]
    fn strips_foreign_object_with_its_html() {
        let out = clean(&format!(
            "{WRAP}<foreignObject><iframe src='javascript:alert(1)'/><div xmlns='http://www.w3.org/1999/xhtml'>x<script>1</script></div></foreignObject><circle r='1'/></svg>"
        ));
        assert!(!out.contains("foreignObject") && !out.contains("iframe") && !out.contains("div"));
        assert!(out.contains("<circle"));
    }

    #[test]
    fn drops_javascript_and_data_and_external_hrefs() {
        let out = clean(&format!(
            r##"{WRAP}<use href="javascript:alert(1)"/><use xlink:href="https://evil.test/x.svg#a"/><use href="data:image/svg+xml,<svg/>"/><use href="//evil.test/a.svg"/><use xlink:href="#ok"/></svg>"##
        ));
        assert!(!out.contains("javascript") && !out.contains("evil") && !out.contains("data:"));
        assert!(out.contains(r##"xlink:href="#ok""##));
    }

    #[test]
    fn drops_links_images_and_animation_that_could_retarget_hrefs() {
        let out = clean(&format!(
            r#"{WRAP}<a href="javascript:alert(1)"><rect/></a><image href="https://evil.test/x.png"/><set attributeName="href" to="javascript:alert(1)"/><animate attributeName="href" values="javascript:1"/></svg>"#
        ));
        for gone in ["<a", "<image", "<set", "<animate", "evil", "javascript"] {
            assert!(!out.contains(gone), "{gone} survived: {out}");
        }
    }

    #[test]
    fn rejects_doctype_and_entities() {
        rejected(
            r#"<?xml version="1.0"?><!DOCTYPE svg [<!ENTITY x SYSTEM "file:///etc/passwd">]><svg xmlns="http://www.w3.org/2000/svg">&x;</svg>"#,
        );
        rejected(
            r#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd"><svg/>"#,
        );
        rejected(
            r#"<!DOCTYPE lolz [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;&a;&a;">]><svg><text>&b;</text></svg>"#,
        );
        // An undeclared entity is refused too, never expanded.
        rejected("<svg><text>&nbsp;</text></svg>");
        rejected("<svg><text>&unknown;</text></svg>");
    }

    #[test]
    fn keeps_predefined_and_numeric_entities_as_text() {
        let out = clean("<svg><text>&lt;b&gt; &#65;&#x42; &quot;&apos;</text></svg>");
        assert!(out.contains("&lt;b&gt; AB \"'"), "{out}");
    }

    #[test]
    fn drops_style_elements_and_unsafe_style_attributes() {
        let out = clean(&format!(
            r#"{WRAP}<style>@import url(https://evil.test/x.css); rect{{fill:url(https://evil.test/a)}}</style><rect style="fill:url(https://evil.test/a)" width="1"/><rect style="background:url(javascript:alert(1))"/><rect style="fill:red;stroke:blue" id="r"/></svg>"#
        ));
        assert!(!out.contains("<style") && !out.contains("evil") && !out.contains("javascript"));
        assert!(out.contains("style=\"fill:red;stroke:blue\""));
    }

    #[test]
    fn attribute_values_cannot_smuggle_external_urls() {
        let out = clean(&format!(
            r#"{WRAP}<rect fill="url(https://evil.test/p)"/><rect fill="url( 'http://evil.test/p' )"/><rect fill="u&#114;l(http://evil.test)"/><rect fill="url(#ok)"/><rect fill="\75rl(http://evil.test)"/></svg>"#
        ));
        assert!(!out.contains("evil"), "{out}");
        assert!(out.contains("fill=\"url(#ok)\""));
    }

    #[test]
    fn drops_unknown_namespaces_and_attributes() {
        let out = clean(&format!(
            r#"{WRAP}<rect xmlns:x="http://evil.test/" x:foo="1" data-a="1" class="c" xml:space="preserve" width="2"/><x:script/></svg>"#
        ));
        assert!(!out.contains("evil") && !out.contains("x:") && !out.contains("data-a"));
        assert!(out.contains("xml:space=\"preserve\"") && out.contains("width=\"2\""));
    }

    #[test]
    fn rejects_non_svg_documents() {
        rejected("<html><body><script>alert(1)</script></body></html>");
        rejected("<!DOCTYPE html><html></html>");
        rejected("<notsvg/>");
        rejected("<svg/><svg/>");
        rejected("<svg/>trailing text");
        rejected("<svg xmlns='http://evil.test/ns'/>");
        rejected("<svg><g></svg>");
        rejected("");
        rejected("<?xml version='1.0'?>");
        rejected("<svg><g>");
        assert!(sanitize(&[0xFF, 0xFE, b'<']).is_err());
        rejected("<?xml version='1.0' encoding='UTF-16'?><svg/>");
    }

    #[test]
    fn deep_nesting_and_huge_element_counts_are_capped() {
        let deep = format!("<svg>{}{}</svg>", "<g>".repeat(200), "</g>".repeat(200));
        rejected(&deep);
        let wide = format!("<svg>{}</svg>", "<g/>".repeat(MAX_ELEMENTS + 1));
        rejected(&wide);
    }

    #[test]
    fn output_is_stable_so_sanitizing_twice_changes_nothing() {
        let once = clean(&format!(
            "{WRAP}<g id=\"a\"><rect width=\"1\" fill=\"red\"/><text>a &amp; b</text></g></svg>"
        ));
        assert_eq!(clean(&once), once);
    }
}
