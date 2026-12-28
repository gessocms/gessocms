//! The two document formats of Ghost, and the HTML of its cards.

use crate::import::migrate::assets::Assets;
use crate::import::migrate::markdown;
use crate::import::migrate::markup::{self, escape_attr, escape_text, Element, Node};
use crate::import::migrate::notes::NoteKind;
use crate::import::migrate::richtext::{self, Options};
use serde_json::Value;

/// Clean the HTML Ghost rendered. Cards come with players and buttons around
/// the one thing that matters, so those are reduced first.
pub fn clean(html: &str, assets: &mut Assets) -> String {
    let nodes = reduce(markup::parse(html), assets);
    richtext::clean_nodes(&nodes, html.len(), Options::default(), assets)
}

/// What a card became when it is not the same here, by its name.
fn differs(name: &str) -> Option<&'static str> {
    Some(match name {
        "header" => "It came in as a heading with its text.",
        "product" => "It came in as a heading, a text and a button. Its stars were left out.",
        "bookmark" => "It came in as a link, without the preview.",
        "email" | "email-cta" => "Only readers of the newsletter saw this card. It was left out.",
        "signup" => LEFT_OUT,
        _ => return None,
    })
}

const LEFT_OUT: &str = "This card has no equivalent and was left out.";

fn say(name: &str, assets: &mut Assets) {
    if let Some(detail) = differs(name) {
        assets.note(NoteKind::Block, name, detail);
    }
}

fn reduce(nodes: Vec<Node>, assets: &mut Assets) -> Vec<Node> {
    nodes
        .into_iter()
        .filter_map(|node| match node {
            Node::Element(mut e) => {
                // `kg-toggle-card` on the outermost element of a card.
                let classes = e.attr("class").unwrap_or_default();
                let name = classes.split_whitespace().find_map(|class| {
                    let name = class.strip_prefix("kg-")?;
                    name.strip_suffix("-card")
                        .or((name == "email-cta").then_some(name))
                });
                if let Some(name) = name {
                    say(name, assets);
                }
                if let Some(card) = card_element(&e, assets) {
                    return card;
                }
                e.children = reduce(e.children, assets);
                Some(Node::Element(e))
            }
            other => Some(other),
        })
        .collect()
}

/// `None` for anything that is not such a card, `Some(None)` to drop it.
fn card_element(e: &Element, assets: &mut Assets) -> Option<Option<Node>> {
    let find = |class: &str| find(&e.children, &|e| e.has_class(class));
    let tag = |tag: &str| find_tag(&e.children, tag);
    let text = |class: &str| find(class).map(|e| markup::text_of(&e.children).trim().to_owned());
    let caption = || find_tag(&e.children, "figcaption").cloned();
    if e.has_class("kg-bookmark-card") {
        let href = find("kg-bookmark-container")
            .or_else(|| tag("a"))?
            .attr("href")?;
        let title = text("kg-bookmark-title").filter(|t| !t.is_empty());
        return Some(Some(boxed(
            link(href, title.as_deref().unwrap_or(href)),
            caption(),
        )));
    }
    if e.has_class("kg-audio-card") {
        let src = tag("audio")?.attr("src")?;
        let title = text("kg-audio-title").filter(|t| !t.is_empty());
        return Some(Some(boxed(playing("audio", src, title), caption())));
    }
    if e.has_class("kg-video-card") {
        let src = tag("video")?.attr("src")?;
        return Some(Some(boxed(playing("video", src, None), caption())));
    }
    if e.has_class("kg-file-card") {
        let href = tag("a")?.attr("href")?;
        let title = text("kg-file-card-title").filter(|t| !t.is_empty());
        let caption = text("kg-file-card-caption").filter(|t| !t.is_empty());
        let caption = caption.map(|text| Element {
            tag: "figcaption".into(),
            attrs: Vec::new(),
            children: vec![Node::Text(text)],
        });
        let link = anchor(href, title.as_deref().unwrap_or(href));
        return Some(Some(boxed(link, caption)));
    }
    if e.has_class("kg-callout-card") {
        let mut children = vec![Node::Text(
            text("kg-callout-emoji").unwrap_or_default() + " ",
        )];
        children.extend(find("kg-callout-text")?.children.iter().cloned());
        let color = |color: &str| e.has_class(&format!("kg-callout-card-{color}"));
        let tone = tone_of(if color("red") {
            "red"
        } else if color("green") {
            "green"
        } else {
            ""
        });
        return Some(Some(Node::Element(Element {
            tag: "aside".into(),
            attrs: vec![("data-tone".into(), tone.into())],
            children: reduce(children, assets),
        })));
    }
    if e.has_class("kg-toggle-card") {
        let mut part = |tag: &str, children: &[Node]| {
            Node::Element(Element {
                tag: tag.into(),
                attrs: Vec::new(),
                children: reduce(children.to_vec(), assets),
            })
        };
        let line = part("summary", &find("kg-toggle-heading-text")?.children);
        let inside = part("div", &find("kg-toggle-content")?.children);
        return Some(Some(part("details", &[line, inside])));
    }
    // Forms, stars and the arrows of folded text.
    let is_control = e.tag == "button" || e.tag == "svg";
    let is_ours = |e: &Element| e.attr("class").is_some_and(|c| c.starts_with("kg-"));
    if e.has_class("kg-signup-card")
        || e.has_class("kg-email-cta")
        || e.has_class("kg-product-card-rating")
        || (is_control && is_ours(e))
    {
        return Some(None);
    }
    None
}

/// What a callout of Ghost is for, by its colour.
fn tone_of(color: &str) -> &'static str {
    match color {
        "red" => "warning",
        "green" => "tip",
        _ => "note",
    }
}

fn find<'a>(nodes: &'a [Node], test: &dyn Fn(&Element) -> bool) -> Option<&'a Element> {
    nodes.iter().find_map(|n| match n {
        Node::Element(e) if test(e) => Some(e),
        Node::Element(e) => find(&e.children, test),
        _ => None,
    })
}

fn find_tag<'a>(nodes: &'a [Node], tag: &str) -> Option<&'a Element> {
    find(nodes, &|e| e.tag == tag)
}

fn link(href: &str, text: &str) -> Node {
    Node::Element(Element {
        tag: "p".into(),
        attrs: Vec::new(),
        children: vec![anchor(href, text)],
    })
}

fn anchor(href: &str, text: &str) -> Node {
    Node::Element(Element {
        tag: "a".into(),
        attrs: vec![("href".into(), href.into())],
        children: vec![Node::Text(text.into())],
    })
}

fn playing(tag: &str, src: &str, title: Option<String>) -> Node {
    let mut attrs = vec![("src".into(), src.into())];
    attrs.extend(title.map(|title| ("aria-label".into(), title)));
    Node::Element(Element {
        tag: tag.into(),
        attrs,
        children: Vec::new(),
    })
}

fn boxed(content: Node, caption: Option<Element>) -> Node {
    let mut children = vec![content];
    children.extend(caption.map(Node::Element));
    Node::Element(Element {
        tag: "figure".into(),
        attrs: Vec::new(),
        children,
    })
}

/// Lexical, the format of Ghost 5 and later, as HTML.
pub fn from_lexical(json: &str, assets: &mut Assets) -> String {
    let mut out = String::new();
    match serde_json::from_str::<Value>(json) {
        Ok(doc) => lexical(doc.pointer("/root/children"), &mut out, assets),
        Err(_) => unreadable(assets),
    }
    out
}

fn unreadable(assets: &mut Assets) {
    assets.note(
        NoteKind::Block,
        "document",
        "The text of this article is damaged in the export.",
    );
}

fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn lexical(nodes: Option<&Value>, out: &mut String, assets: &mut Assets) {
    for node in nodes.and_then(Value::as_array).into_iter().flatten() {
        let children = node.get("children");
        let mut wrap = |open: &str, close: &str, out: &mut String| {
            out.push_str(open);
            lexical(children, out, assets);
            out.push_str(close);
        };
        match str_of(node, "type") {
            "text" | "extended-text" => {
                formatted(
                    str_of(node, "text"),
                    node.get("format").and_then(Value::as_u64).unwrap_or(0),
                    out,
                );
            }
            "linebreak" => out.push_str("<br>"),
            "tab" => out.push(' '),
            "paragraph" => wrap("<p>", "</p>", out),
            "heading" | "extended-heading" => match str_of(node, "tag") {
                tag @ ("h1" | "h2" | "h3" | "h4" | "h5" | "h6") => {
                    wrap(&format!("<{tag}>"), &format!("</{tag}>"), out);
                }
                _ => wrap("<h2>", "</h2>", out),
            },
            "quote" | "extended-quote" | "aside" => wrap("<blockquote>", "</blockquote>", out),
            "list" => match str_of(node, "listType") {
                "number" => wrap("<ol>", "</ol>", out),
                _ => wrap("<ul>", "</ul>", out),
            },
            "listitem" => match node.get("checked").and_then(Value::as_bool) {
                Some(done) => wrap(&format!("<li data-checked=\"{done}\">"), "</li>", out),
                None => wrap("<li>", "</li>", out),
            },
            "link" | "autolink" => wrap(
                &format!(
                    "<a href=\"{}\" rel=\"{}\">",
                    escape_attr(str_of(node, "url")),
                    escape_attr(str_of(node, "rel"))
                ),
                "</a>",
                out,
            ),
            name if children.is_some_and(Value::is_array) => {
                let _ = name;
                wrap("<p>", "</p>", out);
            }
            name => card(name, node, out, assets),
        }
    }
}

fn formatted(text: &str, format: u64, out: &mut String) {
    const TAGS: [&str; 8] = ["strong", "em", "s", "u", "code", "sub", "sup", "mark"];
    let tags = || {
        TAGS.iter()
            .enumerate()
            .filter(move |(i, _)| format & (1 << i) != 0)
            .map(|(_, t)| *t)
    };
    for tag in tags() {
        out.push_str(&format!("<{tag}>"));
    }
    out.push_str(&escape_text(text));
    for tag in tags().collect::<Vec<_>>().into_iter().rev() {
        out.push_str(&format!("</{tag}>"));
    }
}

/// Mobiledoc, the format of Ghost 1 to 4, as HTML.
pub fn from_mobiledoc(json: &str, assets: &mut Assets) -> String {
    if json.trim().is_empty() {
        return String::new();
    }
    let Ok(doc) = serde_json::from_str::<Value>(json) else {
        unreadable(assets);
        return String::new();
    };
    let list = |key: &str| doc.get(key).and_then(Value::as_array);
    let markups = list("markups").map(Vec::as_slice).unwrap_or(&[]);
    let mut out = String::new();
    for section in list("sections").into_iter().flatten() {
        let at = |i: usize| section.get(i);
        match at(0).and_then(Value::as_u64) {
            Some(1) => {
                let tag = match at(1).and_then(Value::as_str) {
                    Some(t @ ("h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote")) => t,
                    Some("pull-quote" | "aside") => "blockquote",
                    _ => "p",
                };
                out.push_str(&format!("<{tag}>"));
                markers(at(2), markups, &mut out);
                out.push_str(&format!("</{tag}>"));
            }
            Some(3) => {
                let tag = match at(1).and_then(Value::as_str) {
                    Some("ol") => "ol",
                    _ => "ul",
                };
                out.push_str(&format!("<{tag}>"));
                for item in at(2).and_then(Value::as_array).into_iter().flatten() {
                    out.push_str("<li>");
                    markers(Some(item), markups, &mut out);
                    out.push_str("</li>");
                }
                out.push_str(&format!("</{tag}>"));
            }
            Some(2) => {
                let src = at(1).and_then(Value::as_str).unwrap_or("");
                out.push_str(&format!("<img src=\"{}\">", escape_attr(src)));
            }
            Some(10) => {
                let found = at(1)
                    .and_then(Value::as_u64)
                    .and_then(|i| list("cards")?.get(usize::try_from(i).ok()?));
                if let Some(found) = found {
                    let name = found.get(0).and_then(Value::as_str).unwrap_or("");
                    card(name, found.get(1).unwrap_or(&Value::Null), &mut out, assets);
                }
            }
            _ => {}
        }
    }
    out
}

fn markers(list: Option<&Value>, markups: &[Value], out: &mut String) {
    let mut open: Vec<&str> = Vec::new();
    for marker in list.and_then(Value::as_array).into_iter().flatten() {
        for index in marker
            .get(1)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let markup = index
                .as_u64()
                .and_then(|i| markups.get(usize::try_from(i).ok()?));
            let tag = markup
                .and_then(|m| m.get(0))
                .and_then(Value::as_str)
                .unwrap_or("span");
            if tag == "a" {
                let attrs = markup.and_then(|m| m.get(1)).and_then(Value::as_array);
                let href = attrs
                    .into_iter()
                    .flatten()
                    .skip_while(|v| v.as_str() != Some("href"))
                    .nth(1)
                    .and_then(Value::as_str)
                    .unwrap_or("");
                out.push_str(&format!("<a href=\"{}\">", escape_attr(href)));
                open.push("a");
            } else {
                let tag = match tag {
                    "strong" | "b" => "strong",
                    "em" | "i" => "em",
                    "code" => "code",
                    "s" | "strike" => "s",
                    "u" => "u",
                    "sub" => "sub",
                    "sup" => "sup",
                    "mark" => "mark",
                    _ => "span",
                };
                out.push_str(&format!("<{tag}>"));
                open.push(tag);
            }
        }
        match (marker.get(0).and_then(Value::as_u64), marker.get(3)) {
            (Some(0), Some(Value::String(text))) => out.push_str(&escape_text(text)),
            // The only atom Ghost has is a line break.
            (Some(1), _) => out.push_str("<br>"),
            _ => {}
        }
        let close = marker.get(2).and_then(Value::as_u64).unwrap_or(0);
        for _ in 0..close {
            match open.pop() {
                Some(tag) => out.push_str(&format!("</{tag}>")),
                None => break,
            }
        }
    }
    while let Some(tag) = open.pop() {
        out.push_str(&format!("</{tag}>"));
    }
}

/// One card. Both formats use the same names and nearly the same fields.
fn card(name: &str, card: &Value, out: &mut String, assets: &mut Assets) {
    let get = |key: &str| str_of(card, key);
    let caption = match get("caption") {
        "" => String::new(),
        text => format!("<figcaption>{text}</figcaption>"),
    };
    let image = |v: &Value| {
        let tag = format!(
            "<img src=\"{}\" alt=\"{}\">",
            escape_attr(str_of(v, "src")),
            escape_attr(str_of(v, "alt"))
        );
        match str_of(v, "href") {
            "" => tag,
            href => format!("<a href=\"{}\">{tag}</a>", escape_attr(href)),
        }
    };
    let link = |href: &str, text: &str| {
        let text = if text.is_empty() { href } else { text };
        format!(
            "<a href=\"{}\">{}</a>",
            escape_attr(href),
            escape_text(text)
        )
    };
    let button = |href: &str, text: &str| match href {
        "" => String::new(),
        _ => format!("<div class=\"wp-block-button\">{}</div>", link(href, text)),
    };
    let first = |keys: [&str; 2]| match get(keys[0]) {
        "" => get(keys[1]).to_owned(),
        text => text.to_owned(),
    };
    say(
        match name {
            "emailCta" => "email-cta",
            name => name,
        },
        assets,
    );
    match name {
        "image" => out.push_str(&format!("<figure>{}{caption}</figure>", image(card))),
        "gallery" => {
            out.push_str("<figure class=\"kg-gallery-card\">");
            for v in card
                .get("images")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                out.push_str(&format!("<figure>{}</figure>", image(v)));
            }
            out.push_str(&format!("{caption}</figure>"));
        }
        "html" => out.push_str(get("html")),
        "markdown" | "card-markdown" => out.push_str(&markdown::to_html(get("markdown"))),
        "code" | "codeblock" => out.push_str(&format!(
            "<pre class=\"language-{}\">{}</pre>",
            escape_attr(get("language")),
            escape_text(get("code"))
        )),
        "hr" | "horizontalrule" => out.push_str("<hr>"),
        "embed" => {
            let url = escape_attr(get("url"));
            if url.is_empty() {
                out.push_str(get("html"));
            } else {
                out.push_str(&format!("<figure data-embed=\"{url}\">{caption}</figure>"));
            }
        }
        "bookmark" => {
            let title = card.pointer("/metadata/title").and_then(Value::as_str);
            out.push_str(&format!(
                "<figure><p>{}</p>{caption}</figure>",
                link(get("url"), title.unwrap_or(""))
            ));
        }
        "button" => out.push_str(&button(get("buttonUrl"), get("buttonText"))),
        "callout" => {
            let emoji = escape_text(get("calloutEmoji"));
            out.push_str(&format!(
                "<aside data-tone=\"{}\"><p>{emoji} {}</aside>",
                tone_of(get("backgroundColor")),
                get("calloutText")
            ));
        }
        "toggle" => out.push_str(&format!(
            "<details><summary>{}</summary><div>{}</div></details>",
            get("heading"),
            get("content")
        )),
        "video" => out.push_str(&format!(
            "<figure><video src=\"{}\"></video>{caption}</figure>",
            escape_attr(get("src"))
        )),
        "audio" => out.push_str(&format!(
            "<figure><audio src=\"{}\" aria-label=\"{}\"></audio>{caption}</figure>",
            escape_attr(get("src")),
            escape_attr(get("title"))
        )),
        "file" => {
            let about = match get("fileCaption") {
                "" => caption,
                text => format!("<figcaption>{}</figcaption>", escape_text(text)),
            };
            out.push_str(&format!(
                "<figure>{}{about}</figure>",
                link(get("src"), &first(["fileTitle", "fileName"]))
            ));
        }
        "header" => {
            let heading = first(["heading", "header"]);
            let text = first(["subheading", "subheader"]);
            out.push_str(&format!("<h2>{heading}</h2><p>{text}</p>"));
            out.push_str(&button(get("buttonUrl"), get("buttonText")));
        }
        "product" => {
            if !get("productImageSrc").is_empty() {
                out.push_str(&format!(
                    "<img src=\"{}\">",
                    escape_attr(get("productImageSrc"))
                ));
            }
            out.push_str(&format!(
                "<h4>{}</h4>{}",
                get("productTitle"),
                get("productDescription")
            ));
            out.push_str(&button(get("productUrl"), get("productButton")));
        }
        // Named above, or a mark without content.
        "email" | "email-cta" | "emailCta" | "paywall" | "signup" => {}
        name => assets.note(
            NoteKind::Block,
            if name.is_empty() { "card" } else { name },
            LEFT_OUT,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::migrate::Limits;
    use url::Url;

    #[test]
    fn cards_keep_their_form_in_both_formats() {
        let mut assets = Assets::new(
            Some(Url::parse("https://oak.example").unwrap()),
            &Limits::default(),
        );
        let picture = |n: u8| {
            format!("<li><figure><img src=\"https://oak.example/{n}.jpg\" alt=\"\"></figure></li>")
        };
        let want = format!(
            "<aside data-tone=\"warning\"><p>🔥 Mind <strong>it</strong></p></aside>\
             <details><summary>How long?</summary><p>An hour</p></details>\
             <p data-button=\"filled\"><a href=\"/order/\">Order</a></p>\
             <ul data-gallery=\"3\">{}{}</ul><p>Both</p>",
            picture(1),
            picture(2)
        );
        let rendered = r#"<div class="kg-card kg-callout-card kg-callout-card-red"><div class="kg-callout-emoji">🔥</div><div class="kg-callout-text">Mind <b>it</b></div></div>
            <div class="kg-card kg-toggle-card" data-kg-toggle-state="close"><div class="kg-toggle-heading"><h4 class="kg-toggle-heading-text">How long?</h4><button class="kg-toggle-card-icon"><svg></svg></button></div><div class="kg-toggle-content"><p>An hour</p></div></div>
            <div class="kg-card kg-button-card kg-align-center"><a href="/order/" class="kg-btn kg-btn-accent">Order</a></div>
            <figure class="kg-card kg-gallery-card kg-width-wide kg-card-hascaption"><div class="kg-gallery-container"><div class="kg-gallery-row"><div class="kg-gallery-image"><img src="/1.jpg"></div><div class="kg-gallery-image"><img src="/2.jpg"></div></div></div><figcaption>Both</figcaption></figure>"#;
        assert_eq!(clean(rendered, &mut assets), want);
        let lexical = r#"{"root":{"children":[
            {"type":"callout","calloutEmoji":"🔥","calloutText":"Mind <b>it</b>","backgroundColor":"red"},
            {"type":"toggle","heading":"How long?","content":"<p>An hour</p>"},
            {"type":"button","buttonUrl":"/order/","buttonText":"Order"},
            {"type":"gallery","images":[{"src":"/1.jpg"},{"src":"/2.jpg"}],"caption":"Both"}
        ]}}"#;
        let html = from_lexical(lexical, &mut assets);
        assert_eq!(clean(&html, &mut assets), want);
    }

    #[test]
    fn players_and_files_are_kept_in_both_formats() {
        let mut assets = Assets::new(
            Some(Url::parse("https://oak.example").unwrap()),
            &Limits::default(),
        );
        let at = "https://oak.example/content";
        let want = format!(
            "<figure><video src=\"{at}/media/oven.mp4\" aria-label=\"oven\"></video><figcaption>Hot</figcaption></figure>\
             <figure><audio src=\"{at}/media/talk.mp3\" aria-label=\"Our talk\"></audio></figure>\
             <figure><a href=\"{at}/files/prices.pdf\">Price list</a><figcaption>For 2026</figcaption></figure>"
        );
        let rendered = r#"<figure class="kg-card kg-video-card"><div class="kg-video-container"><video src="/content/media/oven.mp4" poster="/x.jpg" preload="metadata"></video><button class="kg-video-play-icon">Play</button><span>0:00</span></div><figcaption>Hot</figcaption></figure>
            <div class="kg-card kg-audio-card"><div class="kg-audio-player-container"><audio src="/content/media/talk.mp3"></audio><div class="kg-audio-title">Our talk</div><button class="kg-audio-play-icon">Play</button></div></div>
            <div class="kg-card kg-file-card"><a class="kg-file-card-container" href="/content/files/prices.pdf" download><div class="kg-file-card-title">Price list</div><div class="kg-file-card-caption">For 2026</div><div class="kg-file-card-filesize">1 MB</div></a></div>"#;
        assert_eq!(clean(rendered, &mut assets), want);
        let lexical = r#"{"root":{"children":[
            {"type":"video","src":"/content/media/oven.mp4","caption":"Hot"},
            {"type":"audio","src":"/content/media/talk.mp3","title":"Our talk"},
            {"type":"file","src":"/content/files/prices.pdf","fileTitle":"Price list","fileName":"prices.pdf","fileCaption":"For 2026"}
        ]}}"#;
        let html = from_lexical(lexical, &mut assets);
        assert_eq!(clean(&html, &mut assets), want);
    }
}
