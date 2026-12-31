//! What an app can change, and what it is told when something does not fit.

use super::*;
use crate::suggest::refusal::Code;
use gesso_core::changes::{find as node, patch_to, Node};

async fn launch() -> (Bench, String) {
    let bench = Bench::with("product-launch").await;
    let home = bench.read("/").await;
    (bench, home)
}

/// One edit that has to be refused, and the answer.
async fn refused(bench: &Bench, edit: Value) -> (Code, String) {
    let before = bench.count("change_sets").await;
    let refusal = bench.edit(json!([edit])).await.unwrap_err();
    let text = refusal.text();
    assert!(text.ends_with("Nothing was changed."), "{text}");
    assert_eq!(bench.count("change_sets").await, before);
    (refusal.code, text)
}

fn at(home: &str, text: &str) -> String {
    format!("/#{}", find(home, text))
}

/// Short name of the block that stands around the one with `text`.
fn around(outline: &str, text: &str) -> String {
    let lines: Vec<&str> = outline.lines().collect();
    let depth = |line: &str| line.len() - line.trim_start().len();
    let at = lines.iter().position(|line| line.contains(text)).unwrap();
    let above = lines[..at].iter().rev();
    let mut above = above.filter(|line| depth(line) < depth(lines[at]));
    find(above.next().unwrap(), "[")
}

/// The page as it would be with everything that a change suggests.
async fn with_change(bench: &Bench, at: &str, id: &str) -> Node {
    let target = bench.target(at).await;
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let desk = change_sets::open_in(&mut conn, &bench.site, Some(id), &target).await;
    desk.unwrap().unwrap().unwrap().doc.node()
}

#[tokio::test]
async fn every_kind_of_edit_is_suggested_and_the_page_stays_as_it_was() {
    let (bench, home) = launch().await;
    let target = bench.target("/").await;
    let before = bench.doc(&target).await;
    let edits = json!([
        { "at": at(&home, "Pay for the team"), "do": "set", "value": "Pay for people, *not* features." },
        { "at": at(&home, "\"$8\""), "do": "set", "name": "text", "value": "$9" },
        { "at": "/", "do": "replace_text", "find": "send to whoever asks for one.", "with": "send." },
        { "at": format!("/#{}", around(&home, "Can we take our data")), "do": "repeat",
          "texts": ["Is there an app?", "Yes, for **every** phone."] },
        { "at": "/", "do": "insert", "blocks": [{ "section": "prices", "texts": { "title": "More plans" } }] },
        { "at": at(&home, "Good questions"), "do": "insert",
          "blocks": [{ "kind": "text", "text": "Ask us anything." },
                     { "kind": "button", "label": "Write to us", "href": "/kontakt" }] },
        { "at": at(&home, "Choose a plan"), "do": "remove" },
        { "at": at(&home, "One shared page"), "do": "move", "from": find(&home, "Friday summary"), "place": "before" },
        { "at": "/", "do": "set", "name": "description", "value": "A calm planner." },
    ]);
    let done = bench.edit(edits).await.unwrap();
    assert_eq!(bench.doc(&target).await, before, "a person has not decided");
    assert_eq!(done.docs.len(), 1);
    assert!(!done.docs[0].own);
    assert_eq!(done.docs[0].revision, 1);
    // A page that does not exist yet is no mistake.
    let notes = [
        "/kontakt is no page of this site yet.",
        "The section \"prices\" still has its example words for note and prices.",
    ];
    assert_eq!(done.notes, notes);
    let text = done.text("http://x");
    for line in [
        "h2 \"Pay for the team, not for every feature.\" => h2 | Pay for people, *not* features.",
        "text \"$8\" => text \"$9\"",
        "h3 \"Is there an app?\"",
        "text | Yes, for **every** phone.",
        "h2 \"More plans\"",
        "removed: button \"Choose a plan\" -> #pricing",
        "[description] \"Casa Lume is a calm weekly planner for small teams.\" => \"A calm planner.\"",
        "waits for a person to decide: http://x",
    ] {
        assert!(text.contains(line), "{line}\n{text}");
    }
    let page = with_change(&bench, "/", &done.set.id).await;
    let plans = &page.children[page.children.len() - 1];
    assert_eq!(plans.kind, "section");
    let mut names = Vec::new();
    fn kinds(node: &Node, out: &mut Vec<String>) {
        out.push(
            node.props
                .get("text")
                .map_or_else(|| node.kind.clone(), Value::to_string),
        );
        node.children.iter().for_each(|child| kinds(child, out));
    }
    kinds(&page, &mut names);
    let place = |text: &str| names.iter().position(|name| name.contains(text));
    assert_eq!(
        place("Good questions").unwrap() + 1,
        place("Ask us anything").unwrap()
    );
    assert!(place("Friday summary").unwrap() < place("One shared page").unwrap());
    assert!(place("Is there an app?").unwrap() > place("Can we take our data").unwrap());
    // Spaced as the editor does it, where the box leaves no room.
    let new = names.iter().filter(|name| name.contains("Ask us")).count();
    assert_eq!(new, 1);
}

#[tokio::test]
async fn edits_add_up_in_one_change_and_a_text_written_twice_is_one_step() {
    let (bench, home) = launch().await;
    let price = at(&home, "\"$8\"");
    let set = |value: &str| json!([{ "at": price, "do": "set", "value": value }]);
    let first = bench.edit(set("$9")).await.unwrap();
    let id = first.set.id.clone();
    for value in ["$10", "$11"] {
        let again = bench.edit_in(Some(&id), set(value), Map::new()).await;
        assert_eq!(again.unwrap().set.id, id);
    }
    let rows = "changes WHERE set_id IS NOT NULL";
    assert_eq!(bench.count(rows).await, 1);
    let steps = "changes, json_each(patch_json) WHERE set_id IS NOT NULL";
    assert_eq!(bench.count(steps).await, 1);
    assert_eq!(bench.count("change_sets").await, 1);
}

#[tokio::test]
async fn one_wrong_edit_stops_them_all_and_is_named() {
    let (bench, home) = launch().await;
    let edits = json!([
        { "at": at(&home, "\"$8\""), "do": "set", "value": "$9" },
        { "at": "/#zzzz", "do": "set", "value": "x" },
        { "at": "/", "do": "trash" },
    ]);
    let refusal = bench.edit(edits).await.unwrap_err();
    assert_eq!(refusal.code, Code::RefNotFound);
    let text = refusal.text();
    assert!(
        text.starts_with("ref_not_found: Edit 2 of 3: / has no \"zzzz\"."),
        "{text}"
    );
    for table in [
        "change_sets",
        "change_parts",
        "changes WHERE set_id IS NOT NULL",
    ] {
        assert_eq!(bench.count(table).await, 0, "{table}");
    }
}

#[tokio::test]
async fn a_refusal_says_what_would_be_right() {
    let (bench, home) = launch().await;
    let price = at(&home, "\"$8\"");
    let faq = around(&home, "Can we take our data");
    let block = |value: Value| json!({ "at": "/", "do": "insert", "blocks": [value] });
    let table = [
        (
            json!({ "at": "/pricng", "do": "set", "value": "x" }),
            Code::RefNotFound,
            "find_content",
        ),
        (
            json!({ "do": "set", "value": "x" }),
            Code::ValueRefused,
            "/pricing#0aww",
        ),
        (
            json!({ "at": price, "do": "colour" }),
            Code::ValueRefused,
            "replace_text, repeat",
        ),
        (
            json!({ "at": price, "do": "set", "valeu": "x" }),
            Code::UnknownField,
            "find, with",
        ),
        (
            json!({ "at": price, "do": "set" }),
            Code::ValueRefused,
            "Use null",
        ),
        (
            json!({ "at": price, "do": "set", "name": "href", "value": "/" }),
            Code::UnknownField,
            // Since blocks have styles of the site, "look" stands before it.
            "It has look, text",
        ),
        (
            json!({ "at": price, "do": "set", "name": "style.colour", "value": "red" }),
            Code::UnknownField,
            "Close to it: color.",
        ),
        (
            json!({ "at": price, "do": "set", "name": "style.color", "value": "url(x)" }),
            Code::ValueRefused,
            "#0c6b4d",
        ),
        (
            json!({ "at": "/", "do": "replace_text", "find": "One shared weak", "with": "x" }),
            Code::TextNotFound,
            "The closest text there is \"One shared week\".",
        ),
        (
            json!({ "at": "/", "do": "replace_text", "find": "Friday summary", "with": "x" }),
            Code::TextNotFound,
            "is there 2 times: in ",
        ),
        (
            block(json!({ "kind": "pricing-table" })),
            Code::UnknownKind,
            "Ready-made sections: compare, prices.",
        ),
        (
            block(json!({ "section": "price" })),
            Code::UnknownKind,
            "Close to it: prices, price-list.",
        ),
        (
            block(json!({ "section": "prices", "texts": { "x": "y" } })),
            Code::UnknownField,
            "prices (a list of {name, price, text})",
        ),
        (
            block(json!({ "kind": "image", "src": "https://x.test/a.png" })),
            Code::ValueRefused,
            "add_media",
        ),
        (
            block(json!({ "kind": "text", "text": "a ![b](https://x.test/a.png)" })),
            Code::ValueRefused,
            "add_media",
        ),
        (
            block(json!({ "kind": "heading", "level": 9, "text": "x" })),
            Code::ValueRefused,
            "from 1 to 6",
        ),
        (
            block(json!({ "kind": "button", "label": "x", "href": "javascript:alert(1)" })),
            Code::ValueRefused,
            "https://",
        ),
        (
            block(
                json!({ "kind": "text", "text": "x", "blocks": [{ "kind": "text", "text": "y" }] }),
            ),
            Code::ValueRefused,
            "holds no other blocks",
        ),
        (
            block(json!({ "kind": "collection-list", "binding": { "collection": "nope" } })),
            Code::ValueRefused,
            "nope",
        ),
        (
            json!({ "at": "/", "do": "set", "name": "slug", "value": "Über uns" }),
            Code::ValueRefused,
            "lower-case letters",
        ),
        (
            json!({ "at": "/", "do": "set", "name": "description", "value": "x".repeat(161) }),
            Code::ValueRefused,
            "160 characters",
        ),
        (
            json!({ "at": "/", "do": "set", "value": "x" }),
            Code::UnknownField,
            "title, slug, description",
        ),
        (
            json!({ "at": "/", "do": "remove" }),
            Code::ValueRefused,
            "trash",
        ),
        (
            json!({ "at": price, "do": "trash" }),
            Code::ValueRefused,
            "remove",
        ),
        (
            json!({ "at": format!("/#{faq}"), "do": "repeat", "texts": ["a", "b", "c"] }),
            Code::ValueRefused,
            "room for 2 texts: \"Can we take",
        ),
        (
            json!({ "at": format!("/#{faq}"), "do": "move", "from": faq }),
            Code::ValueRefused,
            "into itself",
        ),
        (
            json!({ "at": price, "do": "move", "from": "/x#abcd" }),
            Code::ValueRefused,
            "another page",
        ),
    ];
    for (edit, code, says) in table {
        let (was, text) = refused(&bench, edit.clone()).await;
        assert_eq!(was, code, "{edit}\n{text}");
        assert!(text.contains(says), "{edit}\n{text}");
    }
    let none = bench.edit(json!([])).await.unwrap_err().text();
    assert!(none.contains("1 to 100 edits"), "{none}");
    let many = vec![json!({ "at": price, "do": "set", "value": "x" }); 101];
    let many = bench.edit(json!(many)).await.unwrap_err().text();
    assert!(many.contains("this one has 101"), "{many}");
}

#[tokio::test]
async fn plain_words_stay_plain_and_markdown_becomes_formatting() {
    let (bench, home) = launch().await;
    let price = at(&home, "\"$8\"");
    let short = find(&home, "\"$8\"");
    let target = bench.target("/").await;
    let id = bench.block(&target, &short).await;
    // Text that only looks like Markdown was never meant as such.
    let ben = bench.user.clone();
    let stars = Op::Set {
        id: id.clone(),
        prop: "text".into(),
        value: json!("5 * 3 = 15, and snake_case_name"),
    };
    bench.person_writes(&ben, &target, vec![stars]).await;
    let table = [
        ("Ten *euros*", true, "<p>Ten <em>euros</em></p>"),
        ("Ten euros & more", false, "Ten euros & more"),
        ("[Plans](/)", true, "<p><a href=\"/\">Plans</a></p>"),
        // Without formatting this is words, and escaped on the page.
        ("<script>x</script>", false, "<script>x</script>"),
        ("*a* \\<script>", true, "<p><em>a</em> &lt;script&gt;</p>"),
    ];
    for (value, rich, stored) in table {
        let edit = json!([{ "at": price, "do": "set", "value": value }]);
        let done = bench.edit(edit).await.unwrap();
        let page = with_change(&bench, "/", &done.set.id).await;
        let block = node(&page, &id).unwrap();
        assert_eq!(block.props["text"], json!(stored), "{value}");
        assert_eq!(
            block.props.get("rich") == Some(&json!(true)),
            rich,
            "{value}"
        );
    }
    for (value, says) in [
        (
            "*a* <script>x</script>",
            "cannot hold the HTML \"<script>\"",
        ),
        ("*a* <span>x</span>", "Write Markdown"),
        (
            "[a](javascript:alert)",
            "The link \"javascript:alert\" leads nowhere.",
        ),
        ("*a* <a href='data:x'>a</a>", "leads nowhere"),
        ("[a](posts/nope)", "posts"),
    ] {
        let (_, text) = refused(&bench, json!({ "at": price, "do": "set", "value": value })).await;
        assert!(text.contains(says), "{value}\n{text}");
    }
    let edit = json!([{ "at": "/", "do": "replace_text", "find": "15, and", "with": "15 and" }]);
    let done = bench.edit(edit).await.unwrap();
    let page = with_change(&bench, "/", &done.set.id).await;
    let block = node(&page, &id).unwrap();
    assert_eq!(block.props["text"], json!("5 * 3 = 15 and snake_case_name"));
}

#[tokio::test]
async fn what_markdown_cannot_say_is_never_lost_by_accident() {
    let (bench, home) = launch().await;
    let target = bench.target("/").await;
    let short = find(&home, "Read the survey answers");
    let id = bench.block(&target, &short).await;
    let html =
        "<p>One</p><table><tbody><tr><td colspan=\"2\">a</td></tr></tbody></table><p>Two</p>";
    let me = bench.user.clone();
    let set = |prop: &str, value: Value| Op::Set {
        id: id.clone(),
        prop: prop.into(),
        value,
    };
    let patch = vec![set("rich", json!(true)), set("text", json!(html))];
    bench.person_writes(&me, &target, patch).await;
    let read = bench.read(&format!("/#{short}")).await;
    let keep = read.lines().find(|line| line.contains("{{keep")).unwrap();
    let keep = keep.trim().trim_start_matches("| ").to_owned();
    let place = format!("/#{short}");
    let (code, text) = refused(
        &bench,
        json!({ "at": place, "do": "set", "value": "One\n\nTwo" }),
    )
    .await;
    assert_eq!(code, Code::WouldLose);
    assert!(text.contains(keep.trim_matches(['{', '}'])), "{text}");
    let value = format!("First\n\n{keep}\n\nTwo");
    let done = bench.edit(json!([{ "at": place, "do": "set", "value": value }]));
    let done = done.await.unwrap();
    let page = with_change(&bench, "/", &done.set.id).await;
    let stored = node(&page, &id).unwrap().props["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(stored, html.replace("One", "First"));

    // The line only stands for the table. Words in it are not on the page.
    let replace = |find: &str, with: &str| json!({ "at": place, "do": "replace_text", "find": find, "with": with });
    let sign = keep.trim_matches(['{', '}']);
    let word = sign.split(": ").nth(1).unwrap().split(' ').next().unwrap();
    for find in [word, sign] {
        let (code, text) = refused(&bench, replace(find, "chart")).await;
        assert_eq!(code, Code::TextNotFound, "{text}");
        assert!(!text.contains("Closest"), "{text}");
    }
    let (_, text) = refused(&bench, replace("Two", "Two")).await;
    assert!(text.contains("nothing to suggest"), "{text}");
    let same = json!({ "at": place, "do": "set", "value": format!("One\n\n{keep}\n\nTwo") });
    let (_, text) = refused(&bench, same).await;
    assert!(text.contains("nothing to suggest"), "{text}");
    let more = bench.edit(json!([replace(
        &format!("{keep}\n\nTwo"),
        &format!("{keep}\n\nThree")
    )]));
    let more = more.await.unwrap_or_else(|no| panic!("{}", no.text()));
    let page = with_change(&bench, "/", &more.set.id).await;
    let stored = node(&page, &id).unwrap().props["text"].clone();
    assert_eq!(stored, html.replace("Two", "Three"));
}

#[tokio::test]
async fn somebody_who_was_faster_is_named_and_only_when_it_matters() {
    let (bench, home) = launch().await;
    let ben = bench.colleague("Ben", Role::Editor).await;
    let target = bench.target("/").await;
    let price = bench.block(&target, &find(&home, "\"$8\"")).await;
    let set = Op::Set {
        id: price,
        prop: "text".into(),
        value: json!("$12"),
    };
    bench.person_writes(&ben, &target, vec![set]).await;
    let rev: Map<String, Value> = json!({ "/": 1 }).as_object().unwrap().clone();
    let edit = |text: &str| json!([{ "at": at(&home, text), "do": "set", "value": "New" }]);
    let clash = bench.edit_in(None, edit("\"$8\""), rev.clone()).await;
    let clash = clash.unwrap_err();
    assert_eq!(clash.code, Code::ChangedSince);
    assert!(
        clash.text().contains("Ben changed the same part of /"),
        "{}",
        clash.text()
    );
    // Something else on the page is free, and so is the same after reading it.
    bench
        .edit_in(None, edit("One shared page"), rev)
        .await
        .unwrap();
    let now = json!({ "/": 2 }).as_object().unwrap().clone();
    bench.edit_in(None, edit("\"$8\""), now).await.unwrap();
}

#[tokio::test]
async fn the_look_is_for_people_who_may_change_the_design() {
    let (mut bench, home) = launch().await;
    let cleo = bench.colleague("Cleo", Role::Editor).await;
    assert!(!cleo.can(gesso_core::roles::Permission::Design));
    bench.user = cleo;
    let price = at(&home, "\"$8\"");
    let faq = format!("/#{}", around(&home, "Can we take our data"));
    let card = json!({ "kind": "container", "style": { "background-color": "#fff" },
                       "blocks": [{ "kind": "text", "text": "x" }] });
    let not = [
        json!({ "at": price, "do": "set", "name": "style.color", "value": "#000" }),
        json!({ "at": "/", "do": "insert", "blocks": [card] }),
        json!({ "at": "/", "do": "insert", "blocks": [{ "kind": "section", "blocks": [] , "style": { "color": "#fff" } }] }),
    ];
    for edit in not {
        let (code, text) = refused(&bench, edit.clone()).await;
        assert_eq!(code, Code::NeedsDesign, "{edit}\n{text}");
        assert!(
            text.contains("Edit 1 of 1: ") && text.contains("ready-made section"),
            "{text}"
        );
    }
    let pages = bench.count("pages").await;
    let blocks = [json!({ "kind": "columns", "style": { "gap": "3px" }, "blocks": [] })];
    let new = New {
        blocks: Some(&blocks),
        ..NEW
    };
    let refusal = bench.create(new).await.unwrap_err();
    assert_eq!(refusal.code, Code::NeedsDesign, "{}", refusal.text());
    assert_eq!(bench.count("pages").await, pages);
    let blocks = [
        json!({ "section": "prices" }),
        json!({ "kind": "text", "text": "x" }),
    ];
    let new = New {
        blocks: Some(&blocks),
        ..NEW
    };
    bench.create(new).await.unwrap();
    let free = json!([
        { "at": price, "do": "set", "value": "$9" },
        { "at": faq, "do": "repeat", "texts": ["One more?", "Yes."] },
        { "at": "/", "do": "insert", "blocks": [{ "section": "questions" }] },
        { "at": at(&home, "Good questions"), "do": "insert", "blocks": [{ "kind": "text", "text": "Ask." }] },
    ]);
    let done = bench.edit(free).await.unwrap();
    // The same person can keep it, too.
    let kept = bench.keep(&done.set.id, &BTreeMap::new()).await;
    assert!(matches!(kept, Kept::Done(left) if left.is_empty()));
    // A page that is already designed is refused with the edit that does it.
    let two = json!([
        { "at": price, "do": "set", "value": "$10" },
        { "at": "/", "do": "insert", "blocks": [{ "kind": "columns", "style": { "gap": "3px" } }] },
    ]);
    let text = bench.edit(two).await.unwrap_err().text();
    assert!(text.starts_with("needs_design: Edit 2 of 2: "), "{text}");
}

#[tokio::test]
async fn entries_are_edited_field_by_field() {
    let bench = Bench::with("blog").await;
    let slugs: Vec<String> = sqlx::query_scalar(
        "SELECT i.slug FROM items i JOIN collections c ON c.id = i.collection_id
         WHERE c.slug = 'posts' ORDER BY i.id",
    )
    .fetch_all(&bench.app.pool)
    .await
    .unwrap();
    let post = format!("posts/{}", slugs[0]);
    let read = bench.read(&post).await;
    assert!(
        read.starts_with(&format!("{post}  entry of \"Posts\" ")),
        "{read}"
    );
    let target = bench.target(&post).await;
    let before = bench.doc(&target).await;
    let edits = json!([
        { "at": format!("{post}#title"), "do": "set", "value": "A new title" },
        { "at": format!("{post}#body"), "do": "set", "value": "First.\n\n## Second\n\n- [one](posts/repair-it-or-let-it-go)\n- [two](/nowhere)" },
        { "at": post, "do": "set", "name": "description", "value": "What it is about." },
        { "at": format!("{post}#slug"), "do": "set", "value": "a-new-title" },
        { "at": format!("{post}#author"), "do": "set", "value": "ida-holm" },
    ]);
    let done = bench.edit(edits).await.unwrap();
    assert_eq!(bench.doc(&target).await, before);
    assert_eq!(done.notes, ["/nowhere is no page of this site yet."]);
    let id = done.set.id;
    bench.keep(&id, &BTreeMap::new()).await;
    let Doc::Item { item, .. } = bench.doc(&target).await else {
        panic!("an entry")
    };
    assert_eq!(item.slug, "a-new-title");
    assert_eq!(item.seo["description"], "What it is about.");
    assert_eq!(
        item.data["body"],
        "<p>First.</p><h2>Second</h2><ul><li><a href=\"/blog/repair-it-or-let-it-go\">one</a></li><li><a href=\"/nowhere\">two</a></li></ul>"
    );
    let table = [
        (
            json!({ "at": "posts/a-new-title#titel", "do": "set", "value": "x" }),
            Code::UnknownField,
            "It has title",
        ),
        (
            json!({ "at": "posts/a-new-title#title", "do": "set", "value": "" }),
            Code::ValueRefused,
            "title",
        ),
        (
            json!({ "at": "posts/a-new-title#author", "do": "set", "value": "nobody" }),
            Code::RefNotFound,
            "authors/nobody",
        ),
        (
            json!({ "at": "posts/a-new-title", "do": "remove" }),
            Code::ValueRefused,
            "An entry has fields",
        ),
        (
            json!({ "at": "posts/a-new-titel", "do": "trash" }),
            Code::RefNotFound,
            "Close to it: posts/a-new-title",
        ),
    ];
    for (edit, code, says) in table {
        let (was, text) = refused(&bench, edit.clone()).await;
        assert_eq!(was, code, "{edit}\n{text}");
        assert!(text.contains(says), "{edit}\n{text}");
    }
}

#[tokio::test]
async fn pictures_have_short_addresses_and_their_alt_text_is_suggested() {
    let bench = Bench::with("local-business").await;
    let prices = bench.read("/prices").await;
    let line = prices
        .lines()
        .find(|line| line.contains("image media/"))
        .unwrap();
    let file = line
        .split("media/")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    let file = format!("media/{file}");
    assert!(bench
        .read(&file)
        .await
        .starts_with(&format!("{file}  image \"")));
    let done = bench
        .edit(json!([
            { "at": format!("{file}#alt"), "do": "set", "value": "Roses in paper" },
            { "at": format!("/prices#{}", find(&prices, "image media/")), "do": "set", "name": "alt", "value": "" },
        ]))
        .await
        .unwrap();
    assert_eq!(done.files.len(), 1);
    let answer = done.text("x");
    assert!(answer.contains("=> \"Roses in paper\""), "{answer}");
    // Empty alt text on a page says that the picture is only decoration.
    assert!(answer.contains("(decoration)"), "{answer}");
    let alt = "SELECT count(*) FROM media WHERE alt = 'Roses in paper'";
    let alts = || async {
        sqlx::query_scalar::<_, i64>(alt)
            .fetch_one(&bench.app.pool)
            .await
    };
    assert_eq!(alts().await.unwrap(), 0);
    bench.keep(&done.set.id, &BTreeMap::new()).await;
    assert_eq!(alts().await.unwrap(), 1);
    // Every other place wants a file of the library.
    let (code, _) = refused(
        &bench,
        json!({ "at": "media/00", "do": "set", "value": "x" }),
    )
    .await;
    assert_eq!(code, Code::RefNotFound);
}

/// Whoever sends back what they have read changes nothing.
#[tokio::test]
async fn reading_and_writing_back_changes_nothing_on_any_starter() {
    for starter in STARTERS {
        let bench = Bench::with(starter).await;
        let pages: Vec<String> = sqlx::query_scalar("SELECT id FROM pages")
            .fetch_all(&bench.app.pool)
            .await
            .unwrap();
        for id in pages {
            let target = Target::page(&id);
            let doc = bench.doc(&target).await;
            let page = doc.node();
            let mut conn = bench.app.pool.acquire().await.unwrap();
            let mut names = Names::load(&mut conn, &bench.site).await.unwrap();
            read::learn(&mut conn, &mut names, &doc, &page)
                .await
                .unwrap();
            let address = address::of(&mut conn, &doc).await.unwrap();
            let refs = Refs::of(&page);
            let mut edits = Vec::new();
            fn all(node: &Node, refs: &Refs, names: &Names, at: &str, out: &mut Vec<Value>) {
                let own = gesso_core::blocks::block(&node.kind).is_some_and(|b| b.text.is_some());
                let words = crate::suggest::outline::words(node, names);
                let bound = node.binding.as_ref().is_some_and(|b| b.field.is_some());
                if own && !words.is_empty() && !bound {
                    let at = format!("{at}#{}", refs.short(&node.id));
                    out.push(json!({ "at": at, "do": "set", "value": words }));
                }
                node.children
                    .iter()
                    .for_each(|child| all(child, refs, names, at, out));
            }
            all(&page, &refs, &names, &address, &mut edits);
            let mut planner = crate::suggest::edit::Planner::new(&mut names, None, true);
            planner
                .all(&mut conn, &edits)
                .await
                .map_err(|p| format!("{p:?}"))
                .unwrap();
            let mut after = page.clone();
            for work in &planner.plan.works {
                gesso_core::changes::apply_mut(&mut after, &work.ops).unwrap();
            }
            assert_eq!(patch_to(&page, &after), vec![], "{starter} {address}");
        }
    }
}

/// The answer says how much fits and how to go on, and that way works.
#[tokio::test]
async fn a_long_page_is_sent_in_several_calls() {
    let bench = Bench::with("product-launch").await;
    let block =
        |at: usize| json!({ "kind": "text", "text": format!("{at} {}", "word ".repeat(200)) });
    let blocks: Vec<Value> = (0..70).map(block).collect();
    let new = |blocks| New {
        title: "Long",
        blocks: Some(blocks),
        ..NEW
    };
    let refusal = bench.create(new(&blocks)).await.unwrap_err().text();
    assert!(
        refusal.contains("60,000") && refusal.contains("the same change"),
        "{refusal}"
    );
    assert!(!refusal.contains("patch"), "{refusal}");
    let id = bench.create(new(&blocks[..35])).await.unwrap().set.id;
    let rest = json!([{ "at": "/long", "do": "insert", "blocks": blocks[35..] }]);
    bench.edit_in(Some(&id), rest, Map::new()).await.unwrap();
    // To a page that is there already.
    let all = json!([{ "at": "/", "do": "insert", "blocks": blocks }]);
    let refusal = bench.edit(all).await.unwrap_err().text();
    assert!(refusal.contains("another change"), "{refusal}");
    let half = |part: &[Value]| json!([{ "at": "/", "do": "insert", "blocks": part }]);
    let id = bench.edit(half(&blocks[..35])).await.unwrap().set.id;
    let more = half(&blocks[35..]);
    let refusal = bench.edit_in(Some(&id), more.clone(), Map::new()).await;
    let refusal = refusal.unwrap_err().text();
    assert!(refusal.contains("another change"), "{refusal}");
    bench.edit(more).await.unwrap();
    // One text that is too long by itself.
    let text = json!([{ "kind": "text", "text": "word ".repeat(9_000) }]);
    let edit = json!([{ "at": "/", "do": "insert", "blocks": text }]);
    let refusal = bench.edit(edit).await.unwrap_err().text();
    assert!(refusal.contains("32,000"), "{refusal}");
}

/// What visitors would not see is refused, and a place becomes a map.
#[tokio::test]
async fn an_embed_shows_something_or_is_refused() {
    let bench = Bench::with("blog").await;
    let insert = |href: &str| {
        let blocks = json!([{ "kind": "embed", "href": href }]);
        json!([{ "at": "/about", "do": "insert", "blocks": blocks }])
    };
    for (href, stored) in [
        (
            "https://youtu.be/dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ",
        ),
        ("8 Mill Lane, Porto", "q=8+Mill+Lane%2C+Porto&output=embed"),
        (
            "https://www.google.com/maps?q=Mill+Lane&output=embed",
            "https://maps.google.com/maps?q=Mill+Lane&output=embed",
        ),
        (
            "https://www.google.com/maps/search/?api=1&query=Mill%20Lane",
            "https://maps.google.com/maps?q=Mill+Lane&output=embed",
        ),
        (
            "https://www.google.de/maps/place/Mill+Lane/@41.1,-8.6,17z",
            "https://maps.google.com/maps?q=Mill+Lane&output=embed",
        ),
    ] {
        let done = bench.edit(insert(href)).await.unwrap();
        let said = done.text("LINK");
        assert!(said.contains(stored), "{href}: {said}");
    }
    for href in [
        "https://example.com/film",
        "https://maps.app.goo.gl/abc",
        "https://www.google.com/search?q=mill",
        "youtube.com/watch?v=dQw4w9WgXcQ",
        "/contact",
        "javascript:alert(1)",
    ] {
        let refused = bench.edit(insert(href)).await.unwrap_err().text();
        assert!(refused.contains("street and town"), "{href}: {refused}");
    }
}

/// What Markdown cannot say goes away by its id, in an entry and in a block.
#[tokio::test]
async fn an_embed_in_a_text_is_removed_by_its_id() {
    let bench = Bench::with("blog").await;
    let html = "<p>One</p><figure data-embed=\"https://www.youtube.com/watch?v=dQw4w9WgXcQ\"></figure><p>Two</p>";
    let post = bench.target("posts/the-list-on-the-fridge").await;
    let about = bench.target("/about").await;
    let page = bench.read("/about").await;
    let short = find(&page, "] text");
    let block = bench.block(&about, &short).await;
    let set = |id: &str, prop: &str, value: Value| Op::Set {
        id: id.to_owned(),
        prop: prop.into(),
        value,
    };
    let root = bench.doc(&post).await.node().id;
    bench
        .person_writes(&bench.user, &post, vec![set(&root, "body", json!(html))])
        .await;
    let patch = vec![
        set(&block, "rich", json!(true)),
        set(&block, "text", json!(html)),
    ];
    bench.person_writes(&bench.user, &about, patch).await;
    for (place, at) in [
        (
            "posts/the-list-on-the-fridge",
            "posts/the-list-on-the-fridge#body".to_owned(),
        ),
        ("/about", format!("/about#{short}")),
    ] {
        let read = bench.read(&at).await;
        let line = read.lines().find(|line| line.contains("{{keep")).unwrap();
        let id = line
            .split("{{keep ")
            .nth(1)
            .unwrap()
            .split(':')
            .next()
            .unwrap();
        let not = json!({ "at": at, "do": "set", "value": "One\n\nTwo" });
        let (code, text) = refused(&bench, not).await;
        assert_eq!(code, Code::WouldLose);
        assert!(text.contains("do remove"), "{text}");
        let edit = json!([{ "at": format!("{place}#{id}"), "do": "remove" }]);
        let done = bench.edit(edit).await.unwrap();
        let answer = done.text("http://x");
        assert!(
            answer.contains(&format!("removed: {{{{keep {id}")),
            "{answer}"
        );
        let page = with_change(&bench, place, &done.set.id).await;
        let page = serde_json::to_string(&page).unwrap();
        assert!(!page.contains("youtube"), "{page}");
        assert!(page.contains("<p>One</p><p>Two</p>"), "{page}");
    }
    let field = json!({ "at": "posts/the-list-on-the-fridge#body", "do": "remove" });
    let (_, text) = refused(&bench, field).await;
    assert!(text.contains("An entry has fields"), "{text}");
}

#[tokio::test]
async fn a_refusal_leads_to_the_next_step() {
    let (bench, home) = launch().await;
    let ben = bench.colleague("Ben", Role::Editor).await;
    let target = bench.target("/").await;
    let price = bench.block(&target, &find(&home, "\"$8\"")).await;
    let set = Op::Set {
        id: price,
        prop: "text".into(),
        value: json!("$12"),
    };
    bench.person_writes(&ben, &target, vec![set]).await;
    // The text is gone because somebody else wrote there.
    let rev: Map<String, Value> = json!({ "/": 1 }).as_object().unwrap().clone();
    let old = |at: &str| json!([{ "at": at, "do": "replace_text", "find": "$8", "with": "$9" }]);
    for at in ["/".to_owned(), at(&home, "\"$8\"")] {
        let not = bench
            .edit_in(None, old(&at), rev.clone())
            .await
            .unwrap_err();
        assert_eq!(not.code, Code::ChangedSince, "{}", not.text());
        assert!(not.text().contains("Ben"), "{}", not.text());
    }
    // It never was in the text that nobody touched.
    let text = json!([{ "at": at(&home, "One shared page"), "do": "replace_text", "find": "$8", "with": "$9" }]);
    let not = bench.edit_in(None, text, rev).await.unwrap_err();
    assert_eq!(not.code, Code::TextNotFound, "{}", not.text());
    // The answers write [description], so it is an address as well.
    let set = json!([{ "at": "/#description", "do": "set", "value": "Short." }]);
    let answer = bench.edit(set).await.unwrap().text("http://x");
    assert!(answer.contains("[description]"), "{answer}");
    let read = bench
        .read_as("/#description", View::Outline)
        .await
        .unwrap_err();
    assert!(read.text().contains("the whole page"), "{}", read.text());
    let (_, text) = refused(
        &bench,
        json!({ "at": "/", "do": "insert", "blocks": [{ "section": "questions", "texts": { "questions": ["What?"] } }] }),
    )
    .await;
    assert!(
        text.contains("questions (a list of {answer, question})"),
        "{text}"
    );
}

/// A card that is written by hand is plain between two that have a style.
#[tokio::test]
async fn a_plain_card_in_a_row_leads_to_repeat() {
    let bench = Bench::with("product-launch").await;
    let card = around(&bench.read("/").await, "\"$8\"");
    let own = json!([{ "at": format!("/#{card}"), "do": "insert",
        "blocks": [{ "kind": "container", "blocks": [{ "kind": "text", "text": "Studio" }] }] }]);
    let notes = bench.edit(own).await.unwrap().notes.join("\n");
    assert!(notes.contains(&format!("the style of /#{card}")), "{notes}");
    assert!(notes.contains("do repeat"), "{notes}");
    let copy = json!([{ "at": format!("/#{card}"), "do": "repeat", "texts": ["Studio"] }]);
    let notes = bench.edit(copy).await.unwrap().notes.join("\n");
    assert!(!notes.contains("do repeat"), "{notes}");
}
