//! `edit_site`: the menu, the look and redirects.

use super::*;
use crate::appearance::{load_in, Appearance};
use crate::suggest::site::{self, Ask, Entry, Lead};

fn entry(label: &str, to: &str, under: Option<&str>) -> Entry {
    Entry {
        label: label.into(),
        to: to.into(),
        under: under.map(str::to_owned),
    }
}

fn lead(from: &str, to: &str) -> Lead {
    Lead {
        from: from.into(),
        to: to.into(),
    }
}

const ASK: Ask<'static> = Ask {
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
            redirects: Some(&leads)
                .filter(|_| !from.is_empty())
                .map(|all| &all[..]),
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

    async fn told(&self, id: &str) -> String {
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
        ("/old-post", "/", "Redirect from"),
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
