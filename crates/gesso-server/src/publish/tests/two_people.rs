//! Two people and an app write, paste, suggest, plan, publish, ask, delete and
//! go back in the same pages, posts and shared parts, in any order. After each
//! step:
//!
//! - what went online is exactly what the person was shown, or what was planned;
//! - whoever puts it online was told whose text it is, when it is not their own;
//! - a plan holds what its planner was shown, whatever happens to the draft, and
//!   only ends when somebody who knew of it ended it;
//! - everybody whose text a plan puts online was named to its planner before;
//! - whoever approves a request is told whose waiting text goes online with it,
//!   and nothing that the request does not name is lost;
//! - what an app wrote is named as the app's until a person keeps it;
//! - every list says of a draft what is true of it.

use super::actions::Dice;
use crate::publish::schedule;
use crate::testkit::{App, Person, Reply, SITE};
use gesso_core::content::{new_id, Node, Target};
use gesso_db::revisions::Author;
use gesso_db::{items, pages, pending};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The app, as an author beside the two people.
const APP: usize = 2;
/// An address that comes with the program and that people replace by their own.
const EXAMPLE: &str = "hello@example.com";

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
    authors: BTreeSet<String>,
}

/// What a planner knew.
struct Told {
    plan: Plan,
    who: usize,
    named: BTreeSet<String>,
    live: Option<Says>,
}

/// A change of a post that waits for an approval.
struct Asked {
    who: usize,
    at: usize,
    id: String,
    digest: Value,
}

/// A text that the app wrote into a draft, or that somebody suggested.
struct Note {
    at: usize,
    change: String,
    text: String,
    /// Whose it is once a person keeps it, beside that person.
    also: Option<usize>,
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
    /// Decides about requests.
    owner: Person,
    names: [&'static str; 3],
    things: Vec<Thing>,
    posts: String,
    told: Vec<Told>,
    asked: Vec<Asked>,
    /// What the app wrote and nobody has kept yet.
    by_app: Vec<Note>,
    suggested: Vec<Note>,
    /// The last time somebody put an address of their own in all places.
    filled: Option<String>,
    /// A block that somebody cut: what it says, and who typed that.
    cut: Option<(String, BTreeSet<usize>)>,
    dice: Dice,
    made: usize,
    log: Vec<String>,
}

fn block(id: &str, kind: &str, props: &Value) -> Value {
    json!({ "id": id, "kind": kind, "props": props, "children": [] })
}

fn says(tree: &Value, out: &mut Says) {
    let id = tree["id"].as_str().unwrap().to_owned();
    // A block that waits for its words is stored in two ways.
    let text = tree["text"].as_str().unwrap_or_default();
    let own = json!([text, tree["style"], tree["kind"]]);
    out.insert(id, own.to_string());
    for child in tree["children"].as_array().into_iter().flatten() {
        says(child, out);
    }
}

/// Id and text of the text blocks, in the order of the page.
fn texts(tree: &Value, out: &mut Vec<(String, String)>) {
    if tree["kind"] == "text" {
        let text = tree["text"].as_str().unwrap_or_default();
        out.push((tree["id"].as_str().unwrap().to_owned(), text.to_owned()));
    }
    for child in tree["children"].as_array().into_iter().flatten() {
        texts(child, out);
    }
}

/// The block with this id.
fn find<'a>(tree: &'a mut Node, id: &str) -> Option<&'a mut Node> {
    if tree.id == id {
        return Some(tree);
    }
    tree.children.iter_mut().find_map(|child| find(child, id))
}

fn parse(stored: &str) -> Value {
    serde_json::from_str(stored).unwrap()
}

/// A page as it is stored, or as a plan holds it.
fn of_page(slug: &str, title: &str, tree: &Value, seo: &Value) -> Says {
    let mut out = Says::new();
    // What the blocks have beside their words is stored here, in more than one
    // spelling, and is no text of the page.
    let mut seo = seo.clone();
    if let Some(import) = seo.get_mut("import").and_then(Value::as_object_mut) {
        import.remove("nodes");
    }
    if seo.get("import") == Some(&json!({})) {
        seo.as_object_mut().unwrap().remove("import");
    }
    out.insert("$slug".into(), slug.into());
    out.insert("$title".into(), title.into());
    out.insert("$seo".into(), seo.to_string());
    says(tree, &mut out);
    // A page around one block may be stored as that block.
    if tree["kind"] == "page" && tree["style"].is_null() {
        out.remove(tree["id"].as_str().unwrap());
    }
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
            owner,
            told: vec![],
            asked: vec![],
            by_app: vec![],
            suggested: vec![],
            filled: None,
            cut: None,
            names: ["ana", "ben", "Claude"],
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
        self.log.push(format!("thing {} is new", self.things.len()));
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
        let plan: Option<(String, String, String, String)> = sqlx::query_as(
            "SELECT u.name, s.publish_at, s.snapshot_json, s.authors_json FROM schedules s
             JOIN users u ON u.id = s.actor WHERE s.target_id = ? AND s.status = 'pending'",
        )
        .bind(id)
        .fetch_optional(&self.app.pool)
        .await
        .unwrap();
        let name = |author: &Value| {
            if let Some(app) = author["agent"].as_str() {
                return Some(app.to_owned());
            }
            let id = author["user_id"].as_str().unwrap();
            let all = self.people.iter().zip(self.names);
            let mut all = all.filter(|(person, _)| id == person.id);
            all.next().map(|(_, name)| name.to_owned())
        };
        let plan = plan.map(|(by, at, snapshot, authors)| {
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
                authors: (parse(&authors).as_array().unwrap().iter())
                    .filter_map(name)
                    .collect(),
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

    /// The app writes in a draft for this person. False when the place is gone.
    async fn app_writes(&self, who: usize, at: usize, place: &str, note: &Note) -> bool {
        let by = Author {
            user: Some(&self.people[who].id),
            agent: Some(self.names[APP]),
            suggestion: Some(&note.change),
            ..Author::default()
        };
        let thing = &self.things[at];
        let mut tx = self.app.pool.begin().await.unwrap();
        if thing.kind == Kind::Post {
            let mut item = items::get_in(&mut tx, &thing.id).await.unwrap().unwrap();
            item.data.insert(place.to_owned(), json!(note.text));
            items::update_by(&mut tx, &item, &by).await.unwrap();
        } else {
            let mut page = pages::get_in(&mut tx, &thing.id).await.unwrap().unwrap();
            let Some(block) = find(&mut page.tree, place) else {
                return false;
            };
            block.text = Some(note.text.clone());
            pages::update_by(&mut tx, &page, &by, gesso_db::Right::Design)
                .await
                .unwrap();
        }
        tx.commit().await.unwrap();
        true
    }

    /// The draft of a page or a part as it is stored.
    async fn tree(&self, id: &str) -> Value {
        let tree: String = sqlx::query_scalar("SELECT tree_json FROM pages WHERE id = ?")
            .bind(id)
            .fetch_one(&self.app.pool)
            .await
            .unwrap();
        parse(&tree)
    }

    /// Everybody who typed this text anywhere.
    fn writers(&self, text: &str) -> BTreeSet<usize> {
        if text.is_empty() {
            return BTreeSet::from([0, 1]);
        }
        let typed = self.things.iter().flat_map(|thing| &thing.typed);
        let same = typed.filter(|((_, says), _)| {
            serde_json::from_str::<Value>(says).is_ok_and(|says| says[0] == text)
        });
        same.flat_map(|(_, by)| by.iter().copied()).collect()
    }

    /// Whose text it is for whoever takes it from this place. What visitors
    /// read already may be used by everybody.
    fn writers_of(&self, now: &State, place: &str, text: &str) -> BTreeSet<usize> {
        match now.waits().any(|(at, _)| at == place) {
            true => self.writers(text),
            false => BTreeSet::from([0, 1]),
        }
    }

    /// Copy a block of a draft: what it says, and who typed that.
    async fn copy(&mut self, from: usize, now: &State) -> Option<(String, BTreeSet<usize>)> {
        let mut all = Vec::new();
        texts(&self.tree(&self.things[from].id).await, &mut all);
        if all.is_empty() {
            return None;
        }
        let (place, text) = all.swap_remove(self.dice.roll(all.len()));
        let by = self.writers_of(now, &place, &text);
        self.log
            .push(format!("“{text}” is copied from thing {from}"));
        Some((text, by))
    }

    /// What went online by itself was planned, and its planner knew whose text
    /// it is.
    fn was_told(&self, at: usize, plan: &Plan) {
        let told = self.told.iter().find(|told| told.plan == *plan);
        let told = told.unwrap_or_else(|| self.fail(&format!("nobody planned {plan:?}")));
        let went = State {
            revision: 0,
            since: None,
            draft: plan.says.clone(),
            live: told.live.clone(),
            plan: None,
        };
        self.names_them(told.who, at, &went, &told.named);
        let me = self.names[told.who];
        let mut authors = plan.authors.iter();
        if let Some(by) = authors.find(|by| *by != me && !told.named.contains(*by)) {
            self.fail(&format!("{me} planned text of {by} without knowing"));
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
        let from = match std::env::var("GESSO_LOG") {
            Ok(_) => 0,
            Err(_) => self.log.len().saturating_sub(60),
        };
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
        let mut at = self.dice.roll(self.things.len());
        let before = self.states().await;
        let what = self.dice.roll(68);
        // Where there is something to keep.
        let note = match what {
            57 | 58 => self.by_app.pop(),
            61 | 62 => self.suggested.pop(),
            _ => None,
        };
        if let Some(note) = &note {
            at = note.at;
        }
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
        // The same person writes in many drafts at once.
        let mut everywhere = false;
        let mut pasted = None;
        let mut copy = None;
        let mut section = None;
        let mut approved = None;
        let (what, reply) = match what {
            0..=10 => {
                types = true;
                let places = &self.things[at].places;
                let place = places[self.dice.roll(places.len())].clone();
                let known = ["a", "b", "c"];
                let text = match self.dice.roll(8) {
                    n @ 0..=2 => known[n].to_owned(),
                    3 | 4 => format!("{}", self.made),
                    5 => format!("words {}", self.made),
                    6 => format!("to {EXAMPLE} {}", self.made),
                    _ => format!("a whole sentence that is number {} of them", self.made),
                };
                let done = match kind {
                    Kind::Post => me.patch(&path, json!({ "set": { place: text } })).await,
                    _ => {
                        let set =
                            json!([{ "op": "set", "id": place, "prop": "text", "value": text }]);
                        self.change(who, &id, set).await
                    }
                };
                self.log.push(format!("something says {}", self.made));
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
                        // Where somebody was faster, what is online stays.
                        let now = &before[*of];
                        let settled = now.live.as_ref() == Some(&now.draft);
                        let goes = if settled { now } else { state };
                        online.push((*of, goes.draft.clone()));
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
                    self.told.push(Told {
                        plan: plan.clone(),
                        who,
                        named: look.named,
                        live: before[at].live.clone(),
                    });
                    self.was_told(at, &plan);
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
                    let went = after[*n].live.as_ref() == Some(says);
                    if went {
                        self.was_told(*n, before[*n].plan.as_ref().unwrap());
                    }
                    went || {
                        if after[*n].live != before[*n].live {
                            self.fail(&format!(
                                "thing {n} went online as nobody planned it: {:?} for {says:?}",
                                after[*n].live
                            ));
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
            42..=45 => {
                let from = self.dice.roll(5);
                if kind == Kind::Post || self.things[at].places.len() > 5 {
                    return false;
                }
                let cut = self.cut.take_if(|_| self.dice.coin());
                let copied = match cut {
                    Some(cut) => Some(cut),
                    None => self.copy(from, &before[from]).await,
                };
                let Some((text, by)) = copied else {
                    return false;
                };
                let (id, new) = (id.clone(), new_id());
                let root = self.tree(&id).await["id"].clone();
                let node = block(&new, "text", &json!({ "text": text }));
                let add = json!([{ "op": "insert", "parent": root, "index": 0, "node": node }]);
                let done = self.change(who, &id, add).await;
                if done.status.is_success() {
                    self.things[at].places.push(new);
                }
                pasted = Some(by);
                self.log.push(format!("“{text}” is pasted"));
                ("pastes a block", done)
            }
            46 => {
                let Some(place) = self.things[at].places.get(2).cloned() else {
                    return false;
                };
                let mut all = Vec::new();
                texts(&self.tree(&id).await, &mut all);
                all.retain(|(at, _)| *at == place);
                let out = json!([{ "op": "remove", "id": place }]);
                let done = self.change(who, &id, out).await;
                if let Some((place, text)) = all.pop() {
                    let by = self.writers_of(&before[at], &place, &text);
                    self.cut = Some((text, by));
                }
                ("takes a block out", done)
            }
            47 => {
                let parts = self.things.iter().filter(|t| t.kind == Kind::Part);
                if kind != Kind::Page || parts.count() > 5 {
                    return false;
                }
                let mut from = Vec::new();
                texts(&self.tree(&id).await, &mut from);
                if from.is_empty() {
                    return false;
                }
                let blocks = from
                    .iter()
                    .map(|(id, text)| block(id, "text", &json!({ "text": text })));
                let mut blocks: Vec<Value> = blocks.collect();
                // One block as it is on the page, or some in a new section.
                let node = if self.dice.coin() {
                    from.truncate(1);
                    blocks.swap_remove(0)
                } else {
                    json!({ "id": new_id(), "kind": "section", "props": {}, "children": blocks })
                };
                let new = json!({ "name": format!("Part {}", self.made), "node": node });
                let done = me.post("/sites/s/parts", new).await;
                section = done.json()["id"].as_str().map(|id| (id.to_owned(), from));
                ("makes a part of its blocks", done)
            }
            48..=50 => {
                if kind != Kind::Post {
                    return false;
                }
                let text = format!("asked {}", self.made);
                let change = json!({ "data": { "title": text } });
                let body = json!({ "kind": "item.update", "targetId": id, "change": change });
                let done = me.post("/sites/s/reviews", body).await;
                if done.status.is_success() {
                    let made = done.json();
                    let typed = ("title".to_owned(), json!(text).to_string());
                    let typed = self.things[at].typed.entry(typed).or_default();
                    typed.insert(who);
                    self.asked.push(Asked {
                        who,
                        at,
                        id: made["id"].as_str().unwrap().to_owned(),
                        digest: made["digest"].clone(),
                    });
                }
                ("asks for a change", done)
            }
            51 | 52 => {
                let Some(asked) = self.asked.pop() else {
                    return false;
                };
                let path = format!("/reviews/{}", asked.id);
                let seen = self.owner.get(&path).await.expect(200).json();
                let waiting = seen["waiting"].as_array().unwrap().iter();
                let named = waiting.map(|who| who["name"].as_str().unwrap().to_owned());
                let named: BTreeSet<String> = named.collect();
                let body = json!({ "action": "approve", "digest": asked.digest });
                let done = self.owner.post(&path, body).await;
                ends.push(asked.at);
                approved = Some((asked, named));
                ("has a request approved", done)
            }
            54..=56 => {
                let places = &self.things[at].places;
                let place = places[self.dice.roll(places.len())].clone();
                let note = Note {
                    at,
                    change: new_id(),
                    text: format!("by the app {}", self.made),
                    also: None,
                };
                if !self.app_writes(who, at, &place, &note).await {
                    return false;
                }
                self.log.push(format!("the app says {}", self.made));
                self.by_app.push(note);
                pasted = Some(BTreeSet::from([APP]));
                ("has the app write", me.get("/publish/status").await)
            }
            57 | 58 => {
                let Some(note) = note else { return false };
                let target = match kind {
                    Kind::Post => Target::item(&id),
                    _ => Target::page(&id),
                };
                let mut conn = self.app.pool.acquire().await.unwrap();
                pending::kept_in(&mut conn, &target, &note.change, &me.id)
                    .await
                    .unwrap();
                drop(conn);
                let own = format!("\"{}\"", note.text);
                for ((_, says), by) in &mut self.things[at].typed {
                    if says.contains(&own) {
                        *by = BTreeSet::from([who]);
                    }
                }
                if let Some((_, by)) = self.cut.as_mut().filter(|(cut, _)| *cut == note.text) {
                    *by = BTreeSet::from([who]);
                }
                // Whoever planned it before was told of the app.
                for told in &mut self.told {
                    if told.named.contains(self.names[APP]) {
                        told.named.insert(my_name.to_owned());
                    }
                }
                ("keeps what the app wrote", me.get("/publish/status").await)
            }
            59 | 60 => {
                let places = &self.things[at].places;
                let place = places[self.dice.roll(places.len())].clone();
                let by_app = self.dice.coin();
                let text = format!("suggested {}", self.made);
                let block = if kind == Kind::Post { &id } else { &place };
                let prop = if kind == Kind::Post { &place } else { "text" };
                let set = json!([{ "op": "set", "id": block, "prop": prop, "value": text }]);
                let source = if by_app { "ai" } else { "user" };
                let body = json!({ "source": source, "patch": set });
                let done = me.post(&format!("{history}/changes"), body).await;
                if done.status.is_success() {
                    self.suggested.push(Note {
                        at,
                        change: done.json()["id"].as_str().unwrap().to_owned(),
                        text,
                        also: (!by_app).then_some(who),
                    });
                }
                ("suggests", done)
            }
            61 | 62 => {
                let Some(note) = note else { return false };
                let keep = format!("{history}/changes/{}/keep", note.change);
                pasted = Some([who].into_iter().chain(note.also).collect());
                self.log.push(format!("“{}” is kept", note.text));
                ("keeps a suggestion", me.post(&keep, json!({})).await)
            }
            63 | 64 => {
                let plan = before[at].plan.as_ref().filter(|_| self.dice.coin());
                let query = plan.map_or_else(String::new, |plan| format!("?plan={}", plan.at));
                if plan.is_some() {
                    ends.push(at);
                }
                let done = me.delete(&format!("{path}{query}")).await;
                if done.status.is_success() {
                    let back = me.post(&format!("{path}/restore"), json!({})).await;
                    back.expect(200);
                }
                ("throws it away and takes it back", done)
            }
            65 => {
                (types, everywhere) = (true, true);
                let own = format!("shop{}@own.test", self.made);
                let fact = json!({ "what": "mail", "was": EXAMPLE, "now": own });
                let body = json!({ "facts": [fact] });
                let done = me.post("/sites/s/start/facts", body).await;
                self.filled = done.json()["filled"]["id"].as_str().map(str::to_owned);
                ("puts an address in everywhere", done)
            }
            66 => {
                let Some(last) = self.filled.take() else {
                    return false;
                };
                let undo = json!({ "id": last });
                let done = me.post("/sites/s/start/undo", undo).await;
                ("takes that address out again", done)
            }
            _ => {
                if kind != Kind::Post || self.things.len() > 14 {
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
        let by = match pasted {
            Some(by) => by,
            None => BTreeSet::from_iter(types.then_some(who)),
        };
        for (n, (old, new)) in before.iter().zip(&after).enumerate() {
            if (n == at || everywhere) && !by.is_empty() {
                for (place, text) in &new.draft {
                    if old.draft.get(place) != Some(text) {
                        let typed = (place.clone(), text.clone());
                        self.things[n].typed.entry(typed).or_default().extend(&by);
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
        if let Some((asked, named)) = approved.filter(|_| done) {
            let went = State {
                live: before[asked.at].live.clone(),
                ..after[asked.at].clone()
            };
            if after[asked.at].live.as_ref() != Some(&went.draft) {
                self.fail("a request was approved, and visitors see something else");
            }
            self.names_them(asked.who, asked.at, &went, &named);
            let rest = |says: &Says| {
                let mut rest = says.clone();
                rest.remove("title");
                rest
            };
            if rest(&after[asked.at].draft) != rest(&before[asked.at].draft) {
                self.fail("a request was approved, and another field changed with it");
            }
        }
        if let Some((part, from)) = section.filter(|_| done) {
            self.made_of(at, &before[at], part, &from, who).await;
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

    /// The same for a part made of blocks. They have ids of their own there.
    async fn made_of(
        &mut self,
        of: usize,
        source: &State,
        part: String,
        from: &[(String, String)],
        who: usize,
    ) {
        let mut own = Vec::new();
        texts(&self.tree(&part).await, &mut own);
        assert_eq!(own.len(), from.len());
        let places: Vec<String> = own.into_iter().map(|(id, _)| id).collect();
        self.add(Kind::Part, part, places.clone(), who).await;
        let known = self.things[of].typed.clone();
        let made = self.things.last_mut().unwrap();
        for ((old, text), new) in from.iter().zip(places) {
            let mut waits = source.waits().filter(|(place, _)| *place == old);
            let Some((_, says)) = waits.next().filter(|_| !text.is_empty()) else {
                continue;
            };
            // It has the words there, without the look they had.
            for ((place, _), by) in &mut made.typed {
                if *place == new {
                    by.clone_from(&known[&(old.clone(), says.clone())]);
                }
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
