//! Shortcodes: the ones WordPress brings along become HTML, those of page
//! builders give up their text, and the rest is reported.

use crate::import::entities;
use crate::import::migrate::assets::Assets;
use crate::import::migrate::markup::{self, escape_attr, escape_text};
use crate::import::migrate::notes::NoteKind;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// Looks up uploads by post id.
pub trait Library {
    /// Address, alternative text and caption.
    fn upload(&self, id: u64) -> Option<(&str, &str, &str)>;
    /// Uploads attached to the current post, in order.
    fn attached(&self) -> Vec<u64>;
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Code<'a> {
    pub name: &'a str,
    /// Positional values have an empty name.
    attrs: Vec<(String, String)>,
    pub self_closing: bool,
    /// Bytes up to and including `]`.
    pub len: usize,
}

impl Code<'_> {
    pub fn attr(&self, names: &[&str]) -> Option<&str> {
        names.iter().find_map(|n| {
            self.attrs
                .iter()
                .find(|(k, _)| k == n)
                .map(|(_, v)| v.trim())
                .filter(|v| !v.is_empty())
        })
    }

    pub fn ids(&self, names: &[&str]) -> Vec<u64> {
        self.attr(names)
            .unwrap_or("")
            .split(',')
            .filter_map(|n| n.trim().parse().ok())
            .take(500)
            .collect()
    }
}

/// Replace every shortcode in `html`.
pub fn expand(html: &str, library: &dyn Library, assets: &mut Assets) -> String {
    let mut out = String::with_capacity(html.len());
    let last_close = closings(html);
    let mut next_close: BTreeMap<&str, usize> = BTreeMap::new();
    let mut opened = BTreeSet::new();
    let mut tags = Tags::default();
    let mut at = 0;
    while at < html.len() {
        let rest = &html[at..];
        let Some(next) = rest.find(['[', '<']) else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..next]);
        at += next;
        let rest = &html[at..];
        if rest.starts_with('<') {
            let len = tags.len(rest);
            out.push_str(&rest[..len]);
            at += len;
            continue;
        }
        // `[[gallery]]` is how WordPress writes a bracket that means itself.
        if rest.starts_with("[[") {
            if let Some(code) = parse(&rest[1..]) {
                let end = 1 + code.len;
                if rest[end..].starts_with(']') {
                    out.push_str(&escape_text(&rest[1..end]));
                    at += end + 1;
                    continue;
                }
            }
        }
        if let Some(name) = closing(rest) {
            // Its opening tag was removed before.
            if opened.contains(name) {
                at += name.len() + 3;
                continue;
            }
        }
        let Some(code) = parse(rest) else {
            out.push('[');
            at += 1;
            continue;
        };
        let closes = last_close.get(code.name).is_some_and(|last| *last > at);
        let body = (closes && !code.self_closing && takes_body(code.name))
            .then(|| {
                let from = at + code.len;
                let close = format!("[/{}]", code.name);
                // The same end counts for every start before it.
                let end = match next_close.get(code.name) {
                    Some(end) if *end >= from => *end,
                    _ => from + html[from..].find(&close)?,
                };
                next_close.insert(code.name, end);
                let body = &html[from..end];
                // It belongs to the last of them.
                let is_last = !body.contains(&format!("[{}", code.name));
                is_last.then_some((body, close.len()))
            })
            .flatten();
        if let Some(new) = known(&code, body.map(|b| b.0), library) {
            out.push_str(&new);
            at += code.len + body.map_or(0, |(text, close)| text.len() + close);
            continue;
        }
        if !closes && !is_surely_code(&code, html, at) {
            out.push('[');
            at += 1;
            continue;
        }
        assets.note(
            NoteKind::Shortcode,
            code.name,
            if closes {
                "The shortcode was removed. The text inside it stays."
            } else {
                "The shortcode was removed. What it showed is not in the export."
            },
        );
        opened.insert(code.name);
        at += code.len;
    }
    out
}

/// Where the last `[/name]` of each name starts.
pub fn closings(html: &str) -> BTreeMap<&str, usize> {
    html.match_indices("[/")
        .filter_map(|(i, _)| Some((closing(&html[i..])?, i)))
        .collect()
}

/// The words of a text without its shortcodes, and with those that page
/// builders write into them.
pub fn without(html: &str) -> String {
    const SAID: &[&str] = &[
        "title",
        "heading",
        "subhead",
        "button_text",
        "button_one_text",
        "button_two_text",
        "author",
        "name",
    ];
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find('[') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if let Some(name) = closing(rest) {
            out.push_str("<br>");
            rest = &rest[name.len() + 3..];
            continue;
        }
        let Some(code) = parse(rest) else {
            out.push('[');
            rest = &rest[1..];
            continue;
        };
        out.push_str("<br>");
        // Code of its own, packed so that nobody can read it.
        if code.name.starts_with("vc_raw_") {
            let end = rest.find(&format!("[/{}]", code.name));
            rest = &rest[end.unwrap_or(rest.len())..];
            continue;
        }
        for words in SAID.iter().filter_map(|n| code.attr(&[*n])) {
            out.push_str(&markup::escape_text(&markup::plain(words)));
            out.push_str("<br>");
        }
        rest = &rest[code.len..];
    }
    out.push_str(rest);
    out
}

pub fn closing(rest: &str) -> Option<&str> {
    let name = rest.strip_prefix("[/")?;
    let len = name_len(name);
    (len > 0 && name[len..].starts_with(']')).then(|| &name[..len])
}

fn name_len(s: &str) -> usize {
    if !s.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return 0;
    }
    s.bytes()
        .take(64)
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        .count()
}

/// Finds the markup that shortcodes are not read in.
#[derive(Default)]
struct Tags {
    /// Elements without an end tag, so it is not looked for again.
    endless: BTreeSet<&'static str>,
    /// Tags that never ended.
    broken: usize,
}

impl Tags {
    /// Bytes of the tag, comment or code sample at the start of `s`.
    fn len(&mut self, s: &str) -> usize {
        const WINDOW: usize = 8192;
        if let Some(comment) = s.strip_prefix("<!--") {
            return match comment.find("-->") {
                Some(n) => 4 + n + 3,
                None => s.len(),
            };
        }
        let name = s[1..].trim_start_matches('/');
        let len = name.bytes().take_while(u8::is_ascii_alphanumeric).count();
        let name = &name[..len];
        if name.is_empty() {
            return 1;
        }
        let sample = ["pre", "code", "script", "style", "textarea"]
            .into_iter()
            .find(|n| n.eq_ignore_ascii_case(name))
            .filter(|n| !s.starts_with("</") && !self.endless.contains(n));
        if let Some(name) = sample {
            match s.find(&format!("</{name}")) {
                Some(n) => return n,
                None => self.endless.insert(name),
            };
        }
        // Quotes may hold `>`.
        let b = &s.as_bytes()[..s.len().min(WINDOW)];
        let mut quote = None;
        for (i, c) in b.iter().enumerate().skip(1) {
            match (quote, c) {
                (None, b'>') => return i + 1,
                (None, b'"' | b'\'') if b[i - 1] == b'=' => quote = Some(*c),
                (Some(q), c) if q == *c => quote = None,
                _ => {}
            }
        }
        // A missing quote must not hide what follows it. In a text full of
        // them it may, or every one would cost a look at the whole window.
        self.broken += 1;
        if self.broken < 100 {
            return 1;
        }
        let mut end = b.len();
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        end
    }
}

/// Read `[name …]`.
pub fn parse(s: &str) -> Option<Code<'_>> {
    const MAX: usize = 16 * 1024;
    let len = name_len(s.get(1..)?);
    if len == 0 {
        return None;
    }
    let b = s.as_bytes();
    let mut code = Code {
        name: &s[1..=len],
        ..Code::default()
    };
    let mut i = 1 + len;
    // `[youtube=https://…]`
    if b.get(i) == Some(&b'=') {
        i += 1;
    } else if !matches!(b.get(i)?, b']' | b'/' | b' ' | b'\t' | b'\n' | b'\r')
        && !s[i..].starts_with('\u{a0}')
    {
        return None;
    }
    loop {
        let rest = s.get(i..)?;
        let gap = rest.len() - rest.trim_start().len();
        i += gap;
        if i > MAX {
            return None;
        }
        match b.get(i)? {
            b']' => {
                code.len = i + 1;
                return Some(code);
            }
            b'/' if b.get(i + 1) == Some(&b']') => {
                code.self_closing = true;
                code.len = i + 2;
                return Some(code);
            }
            b'[' => return None,
            _ => {}
        }
        let rest = &s[i..];
        let key = rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b':'))
            .count();
        let (name, from) = if key > 0 && b.get(i + key) == Some(&b'=') {
            (rest[..key].to_ascii_lowercase(), i + key + 1)
        } else {
            (String::new(), i)
        };
        let tail = s.get(from..)?;
        // Editors turn the quotes of a shortcode into typographic ones.
        let quote = ['"', '\'', '”', '“', '″', '’', '‘']
            .into_iter()
            .find(|q| tail.starts_with(*q));
        let (value, end) = match quote {
            Some(q) => {
                let body = &tail[q.len_utf8()..];
                let is_end = |c: char| match q {
                    '"' | '\'' => c == q,
                    '’' | '‘' => matches!(c, '’' | '‘'),
                    _ => matches!(c, '”' | '“' | '″'),
                };
                let mut window = body.len().min(MAX);
                while !body.is_char_boundary(window) {
                    window -= 1;
                }
                let n = body[..window].find(is_end)?;
                let closing = body[n..].chars().next().map_or(0, char::len_utf8);
                (&body[..n], from + q.len_utf8() + n + closing)
            }
            None => {
                let n = tail.find(|c: char| c.is_whitespace() || matches!(c, '[' | ']'))?;
                (&tail[..n], from + n)
            }
        };
        if end == i {
            return None;
        }
        if code.attrs.len() < 100 {
            code.attrs
                .push((name, entities::decode(value).into_owned()));
        }
        i = end;
    }
}

/// Brackets are also ordinary writing: `[sic]`, `[emphasis added]`, `[1]`.
fn is_surely_code(code: &Code<'_>, html: &str, at: usize) -> bool {
    if code.self_closing
        || code.name.contains(['_', '-'])
        || code.attrs.iter().any(|(k, _)| !k.is_empty())
    {
        return true;
    }
    // Alone on its line.
    let before = html[..at].trim_end_matches([' ', '\t']);
    let after = html[at + code.len..].trim_start_matches([' ', '\t', '\r']);
    code.attrs.is_empty()
        && (before.is_empty() || before.ends_with(['\n', '>']))
        && (after.is_empty() || after.starts_with(['\n', '<']))
}

/// Known shortcodes whose content is part of the result.
fn takes_body(name: &str) -> bool {
    matches!(
        name,
        "caption"
            | "wp_caption"
            | "embed"
            | "youtube"
            | "vimeo"
            | "audio"
            | "video"
            | "code"
            | "sourcecode"
            | "gallery"
            | "et_pb_button"
            | "vc_btn"
            | "gist"
            | "googlemaps"
    )
}

fn known(code: &Code<'_>, body: Option<&str>, library: &dyn Library) -> Option<String> {
    let block = |html: String| Some(format!("\n\n{html}\n\n"));
    let embed = |url: &str| {
        let url = entities::decode(url.trim());
        block(format!(
            "<figure data-embed=\"{}\"></figure>",
            escape_attr(&url)
        ))
    };
    let picture = |id: &u64| {
        let (src, alt, caption) = library.upload(*id)?;
        Some(figure(src, alt, caption))
    };
    let body = body.map(str::trim).filter(|b| !b.is_empty());
    match code.name {
        "caption" | "wp_caption" => {
            let body = body?;
            let end = body
                .rfind("<img")
                .and_then(|i| Some(i + body[i..].find('>')? + 1))?;
            let end = match body[end..].trim_start().strip_prefix("</a>") {
                Some(rest) => body.len() - rest.len(),
                None => end,
            };
            let caption = match body[end..].trim() {
                "" => Cow::Owned(escape_text(code.attr(&["caption"]).unwrap_or(""))),
                text => Cow::Borrowed(text),
            };
            block(format!(
                "<figure>{}<figcaption>{caption}</figcaption></figure>",
                &body[..end]
            ))
        }
        "gallery" => {
            let ids = match code.ids(&["ids", "include"]) {
                ids if ids.is_empty() => library.attached(),
                ids => ids,
            };
            let pictures: Vec<String> = ids.iter().filter_map(picture).collect();
            let columns = code.attr(&["columns"]).unwrap_or("3");
            (!pictures.is_empty()).then(|| gallery(&pictures, columns))
        }
        "embed" | "googlemaps" => embed(body.or_else(|| code.attr(&["", "src", "url"]))?),
        "youtube" => {
            let id = body.or_else(|| code.attr(&["", "id", "url", "v"]))?;
            match id.contains('/') {
                true => embed(id),
                false => embed(&format!("https://www.youtube.com/watch?v={id}")),
            }
        }
        "vimeo" => {
            let id = body.or_else(|| code.attr(&["", "id", "url"]))?;
            match id.contains('/') {
                true => embed(id),
                false => embed(&format!("https://vimeo.com/{id}")),
            }
        }
        "audio" => embed(code.attr(&["src", "mp3", "m4a", "ogg", "wav", "flac", ""])?),
        "video" => embed(code.attr(&["src", "mp4", "m4v", "webm", "ogv", "flv", ""])?),
        "et_pb_video" => embed(code.attr(&["src"])?),
        "vc_video" => embed(code.attr(&["link"])?),
        "code" | "sourcecode" => {
            let body = body?;
            let lang = code.attr(&["language", "lang", ""]).unwrap_or("");
            // Editors store these with and without escaped tags.
            let text = escape_text(&entities::decode(body));
            block(format!(
                "<pre class=\"language-{}\">{text}</pre>",
                escape_attr(lang)
            ))
        }
        "vc_single_image" => block(picture(code.ids(&["image"]).first()?)?),
        "vc_gallery" | "vc_images_carousel" => {
            let pictures: Vec<String> = code.ids(&["images"]).iter().filter_map(picture).collect();
            (!pictures.is_empty()).then(|| gallery(&pictures, "3"))
        }
        "et_pb_image" => block(figure(
            code.attr(&["src"])?,
            code.attr(&["alt"]).unwrap_or(""),
            "",
        )),
        "et_pb_button" => {
            let link = link(code.attr(&["button_url"])?, code.attr(&["button_text"])?);
            block(format!("<div class=\"wp-block-button\">{link}</div>"))
        }
        "vc_custom_heading" => block(format!("<h2>{}</h2>", escape_text(code.attr(&["text"])?))),
        // Layout without anything to show.
        "vc_empty_space" | "vc_separator" | "et_pb_divider" | "fusion_separator" => {
            Some(String::new())
        }
        _ => None,
    }
}

fn figure(src: &str, alt: &str, caption: &str) -> String {
    let caption = match caption.trim() {
        "" => String::new(),
        text => format!("<figcaption>{text}</figcaption>"),
    };
    format!(
        "<figure><img src=\"{}\" alt=\"{}\">{caption}</figure>",
        escape_attr(src),
        escape_attr(alt)
    )
}

fn gallery(pictures: &[String], columns: &str) -> String {
    format!(
        "\n\n<div class=\"gallery columns-{}\">{}</div>\n\n",
        escape_attr(columns),
        pictures.concat()
    )
}

fn link(href: &str, text: &str) -> String {
    format!(
        "<p><a href=\"{}\">{}</a></p>",
        escape_attr(href),
        escape_text(text)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::migrate::notes::Note;
    use crate::import::migrate::richtext::{self, Options};
    use crate::import::migrate::Limits;

    struct Uploads;

    impl Library for Uploads {
        fn upload(&self, id: u64) -> Option<(&str, &str, &str)> {
            match id {
                1 => Some(("https://o.example/1.jpg", "One", "")),
                2 => Some(("https://o.example/2.jpg", "", "Second <em>one</em>")),
                _ => None,
            }
        }

        fn attached(&self) -> Vec<u64> {
            vec![2]
        }
    }

    fn run(source: &str) -> (String, Vec<Note>) {
        let site = url::Url::parse("https://o.example").unwrap();
        let mut assets = Assets::new(Some(site), &Limits::default());
        let html = expand(source, &Uploads, &mut assets);
        let html = richtext::clean(
            &html,
            Options {
                autop: true,
                titles: false,
            },
            &mut assets,
        );
        richtext::check(&html).unwrap();
        (html, assets.finish().1.finish())
    }

    fn html(source: &str) -> String {
        run(source).0
    }

    #[test]
    fn captions_and_galleries_become_figures() {
        assert_eq!(
            html(
                r#"Text [caption id="attachment_1" align="alignleft" width="300"]<a href="https://o.example/1.jpg"><img src="https://o.example/1.jpg" alt="A" /></a> The <b>caption</b>[/caption] more"#
            ),
            r#"<p>Text</p><figure><img src="https://o.example/1.jpg" alt="A"><figcaption>The <strong>caption</strong></figcaption></figure><p>more</p>"#
        );
        assert_eq!(
            html(r#"[caption caption="Old &amp; style"]<img src="/1.jpg">[/caption]"#),
            r#"<figure><img src="https://o.example/1.jpg" alt=""><figcaption>Old &amp; style</figcaption></figure>"#
        );
        let two = r#"<figure><img src="https://o.example/2.jpg" alt=""><figcaption>Second <em>one</em></figcaption></figure>"#;
        assert_eq!(
            html(r#"[gallery columns="2" ids="1, 2,99"]"#),
            format!(
                r#"<ul data-gallery="2"><li><figure><img src="https://o.example/1.jpg" alt="One"></figure></li><li>{two}</li></ul>"#
            )
        );
        assert_eq!(html("[gallery]"), two);
    }

    #[test]
    fn players_become_embeds() {
        let video = r#"<figure data-embed="https://www.youtube.com/watch?v=dQw4w9WgXcQ"></figure>"#;
        for source in [
            "[embed]https://www.youtube.com/watch?v=dQw4w9WgXcQ[/embed]",
            r#"[embed width="100"]https://www.youtube.com/watch?v=dQw4w9WgXcQ[/embed]"#,
            "[youtube=https://www.youtube.com/watch?v=dQw4w9WgXcQ]",
            "[youtube https://www.youtube.com/watch?v=dQw4w9WgXcQ]",
            "[youtube id=”dQw4w9WgXcQ”]",
        ] {
            assert_eq!(html(source), video, "{source}");
        }
        let (out, notes) = run(r#"[audio mp3="/a.mp3"][/audio]"#);
        assert_eq!(
            out,
            r#"<figure><audio src="https://o.example/a.mp3" aria-label="a"></audio></figure>"#
        );
        assert!(notes.is_empty(), "{notes:?}");
    }

    #[test]
    fn unknown_shortcodes_are_removed_and_reported() {
        let (out, notes) = run(
            r#"[vc_row][vc_column width="1/2"]<p>Inside</p>[/vc_column][/vc_row] a [contact-form-7 id="5" title="Contact"] b [highlight color=red]c[/highlight]

[recent_posts]

[archives]"#,
        );
        assert_eq!(out, "<p>Inside</p><p>a b c</p>");
        let names: Vec<&str> = notes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "archives",
                "contact-form-7",
                "highlight",
                "recent_posts",
                "vc_column",
                "vc_row"
            ]
        );
        assert!(notes[2].detail.contains("text inside it stays"));
    }

    #[test]
    fn brackets_in_writing_stay() {
        for text in [
            "He said [sic] and [emphasis added] in 2020 [1].",
            "array[0] and [ ] todo [x] done",
            "[/nothing] and [unclosed thing=",
            "[see https://e.example/x]",
        ] {
            assert_eq!(html(text), format!("<p>{text}</p>"));
        }
        assert_eq!(
            html("Use [[gallery ids=\"1\"]] here"),
            "<p>Use [gallery ids=\"1\"] here</p>"
        );
        assert_eq!(
            html("<pre>[gallery]</pre><p>x <code>[audio]</code></p>"),
            "<pre><code>[gallery]</code></pre><p>x <code>[audio]</code></p>"
        );
        assert_eq!(html(r#"<p title="[gallery]">x</p>"#), "<p>x</p>");
    }

    #[test]
    fn code_samples_keep_their_text() {
        assert_eq!(
            html("[sourcecode language=\"php\"]\nif ($a[1] < 2) {\n\n}\n[/sourcecode]"),
            "<pre><code class=\"language-php\">if ($a[1] &lt; 2) {\n\n}</code></pre>"
        );
        assert_eq!(
            html("[code]a &lt; b[/code]"),
            "<pre><code>a &lt; b</code></pre>"
        );
    }

    #[test]
    fn hostile_text_stays_cheap() {
        for unit in [
            "[a",
            "[a x=\"",
            "[a]",
            "[/a]",
            "[a][/a]",
            "[[a]",
            "<pre>",
            "<a x=\"",
            "[caption]",
            "[embed]x",
            "[caption]<img",
            "[a x=y ",
            "<!--",
            "<",
            "[a x=y][/a",
            "[code]",
            "[a/",
        ] {
            let source = unit.repeat((1 << 20) / unit.len());
            let mut assets = Assets::new(None, &Limits::default());
            super::super::super::tests::in_time(unit, || expand(&source, &Uploads, &mut assets));
        }
        let nested = "[caption]".repeat(60_000) + &"[/caption]".repeat(60_000);
        let mut assets = Assets::new(None, &Limits::default());
        super::super::super::tests::in_time("nested", || expand(&nested, &Uploads, &mut assets));
    }
}
