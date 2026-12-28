//! What becomes of a change.

use super::*;
use crate::suggest::refusal::Code;
use gesso_core::changes::Node;
use gesso_db::change_sets::State;

const ASK: BTreeMap<String, Overlaps> = BTreeMap::new();

fn price_edit(home: &str, value: &str) -> Value {
    json!([{ "at": format!("/#{}", find(home, "\"$8\"")), "do": "set", "value": value }])
}

fn blocks() -> Vec<Value> {
    json!([
        { "kind": "heading", "level": 1, "text": "What it costs" },
        { "kind": "text", "text": "One price, **no surprises**." },
        { "section": "prices" },
    ])
    .as_array()
    .unwrap()
    .clone()
}

async fn trashed(bench: &Bench, target: &Target) -> bool {
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let info = gesso_db::targets::info_in(&mut conn, target).await;
    info.unwrap().unwrap().deleted
}

#[tokio::test]
async fn a_new_page_is_a_draft_that_the_same_change_goes_on_writing() {
    let bench = Bench::with("product-launch").await;
    let blocks = blocks();
    let new = New {
        blocks: Some(&blocks),
        description: Some("What Casa Lume costs."),
        ..NEW
    };
    let made = bench.create(new).await.unwrap();
    let doc = &made.docs[0];
    assert_eq!((doc.address.as_str(), doc.own), ("/pricing", true));
    let read = bench.read("/pricing").await;
    assert!(
        read.contains("Draft, made by Claude, not read yet"),
        "{read}"
    );
    assert!(read.contains("description: \"What Casa Lume costs.\""));
    assert!(read.contains("h1 \"What it costs\""));
    assert!(read.contains("text | One price, **no surprises**."));
    let page = bench.doc(&doc.target).await.node();
    assert_eq!(page.children.len(), 2, "words, and the section after them");

    // Straight into the draft: nobody has read it.
    let at = format!("/pricing#{}", find(&read, "h1 "));
    let edits = json!([
        { "at": at, "do": "set", "value": "Prices" },
        { "at": "/pricing", "do": "set", "name": "title", "value": "Prices" },
        { "at": "/pricing", "do": "set", "name": "slug", "value": "prices" },
    ]);
    let id = made.set.id.clone();
    let done = bench.edit_in(Some(&id), edits, Map::new()).await.unwrap();
    assert!(done.docs[0].own);
    assert_eq!(done.docs[0].address, "/prices");
    assert!(bench.read("/prices").await.contains("page \"Prices\""));
    assert_eq!(bench.count("changes WHERE set_id IS NOT NULL").await, 0);

    // Once a person has touched it, it is theirs, and edits are suggested.
    let ben = bench.colleague("Ben", Role::Editor).await;
    let heading = bench.block(&doc.target, &find(&read, "h1 ")).await;
    let set = Op::Set {
        id: heading,
        prop: "text".into(),
        value: json!("Our prices"),
    };
    bench.person_writes(&ben, &doc.target, vec![set]).await;
    let at = format!("/prices#{}", find(&read, "text |"));
    let edit = json!([{ "at": at, "do": "set", "value": "One price." }]);
    let done = bench.edit_in(Some(&id), edit, Map::new()).await.unwrap();
    assert!(!done.docs[0].own);
    assert!(bench.read("/prices").await.contains("**no surprises**"));
}

#[tokio::test]
async fn a_bare_new_page_has_its_title_and_an_entry_its_fields() {
    let bench = Bench::with("journal").await;
    let made = bench.create(NEW).await.unwrap();
    assert!(bench.read("/pricing").await.contains("h1 \"Pricing\""));
    // The address is free, or it gets a number.
    let again = bench.create(NEW).await.unwrap();
    assert_eq!(again.docs[0].address, "/pricing-2");
    assert_ne!(again.set.id, made.set.id);
    let fields = json!({ "summary": "Short.", "body": "One\n\n> Two" });
    let new = New {
        kind: "posts",
        title: "Late peas",
        fields: fields.as_object(),
        change: Some(&made.set.id),
        ..NEW
    };
    let post = bench.create(new).await.unwrap();
    assert_eq!(post.docs[0].address, "posts/late-peas");
    let read = bench.read("posts/late-peas").await;
    assert!(read.contains("[title] text \"Late peas\""), "{read}");
    assert!(read.contains("| > Two"), "{read}");

    let typo = json!({ "sumary": "x" });
    let refused = [
        (
            New {
                kind: "recipes",
                ..NEW
            },
            Code::UnknownKind,
            "page, or one of posts",
        ),
        (New { title: " ", ..NEW }, Code::ValueRefused, "1 to 120"),
        (
            New {
                slug: Some("about"),
                ..NEW
            },
            Code::ValueRefused,
            "already the address",
        ),
        (
            New {
                slug: Some("media"),
                ..NEW
            },
            Code::ValueRefused,
            "Choose another",
        ),
        (
            New {
                fields: fields.as_object(),
                ..NEW
            },
            Code::UnknownField,
            "A page takes",
        ),
        (
            New {
                kind: "posts",
                fields: typo.as_object(),
                ..NEW
            },
            Code::UnknownField,
            "title, topic, summary, body",
        ),
    ];
    let pages = bench.count("pages").await;
    for (new, code, says) in refused {
        let refusal = bench.create(new).await.unwrap_err();
        assert_eq!(refusal.code, code, "{}", refusal.text());
        assert!(refusal.text().contains(says), "{}", refusal.text());
    }
    assert_eq!(bench.count("pages").await, pages);
}

#[tokio::test]
async fn taking_back_removes_what_nobody_touched() {
    let bench = Bench::with("product-launch").await;
    let home = bench.read("/").await;
    let before = bench.doc(&bench.target("/").await).await;
    let made = bench.create(NEW).await.unwrap();
    let id = made.set.id.clone();
    let second = New {
        title: "Jobs",
        change: Some(&id),
        ..NEW
    };
    let second = bench.create(second).await.unwrap();
    bench
        .edit_in(Some(&id), price_edit(&home, "$9"), Map::new())
        .await
        .unwrap();
    let ben = bench.colleague("Ben", Role::Editor).await;
    let jobs = second.docs[0].target.clone();
    let heading = bench.doc(&jobs).await.node().children[0].children[0]
        .id
        .clone();
    let set = Op::Set {
        id: heading,
        prop: "text".into(),
        value: json!("Work with us"),
    };
    bench.person_writes(&ben, &jobs, vec![set]).await;

    assert_eq!(bench.take_back(&id).await, 1);
    assert!(trashed(&bench, &made.docs[0].target).await);
    assert!(!trashed(&bench, &jobs).await, "Ben has written in it");
    assert!(!bench.read("/jobs").await.contains("made by Claude"));
    assert_eq!(bench.doc(&bench.target("/").await).await, before);
    assert_eq!(bench.set(&id).await.state, State::Discarded);
    let again = bench
        .edit_in(Some(&id), price_edit(&home, "$9"), Map::new())
        .await;
    let again = again.unwrap_err().text();
    assert!(
        again.contains("is discarded") && again.contains("start a new one"),
        "{again}"
    );
}

#[tokio::test]
async fn time_runs_out_for_a_change_that_nobody_decides() {
    let bench = Bench::with("product-launch").await;
    let home = bench.read("/").await;
    let made = bench.create(NEW).await.unwrap();
    let id = made.set.id.clone();
    bench
        .edit_in(Some(&id), price_edit(&home, "$9"), Map::new())
        .await
        .unwrap();
    assert!(
        decide::expire(&bench.app.state).await.unwrap(),
        "one is there"
    );
    assert_eq!(bench.set(&id).await.state, State::Open);
    sqlx::query("UPDATE change_sets SET expires_at = 1")
        .execute(&bench.app.pool)
        .await
        .unwrap();
    // Nobody can go on with it from that moment, whether it was cleared or not.
    assert_eq!(bench.set(&id).await.state, State::Expired);
    let late = bench
        .edit_in(Some(&id), price_edit(&home, "$10"), Map::new())
        .await;
    assert!(late.unwrap_err().text().contains("is expired"));
    decide::expire(&bench.app.state).await.unwrap();
    assert!(trashed(&bench, &made.docs[0].target).await);
    assert_eq!(bench.count("changes WHERE status = 'proposed'").await, 0);
    assert_eq!(bench.set(&id).await.state, State::Expired);
    // Much later nobody asks about it any more.
    sqlx::query("UPDATE change_sets SET created_at = 1, updated_at = 1")
        .execute(&bench.app.pool)
        .await
        .unwrap();
    assert!(
        !decide::expire(&bench.app.state).await.unwrap(),
        "none is left"
    );
    assert_eq!(bench.count("change_sets").await, 0);
}

#[tokio::test]
async fn an_app_publishes_only_what_was_kept_and_nothing_of_anybody_else() {
    let bench = Bench::with("product-launch").await;
    let home = bench.read("/").await;
    let target = bench.target("/").await;
    // What the starter brought is online first.
    sqlx::query("UPDATE pages SET published_at = NULL")
        .execute(&bench.app.pool)
        .await
        .unwrap();
    let done = bench.edit(price_edit(&home, "$9")).await.unwrap();
    let id = done.set.id;
    let early = bench.publish(&id).await.unwrap_err();
    assert_eq!(early.code, Code::NeedsPerson);
    assert!(
        early.text().contains("No person has kept"),
        "{}",
        early.text()
    );
    assert!(matches!(bench.keep(&id, &ASK).await, Kept::Done(_)));

    let ben = bench.colleague("Ben", Role::Editor).await;
    let heading = bench.block(&target, &find(&home, "h1 ")).await;
    let write = |text: &str| Op::Set {
        id: heading.clone(),
        prop: "text".into(),
        value: json!(text),
    };
    bench
        .person_writes(&ben, &target, vec![write("Not finished")])
        .await;
    let mixed = bench.publish(&id).await.unwrap_err();
    assert_eq!(mixed.code, Code::NeedsPerson);
    let text = mixed.text();
    assert!(
        text.contains("/ also holds") && text.contains("Ben"),
        "{text}"
    );
    assert_eq!(
        bench
            .count("pages WHERE published_at IS NOT NULL AND slug = ''")
            .await,
        0
    );
}

#[tokio::test]
async fn a_person_decides_about_the_first_day_of_a_page_and_not_the_app() {
    let bench = Bench::with("product-launch").await;
    let made = bench.create(NEW).await.unwrap();
    let id = made.set.id.clone();
    bench.keep(&id, &ASK).await;
    assert!(!bench.read("/pricing").await.contains("not read yet"));
    // Neither now nor on a day that the app chooses.
    for due in [None, Some(gesso_db::now_ms() + 3_600_000)] {
        let first = bench.publish_at(&id, due).await.unwrap_err();
        assert_eq!(first.code, Code::NeedsPerson);
        let text = first.text();
        assert!(text.contains("Visitors do not see /pricing yet"), "{text}");
    }
    assert!(!bench.read("/pricing").await.contains("  Live"));
    assert_eq!(bench.count("schedules").await, 0);
    bench.go_live("/pricing").await;

    // What somebody keeps of it after that, the app may publish.
    let page = bench.read("/pricing").await;
    let title = format!("/pricing#{}", find(&page, "h1 "));
    let edit = json!([{ "at": title, "do": "set", "value": "Our fees from May" }]);
    let id = bench.edit(edit).await.unwrap().set.id;
    assert!(matches!(bench.keep(&id, &ASK).await, Kept::Done(_)));
    let done = bench.publish(&id).await.unwrap();
    assert_eq!(done.docs, [("/pricing".to_owned(), "Pricing".to_owned())]);
    assert!(bench.read("/pricing").await.contains("  Live  "));
    assert_eq!(bench.set(&id).await.state, State::Published);
    let again = bench.publish(&id).await.unwrap_err().text();
    assert!(again.contains("is published"), "{again}");
}

#[tokio::test]
async fn an_app_has_its_own_changes_and_not_too_many() {
    let mut bench = Bench::with("product-launch").await;
    let home = bench.read("/").await;
    let edit = price_edit(&home, "$9");
    let first = bench.edit(edit.clone()).await.unwrap().set.id;
    for _ in 1..change_sets::MAX_OPEN {
        bench.edit(edit.clone()).await.unwrap();
    }
    let full = bench.edit(edit.clone()).await.unwrap_err();
    assert_eq!(full.code, Code::SlowDown);
    // Adding to one of them is no new one.
    bench
        .edit_in(Some(&first), edit.clone(), Map::new())
        .await
        .unwrap();
    let user = bench.user.0.user_id.clone();
    bench.key = bench.connect(&user).await;
    let other = bench.edit_in(Some(&first), edit, Map::new()).await;
    assert_eq!(other.unwrap_err().code, Code::RefNotFound);
}

/// Numbers that look random and are the same in every run.
struct Dice(u64);

impl Dice {
    fn to(&mut self, most: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        ((self.0 >> 33) as usize) % most.max(1)
    }
}

fn texts(node: &Node, out: &mut Vec<(String, String)>) {
    if let Some(text) = node.props.get("text").and_then(Value::as_str) {
        out.push((node.id.clone(), text.to_owned()));
    }
    node.children.iter().for_each(|child| texts(child, out));
}

/// People write, move and delete between a suggestion and the moment it is
/// kept. Whatever they wrote is still there afterwards.
#[tokio::test]
async fn no_word_of_a_person_is_lost_by_keeping_a_suggestion() {
    let bench = Bench::with("product-launch").await;
    let ben = bench.colleague("Ben", Role::Editor).await;
    let target = bench.target("/").await;
    let mut dice = Dice(20_261_225);
    let mut asked = 0;
    for round in 0..40 {
        let page = bench.doc(&target).await.node();
        let refs = Refs::of(&page);
        let mut all = Vec::new();
        texts(&page, &mut all);
        let mut edits = Vec::new();
        for n in 0..4 {
            let (id, _) = &all[dice.to(all.len())];
            let at = format!("/#{}", refs.short(id));
            edits.push(match dice.to(4) {
                0 if n == 0 => json!({ "at": at, "do": "repeat", "texts": [format!("copy {round}")] }),
                1 => json!({ "at": at, "do": "insert", "blocks": [{ "kind": "text", "text": format!("new {round}.{n}") }] }),
                _ => json!({ "at": at, "do": "set", "value": format!("app {round}.{n}") }),
            });
        }
        let Ok(done) = bench.edit(json!(edits)).await else {
            panic!("{edits:?}")
        };
        let mut human = BTreeMap::new();
        for n in 0..3 {
            let page = bench.doc(&target).await.node();
            let mut all = Vec::new();
            texts(&page, &mut all);
            let (id, _) = all[dice.to(all.len())].clone();
            let op = if dice.to(6) == 0 && !human.contains_key(&id) {
                Op::Remove { id }
            } else {
                let said = format!("Ben {round}.{n}");
                human.insert(id.clone(), said.clone());
                Op::Set {
                    id,
                    prop: "text".into(),
                    value: json!(said),
                }
            };
            if let Op::Remove { id } = &op {
                human.remove(id);
            }
            bench.person_writes(&ben, &target, vec![op]).await;
        }
        if let Kept::Ask(theirs) = bench.keep(&done.set.id, &ASK).await {
            asked += 1;
            assert_eq!(theirs.len(), 1);
            let clash = theirs[0].clash.as_ref().unwrap();
            assert_eq!(clash.by.as_deref(), Some("Ben"));
            assert_eq!(bench.set(&done.set.id).await.state, State::Open);
            let leave = [(target.id.clone(), Overlaps::Leave)].into();
            assert!(matches!(
                bench.keep(&done.set.id, &leave).await,
                Kept::Done(_)
            ));
        }
        let mut now = Vec::new();
        texts(&bench.doc(&target).await.node(), &mut now);
        for (id, said) in human {
            let there = now.iter().find(|(other, _)| *other == id);
            assert_eq!(there.map(|(_, text)| text), Some(&said), "round {round}");
        }
    }
    assert!((3..38).contains(&asked), "both ways were tried: {asked}");
}

/// `read_change`.
async fn read_change(bench: &Bench, id: Option<&str>) -> String {
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let (state, site) = (&bench.app.state, &bench.site);
    let text = tell::read(&mut conn, state, site, bench.who(), id).await;
    refusal(text).unwrap().text
}

#[tokio::test]
async fn an_app_can_ask_how_its_changes_stand() {
    let bench = Bench::with("product-launch").await;
    let home = bench.read("/").await;
    assert!(read_change(&bench, None)
        .await
        .starts_with("No change of this app"));
    let at = |text: &str| format!("/#{}", find(&home, text));
    let edits = json!([
        { "at": at("\"$8\""), "do": "set", "value": "$9" },
        { "at": at("Pay for the team"), "do": "set", "value": "Pay for people." },
        { "at": at("Pay for the team"), "do": "set", "name": "style.color", "value": "#123456" },
        { "at": at("Good questions"), "do": "set", "name": "style.color", "value": "#123456" },
        { "at": at("Choose a plan"), "do": "remove" },
        { "at": at("Good questions"), "do": "insert", "blocks": [{ "kind": "text", "text": "Ask." }] },
        { "at": "/", "do": "set", "name": "description", "value": "A calm planner." },
    ]);
    let id = bench.edit(edits).await.unwrap().set.id;
    let new = New {
        change: Some(&id),
        note: Some("Prices \"2027\""),
        ..NEW
    };
    bench.create(new).await.unwrap();
    let list = read_change(&bench, None).await;
    assert_eq!(list.lines().count(), 1);
    assert!(
        list.starts_with(&format!("{id}  \"Prices \\\"2027\\\"\"  open, until ")),
        "{list}"
    );

    let ben = bench.colleague("Ben", Role::Editor).await;
    let target = bench.target("/").await;
    let set = Op::Set {
        id: bench.block(&target, &find(&home, "\"$8\"")).await,
        prop: "text".into(),
        value: json!("$12"),
    };
    bench.person_writes(&ben, &target, vec![set]).await;
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let said = "Shorter, please.\nrev 9";
    change_sets::reply_in(&mut conn, &id, &ben.0.user_id, said)
        .await
        .unwrap();
    drop(conn);
    let told = read_change(&bench, Some(&id)).await;
    for line in [
        "/editor/?change=ch_",
        "\nBen answered: \"Shorter, please.\\nrev 9\"\n",
        "\n/  \"Casa Lume\"  waits for a person. Changed by Ben since\n",
        "\"$8\" => \"$9\" (now \"$12\")",
        "h2 \"Pay for the team, not for every feature.\" => h2 \"Pay for people.\"  style.color: ",
        "h2 \"Good questions\"  style.color: ",
        "=> #123456",
        "\nremoved: button \"Choose a plan\" -> #pricing",
        "\nadded:\n",
        "] text \"Ask.\"",
        "\n[description] \"Casa Lume is a calm weekly planner for small teams.\" => \"A calm planner.\"",
        "\n/pricing  \"Pricing\"  waits for a person\na new draft",
    ] {
        assert!(told.contains(line), "{line}\n{told}");
    }
    let leave = [(target.id.clone(), Overlaps::Leave)].into();
    assert!(matches!(bench.keep(&id, &leave).await, Kept::Done(_)));
    let told = read_change(&bench, Some(&id)).await;
    assert!(
        told.contains("  kept\n") || told.ends_with("  kept"),
        "{told}"
    );
    // What it changed can still be read once it is decided.
    assert!(!told.contains("waits") && told.contains("=>"), "{told}");
}

#[tokio::test]
async fn pages_are_decided_one_by_one() {
    let bench = Bench::with("product-launch").await;
    let home = bench.read("/").await;
    let made = bench.create(NEW).await.unwrap();
    assert_eq!(made.edits, 1);
    let id = made.set.id.clone();
    let other = New {
        title: "Jobs",
        change: Some(&id),
        ..NEW
    };
    let jobs = bench.create(other).await.unwrap().docs.remove(0).target;
    bench
        .edit_in(Some(&id), price_edit(&home, "$9"), Map::new())
        .await
        .unwrap();
    let front = bench.target("/").await;
    let only = [front.id.clone(), jobs.id.clone()];
    let kept = bench
        .keep_some(&bench.user, &id, Which::Only(&only), &ASK)
        .await;
    assert!(matches!(kept, Ok(Kept::Done(_))));
    assert!(bench.read("/").await.contains("\"$9\""));
    assert!(!bench.read("/jobs").await.contains("not read yet"));
    assert!(bench.read("/pricing").await.contains("not read yet"));
    assert_eq!(bench.set(&id).await.state, State::Open);
    // The rest is discarded, and what was kept stays.
    assert_eq!(bench.take_back(&id).await, 1);
    assert_eq!(bench.set(&id).await.state, State::PartlyKept);
    assert!(bench.read("/").await.contains("\"$9\""));
    assert!(!trashed(&bench, &jobs).await);
}

#[tokio::test]
async fn what_was_kept_can_go_online_later() {
    let bench = Bench::with("product-launch").await;
    bench.go_live("/").await;
    let home = bench.read("/").await;
    let id = bench.edit(price_edit(&home, "$9")).await.unwrap().set.id;
    assert!(matches!(bench.keep(&id, &ASK).await, Kept::Done(_)));
    let due = gesso_db::now_ms() + 86_400_000;
    let planned = bench.publish_at(&id, Some(due)).await.unwrap();
    assert_eq!(planned.due, Some(due));
    assert_eq!(bench.count("schedules WHERE status = 'pending'").await, 1);
    assert_eq!(bench.set(&id).await.state, State::Kept);
}

/// What a person may do is asked at every call, whatever the connection was
/// made with.
#[tokio::test]
async fn an_app_can_do_what_its_person_can() {
    let mut bench = Bench::with("product-launch").await;
    let home = bench.read("/").await;
    // A new price each time: one that is there already is no suggestion.
    for (name, role, may, price) in [
        ("Olive", Role::Owner, true, "$9"),
        ("Ed", Role::Editor, true, "$10"),
        ("Con", Role::Contributor, true, "$11"),
        ("Rob", Role::Reviewer, false, "$12"),
        ("Vic", Role::Viewer, false, "$12"),
    ] {
        bench.user = bench.colleague(name, role).await;
        let user = bench.user.0.user_id.clone();
        bench.key = bench.connect(&user).await;
        let title = format!("Of {name}");
        let new = New {
            title: &title,
            ..NEW
        };
        let page = bench.create(new).await;
        let edit = bench.edit(price_edit(&home, price)).await;
        match may {
            true => {
                page.unwrap();
                let id = edit.unwrap().set.id;
                assert!(matches!(bench.keep(&id, &ASK).await, Kept::Done(_)));
                if role == Role::Contributor {
                    let not = bench.publish(&id).await.unwrap_err();
                    assert_eq!(not.code, Code::NeedsPerson, "{name}");
                    assert!(not.text().contains("may not publish"));
                }
            }
            false => {
                assert_eq!(page.unwrap_err().code, Code::NeedsPerson, "{name}");
                assert_eq!(edit.unwrap_err().code, Code::NeedsPerson, "{name}");
            }
        }
    }
}

/// Keeping is a decision of that person, with what that person may do.
#[tokio::test]
async fn nobody_keeps_what_they_may_not_do_themselves() {
    let bench = Bench::with("product-launch").await;
    let home = bench.read("/").await;
    let at = |text: &str| format!("/#{}", find(&home, text));
    let edits = json!([
        { "at": at("\"$8\""), "do": "set", "value": "$9" },
        { "at": at("\"$8\""), "do": "set", "name": "style.color", "value": "#123456" },
    ]);
    let id = bench.edit(edits).await.unwrap().set.id;
    let before = bench.doc(&bench.target("/").await).await;
    for (name, role) in [("Cleo", Role::Editor), ("Vic", Role::Viewer)] {
        let user = bench.colleague(name, role).await;
        let kept = bench.keep_as(&user, &id, &ASK).await;
        assert_eq!(kept.unwrap_err(), StatusCode::FORBIDDEN, "{name}");
    }
    assert_eq!(bench.doc(&bench.target("/").await).await, before);
    assert_eq!(bench.set(&id).await.state, State::Open);
}

/// What an example says, and what the AI did not know, is not the text of the
/// person who agreed to the change.
#[tokio::test]
async fn an_app_puts_no_example_and_no_open_place_online() {
    let bench = Bench::with("blog").await;
    let sections = json!([
        { "section": "opening" },
        { "section": "prices" },
    ]);
    let new = New {
        title: "Offers",
        blocks: Some(sections.as_array().unwrap()),
        ..NEW
    };
    let id = bench.create(new).await.unwrap().set.id;
    let read = read_change(&bench, Some(&id)).await;
    assert!(
        read.contains("3 prices are still from an example"),
        "{read}"
    );
    assert!(read.contains("$20"), "{read}");
    bench.keep(&id, &BTreeMap::new()).await;
    let why = bench.publish(&id).await.unwrap_err();
    assert!(why.text().starts_with("needs_person: "), "{}", why.text());
    assert!(
        why.text().contains("still from an example"),
        "{}",
        why.text()
    );

    // A place that the AI left open, in a page that is online.
    bench.go_live("/about").await;
    let about = bench.read("/about").await;
    let at = format!("/about#{}", find(&about, "h1"));
    let set = |text: &str| json!([{ "at": at, "do": "set", "value": text }]);
    let id = bench
        .edit(set("We open at [opening time]"))
        .await
        .unwrap()
        .set
        .id;
    let read = read_change(&bench, Some(&id)).await;
    assert!(
        read.contains("[opening time] is still to be filled in"),
        "{read}"
    );
    bench.keep(&id, &BTreeMap::new()).await;
    let why = bench.publish(&id).await.unwrap_err();
    assert!(why.text().contains("[opening time]"), "{}", why.text());
    // A person who publishes the page is told too, with the block.
    let target = bench.target("/about").await;
    let checks = format!("/api/editor/pages/{}/checks", target.id);
    let checks = bench.owner.get(&checks).await.expect(200).json();
    let mut found = checks["findings"].as_array().unwrap().iter();
    let found = found.find(|found| found["code"] == "open_place").unwrap();
    let block = find(&about, "h1");
    assert_eq!(found["nodes"], json!([bench.block(&target, &block).await]));
    assert_eq!(checks["atOnce"], false);
    let id = bench.edit(set("We open at nine")).await.unwrap().set.id;
    bench.keep(&id, &BTreeMap::new()).await;
    let read = read_change(&bench, Some(&id)).await;
    assert!(!read.contains("filled in"), "{read}");
}
