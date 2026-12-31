//! Every block and every ready-made section, read and written by an app.

use super::*;
use crate::suggest::outline::{words, Outline};
use crate::suggest::read;
use crate::suggest::refusal::Code;
use crate::suggest::value::{self, names_of, Around};
use gesso_core::blocks::{self, Block, Prop, PropType};
use gesso_core::changes::{apply_mut, find as node_in, node_text, Node};
use gesso_core::content::new_id;
use gesso_core::sections::{self, Texts};

/// The page as it would be with everything that a change suggests.
pub(super) async fn with_change(bench: &Bench, at: &str, id: &str) -> Node {
    let target = bench.target(at).await;
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let desk = change_sets::open_in(&mut conn, &bench.site, Some(id), &target).await;
    desk.unwrap().unwrap().unwrap().doc.node()
}

/// Block styles and a dark mode, as a person makes them.
async fn design(bench: &Bench) {
    let path = format!("/sites/{}/design", bench.site);
    let now = bench.owner.get(&path).await.expect(200).json();
    let mut own = now["own"].clone();
    own["dark"] = json!("device");
    own["classes"] = json!([
        { "id": "card", "name": "Card", "style": { "padding": "8px" } },
        { "id": "wide", "name": "Wide", "style": { "width": "100%" } },
    ]);
    let change = json!({ "revision": now["revision"], "own": own });
    bench.owner.put(&path, change).await.expect(200);
}

/// What an app sends for a property, and how it stands in the outline.
fn sample(name: &str, prop: &Prop, file: &str) -> Option<(Value, String)> {
    let look = |value: Value| (value.clone(), format!("{name}={value}"));
    Some(match prop.kind {
        PropType::Text => (json!("Words \"here\" & <there>"), "Words \\\"here".into()),
        PropType::Flag if name == "open" => (json!(true), " open".into()),
        PropType::Flag => look(json!(true)),
        PropType::Url => (json!("/about"), "-> /about".into()),
        PropType::Picture => (json!(file), file.to_owned()),
        PropType::Level => (json!(4), "h4 ".into()),
        PropType::Length => look(json!(24)),
        PropType::Number => look(json!(3)),
        PropType::Choice => look(json!(prop.options.last().unwrap())),
        PropType::Icon => (json!("clock"), "icon clock".into()),
        PropType::Anchor => (json!("here-1"), "anchor=#here-1".into()),
        PropType::Look => look(json!("main")),
        PropType::Classes => look(json!("card wide")),
        // They need something of the site, and have tests of their own.
        PropType::Form
        | PropType::Part
        | PropType::Own
        | PropType::Variant
        | PropType::Addon
        | PropType::Fields
        | PropType::Options => return None,
        other => panic!("{name} is {other:?}"),
    })
}

fn written(
    kind: &str,
    known: &Block,
    [picture, film, talk]: &[String; 3],
) -> (Value, Vec<(&'static str, Value, String)>) {
    let file = match kind {
        "video" => film,
        "audio" => talk,
        _ => picture,
    };
    let mut block =
        json!({ "kind": kind, "style": { "opacity": "0.9", "dark:hover:opacity": "0.8" } });
    let mut all = Vec::new();
    for name in names_of(kind) {
        let prop = blocks::prop(kind, name).unwrap();
        let sample = sample(name, prop, file);
        let Some((mut value, mut shown)) = sample else {
            continue;
        };
        if (kind, name) == ("embed", "href") {
            // It shows only addresses of the sites that it knows.
            let film = "https://youtu.be/dQw4w9WgXcQ";
            (value, shown) = (json!(film), format!("-> {film}"));
        }
        if (kind, name) == ("video", "poster") {
            shown = format!("poster={picture}");
        }
        let value = match name {
            "poster" => json!(picture),
            "look" if kind != "button" => json!("lead"),
            _ => value,
        };
        if name == "look" {
            shown = format!("look={value}");
        }
        block[name] = value.clone();
        all.push((name, value, shown));
    }
    if known.holds && kind != "collection-list" {
        block["blocks"] = json!([{ "kind": "text", "text": "Inside" }]);
    }
    (block, all)
}

/// The addresses of a picture, a video and a recording in the library.
async fn files(bench: &Bench) -> [String; 3] {
    let picture = bench.picture("shop.png", "The shop").await;
    let mut all = vec![picture];
    for (n, name, kind, mime, ext) in [
        ("ab", "film.mp4", "video", "video/mp4", "mp4"),
        ("cd", "talk.mp3", "audio", "audio/mpeg", "mp3"),
    ] {
        let id = n.repeat(32);
        let sql = "INSERT INTO media (id, kind, mime, ext, original_name, bytes, width, height, created_at)
                   VALUES (?, ?, ?, ?, ?, 1, 0, 0, 1)";
        let add = sqlx::query(sql).bind(&id).bind(kind).bind(mime);
        let add = add.bind(ext).bind(name);
        add.execute(&bench.app.pool).await.unwrap();
        let mut conn = bench.app.pool.acquire().await.unwrap();
        let mut names = Names::load(&mut conn, &bench.site).await.unwrap();
        names.learn(&mut conn, &id).await.unwrap();
        all.push(names.file(&id).unwrap().address.clone());
    }
    all.try_into().unwrap()
}

/// Write every value of `node` back as it is read, and compare.
async fn same_again(bench: &Bench, page: &Node) {
    fn all<'a>(node: &'a Node, out: &mut Vec<&'a Node>) {
        out.push(node);
        node.children.iter().for_each(|child| all(child, out));
    }
    let doc = bench.doc(&bench.target("/").await).await;
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let mut names = Names::load(&mut conn, &bench.site).await.unwrap();
    read::learn(&mut conn, &mut names, &doc, page)
        .await
        .unwrap();
    let around = Around {
        design: true,
        template: None,
    };
    let mut nodes = Vec::new();
    page.children
        .iter()
        .for_each(|child| all(child, &mut nodes));
    for node in nodes {
        let mut said: Vec<(String, Value)> = Vec::new();
        let text = blocks::block(&node.kind).and_then(|block| block.text.as_deref());
        if text.is_some_and(|text| node.props.contains_key(text)) {
            said.push((text.unwrap().into(), json!(words(node, &names))));
        }
        for name in names_of(&node.kind) {
            let Some(value) = node.props.get(name).filter(|_| Some(name) != text) else {
                continue;
            };
            let shown = match (name, value.as_str()) {
                ("form" | "part", Some(id)) => json!(names.other(id).unwrap().0),
                ("href" | "src" | "poster", Some(at)) => json!(names.shown(at)),
                _ => value.clone(),
            };
            said.push((name.into(), shown));
        }
        let styles = node.style.iter();
        said.extend(styles.filter_map(|(key, value)| {
            let prop = gesso_core::css::style_prop(gesso_core::css::Key::split(key).prop);
            prop?.agent.then(|| (format!("style.{key}"), value.clone()))
        }));
        for (name, value) in said {
            let ops = value::set(&mut conn, &mut names, &around, node, Some(&name), &value).await;
            let ops = refusal(ops).unwrap_or_else(|no| panic!("{name} of {node:?}: {}", no.text()));
            let mut after = node.clone();
            apply_mut(&mut after, &ops).unwrap();
            assert_eq!(&after, node, "{name} {value}");
        }
    }
}

/// The lines of an outline, and those of the same with everything about the look.
async fn lines(bench: &Bench, page: &Node) -> (String, String) {
    let doc = bench.doc(&bench.target("/").await).await;
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let mut names = Names::load(&mut conn, &bench.site).await.unwrap();
    read::learn(&mut conn, &mut names, &doc, page)
        .await
        .unwrap();
    let refs = Refs::of(page);
    let shown = |view| Outline::of_block(page, &refs, &names, view).join("\n");
    (shown(View::Outline), shown(View::Design))
}

#[tokio::test]
async fn every_block_goes_in_and_comes_back_with_everything_it_has() {
    let bench = Bench::with("product-launch").await;
    design(&bench).await;
    let files = files(&bench).await;
    for (kind, known) in blocks::all().filter(|(_, block)| block.agent) {
        let (block, said) = written(kind, known, &files);
        let edit = json!([{ "at": "/", "do": "insert", "blocks": [block] }]);
        let done = bench.edit(edit).await;
        let done = done.unwrap_or_else(|no| panic!("{kind}: {}", no.text()));
        let page = with_change(&bench, "/", &done.set.id).await;
        let mine = |node: &Node| node.style.get("dark:hover:opacity") == Some(&json!("0.8"));
        let new = first(&page, &mine).unwrap_or_else(|| panic!("{kind}"));
        assert_eq!(new.kind, kind);

        let (short, long) = lines(&bench, new).await;
        for (name, value, shown) in &said {
            assert!(long.contains(shown), "{kind}.{name} {shown}:\n{long}");
            // What visitors read is there without asking for the look.
            let content = blocks::prop(kind, name).unwrap().content;
            assert!(!content || short.contains(shown), "{kind}.{name}:\n{short}");
            if !matches!(*name, "src" | "poster" | "text" | "label" | "alt") {
                assert_eq!(&new.props[*name], value, "{kind}.{name}");
            }
        }
        same_again(&bench, &page).await;
        // Everything that nobody sets this way stays with a new text.
        if let Some(text) = known.text.as_deref() {
            let mut rest = new.clone();
            for (name, prop) in blocks::props(known) {
                if !rest.props.contains_key(name)
                    && matches!(prop.kind, PropType::Flag)
                    && name != "rich"
                {
                    rest.props.insert(name.clone(), json!(true));
                }
            }
            rest.props.insert("repeats".into(), json!("row"));
            let around = Around::default();
            let mut conn = bench.app.pool.acquire().await.unwrap();
            let mut names = Names::load(&mut conn, &bench.site).await.unwrap();
            let ops = value::set(&mut conn, &mut names, &around, &rest, None, &json!("New")).await;
            if matches!(value::main_prop(kind), Some(main) if main == text) {
                let mut after = rest.clone();
                apply_mut(&mut after, &refusal(ops).unwrap()).unwrap();
                assert_eq!(node_text(&after).as_deref(), Some("New"));
                rest.props.insert(text.into(), json!("New"));
                assert_eq!(after, rest);
            }
        }
        bench.take_back(&done.set.id).await;
    }
}

#[tokio::test]
async fn a_section_begins_in_the_language_of_the_site() {
    let bench = Bench::with("blog").await;
    design(&bench).await;
    sqlx::query("UPDATE sites SET settings_json = json_set(settings_json, '$.lang', 'pt-BR')")
        .execute(&bench.app.pool)
        .await
        .unwrap();
    let said = json!({ "title": "Quanto custa" });
    let edit = json!([
        { "at": "/", "do": "insert", "blocks": [{ "section": "prices", "texts": said }] },
    ]);
    let done = bench
        .edit(edit)
        .await
        .unwrap_or_else(|no| panic!("{}", no.text()));
    let page = with_change(&bench, "/", &done.set.id).await;
    let new = texts(page.children.last().unwrap());
    assert!(new.iter().any(|text| text == "Quanto custa"), "{new:?}");
    assert!(
        new.iter().any(|text| text == "O que está incluído."),
        "{new:?}"
    );
    let english = sections::all()["prices"].build(&Texts::new(), std::iter::repeat_with(new_id));
    let both = |text: &String| texts(english.as_ref().unwrap()).contains(text);
    assert!(!new.iter().any(both), "{new:?}");
}

#[tokio::test]
async fn every_ready_made_section_goes_in_and_comes_back() {
    let bench = Bench::with("blog").await;
    design(&bench).await;
    let mut ids = std::iter::repeat_with(new_id);
    for (id, section) in sections::all() {
        let edit = json!([{ "at": "/", "do": "insert", "blocks": [{ "section": id }] }]);
        let done = bench.edit(edit).await;
        let done = done.unwrap_or_else(|no| panic!("{id}: {}", no.text()));
        let page = with_change(&bench, "/", &done.set.id).await;
        let new = page.children.last().unwrap();
        let built = section.build(&Texts::new(), &mut ids).unwrap();
        assert_eq!(shape(new), shape(&built), "{id}");
        let (short, _) = lines(&bench, new).await;
        for text in texts(new) {
            let plain = gesso_core::content::value::plain_text(&text);
            let first = plain.split(['\n', '"', '*']).next().unwrap().trim();
            assert!(short.contains(first), "{id}: {first}\n{short}");
        }
        same_again(&bench, &page).await;
        bench.take_back(&done.set.id).await;
    }
}

fn first<'a>(node: &'a Node, is: &dyn Fn(&Node) -> bool) -> Option<&'a Node> {
    match is(node) {
        true => Some(node),
        false => node.children.iter().find_map(|child| first(child, is)),
    }
}

fn shape(node: &Node) -> Value {
    let children: Vec<Value> = node.children.iter().map(shape).collect();
    json!([node.kind, node.props, node.style, node.binding, children])
}

fn texts(node: &Node) -> Vec<String> {
    let own = blocks::block(&node.kind).is_some_and(|block| block.text.is_some());
    let own = node_text(node).filter(|_| own && node.binding.is_none());
    let inside = node.children.iter().flat_map(texts);
    own.into_iter().chain(inside).collect()
}

#[tokio::test]
async fn a_table_a_list_and_tabs_are_edited_cell_by_cell() {
    let bench = Bench::with("product-launch").await;
    let text = |text: &str| json!({ "kind": "text", "text": text });
    let row = |cells: [&str; 2]| json!({ "kind": "container", "blocks": cells.map(text) });
    let blocks = [
        json!({ "kind": "table", "text": "Our prices", "head": true, "side": true,
                "blocks": [row(["What", "Price"]), row(["Haircut", "$30"])] }),
        json!({ "kind": "list", "marks": "ticks", "blocks": [text("Free parking"), text("**Open** late")] }),
        json!({ "kind": "tabs", "blocks": [
            { "kind": "accordion", "text": "Monday", "blocks": [text("Closed")] },
            { "kind": "accordion", "text": "Tuesday", "blocks": [text("Open")] },
        ] }),
        json!({ "kind": "code", "text": "  one\n    two\n" }),
        json!({ "kind": "table" }),
    ];
    let new = New {
        blocks: Some(&blocks),
        ..NEW
    };
    let made = bench.create(new).await.unwrap().set.id;
    let read = bench.read("/pricing").await;
    for line in [
        "table \"Our prices\"",
        "\"Haircut\"",
        "| **Open** late",
        "accordion \"Tuesday\"",
        "\"  one\\n    two\"",
        // A new table has rows to write in, and no words that somebody made up.
        "table\n",
    ] {
        assert!(read.contains(line), "{line}\n{read}");
    }
    assert!(
        !read.contains("\"Price\"\n") || !read.contains("\"What\"\n  ["),
        "{read}"
    );
    let page = bench.doc(&bench.target("/pricing").await).await.node();
    let table = first(&page, &|node| node.kind == "table").unwrap();
    assert_eq!(
        (table.children.len(), table.children[1].children.len()),
        (2, 2)
    );
    // The room between cells is that of the table.
    let cell = &table.children[1].children[1];
    assert!(!cell.style.contains_key("margin"), "{:?}", cell.style);
    // And so is the way its rows are laid out: a box of its own starts as a
    // column, which would put each cell on its own line for visitors.
    let bare = |page: &Node, count: usize| {
        let table = first(page, &|node| node.kind == "table").unwrap();
        assert_eq!(table.children.len(), count);
        for row in &table.children {
            assert!(row.style.is_empty(), "{:?}", row.style);
            assert!(row.children.iter().all(|cell| cell.style.is_empty()));
        }
    };
    bare(&page, 2);

    let price = find(&read, "\"$30\"");
    let line = find(&read, "Free parking");
    let haircut = find(&read, "\"Haircut\"");
    let grid = find(&read, "table \"Our prices\"");
    let row_of = find(read.split("\"Price\"").nth(1).unwrap(), "] container");
    // One cell alone would push the prices under the wrong words.
    let (at_haircut, at_price) = (format!("/pricing#{haircut}"), format!("/pricing#{price}"));
    for (edits, why) in [
        (
            json!([{ "at": at_haircut, "do": "insert", "place": "after", "blocks": [text("20 minutes")] }]),
            "same number of cells any more",
        ),
        (
            json!([{ "at": at_price, "do": "remove" }]),
            "same number of cells any more",
        ),
        (
            json!([{ "at": format!("/pricing#{line}"), "do": "move", "place": "after", "from": haircut }]),
            "same number of cells any more",
        ),
        (
            json!([{ "at": "/pricing", "do": "insert", "blocks": [
                { "kind": "table", "blocks": [row(["What", "Price"]), { "kind": "container", "blocks": [text("One")] }] }
            ] }]),
            "An empty cell is",
        ),
    ] {
        let refused = bench.edit_in(Some(&made), edits, Map::new()).await;
        let refused = refused.unwrap_err().text();
        assert!(refused.contains(why), "{refused}");
    }
    let edits = json!([
        { "at": format!("/pricing#{haircut}"), "do": "set", "value": "" },
        { "at": format!("/pricing#{haircut}"), "do": "set", "value": "Cut" },
        { "at": format!("/pricing#{price}"), "do": "set", "value": "$32" },
        { "at": format!("/pricing#{line}"), "do": "repeat", "texts": ["Coffee"] },
        { "at": format!("/pricing#{row_of}"), "do": "insert", "place": "after", "blocks": [row(["Shave", "$12"])] },
        { "at": format!("/pricing#{grid}"), "do": "insert", "place": "inside",
          "blocks": [{ "kind": "container", "blocks": [text("Color"), { "kind": "container", "blocks": [text("$40")] }] }] },
    ]);
    bench.edit_in(Some(&made), edits, Map::new()).await.unwrap();
    let read = bench.read("/pricing").await;
    for line in ["\"$32\"", "\"Coffee\"", "\"Shave\"", "\"Cut\""] {
        assert!(read.contains(line), "{line}\n{read}");
    }
    let page = bench.doc(&bench.target("/pricing").await).await.node();
    let table = first(&page, &|node| node.kind == "table").unwrap();
    assert!(!table.children[1].children[1].style.contains_key("margin"));
    bare(&page, 4);
    bench.keep(&made, &BTreeMap::new()).await;
    bench.go_live("/pricing").await;
    let page = bench.app.state.public_dir.join("pricing/index.html");
    let html = std::fs::read_to_string(page).unwrap();
    let table = html.split("</table>").next().unwrap();
    let rows: Vec<&str> = table.split("<tr").skip(1).collect();
    assert_eq!(rows.len(), 4, "{html}");
    assert!(rows.iter().all(|row| row.starts_with('>')), "{rows:?}");
}

#[tokio::test]
async fn a_style_waits_for_its_moment_and_only_where_there_is_one() {
    let bench = Bench::with("product-launch").await;
    design(&bench).await;
    let home = bench.read("/").await;
    let (price, button) = (find(&home, "\"$8\""), find(&home, "] button "));
    let set = |of: &str, name: &str, value: &str| json!([{ "at": format!("/#{of}"), "do": "set", "name": name, "value": value }]);
    for (of, name, value) in [
        (&price, "look", "lead"),
        (&price, "classes", "card  wide"),
        (&price, "style.dark:color", "var(--site-accent)"),
        (&price, "style.mobile:dark:hover:color", "#fff"),
        (&price, "style.enter:opacity", "0"),
        (&button, "look", "main"),
        (&button, "style.focus:color", "#fff"),
    ] {
        let done = bench.edit(set(of, name, value)).await;
        let done = done.unwrap_or_else(|no| panic!("{name}: {}", no.text()));
        let page = with_change(&bench, "/", &done.set.id).await;
        let target = bench.target("/").await;
        let block = node_in(&page, &bench.block(&target, of).await).unwrap();
        let has = match name.strip_prefix("style.") {
            Some(key) => block.style.get(key),
            None => block.props.get(name),
        };
        let words = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        assert_eq!(has.and_then(Value::as_str).map(words), Some(words(value)));
        bench.take_back(&done.set.id).await;
    }
    for (of, name, value, code, says) in [
        (&price, "look", "nope", Code::ValueRefused, "nope"),
        (&price, "classes", "card nope", Code::ValueRefused, "nope"),
        (
            &price,
            "style.color",
            "var(--site-c-nope)",
            Code::ValueRefused,
            "nope",
        ),
        (
            &price,
            "style.hover:dark:color",
            "#fff",
            Code::UnknownField,
            "in this order",
        ),
        (
            &price,
            "style.enter:color",
            "#fff",
            Code::UnknownField,
            "in this order",
        ),
        (
            &price,
            "style.disabled:color",
            "#fff",
            Code::UnknownField,
            "in this order",
        ),
        (
            &price,
            "style.focus:color",
            "#fff",
            Code::UnknownField,
            "hover",
        ),
        (
            &price,
            "style.background-image",
            "url(https://evil.example/a.png)",
            Code::ValueRefused,
            "background-image",
        ),
    ] {
        let no = bench.edit(set(of, name, value)).await.unwrap_err();
        assert_eq!(no.code, code, "{name}: {}", no.text());
        assert!(no.text().contains(says), "{name}: {}", no.text());
    }
}

#[tokio::test]
async fn nobody_gets_from_an_ai_what_they_may_not_set_themselves() {
    let mut bench = Bench::with("product-launch").await;
    design(&bench).await;
    let (_, part) = part(&bench).await;
    let node = json!({ "id": new_id(), "kind": "part", "props": { "part": part }, "children": [] });
    place(&bench, node).await;
    let home = bench.read("/").await;
    let at = |text: &str| format!("/#{}", find(&home, text));
    let set = |name: &str, value: Value| json!([{ "at": at("\"$8\""), "do": "set", "name": name, "value": value }]);
    bench.user = bench.colleague("Cleo", Role::Editor).await;
    for edit in [
        set("look", json!("lead")),
        set("classes", json!("card")),
        set("style.dark:color", json!("#fff")),
        set("style.enter:opacity", json!("0")),
        json!([{ "at": "/", "do": "insert", "blocks": [{ "kind": "table", "style": { "color": "#fff" } }] }]),
        json!([{ "at": "/", "do": "insert", "blocks": [{ "kind": "text", "text": "x", "classes": "card" }] }]),
        json!([{ "at": at("(variants: night)"), "do": "set", "name": "variant", "value": "night" }]),
    ] {
        let text = edit.to_string();
        let no = bench.edit(edit).await.unwrap_err();
        assert_eq!(no.code, Code::NeedsDesign, "{text}: {}", no.text());
    }
    // What the page says there is content.
    let title = {
        let part = bench
            .doc(&Target {
                id: part,
                kind: TargetKind::Page,
            })
            .await
            .node();
        Refs::of(&part)
            .short(&first(&part, &|node| node.kind == "heading").unwrap().id)
            .to_owned()
    };
    let words = json!({ title: { "text": "Write" } });
    let words =
        json!([{ "at": at("(variants: night)"), "do": "set", "name": "own", "value": words }]);
    bench
        .edit(words)
        .await
        .unwrap_or_else(|no| panic!("{}", no.text()));
    for block in [
        json!({ "kind": "text", "text": "x", "classes": "card" }),
        json!({ "kind": "text", "text": "x", "style": { "dark:color": "#fff" } }),
    ] {
        let new = New {
            blocks: Some(std::slice::from_ref(&block)),
            ..NEW
        };
        let no = bench.create(new).await.unwrap_err();
        assert_eq!(no.code, Code::NeedsDesign, "{block}: {}", no.text());
    }
}

/// A person puts this block at the top of the home page.
async fn place(bench: &Bench, node: Value) -> String {
    let target = bench.target("/").await;
    let parent = bench.doc(&target).await.node().id;
    let node: Node = serde_json::from_value(node).unwrap();
    let id = node.id.clone();
    let index = 0;
    let put = Op::Insert {
        parent,
        index,
        node,
    };
    let owner = as_user(&bench.owner.id, "Ana", Role::Owner, true);
    bench.person_writes(&owner, &target, vec![put]).await;
    id
}

/// A shared part with another look and four blocks: a heading, a formatted
/// text, a button that is the same everywhere, and a line that can go.
async fn part(bench: &Bench) -> (String, String) {
    let node = json!({ "id": "s", "kind": "section", "children": [
        { "id": "t", "kind": "heading", "props": { "text": "Call us" }, "children": [] },
        { "id": "r", "kind": "text", "props": { "text": "<p>Any <strong>day</strong></p>", "rich": true }, "children": [] },
        { "id": "b", "kind": "button", "props": { "label": "Call", "href": "/call" }, "children": [] },
        { "id": "o", "kind": "text", "props": { "text": "Not on Sundays" }, "children": [] },
    ]});
    let made = json!({ "name": "Call", "node": node });
    let made = bench
        .owner
        .post(&format!("/sites/{}/parts", bench.site), made)
        .await;
    let made = made.expect(201).json();
    let id = made["id"].as_str().unwrap().to_owned();
    let root = made["root"]["id"].as_str().unwrap();
    let blocks = made["root"]["children"][0]["children"].as_array().unwrap();
    let set = |id: &str, prop: &str, value: Value| Op::Set {
        id: id.into(),
        prop: prop.into(),
        value,
    };
    let of = |n: usize| blocks[n]["id"].as_str().unwrap();
    let target = Target {
        id: id.clone(),
        kind: TargetKind::Page,
    };
    let looks = json!([{ "id": "night", "name": "Night" }]);
    let patch = vec![
        set(root, "variants", looks),
        set(
            of(0),
            "shared",
            json!({ "name": "Title", "looks": { "night": { "look": "lead" } } }),
        ),
        set(of(2), "shared", json!({ "fixed": true })),
        set(of(3), "shared", json!({ "hideable": true })),
    ];
    bench.person_writes(&bench.user, &target, patch).await;
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let mut names = Names::load(&mut conn, &bench.site).await.unwrap();
    names
        .learn_ids(&mut conn, &[id.clone()].into())
        .await
        .unwrap();
    (names.other(&id).unwrap().0.to_owned(), id)
}

#[tokio::test]
async fn a_page_says_something_of_its_own_in_a_shared_part() {
    let bench = Bench::with("product-launch").await;
    let (at, id) = part(&bench).await;
    let inside = bench.read_as(&at, View::Design).await.unwrap();
    for told in [
        "variants: night \"Night\"",
        "field=\"Title\"",
        "(the same on every page)",
        "(a page can leave it out)",
        " looks={\"night\":{\"look\":\"lead\"}}\n",
    ] {
        assert!(inside.contains(told), "{told}\n{inside}");
    }

    let (title, text) = (find(&inside, "Call us"), find(&inside, "**day**"));
    let (button, line) = (find(&inside, "button \"Call\""), find(&inside, "Sundays"));
    let own = json!({
        title.clone(): { "text": "Write to us" },
        text.clone(): { "text": "Only **Monday**" },
        line.clone(): { "hidden": true },
    });
    let node = json!({ "id": new_id(), "kind": "part", "props": { "part": id }, "children": [] });
    let block = place(&bench, node).await;
    let here = format!("/#{}", find(&bench.read("/").await, "(variants: night)"));
    let edit = json!([
        { "at": here, "do": "set", "name": "variant", "value": "Night" },
        { "at": here, "do": "set", "name": "own", "value": own },
    ]);
    let done = bench
        .edit(edit)
        .await
        .unwrap_or_else(|no| panic!("{}", no.text()));
    let page = with_change(&bench, "/", &done.set.id).await;
    let new = node_in(&page, &block).unwrap();
    assert_eq!(new.props["variant"], "night");
    let of = (&bench.site, &done.set.id, &bench.target("/").await.id);
    let sides = format!("/sites/{}/changes/{}/of/{}", of.0, of.1, of.2);
    let sides = bench.owner.get(&sides).await.expect(200).json();
    assert_eq!(
        sides["looks"],
        json!({ "night": "Night" }),
        "for the review"
    );
    let stored = new.props["own"].as_object().unwrap();
    assert_eq!(stored.len(), 3);
    assert!(stored.keys().all(|id| id.len() == 26), "{stored:?}");
    let said: Vec<&Value> = stored.values().map(|own| &own["text"]).collect();
    assert!(
        said.contains(&&json!("<p>Only <strong>Monday</strong></p>")),
        "{said:?}"
    );
    // It is read as it was written, and written as it is read.
    let (shown, _) = lines(&bench, new).await;
    assert!(shown.contains(" variant=night own={"), "{shown}");
    let read: Value = serde_json::from_str(shown.split("own=").nth(1).unwrap()).unwrap();
    assert_eq!(read, own);
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let mut names = Names::load(&mut conn, &bench.site).await.unwrap();
    let around = Around {
        design: true,
        template: None,
    };
    let ops = value::set(&mut conn, &mut names, &around, new, Some("own"), &read).await;
    let mut after = new.clone();
    apply_mut(&mut after, &refusal(ops).unwrap()).unwrap();
    assert_eq!(&after, new);
    drop(conn);
    // Somebody keeps it, and it stands there as if a person had written it.
    bench.keep(&done.set.id, &BTreeMap::new()).await;
    let home = bench.read("/").await;
    assert!(
        home.contains("Write to us") && home.contains("variant=night"),
        "{home}"
    );

    let here = format!("/#{}", find(&home, "variant=night"));
    for (name, value, code, says) in [
        (
            "own",
            json!({ button: { "text": "Mail" } }),
            Code::ValueRefused,
            "same on every page",
        ),
        (
            "own",
            json!({ title.clone(): { "hidden": true } }),
            Code::ValueRefused,
            "leave out",
        ),
        (
            "own",
            json!({ "zzzz": { "text": "x" } }),
            Code::RefNotFound,
            "zzzz",
        ),
        (
            "own",
            json!({ title.clone(): { "color": "red" } }),
            Code::ValueRefused,
            "\"hidden\":true",
        ),
        (
            "own",
            json!({ title.clone(): { "href": "javascript:x" } }),
            Code::ValueRefused,
            "https://",
        ),
        ("own", json!("x"), Code::ValueRefused, "read_content"),
        ("variant", json!("day"), Code::ValueRefused, "night"),
    ] {
        let edit = json!([{ "at": here, "do": "set", "name": name, "value": value }]);
        let no = bench.edit(edit).await.unwrap_err();
        assert_eq!(no.code, code, "{}", no.text());
        assert!(no.text().contains(says), "{says}: {}", no.text());
    }
}

#[tokio::test]
async fn a_suggestion_that_no_page_can_hold_is_refused() {
    let bench = Bench::with("product-launch").await;
    let lines: Vec<Value> = (0..200)
        .map(|n| json!({ "id": format!("l{n}"), "kind": "text", "props": { "text": "x" }, "children": [] }))
        .collect();
    let node = json!({ "id": "s", "kind": "section", "children": lines });
    let made = json!({ "name": "Long", "node": node });
    let path = format!("/sites/{}/parts", bench.site);
    let made = bench.owner.post(&path, made).await.expect(201).json();
    let id = made["id"].as_str().unwrap().to_owned();
    // Five of them are 1,000 blocks, and somebody put them there.
    let five: Vec<Value> = (0..5)
        .map(|_| json!({ "id": new_id(), "kind": "part", "props": { "part": id }, "children": [] }))
        .collect();
    let title = json!({ "id": new_id(), "kind": "heading", "props": { "text": "Lots", "level": 2 }, "children": [] });
    let children = [&[title][..], &five].concat();
    let many = json!({ "id": new_id(), "kind": "section", "children": children });
    place(&bench, many).await;
    let home = bench.read("/").await;
    let title = home
        .lines()
        .position(|line| line.contains("\"Lots\""))
        .unwrap();
    let section = find(home.lines().nth(title - 1).unwrap(), "[");
    let again = |times: usize| {
        let one = json!({ "at": format!("/#{section}"), "do": "repeat", "texts": ["More"] });
        Value::from(vec![one; times])
    };
    let sets = bench.count("change_sets").await;
    let no = bench.edit(again(5)).await.unwrap_err();
    assert!(
        no.text().contains("larger than a page can be"),
        "{}",
        no.text()
    );
    assert_eq!(bench.count("change_sets").await, sets);
    bench.edit(again(1)).await.unwrap();
}

#[tokio::test]
async fn a_page_says_something_of_its_own_in_the_deepest_shared_part() {
    let bench = Bench::with("product-launch").await;
    let make = |name: String, node: Value| {
        let bench = &bench;
        async move {
            let path = format!("/sites/{}/parts", bench.site);
            let body = json!({ "name": name, "node": node });
            bench.owner.post(&path, body).await.expect(201).json()
        }
    };
    let id = |value: &Value| value["id"].as_str().unwrap().to_owned();
    // Five shared parts, each in the one after it.
    let words =
        json!({ "id": "t", "kind": "heading", "props": { "text": "Deep" }, "children": [] });
    let mut made = make("Part 0".into(), words).await;
    let mut key = id(&made["root"]["children"][0]);
    for n in 1..gesso_core::parts::MAX_NESTED {
        let node =
            json!({ "id": "p", "kind": "part", "props": { "part": id(&made) }, "children": [] });
        let node = json!({ "id": "s", "kind": "section", "children": [node] });
        made = make(format!("Part {n}"), node).await;
        let inner = &made["root"]["children"][0]["children"][0];
        assert_eq!(inner["kind"], "part", "{made}");
        key = format!("{}.{key}", id(inner));
    }
    let part = id(&made);
    let node = json!({ "id": new_id(), "kind": "part", "props": { "part": part }, "children": [] });
    let block = place(&bench, node).await;

    // A person, in the editor.
    let home = bench.target("/").await;
    let own = json!({ key.clone(): { "text": "Only here" } });
    let op = json!({ "op": "set", "id": block, "prop": "own", "value": own });
    let path = format!("/sites/{}/pages/{}/changes", bench.site, home.id);
    let body = json!({ "keep": true, "patch": [op] });
    bench.owner.post(&path, body).await.expect(201);
    let home = bench.read("/").await;
    assert!(home.contains("Only here"), "{home}");

    // And an app, by the name it reads there.
    let here = format!("/#{}", find(&home, "Only here"));
    let own = home.split("own=").nth(1).unwrap().lines().next().unwrap();
    let own: Value = serde_json::from_str(own).unwrap();
    let own = own.to_string().replace("Only here", "Only on this page");
    let own: Value = serde_json::from_str(&own).unwrap();
    let edit = json!([{ "at": here, "do": "set", "name": "own", "value": own }]);
    let done = bench.edit(edit).await;
    let done = done.unwrap_or_else(|no| panic!("{}", no.text()));
    let page = with_change(&bench, "/", &done.set.id).await;
    let own = &node_in(&page, &block).unwrap().props["own"];
    assert_eq!(own[&key]["text"], "Only on this page");
    bench.keep(&done.set.id, &BTreeMap::new()).await;
    let preview = format!("/pages/{}/preview", bench.target("/").await.id);
    let preview = bench.owner.get(&preview).await.expect(200).text;
    assert!(preview.contains("Only on this page"), "{preview}");

    // A name that is as long and names no block is none.
    let own = json!({ "x".repeat(100): { "text": "x" } });
    let op = json!({ "op": "set", "id": block, "prop": "own", "value": own });
    let body = json!({ "keep": true, "patch": [op] });
    bench.owner.post(&path, body).await.expect(422);
}

#[tokio::test]
async fn suggestions_that_do_not_fit_together_say_so_before_somebody_decides() {
    let bench = Bench::with("product-launch").await;
    let lines = |times: usize| {
        let text = json!({ "kind": "text", "text": "Line" });
        json!({ "kind": "section", "blocks": vec![text; times] })
    };
    let add = |times: usize| json!([{ "at": "/", "do": "insert", "blocks": [lines(times)] }]);
    let mut sets = Vec::new();
    for _ in 0..6 {
        let done = bench.edit(add(360)).await;
        sets.push(done.unwrap_or_else(|no| panic!("{}", no.text())).set.id);
    }
    let review = |set: String| {
        let path = format!("/sites/{}/changes/{set}", bench.site);
        let bench = &bench;
        async move { bench.owner.get(&path).await.expect(200).json() }
    };
    let last = sets.pop().unwrap();
    let before = review(last.clone()).await;
    assert_eq!(before["docs"][0]["problems"], json!([]), "{before}");
    for set in &sets {
        bench.keep(set, &BTreeMap::new()).await;
    }
    let after = review(last.clone()).await;
    let doc = &after["docs"][0];
    assert_eq!(doc["lacks"], "room", "{after}");
    let why = doc["problems"][0].as_str().unwrap();
    assert!(why.contains("more than one page can hold"), "{after}");

    // Keeping it anyway says the same, and changes nothing.
    let path = format!("/sites/{}/changes/{last}/keep", bench.site);
    let no = bench
        .owner
        .post(&path, json!({ "seen": after["seen"] }))
        .await;
    assert!(
        !no.text.contains("tree") && !no.text.contains("nodes"),
        "{}",
        no.text
    );

    // An app reads what is too much, and where the rest can go.
    let no = bench.edit(add(360)).await.unwrap_err();
    let said = no.text();
    assert!(said.contains("A page holds up to 2048 blocks"), "{said}");
    assert!(!said.contains("Correct this"), "{said}");
}

#[tokio::test]
async fn a_suggestion_of_too_many_steps_says_where_the_rest_goes() {
    let bench = Bench::with("product-launch").await;
    let add = json!({ "at": "/", "do": "insert", "blocks": [{ "kind": "text", "text": "x" }] });
    let mut set = None;
    let mut said = String::new();
    for _ in 0..8 {
        let edit = Value::from(vec![add.clone(); 40]);
        match bench.edit_in(set.as_deref(), edit, Map::new()).await {
            Ok(done) => set = Some(done.set.id),
            Err(no) => {
                said = no.text();
                break;
            }
        }
    }
    assert!(said.contains("One change holds up to 256 steps"), "{said}");
    assert!(!said.contains("patch") && !said.contains("ops"), "{said}");
}

#[tokio::test]
async fn a_block_of_an_add_on_is_written_with_its_own_fields_and_checked_by_them() {
    let bench = Bench::with("product-launch").await;
    let file = crate::addons::tests::example("opening-hours", |_| {});
    let block = json!({ "kind": "addon", "block": "opening-hours/week", "fields": {
        "title": { "text": "When we are here" },
        "days": { "list": [{ "day": { "text": "Sunday" }, "hours": { "text": "by phone" } }] },
        "more": { "href": "/" },
    } });
    let insert = |block: &Value| json!([{ "at": "/", "do": "insert", "blocks": [block] }]);
    // Not before the add-on is there.
    assert!(bench.edit(insert(&block)).await.is_err());
    let mut tx = gesso_db::begin_immediate(&bench.app.pool).await.unwrap();
    gesso_db::addons::install_in(&mut tx, &bench.site, &file, None, None)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let done = bench.edit(insert(&block)).await.unwrap();
    let text = done.text("http://x");
    assert!(text.contains("opening-hours/week"), "{text}");
    let page = with_change(&bench, "/", &done.set.id).await;
    let mut found = None;
    fn look(node: &Node, found: &mut Option<Value>) {
        if node.kind == "addon" {
            *found = node.props.get("fields").cloned();
        }
        node.children.iter().for_each(|child| look(child, found));
    }
    look(&page, &mut found);
    assert_eq!(found.unwrap(), block["fields"]);
    // A field that the block does not have, and a value of another type.
    for fields in [
        json!({ "price": { "text": "5" } }),
        json!({ "title": { "number": 5 } }),
        json!({ "more": { "href": "javascript:alert(1)" } }),
    ] {
        let mut wrong = block.clone();
        wrong["fields"] = fields.clone();
        let refused = bench.edit(insert(&wrong)).await.unwrap_err();
        assert_eq!(refused.code, Code::ValueRefused, "{fields}");
    }
}
