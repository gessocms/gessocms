//! The menu around what an import brings in: the one of the old site, or one
//! that leads to the imported lists and pages.

use super::site::Current;
use super::{write, Rights};
use crate::appearance::{MenuEntry, MAX_LINKS};
use crate::import::migrate::{
    is_page_query, Action, Choices, CollectionKind, ImportBundle, ImportPlan, ListPlace, MenuItem,
    PagePlan, Status, Target, Theme,
};
use serde::Serialize;

/// Entries side by side in a menu nobody arranged. More do not fit in a header.
const SIDE_BY_SIDE: usize = 7;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub(super) struct Menu<'a> {
    /// Its name at the old site, or `None` when that had none to show.
    pub name: Option<&'a str>,
    pub links: Vec<MenuEntry>,
    /// Entries of the old menu that lead nowhere here.
    pub left_out: Vec<&'a str>,
}

/// The menu for a site after `plan` is carried out. Without links when there is
/// nothing to lead to.
pub(super) fn menu<'a>(bundle: &'a ImportBundle, plan: &'a ImportPlan) -> Menu<'a> {
    let old = bundle.menus.iter().map(|menu| {
        let mut out = Menu {
            name: Some(menu.name.trim()),
            ..Menu::default()
        };
        walk(&menu.items, 0, plan, &mut out);
        (rank(&menu.name), out)
    });
    let usable = old.filter(|(rank, menu)| *rank > 0 && !menu.links.is_empty());
    let best = usable.max_by_key(|(rank, menu)| (*rank, menu.links.len()));
    let mut menu = best.map_or_else(|| made(bundle, plan), |(_, menu)| menu);
    menu.links.truncate(MAX_LINKS);
    menu
}

/// Whether an import with these choices sets up the menu.
pub(super) fn is_wanted(
    menu: &Menu<'_>,
    choices: &Choices,
    current: &Current,
    rights: &Rights,
) -> bool {
    choices.menu && rights.look && can_have(menu, current)
}

/// Whether an import with these choices takes over the colours of the old site.
pub(super) fn is_worn(bundle: &ImportBundle, choices: &Choices, rights: &Rights) -> bool {
    choices.look && rights.look && !bundle.theme.is_empty()
}

/// Why the forms of the old site do not come in, or whether they are wanted.
pub(super) fn forms(choices: &Choices, rights: &Rights) -> Result<bool, &'static str> {
    match (choices.forms, rights.publish, rights.approval) {
        (false, _, _) => Ok(false),
        (_, false, _) => {
            Err("A form takes messages at once, so somebody who may publish has to add it.")
        }
        (_, _, true) => {
            Err("A form takes messages at once, and this site asks for approval first.")
        }
        _ => Ok(true),
    }
}

/// What to say when the font of the old site is not one that devices have.
pub(super) fn other_font(theme: &Theme) -> Option<String> {
    let mut names: Vec<&str> = theme
        .font
        .iter()
        .chain(&theme.headings)
        .map(String::as_str)
        .collect();
    names.dedup();
    (!names.is_empty()).then(|| {
        format!(
            "The old site used {}. A font like it that every device has stands in, so nothing is loaded from elsewhere. You can choose another one under Design.",
            names.join(" and ")
        )
    })
}

/// A site that has a menu gets another one only from its old site.
pub(super) fn can_have(menu: &Menu<'_>, current: &Current) -> bool {
    !menu.links.is_empty() && (current.has_no_frame || menu.name.is_some())
}

/// What to say about entries of the old menu that are not in the new one.
pub(super) fn missing(left_out: &[&str]) -> Option<String> {
    const NAMED: usize = 5;
    let mut names: Vec<String> = left_out
        .iter()
        .take(NAMED)
        .map(|label| format!("\"{}\"", MenuEntry::label(label)))
        .collect();
    if left_out.len() > NAMED {
        names.push(format!("{} more", left_out.len() - NAMED));
    }
    let last = names.pop()?;
    Some(match names.is_empty() {
        true => format!("{last} leads nowhere on this site, so it is not in the menu."),
        false => format!(
            "{} and {last} lead nowhere on this site, so they are not in the menu.",
            names.join(", ")
        ),
    })
}

/// How likely visitors saw this menu on top of the page: 0 for one that belongs
/// somewhere else.
fn rank(name: &str) -> u8 {
    let name = name.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if has(&["main", "primary", "header", "top"]) {
        return 3;
    }
    if has(&["footer", "social", "legal", "bottom", "copyright"]) {
        return 0;
    }
    match has(&["nav", "menu"]) {
        true => 2,
        false => 1,
    }
}

fn walk<'a>(items: &'a [MenuItem], depth: u8, plan: &ImportPlan, out: &mut Menu<'a>) {
    for item in items {
        let at = out.links.len();
        let is_title =
            matches!(&item.target, Target::Url(url) if url.is_empty() || url.starts_with('#'));
        let href = address(plan, &item.target);
        let label = MenuEntry::label(&item.label);
        if let (Some(href), false) = (&href, label.is_empty()) {
            out.links.push(MenuEntry {
                label: label.clone(),
                href: href.clone(),
                depth: depth.min(1),
            });
        }
        let below = depth + u8::from(href.is_some() || (is_title && depth == 0));
        walk(&item.children, below, plan, out);
        if href.is_some() {
            continue;
        }
        // An entry that only opens the ones below it leads to the first of them.
        let first = out.links.get(at).map(|l| l.href.clone());
        match first.filter(|_| is_title && depth == 0 && !label.is_empty()) {
            Some(href) => out.links.insert(
                at,
                MenuEntry {
                    label,
                    href,
                    depth: 0,
                },
            ),
            None if is_title => {
                for link in out.links.iter_mut().skip(at) {
                    link.depth = depth.min(1);
                }
            }
            None => out.left_out.push(&item.label),
        }
    }
}

/// Where a link of an old menu leads now, if anything answers there.
fn address(plan: &ImportPlan, target: &Target) -> Option<String> {
    let page = |path: &str| plan.is_answered(path).then(|| served(path));
    match target {
        Target::Page(path) if path.is_empty() => Some("/".to_owned()),
        Target::Page(path) => {
            let own = plan.pages.iter().find(|p| p.source == *path);
            page(own.map_or(path.as_str(), |p| p.path.as_str()))
        }
        Target::Item { collection, slug } => {
            let c = plan.collections.iter().find(|c| c.source == *collection)?;
            let item = c.items.iter().find(|i| i.source == *slug)?;
            page(item.address.as_deref()?.trim_matches('/'))
        }
        Target::Url(url) if url.starts_with('/') && !url.starts_with("//") => {
            plan.resolve(url).or_else(|| {
                // A page by its number that the export does not have.
                let is_numbered = is_page_query(url.split_once('?').map_or("", |(_, q)| q));
                let path = url.split(['#', '?']).next().unwrap_or(url);
                page(path.trim_matches('/')).filter(|_| !is_numbered)
            })
        }
        Target::Url(url) => url.starts_with("https://").then(|| url.clone()),
    }
}

fn served(path: &str) -> String {
    match path {
        "" => "/".to_owned(),
        path => format!("/{path}/"),
    }
}

/// Lists first, then the pages in the order they had.
fn made<'a>(bundle: &ImportBundle, plan: &ImportPlan) -> Menu<'a> {
    let mut out = Menu::default();
    let add = |label: &str, path: &str, depth: u8, out: &mut Menu<'a>| {
        let label = MenuEntry::label(label);
        if !label.is_empty() {
            out.links.push(MenuEntry {
                label,
                href: served(path),
                depth,
            });
        }
    };
    for list in plan.lists.iter().filter(|l| l.place != ListPlace::Taken) {
        let of = plan
            .collections
            .iter()
            .find(|c| c.source == list.collection);
        let of = of.filter(|c| {
            let is_public = |i: &&crate::import::migrate::ItemPlan| {
                i.status == Status::Published && i.action != Action::Skip
            };
            c.kind == CollectionKind::Posts || c.items.iter().any(|i| is_public(&i))
        });
        let own = plan.pages.iter().find(|p| p.path == list.path);
        if let Some(of) = of {
            let label = own.map_or_else(|| write::title(&of.name), |p| p.title.clone());
            add(&label, &list.path, 0, &mut out);
        }
    }
    let mut pages: Vec<(i64, &PagePlan)> = bundle
        .pages
        .iter()
        .zip(&plan.pages)
        .filter(|(_, p)| {
            p.status == Status::Published
                && p.action != Action::Skip
                && !p.source.is_empty()
                && !plan.lists.iter().any(|l| l.path == p.path)
        })
        .map(|(source, p)| (source.position, p))
        .collect();
    pages.sort_by_key(|(position, _)| *position);
    let top = pages.iter().filter(|(_, p)| !p.path.contains('/'));
    for (_, page) in top.take(SIDE_BY_SIDE.saturating_sub(out.links.len())) {
        add(&page.title, &page.path, 0, &mut out);
        let below = format!("{}/", page.path);
        for (_, child) in &pages {
            if child.path.starts_with(&below) {
                add(&child.title, &child.path, 1, &mut out);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::migrate::{self, Choices, SiteSnapshot};

    fn item(label: &str, url: &str, children: Vec<MenuItem>) -> MenuItem {
        MenuItem {
            label: label.into(),
            target: Target::Url(url.into()),
            children,
        }
    }

    fn harbour() -> ImportBundle {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/import/wordpress.xml");
        let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
        migrate::parse("wordpress.xml", file, &Default::default()).unwrap()
    }

    fn plan(bundle: &ImportBundle) -> ImportPlan {
        migrate::plan_with(bundle, &SiteSnapshot::default(), &Choices::default())
    }

    fn shown(menu: &Menu<'_>) -> Vec<String> {
        let line = |l: &MenuEntry| format!("{}{} {}", "- ".repeat(l.depth.into()), l.label, l.href);
        menu.links.iter().map(line).collect()
    }

    #[test]
    fn the_menu_of_the_header_is_taken_over() {
        let mut bundle = harbour();
        let long = "Words ".repeat(20);
        bundle.menus = vec![
            migrate::Menu {
                name: "Footer links".into(),
                items: (0..9).map(|_| item("Home", "/", vec![])).collect(),
            },
            migrate::Menu {
                name: "Main menu".into(),
                items: vec![
                    item(" Home\n", "/", vec![]),
                    item(
                        "More",
                        "#",
                        vec![
                            item(
                                "Gone",
                                "/never/was/",
                                vec![item("Shop", "https://shop.example/", vec![])],
                            ),
                            item(&long, "/", vec![item("Deep", "/", vec![])]),
                        ],
                    ),
                    item("Plain", "http://plain.example/", vec![]),
                    item("Nothing", "#", vec![]),
                ],
            },
        ];
        let plan = plan(&bundle);
        let menu = menu(&bundle, &plan);
        assert_eq!(menu.name, Some("Main menu"));
        let cut = MenuEntry::label(&long);
        assert_eq!(cut.chars().count(), 60);
        assert_eq!(
            shown(&menu),
            [
                "Home /",
                "More https://shop.example/",
                "- Shop https://shop.example/",
                &format!("- {cut} /"),
                "- Deep /",
            ]
        );
        assert_eq!(menu.left_out, ["Gone", "Plain"]);
    }

    #[test]
    fn without_a_menu_the_lists_and_pages_make_one() {
        let mut bundle = harbour();
        bundle.menus.retain(|m| rank(&m.name) == 0);
        let plan = plan(&bundle);
        let menu = menu(&bundle, &plan);
        assert_eq!(menu.name, None);
        assert!(!menu.links.is_empty());
        let public = |href: &str| {
            let path = href.trim_matches('/');
            plan.pages
                .iter()
                .any(|p| p.path == path && p.status == Status::Published)
                || plan.lists.iter().any(|l| l.path == path)
        };
        for link in &menu.links {
            assert!(public(&link.href), "{link:?}");
        }
        assert!(menu.links.iter().filter(|l| l.depth == 0).count() <= SIDE_BY_SIDE);
    }
}
