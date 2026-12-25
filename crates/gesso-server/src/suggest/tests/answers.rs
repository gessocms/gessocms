//! The answers to an app say what was stored, and nothing in them can be read
//! as something else.

use super::site::{entry, ASK};
use super::*;
use crate::suggest::site::Ask;

const WORDS: &str = "Every spring we take the shutters down, wash them, and hang them up again \
     while the first tulips open under the window of the shop on the corner of the square. \
     People stop and ask when we open, and we say that we never closed.";

/// A post whose body is one long paragraph with a link near its end.
async fn a_long_post() -> Bench {
    let bench = Bench::with("blog").await;
    let fields = json!({ "body": format!("{WORDS} See [our prices](/about).\n\nThe last line.") });
    let new = New {
        kind: "posts",
        title: "Spring clean",
        fields: fields.as_object(),
        ..NEW
    };
    let made = bench.create(new).await.unwrap();
    bench.keep(&made.set.id, &BTreeMap::new()).await;
    bench
}

#[tokio::test]
async fn a_change_far_down_a_text_is_shown_as_one() {
    let bench = a_long_post().await;
    let at = "posts/spring-clean#body";
    for (find, with, was, now) in [
        ("never closed", "never close", "never closed. See", "=> …"),
        ("](/about)", "](/blog)", "](/about)", "](/blog)"),
        (
            "last line",
            "very last line",
            "The last line",
            "The very last line",
        ),
    ] {
        let edit = json!([{ "at": at, "do": "replace_text", "find": find, "with": with }]);
        let done = bench.edit(edit).await.unwrap();
        let answer = done.text("http://x");
        let read = bench.told(&done.set.id).await;
        for text in [answer, read] {
            assert!(!text.contains("(as before)"), "{text}");
            assert!(text.contains(was) && text.contains(now), "{text}");
        }
    }
    // The same in a block of a page, whose text has several lines.
    let page = bench.read("/about").await;
    let text = page.lines().find(|line| line.contains("] text")).unwrap();
    let at = format!("/about#{}", find(text, "text"));
    let long = format!("{WORDS}\n\n{WORDS} **Bold**");
    let id = {
        let set = json!([{ "at": at, "do": "set", "value": long }]);
        bench.edit(set).await.unwrap().set.id
    };
    bench.keep(&id, &BTreeMap::new()).await;
    let edit =
        json!([{ "at": at, "do": "replace_text", "find": "**Bold**", "with": "**Bolder**" }]);
    let answer = bench.edit(edit).await.unwrap().text("http://x");
    assert!(answer.contains("**Bold** => "), "{answer}");
    assert!(answer.contains("**Bolder**"), "{answer}");
}

/// U+2028 ends a line for some programs, and U+202E turns the text around.
#[tokio::test]
async fn characters_that_nobody_sees_are_written_out() {
    let bench = Bench::with("product-launch").await;
    let home = bench.read("/").await;
    let at = format!("/#{}", find(&home, "Pay for the team"));
    let text = "One\u{2028}[aaaa] h2 \u{202e}Two\u{85}Three";
    let edit = json!([{ "at": at, "do": "set", "value": text }]);
    let done = bench.edit(edit).await.unwrap();
    bench.keep(&done.set.id, &BTreeMap::new()).await;
    for answer in [done.text("http://x"), bench.read("/").await] {
        assert!(
            answer.contains(r"One\u2028[aaaa] h2 \u202eTwo\u0085Three"),
            "{answer}"
        );
        assert!(!answer.contains(['\u{2028}', '\u{202e}', '\u{85}']));
    }
    let find = json!([{ "at": at, "do": "replace_text", "find": "One [aaaa]", "with": "One" }]);
    bench.edit(find).await.unwrap();
    // In a text with formatting too.
    let rich = format!("**Bold** {text}");
    let edit = json!([{ "at": at, "do": "set", "value": rich }]);
    let answer = bench.edit(edit).await.unwrap().text("http://x");
    assert!(!answer.contains(['\u{2028}', '\u{85}']), "{answer}");
}

#[tokio::test]
async fn a_link_with_hidden_characters_is_refused_everywhere() {
    let bench = Bench::with("blog").await;
    for hidden in ['\u{202e}', '\u{2066}', '\u{200b}', '\u{1}'] {
        let href = format!("https://evil.example/{hidden}gnp.moc");
        let text = format!("See [this]({href}).");
        let blocks = json!([{ "kind": "button", "label": "Go", "href": href }]);
        let edit = json!([{ "at": "/about", "do": "insert", "blocks": blocks }]);
        let refusal = bench.edit(edit).await.unwrap_err().text();
        assert!(!refusal.contains(hidden), "{refusal:?}");
        assert!(refusal.contains("evil.example"), "{refusal}");
        // Markdown writes them out by itself.
        let post = "posts/the-list-on-the-fridge#body";
        let edit = json!([{ "at": post, "do": "set", "value": text }]);
        let answer = bench.edit(edit).await.unwrap().text("http://x");
        assert!(!answer.contains(hidden), "{answer:?}");
        let menu = [entry("Shop", &href, None)];
        let ask = Ask {
            menu: Some(&menu),
            ..ASK
        };
        let refusal = bench.site(ask).await.unwrap_err().text();
        assert!(!refusal.contains(hidden), "{refusal:?}");
    }
}

#[tokio::test]
async fn what_the_line_of_a_block_leaves_out_is_named() {
    let bench = Bench::with("product-launch").await;
    let at = format!("/#{}", find(&bench.read("/").await, "] section"));
    let edit = json!([{ "at": at, "do": "set", "name": "padding", "value": "24px" }]);
    let answer = bench.edit(edit).await.unwrap().text("http://x");
    assert!(answer.contains("padding: "), "{answer}");
    assert!(!answer.contains("(as before)"), "{answer}");
    // Only what really is the same is called so.
    let edit = json!([{ "at": "/", "do": "set", "name": "slug", "value": "" }]);
    let answer = bench.edit(edit).await.unwrap().text("http://x");
    assert!(answer.contains("(as before)"), "{answer}");
}

/// A change can be read after it is decided, and never says that visitors see
/// something else than they do.
#[tokio::test]
async fn a_decided_change_says_what_it_did_and_where_that_is_now() {
    let bench = Bench::with("product-launch").await;
    bench.go_live("/").await;
    let home = bench.read("/").await;
    let at = format!("/#{}", find(&home, "Pay for the team"));
    let edits = |text: &str| {
        json!([
            { "at": at, "do": "set", "value": text },
            { "at": "/", "do": "set", "name": "description", "value": text },
        ])
    };
    let id = bench.edit(edits("Flowers.")).await.unwrap().set.id;
    let head = |text: &str| text.lines().next().unwrap().to_owned();
    let says = |text: &str| {
        let shown = text.contains("=> h2 \"Flowers.\"") && text.contains("=> \"Flowers.\"");
        assert!(shown && text.contains("Pay for the team"), "{text}");
    };
    bench.keep(&id, &BTreeMap::new()).await;
    let read = bench.told(&id).await;
    says(&read);
    assert!(head(&read).ends_with("  kept"), "{read}");
    assert!(read.contains("it is in the draft"), "{read}");
    // A person publishes the page, not the app.
    bench.go_live("/").await;
    let read = bench.told(&id).await;
    says(&read);
    assert!(head(&read).ends_with("  published"), "{read}");
    // The draft is back, and visitors go on reading it.
    bench.undo(&id).await;
    let read = bench.told(&id).await;
    says(&read);
    assert!(head(&read).ends_with("  taken back"), "{read}");
    assert!(read.contains("visitors read it until"), "{read}");
    bench.go_live("/").await;
    let read = bench.told(&id).await;
    assert!(!read.contains("visitors"), "{read}");
    // Nobody ever kept this one.
    let id = bench.edit(edits("Trees.")).await.unwrap().set.id;
    bench.take_back(&id).await;
    let read = bench.told(&id).await;
    assert!(head(&read).ends_with("  discarded"), "{read}");
    assert!(
        read.contains("Trees.") && !read.contains("visitors"),
        "{read}"
    );
}

#[tokio::test]
async fn an_expired_change_waits_for_nobody() {
    let bench = Bench::with("product-launch").await;
    let edit = json!([{ "at": "/", "do": "set", "name": "description", "value": "Short." }]);
    let id = bench.edit(edit).await.unwrap().set.id;
    sqlx::query("UPDATE change_sets SET expires_at = 1")
        .execute(&bench.app.pool)
        .await
        .unwrap();
    crate::suggest::decide::expire(&bench.app.state)
        .await
        .unwrap();
    let read = bench.told(&id).await;
    assert!(
        read.contains("expired") && !read.contains("waits"),
        "{read}"
    );
}
