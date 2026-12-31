//! `edit_site`: the menu, the look and redirects.

use super::*;
use crate::appearance::{load_in, Appearance};
use crate::suggest::site::{self, Ask, Entry, Lead};

pub(super) fn entry(label: &str, to: &str, under: Option<&str>) -> Entry {
    Entry {
        label: label.into(),
        to: to.into(),
        under: under.map(str::to_owned),
    }
}

pub(super) fn lead(from: &str, to: &str) -> Lead {
    Lead {
        from: from.into(),
        to: to.into(),
    }
}

pub(super) const ASK: Ask<'static> = Ask {
    menu: None,
    design: None,
    redirects: None,
    note: "Another look",
    change: None,
};

impl Bench {
    pub(super) async fn site(&self, ask: Ask<'_>) -> Result<Done, Refusal> {
        let mut tx = gesso_db::begin_immediate(&self.app.pool).await.unwrap();
        let done = refusal(site::edit(&mut tx, &self.site, self.who(), ask).await)?;
        tx.commit().await.unwrap();
        Ok(done)
    }

    async fn look(&self) -> Appearance {
        let mut conn = self.app.pool.acquire().await.unwrap();
        load_in(&mut conn, &self.site).await.unwrap()
    }

    pub(super) async fn design(&self, name: &str) -> Option<String> {
        let all = self.look().await.settings();
        all.into_iter().find(|one| one.name == name).unwrap().value
    }

    pub(super) async fn menu(&self) -> Vec<(String, String, u8)> {
        let look = self.look().await;
        let links = look.links().iter();
        let links = links.map(|link| (link.label.clone(), link.href.clone(), link.depth));
        links.collect()
    }

    /// Suggests another menu and color, and a redirect unless `from` is empty.
    pub(super) async fn new_look(&self, from: &str) -> String {
        let menu = [entry("Start", "/", None)];
        let values = json!({ "color.accent": "#0c6b4d" });
        let leads = [lead(from, "/")];
        let done = self.site(Ask {
            menu: Some(&menu),
            design: values.as_object(),
            redirects: (!from.is_empty()).then_some(&leads[..]),
            ..ASK
        });
        done.await.unwrap().set.id
    }

    pub(super) async fn redirects(&self) -> Vec<String> {
        sqlx::query_scalar("SELECT source FROM redirects ORDER BY source")
            .fetch_all(&self.app.pool)
            .await
            .unwrap()
    }

    async fn redirect_to(&self, from: &str) -> Option<String> {
        let to = gesso_db::redirects::resolve(&self.app.pool, &self.site, from).await;
        to.unwrap()
    }

    pub(super) async fn told(&self, id: &str) -> String {
        let mut conn = self.app.pool.acquire().await.unwrap();
        let state = &self.app.state;
        let read = tell::read(&mut conn, state, &self.site, self.who(), Some(id)).await;
        refusal(read).unwrap().text
    }
}

#[tokio::test]
async fn the_menu_and_the_look_wait_for_a_person() {
    let bench = Bench::with("product-launch").await;
    let (menu, accent) = (bench.menu().await, bench.design("color.accent").await);
    let new = [
        entry("Start", "/", None),
        entry("Shop", "https://shop.example/", None),
        entry("Press", "/press", Some("Start")),
    ];
    let values = json!({ "color.accent": "#0c6b4d", "footer.text": "Made by hand" });
    let done = bench.site(Ask {
        menu: Some(&new),
        design: values.as_object(),
        ..ASK
    });
    let done = done.await.unwrap();
    assert_eq!(done.edits, 3);
    let said = done.text("LINK");
    assert!(
        said.contains(r#""Start" /, "Press" /press (under "Start"), "Shop" https://shop.example/"#),
        "{said}"
    );
    assert!(
        said.contains("[color.accent]") && said.contains("as soon as a person keeps it"),
        "{said}"
    );
    // Nothing leads to /press yet, and that is worth a word.
    assert!(said.contains("/press") && !done.notes.is_empty(), "{said}");
    assert_eq!(bench.menu().await, menu);
    assert_eq!(bench.design("color.accent").await, accent);
    let read = bench.told(&done.set.id).await;
    assert!(read.contains("whole site  waits for a person"), "{read}");
    assert!(read.contains("\"Made by hand\""), "{read}");

    let earlier = bench.app.audit("appearance.update").await.len();
    let Kept::Done(_) = bench.keep(&done.set.id, &BTreeMap::new()).await else {
        panic!("nobody changed anything")
    };
    let links = bench.menu().await;
    let labels: Vec<_> = links
        .iter()
        .map(|(label, _, depth)| (label.as_str(), *depth))
        .collect();
    assert_eq!(labels, [("Start", 0), ("Press", 1), ("Shop", 0)]);
    assert_eq!(
        bench.design("color.accent").await.as_deref(),
        Some("#0c6b4d")
    );
    assert_eq!(
        bench.app.audit("appearance.update").await.len(),
        earlier + 1
    );
    assert_eq!(
        bench.set(&done.set.id).await.state,
        change_sets::State::Kept
    );
    // There is nothing left to publish, and the answer says why.
    let set = bench.set(&done.set.id).await;
    let mut conn = bench.app.pool.acquire().await.unwrap();
    let published = decide::publish(&mut conn, &bench.app.state, bench.who(), &set, None).await;
    let why = refusal(published.map(|_| ())).unwrap_err().text();
    assert!(why.contains("online since a person kept them"), "{why}");
}

/// Colors that nobody chose follow those of the theme. When one change has both,
/// the first must not look like somebody else's change of the second.
#[tokio::test]
async fn every_color_of_a_change_is_kept_and_taken_back() {
    let bench = Bench::with("local-business").await;
    let values = json!({
        "color.accent": "#1d4e89", "color.ink": "#1a2433", "color.paper": "#fdfdfb",
        "color.link": "#1d4e89", "color.line": "#d5dde8", "color.muted": "#5c6675",
        "color.on-accent": "#ffffff", "color.surface": "#eef4fb", "dark.ink": "#e8edf5",
        "dark.surface": "#1b2533",
    });
    let values = values.as_object().unwrap();
    let shown = || async {
        let all = bench.look().await.settings().into_iter();
        let colors = all.filter(|one| one.name.contains("color.") || one.name.contains("dark."));
        let colors = colors.map(|one| (one.name, one.value));
        colors.collect::<BTreeMap<_, _>>()
    };
    let before = shown().await;
    let ask = Ask {
        design: Some(values),
        ..ASK
    };
    let id = bench.site(ask).await.unwrap().set.id;
    bench.keep(&id, &BTreeMap::new()).await;
    let after = shown().await;
    for (name, value) in values {
        assert_eq!(after[name].as_deref(), value.as_str(), "{name}");
    }
    let read = bench.told(&id).await;
    assert!(!read.contains("discarded"), "{read}");
    bench.undo(&id).await;
    assert_eq!(shown().await, before);
}

/// It is two values that need each other, and each is kept and taken back by itself.
#[tokio::test]
async fn the_button_of_the_header_can_be_kept_changed_and_taken_back() {
    let bench = Bench::with("product-launch").await;
    let none = json!({ "header.button.label": null, "header.button.to": null });
    let new = json!({ "header.button.label": "Order", "header.button.to": "/" });
    let words = json!({ "header.button.label": "Order by phone" });
    let other = json!({ "header.button.label": "Call", "header.button.to": "tel:+351222555014" });
    let shown = || async {
        let label = bench.design("header.button.label").await;
        (label, bench.design("header.button.to").await)
    };
    let button = |label: &str, to: &str| (Some(label.to_owned()), Some(to.to_owned()));
    let mut before = shown().await;
    for (values, after) in [
        (&none, (None, None)),
        (&new, button("Order", "/")),
        (&words, button("Order by phone", "/")),
        (&other, button("Call", "tel:+351222555014")),
        (&none, (None, None)),
    ] {
        let ask = || Ask {
            design: values.as_object(),
            ..ASK
        };
        let id = bench.site(ask()).await.unwrap().set.id;
        bench.keep(&id, &BTreeMap::new()).await;
        assert_eq!(shown().await, after, "kept {values}");
        bench.undo(&id).await;
        assert_eq!(shown().await, before, "taken back {values}");
        let id = bench.site(ask()).await.unwrap().set.id;
        bench.keep(&id, &BTreeMap::new()).await;
        before = after;
    }
}

#[tokio::test]
async fn what_somebody_changed_meanwhile_stays() {
    let bench = Bench::with("product-launch").await;
    let values = json!({ "color.accent": "#0c6b4d", "footer.text": "Made by hand" });
    let done = bench.site(Ask {
        design: values.as_object(),
        ..ASK
    });
    let id = done.await.unwrap().set.id;
    // On the screen "Design", as people do.
    let path = format!("/sites/{}/appearance", bench.site);
    let mut doc = bench.owner.get(&path).await.expect(200).json();
    doc["footer"] = json!({ "text": "Mine" });
    bench.owner.put(&path, doc).await.expect(200);
    let read = bench.told(&id).await;
    assert!(read.contains("somebody"), "{read}");
    bench.keep(&id, &BTreeMap::new()).await;
    assert_eq!(bench.design("footer.text").await.as_deref(), Some("Mine"));
    assert_eq!(
        bench.design("color.accent").await.as_deref(),
        Some("#0c6b4d")
    );
}

#[tokio::test]
async fn an_old_address_leads_on() {
    let bench = Bench::with("blog").await;
    let leads = [lead("/old-post", "posts/the-list-on-the-fridge")];
    let done = bench.site(Ask {
        redirects: Some(&leads),
        ..ASK
    });
    let id = done.await.unwrap().set.id;
    assert_eq!(bench.count("redirects").await, 0);
    bench.keep(&id, &BTreeMap::new()).await;
    assert_eq!(bench.count("redirects").await, 1);
    assert_eq!(bench.app.audit("redirect.create").await.len(), 1);
    for (from, to, part) in [
        ("/", "posts/the-list-on-the-fridge", "Redirect from"),
        ("/other", "https://elsewhere.example/", "Redirect from"),
        ("/other", "/nothing-here", "Redirect from"),
    ] {
        let leads = [lead(from, to)];
        let not = bench.site(Ask {
            redirects: Some(&leads),
            ..ASK
        });
        let not = not.await.unwrap_err();
        assert!(not.text().contains(part), "{from}: {}", not.text());
    }
    // A person may have it lead somewhere else, and sees where it led before.
    let leads = [lead("/old-post", "/about")];
    let done = bench.site(Ask {
        redirects: Some(&leads),
        ..ASK
    });
    let said = done.await.unwrap().text("LINK");
    assert!(said.contains("now it leads to /blog/the-list"), "{said}");
    // A change that is taken back leaves nothing.
    let leads = [lead("/another", "/")];
    let done = bench.site(Ask {
        redirects: Some(&leads),
        ..ASK
    });
    let id = done.await.unwrap().set.id;
    bench.take_back(&id).await;
    assert_eq!(bench.count("redirects").await, 1);
}

#[tokio::test]
async fn a_wrong_value_says_what_is_allowed() {
    let bench = Bench::with("product-launch").await;
    let long: Vec<Entry> = (0..41)
        .map(|n| entry(&format!("P{n}"), "/", None))
        .collect();
    let menus: [(&[Entry], &str); 5] = [
        (&[entry("", "/", None)], "at most 60"),
        (
            &[entry("Shop", "javascript:alert(1)", None)],
            "A link is a page",
        ),
        (&[entry("Shop", "posts/none", None)], "posts/none"),
        (&[entry("Shoes", "/", Some("Shop"))], "\"Shop\" above"),
        (&long, "at most 40"),
    ];
    for (menu, part) in menus {
        let not = bench.site(Ask {
            menu: Some(menu),
            ..ASK
        });
        let not = not.await.unwrap_err().text();
        assert!(not.contains(part), "{part}: {not}");
    }
    for (values, code, part) in [
        (
            json!({ "color.accnt": "#000000" }),
            "unknown_field",
            "color.accent",
        ),
        (
            json!({ "color.accent": "red; }" }),
            "value_refused",
            "#0c6b4d",
        ),
        (
            json!({ "color.accent": ["#000000"] }),
            "value_refused",
            "another value",
        ),
        (
            json!({ "footer.text": "a".repeat(301) }),
            "value_refused",
            "300",
        ),
        (json!({}), "value_refused", "at least one"),
    ] {
        let not = bench.site(Ask {
            design: values.as_object(),
            ..ASK
        });
        let not = not.await.unwrap_err();
        assert_eq!(not.code.as_str(), code, "{values}");
        assert!(not.text().contains(part), "{values}: {}", not.text());
    }
    assert_eq!(bench.count("change_sets").await, 0);
    // Pale on white is possible, and the person who decides reads about it.
    let pale = json!({ "color.ink": "#eeeeee" });
    let done = bench.site(Ask {
        design: pale.as_object(),
        ..ASK
    });
    let done = done.await.unwrap();
    assert!(done.notes.iter().any(|note| note.contains("hard to read")));
    let read = bench.told(&done.set.id).await;
    assert!(read.contains("hard to read"), "{read}");
}

#[tokio::test]
async fn a_site_with_approvals_gets_a_request() {
    let bench = Bench::with("product-launch").await;
    let policy = format!("/api/editor/sites/{}/policy", bench.site);
    let on = json!({ "requireApproval": true });
    bench.owner.put(&policy, on).await.expect(200);
    let before = bench.menu().await;
    let menu = [entry("Only this", "/", None)];
    let done = bench.site(Ask {
        menu: Some(&menu),
        ..ASK
    });
    let id = done.await.unwrap().set.id;
    bench.keep(&id, &BTreeMap::new()).await;
    assert_eq!(bench.menu().await, before);
    let row: (String, String, String) =
        sqlx::query_as("SELECT kind, title, message FROM review_requests WHERE status = 'pending'")
            .fetch_one(&bench.app.pool)
            .await
            .unwrap();
    assert_eq!(row.1, "Change the menu");
    assert!(row.2.contains("Another look"), "{}", row.2);
}

/// Everything that happens to a page that goes away, in one change.
#[tokio::test]
async fn the_address_of_a_page_that_goes_to_the_trash_leads_on() {
    let bench = Bench::with("blog").await;
    let made = bench
        .create(New {
            title: "Old prices",
            ..NEW
        })
        .await
        .unwrap();
    bench.keep(&made.set.id, &BTreeMap::new()).await;
    bench.go_live("/old-prices").await;
    bench.go_live("/about").await;
    let old = bench.target("/old-prices").await;
    let leads = [lead("/old-prices", "/about")];
    let ask = |change| Ask {
        redirects: Some(&leads),
        change,
        ..ASK
    };
    // By itself it is refused, and the answer says what comes first.
    let not = bench.site(ask(None)).await.unwrap_err().text();
    assert!(
        not.contains("edit_content") && not.contains("trash"),
        "{not}"
    );
    let trash = json!([{ "at": "/old-prices", "do": "trash" }]);
    let id = bench.edit(trash).await.unwrap().set.id;
    bench.site(ask(Some(&id))).await.unwrap();
    // A person who keeps only the redirect loses nothing of it.
    let site = [bench.site.clone()];
    let none = BTreeMap::new();
    bench
        .keep_some(&bench.user, &id, Which::Only(&site), &none)
        .await
        .unwrap();
    let read = bench.told(&id).await;
    assert!(read.contains("until that is in the trash"), "{read}");
    assert!(!read.contains("since"), "{read}");
    assert_eq!(bench.redirect_to("old-prices").await, None);
    bench.keep(&id, &none).await;
    assert_eq!(
        bench.redirect_to("old-prices").await.as_deref(),
        Some("about")
    );
    // Taken back, the page has its address again.
    bench.undo(&id).await;
    assert_eq!(bench.redirect_to("old-prices").await, None);
    assert_eq!(bench.target("/old-prices").await, old);
    bench.go_live("/old-prices").await;
    // In the trash already.
    let trash = json!([{ "at": "/old-prices", "do": "trash" }]);
    let id = bench.edit(trash).await.unwrap().set.id;
    bench.keep(&id, &none).await;
    let id = bench.site(ask(None)).await.unwrap().set.id;
    bench.keep(&id, &none).await;
    assert_eq!(
        bench.redirect_to("old-prices").await.as_deref(),
        Some("about")
    );
}

#[tokio::test]
async fn an_address_that_a_renamed_page_had_can_lead_elsewhere() {
    let bench = Bench::with("blog").await;
    let made = bench
        .create(New {
            title: "Old prices",
            ..NEW
        })
        .await
        .unwrap();
    bench.keep(&made.set.id, &BTreeMap::new()).await;
    bench.go_live("/old-prices").await;
    bench.go_live("/about").await;
    let slug =
        json!([{ "at": "/old-prices", "do": "set", "name": "slug", "value": "prices-2024" }]);
    let id = bench.edit(slug).await.unwrap().set.id;
    bench.keep(&id, &BTreeMap::new()).await;
    bench.go_live("/prices-2024").await;
    assert_eq!(
        bench.redirect_to("old-prices").await.as_deref(),
        Some("prices-2024")
    );
    let leads = [lead("/old-prices", "/about")];
    let done = bench.site(Ask {
        redirects: Some(&leads),
        ..ASK
    });
    let done = done.await.unwrap();
    let said = done.text("LINK");
    assert!(said.contains("now it leads to /prices-2024"), "{said}");
    bench.keep(&done.set.id, &BTreeMap::new()).await;
    assert_eq!(
        bench.redirect_to("old-prices").await.as_deref(),
        Some("about")
    );
    bench.undo(&done.set.id).await;
    assert_eq!(
        bench.redirect_to("old-prices").await.as_deref(),
        Some("prices-2024")
    );
}

/// Whoever keeps a page for the trash hears first what leads there.
#[tokio::test]
async fn the_trash_names_what_leads_to_the_page() {
    let bench = Bench::with("blog").await;
    let trash = json!([{ "at": "/about", "do": "trash" }]);
    let done = bench.edit(trash).await.unwrap();
    let notes = done.notes.join("\n");
    let one = notes.starts_with("/about: This still leads here: the menu");
    let some = notes.starts_with("/about: These still lead here: the menu");
    assert!(one || some, "{notes}");
    assert!(!notes[7..].contains("/about"), "{notes}");
    let told = bench.told(&done.set.id).await;
    assert!(
        told.contains("lead here: the menu") || told.contains("leads here: the menu"),
        "{told}"
    );
}

#[tokio::test]
async fn dark_mode_is_suggested_by_name_and_waits_for_a_person() {
    let bench = Bench::with("product-launch").await;
    assert_eq!(bench.design("dark").await.as_deref(), Some("off"));
    // What nobody chose is worked out, and says so by being there.
    assert!(bench.design("dark.paper").await.is_some());
    let values = json!({
        "dark": "choice",
        "dark.accent": "#7fd1ae",
        "header.switch": "yes",
        "space.m": "18px",
    });
    let ask = Ask {
        design: values.as_object(),
        ..ASK
    };
    let id = bench.site(ask).await.unwrap().set.id;
    assert_eq!(bench.design("dark").await.as_deref(), Some("off"));
    let told = bench.told(&id).await;
    assert!(
        told.contains("dark.accent") && told.contains("#7fd1ae"),
        "{told}"
    );
    bench.keep(&id, &BTreeMap::new()).await;
    for (name, value) in values.as_object().unwrap() {
        assert_eq!(
            bench.design(name).await.as_deref(),
            value.as_str(),
            "{name}"
        );
    }
    // The color in light mode is the one from before.
    assert_ne!(
        bench.design("color.accent").await.as_deref(),
        Some("#7fd1ae")
    );
    let back = json!({ "dark.accent": null, "header.switch": null, "dark": "device" });
    let ask = Ask {
        design: back.as_object(),
        ..ASK
    };
    let id = bench.site(ask).await.unwrap().set.id;
    bench.keep(&id, &BTreeMap::new()).await;
    assert_ne!(
        bench.design("dark.accent").await.as_deref(),
        Some("#7fd1ae")
    );
    assert_eq!(bench.design("header.switch").await, None);

    for (name, value, says) in [
        ("dark", json!("always"), "off, device"),
        ("dark.accent", json!("url(x)"), "dark.accent"),
        ("dark.nope", json!("#000000"), "dark.nope"),
        ("header.switch", json!("maybe"), "yes"),
    ] {
        let ask = json!({ name: value });
        let ask = Ask {
            design: ask.as_object(),
            ..ASK
        };
        let no = bench.site(ask).await.unwrap_err().text();
        assert!(no.contains(says), "{name}: {no}");
    }
    // Hard to read in the dark alone is said, too.
    let pale = json!({ "dark.ink": "#222222", "dark.paper": "#1a1a1a" });
    let ask = Ask {
        design: pale.as_object(),
        ..ASK
    };
    let done = bench.site(ask).await.unwrap();
    assert!(
        done.text("LINK").contains("hard to read in dark mode"),
        "{}",
        done.text("LINK")
    );
}

#[tokio::test]
async fn whoever_may_not_change_the_design_gets_no_dark_mode_suggested() {
    let mut bench = Bench::with("product-launch").await;
    bench.user = bench.colleague("Cleo", Role::Editor).await;
    let values = json!({ "dark": "device" });
    let ask = Ask {
        design: values.as_object(),
        ..ASK
    };
    let no = bench.site(ask).await.unwrap_err();
    assert_eq!(
        no.code,
        crate::suggest::refusal::Code::NeedsDesign,
        "{}",
        no.text()
    );
}
