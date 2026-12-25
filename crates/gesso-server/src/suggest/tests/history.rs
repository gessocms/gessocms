//! Suggestions beside the other ways to change a draft: the version of each
//! hour, single blocks that come back, and page templates.

use super::*;
use gesso_db::{pending, versions};

const HOUR: i64 = 3_600_000;

struct Desk {
    bench: Bench,
    target: Target,
    /// Two blocks with a text, by their full ids.
    price: String,
    note: String,
    carla: Person,
}

impl Desk {
    /// The page is online, and Carla has written in it since.
    async fn new() -> Self {
        let bench = Bench::with("product-launch").await;
        bench.go_live("/").await;
        let (target, home) = (bench.target("/").await, bench.read("/").await);
        let price = bench.block(&target, &find(&home, "\"$8\"")).await;
        let note = find(&home, "Pay for the team");
        let note = bench.block(&target, &note).await;
        let carla = bench.app.person("Carla", "editor").await;
        Self {
            bench,
            target,
            price,
            note,
            carla,
        }
    }

    async fn says(&self, who: &str, id: &str, text: &str) {
        let user = as_user(who, "", Role::Owner, true);
        let set = Op::Set {
            id: id.to_owned(),
            prop: "text".into(),
            value: json!(text),
        };
        self.bench
            .person_writes(&user, &self.target, vec![set])
            .await;
    }

    async fn removes(&self, id: &str) {
        let user = as_user(&self.carla.id, "Carla", Role::Owner, true);
        let gone = Op::Remove { id: id.to_owned() };
        self.bench
            .person_writes(&user, &self.target, vec![gone])
            .await;
    }

    async fn suggests(&self, id: &str, text: &str) -> String {
        let refs = Refs::of(&self.bench.doc(&self.target).await.node());
        let at = format!("/#{}", refs.short(id));
        let edit = json!([{ "at": at, "do": "set", "value": text }]);
        self.bench.edit(edit).await.unwrap().set.id
    }

    async fn text(&self, id: &str) -> Option<String> {
        fn look(node: &gesso_core::changes::Node, id: &str) -> Option<String> {
            if node.id == id {
                return node.props["text"].as_str().map(str::to_owned);
            }
            node.children.iter().find_map(|child| look(child, id))
        }
        look(&self.bench.doc(&self.target).await.node(), id)
    }

    /// Everything so far happened two hours ago.
    async fn later(&self) {
        for sql in [
            "UPDATE pages SET updated_at = updated_at - ?1, published_at = published_at - ?1 WHERE id = ?2",
            "UPDATE edits SET at = at - ?1 WHERE target_id = ?2",
            "UPDATE versions SET created_at = created_at - ?1, live_at = live_at - ?1, until = until - ?1 WHERE target_id = ?2",
        ] {
            let done = sqlx::query(sql).bind(2 * HOUR).bind(&self.target.id);
            done.execute(&self.bench.app.pool).await.unwrap();
        }
    }

    async fn authors(&self) -> Vec<String> {
        let mut conn = self.bench.app.pool.acquire().await.unwrap();
        let all = pending::authors_in(&mut conn, &self.target).await.unwrap();
        let mut all: Vec<_> = all.into_iter().map(|who| who.user_id).collect();
        all.sort();
        all
    }

    async fn versions(&self) -> Vec<(String, String, Option<String>)> {
        let all = versions::list(&self.bench.app.pool, &self.bench.site, &self.target, 50).await;
        let of = |v: gesso_core::content::VersionSummary| {
            let kind = serde_json::to_value(v.kind).unwrap();
            (v.id, kind.as_str().unwrap().to_owned(), v.author_id)
        };
        all.unwrap().into_iter().map(of).collect()
    }

    /// Carla brings back only this block of a version.
    async fn brings_back(&self, version: &str, id: &str) {
        let path = format!(
            "/sites/{}/pages/{}/versions/{version}/restore",
            self.bench.site, self.target.id
        );
        let done = self.carla.post(&path, json!({ "only": [id] })).await;
        done.expect(200);
    }

    async fn review(&self, id: &str) -> Value {
        let path = format!("/sites/{}/changes/{id}", self.bench.site);
        self.carla.get(&path).await.expect(200).json()
    }
}

#[tokio::test]
async fn the_version_of_an_hour_names_who_wrote_and_not_who_keeps_a_suggestion() {
    let desk = Desk::new().await;
    let me = desk.bench.user.0.user_id.clone();
    desk.says(&desk.carla.id, &desk.note, "By Carla").await;
    let id = desk.suggests(&desk.price, "$9").await;
    desk.later().await;
    desk.bench.keep(&id, &BTreeMap::new()).await;

    // The draft before the suggestion is one version, and not also that of the
    // hour. It holds the text of Carla. The suggestion belongs to who kept it.
    let before = desk.versions().await;
    let kinds: Vec<_> = before.iter().map(|(_, kind, _)| kind.as_str()).collect();
    assert_eq!(kinds, ["safety", "published"]);
    let version = &before[0].0;
    let mut both = vec![me.clone(), desk.carla.id.clone()];
    both.sort();
    assert_eq!(desk.authors().await, both);

    // One block of the hour comes back: the text of Carla stays hers, and
    // nothing of the suggestion is left to name anybody for.
    desk.brings_back(version, &desk.price).await;
    assert_eq!(desk.text(&desk.price).await.as_deref(), Some("$8"));
    assert_eq!(desk.text(&desk.note).await.as_deref(), Some("By Carla"));
    assert!(desk.authors().await.contains(&desk.carla.id));
}

#[tokio::test]
async fn a_kept_suggestion_is_taken_back_around_what_came_back_since() {
    let desk = Desk::new().await;
    desk.says(&desk.carla.id, &desk.note, "By Carla").await;
    let refs = Refs::of(&desk.bench.doc(&desk.target).await.node());
    let edits = json!([
        { "at": format!("/#{}", refs.short(&desk.price)), "do": "set", "value": "$9" },
        { "at": format!("/#{}", refs.short(&desk.note)), "do": "set", "value": "By Claude" },
    ]);
    let id = desk.bench.edit(edits).await.unwrap().set.id;
    desk.later().await;
    desk.bench.keep(&id, &BTreeMap::new()).await;
    // An hour later she writes again: how the suggestion left it is a version.
    desk.later().await;
    let kept = desk.versions().await;
    let before = kept.iter().find(|(_, kind, _)| kind == "safety").unwrap();
    desk.brings_back(&before.0, &desk.note).await;
    assert_eq!(desk.text(&desk.note).await.as_deref(), Some("By Carla"));
    assert_eq!(desk.text(&desk.price).await.as_deref(), Some("$9"));

    // What came back is what was there before, so nobody stands in the way.
    desk.bench.undo(&id).await;
    assert_eq!(desk.text(&desk.price).await.as_deref(), Some("$8"));
    assert_eq!(desk.text(&desk.note).await.as_deref(), Some("By Carla"));
    assert_eq!(desk.authors().await, std::slice::from_ref(&desk.carla.id));
}

#[tokio::test]
async fn only_somebody_at_the_same_place_keeps_a_suggestion_from_going_back() {
    let desk = Desk::new().await;
    let id = desk.suggests(&desk.price, "$9").await;
    desk.bench.keep(&id, &BTreeMap::new()).await;
    let undo = format!("/sites/{}/changes/{id}/undo", desk.bench.site);
    desk.says(&desk.carla.id, &desk.price, "$10").await;
    let refused = desk.bench.owner.post(&undo, json!({})).await.expect(409);
    let refused = refused.json();
    assert_eq!(refused["error"], "look_first");
    let said = refused["message"].as_str().unwrap();
    assert!(said.contains("Carla"), "{said}");
    assert_eq!(desk.text(&desk.price).await.as_deref(), Some("$10"));

    // She has her say elsewhere, and this place is as it was kept.
    desk.says(&desk.carla.id, &desk.price, "$9").await;
    desk.says(&desk.carla.id, &desk.note, "By Carla").await;
    let done = desk.bench.owner.post(&undo, json!({})).await.expect(200);
    assert_eq!(done.json()["state"], "discarded");
    assert_eq!(desk.text(&desk.price).await.as_deref(), Some("$8"));
    assert_eq!(desk.text(&desk.note).await.as_deref(), Some("By Carla"));
}

#[tokio::test]
async fn a_waiting_suggestion_says_that_its_block_came_back_or_went() {
    let desk = Desk::new().await;
    // Carla wrote, an hour passed, and she wrote again.
    desk.says(&desk.carla.id, &desk.price, "$10").await;
    desk.later().await;
    desk.says(&desk.carla.id, &desk.price, "$12").await;
    let id = desk.suggests(&desk.price, "$9").await;
    let hourly = desk.versions().await;
    let hourly = hourly.iter().find(|(_, kind, _)| kind == "hourly").unwrap();
    desk.brings_back(&hourly.0, &desk.price).await;
    assert_eq!(desk.text(&desk.price).await.as_deref(), Some("$10"));

    let view = desk.review(&id).await;
    let doc = &view["docs"][0];
    assert_eq!(doc["since"], "Carla");
    let clash = &doc["clashes"][0];
    assert_eq!(
        (&clash["node"], &clash["gone"]),
        (&json!(desk.price), &json!(false))
    );
    assert_eq!(
        (&clash["old"], &clash["suggested"], &clash["current"]),
        (&json!("$12"), &json!("$9"), &json!("$10"))
    );
    assert!(matches!(
        desk.bench.keep(&id, &BTreeMap::new()).await,
        Kept::Ask(_)
    ));

    // The whole block goes.
    desk.removes(&desk.price).await;
    let view = desk.review(&id).await;
    let clash = &view["docs"][0]["clashes"][0];
    assert_eq!(
        (&clash["node"], &clash["gone"]),
        (&json!(desk.price), &json!(true))
    );
    let told = desk.bench.told(&id).await;
    assert!(told.contains("is not there any more"), "{told}");
    // It is not put back by what a suggestion says about it.
    let leave = [(desk.target.id.clone(), Overlaps::Leave)].into();
    desk.bench.keep(&id, &leave).await;
    assert_eq!(desk.text(&desk.price).await, None);
}

#[tokio::test]
async fn a_page_template_takes_what_was_kept_and_nothing_that_waits() {
    let desk = Desk::new().await;
    let kept = desk.suggests(&desk.price, "$9").await;
    desk.bench.keep(&kept, &BTreeMap::new()).await;
    let waiting = desk.suggests(&desk.note, "Not decided").await;
    let all = format!("/sites/{}/page-templates", desk.bench.site);
    let save = json!({ "page": desk.target.id, "name": "Launch" });
    let owner = &desk.bench.owner;
    let made = owner.post(&all, save).await.expect(201).json();
    let body = json!({ "title": "Next", "slug": "next", "template": made["id"] });
    owner.post("/pages", body).await.expect(201);
    let next = desk.bench.read("/next").await;
    assert!(next.contains("\"$9\""), "{next}");
    assert!(!next.contains("Not decided"), "{next}");

    // The suggestion still stands on its page, and going back touches no copy.
    desk.bench.keep(&waiting, &BTreeMap::new()).await;
    desk.bench.undo(&kept).await;
    assert_eq!(desk.text(&desk.price).await.as_deref(), Some("$8"));
    assert_eq!(desk.text(&desk.note).await.as_deref(), Some("Not decided"));
    assert_eq!(desk.bench.read("/next").await, next);
}

#[tokio::test]
async fn a_style_that_the_site_dropped_meanwhile_is_not_kept() {
    let desk = Desk::new().await;
    let owner = &desk.bench.owner;
    let path = format!("/sites/{}/design", desk.bench.site);
    let mut own = json!({ "text": [{ "id": "whisper", "name": "Whisper", "style": { "opacity": "0.5" } }],
        "colors": [{ "id": "sand", "name": "Sand", "value": "#eeddcc" }] });
    let revision = owner.get(&path).await.json()["revision"].clone();
    let body = json!({ "revision": revision, "own": own });
    owner.put(&path, body).await.expect(200);
    let refs = Refs::of(&desk.bench.doc(&desk.target).await.node());
    let at = format!("/#{}", refs.short(&desk.note));
    let look = json!([{ "at": at, "do": "set", "name": "look", "value": "whisper" }]);
    let look = desk.bench.edit(look).await.unwrap().set.id;
    let color =
        json!([{ "at": at, "do": "set", "name": "style.color", "value": "var(--site-c-sand)" }]);
    let color = desk.bench.edit(color).await.unwrap().set.id;

    own = json!({});
    let revision = owner.get(&path).await.json()["revision"].clone();
    let body = json!({ "revision": revision, "own": own });
    owner.put(&path, body).await.expect(200);
    let before = desk.bench.doc(&desk.target).await;
    for (id, name) in [(look, "whisper"), (color, "--site-c-sand")] {
        let path = format!("/sites/{}/changes/{id}", desk.bench.site);
        let view = owner.get(&path).await.expect(200).json();
        let why = format!("There is no \"{name}\" in the design of this site.");
        assert_eq!(view["docs"][0]["problems"], json!([why]));
        let keep = json!({ "seen": view["seen"] });
        let kept = owner.post(&format!("{path}/keep"), keep).await;
        assert_eq!(kept.expect(422).json()["message"], why);
        assert_eq!(desk.bench.doc(&desk.target).await, before);
    }
}
