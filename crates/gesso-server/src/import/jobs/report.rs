//! What a person should know once an import is through: everything that came
//! in differently or not at all, with links to what is there now.
//!
//! What became of each single thing is in the entries.

use super::look::{self, Menu};
use crate::import::migrate::{
    Choices, Comments, ImportBundle, ImportPlan, LostAddress, MenuItem, NoteKind, Origin, Publish,
    Target,
};
use gesso_db::imports::{Entry, Outcome, Step};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Serialize)]
pub(super) struct Report<'a> {
    site: &'a str,
    site_url: Option<&'a str>,
    /// Why content that was public came in as drafts: `permission`,
    /// `approval` or `choice`.
    drafts_because: Option<&'static str>,
    notes: Vec<NoteView<'a>>,
    /// Old addresses the site cannot answer.
    lost: &'a [LostAddress],
    links: Links<'a>,
    comments: &'a Comments,
    /// The menu the import set up.
    menu: Option<Menu<'a>>,
    /// Menus of the old site that are not in use here.
    menus: Vec<MenuView<'a>>,
    /// Files of the old library nothing imported shows.
    unused_files: usize,
}

#[derive(Serialize)]
pub(super) struct NoteView<'a> {
    kind: NoteKind,
    name: &'a str,
    detail: &'a str,
    count: usize,
    items: Vec<Place<'a>>,
}

#[derive(Serialize)]
struct Links<'a> {
    updated: usize,
    broken: usize,
    list: Vec<Broken<'a>>,
}

#[derive(Serialize)]
struct Broken<'a> {
    href: &'a str,
    place: Place<'a>,
}

/// Something in the export, and what it became.
#[derive(Serialize)]
struct Place<'a> {
    title: &'a str,
    /// `item` or `page`, once it exists.
    kind: Option<Step>,
    id: Option<&'a str>,
}

#[derive(Serialize)]
pub(super) struct MenuView<'a> {
    name: &'a str,
    items: Vec<MenuLink<'a>>,
}

#[derive(Serialize)]
struct MenuLink<'a> {
    label: &'a str,
    /// New address, or the one at the other site.
    href: String,
    depth: usize,
}

/// `limit` is why the person could not publish.
pub(super) fn report<'a>(
    bundle: &'a ImportBundle,
    plan: &'a ImportPlan,
    entries: &'a [Entry],
    choices: &Choices,
    limit: Option<&'static str>,
) -> Report<'a> {
    let places = Places::new(bundle, entries);
    let has_menu = entries
        .iter()
        .any(|e| e.step == Step::Look && e.outcome == Outcome::Done);
    let menu = has_menu.then(|| look::menu(bundle, plan));
    let mut others = menus(bundle, plan);
    if let Some(taken) = menu.as_ref().and_then(|m| m.name) {
        let at = others.iter().position(|m| m.name.trim() == taken);
        at.map(|at| others.remove(at));
    }
    let because = limit.or((choices.publish == Publish::Drafts).then_some("choice"));
    Report {
        site: &bundle.site.title,
        site_url: bundle.site.url.as_deref(),
        drafts_because: because.filter(|_| plan.counts.published > 0),
        notes: notes(plan, Some(&places)),
        lost: &plan.lost,
        links: Links {
            updated: plan.links.updated,
            broken: plan.links.broken,
            list: plan
                .links
                .broken_list
                .iter()
                .map(|l| Broken {
                    href: &l.href,
                    place: places.of(&l.origin),
                })
                .collect(),
        },
        comments: &plan.comments,
        menu,
        menus: others,
        unused_files: plan.media.unused,
    }
}

/// Finds what became of an item or a page of the export.
struct Places<'a>(HashMap<(&'a str, &'a str), (Step, &'a str)>);

impl<'a> Places<'a> {
    fn new(bundle: &'a ImportBundle, entries: &'a [Entry]) -> Self {
        let made: HashMap<(Step, &str, &str), &str> = entries
            .iter()
            .filter(|e| e.outcome == Outcome::Done)
            .filter_map(|e| {
                let at = (e.step, e.collection.as_str(), e.source.as_str());
                Some((at, e.target_id.as_deref()?))
            })
            .collect();
        let mut out = HashMap::new();
        for c in &bundle.collections {
            for i in &c.items {
                if let Some(id) = made.get(&(Step::Item, c.key.as_str(), i.slug.as_str())) {
                    out.insert((c.key.as_str(), i.id.as_str()), (Step::Item, *id));
                }
            }
        }
        for p in &bundle.pages {
            if let Some(id) = made.get(&(Step::Page, "", p.path.as_str())) {
                out.insert(("", p.id.as_str()), (Step::Page, *id));
            }
        }
        Self(out)
    }

    fn of(&self, origin: &'a Origin) -> Place<'a> {
        let found = self
            .0
            .get(&(origin.collection.as_str(), origin.id.as_str()));
        Place {
            title: &origin.title,
            kind: found.map(|(kind, _)| *kind),
            id: found.map(|(_, id)| *id),
        }
    }
}

fn notes<'a>(plan: &'a ImportPlan, places: Option<&Places<'a>>) -> Vec<NoteView<'a>> {
    let place = |origin: &'a Origin| match places {
        Some(places) => places.of(origin),
        None => Place {
            title: &origin.title,
            kind: None,
            id: None,
        },
    };
    let view = plan.notes.iter().map(|n| NoteView {
        kind: n.kind,
        name: &n.name,
        detail: &n.detail,
        count: n.count,
        items: n.items.iter().map(place).collect(),
    });
    view.collect()
}

/// The same notes before anything was made.
pub(super) fn planned_notes(plan: &ImportPlan) -> Vec<NoteView<'_>> {
    notes(plan, None)
}

/// The menus of the old site and where their links lead now.
pub(super) fn menus<'a>(bundle: &'a ImportBundle, plan: &ImportPlan) -> Vec<MenuView<'a>> {
    fn walk<'a>(
        items: &'a [MenuItem],
        depth: usize,
        href: &dyn Fn(&Target) -> String,
        out: &mut Vec<MenuLink<'a>>,
    ) {
        for item in items {
            out.push(MenuLink {
                label: &item.label,
                href: href(&item.target),
                depth,
            });
            walk(&item.children, depth + 1, href, out);
        }
    }
    let href = |target: &Target| match target {
        // The start page takes the front of the site at the end.
        Target::Page(path) if path.is_empty() && plan.front => "/".to_owned(),
        Target::Page(path) => {
            let page = plan.pages.iter().find(|p| p.source == *path);
            match page.map_or(path.as_str(), |p| p.path.as_str()) {
                "" => "/".to_owned(),
                path => format!("/{path}/"),
            }
        }
        Target::Item { collection, slug } => plan
            .collections
            .iter()
            .find(|c| c.source == *collection)
            .and_then(|c| c.items.iter().find(|i| i.source == *slug)?.address.clone())
            .unwrap_or_default(),
        Target::Url(url) => url.clone(),
    };
    let menus = bundle.menus.iter().map(|menu| {
        let mut items = Vec::new();
        walk(&menu.items, 0, &href, &mut items);
        MenuView {
            name: &menu.name,
            items,
        }
    });
    menus.collect()
}
