use super::*;
use serde_json::Value;

const ID: &str = "abababababababababababababababababababababababababababababababab";

fn name(src: &str) -> Option<String> {
    let file = src.strip_prefix("/media/")?;
    Some(format!("media/{}", &file[..6]))
}

fn find(name: &str) -> Option<Picture> {
    let id = name.strip_prefix("media/")?;
    ID.starts_with(id).then(|| Picture {
        src: format!("/media/{ID}.jpg"),
        size: Some((800, 600)),
    })
}

fn md(html: &str) -> String {
    to_markdown(html, Form::Text, &name)
}

fn html(text: &str) -> String {
    from_markdown(text, "", Form::Text, &find).unwrap()
}

/// Addresses that only differ in where they lead must not share a name.
fn by_whole_address(src: &str) -> Option<String> {
    src.strip_prefix("/media/")
        .map(|file| format!("media/{file}"))
}

fn from_whole_address(name: &str) -> Option<Picture> {
    let file = name.strip_prefix("media/")?;
    Some(Picture {
        src: format!("/media/{file}"),
        size: None,
    })
}

#[test]
fn rich_text_reads_as_markdown() {
    let image = format!("<img src=\"/media/{ID}.jpg\" alt=\"A cat\" width=\"8\" height=\"6\">");
    for (from, to) in [
        ("<p>One <strong>two</strong> <em>three</em></p>", "One **two** *three*"),
        ("<p>Loose</p><p>lines<br>break</p>", "Loose\n\nlines\\\nbreak"),
        ("Words without a block", "Words without a block"),
        ("<h2>Title</h2><h4>Small</h4>", "## Title\n\n#### Small"),
        ("<p>a<strong>b </strong>c</p>", "a**b** c"),
        ("<p><strong><em>x</em></strong></p>", "**_x_**"),
        ("<p>H<sub>2</sub>O <u>u</u> <mark>m</mark></p>", "H<sub>2</sub>O <u>u</u> <mark>m</mark>"),
        ("<p>5 * 3 = snake_case, C# &amp; 1 &lt; 2</p>", "5 * 3 = snake_case, C# & 1 < 2"),
        ("<p># not a title</p><p>- no list</p><p>1. no</p>", "\\# not a title\n\n\\- no list\n\n1\\. no"),
        ("<ul><li>a</li><li>b<ol><li>c</li></ol></li></ul>", "- a\n- b\n  1. c"),
        ("<ul><li data-checked=\"true\">done</li><li data-checked=\"false\">open</li></ul>", "- [x] done\n- [ ] open"),
        ("<ol start=\"3\"><li>c</li></ol>", "3. c"),
        ("<blockquote><p>q</p><p>r</p></blockquote>", "> q\n>\n> r"),
        ("<pre><code class=\"language-js\">let a = `1`;</code></pre>", "```js\nlet a = `1`;\n```"),
        ("<p><code>a</code> <code>`b`</code></p>", "`a` `` `b` ``"),
        ("<p><a href=\"/x\" rel=\"noopener\" target=\"_blank\">x</a></p><hr>", "[x](/x)\n\n---"),
        ("<table><thead><tr><th>a</th><th>b</th></tr></thead><tbody><tr><td>1|2</td><td></td></tr></tbody></table>", "| a | b |\n|---|---|\n| 1\\|2 |  |"),
    ] {
        assert_eq!(md(from), to);
        assert_eq!(from_markdown(to, from, Form::Text, &find).unwrap(), from);
    }
    assert_eq!(
        md(&format!("<figure>{image}</figure>")),
        "![A cat](media/ababab)"
    );
    assert_eq!(
        md(&format!(
            "<figure data-size=\"small\">{image}<figcaption>By <em>Ana</em></figcaption></figure>"
        )),
        "![A cat](media/ababab \"By *Ana*\")"
    );
}

#[test]
fn galleries_callouts_folds_and_buttons_have_a_form() {
    let image = format!("<img src=\"/media/{ID}.jpg\" alt=\"A cat\" width=\"800\" height=\"600\">");
    let callout = "<aside data-tone=\"warning\"><p>Mind <strong>it</strong></p><p>b</p></aside>";
    let fold =
        "<details><summary>How <em>long</em>?</summary><p>An hour</p><ul><li>a</li></ul></details>";
    let button = "<p data-button=\"filled\"><a href=\"/order\">Order &amp; pay</a></p>";
    let gallery = format!(
        "<ul data-gallery=\"2\"><li><figure>{image}<figcaption>By <em>Ana</em></figcaption></figure></li>\
         <li><figure><a href=\"/x\">{image}</a></figure></li></ul>"
    );
    for (from, to) in [
        (callout, "> [!WARNING]\n> Mind **it**\n>\n> b"),
        (
            fold,
            "<details><summary>How <em>long</em>?</summary>\n\nAn hour\n\n- a\n\n</details>",
        ),
        (button, button),
        (
            &gallery,
            "<ul data-gallery=\"2\">\n\n![A cat](media/ababab \"By *Ana*\")\n\n\
             [![A cat](media/ababab)](/x)\n\n</ul>",
        ),
    ] {
        assert_eq!(md(from), to);
        // Also without a text before it that it could be taken from.
        let read = shape(&parse(&html(to)), false);
        assert_eq!(read, shape(&parse(from), false));
    }
    // What others write for the same.
    let other = html("> [!IMPORTANT]\n> a");
    assert!(other.starts_with("<aside data-tone=\"note\">"), "{other}");
    let quote = html("> \\[!TIP\\]\n> a");
    assert!(quote.starts_with("<blockquote>"), "{quote}");
}

#[test]
fn markdown_becomes_rich_text() {
    let image = |alt: &str| {
        format!("<img src=\"/media/{ID}.jpg\" alt=\"{alt}\" width=\"800\" height=\"600\">")
    };
    for (from, to) in [
        ("# Title\n\nText", "<h2>Title</h2><p>Text</p>".to_owned()),
        ("a\nb", "<p>a b</p>".into()),
        (
            "![A cat](media/abab)",
            format!("<figure>{}</figure>", image("A cat")),
        ),
        (
            "a ![A cat](media/abab) b",
            format!("<p>a {} b</p>", image("A cat")),
        ),
        (
            "![A cat](media/abab \"By *Ana*\")",
            format!(
                "<figure>{}<figcaption>By <em>Ana</em></figcaption></figure>",
                image("A cat")
            ),
        ),
        (
            "- [x] a\n- [ ] b",
            "<ul><li data-checked=\"true\">a</li><li data-checked=\"false\">b</li></ul>".into(),
        ),
        (
            "a <b onclick=x>b</b> \\<script>",
            "<p>a <b>b</b> &lt;script&gt;</p>".into(),
        ),
        (
            "[y](https://a.example/?b=1&c=2)",
            "<p><a href=\"https://a.example/?b=1&amp;c=2\">y</a></p>".into(),
        ),
        ("&eacute; &lt;b&gt;", "<p>é &lt;b&gt;</p>".into()),
    ] {
        assert_eq!(html(from), to, "{from}");
    }
}

/// Leaving it out without a word would lose what somebody wrote.
#[test]
fn what_rich_text_does_not_hold_is_refused() {
    let read = |text: &str| from_markdown(text, "", Form::Text, &find).unwrap_err();
    for tag in [
        "<script>",
        "<span class=\"x\">",
        "<div>",
        "<iframe src=\"https://a.test\">",
    ] {
        let found = read(&format!("a {tag}b"));
        assert_eq!(found, MarkdownError::Html(tag.into()));
        assert!(matches!(read(&format!("{tag}b")), MarkdownError::Html(_)));
    }
    for link in [
        "[x](javascript:alert)",
        "[x](data:text/html,x)",
        "[x](<a b>)",
        "[x]()",
    ] {
        assert!(matches!(read(link), MarkdownError::Link(_)), "{link}");
    }
    for link in ["<a>x</a>", "a <A HREF=\"javascript:x\">x</A>"] {
        assert!(matches!(read(link), MarkdownError::Link(_)), "{link}");
    }
}

#[test]
fn what_markdown_cannot_hold_is_kept() {
    let wide = "<table><tbody><tr><td colspan=\"2\">a</td></tr><tr><td>b</td><td>c</td></tr></tbody></table>";
    let film = "<figure data-embed=\"https://www.youtube.com/watch?v=dQw4w9WgXcQ\"></figure>";
    let old = format!("<p>One</p>{wide}<p>Two</p>{film}");
    let text = md(&old);
    let ids: Vec<&str> = text.split("{{keep ").skip(1).map(|t| &t[..4]).collect();
    assert_eq!(
        text,
        format!(
            "One\n\n{{{{keep {}: table 2x2}}}}\n\nTwo\n\n{{{{keep {}: embed www.youtube.com}}}}",
            ids[0], ids[1]
        )
    );
    let read = |text: &str| from_markdown(text, &old, Form::Text, &find);
    assert_eq!(read(&text).unwrap(), old);
    let changed = text.replace("One", "**New**");
    assert_eq!(
        read(&changed).unwrap(),
        format!("<p><strong>New</strong></p>{wide}<p>Two</p>{film}")
    );
    assert_eq!(
        read("Only this").unwrap_err(),
        MarkdownError::Lost(vec![
            format!("{{{{keep {}: table 2x2}}}}", ids[0]),
            format!("{{{{keep {}: embed www.youtube.com}}}}", ids[1]),
        ])
    );
    assert_eq!(
        read(&format!("{text}\n\n{{{{keep zzzz}}}}")).unwrap_err(),
        MarkdownError::UnknownKeep("zzzz".into())
    );
    assert_eq!(
        read(&format!("{text}\n\n{{{{keep {}}}}}", ids[0])).unwrap_err(),
        MarkdownError::UnknownKeep(ids[0].into())
    );
    assert_eq!(
        read(&text.replace("One\n\n", "One ")).unwrap_err(),
        MarkdownError::KeepInLine(ids[0].into())
    );
    // Words that only look like one.
    let said = "<p>Write {{keep k3f9: x}} there</p>";
    assert_eq!(
        from_markdown(&md(said), said, Form::Text, &find).unwrap(),
        said
    );
    assert_eq!(html(&md(said)), said);
}

#[test]
fn a_block_nobody_touched_keeps_its_html() {
    let old = format!(
        "<p>A <b>bold</b> <a href=\"/x\" rel=\"nofollow\">link</a></p><p></p><figure data-size=\"small\"><img src=\"/media/{ID}.jpg\" alt=\"\" width=\"9\" height=\"9\"></figure><p>End</p>"
    );
    let text = md(&old);
    let read = |text: &str| from_markdown(text, &old, Form::Text, &find).unwrap();
    assert_eq!(read(&text), old);
    assert_eq!(read(&text.replace("End", "Fin")), old.replace("End", "Fin"));
    // A touched one keeps what Markdown does not say about a link or picture.
    assert_eq!(
        read(&text.replace("[link]", "[a link]").replace("![]", "![Cat]")),
        // The empty line stood behind the paragraph that is new now.
        old.replace("<b>bold</b>", "<strong>bold</strong>")
            .replace("<p></p>", "")
            .replace(">link<", ">a link<")
            .replace("alt=\"\"", "alt=\"Cat\"")
    );
}

#[test]
fn what_stands_in_a_text_twice_keeps_what_each_of_them_has() {
    let photo = |size: &str, says: &str| {
        format!("<figure data-size=\"{size}\"><img src=\"/media/{ID}.jpg\" alt=\"Cat\" width=\"800\" height=\"600\"><figcaption>{says}</figcaption></figure>")
    };
    let changed = |old: &str, was: &str, now: &str| {
        let text = md(old);
        assert!(text.contains(was), "{text}");
        let new = from_markdown(&text.replace(was, now), old, Form::Text, &find).unwrap();
        assert_eq!(new, old.replace(was, now));
    };
    let two = photo("small", "One") + &photo("full", "Two");
    changed(&two, "Two", "Second");
    changed(&two, "One", "First");
    // Both at once, and a picture that was taken out before the changed one.
    let read = |text: &str| from_markdown(text, &two, Form::Text, &find).unwrap();
    let text = md(&two).replace("One", "First").replace("Two", "Second");
    assert_eq!(
        read(&text),
        photo("small", "First") + &photo("full", "Second")
    );
    assert_eq!(
        read(md(&two).split("\n\n").nth(1).unwrap()),
        photo("full", "Two")
    );

    // Small in its line, and only a word beside it is another one.
    let icon = format!("<p>Open <img src=\"/media/{ID}.jpg\" alt=\"\" width=\"24\" height=\"24\"> today, <img src=\"/media/{ID}.jpg\" alt=\"\" width=\"48\"> late</p>");
    changed(&icon, "today", "tomorrow");

    let links = "<p><a href=\"/x\">Here</a> or <a href=\"/x\" target=\"_blank\">there</a>, now</p>";
    let links = crate::sanitize_rich_text(links);
    assert!(links.contains("_blank"));
    changed(&links, "now", "then");
    changed(&links, "there", "over there");
}

#[test]
fn pictures_come_from_the_library() {
    let read = |text: &str| from_markdown(text, "", Form::Text, &find);
    for bad in [
        "![x](https://evil.example/a.png)",
        "<img src=\"https://evil.example/a.png\">",
        "![x](media/zzzz)",
        "[x](media/zzzz)",
        "![x](/logo.png)",
    ] {
        assert!(
            matches!(read(bad), Err(MarkdownError::Picture(_))),
            "{bad}: {:?}",
            read(bad)
        );
    }
    // One that is there already may stay, whether the library knows it or not.
    let old = format!(
        "<p>a <img src=\"/media/{}.png\" alt=\"\"> b</p>",
        "c".repeat(64)
    );
    let text = to_markdown(&old, Form::Text, &|_| None).replace('b', "e");
    let read = from_markdown(&text, &old, Form::Text, &find);
    assert_eq!(read.unwrap(), old.replace(" b<", " e<"));
}

#[test]
fn a_line_stays_a_line() {
    let read = |text: &str, old: &str| from_markdown(text, old, Form::Line, &find);
    assert_eq!(read("a **b**", "").unwrap(), "a <strong>b</strong>");
    assert_eq!(read("a\n\nb", "").unwrap_err(), MarkdownError::Lines);
    assert_eq!(read("- a", "").unwrap_err(), MarkdownError::Lines);
    let old = "Pay for the <i>team</i><br>not more";
    let text = to_markdown(old, Form::Line, &name);
    assert_eq!(text, "Pay for the *team*<br>not more");
    assert_eq!(read(&text, old).unwrap(), old);
}

/// Every text of the shared cases goes out and comes back the same, and an edit
/// somewhere else leaves it alone.
#[test]
fn the_shared_cases_go_out_and_come_back() {
    let cases: Value =
        serde_json::from_str(include_str!("../../tests/richtext_cases.json")).unwrap();
    let mut seen = 0;
    for list in ["clean", "canonical"] {
        for row in cases[list].as_array().unwrap() {
            let raw = match row {
                Value::Array(row) => row.last().unwrap(),
                row => row,
            };
            let stored = crate::sanitize_rich_text(raw.as_str().unwrap());
            check(&stored);
            seen += 1;
        }
    }
    assert!(seen > 80, "{seen}");
}

fn check(stored: &str) {
    let want = shape(&parse(stored), false);
    let text = to_markdown(stored, Form::Text, &by_whole_address);
    let back = from_markdown(&text, stored, Form::Text, &from_whole_address)
        .unwrap_or_else(|e| panic!("{e:?}\n{stored}\n{text}"));
    assert_eq!(shape(&parse(&back), false), want, "\n{stored}\n{text}");
    let more = format!("{text}\n\nMore");
    let back = from_markdown(&more, stored, Form::Text, &from_whole_address).unwrap();
    assert_eq!(
        shape(&parse(&back), false),
        format!("{want}<p>More</p>"),
        "\n{stored}\n{more}"
    );
}

/// Random texts out of what makes Markdown stumble.
#[test]
fn random_texts_go_out_and_come_back() {
    let bits = [
        "a",
        "b c",
        " ",
        "*",
        "**",
        "_",
        "__",
        "~",
        "~~",
        "`",
        "``",
        "[",
        "]",
        "(",
        ")",
        "!",
        "\\",
        "&amp;",
        "&lt;",
        "&gt;",
        "&amp;amp;",
        "#",
        "# ",
        "- ",
        "+ ",
        "1. ",
        "12)",
        "|",
        "---",
        "===",
        "{{keep ab12: x}}",
        "{{",
        "}}",
        "é",
        "\u{a0}",
        "&nbsp;",
        "<br>",
        "\n",
        ":",
        "\"",
        "https://a.example",
        "[x]: y",
    ];
    let marks = ["strong", "b", "em", "i", "s", "u", "code", "sub", "mark"];
    let mut seed: u64 = 7;
    let mut next = |max: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % max
    };
    let mut kept = 0;
    for _ in 0..1000 {
        let mut out = String::new();
        for _ in 0..=next(3) {
            let mut words = String::new();
            for _ in 0..=next(7) {
                match next(5) {
                    0 => {
                        let mark = marks[next(marks.len())];
                        words += &format!(
                            "<{mark}>{}{}</{mark}>",
                            bits[next(bits.len())],
                            bits[next(bits.len())]
                        );
                    }
                    1 => {
                        words += &format!(
                            "<a href=\"/a(b)?c=1&amp;d={}\">{}</a>",
                            next(9),
                            bits[next(bits.len())]
                        );
                    }
                    _ => words += bits[next(bits.len())],
                }
            }
            out += &match next(11) {
                8 => format!("<aside data-tone=\"tip\"><p>{words}</p><ul><li>{words}</li></ul></aside>"),
                9 => format!("<details><summary>{words}</summary><p>{words}</p><blockquote><p>{words}</p></blockquote></details>"),
                10 => "<p data-button=\"outline\"><a href=\"/a(b)?c=1&amp;d=2\" rel=\"noopener\" target=\"_blank\">*Go* &amp; see</a></p>".into(),
                0 => format!("<h{0}>{words}</h{0}>", 2 + next(5)),
                1 => format!("<ul><li>{words}</li><li><p>x</p>{words}</li></ul>"),
                2 => format!("<ol start=\"{}\"><li>{words}<ul><li>{words}</li></ul></li></ol>", 2 + next(9)),
                3 => format!("<blockquote><p>{words}</p></blockquote>"),
                4 => format!("<table><thead><tr><th>{words}</th></tr></thead><tbody><tr><td>{words}</td></tr></tbody></table>"),
                5 => words,
                6 => format!("<pre><code>{}</code></pre>", bits[next(bits.len())]),
                _ => format!("<p>{words}</p>"),
            };
        }
        let stored = crate::sanitize_rich_text(&out);
        check(&stored);
        let text = md(&stored.replace("{{keep ab12: x}}", ""));
        kept += text.matches("{{keep ").count();
    }
    // Nearly everything has a form of its own.
    assert!(kept < 200, "{kept}");
}

/// Four times the text may take about four times as long, and not sixteen times.
/// Both sizes run on the same machine, so how fast that is does not count, and
/// a moment in which it was busy does not either: the best of each is compared.
fn grows_evenly(what: &str, text: impl Fn(usize) -> String, read: impl Fn(&str)) {
    const SMALL: usize = 32 << 10;
    let texts = [text(SMALL), text(4 * SMALL)];
    let mut best = [std::time::Duration::MAX; 2];
    for _ in 0..8 {
        for (text, best) in texts.iter().zip(&mut best) {
            let start = std::time::Instant::now();
            read(text);
            *best = start.elapsed().min(*best);
        }
        if best[1] < best[0] * 8 {
            return;
        }
    }
    panic!("{what:?}: {best:?}");
}

#[test]
fn hostile_text_stays_cheap() {
    // So deep that no more blocks and marks are opened.
    let deep = "<blockquote>".repeat(70);
    for (before, unit) in [
        ("", "["),
        ("", "!["),
        ("", "*a_"),
        ("", "`"),
        ("", "> "),
        ("", "- "),
        ("", "<a"),
        ("", "{{keep a}}"),
        ("", "[a]("),
        ("", "|"),
        ("", "<b>"),
        ("", "&"),
        ("", "~~"),
        ("", "1. "),
        ("", "a\n===\n"),
        ("", "<!--"),
        ("", "<!----> "),
        ("", "<li>"),
        ("", "<x> "),
        ("", "<table><tr><td>x</table>"),
        ("<p>", "<a href=x "),
        (&deep, "<b> "),
        (&deep, "<p> "),
        (&deep, "<li> "),
    ] {
        grows_evenly(
            unit,
            |size| before.to_owned() + &unit.repeat(size / unit.len()),
            |text| {
                let _ = from_markdown(text, "", Form::Text, &find);
                let stored = crate::sanitize_rich_text(text);
                let _ = md(&stored);
            },
        );
    }
}

#[test]
fn many_blocks_that_are_the_same_each_have_an_id() {
    let table = "<table><tbody><tr><td colspan=\"2\">Wide</td></tr></tbody></table>";
    // Each id follows from the one before, as in texts that apps have read.
    let few = md(&table.repeat(3));
    assert_eq!(
        few,
        "{{keep b224: table 1x1}}\n\n{{keep c69n: table 1x1}}\n\n{{keep radx: table 1x1}}"
    );
    let html = table.repeat(3000);
    let text = md(&html);
    assert!(text.starts_with(&few));
    let ids: HashSet<&str> = text.split("\n\n").collect();
    assert_eq!(ids.len(), 3000);
    assert_eq!(from_markdown(&text, &html, Form::Text, &find), Ok(html));
}

#[test]
fn a_link_inside_a_link_is_no_link() {
    let link = |text: &str| from_markdown(text, "", Form::Text, &find);
    let many = format!("<p>{}", "<a href=x ".repeat(2000));
    assert!(matches!(link(&many), Err(MarkdownError::Link(_))));
    // As many that end are fine.
    let many = "<a href=\"/x\">y</a> ".repeat(2000);
    assert_eq!(link(&many).unwrap().matches("href=").count(), 2000);
}

#[test]
fn for_other_programs_nothing_is_a_keep() {
    let film = format!(
        "<p>Before</p><figure><video src=\"/media/{ID}.mp4\"></video><figcaption>A film</figcaption></figure>\
         <table><tbody><tr><td colspan=\"2\">Wide</td></tr></tbody></table>\
         <p><img src=\"/media/{ID}.jpg\" alt=\"A cat\"></p>\
         <p>Read <a href=\"/media/{ID}.pdf\">the list</a>.</p>\
         <ul data-gallery=\"2\"><li><figure><img src=\"/media/{ID}.png\" alt=\"A dog\"></figure></li></ul>\
         <aside data-tone=\"tip\"><p>Bring <a href=\"/media/{ID}.txt\">a coat</a>.</p></aside>\
         <details><summary>How late?</summary><p>Until <a href=\"/media/{ID}.csv\">nine</a>.</p></details>\
         <p data-button=\"fill\"><a href=\"/media/{ID}.zip\">Take it along</a></p>"
    );
    assert!(md(&film).contains("{{keep "));
    let name = |src: &str| {
        let ending = src.strip_prefix(&format!("/media/{ID}."))?;
        Some(format!("../media/cat.{ending}"))
    };
    let text = to_open_markdown(&film, Form::Text, &name);
    assert!(!text.contains("{{keep"), "{text}");
    for part in [
        "Before",
        "src=\"../media/cat.mp4\"",
        "A film",
        "<td colspan=\"2\">Wide</td>",
        "![A cat](../media/cat.jpg)",
        "[the list](../media/cat.pdf)",
        "![A dog](../media/cat.png)",
        "> [!TIP]\n> Bring [a coat](../media/cat.txt).",
        "<summary>How late?</summary>",
        "Until [nine](../media/cat.csv).",
        "../media/cat.zip",
        "Take it along",
    ] {
        assert!(text.contains(part), "{part} is not in {text}");
    }
    assert!(!text.contains("/media/ab"), "{text}");
}
