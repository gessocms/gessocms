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

/// The menu, the design, the redirects and what is online. The new drafts of
/// apps are in the list of pages, and that is right.
async fn shown(desk: &Desk) -> Vec<String> {
    let overview = desk.call("get_site", json!({})).await;
    let menu = overview
        .split("\n\n")
        .filter(|part| part.starts_with("menu:"));
    let mut shown: Vec<String> = menu.map(str::to_owned).collect();
    assert_eq!(shown.len(), 1, "{overview}");
    shown.push(desk.call("get_site", json!({ "part": "design" })).await);
    let live = json!({ "status": "live" });
    shown.push(desk.call("find_content", live).await);
    let redirects: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM redirects")
        .fetch_one(&desk.app.pool)
        .await
        .unwrap();
    shown.push(redirects.to_string());
    shown
}

#[tokio::test]
async fn each_person_and_level_may_do_what_the_table_says() {
    // Eighteen connections call from one address, more than one person does.
    let app = App::with(|config| config.rate_limit_burst = 10_000).await;
    let desk = Desk::on(app, "product-launch").await;
    let home = desk.call("read_content", json!({ "at": "/" })).await;
    let before = shown(&desk).await;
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
    assert_eq!(shown(&desk).await, before);
}

/// An app reads and writes the whole site. One of somebody who works on a part
/// of it from now on gets nothing any more, and there is no new one.
#[tokio::test]
async fn an_app_of_somebody_with_a_part_of_the_site_gets_nothing() {
    let app = App::with(|config| config.rate_limit_burst = 10_000).await;
    let places = json!([{ "kind": "folder", "at": "branch" }]);
    let bea = app.with_role("bea", json!(["edit"]), Some(places)).await;
    let all = app.with_role("all", json!(["edit"]), None).await;
    let site = crate::testkit::SITE;
    let key = key_on(&app, site, &bea.id, Level::Suggest).await;
    let reply = app.send(modern(&key, "tools/list", json!({}))).await;
    assert_eq!(reply.status, 401, "{}", reply.text);
    let new = json!({ "name": "Script", "level": "look", "days": 30 });
    bea.post("/connect/keys", new.clone()).await.expect(403);
    all.post("/connect/keys", new).await.expect(201);
    let key = key_on(&app, site, &all.id, Level::Publish).await;
    let names = tool_names(&app, &key).await;
    assert!(names.contains(&"edit_content".to_owned()), "{names:?}");
    assert!(!names.contains(&"publish_change".to_owned()), "{names:?}");
}
