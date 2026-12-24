//! Two people write, plan, publish and go back in the same pages, posts and
//! shared parts, in any order. After each step:
//!
//! - what went online is exactly what the person was shown, or what was planned;
//! - whoever puts it online was told whose text it is, when it is not their own;
//! - a plan holds what its planner was shown, whatever happens to the draft, and
//!   only ends when somebody who knew of it ended it;
//! - every list says of a draft what is true of it.

use super::actions::Dice;
use crate::publish::schedule;
use crate::testkit::{App, Person, Reply, SITE};
use gesso_core::content::new_id;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const DAYS: [&str; 2] = ["2090-01-01T00:00:00.000Z", "2091-01-01T00:00:00.000Z"];

/// What a draft or the site says, place by place.
type Says = BTreeMap<String, String>;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Page,
    Part,
    Post,
}

struct Thing {
    kind: Kind,
    id: String,
    /// Path in the API.
    path: String,
    /// What both write in: ids of blocks, or fields of the post.
    places: Vec<String>,
    /// Who typed a text, at the place where it stood.
    typed: HashMap<(String, String), BTreeSet<usize>>,
    /// What each of them saw last.
    looks: [Option<Look>; 2],
}

#[derive(Clone)]
struct Look {
    seen: Value,
    now: State,
    named: BTreeSet<String>,
    /// Drafts offered with it: which thing, with which token, as it was.
    offers: Vec<(usize, Value, State)>,
}

/// A row of the database.
#[derive(Debug, Clone, PartialEq)]
struct State {
    revision: i64,
    /// When it went online, also with the same text again.
    since: Option<i64>,
    draft: Says,
    live: Option<Says>,
    plan: Option<Plan>,
}

#[derive(Debug, Clone, PartialEq)]
struct Plan {
    by: String,
    at: String,
    says: Says,
}

impl State {
    /// The draft says something else than what is planned.
    fn older_plan(&self) -> bool {
        self.plan
            .as_ref()
            .is_some_and(|plan| plan.says != self.draft)
    }

    /// Places where visitors read something else than the draft.
    fn waits(&self) -> impl Iterator<Item = (&String, &String)> {
        let live = |place| self.live.as_ref().and_then(|live| live.get(place));
        let all = self.draft.iter();
        all.filter(move |(place, says)| live(*place) != Some(*says))
    }
}

struct Room {
    app: App,
    people: [Person; 2],
    names: [&'static str; 2],
    things: Vec<Thing>,
    posts: String,
    dice: Dice,
    made: usize,
    log: Vec<String>,
}

fn block(id: &str, kind: &str, props: &Value) -> Value {
    json!({ "id": id, "kind": kind, "props": props, "children": [] })
}

fn says(tree: &Value, out: &mut Says) {
    let id = tree["id"].as_str().unwrap().to_owned();
    let own = json!([tree["text"], tree["style"], tree["kind"]]);
    out.insert(id, own.to_string());
    for child in tree["children"].as_array().into_iter().flatten() {
        says(child, out);
    }
}

fn parse(stored: &str) -> Value {
    serde_json::from_str(stored).unwrap()
}

/// A page as it is stored, or as a plan holds it.
fn of_page(slug: &str, title: &str, tree: &Value, seo: &Value) -> Says {
    let mut out = Says::new();
    out.insert("$slug".into(), slug.into());
    out.insert("$title".into(), title.into());
    out.insert("$seo".into(), seo.to_string());
    says(tree, &mut out);
    out
}

fn of_post(slug: &str, data: &Value, seo: &Value) -> Says {
    let mut out = Says::new();
    out.insert("$slug".into(), slug.into());
    out.insert("$seo".into(), seo.to_string());
    for (key, value) in data.as_object().unwrap() {
        out.insert(key.clone(), value.to_string());
    }
    out
}

impl Room {
    async fn new(seed: u64) -> Self {
        let app = App::with(|config| config.rate_limit_burst = 1_000_000).await;
        let owner = app.person("olga", "owner").await;
        let people = [
            app.person("ana", "editor").await,
            app.person("ben", "editor").await,
        ];
        let posts = json!({ "name": "Posts", "slug": "posts", "kit": "posts" });
        let posts = owner.post("/sites/s/collections", posts).await.expect(201);
        let mut room = Self {
            app,
            people,
            names: ["ana", "ben"],
            things: vec![],
            posts: posts.json()["id"].as_str().unwrap().to_owned(),
            dice: Dice(seed),
            made: 0,
            log: vec![],
        };
        for n in 0..2 {
            let texts = [new_id(), new_id()];
            let words = |id: &String| block(id, "text", &json!({ "text": "one" }));
            let node = json!({ "id": new_id(), "kind": "section", "props": {},
                "children": [words(&texts[0]), words(&texts[1])] });
            let new = json!({ "name": format!("Part {n}"), "node": node });
            sqlx::query("UPDATE users SET may_design = 1")
                .execute(&room.app.pool)
                .await
                .unwrap();
            let made = room.people[0].post("/sites/s/parts", new).await.expect(201);
            let id = made.json()["id"].as_str().unwrap().to_owned();
            // Its blocks got ids of their own.
            let state = room.read(Kind::Part, &id).await;
            let texts = state
                .draft
                .iter()
                .filter(|(_, says)| says.contains("\"one\""));
            let places = texts.map(|(id, _)| id.clone()).collect();
            room.add(Kind::Part, id, places, 0).await;
        }
        for n in 0..3 {
            let new =
                json!({ "title": format!("Page {n}"), "slug": format!("p{n}"), "site_id": SITE });
            let who = n % 2;
            let made = room.people[who]
                .post("/pages", new)
                .await
                .expect(201)
                .json();
            let id = made["id"].as_str().unwrap().to_owned();
            let texts = [new_id(), new_id()];
            // As it was before these are on it, for whoever undoes that.
            room.add(Kind::Page, id.clone(), texts.to_vec(), who).await;
            let mut nodes: Vec<Value> = texts
                .iter()
                .map(|id| block(id, "text", &json!({ "text": "one" })))
                .collect();
            if n < 2 {
                let part = &room.things[n].id;
                nodes.push(block(&new_id(), "part", &json!({ "part": part })));
            }
            let add = |node| json!({ "op": "insert", "parent": made["root"]["id"], "index": 0, "node": node });
            let patch: Vec<Value> = nodes.into_iter().map(add).collect();
            room.change(who, &id, json!(patch)).await.expect(201);
            let now = room.read(Kind::Page, &id).await;
            let typed = &mut room.things.last_mut().unwrap().typed;
            typed.extend(now.draft.into_iter().map(|at| (at, BTreeSet::from([who]))));
        }
        for n in 0..3 {
            let new = json!({ "slug": format!("i{n}"), "data": { "title": format!("Post {n}") } });
            let path = format!("/collections/{}/items", room.posts);
            let made = room.people[n % 2].post(&path, new).await.expect(201).json();
            let id = made["id"].as_str().unwrap().to_owned();
            room.add_post(id, n % 2).await;
        }
        room
    }

    async fn add_post(&mut self, id: String, who: usize) {
        let places = ["title", "excerpt"].map(str::to_owned).to_vec();
        self.add(Kind::Post, id, places, who).await;
    }

    async fn add(&mut self, kind: Kind, id: String, places: Vec<String>, who: usize) {
        let now = self.read(kind, &id).await;
        let path = match kind {
            Kind::Post => format!("/items/{id}"),
            _ => format!("/pages/{id}"),
        };
        let typed = now.draft.into_iter().map(|at| (at, BTreeSet::from([who])));
        self.things.push(Thing {
            kind,
            path,
            places,
            typed: typed.collect(),
            looks: [None, None],
            id,
        });
    }

    async fn change(&self, who: usize, page: &str, patch: Value) -> Reply {
        let path = format!("/sites/s/pages/{page}/changes");
        let body = json!({ "keep": true, "patch": patch });
        self.people[who].post(&path, body).await
    }

    async fn read(&self, kind: Kind, id: &str) -> State {
        let sql = match kind {
            Kind::Post => {
                "SELECT revision, slug, '', data_json, seo_json,
                        published_slug, '', published_data_json, published_seo_json,
                        published_at
                 FROM items WHERE id = ?"
            }
            _ => {
                "SELECT revision, slug, title, tree_json, seo_json,
                        published_slug, published_title, published_tree_json, published_seo_json,
                        published_at
                 FROM pages WHERE id = ?"
            }
        };
        type Row = (
            i64,
            String,
            String,
            String,
            String,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<String>,
            Option<i64>,
        );
        let row: Row = sqlx::query_as(sql)
            .bind(id)
            .fetch_one(&self.app.pool)
            .await
            .unwrap();
        let doc = |slug: &str, title: &str, body: &Value, seo: &Value| match kind {
            Kind::Post => of_post(slug, body, seo),
            _ => of_page(slug, title, body, seo),
        };
        let live = row.5.map(|slug| {
            let title = row.6.unwrap_or_default();
            doc(
                &slug,
                &title,
                &parse(&row.7.unwrap()),
                &parse(&row.8.unwrap()),
            )
        });
        let plan: Option<(String, String, String)> = sqlx::query_as(
            "SELECT u.name, s.publish_at, s.snapshot_json FROM schedules s
             JOIN users u ON u.id = s.actor WHERE s.target_id = ? AND s.status = 'pending'",
        )
        .bind(id)
        .fetch_optional(&self.app.pool)
        .await
        .unwrap();
        let plan = plan.map(|(by, at, snapshot)| {
            let held = parse(&snapshot);
            let body = match kind {
                Kind::Post => &held["data"],
                _ => &held["tree"],
            };
            let title = held["title"].as_str().unwrap_or_default();
            let slug = held["slug"].as_str().unwrap();
            Plan {
                by,
                at,
                says: doc(slug, title, body, &held["seo"]),
            }
        });
        State {
            revision: row.0,
            since: row.9,
            draft: doc(&row.1, &row.2, &parse(&row.3), &parse(&row.4)),
            live,
            plan,
        }
    }

    async fn states(&self) -> Vec<State> {
        let mut out = Vec::new();
        for thing in &self.things {
            out.push(self.read(thing.kind, &thing.id).await);
        }
        out
    }

    fn fail(&self, why: &str) -> ! {
        let from = self.log.len().saturating_sub(60);
        panic!("{why}\nafter\n  {}", self.log[from..].join("\n  "))
    }

    /// The names that `who` has to hear before this draft goes online: of each
    /// text by somebody else, one of those who typed it.
    fn names_them(&self, who: usize, at: usize, now: &State, named: &BTreeSet<String>) {
        for (place, text) in now.waits() {
            let by = self.things[at].typed.get(&(place.clone(), text.clone()));
            let by = by.unwrap_or_else(|| self.fail(&format!("nobody typed {text} at {place}")));
            let known = by.contains(&who) || by.iter().any(|by| named.contains(self.names[*by]));
            if !known {
                self.fail(&format!(
                    "{} is not told who wrote {text} at {place} of thing {at}, only {named:?}",
                    self.names[who]
                ));
            }
        }
    }

    async fn look(&self, who: usize, at: usize, states: &[State]) -> Look {
        let path = format!("{}/checks", self.things[at].path);
        let checks = self.people[who].get(&path).await.expect(200).json();
        let named = |waiting: &Value| -> BTreeSet<String> {
            let waiting = waiting.as_array().unwrap().iter();
            waiting
                .map(|who| who["name"].as_str().unwrap().to_owned())
                .collect()
        };
        let look = Look {
            seen: checks["seen"].clone(),
            now: states[at].clone(),
            named: named(&checks["waiting"]),
            offers: checks["drafts"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|offer| {
                    let of = self.things.iter().position(|t| offer["id"] == *t.id)?;
                    self.names_them(who, of, &states[of], &named(&offer["waiting"]));
                    Some((of, offer["seen"].clone(), states[of].clone()))
                })
                .collect(),
        };
        self.names_them(who, at, &look.now, &look.named);
        let plan = checks["plan"]["publishAt"].as_str();
        if plan != look.now.plan.as_ref().map(|plan| plan.at.as_str()) {
            self.fail(&format!("the panel says it is planned for {plan:?}"));
        }
        if checks["atOnce"] == true && !look.named.is_empty() {
            self.fail("others wrote in it, and the panel asks nothing");
        }
        // Lists and the draft itself say what is true.
        let standing = &checks["standing"];
        let pending = match (&look.now.plan, &look.now.live) {
            (Some(_), _) => "planned",
            (None, Some(live)) if *live != look.now.draft => "changes",
            _ => "none",
        };
        if standing["public"] != look.now.live.is_some()
            || standing["pending"] != pending
            || (standing["olderPlan"] == true) != look.now.older_plan()
        {
            self.fail(&format!("{standing} of a draft with {pending}"));
        }
        if plan.is_some() && (checks["plan"]["current"] == true) == look.now.older_plan() {
            self.fail(&format!("the panel says of the plan {}", checks["plan"]));
        }
        look
    }

    /// One step. `true` when it did something.
    async fn act(&mut self) -> bool {
        self.made += 1;
        let who = self.dice.roll(2);
        let at = self.dice.roll(self.things.len());
        let before = self.states().await;
        let what = self.dice.roll(42);
        let (path, id, kind) = {
            let thing = &self.things[at];
            (thing.path.clone(), thing.id.clone(), thing.kind)
        };
        let me = &self.people[who];
        let my_name = self.names[who];
        let history = match kind {
            Kind::Post => format!("/sites/s/items/{id}"),
            _ => format!("/sites/s/pages/{id}"),
        };
        // Which plans may be gone after this, and what visitors have to see.
        let (mut ends, mut online): (Vec<usize>, Vec<(usize, Says)>) = (vec![], vec![]);
        let mut types = false;
        let mut copy = None;
        let (what, reply) = match what {
            0..=10 => {
                types = true;
                let place = self.things[at].places[self.dice.roll(2)].clone();
                let known = ["a", "b", "c"];
                let text = match self.dice.roll(6) {
                    n @ 0..=2 => known[n].to_owned(),
                    _ => format!("words {}", self.made),
                };
                let done = match kind {
                    Kind::Post => me.patch(&path, json!({ "set": { place: text } })).await,
                    _ => {
                        let set =
                            json!([{ "op": "set", "id": place, "prop": "text", "value": text }]);
                        self.change(who, &id, set).await
                    }
                };
                ("writes", done)
            }
            11 | 12 => {
                types = true;
                let n = self.made;
                let new = match (kind, self.dice.coin()) {
                    (Kind::Part, _) | (Kind::Page, true) => {
                        json!({ "title": format!("Title {n}") })
                    }
                    _ => json!({ "slug": format!("at{}", self.dice.roll(12)) }),
                };
                ("renames", me.patch(&path, new).await)
            }
            13..=16 => {
                let look = self.look(who, at, &before).await;
                self.things[at].looks[who] = Some(look);
                self.log.push(format!("{my_name} looks at thing {at}"));
                return true;
            }
            17..=21 => {
                // What was shown some steps ago, or just now.
                let old = self.things[at].looks[who].take();
                let look = match old.filter(|_| self.dice.roll(3) > 0) {
                    Some(look) => look,
                    None => self.look(who, at, &before).await,
                };
                let me = &self.people[who];
                let mut body = json!({ "seen": look.seen });
                online.push((at, look.now.draft.clone()));
                ends.push(at);
                if self.dice.coin() {
                    let with = look.offers.iter().map(|(of, seen, state)| {
                        online.push((*of, state.draft.clone()));
                        ends.push(*of);
                        json!({ "id": self.things[*of].id, "seen": seen })
                    });
                    body["with"] = with.collect();
                }
                let done = me.post(&format!("{path}/publish"), body).await;
                let moved = done.json()["error"] == "moved";
                let same = look.now == before[at]
                    && look
                        .offers
                        .iter()
                        .all(|(of, _, state)| *state == before[*of]);
                if moved && same {
                    self.fail(&format!("{my_name}: nothing moved, but {}", done.text));
                }
                ("publishes what was shown", done)
            }
            22 | 23 => {
                online.push((at, before[at].draft.clone()));
                let done = me.post(&format!("{path}/publish"), json!({})).await;
                if done.status.is_success() {
                    self.names_them(who, at, &before[at], &BTreeSet::new());
                    if before[at].plan.is_some() {
                        self.fail("a plan ended without a word");
                    }
                }
                ("publishes in the blind", done)
            }
            24 | 25 => {
                let look = self.look(who, at, &before).await;
                let day = DAYS[self.dice.roll(2)];
                let me = &self.people[who];
                let of = me.get(&format!("{path}/approval")).await.expect(200).json();
                let body = json!({ "revision": of["revision"],
                    "publish_at": day, "seen": look.seen });
                ends.push(at);
                let done = me.post(&format!("{path}/schedule"), body).await;
                if done.status.is_success() {
                    let now = self.read(kind, &id).await;
                    let plan = now.plan.unwrap_or_else(|| self.fail("not planned"));
                    let right = (plan.by.as_str(), plan.at.as_str()) == (my_name, day)
                        && plan.says == before[at].draft;
                    if !right {
                        self.fail(&format!("another plan: {plan:?}"));
                    }
                }
                ("plans", done)
            }
            26 => {
                ends.push(at);
                (
                    "calls the plan off",
                    me.delete(&format!("{path}/schedule")).await,
                )
            }
            27 => {
                for (n, state) in before.iter().enumerate() {
                    if let Some(plan) = &state.plan {
                        online.push((n, plan.says.clone()));
                        ends.push(n);
                    }
                }
                schedule::fire_due(&self.app.state, i64::MAX).await.unwrap();
                // Another thing may have the address by now. Then the plan fails.
                let after = self.states().await;
                online.retain(|(n, says)| {
                    after[*n].live.as_ref() == Some(says) || {
                        if after[*n].live != before[*n].live {
                            self.fail(&format!("thing {n} went online as nobody planned it"));
                        }
                        false
                    }
                });
                ("the time has come", me.get("/publish/status").await)
            }
            28..=30 => (
                "puts the old version back",
                me.post(&format!("{path}/put-back"), json!({})).await,
            ),
            31 | 32 => (
                "goes back to what is live",
                me.post(&format!("{path}/back-to-live"), json!({})).await,
            ),
            33..=35 => {
                let all = me
                    .get(&format!("{history}/changes"))
                    .await
                    .expect(200)
                    .json();
                let kept = all["changes"].as_array().unwrap().iter();
                let kept: Vec<&Value> = kept.filter(|c| c["status"] == "kept").take(3).collect();
                if kept.is_empty() {
                    return false;
                }
                let change = kept[self.dice.roll(kept.len())]["id"].as_str().unwrap();
                let undo = format!("{history}/changes/{change}/undo");
                ("undoes a change", me.post(&undo, json!({})).await)
            }
            36..=38 => {
                let all = me
                    .get(&format!("{history}/versions"))
                    .await
                    .expect(200)
                    .json();
                let all = all["versions"].as_array().unwrap();
                if all.is_empty() {
                    return false;
                }
                let version = all[self.dice.roll(all.len())]["id"].as_str().unwrap();
                let restore = format!("{history}/versions/{version}/restore");
                ("restores a version", me.post(&restore, json!({})).await)
            }
            39 | 40 => {
                let plan = before[at].plan.as_ref().filter(|_| self.dice.coin());
                let query = plan.map_or_else(String::new, |plan| format!("?plan={}", plan.at));
                if plan.is_some() {
                    ends.push(at);
                }
                let done = me
                    .post(&format!("{path}/unpublish{query}"), Value::Null)
                    .await;
                ("takes it off the site", done)
            }
            _ => {
                if kind != Kind::Post || self.things.len() > 11 {
                    return false;
                }
                let done = me.post(&format!("{path}/duplicate"), json!({})).await;
                copy = done.json()["id"].as_str().map(str::to_owned);
                ("copies it", done)
            }
        };
        let status = reply.status.as_u16();
        self.log.push(format!(
            "{my_name} {what} (thing {at}, {status}) {}",
            match status {
                200..300 => String::new(),
                _ => reply.text.chars().take(160).collect(),
            }
        ));
        if !(reply.status.is_success() || matches!(status, 404 | 409 | 422)) {
            self.fail("an answer that nobody can use");
        }
        let done = reply.status.is_success();
        let after = self.states().await;
        for (n, (old, new)) in before.iter().zip(&after).enumerate() {
            if types && n == at {
                for (place, text) in &new.draft {
                    if old.draft.get(place) != Some(text) {
                        let typed = (place.clone(), text.clone());
                        self.things[n].typed.entry(typed).or_default().insert(who);
                    }
                }
            }
            if !done && old != new {
                self.fail(&format!("it was refused, and thing {n} changed"));
            }
            if done {
                self.plan_holds(n, old, new, ends.contains(&n));
            }
        }
        if done {
            for (n, says) in online {
                if after[n].live.as_ref() != Some(&says) {
                    self.fail(&format!(
                        "something else than what was shown is online: thing {n}"
                    ));
                }
            }
        }
        if let Some(copy) = copy.filter(|_| done) {
            self.copied(at, &before[at], copy, who).await;
        }
        self.look_around(who).await;
        done
    }

    /// Whoever writes, and in whatever way: the plan stays what it is.
    fn plan_holds(&self, n: usize, old: &State, new: &State, may_end: bool) {
        match (&old.plan, &new.plan) {
            _ if may_end => {}
            (Some(_), None) => self.fail(&format!("the plan of thing {n} is gone")),
            (Some(was), Some(is)) if was != is => {
                self.fail(&format!("the plan of thing {n} is another one: {is:?}"));
            }
            // A plan comes back with the version that ended it, never by itself.
            (None, Some(_)) if !self.log.last().unwrap().contains("puts the old") => {
                self.fail(&format!("thing {n} was planned by nobody"));
            }
            _ => {}
        }
    }

    /// The text of a copy is by those who wrote it, as far as nobody has put it
    /// online.
    async fn copied(&mut self, of: usize, source: &State, copy: String, who: usize) {
        let waits: BTreeSet<String> = source.waits().map(|(place, _)| place.clone()).collect();
        self.add_post(copy, who).await;
        let known = self.things[of].typed.clone();
        let made = self.things.last_mut().unwrap();
        for ((place, text), by) in &mut made.typed {
            let writers = known.get(&(place.clone(), text.clone()));
            if let Some(writers) = writers.filter(|_| waits.contains(place)) {
                by.clone_from(writers);
            }
        }
    }

    /// Everybody can look at everything at any time.
    async fn look_around(&mut self, who: usize) {
        let states = self.states().await;
        let at = self.dice.roll(self.things.len());
        let look = self.look(who, at, &states).await;
        let rows = match self.things[at].kind {
            Kind::Page => self.people[who].get("/dashboard/pages").await.json()["pages"].clone(),
            Kind::Part => self.people[who].get("/sites/s/parts").await.json()["parts"].clone(),
            Kind::Post => {
                let path = format!("/collections/{}/rows?limit=100", self.posts);
                self.people[who].get(&path).await.json()["rows"].clone()
            }
        };
        let id = &self.things[at].id;
        let row = rows
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == **id));
        let Some(row) = row else {
            self.fail(&format!("thing {at} is in no list: {rows}"));
        };
        let public = look.now.live.is_some();
        if row["standing"]["public"] != public
            || (row["standing"]["olderPlan"] == true) != look.now.older_plan()
            || row["standing"]["goesLiveAt"].as_str()
                != look.now.plan.as_ref().map(|p| p.at.as_str())
        {
            self.fail(&format!("the list says {} of thing {at}", row["standing"]));
        }
    }
}

async fn play(seed: u64, steps: usize) {
    let mut room = Room::new(seed).await;
    let mut done = 0;
    for step in 1..=steps {
        done += usize::from(room.act().await);
        if step % 20 == 0 || step == steps {
            // A change that was refused late still asks for a rebuild.
            while room.app.state.rebuild.is_running() {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            // Nothing is written before the first page or post is public.
            let states = room.states().await;
            let mut shown = room.things.iter().zip(&states);
            let public = shown.any(|(thing, now)| thing.kind != Kind::Part && now.live.is_some());
            if public || room.app.state.public_dir.exists() {
                room.app.same_as_a_full_build().await;
            }
        }
    }
    assert!(
        done * 2 > steps,
        "only {done} of {steps} steps did anything"
    );
}

#[tokio::test]
async fn what_two_people_put_online_is_what_they_were_shown() {
    for seed in [2, 5, 11] {
        play(seed, 100).await;
    }
}

/// The same for as long as somebody wants: `GESSO_STEPS=4000 GESSO_SEED=1`.
#[tokio::test]
#[ignore = "takes minutes"]
async fn two_people_for_a_long_time() {
    let number =
        |name: &str| -> Option<usize> { std::env::var(name).ok().and_then(|n| n.parse().ok()) };
    let steps = number("GESSO_STEPS").unwrap_or(4000);
    let seed = number("GESSO_SEED").unwrap_or(1) as u64;
    for round in 0..steps.div_ceil(500) {
        play(seed * 1000 + round as u64 + 1, 500.min(steps)).await;
    }
}
