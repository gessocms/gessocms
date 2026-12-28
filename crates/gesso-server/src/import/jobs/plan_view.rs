//! The plan as the review screen shows it: totals, samples and what can be
//! chosen. Long lists are cut, their totals are not.

use super::report::{menus, planned_notes};
use super::routes::Made;
use super::site::Current;
use super::{clip, look, run, Rights};
use crate::import::migrate::{
    Action, BundleCollection, Choices, CollectionPlan, Dates, FieldMapping, FieldValue,
    ImportBundle, ImportPlan, ItemPlan, PagePlan, Publish, Status, LOCATIONS,
};
use gesso_core::content::value::{plain_text, utc_from_ms};
use gesso_db::imports::Member;
use serde_json::{json, Value};
use std::collections::HashMap;

const SAMPLES: usize = 5;
const LISTED: usize = 100;
/// All that a person may have to decide, for a hundred locations.
const DECIDED: usize = 2_000;
const SAMPLE_CHARS: usize = 120;

pub(super) fn view(
    made: &Made,
    members: &[Member],
    front: Option<&str>,
    has_address: bool,
) -> Value {
    let Made {
        bundle,
        current,
        choices,
        plan,
        rights,
    } = made;
    let pairs = plan.collections.iter().zip(&bundle.collections);
    let site = current.snapshot.collections.iter().map(|c| {
        let fields = c.fields.iter().filter(|f| f.kind.is_some());
        let fields: Vec<Value> = fields
            .map(|f| json!({ "key": f.key, "name": f.name }))
            .collect();
        json!({ "key": c.key, "name": c.name, "route": c.route, "fields": fields })
    });
    // The start page answers at / in the end, so nothing is in its way.
    let goes_live = rights.publish && !rights.approval && choices.publish == Publish::AsBefore;
    let is_front = |p: &PagePlan| {
        plan.front && goes_live && p.source.is_empty() && p.status == Status::Published
    };
    let start = plan.pages.iter().find(|p| is_front(p)).map(|p| &p.id);
    let mut conflicts = plan.conflicts.clone();
    conflicts.retain(|c| !(c.origin.collection.is_empty() && Some(&c.origin.id) == start));
    json!({
        "site": bundle.site,
        "counts": plan.counts,
        "choices": choices,
        "collections": pairs.map(|(c, source)| collection(c, source)).collect::<Vec<_>>(),
        "site_collections": site.collect::<Vec<_>>(),
        "pages": pages(&plan.pages, is_front),
        "lists": plan.lists,
        "home": plan.home,
        "can_start": plan.can_start,
        "front": plan.front,
        // Title of the start page the site has.
        "site_front": front,
        "conflicts": cut(&conflicts),
        // The report counts them together too.
        "redirects": cut(&plan.redirects.iter().chain(&plan.feeds).collect::<Vec<_>>()),
        // Lead nowhere yet: there is no feed as long as the site has no address.
        "feeds_wait": if has_address { 0 } else { plan.feeds.len() },
        "lost": cut(&plan.lost),
        "links": {
            "updated": plan.links.updated,
            "broken": plan.links.broken,
            "list": first(&plan.links.broken_list),
        },
        "files": {
            "total": plan.media.files.len(),
            "download": plan.media.download,
            "unused": plan.media.unused,
            "hosts": plan.media.hosts,
        },
        "people": people(bundle),
        "members": members,
        "menus": menus(bundle, plan),
        "menu": menu(bundle, plan, current, rights),
        "look": look_of(bundle, rights),
        "forms": forms(bundle, choices, rights),
        // What is different at one location, for a person to decide.
        "decisions": {
            "total": bundle.decisions.len(),
            "list": &bundle.decisions[..bundle.decisions.len().min(DECIDED)],
        },
        // Pages that become locations, which need an add-on.
        "locations": bundle.places.as_ref().map(|_| {
            let of = bundle.collections.iter().find(|c| c.key == LOCATIONS);
            json!({ "count": of.map_or(0, |c| c.items.len()), "on": current.has_locations })
        }),
        // Here already from an earlier import.
        "known": plan.known,
        // Drafts of the site that move.
        "aside": cut(&plan.aside),
        "scheduled": scheduled(bundle, plan),
        "comments": plan.comments,
        "notes": planned_notes(plan),
        "publish": {
            "allowed": rights.publish && !rights.approval,
            "reason": match (rights.publish, rights.approval) {
                (false, _) => Some("permission"),
                (_, true) => Some("approval"),
                _ => None,
            },
        },
        "problems": run::problems(plan, &current.snapshot),
    })
}

/// The menu the site gets, if that is chosen.
fn menu(bundle: &ImportBundle, plan: &ImportPlan, current: &Current, rights: &Rights) -> Value {
    let menu = look::menu(bundle, plan);
    json!({
        "can": rights.look && look::can_have(&menu, current),
        "reason": match (rights.look, rights.approval) {
            (true, _) => None,
            (_, true) => Some("approval"),
            _ => Some("permission"),
        },
        // Then it comes with a header, a footer and colours.
        "is_first": current.has_no_frame,
        "name": menu.name,
        "links": menu.links,
        "left_out": menu.left_out,
    })
}

/// Colours, fonts and sizes of the old site.
fn look_of(bundle: &ImportBundle, rights: &Rights) -> Value {
    let theme = &bundle.theme;
    let mut colours: Vec<&str> = [&theme.paper, &theme.ink, &theme.accent]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect();
    colours.extend(theme.colors.iter().map(|c| c.value.as_str()));
    json!({
        "can": rights.look && !theme.is_empty(),
        "reason": match (rights.look, rights.approval) {
            (true, _) => None,
            (_, true) => Some("approval"),
            _ => Some("permission"),
        },
        "colours": colours,
        "fonts": theme.font.iter().chain(&theme.headings).collect::<Vec<_>>(),
        "sizes": theme.sizes.len(),
    })
}

fn forms(bundle: &ImportBundle, choices: &Choices, rights: &Rights) -> Value {
    let wanted = Choices {
        forms: true,
        ..choices.clone()
    };
    let list = bundle
        .forms
        .iter()
        .take(LISTED)
        .map(|f| json!({ "title": f.title, "fields": f.fields.len(), "uses": f.uses }));
    json!({
        "total": bundle.forms.len(),
        "list": list.collect::<Vec<_>>(),
        "reason": look::forms(&wanted, rights).err(),
    })
}

/// How many entries were waiting for their day at the old site.
fn scheduled(bundle: &ImportBundle, plan: &ImportPlan) -> usize {
    let now = gesso_db::now_ms();
    let waits = |dates: &Dates| dates.scheduled.is_some_and(|day| day > now);
    let pages = bundle.pages.iter().zip(&plan.pages);
    let pages = pages.filter(|(p, to)| to.action.writes() && waits(&p.dates));
    let items = bundle.collections.iter().zip(&plan.collections);
    let items = items.flat_map(|(c, to)| {
        c.items
            .iter()
            .zip(&to.items)
            .map(move |(i, own)| (c, to, i, own))
    });
    pages.count()
        + items
            .filter(|(c, to, i, own)| own.action.writes() && waits(&to.dates(c, i, now)))
            .count()
}

fn first<T>(list: &[T]) -> &[T] {
    &list[..list.len().min(LISTED)]
}

fn cut<T: serde::Serialize>(list: &[T]) -> Value {
    json!({ "total": list.len(), "list": first(list) })
}

/// How many entries go where.
fn totals<'a>(entries: impl Iterator<Item = (Action, Status)> + 'a) -> Value {
    let (mut total, mut public, mut renamed) = (0, 0, 0);
    let (mut reused, mut known, mut skipped) = (0, 0, 0);
    for (action, status) in entries {
        total += 1;
        renamed += usize::from(action == Action::Rename);
        reused += usize::from(action == Action::Reuse);
        known += usize::from(action == Action::Known);
        skipped += usize::from(action == Action::Skip);
        public += usize::from(action.writes() && status == Status::Published);
    }
    json!({
        "total": total, "public": public, "renamed": renamed, "reused": reused,
        "known": known, "skipped": skipped,
    })
}

fn pages(pages: &[PagePlan], is_front: impl Fn(&PagePlan) -> bool) -> Value {
    let list = pages.iter().take(LISTED).map(|p| {
        let (path, action) = match p.path.as_str() {
            _ if is_front(p) => ("/".to_owned(), Action::Create),
            "" => ("/".to_owned(), p.action),
            path => (format!("/{path}/"), p.action),
        };
        json!({ "title": p.title, "address": path, "status": p.status, "action": action })
    });
    json!({
        "counts": totals(pages.iter().map(|p| (if is_front(p) { Action::Create } else { p.action }, p.status))),
        "list": list.collect::<Vec<_>>(),
    })
}

fn collection(plan: &CollectionPlan, source: &BundleCollection) -> Value {
    let item = |i: &ItemPlan| json!({ "title": i.title, "address": i.address, "status": i.status, "action": i.action });
    let fields = plan.fields.iter().map(|f| {
        json!({
            "source": f.source,
            "name": f.name,
            "kind": f.kind,
            "filled": f.filled,
            "target": f.target,
            "sample": sample_of(source, f),
            "options": f.options,
            "kinds": f.kinds,
            "misfits": f.misfits,
            "can_date": f.can_date,
        })
    });
    json!({
        "source": plan.source,
        "name": plan.name,
        "singular": plan.singular,
        "kind": plan.kind,
        // The file does not say which of them were public.
        "is_silent": plan.is_silent,
        "target": plan.target,
        "route": plan.route,
        "counts": totals(plan.items.iter().map(|i| (i.action, i.status))),
        "samples": plan.items.iter().take(SAMPLES).map(item).collect::<Vec<_>>(),
        "fields": fields.collect::<Vec<_>>(),
        "missing_required": plan.missing_required,
    })
}

/// The first value that says something, as it will be stored.
fn sample_of(source: &BundleCollection, field: &FieldMapping) -> String {
    let values = source.items.iter().take(200);
    let values = values.filter_map(|i| i.value(&field.source));
    let values = values.filter_map(|v| match field.kinds.len() > 1 {
        true => field.reading.read(v, field.kind),
        false => Some(v),
    });
    let mut texts = values.map(|v| text_of(&v));
    texts.find(|t| !t.is_empty()).unwrap_or_default()
}

fn text_of(value: &FieldValue) -> String {
    let name = |key: &str| {
        let path = key.split(['?', '#']).next().unwrap_or(key);
        path.rsplit('/').next().unwrap_or(path).to_owned()
    };
    let text = match value {
        FieldValue::Text(t) | FieldValue::Date(t) => t.clone(),
        FieldValue::RichText(html) => plain_text(clip(html, 4096)),
        FieldValue::Number(n) => n.to_string(),
        FieldValue::Bool(on) => if *on { "yes" } else { "no" }.to_owned(),
        FieldValue::DateTime(ms) => utc_from_ms(*ms),
        FieldValue::Media(one) => name(&one.key),
        FieldValue::Gallery(list) => list
            .iter()
            .map(|m| name(&m.key))
            .collect::<Vec<_>>()
            .join(", "),
        FieldValue::Choices(list) | FieldValue::Refs(list) => list.join(", "),
        FieldValue::Rows(rows) => {
            let row = |row: &std::collections::BTreeMap<String, FieldValue>| {
                let all: Vec<String> = row.values().map(text_of).collect();
                all.join(" ")
            };
            rows.iter().take(3).map(row).collect::<Vec<_>>().join(", ")
        }
        FieldValue::Json(v) => v.to_string(),
    };
    let short: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match short.char_indices().nth(SAMPLE_CHARS) {
        Some((at, _)) => format!("{}…", &short[..at]),
        None => short,
    }
}

/// Writers and how much each of them wrote.
fn people(bundle: &ImportBundle) -> Vec<Value> {
    let mut wrote: HashMap<&str, usize> = HashMap::new();
    for item in bundle.collections.iter().flat_map(|c| &c.items) {
        if let Some(author) = &item.author {
            *wrote.entry(author).or_default() += 1;
        }
    }
    bundle
        .authors
        .iter()
        .map(|a| {
            json!({
                "slug": a.slug, "name": a.name,
                "items": wrote.get(a.slug.as_str()).copied().unwrap_or(0),
            })
        })
        .collect()
}
