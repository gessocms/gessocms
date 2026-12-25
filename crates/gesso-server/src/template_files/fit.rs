//! Making room for a template on one site: what has the name of something else
//! there gets another one, and everything in the file that refers to it follows.

use super::{Refused, TemplateFile};
use crate::templates::{TemplateField, TemplateNode};
use gesso_core::blocks::{self, is_name, Looks};
use gesso_core::content::{address, Shape, SubField};
use gesso_core::design::{Design, Group};
use gesso_core::parts::SHARED;
use gesso_db::DbError;
use serde_json::{Map, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, HashMap, HashSet};

/// What the site has already.
pub(super) struct Site {
    pub id: String,
    pub design: Design,
    pub shapes: Vec<Shape>,
}

/// Fit `file` to the site. Answers with the design the site needs for it: its
/// own names, those of the file, and the built-in ones the file changed when
/// `look` is taken over as well.
pub(super) async fn fit(
    conn: &mut SqliteConnection,
    site: &Site,
    file: &mut TemplateFile,
    look: bool,
) -> Result<Design, crate::http::wire::Fail> {
    file.design
        .check(&Design::default())
        .map_err(Refused::new)?;
    let design = add_design(&site.design, file, look);
    design.check(&site.design).map_err(Refused::new)?;
    collections(&site.shapes, file);
    paths(conn, site, file).await?;
    Ok(design)
}

/// A name nobody has yet: `sand`, `sand-2`, `sand-3`.
fn free(id: &str, taken: impl Fn(&str) -> bool, valid: impl Fn(&str) -> bool) -> String {
    if !taken(id) {
        return id.to_owned();
    }
    let mut base = id;
    loop {
        for n in 2..1000 {
            let name = format!("{base}-{n}");
            if valid(&name) && !taken(&name) {
                return name;
            }
        }
        // It was too long for a number behind it.
        base = match base.char_indices().next_back() {
            Some((at, _)) if at > 0 => base[..at].trim_end_matches('-'),
            _ => "own",
        };
    }
}

fn add_design(site: &Design, file: &mut TemplateFile, look: bool) -> Design {
    let own = std::mem::take(&mut file.design);
    let mut next = site.clone();
    if look {
        next.dark = own.dark;
    }
    let mut variables = HashMap::new();
    for group in Group::ALL {
        let built_in = Design::built_in().names(group);
        for mut name in own.names(group).iter().cloned() {
            // A gradient or a shadow refers to colors, which come first.
            if let Some(css) = &mut name.value {
                *css = rename_variables(css, &variables);
            }
            let there = site.names(group).iter().find(|n| n.id == name.id);
            let own_names = next.names_mut(group);
            if built_in.iter().any(|n| n.id == name.id) {
                if look {
                    own_names.retain(|n| n.id != name.id);
                    own_names.push(name);
                }
                continue;
            }
            if there.is_some_and(|n| (&n.value, &n.dark) == (&name.value, &name.dark)) {
                continue;
            }
            let taken = |id: &str| {
                let all = own_names.iter().chain(own.names(group)).chain(built_in);
                there.is_some() && all.into_iter().any(|n| n.id == id)
            };
            let id = free(&name.id, taken, is_name);
            if id != name.id {
                variables.insert(group.variable(&name.id), group.variable(&id));
                name.id = id;
            }
            own_names.push(name);
        }
    }
    let mut renamed = BTreeMap::new();
    for family in Looks::ALL {
        for mut style in own.looks(family).iter().cloned() {
            for css in style.style.values_mut() {
                *css = rename_variables(css, &variables);
            }
            let there = next.look(family, &style.id).cloned();
            // Text and button styles share their ids, because a block only says the id.
            let other = match family {
                Looks::Text => Looks::Button,
                Looks::Button => Looks::Text,
                Looks::Block => Looks::Block,
            };
            let clash = family != other && next.look(other, &style.id).is_some();
            if Design::built_in().look(family, &style.id).is_some() {
                if look {
                    let own_looks = next.looks_mut(family);
                    own_looks.retain(|l| l.id != style.id);
                    own_looks.push(style);
                }
                continue;
            }
            if there.as_ref().is_some_and(|l| l.style == style.style) {
                continue;
            }
            let taken = |id: &str| {
                let used = |design: &Design| {
                    design.look(family, id).is_some() || design.look(other, id).is_some()
                };
                (there.is_some() || clash) && (used(&next) || used(&own))
            };
            let id = free(&style.id, taken, is_name);
            if id != style.id {
                renamed.insert((family, style.id.clone()), id.clone());
                style.id = id;
            }
            next.looks_mut(family).push(style);
        }
    }
    if !variables.is_empty() || !renamed.is_empty() {
        each_tree(file, &mut |node| {
            let (kind, _) = gesso_core::changes::block_kind(&node.kind);
            let family = blocks::block(kind).and_then(|block| block.looks);
            let style = |style: &mut Map<String, Value>| {
                for css in style.values_mut() {
                    if let Value::String(css) = css {
                        *css = rename_variables(css, &variables);
                    }
                }
            };
            let worn = |props: &mut Map<String, Value>| {
                if let Some((family, Value::String(id))) = family.zip(props.get_mut("look")) {
                    if let Some(next) = renamed.get(&(family, id.clone())) {
                        id.clone_from(next);
                    }
                }
                if let Some(Value::String(ids)) = props.get_mut("classes") {
                    let next = |id: &str| renamed.get(&(Looks::Block, id.to_owned())).cloned();
                    let all = ids.split(' ').map(|id| next(id).unwrap_or(id.into()));
                    *ids = all.collect::<Vec<String>>().join(" ");
                }
            };
            style(&mut node.style);
            worn(&mut node.props);
            // The other looks of a shared part use the same names.
            let looks = node.props.get_mut(SHARED).and_then(|s| s.get_mut("looks"));
            let looks = looks.and_then(Value::as_object_mut).into_iter();
            for look in looks
                .flat_map(Map::values_mut)
                .filter_map(Value::as_object_mut)
            {
                worn(look);
                look.get_mut("style")
                    .and_then(Value::as_object_mut)
                    .map(style);
            }
        });
    }
    next
}

/// `css` with the names of the theme it refers to replaced, all at once.
fn rename_variables(css: &str, to: &HashMap<String, String>) -> String {
    const START: &str = "--site-";
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(at) = rest.find(START) {
        let (before, from) = rest.split_at(at);
        let end = from
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(from.len());
        let (name, after) = from.split_at(end);
        out.push_str(before);
        out.push_str(to.get(name).map_or(name, String::as_str));
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Content types the site has already, with every field that the template
/// needs, are used as they are. Others with the same name get a new one.
fn collections(shapes: &[Shape], file: &mut TemplateFile) {
    let mut names: HashMap<String, String> = HashMap::new();
    let mut taken: HashSet<String> = shapes.iter().map(|s| s.collection.slug.clone()).collect();
    taken.extend(file.collections.iter().map(|c| c.slug.clone()));
    file.collections.retain_mut(|collection| {
        let Some(there) = shapes
            .iter()
            .find(|shape| shape.collection.slug == collection.slug)
        else {
            return true;
        };
        let has = |field: &TemplateField| {
            there
                .fields
                .iter()
                .any(|f| f.key == field.key && f.field_type.as_str() == field.field_type)
        };
        if collection.fields.iter().all(has) {
            return false;
        }
        let valid = |slug: &str| slug.len() <= gesso_core::content::MAX_SLUG_LEN;
        let slug = free(&collection.slug, |slug| taken.contains(slug), valid);
        taken.insert(slug.clone());
        names.insert(std::mem::replace(&mut collection.slug, slug.clone()), slug);
        true
    });
    if names.is_empty() {
        return;
    }
    fn sub(fields: &mut [SubField], names: &HashMap<String, String>) {
        for field in fields {
            rename(field.options.collection.as_mut(), names);
            sub(&mut field.options.fields, names);
        }
    }
    fn rename(slug: Option<&mut String>, names: &HashMap<String, String>) {
        if let Some(slug) = slug {
            if let Some(next) = names.get(slug) {
                slug.clone_from(next);
            }
        }
    }
    fn items(value: &mut Value, names: &HashMap<String, String>) {
        match value {
            Value::String(text) => {
                let item = text.strip_prefix("{item:").and_then(|t| t.split_once('/'));
                let next = item.and_then(|(slug, rest)| Some((names.get(slug)?, rest)));
                if let Some((slug, rest)) = next {
                    *text = format!("{{item:{slug}/{rest}");
                }
            }
            Value::Array(all) => all.iter_mut().for_each(|value| items(value, names)),
            Value::Object(map) => map.values_mut().for_each(|value| items(value, names)),
            _ => {}
        }
    }
    for collection in &mut file.collections {
        for field in &mut collection.fields {
            rename(field.options.collection.as_mut(), &names);
            sub(&mut field.options.fields, &names);
        }
        for item in &mut collection.items {
            item.data
                .values_mut()
                .for_each(|value| items(value, &names));
        }
    }
    each_tree(file, &mut |node| {
        rename(node.binding.as_mut().map(|b| &mut b.collection), &names);
    });
}

/// Give every page and every route an address that is free, and let links
/// inside the template follow.
async fn paths(
    conn: &mut SqliteConnection,
    site: &Site,
    file: &mut TemplateFile,
) -> Result<(), DbError> {
    // A type without entries has no address in the way yet, but its route.
    let routes = site.shapes.iter();
    let routes = routes.filter_map(|shape| shape.collection.route.clone());
    let mut routes: HashSet<String> = routes.collect();
    // A page may stand at the address of a route: it is often the list.
    let mut pages = HashSet::new();
    let mut moved = Moved::default();
    for collection in &mut file.collections {
        let Some(route) = &mut collection.route else {
            continue;
        };
        if address::validate_route(route).is_err() {
            continue; // Refused with its reason when it is built.
        }
        let next = free_path(conn, &site.id, route, &mut routes).await?;
        if address::validate_route(&next).is_ok() && next != *route {
            let old = std::mem::replace(route, next.clone());
            moved.routes.insert(old, next);
        }
    }
    for page in &mut file.pages {
        let base = match page.slug.as_str() {
            "" => address::slug_or(&page.title, "home"),
            slug if address::validate_path(slug, false).is_err() => continue,
            slug => slug.to_owned(),
        };
        let next = free_path(conn, &site.id, &base, &mut pages).await?;
        if next != page.slug {
            let old = std::mem::replace(&mut page.slug, next.clone());
            moved.pages.insert(old, next);
        }
    }
    if moved.pages.is_empty() && moved.routes.is_empty() {
        return Ok(());
    }
    if let Some(look) = &mut file.look {
        look.links_mut().for_each(|href| moved.follow(href));
    }
    for item in file.collections.iter_mut().flat_map(|c| &mut c.items) {
        item.data.values_mut().for_each(|value| moved.texts(value));
    }
    each_tree(file, &mut |node| {
        for (key, value) in &mut node.props {
            moved.prop(key, value);
        }
        if let Some(text) = &mut node.text {
            moved.text(text);
        }
    });
    Ok(())
}

async fn free_path(
    conn: &mut SqliteConnection,
    site: &str,
    base: &str,
    taken: &mut HashSet<String>,
) -> Result<String, DbError> {
    let mut path = gesso_db::addresses::free_path_in(conn, site, base).await?;
    let mut n = 1;
    while !taken.insert(path.clone()) {
        n += 1;
        path = gesso_db::addresses::free_path_in(conn, site, &format!("{base}-{n}")).await?;
    }
    Ok(path)
}

/// Addresses inside the template, before and after.
#[derive(Default)]
struct Moved {
    pages: BTreeMap<String, String>,
    routes: BTreeMap<String, String>,
}

impl Moved {
    fn follow(&self, href: &mut String) {
        let Some(rest) = href.strip_prefix('/').filter(|rest| !rest.starts_with('/')) else {
            return;
        };
        let end = rest.find(['#', '?']).unwrap_or(rest.len());
        let (path, tail) = rest.split_at(end);
        let bare = path.trim_end_matches('/');
        let next = match self.pages.get(bare) {
            Some(next) => next.clone(),
            None => {
                let under = self.routes.iter().find_map(|(old, new)| {
                    let below = bare.strip_prefix(old.as_str())?;
                    (below.is_empty() || below.starts_with('/')).then(|| format!("{new}{below}"))
                });
                match under {
                    Some(next) => next,
                    None => return,
                }
            }
        };
        let slash = if path.ends_with('/') && !next.is_empty() {
            "/"
        } else {
            ""
        };
        *href = format!("/{next}{slash}{tail}");
    }

    fn prop(&self, key: &str, value: &mut Value) {
        match value {
            Value::String(href) if key == "href" => self.follow(href),
            Value::Object(own) => own.iter_mut().for_each(|(key, v)| self.prop(key, v)),
            other => self.texts(other),
        }
    }

    fn texts(&self, value: &mut Value) {
        match value {
            Value::String(text) => self.text(text),
            Value::Array(all) => all.iter_mut().for_each(|value| self.texts(value)),
            Value::Object(map) => map.values_mut().for_each(|value| self.texts(value)),
            _ => {}
        }
    }

    /// The links in a formatted text.
    fn text(&self, text: &mut String) {
        const HREF: &str = "href=\"";
        if !text.contains(HREF) {
            return;
        }
        let mut out = String::with_capacity(text.len());
        let mut rest = text.as_str();
        while let Some(at) = rest.find(HREF) {
            let (before, from) = rest.split_at(at + HREF.len());
            let end = from.find('"').unwrap_or(from.len());
            let mut href = from[..end].to_owned();
            self.follow(&mut href);
            out.push_str(before);
            out.push_str(&href);
            rest = &from[end..];
        }
        out.push_str(rest);
        *text = out;
    }
}

/// Every block of the file: of its pages, parts and layouts.
fn each_tree(file: &mut TemplateFile, change: &mut dyn FnMut(&mut TemplateNode)) {
    fn walk(node: &mut TemplateNode, change: &mut dyn FnMut(&mut TemplateNode)) {
        change(node);
        for child in &mut node.children {
            walk(child, change);
        }
    }
    let layouts = file
        .collections
        .iter_mut()
        .filter_map(|c| c.template.as_mut());
    let trees = (file.pages.iter_mut().map(|page| &mut page.tree))
        .chain(file.parts.iter_mut().map(|part| &mut part.tree))
        .chain(layouts.map(|layout| &mut layout.tree));
    for tree in trees {
        walk(tree, change);
    }
}
