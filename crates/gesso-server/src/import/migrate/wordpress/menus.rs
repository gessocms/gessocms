//! Navigation: classic menus and the navigation block.

use super::fields::Links;
use super::RawPost;
use crate::import::migrate::assets::Assets;
use crate::import::migrate::bundle::{Menu, MenuItem, Target};
use crate::import::migrate::markup::{self, Node};
use crate::import::migrate::notes::{NoteKind, Origin};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const MAX_DEPTH: usize = 4;

pub fn read(
    posts: &[RawPost],
    links: &Links,
    titles: &BTreeMap<u64, String>,
    term_names: &BTreeMap<u64, String>,
    assets: &mut Assets,
) -> Vec<Menu> {
    let mut entries: BTreeMap<String, Vec<&RawPost>> = BTreeMap::new();
    for post in posts.iter().filter(|p| p.kind == "nav_menu_item") {
        if post.status == "draft" {
            continue;
        }
        let menu = post
            .terms
            .iter()
            .find(|(taxonomy, _, _)| taxonomy == "nav_menu")
            .map(|(_, slug, name)| if name.is_empty() { slug } else { name });
        if let Some(menu) = menu {
            entries.entry(menu.clone()).or_default().push(post);
        }
    }
    let mut menus = Vec::new();
    for (name, mut items) in entries {
        items.sort_by_key(|p| (p.order, p.id));
        assets.begin(
            Origin {
                collection: String::new(),
                id: name.clone(),
                title: format!("Menu {name}"),
            },
            None,
        );
        let ids: BTreeSet<u64> = items.iter().map(|p| p.id).collect();
        let mut children: BTreeMap<u64, Vec<&RawPost>> = BTreeMap::new();
        for item in items {
            let parent = id_of(item, "_menu_item_menu_item_parent").filter(|p| ids.contains(p));
            children.entry(parent.unwrap_or(0)).or_default().push(item);
        }
        let mut cx = Classic {
            children,
            links,
            titles,
            term_names,
            assets,
        };
        let items = cx.level(0, 0);
        if !items.is_empty() {
            menus.push(Menu { name, items });
        }
    }
    for post in posts.iter().filter(|p| p.kind == "wp_navigation") {
        assets.begin(
            Origin {
                collection: String::new(),
                id: post.id.to_string(),
                title: post.title.clone(),
            },
            None,
        );
        let comments: Vec<String> = markup::parse(&post.content)
            .into_iter()
            .filter_map(|n| match n {
                Node::Comment(c) => Some(c),
                _ => None,
            })
            .collect();
        let items = blocks(&mut comments.iter(), links, assets, 0);
        if !items.is_empty() {
            menus.push(Menu {
                name: post.title.clone(),
                items,
            });
        }
    }
    menus
}

fn id_of(post: &RawPost, key: &str) -> Option<u64> {
    post.meta(key)?.parse().ok().filter(|id| *id != 0)
}

struct Classic<'a> {
    children: BTreeMap<u64, Vec<&'a RawPost>>,
    links: &'a Links,
    titles: &'a BTreeMap<u64, String>,
    term_names: &'a BTreeMap<u64, String>,
    assets: &'a mut Assets,
}

impl<'a> Classic<'a> {
    /// The entries below `parent`. Menus that go deeper than [`MAX_DEPTH`]
    /// continue flat, in the same order.
    fn level(&mut self, parent: u64, depth: usize) -> Vec<MenuItem> {
        let items = self.below(parent);
        let mut out = Vec::new();
        if depth < MAX_DEPTH {
            for post in items {
                let children = self.level(post.id, depth + 1);
                out.extend(self.entry(post, children));
            }
            return out;
        }
        let mut waiting: Vec<&RawPost> = items.into_iter().rev().collect();
        while let Some(post) = waiting.pop() {
            out.extend(self.entry(post, Vec::new()));
            waiting.extend(self.below(post.id).into_iter().rev());
        }
        out
    }

    /// Taken out, so items that name each other as parents end there.
    fn below(&mut self, parent: u64) -> Vec<&'a RawPost> {
        self.children.remove(&parent).unwrap_or_default()
    }

    fn entry(&mut self, post: &RawPost, children: Vec<MenuItem>) -> Option<MenuItem> {
        let object = id_of(post, "_menu_item_object_id");
        let (target, name) = match post.meta("_menu_item_type") {
            Some("post_type") => (
                object.and_then(|id| self.links.posts.get(&id).cloned()),
                object.and_then(|id| self.titles.get(&id)),
            ),
            Some("taxonomy") => (
                object
                    .and_then(|id| self.links.terms.get(&id).cloned())
                    .map(|(collection, slug)| Target::Item { collection, slug }),
                object.and_then(|id| self.term_names.get(&id)),
            ),
            _ => (
                post.meta("_menu_item_url")
                    .and_then(|u| self.assets.link(u))
                    .map(Target::Url),
                None,
            ),
        };
        let label = markup::plain(&post.title);
        let label = match label.is_empty() {
            true => name.map(|n| markup::plain(n)).unwrap_or_default(),
            false => label,
        };
        if target.is_none() {
            self.assets.note(
                NoteKind::Reference,
                "menu",
                "A menu entry leads to something the export does not have.",
            );
            // `#` entries only open their submenu.
            if children.is_empty() || label.is_empty() {
                return None;
            }
        }
        Some(MenuItem {
            label,
            target: target.unwrap_or_else(|| Target::Url("#".into())),
            children,
        })
    }
}

/// `<!-- wp:navigation-link {"label":…,"id":…,"url":…} /-->` and submenus.
fn blocks<'a>(
    comments: &mut impl Iterator<Item = &'a String>,
    links: &Links,
    assets: &mut Assets,
    depth: usize,
) -> Vec<MenuItem> {
    let mut out = Vec::new();
    while let Some(comment) = comments.next() {
        if comment == "/wp:navigation-submenu" {
            break;
        }
        let submenu = comment.starts_with("wp:navigation-submenu ");
        if !submenu && !comment.starts_with("wp:navigation-link ") {
            continue;
        }
        let attrs: Value = comment
            .find('{')
            .and_then(|at| {
                serde_json::from_str(comment[at..].trim_end_matches('/').trim_end()).ok()
            })
            .unwrap_or_default();
        let children = match submenu && !comment.ends_with('/') && depth < MAX_DEPTH {
            true => blocks(comments, links, assets, depth + 1),
            false => Vec::new(),
        };
        let text = |key: &str| attrs.get(key).and_then(Value::as_str);
        let id = attrs.get("id").and_then(Value::as_u64);
        let known = id.and_then(|id| match text("kind") {
            Some("taxonomy") => {
                let (collection, slug) = links.terms.get(&id)?.clone();
                Some(Target::Item { collection, slug })
            }
            _ => links.posts.get(&id).cloned(),
        });
        let target = known.or_else(|| Some(Target::Url(assets.link(text("url")?)?)));
        if let Some(target) = target {
            out.push(MenuItem {
                label: markup::plain(text("label").unwrap_or("")),
                target,
                children,
            });
        }
    }
    out
}
