//! One bracket after the other, in every place of every format. A reader that
//! goes down one call for each would use up its stack, and that ends the whole
//! server, not only the import.

use super::*;

const TIMES: usize = 12_000;
/// Half of what a thread of the server has.
const STACK: usize = 1024 * 1024;

/// What opens and what closes one level.
const PAIRS: &[(&str, &str)] = &[
    ("[", "]"),
    ("[ ", " ]"),
    ("{", "}"),
    ("(", ")"),
    ("{a: ", "}"),
    ("{\"a\":", "}"),
    ("[{\"a\":", "}]"),
    ("\"", "\""),
    ("- ", ""),
    ("? ", ""),
    ("a.", "a"),
    ("a: ", ""),
    ("> ", ""),
    ("1. ", ""),
    ("*", "*"),
    ("*a **b ", "** *"),
    ("![", "](x)"),
    ("[a](", ")"),
    ("[[", "]]"),
    ("{{< a >}}", "{{< /a >}}"),
    ("{% raw %}", "{% endraw %}"),
    ("<b>", "</b>"),
    ("<div>", "</div>"),
    ("<div ", ">"),
    ("<ul><li>", "</li></ul>"),
    ("<table><tr><td>", "</td></tr></table>"),
    ("<blockquote><p>", "</p></blockquote>"),
    ("<svg><g>", "</g></svg>"),
    ("<style>", "</style>"),
    ("<!--", "-->"),
    ("<!-- wp:group -->", "<!-- /wp:group -->"),
    (
        "<!-- wp:navigation-submenu {\"label\":\"a\",\"url\":\"/a\"} -->",
        "<!-- /wp:navigation-submenu -->",
    ),
    ("<!-- wp:cover --><div>", "</div><!-- /wp:cover -->"),
    (
        "<!-- wp:columns --><!-- wp:column -->a",
        "<!-- /wp:column --><!-- /wp:columns -->",
    ),
    ("[vc_row][vc_column]", "[/vc_column][/vc_row]"),
    ("[et_pb_section]", "[/et_pb_section]"),
    ("[{\"elType\":\"container\",\"elements\":", "}]"),
    ("a:1:{s:8:\"children\";", "}"),
    ("O:1:\"a\":1:{s:1:\"a\";", "}"),
    ("[caption]", "[/caption]"),
    ("[gallery ids=\"", "\"]"),
    ("a:1:{i:0;", "}"),
    ("@media all{", "}"),
    ("a{", "}"),
    ("a:not(", ")"),
    ("calc(", ")"),
    ("var(--a,", ")"),
    ("/*", "*/"),
    ("&", ";"),
];

fn wxr(body: &str) -> Vec<u8> {
    format!(
        "<rss xmlns:wp=\"http://wordpress.org/export/1.2/\" xmlns:content=\"http://purl.org/rss/1.0/modules/content/\"><channel><wp:wxr_version>1.2</wp:wxr_version>{body}</channel></rss>"
    )
    .into_bytes()
}

fn post(kind: &str, content: &str, meta: &str) -> Vec<u8> {
    let content = content.replace("]]>", "");
    let meta = meta.replace("]]>", "");
    wxr(&format!(
        "<item><title>One</title><wp:post_id>1</wp:post_id><wp:post_name>one</wp:post_name><wp:status>publish</wp:status><wp:post_type>{kind}</wp:post_type><content:encoded><![CDATA[{content}]]></content:encoded><wp:postmeta><wp:meta_key>price</wp:meta_key><wp:meta_value><![CDATA[{meta}]]></wp:meta_value></wp:postmeta></item>"
    ))
}

/// A page with settings of a page builder.
fn built(key: &str, value: &str) -> Vec<u8> {
    let page = String::from_utf8(post("page", "a", value)).unwrap();
    let mode = "<wp:postmeta><wp:meta_key>_elementor_edit_mode</wp:meta_key><wp:meta_value>builder</wp:meta_value></wp:postmeta><wp:postmeta><wp:meta_key>price<";
    page.replacen("<wp:postmeta><wp:meta_key>price<", mode, 1)
        .replacen(">price<", &format!(">{key}<"), 1)
        .into_bytes()
}

fn ghost(row: serde_json::Value) -> Vec<u8> {
    serde_json::json!({"db": [{"meta": {"exported_on": 1, "version": "5.0.0"}, "data": {"posts": [row]}}]})
        .to_string()
        .into_bytes()
}

/// `text` in every place where a file can have it.
fn files(text: &str) -> Vec<(&'static str, Vec<u8>)> {
    let row = |key: &str| {
        let mut row = serde_json::json!({"id": "1", "title": "One", "slug": "one", "type": "post", "status": "published"});
        row[key] = text.into();
        row
    };
    let markdown = |front: &str| format!("{front}\nText").into_bytes();
    let quoted = text.replace('"', "\"\"");
    let page = |head: &str, body: &str| {
        format!("<html><head>{head}</head><body><p>a</p>{body}</body></html>").into_bytes()
    };
    let mut out = vec![
        ("a.md", text.as_bytes().to_vec()),
        ("a.md", markdown(&format!("---\na: {text}\n---"))),
        ("a.md", markdown(&format!("---\na: {text}\nb: [\n---"))),
        ("a.md", markdown(&format!("---\na: [\nb:\n- {text}\n---"))),
        ("a.md", markdown(&format!("---\n{text}: 1\n---"))),
        ("a.md", markdown(&format!("+++\na = {text}\n+++"))),
        ("a.md", markdown(&format!("+++\n{text} = 1\n+++"))),
        ("a.md", markdown(&format!("+++\n[{text}]\nb = 1\n+++"))),
        ("a.md", markdown(&format!("{{\"a\": {text}}}"))),
        ("a.json", text.as_bytes().to_vec()),
        ("a.json", format!("[{{\"title\": {text}}}]").into_bytes()),
        ("a.json", serde_json::json!([{"title": "a", "body": text}]).to_string().into_bytes()),
        ("a.csv", format!("title,body\na,\"{quoted}\"\n").into_bytes()),
        ("a.xml", wxr(text)),
        ("a.xml", post("post", text, "1")),
        ("a.xml", post("post", "a", text)),
        ("a.xml", post("wp_navigation", text, "1")),
        ("a.xml", post("page", text, "1")),
        ("a.xml", built("_elementor_data", text)),
        ("a.xml", built("_bricks_page_content_2", text)),
        ("a.json", format!("{{\"gesso_site\":1,\"part\":\"site\"}}\n{}", serde_json::json!({"part": "posts", "list": [{"id": 1, "slug": "a", "type": "page", "status": "publish", "title": {"rendered": "a"}, "content": {"rendered": text}}]})).into_bytes()),
        ("a.json", format!("{{\"gesso_site\":1,\"part\":\"posts\",\"list\":{text}}}").into_bytes()),
        ("a.json", ghost(row("html"))),
        ("a.json", ghost(row("lexical"))),
        ("a.json", ghost(row("mobiledoc"))),
        ("a.json", ghost(row("codeinjection_head"))),
        (
            "a.xml",
            format!("<rss version=\"2.0\"><channel><title>a</title><item><title>a</title><description><![CDATA[{}]]></description></item></channel></rss>", text.replace("]]>", "")).into_bytes(),
        ),
    ];
    let good = b"---\ntitle: a\n---\nText".as_slice();
    for name in ["_config.yml", "config.toml", "config.json", "_data/a.yml"] {
        let text = match name {
            "config.toml" => format!("a = {text}\n"),
            _ => text.to_owned(),
        };
        let post = "_posts/2024-01-01-a.md";
        out.push(("a.zip", zip(&[(name, text.as_bytes()), (post, good)])));
    }
    let link = "<link rel=\"stylesheet\" href=\"a.css\">";
    for (html, css) in [
        (page("", text), "a{}".to_owned()),
        (
            page(&format!("<style>{text}</style>"), "a"),
            "a{}".to_owned(),
        ),
        (
            page("", &format!("<p style=\"{quoted}\">a</p>")),
            "a{}".to_owned(),
        ),
        (page(link, "a"), text.to_owned()),
        (page(link, "a"), format!("a{{color:{text}}}")),
    ] {
        out.push((
            "a.zip",
            zip(&[("index.html", &html), ("a.css", css.as_bytes())]),
        ));
    }
    out
}

fn on_a_small_stack(work: impl FnOnce() + Send + 'static) {
    let thread = std::thread::Builder::new().stack_size(STACK);
    thread.spawn(work).unwrap().join().unwrap();
}

/// Read a file and plan it. What comes out does not matter here.
fn go(name: &str, bytes: &[u8], what: &str) {
    let start = std::time::Instant::now();
    if let Ok(bundle) = read(name, bytes) {
        check(&bundle).unwrap_or_else(|e| panic!("{what}: {}", &e[..e.len().min(300)]));
        super::super::plan(&bundle, &SiteSnapshot::default());
    }
    let took = start.elapsed();
    assert!(took.as_secs() < 5, "{what}: {took:?}");
}

fn every_place(part: usize) {
    on_a_small_stack(move || {
        for (open, close) in PAIRS.iter().skip(part).step_by(PARTS) {
            let (down, up) = (open.repeat(TIMES), close.repeat(TIMES));
            for text in [
                format!("{down}a{up}"),
                down.clone(),
                format!("{down}a{close}"),
            ] {
                for (i, (name, bytes)) in files(&text).into_iter().enumerate() {
                    go(name, &bytes, &format!("{open} in place {i}, {name}"));
                }
            }
        }
    });
}

/// Tests that share the work, so that it is done at the same time.
const PARTS: usize = 3;

#[test]
fn nothing_goes_down_as_deep_as_a_file_wants() {
    every_place(0);
}

#[test]
fn nothing_goes_down_as_deep_as_a_file_wants_2() {
    every_place(1);
}

#[test]
fn nothing_goes_down_as_deep_as_a_file_wants_3() {
    every_place(2);
}

#[test]
fn trees_written_as_a_list_of_parents_have_no_depth_either() {
    let entry = |i: usize| {
        format!(
            "<item><title>{i}</title><wp:post_id>{i}</wp:post_id><wp:status>publish</wp:status><wp:post_type>nav_menu_item</wp:post_type><category domain=\"nav_menu\" nicename=\"main\"><![CDATA[Main]]></category><wp:postmeta><wp:meta_key>_menu_item_type</wp:meta_key><wp:meta_value>custom</wp:meta_value></wp:postmeta><wp:postmeta><wp:meta_key>_menu_item_url</wp:meta_key><wp:meta_value>/{i}/</wp:meta_value></wp:postmeta><wp:postmeta><wp:meta_key>_menu_item_menu_item_parent</wp:meta_key><wp:meta_value>{}</wp:meta_value></wp:postmeta></item>",
            i - 1
        )
    };
    let page = |i: usize| {
        format!(
            "<item><title>{i}</title><wp:post_id>{i}</wp:post_id><wp:post_name>p{i}</wp:post_name><wp:post_parent>{}</wp:post_parent><wp:status>publish</wp:status><wp:post_type>page</wp:post_type></item>",
            i - 1
        )
    };
    let term = |i: usize| {
        format!(
            "<wp:category><wp:term_id>{i}</wp:term_id><wp:category_nicename>c{i}</wp:category_nicename><wp:category_parent>c{}</wp:category_parent><wp:cat_name>{i}</wp:cat_name></wp:category>",
            i - 1
        )
    };
    let post = "<item><title>a</title><wp:post_id>999999</wp:post_id><wp:status>publish</wp:status><wp:post_type>post</wp:post_type></item>";
    let all = |n: usize, one: &dyn Fn(usize) -> String| {
        wxr(&(1..=n)
            .map(one)
            .chain([post.to_owned()])
            .collect::<String>())
    };
    let files = [
        ("menu", all(10_000, &entry)),
        ("pages", all(1_000, &page)),
        ("terms", all(10_000, &term)),
    ];
    on_a_small_stack(move || {
        for (what, bytes) in &files {
            go("a.xml", bytes, what);
        }
        let bundle = read("a.xml", &files[0].1).unwrap();
        let mut found = 0;
        let mut deepest = 0;
        let mut waiting: Vec<(usize, &MenuItem)> =
            bundle.menus[0].items.iter().map(|i| (1, i)).collect();
        while let Some((depth, item)) = waiting.pop() {
            found += 1;
            deepest = deepest.max(depth);
            waiting.extend(item.children.iter().map(|i| (depth + 1, i)));
        }
        assert_eq!((found, deepest), (10_000, 5), "nothing is lost");
    });
}
