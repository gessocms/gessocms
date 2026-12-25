//! Who may do what through an app: every role, the switch "May change the
//! design", and every level, against every tool as it is offered.

use super::working::Desk;
use super::*;

const PEOPLE: [(&str, bool); 6] = [
    ("owner", true),
    ("editor", true),
    ("editor", false),
    ("contributor", false),
    ("reviewer", false),
    ("viewer", false),
];

const LOOK: [&str; 4] = ["get_site", "find_content", "read_content", "read_change"];
const SUGGEST: [&str; 5] = [
    "create_content",
    "edit_content",
    "edit_site",
    "add_media",
    "undo_change",
];

/// Suggestions that a level alone does not allow, and the answer to each of
/// [`PEOPLE`] with a connection that may suggest: "" for yes.
fn cases(at: &str) -> Vec<(&'static str, Value, [&'static str; 6])> {
    const P: &str = "needs_person";
    const D: &str = "needs_design";
    let edit = |what: Value| json!({ "edits": [what], "note": "Try it" });
    let site = |key: &str, value: Value| json!({ key: value, "note": "Try it" });
    let menu = json!([{ "label": "Home", "to": "/" }]);
    let redirects = json!([{ "from": "/old", "to": "/" }]);
    let page = json!({ "kind": "page", "title": "New page" });
    let file = json!({ "name": "a.png", "alt": "", "url": "https://pictures.example/a.png" });
    let words = json!({ "at": at, "do": "set", "value": "Other words" });
    let style = json!({ "at": at, "do": "set", "name": "style.color", "value": "#112233" });
    vec![
        ("edit_content", edit(words), ["", "", "", "", P, P]),
        ("edit_content", edit(style), ["", "", D, D, P, P]),
        ("create_content", page, ["", "", "", "", P, P]),
        ("add_media", file, ["", "", "", "", P, P]),
        ("edit_site", site("menu", menu), ["", "", "", P, P, P]),
        (
            "edit_site",
            site("design", json!({ "color.accent": "#112233" })),
            ["", "", D, D, P, P],
        ),
        (
            "edit_site",
            site("redirects", redirects),
            ["", "", "", P, P, P],
        ),
    ]
}

#[tokio::test]
async fn each_person_and_level_may_do_what_the_table_says() {
    // Eighteen connections call from one address, more than one person does.
    let app = App::with(|config| config.rate_limit_burst = 10_000).await;
    let desk = Desk::on(app, "product-launch").await;
    let home = desk.call("read_content", json!({ "at": "/" })).await;
    let site = desk.call("get_site", json!({})).await;
    let at = format!("/#{}", crate::suggest::tests::find(&home, "h1 "));
    let mut refusals = 0;
    for (who, (role, design)) in PEOPLE.into_iter().enumerate() {
        let person = desk.app.person(&format!("P{who}"), role).await;
        sqlx::query("UPDATE users SET may_design = ? WHERE id = ?")
            .bind(design && role == "editor")
            .bind(&person.id)
            .execute(&desk.app.pool)
            .await
            .unwrap();
        for level in Level::ALL {
            let key = key_on(&desk.app, &desk.site, &person.id, level).await;
            let writes = matches!(role, "owner" | "editor" | "contributor");
            let publishes = matches!(role, "owner" | "editor");
            let mut may = LOOK.to_vec();
            if writes && level >= Level::Suggest {
                may.extend(SUGGEST);
            }
            if publishes && level == Level::Publish {
                may.push("publish_change");
            }
            assert_eq!(tool_names(&desk.app, &key).await, may, "{role} {level:?}");

            for (tool, arguments, answers) in cases(&at) {
                let expected = match level {
                    Level::Look => "needs_person",
                    _ => answers[who],
                };
                let (refused, text) =
                    said(use_tool(&desk.app, &key, tool, arguments.clone()).await);
                let code = text.split_once(": ").map_or("", |(code, _)| code);
                let code = if refused { code } else { "" };
                assert_eq!(
                    code, expected,
                    "{role} {design} {level:?} {tool} {arguments}: {text}"
                );
                refusals += usize::from(refused);
            }
            let publish = json!({ "change": "ch_none" });
            let (_, text) = said(use_tool(&desk.app, &key, "publish_change", publish).await);
            // Somebody who may publish hears that there is no such change.
            let known = may.contains(&"publish_change");
            assert_eq!(
                text.starts_with("ref_not_found: "),
                known,
                "{role} {level:?}: {text}"
            );
            assert_eq!(
                text.starts_with("needs_person: "),
                !known,
                "{role} {level:?}: {text}"
            );
        }
    }
    // Whatever was asked, visitors have the site that they had.
    assert!(refusals > 50, "{refusals}");
    assert_eq!(desk.call("read_content", json!({ "at": "/" })).await, home);
    assert_eq!(desk.call("get_site", json!({})).await, site);
}
