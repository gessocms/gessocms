//! Markdown to HTML, and the template languages people mix into it.

use crate::import::migrate::assets::Assets;
use crate::import::migrate::markup::{escape_attr, escape_text};
use crate::import::migrate::notes::NoteKind;
use pulldown_cmark::{html, CowStr, Event, Options, Parser, Tag, TagEnd};
use std::collections::BTreeMap;

/// CommonMark with tables, task lists, strikethrough, footnotes and heading
/// attributes. HTML inside passes through: the caller cleans the result.
pub fn to_html(text: &str) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_HEADING_ATTRIBUTES;
    // A footnote starts with its number, in its first paragraph.
    let mut label: Option<CowStr<'_>> = None;
    let events = Parser::new_ext(text, options).map(|event| match event {
        Event::Start(Tag::FootnoteDefinition(name)) => {
            label = Some(name);
            Event::Html("".into())
        }
        Event::End(TagEnd::FootnoteDefinition) => Event::Html("".into()),
        Event::Start(Tag::Paragraph) => match label.take() {
            Some(name) => Event::Html(format!("<p><sup>{}</sup> ", escape_text(&name)).into()),
            None => Event::Start(Tag::Paragraph),
        },
        Event::FootnoteReference(name) => {
            Event::InlineHtml(format!("<sup>{}</sup>", escape_text(&name)).into())
        }
        other => other,
    });
    let mut out = String::with_capacity(text.len() * 5 / 4);
    html::push_html(&mut out, events);
    out
}

/// Which files a template tag can name.
#[derive(Default)]
pub struct Names {
    /// File name without ending, lowercase → address.
    pub by_name: BTreeMap<String, String>,
}

/// Replace what a site generator would have filled in. Code samples stay.
pub fn without_templates(text: &str, names: &Names, assets: &mut Assets) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fence: Option<&str> = None;
    let mut is_top = true;
    let mut templates = Templates {
        names,
        assets,
        in_code: None,
        absent: BTreeMap::new(),
    };
    let mut rest = text;
    while !rest.is_empty() {
        let end = rest.find('\n').map_or(rest.len(), |n| n + 1);
        let line = &rest[..end];
        let trimmed = line.trim();
        let mark = ["```", "~~~"].into_iter().find(|m| trimmed.starts_with(m));
        if let Some(open) = fence {
            out.push_str(line);
            if mark == Some(open) && trimmed.trim_start_matches(&open[..1]).is_empty() {
                fence = None;
            }
            rest = &rest[end..];
            continue;
        }
        if mark.is_some() && templates.in_code.is_none() {
            fence = mark;
            out.push_str(line);
            rest = &rest[end..];
            is_top = false;
            continue;
        }
        // MDX starts with the components it uses.
        if is_top && (trimmed.starts_with("import ") || trimmed.starts_with("export ")) {
            let is_code = trimmed.contains(" from ")
                || trimmed.contains('=')
                || trimmed.ends_with(['\'', '"', ';']);
            if is_code {
                rest = &rest[end..];
                continue;
            }
        }
        is_top &= trimmed.is_empty();
        if trimmed.starts_with("{:") && trimmed.ends_with('}') {
            rest = &rest[end..];
            continue;
        }
        if let Some(name) = trimmed.strip_prefix(":::") {
            let name: String = name
                .trim_start()
                .chars()
                .take_while(|c| c.is_alphanumeric() || *c == '-')
                .collect();
            if !name.is_empty() {
                templates.assets.note(
                    NoteKind::Block,
                    &name,
                    "The box around this text was removed. The text stays.",
                );
            }
            out.push('\n');
            rest = &rest[end..];
            continue;
        }
        // A tag may go over several lines, so it reads from the whole rest.
        let used = templates.line(rest, end, &mut out);
        rest = &rest[used..];
    }
    out
}

struct Templates<'a> {
    names: &'a Names,
    assets: &'a mut Assets,
    /// Inside `{% highlight %}`: how it ends.
    in_code: Option<&'static str>,
    /// Closing marks that were looked for in vain, with the bytes left behind
    /// the part that was searched. Keeps `[[[[…` from being searched again at
    /// every byte.
    absent: BTreeMap<&'static str, usize>,
}

const TAG_WINDOW: usize = 8 * 1024;

impl Templates<'_> {
    /// Copy at least the first `end` bytes of `text`. Returns how many were
    /// used: a tag that starts in the line may end after it.
    fn line(&mut self, text: &str, end: usize, out: &mut String) -> usize {
        let mut at = 0;
        while at < end {
            let rest = &text[at..];
            let Some(next) = rest[..end - at].find(['{', '`', '[', '!']) else {
                out.push_str(&rest[..end - at]);
                return end;
            };
            out.push_str(&rest[..next]);
            at += next;
            let rest = &text[at..];
            if rest.starts_with('`') && self.in_code.is_none() {
                let ticks = rest.bytes().take_while(|b| *b == b'`').count();
                let body = &rest[ticks..end - at];
                let close = body.find(&rest[..ticks]).map_or(ticks, |n| 2 * ticks + n);
                out.push_str(&rest[..close]);
                at += close;
                continue;
            }
            match self.tag(rest, out) {
                Some(used) => at += used,
                None => {
                    // `find` stopped at one of four ASCII characters.
                    out.push_str(&rest[..1]);
                    at += 1;
                }
            }
        }
        at
    }

    /// Handle a tag at the start of `s`. Returns its length.
    fn tag(&mut self, s: &str, out: &mut String) -> Option<usize> {
        let absent = &mut self.absent;
        let mut between = |open: &str, close: &'static str| {
            let body = s.strip_prefix(open)?;
            let mut end = body.len().min(TAG_WINDOW);
            while !body.is_char_boundary(end) {
                end -= 1;
            }
            // `s` is always the rest of the same text.
            let searched = absent.get(close).map_or(0, |left| {
                let mut n = body.len().saturating_sub(left + close.len()).min(end);
                while !body.is_char_boundary(n) {
                    n -= 1;
                }
                n
            });
            match body[searched..end].find(close) {
                Some(n) => {
                    let n = searched + n;
                    Some((&body[..n], open.len() + n + close.len()))
                }
                None => {
                    absent.insert(close, body.len() - end);
                    None
                }
            }
        };
        if let Some(end) = self.in_code {
            let (body, len) = between("{%", "%}").or_else(|| between("{{<", ">}}"))?;
            if body.trim_matches(['-', ' ']) == end {
                self.in_code = None;
                out.push_str("\n```\n");
                return Some(len);
            }
            return None;
        }
        // Hugo's way to show a shortcode instead of running it.
        for (open, close, from, to) in [
            ("{{</*", "*/>}}", "{{<", ">}}"),
            ("{{%/*", "*/%}}", "{{%", "%}}"),
        ] {
            if let Some((body, len)) = between(open, close) {
                out.push_str(&format!("{from}{body}{to}"));
                return Some(len);
            }
        }
        if let Some((body, len)) = between("{{<", ">}}").or_else(|| between("{{%", "%}}")) {
            self.shortcode(body.trim(), out);
            return Some(len);
        }
        if let Some((body, len)) = between("{{", "}}") {
            self.variable(body.trim_matches('-').trim(), out);
            return Some(len);
        }
        if let Some((body, len)) = between("{%", "%}") {
            self.liquid(body.trim_matches('-').trim(), out);
            return Some(len);
        }
        if let Some((_, len)) = between("{/*", "*/}") {
            return Some(len);
        }
        // `[link](x){:target="_blank"}` in Jekyll.
        if let Some((body, len)) = between("{:", "}") {
            if !body.contains('\n') && out.ends_with([')', ']', '*', '`', '"']) {
                return Some(len);
            }
        }
        if let Some((body, len)) = between("![[", "]]") {
            let src = body.split('|').next().unwrap_or(body).trim();
            if !src.contains('\n') {
                out.push_str(&format!("<img src=\"{}\">", escape_attr(src)));
                return Some(len);
            }
        }
        if let Some((body, len)) = between("[[", "]]") {
            let (name, label) = body.split_once('|').unwrap_or((body, body));
            if !body.contains(['\n', '[']) {
                match self.address(name) {
                    Some(href) => out.push_str(&anchor(&href, label.trim())),
                    None => out.push_str(&escape_text(label.trim())),
                }
                return Some(len);
            }
        }
        None
    }

    fn address(&self, name: &str) -> Option<String> {
        let (name, anchor) = match name.split_once('#') {
            Some((name, anchor)) => (name, format!("#{anchor}")),
            None => (name, String::new()),
        };
        let name = name.trim().trim_matches(['"', '\'', '/']).to_lowercase();
        let name = name.strip_suffix(".md").unwrap_or(&name);
        let name = name.strip_suffix("/index").unwrap_or(name);
        let last = name.rsplit('/').next().unwrap_or(name);
        let address = self.names.by_name.get(last)?;
        Some(format!("{address}{anchor}"))
    }

    /// Hugo: `{{< figure src="a.png" >}}`.
    fn shortcode(&mut self, body: &str, out: &mut String) {
        let body = body.trim_end_matches('/').trim();
        let is_end = body.starts_with('/');
        let body = body.trim_start_matches('/').trim();
        let (name, rest) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
        let args = arguments(rest);
        let get = |keys: &[&str]| {
            keys.iter()
                .find_map(|k| args.iter().find(|(key, _)| key == k))
                .map(|(_, v)| v.as_str())
        };
        match name {
            _ if is_end => {}
            "figure" | "img" | "image" if get(&["src", ""]).is_some() => {
                let caption = get(&["caption", "title"]).unwrap_or("");
                out.push_str(&format!(
                    "\n\n<figure><img src=\"{}\" alt=\"{}\"><figcaption>{}</figcaption></figure>\n\n",
                    escape_attr(get(&["src", ""]).unwrap_or("")),
                    escape_attr(get(&["alt"]).unwrap_or("")),
                    escape_text(caption)
                ));
            }
            "youtube" if get(&["id", ""]).is_some() => out.push_str(&embed(&format!(
                "https://www.youtube.com/watch?v={}",
                get(&["id", ""]).unwrap_or("")
            ))),
            "vimeo" if get(&["id", ""]).is_some() => out.push_str(&embed(&format!(
                "https://vimeo.com/{}",
                get(&["id", ""]).unwrap_or("")
            ))),
            "ref" | "relref" => match self.address(get(&["path", ""]).unwrap_or("")) {
                Some(href) => out.push_str(&href),
                None => {
                    self.assets.note(
                        NoteKind::Reference,
                        get(&["path", ""]).unwrap_or("ref"),
                        "The link names a file that is not in the archive.",
                    );
                    out.push('#');
                }
            },
            "highlight" => {
                out.push_str(&format!("\n```{}\n", get(&[""]).unwrap_or("")));
                self.in_code = Some("/highlight");
            }
            "" => {}
            name => self.unknown(name),
        }
    }

    fn unknown(&mut self, name: &str) {
        self.assets.note(
            NoteKind::Shortcode,
            name,
            "This template tag was removed. What it showed is not in the export.",
        );
    }

    /// `{{ site.baseurl }}`, `{{ '/x' | relative_url }}`, `{{ page.title }}`.
    fn variable(&mut self, body: &str, out: &mut String) {
        let (value, filter) = body.split_once('|').unwrap_or((body, ""));
        let value = value.trim();
        let filter = filter.trim();
        let quoted = ['"', '\'']
            .into_iter()
            .find_map(|q| value.strip_prefix(q)?.strip_suffix(q));
        if let Some(path) = quoted {
            if ["relative_url", "absolute_url", "url", "relURL", "absURL"].contains(&filter)
                || filter.is_empty()
            {
                out.push_str(path);
                return;
            }
        }
        match value {
            "site.baseurl" | "site.url" | "site.github.url" | "site.BaseURL" | ".Site.BaseURL" => {}
            _ => self.unknown(&format!("{{{{ {value} }}}}")),
        }
    }

    /// Jekyll and Eleventy: `{% include x.html %}`.
    fn liquid(&mut self, body: &str, out: &mut String) {
        let (name, rest) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
        match name {
            "raw" | "endraw" | "comment" | "endcomment" => {}
            "highlight" => {
                let language = rest.split_whitespace().next().unwrap_or("");
                out.push_str(&format!("\n```{language}\n"));
                self.in_code = Some("endhighlight");
            }
            "link" | "post_url" => match self.address(rest) {
                Some(href) => out.push_str(&href),
                None => {
                    self.assets.note(
                        NoteKind::Reference,
                        rest.trim(),
                        "The link names a file that is not in the archive.",
                    );
                    out.push('#');
                }
            },
            name if name.starts_with("end") => {}
            name => self.unknown(name),
        }
    }
}

fn anchor(href: &str, label: &str) -> String {
    format!(
        "<a href=\"{}\">{}</a>",
        escape_attr(href),
        escape_text(label)
    )
}

fn embed(url: &str) -> String {
    format!(
        "\n\n<figure data-embed=\"{}\"></figure>\n\n",
        escape_attr(url)
    )
}

/// `src="a b" 42 x=1`: positional values have an empty name.
fn arguments(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = s.trim_start();
    while !rest.is_empty() && out.len() < 50 {
        let key_len = rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
            .count();
        let (key, value) = match rest[key_len..].strip_prefix('=') {
            Some(value) if key_len > 0 => (&rest[..key_len], value),
            _ => ("", rest),
        };
        let quote = value
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '`' | '\''));
        let (value, after) = match quote {
            Some(q) => {
                let body = &value[1..];
                let end = body.find(q).unwrap_or(body.len());
                (&body[..end], body[end..].strip_prefix(q).unwrap_or(""))
            }
            None => {
                let end = value.find(char::is_whitespace).unwrap_or(value.len());
                value.split_at(end)
            }
        };
        out.push((key.to_owned(), value.to_owned()));
        rest = after.trim_start();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::migrate::notes::Note;
    use crate::import::migrate::richtext;
    use crate::import::migrate::Limits;

    fn run(text: &str) -> (String, Vec<Note>) {
        let site = url::Url::parse("https://o.example").unwrap();
        let mut assets = Assets::new(Some(site), &Limits::default());
        let names = Names {
            by_name: [("second-post".to_owned(), "/blog/second-post/".to_owned())].into(),
        };
        let text = without_templates(text, &names, &mut assets);
        let html = richtext::clean(&to_html(&text), richtext::Options::default(), &mut assets);
        richtext::check(&html).unwrap_or_else(|e| panic!("{e}: {html}"));
        (html, assets.finish().1.finish())
    }

    fn html(text: &str) -> String {
        run(text).0
    }

    #[test]
    fn markdown_becomes_rich_text() {
        assert_eq!(
            html("# One\n\nA *b* **c** ~~d~~ `e` [f](/x \"t\")  \ng\n\n- [x] h\n- [ ] i\n\n1. j\n   - k\n"),
            "<h2>One</h2><p>A <em>b</em> <strong>c</strong> <s>d</s> <code>e</code> <a href=\"/x\">f</a><br>g</p>\
             <ul><li data-checked=\"true\">h</li><li data-checked=\"false\">i</li></ul>\
             <ol><li>j<ul><li>k</li></ul></li></ol>"
        );
        assert_eq!(
            html("| a | b |\n|---|---|\n| 1 | 2 |\n\n```js\nlet a = '<b>';\n```\n\n> q\n\n![alt](/p.png \"t\")"),
            "<table><thead><tr><th>a</th><th>b</th></tr></thead><tbody><tr><td>1</td><td>2</td></tr></tbody></table>\
             <pre><code class=\"language-js\">let a = '&lt;b&gt;';</code></pre><blockquote><p>q</p></blockquote>\
             <figure><img src=\"https://o.example/p.png\" alt=\"alt\"></figure>"
        );
        assert_eq!(
            html("Text[^1].\n\n[^1]: The *note*.\n"),
            "<p>Text<sup>1</sup>.</p><p><sup>1</sup> The <em>note</em>.</p>"
        );
        assert_eq!(
            html("a <span onclick=x>b</span><script>x</script>"),
            "<p>a b</p>"
        );
    }

    #[test]
    fn hugo_tags_are_resolved_or_reported() {
        let (out, notes) = run(
            "{{< figure src=\"/a.png\" caption=\"A cat\" alt=\"Cat\" >}}\n\nSee [it]({{< ref \"second-post.md\" >}}).\n\n{{< youtube dQw4w9WgXcQ >}}\n\n{{% notice tip %}}\nKeep **me**\n{{% /notice %}}\n\n{{< highlight go >}}\na := `{{ x }}`\n{{< /highlight >}}\n\nUse `{{< x >}}` or {{</* gallery */>}}",
        );
        assert_eq!(
            out,
            "<figure><img src=\"https://o.example/a.png\" alt=\"Cat\"><figcaption>A cat</figcaption></figure>\
             <p>See <a href=\"/blog/second-post/\">it</a>.</p>\
             <figure data-embed=\"https://www.youtube.com/watch?v=dQw4w9WgXcQ\"></figure>\
             <p>Keep <strong>me</strong></p><pre><code class=\"language-go\">a := `{{ x }}`</code></pre>\
             <p>Use <code>{{&lt; x &gt;}}</code> or {{&lt; gallery &gt;}}</p>"
        );
        assert_eq!(notes.len(), 1);
        assert_eq!(
            (notes[0].kind, notes[0].name.as_str()),
            (NoteKind::Shortcode, "notice")
        );
    }

    #[test]
    fn liquid_and_mdx_are_resolved_or_reported() {
        let (out, notes) = run(
            "import X from './x.astro'\n\n![a]({{ site.baseurl }}/a.png){:.wide}\n{: .note}\n[b]({{ '/b/' | relative_url }}) [c]({% link _posts/second-post.md %})\n\n{% highlight ruby linenos %}\nputs 1\n{% endhighlight %}\n\n{% include video.html\n   id=\"1\" %}\n\n<Callout type=\"info\">Hi</Callout>\n\n:::tip\nInside\n:::\n\n{/* gone */}[[Second-Post|this]] and [[Missing]] {{ page.title }}",
        );
        assert_eq!(
            out,
            "<figure><img src=\"https://o.example/a.png\" alt=\"a\"></figure>\
             <p><a href=\"/b/\">b</a> <a href=\"/blog/second-post/\">c</a></p>\
             <pre><code class=\"language-ruby\">puts 1</code></pre><p>Hi</p><p>Inside</p>\
             <p><a href=\"/blog/second-post/\">this</a> and Missing</p>"
        );
        let names: Vec<&str> = notes.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["include", "{{ page.title }}", "tip", "callout"]);
    }

    #[test]
    fn hostile_markdown_stays_cheap() {
        for unit in [
            "[", "![", "*a_", "`", "``x`", "> ", "- ", "<a", "{{", "{{<", "{%", "[[", "![[", "{:",
            "[a](", "|", "[^1]: ", "[x]: y\n", "\\", "&", "~~~", "* * ", "1. ", "a\n===\n", "<!--",
        ] {
            let text = unit.repeat((1 << 18) / unit.len());
            let mut assets = Assets::new(None, &Limits::default());
            let start = std::time::Instant::now();
            let text = without_templates(&text, &Names::default(), &mut assets);
            let html = to_html(&text);
            let a = start.elapsed();
            richtext::clean(&html, richtext::Options::default(), &mut assets);
            let took = start.elapsed();
            assert!(took.as_secs() < 5, "{unit:?}: {a:?} {took:?}");
        }
    }
}
