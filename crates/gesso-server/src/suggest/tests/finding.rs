//! `find_content`: every place, with an address that the other tools take.

use super::*;
use crate::suggest::find as service;
use crate::suggest::find::{Ask, Missing, USUAL};
use gesso_db::search::Status;

fn ask() -> Ask<'static> {
    Ask {
        limit: USUAL,
        ..Ask::default()
    }
}

impl Bench {
    async fn find(&self, ask: Ask<'_>) -> Result<String, Refusal> {
        let mut conn = self.app.pool.acquire().await.unwrap();
        let mut names = Names::load(&mut conn, &self.site).await.unwrap();
        refusal(service::find(&mut conn, &mut names, ask).await)
    }
}

/// The matches, without the last line that says what was left out.
fn matches(answer: &str) -> Vec<&str> {
    let lines = answer.lines();
    lines
        .filter(|line| !line.starts_with(['[', 'N']) && !line.starts_with("Only files"))
        .collect()
}

#[tokio::test]
async fn words_are_found_with_the_address_that_takes_an_edit() {
    let bench = Bench::with("blog").await;
    let words = Ask {
        text: Some("LOOK after what"),
        ..ask()
    };
    let found = bench.find(words).await.unwrap();
    let home = bench.read("/").await;
    let at = find(&home, "h1 ");
    assert_eq!(
        matches(&found),
        [format!("/#{at}  h1 \"Look after what you have.\"  Draft")]
    );
    assert!(found.contains("Not searched: "), "{found}");
    let edit = json!([{ "at": format!("/#{at}"), "do": "set", "value": "Mend it." }]);
    let done = bench.edit(edit).await.unwrap();
    bench.keep(&done.set.id, &BTreeMap::new()).await;
    assert!(matches(&bench.find(words).await.unwrap()).is_empty());

    // Short ones with a sign too, which a search for people leaves out.
    for (at, value, asked) in [
        ("/#yksz", "It costs $8.", "$8"),
        ("/#yksz", "Call +1 (512) 555-0134.", "5125550134"),
        ("/#yksz", "Read **the** list.", "read the list"),
    ] {
        let edit = json!([{ "at": at.replace("yksz", &find(&home, "text \"Casa")), "do": "set", "value": value }]);
        let done = bench.edit(edit).await.unwrap();
        bench.keep(&done.set.id, &BTreeMap::new()).await;
        let ask = Ask {
            text: Some(asked),
            ..ask()
        };
        let found = bench.find(ask).await.unwrap();
        assert_eq!(matches(&found).len(), 1, "{asked}: {found}");
    }
    // All the words, but not next to each other, are not the exact words.
    let apart = Ask {
        text: Some("list the"),
        ..ask()
    };
    let found = bench.find(apart).await.unwrap();
    assert!(!found.contains("/#"), "{found}");
}

#[tokio::test]
async fn everything_that_leads_to_a_page_or_uses_a_file_is_found() {
    let bench = Bench::with("blog").await;
    let ask = |to| Ask {
        links_to: Some(to),
        ..ask()
    };
    let home = bench.read("/").await;
    let link = find(&home, "link \"All posts\"");
    let text = find(&home, "text \"Casa");
    let expected = [
        "menu  \"Blog\" -> /blog".to_owned(),
        format!("/#{link}  link \"All posts\" -> /blog  Draft"),
    ];
    let found = bench.find(ask("/blog")).await.unwrap();
    assert_eq!(matches(&found), expected);
    // Nothing leads to a page by the name of another.
    let done = bench
        .edit(json!([{ "at": format!("/#{text}"), "do": "set", "value":
            "See [the list](posts/the-list-on-the-fridge), [us](https://example.com/a?b=1&c=2) \
             and [more](https://example.com/abc)." }]))
        .await
        .unwrap();
    bench.keep(&done.set.id, &BTreeMap::new()).await;
    for (to, count) in [
        ("posts/the-list-on-the-fridge", 1),
        ("/blog/the-list-on-the-fridge", 1),
        ("https://example.com/a?b=1&c=2", 1),
        ("https://example.com/a", 1),
        ("https://example.com/ab", 0),
        ("https://example.com", 1),
        ("https://example.org", 0),
        ("authors/ida-holm", 2),
        ("/no-such-page", 0),
    ] {
        let found = bench.find(ask(to)).await.unwrap();
        assert_eq!(matches(&found).len(), count, "{to}: {found}");
    }
    let refused = bench.find(ask("media/zzzzzz")).await.unwrap_err();
    assert_eq!(refused.code.as_str(), "ref_not_found");
}

#[tokio::test]
async fn drafts_and_what_visitors_see_are_both_read() {
    let bench = Bench::with("product-launch").await;
    bench.go_live("/").await;
    let home = bench.read("/").await;
    let at = find(&home, "h1 ");
    let edit = json!([{ "at": format!("/#{at}"), "do": "set", "value": "Freshly mended" }]);
    let done = bench.edit(edit).await.unwrap();
    // Only suggested, so it is not on the page yet.
    let fresh = Ask {
        text: Some("Freshly mended"),
        ..ask()
    };
    assert!(matches(&bench.find(fresh).await.unwrap()).is_empty());
    bench.keep(&done.set.id, &BTreeMap::new()).await;
    let found = bench.find(fresh).await.unwrap();
    assert_eq!(
        matches(&found),
        [format!(
            "/#{at}  h1 \"Freshly mended\"  Live. Changes not published (only in the draft)"
        )]
    );
    let was = home.lines().find(|line| line.contains("h1 ")).unwrap();
    let was = was.split('"').nth(1).unwrap();
    let old = Ask {
        text: Some(was),
        ..ask()
    };
    let found = bench.find(old).await.unwrap();
    assert!(found.contains("(only in what visitors see)"), "{found}");
    for (status, count) in [
        (Status::Live, 1),
        (Status::Changed, 1),
        (Status::Scheduled, 0),
        (Status::Draft, 0),
    ] {
        let ask = Ask {
            status: Some(status),
            within: Some("/"),
            ..ask()
        };
        let found = bench.find(ask).await.unwrap();
        let home = matches(&found)
            .iter()
            .filter(|l| l.starts_with("/  "))
            .count();
        assert_eq!(home, count, "{status:?}: {found}");
    }
}

#[tokio::test]
async fn the_pages_of_an_answer_have_everything_once() {
    let bench = Bench::with("blog").await;
    for whole in [
        Ask {
            text: Some("the"),
            ..ask()
        },
        Ask {
            within: Some("/"),
            ..ask()
        },
    ] {
        let all = bench.find(whole).await.unwrap();
        let all = matches(&all);
        assert!(all.len() > 8);
        for limit in [1, 2, 3, 5] {
            let mut cursor: Option<String> = None;
            let mut got: Vec<String> = Vec::new();
            loop {
                let ask = Ask {
                    limit,
                    after: cursor.as_deref(),
                    ..whole
                };
                let answer = bench.find(ask).await.unwrap();
                let page = matches(&answer);
                assert!(page.len() <= limit);
                got.extend(page.into_iter().map(str::to_owned));
                match answer.split("after: \"").nth(1) {
                    Some(rest) => cursor = Some(rest.split('"').next().unwrap().to_owned()),
                    None => break,
                }
                assert!(got.len() <= all.len(), "{answer}");
            }
            assert_eq!(got, all, "{limit}");
        }
    }
}

#[tokio::test]
async fn what_is_missing_is_found_where_it_can_be_added() {
    let bench = Bench::with("blog").await;
    let file = bench.picture("mug.png", "").await;
    let other = bench.picture("jug.png", "A jug").await;
    let home = bench.read("/").await;
    let at = find(&home, "text \"Casa");
    let blocks = json!([
        { "kind": "image", "src": file },
        { "kind": "image", "src": other, "alt": "A jug" },
    ]);
    let edit =
        json!([{ "at": format!("/#{at}"), "do": "insert", "place": "after", "blocks": blocks }]);
    let done = bench.edit(edit).await.unwrap();
    bench.keep(&done.set.id, &BTreeMap::new()).await;
    let alt = Ask {
        missing: Some(Missing::Alt),
        ..ask()
    };
    let found = bench.find(alt).await.unwrap();
    let lines = matches(&found);
    assert_eq!(lines.len(), 2, "{found}");
    assert!(
        lines[0].starts_with("/#") && lines[0].contains(&file),
        "{found}"
    );
    assert_eq!(
        lines[1],
        format!("{file}  image \"mug.png\"  (alt missing)")
    );
    let used = Ask {
        links_to: Some(&other),
        ..ask()
    };
    let found = bench.find(used).await.unwrap();
    assert_eq!(matches(&found).len(), 1, "{found}");

    // Entries without a page of their own, and files, need no description.
    let none = Ask {
        missing: Some(Missing::Description),
        limit: 100,
        ..ask()
    };
    let found = bench.find(none).await.unwrap();
    assert!(found.contains("posts/the-list-on-the-fridge  "), "{found}");
    assert!(
        !found.contains("media/") && !found.contains("posts/*"),
        "{found}"
    );
}

#[tokio::test]
async fn a_question_that_cannot_be_answered_says_what_can() {
    let bench = Bench::with("blog").await;
    for (one, code, allowed) in [
        (ask(), "value_refused", "At least one of"),
        (
            Ask {
                text: Some("a"),
                ..ask()
            },
            "value_refused",
            "2 to 200 characters",
        ),
        (
            Ask {
                within: Some("news"),
                ..ask()
            },
            "unknown_kind",
            "posts",
        ),
        (
            Ask {
                text: Some("the"),
                after: Some("9.x"),
                ..ask()
            },
            "value_refused",
            "last line",
        ),
    ] {
        let refused = bench.find(one).await.unwrap_err();
        assert_eq!(refused.code.as_str(), code);
        assert!(refused.text().contains(allowed), "{}", refused.text());
    }
}
