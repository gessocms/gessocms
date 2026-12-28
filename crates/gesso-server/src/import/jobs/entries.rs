//! Everything a plan will make, one entry each, in the order it is made.

use super::day_and_time;
use super::site::Current;
use crate::import::migrate::{
    Action, BundleCollection, CollectionKind, CollectionPlan, CollectionTarget, FieldTarget,
    FieldValue, ImportBundle, ImportPlan, ItemPlan, ListPlace, Status,
};
use gesso_core::content::new_id;
use gesso_db::imports::{Entry, Live, Outcome, Step, PUBLIC, THEME};
use std::collections::{BTreeSet, HashMap};

struct List {
    entries: Vec<Entry>,
}

impl List {
    fn add(&mut self, step: Step, collection: &str, source: &str, title: &str) -> &mut Entry {
        let seq = self.entries.len();
        self.entries.push(Entry {
            seq: seq as i64 + 1,
            step,
            collection: collection.to_owned(),
            source: source.to_owned(),
            title: title.to_owned(),
            target_id: None,
            outcome: Outcome::Pending,
            live: Live::No,
            revision: None,
            detail: None,
            memo: None,
        });
        &mut self.entries[seq]
    }

    fn make(&mut self, step: Step, collection: &str, source: &str, title: &str) -> &mut Entry {
        let entry = self.add(step, collection, source, title);
        entry.target_id = Some(new_id());
        entry
    }
}

/// For what the import leaves out, because an earlier one brought it in.
const IS_KNOWN: &str = "It is here already, from an earlier import.";

#[derive(Clone, Copy)]
pub(super) struct Allowed {
    /// What was public before may go online here.
    pub publish: bool,
    /// What was waiting for its day goes online then.
    pub schedule: bool,
    /// The menu, header and footer are set up.
    pub look: bool,
    /// The colours, fonts and sizes of the old site are taken over.
    pub theme: bool,
    /// Why the forms do not come, or `None` when they do.
    pub forms: Result<bool, &'static str>,
}

pub(super) fn entries(
    bundle: &ImportBundle,
    plan: &ImportPlan,
    current: &Current,
    skip_hosts: &BTreeSet<String>,
    allowed: Allowed,
) -> Vec<Entry> {
    let mut out = List {
        entries: Vec::new(),
    };
    for c in &plan.collections {
        match &c.target {
            CollectionTarget::Skip => {}
            CollectionTarget::New(key) => {
                out.make(Step::Collection, &c.source, key, &c.name);
            }
            CollectionTarget::Existing(key) => {
                let known = current.collections.iter().find(|s| s.slug == *key);
                let title = known.map_or(&c.name, |s| &s.name);
                let entry = out.add(Step::Collection, &c.source, key, title);
                entry.target_id = known.map(|s| s.id.clone());
                entry.outcome = Outcome::Reused;
            }
        }
    }
    for c in &plan.collections {
        for f in &c.fields {
            if let FieldTarget::New { key, .. } = &f.target {
                out.make(Step::Field, &c.source, key, &f.name);
            }
        }
    }
    for file in &plan.media.files {
        let entry = out.add(Step::File, "", &file.key, &file.file_name);
        if let Some(host) = file.host.as_ref().filter(|h| skip_hosts.contains(*h)) {
            entry.outcome = Outcome::Skipped;
            entry.detail = Some(format!("You chose to leave out the files from {host}."));
        }
    }
    for form in bundle.forms.iter().filter(|_| allowed.forms != Ok(false)) {
        let entry = out.make(Step::Form, "", &form.key, &form.title);
        if let Err(why) = allowed.forms {
            entry.outcome = Outcome::Skipped;
            entry.target_id = None;
            entry.detail = Some(why.to_owned());
        }
    }
    if allowed.theme {
        out.add(Step::Look, "", THEME, "Colours and fonts");
    }
    for path in &plan.aside {
        out.add(Step::Aside, "", path, "");
    }
    let now = gesso_db::now_ms();
    let wanted = |entry: &mut Entry, status: Status, planned: Option<i64>| {
        let on_its_day = allowed.schedule && planned.is_some();
        if status == Status::Published || on_its_day {
            entry.memo = Some(PUBLIC.to_owned());
        }
        if allowed.publish && (status == Status::Published || on_its_day) {
            entry.live = Live::Wanted;
        } else if let Some(day) = planned.filter(|day| *day > now) {
            let day = day_and_time(day, &current.snapshot.zone);
            let before = entry.detail.take().map(|d| d + " ").unwrap_or_default();
            entry.detail = Some(format!(
                "{before}It is a draft. At the old site it was to go online on {day}."
            ));
        }
    };
    items(&mut out, bundle, plan, current, &wanted);
    for (page, source) in plan.pages.iter().zip(&bundle.pages) {
        let entry = out.make(Step::Page, "", &page.source, &page.title);
        match page.action {
            Action::Create => {}
            Action::Rename => entry.detail = Some(renamed(&page.source, &page.path)),
            Action::Known => {
                entry.outcome = Outcome::Skipped;
                entry.target_id = current.known_id("", &page.source);
                entry.detail = Some(IS_KNOWN.to_owned());
            }
            Action::Reuse | Action::Skip => {
                entry.outcome = Outcome::Skipped;
                entry.target_id = None;
                entry.detail = is_taken(plan, &page.id)
                    .then(|| "The site has something at this address already.".to_owned());
            }
        }
        if entry.outcome == Outcome::Pending {
            wanted(entry, page.status, source.dates.scheduled);
        }
    }
    // What shows the entries of a collection is as public as they are.
    let is_shown = |e: &&Entry| e.live == Live::Wanted || e.memo.is_some();
    let items = out.entries.iter().filter(|e| e.step == Step::Item);
    let shown: BTreeSet<String> = items
        .filter(is_shown)
        .map(|e| e.collection.clone())
        .collect();
    let show = |entry: &mut Entry, is_shown: bool| {
        if is_shown {
            entry.memo = Some(PUBLIC.to_owned());
        }
        if is_shown && allowed.publish {
            entry.live = Live::Wanted;
        }
    };
    // A plan has lists only when it was asked for layouts.
    for c in &plan.collections {
        if let (CollectionTarget::New(key), Some(_), true) = (&c.target, &c.route, plan.layouts) {
            let title = format!("{} template", c.name);
            let entry = out.make(Step::Template, &c.source, key, &title);
            show(entry, shown.contains(&c.source));
        }
    }
    for list in &plan.lists {
        let name = plan
            .collections
            .iter()
            .find(|c| c.source == list.collection)
            .map_or("", |c| c.name.as_str());
        match &list.place {
            ListPlace::New => {
                let entry = out.make(Step::List, &list.collection, &list.path, name);
                show(entry, shown.contains(&list.collection));
            }
            // Part of that page.
            ListPlace::Page(_) => {}
            ListPlace::Taken => {
                let entry = out.add(Step::List, &list.collection, &list.path, name);
                entry.outcome = Outcome::Skipped;
                entry.detail = Some(format!(
                    "The site has something at /{}/ already. To show the items there, add a list to that page.",
                    list.path
                ));
            }
        }
    }
    if let Some(path) = &plan.home {
        let title = Some(bundle.site.title.trim()).filter(|t| !t.is_empty());
        let entry = out.make(Step::Home, "", path, title.unwrap_or("Home"));
        show(entry, !shown.is_empty());
    }
    for redirect in &plan.redirects {
        out.add(Step::Redirect, "", &redirect.from, &redirect.to);
    }
    for feed in &plan.feeds {
        out.add(Step::Redirect, "", &feed.from, &feed.to);
    }
    if allowed.look {
        out.add(Step::Look, "", "", "Menu, header and footer");
    }
    if plan.front {
        out.add(Step::Front, "", "", "/");
    }
    out.entries
}

pub(super) fn renamed(from: &str, to: &str) -> String {
    match from {
        "" => format!("The start page was taken. It is at /{to}/ now."),
        from => format!("/{from}/ was taken. It is at /{to}/ now."),
    }
}

/// Whether something was in the way of a page, and it was not just left out.
fn is_taken(plan: &ImportPlan, id: &str) -> bool {
    let mut conflicts = plan.conflicts.iter();
    conflicts.any(|c| c.origin.collection.is_empty() && c.origin.id == id && c.given.is_none())
}

/// What other things point at comes first: categories, then writers, then the
/// rest, then posts.
fn order(plan: &ImportPlan) -> Vec<usize> {
    let rank = |kind: CollectionKind| match kind {
        CollectionKind::Terms => 0,
        CollectionKind::Authors => 1,
        CollectionKind::Other => 2,
        CollectionKind::Posts => 3,
    };
    let mut order: Vec<usize> = (0..plan.collections.len()).collect();
    order.sort_by_key(|i| rank(plan.collections[*i].kind));
    order
}

fn items(
    out: &mut List,
    bundle: &ImportBundle,
    plan: &ImportPlan,
    current: &Current,
    wanted: &dyn Fn(&mut Entry, Status, Option<i64>),
) {
    let now = gesso_db::now_ms();
    let order = order(plan);
    // Place of every item in the order, to find references that lead forward.
    let mut places: HashMap<(&str, &str), usize> = HashMap::new();
    for &i in &order {
        let c = &plan.collections[i];
        for item in &c.items {
            places.insert((&c.source, &item.source), places.len());
        }
    }
    let mut later = Vec::new();
    for &i in &order {
        let (c, source) = (&plan.collections[i], &bundle.collections[i]);
        let Some(target) = c.target.key() else {
            continue;
        };
        for (item, plan_of) in source.items.iter().zip(&c.items) {
            let known = || {
                let key = (target.to_owned(), plan_of.slug.clone());
                current.items.get(&key).cloned()
            };
            let entry = out.make(Step::Item, &c.source, &plan_of.source, &plan_of.title);
            match plan_of.action {
                Action::Create => {}
                Action::Rename => entry.detail = Some(moved(c, plan_of)),
                Action::Known => {
                    entry.outcome = Outcome::Skipped;
                    entry.target_id = known();
                    entry.detail = Some(IS_KNOWN.to_owned());
                }
                Action::Reuse => {
                    entry.outcome = Outcome::Reused;
                    entry.target_id = known();
                }
                Action::Skip => {
                    entry.outcome = Outcome::Skipped;
                    entry.target_id = known();
                    entry.detail = Some("The site has something at this address already.".into());
                }
            }
            if entry.outcome != Outcome::Pending {
                continue;
            }
            wanted(entry, plan_of.status, c.dates(source, item, now).scheduled);
            let id = entry.target_id.clone();
            let own = places
                .get(&(c.source.as_str(), item.slug.as_str()))
                .copied();
            if leads_forward(c, source, item, &places, own.unwrap_or(0)) {
                later.push((c.source.as_str(), &plan_of.source, &plan_of.title, id));
            }
        }
    }
    for (collection, source, title, id) in later {
        out.add(Step::Link, collection, source, title).target_id = id;
    }
}

fn moved(c: &CollectionPlan, item: &ItemPlan) -> String {
    match &c.route {
        Some(route) => renamed(
            &format!("{route}/{}", item.source),
            &format!("{route}/{}", item.slug),
        ),
        None => format!(
            "\"{}\" was taken. It is \"{}\" now.",
            item.source, item.slug
        ),
    }
}

/// Whether an item points at one that is made after it, or at itself.
fn leads_forward(
    plan: &CollectionPlan,
    collection: &BundleCollection,
    item: &crate::import::migrate::BundleItem,
    places: &HashMap<(&str, &str), usize>,
    own: usize,
) -> bool {
    plan.fields.iter().any(|f| {
        if f.target == FieldTarget::Skip {
            return false;
        }
        let spec = collection.fields.iter().find(|s| s.key == f.source);
        let Some(target) = spec.and_then(|s| s.target.as_deref()) else {
            return false;
        };
        match item.value(&f.source) {
            Some(FieldValue::Refs(slugs)) => slugs
                .iter()
                .filter_map(|slug| places.get(&(target, slug.as_str())))
                .any(|place| *place >= own),
            _ => false,
        }
    })
}
