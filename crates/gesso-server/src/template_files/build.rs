//! From what a file says to what a site stores. Every block is made again with
//! a new id and only from what an edit could have put there. What would load
//! something from another host, or points at something that is not in the file,
//! is left out and named.

use super::fit::Site;
use super::open::{name_ok, Opened, Picture};
use super::{Left, Notes, Refused, TemplateFile, TemplatePart};
use crate::appearance::StarterLook;
use crate::templates::{self, TemplateCollection, TemplateForm, TemplateItem, TemplateNode};
use gesso_core::blocks::{self, Looks, PropType};
use gesso_core::changes::{self, block_kind, check_page, looks_like_href, to_stored};
use gesso_core::content::{
    new_id, part_slug, template_slug, value, Collection, Field, FieldOptions, FieldType, Item,
    ItemStatus, Page, MAX_NAME_LEN, PUBLISHED_AT,
};
use gesso_core::design::Design;
use gesso_core::{addons, names, parts};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// A template that is ready to be stored. Nothing of it is online.
pub(super) struct Built {
    pub look: Option<StarterLook>,
    pub pictures: BTreeMap<String, Picture>,
    pub forms: Vec<TemplateForm>,
    pub parts: Vec<Page>,
    pub collections: Vec<(Collection, Vec<Field>)>,
    pub items: Vec<Item>,
    /// Id of a content type, and the page that lays out its entries.
    pub layouts: Vec<(String, Page)>,
    pub pages: Vec<Page>,
    /// Hosts, mail addresses and phone numbers that its links lead to.
    pub leads_to: BTreeSet<String>,
    /// Hosts of what its pages embed.
    pub shows: BTreeSet<String>,
}

/// `design` is what the site has once the template is on it.
pub(super) fn build(
    opened: Opened,
    site: &Site,
    design: &Design,
    notes: &mut Notes,
) -> Result<Built, Refused> {
    let Opened { file, pictures } = opened;
    let TemplateFile {
        look,
        forms,
        parts,
        collections,
        pages,
        ..
    } = file;
    let mut made = Builder {
        site,
        design,
        pictures: &pictures,
        forms: HashMap::new(),
        parts: HashMap::new(),
        notes,
        leads_to: BTreeSet::new(),
        shows: BTreeSet::new(),
    };
    let look = look.map(|look| made.look(look)).transpose()?;
    let forms = forms
        .into_iter()
        .map(|form| made.form(form))
        .collect::<Result<Vec<_>, _>>()?;
    let parts = parts
        .into_iter()
        .map(|part| made.part(part))
        .collect::<Result<Vec<_>, _>>()?;
    let nesting = parts
        .iter()
        .map(|part| (part.id.clone(), parts::used(&part.tree, &part.seo)));
    let nesting: parts::Nesting = nesting.collect();
    for part in &parts {
        parts::check_nesting(&nesting, &part.id).map_err(|_| {
            Refused::at(&part.title, "too many shared parts stand inside each other")
        })?;
    }
    let mut out_collections = Vec::with_capacity(collections.len());
    let mut slugs = HashSet::new();
    for spec in &collections {
        if !slugs.insert(spec.slug.as_str()) {
            return Err(Refused::at(&spec.name, "there are two with this name"));
        }
        out_collections.push(made.collection(spec)?);
    }
    let ids = item_ids(&collections)?;
    let mut items = Vec::new();
    let mut layouts = Vec::new();
    for (spec, (collection, fields)) in collections.iter().zip(&out_collections) {
        for item in &spec.items {
            items.push(made.item(spec, item, &collection.id, fields, &ids)?);
        }
        if let Some(layout) = &spec.template {
            let id = new_id();
            let slug = template_slug(&id);
            let page = made.page(id, slug, &layout.title, &layout.seo, &layout.tree)?;
            layouts.push((collection.id.clone(), page));
        }
    }
    let mut out_pages = Vec::with_capacity(pages.len());
    let mut slugs = HashSet::new();
    for page in pages {
        if gesso_core::content::validate_path(&page.slug, true).is_err()
            || !slugs.insert(page.slug.clone())
        {
            return Err(Refused::at(&page.title, "its address is not valid"));
        }
        out_pages.push(made.page(new_id(), page.slug, &page.title, &page.seo, &page.tree)?);
    }
    let (leads_to, shows) = (made.leads_to, made.shows);
    let whole = |page: &Page| {
        let tree = serde_json::to_value(&page.tree).unwrap_or_default();
        changes::part_tree(&tree, &page.seo)
    };
    let by_id: parts::Parts = (parts.iter())
        .map(|part| (part.id.clone(), whole(part)))
        .collect();
    let layouts_and_pages = layouts.iter().map(|(_, layout)| layout).chain(&out_pages);
    for page in parts.iter().chain(layouts_and_pages) {
        if parts::too_large(&whole(page), &Map::new(), &by_id).is_some() {
            let why = "its shared parts make it larger than a page can be";
            return Err(Refused::at(&page.title, why));
        }
    }
    Ok(Built {
        look,
        pictures,
        forms,
        parts,
        collections: out_collections,
        items,
        layouts,
        pages: out_pages,
        leads_to,
        shows,
    })
}

/// `people/ann` → a new id for that entry.
fn item_ids(collections: &[TemplateCollection]) -> Result<HashMap<String, String>, Refused> {
    let mut ids = HashMap::new();
    for collection in collections {
        for item in &collection.items {
            let name = format!("{}/{}", collection.slug, item.slug);
            if ids.insert(name, new_id()).is_some() {
                let why = "two of its entries have the same address";
                return Err(Refused::at(&collection.name, why));
            }
        }
    }
    Ok(ids)
}

struct Builder<'a> {
    site: &'a Site,
    design: &'a Design,
    pictures: &'a BTreeMap<String, Picture>,
    forms: HashMap<String, String>,
    parts: HashMap<String, Part>,
    notes: &'a mut Notes,
    leads_to: BTreeSet<String>,
    shows: BTreeSet<String>,
}

struct Part {
    id: String,
    /// Its blocks by the ids they have in the file. True for formatted text.
    blocks: HashMap<String, (String, bool)>,
}

/// The tree a block is made for.
struct Tree {
    blocks: HashMap<String, (String, bool)>,
    /// Of a shared part, which can have several looks.
    part: bool,
}

impl Builder<'_> {
    fn look(&mut self, mut look: StarterLook) -> Result<StarterLook, Refused> {
        if look.take_logo() {
            self.notes.add(Left::Logo, "");
        }
        if look.take_words() {
            self.notes.add(Left::Menu, "");
        }
        if !look.valid() {
            return Err(Refused::new("The look of this template is not valid."));
        }
        Ok(look)
    }

    fn form(&mut self, mut form: TemplateForm) -> Result<TemplateForm, Refused> {
        let bad = |why: &str| Refused::at(&form.title, why);
        if !name_ok(&form.id) || self.forms.contains_key(&form.id) {
            return Err(bad("its name in the file is not valid"));
        }
        let title = names::clean(&form.title).filter(|title| title.chars().count() <= 100);
        let Some(title) = title else {
            return Err(bad("its name is not valid"));
        };
        if !(1..=crate::forms::MAX_FIELDS).contains(&form.fields.len()) {
            return Err(bad("a form has 1 to 30 fields"));
        }
        for field in &mut form.fields {
            field.label = names::clean(&field.label).unwrap_or_default();
            for option in &mut field.options {
                *option = names::clean(option).unwrap_or_default();
            }
            field
                .validate_definition()
                .map_err(|(_, why)| Refused::at(&title, why.trim_end_matches('.')))?;
        }
        let id = new_id();
        self.forms.insert(form.id, id.clone());
        Ok(TemplateForm {
            id,
            title,
            fields: form.fields,
        })
    }

    fn part(&mut self, part: TemplatePart) -> Result<Page, Refused> {
        if !name_ok(&part.id) || self.parts.contains_key(&part.id) {
            let why = "its name in the file is not valid";
            return Err(Refused::at(&part.title, why));
        }
        let id = new_id();
        let mut tree = Tree {
            blocks: HashMap::new(),
            part: true,
        };
        let page = self.tree(id.clone(), &part.title, &part.tree, &mut tree)?;
        let page = Page {
            slug: part_slug(&id),
            ..page
        };
        page.validate()
            .map_err(|e| Refused::at(&part.title, &e.to_string()))?;
        let blocks = tree.blocks;
        self.parts.insert(part.id, Part { id, blocks });
        Ok(page)
    }

    fn page(
        &mut self,
        id: String,
        slug: String,
        title: &str,
        seo: &Map<String, Value>,
        tree: &TemplateNode,
    ) -> Result<Page, Refused> {
        let mut blocks = Tree {
            blocks: HashMap::new(),
            part: false,
        };
        let mut page = self.tree(id, title, tree, &mut blocks)?;
        page.slug = slug;
        for (key, max) in SEO {
            let text = seo.get(*key).and_then(Value::as_str);
            let text = text.and_then(names::clean);
            if let Some(text) = text.filter(|text| text.chars().count() <= *max) {
                page.seo.insert((*key).into(), text.into());
            }
        }
        page.validate()
            .map_err(|e| Refused::at(title, &e.to_string()))?;
        Ok(page)
    }

    /// A page without its address and settings.
    fn tree(
        &mut self,
        id: String,
        title: &str,
        root: &TemplateNode,
        tree: &mut Tree,
    ) -> Result<Page, Refused> {
        let name = names::clean(title)
            .filter(|name| name.len() <= MAX_NAME_LEN)
            .ok_or_else(|| Refused::at(title, "its name is not valid"))?;
        let bad = |why: String| Refused::at(&name, &why);
        let mut page = changes::Node {
            id: id.clone(),
            kind: "page".into(),
            props: BTreeMap::new(),
            style: BTreeMap::new(),
            content: None,
            binding: None,
            children: Vec::new(),
        };
        let blocks: &[TemplateNode] = if root.kind == "page" {
            page.style = style(&root.style);
            if let Some(looks) = root.props.get(parts::VARIANTS).filter(|_| tree.part) {
                let looks = self.names_in(looks.clone());
                page.props.insert(parts::VARIANTS.into(), looks);
            }
            &root.children
        } else {
            std::slice::from_ref(root)
        };
        for block in blocks {
            page.children
                .extend(self.block(block, 1, tree).map_err(bad)?);
        }
        check_page(&page).map_err(|e| bad(e.to_string()))?;
        self.names_known(&page).map_err(bad)?;
        let (tree, seo) = to_stored(&page);
        Ok(Page {
            id,
            site_id: self.site.id.clone(),
            slug: String::new(),
            title: name.clone(),
            tree,
            seo,
            updated_at: 0,
        })
    }

    /// `None` for a block that is nothing without what was left out.
    fn block(
        &mut self,
        node: &TemplateNode,
        depth: usize,
        tree: &mut Tree,
    ) -> Result<Option<changes::Node>, String> {
        if depth > changes::MAX_DEPTH {
            return Err("its blocks stand too deep inside each other".into());
        }
        let (kind, rich) = block_kind(&node.kind);
        let Some(block) = blocks::block(kind) else {
            let kind: String = names::plain(kind).chars().take(40).collect();
            return Err(format!("this version of Gesso has no block “{kind}”"));
        };
        let rich = rich || node.props.get("rich") == Some(&Value::Bool(true));
        let id = new_id();
        let known = (id.clone(), rich);
        if node.id.is_empty() || tree.blocks.insert(node.id.clone(), known).is_some() {
            return Err("two of its blocks have the same id".into());
        }
        let text = blocks::text_prop(kind);
        let mut given: BTreeMap<&str, &Value> = BTreeMap::new();
        for (key, value) in &node.props {
            let key = if key == "text" { text } else { key };
            given.insert(key, value);
        }
        let words = node.text.clone().map(Value::from);
        if let Some(words) = &words {
            given.insert(text, words);
        }
        let mut props = BTreeMap::new();
        for (key, value) in given {
            let Some(prop) = blocks::prop(kind, key) else {
                let key: String = names::plain(key).chars().take(40).collect();
                return Err(format!("“{kind}” has no setting “{key}”"));
            };
            if let Some(value) = self.prop(kind, prop.kind, value, rich) {
                props.insert(key.to_owned(), value);
            }
        }
        if rich && block.props.contains_key("rich") {
            props.insert("rich".into(), Value::Bool(true));
        }
        let named = |what: &str, name| kind == what && !props.contains_key(name);
        if named(parts::KIND, "part") || named(addons::KIND, addons::BLOCK) {
            return Ok(None);
        }
        let mut children = Vec::with_capacity(node.children.len());
        for child in &node.children {
            children.extend(self.block(child, depth + 1, tree)?);
        }
        Ok(Some(changes::Node {
            id,
            kind: kind.into(),
            props,
            style: style(&node.style),
            content: None,
            binding: node.binding.clone(),
            children,
        }))
    }

    /// A value as the site stores it, or `None` when it is left out. What is
    /// passed on unchanged is checked with the finished page.
    fn prop(&mut self, kind: &str, of: PropType, value: &Value, rich: bool) -> Option<Value> {
        let text = value.as_str();
        match of {
            PropType::Text if rich => text.map(|text| self.rich(text).into()),
            PropType::Text => text.map(|text| names::plain(text).into()),
            PropType::Picture => self.picture(text?).map(|picture| picture.src().into()),
            PropType::Url if kind == "embed" => {
                let href = text?;
                if gesso_render::parse_embed(href).is_none() {
                    self.notes.add(Left::Embed, href);
                    return None;
                }
                self.shows.extend(leads_to(href));
                Some(href.into())
            }
            PropType::Url => self.link(text?).map(Value::from),
            PropType::Look => {
                let id = text?;
                let family = blocks::block(kind).and_then(|block| block.looks)?;
                if self.design.look(family, id).is_none() {
                    self.notes.add(Left::Style, id);
                    return None;
                }
                Some(id.into())
            }
            PropType::Form => {
                let name = text?;
                let id = name.strip_prefix("form:").and_then(|n| self.forms.get(n));
                if id.is_none() {
                    self.notes.add(Left::Form, name);
                }
                id.map(|id| id.as_str().into())
            }
            PropType::Part => {
                let name = text?;
                let part = name.strip_prefix("part:").and_then(|n| self.parts.get(n));
                match part {
                    // Only those before it in the file, so none stands in itself.
                    Some(part) => Some(part.id.as_str().into()),
                    None => {
                        self.notes.add(Left::Part, name);
                        None
                    }
                }
            }
            // Ids in it are those of the part, which `own` puts in place.
            PropType::Own => Some(self.own(value)),
            PropType::Addon => {
                let name = text?;
                if self.site.addons.get(name).is_none() {
                    self.notes.add(Left::Addon, name);
                    return None;
                }
                Some(name.into())
            }
            PropType::Fields => {
                let mut value = value.clone();
                addons::rewrite(&mut value, &mut |key, text| match key {
                    "src" => self.picture(text).map(Picture::src),
                    "href" => self.link(text),
                    _ => Some(names::plain(text)),
                });
                Some(value)
            }
            PropType::Classes => self.classes(text?).map(Value::from),
            PropType::Shared => Some(self.shared(kind, value)),
            _ => Some(value.clone()),
        }
    }

    /// What a page says differently in a shared part, by the new ids of its
    /// blocks. The ids of a file are only unique within a part.
    fn own(&mut self, value: &Value) -> Value {
        let mut out = Map::new();
        for (key, own) in value.as_object().into_iter().flatten() {
            let Some((id, rich)) = self.own_block(key) else {
                continue;
            };
            let mut says = Map::new();
            for (key, value) in own.as_object().into_iter().flatten() {
                if key == "hidden" {
                    says.insert(key.clone(), value.clone());
                }
                let Some(text) = value.as_str() else { continue };
                let value = match key.as_str() {
                    "text" if rich => Some(self.rich(text)),
                    "text" | "alt" => Some(names::plain(text)),
                    "href" => self.link(text),
                    "src" => self.picture(text).map(Picture::src),
                    _ => None,
                };
                if let Some(value) = value {
                    says.insert(key.clone(), value.into());
                }
            }
            out.insert(id, says.into());
        }
        out.into()
    }

    /// The block that `call/3` stands for, and whether it has formatted text.
    /// In a part inside the part it is `foot/2.call/3`.
    fn own_block(&self, key: &str) -> Option<(String, bool)> {
        let find = |key: &str| {
            let (part, block) = key.split_once('/')?;
            self.parts.get(part)?.blocks.get(block).cloned()
        };
        find(key).or_else(|| {
            let steps: Option<Vec<_>> = key.split('.').map(find).collect();
            let steps = steps?;
            let rich = steps.last()?.1;
            let ids: Vec<String> = steps.into_iter().map(|(id, _)| id).collect();
            Some((ids.join("."), rich))
        })
    }

    /// The block styles among `ids` that the site has once the template is there.
    fn classes(&mut self, ids: &str) -> Option<String> {
        let ids = ids.split(' ').filter(|id| !id.is_empty());
        let (known, gone): (Vec<&str>, Vec<&str>) =
            ids.partition(|id| self.design.look(Looks::Block, id).is_some());
        gone.into_iter()
            .for_each(|id| self.notes.add(Left::Style, id));
        (!known.is_empty()).then(|| known.join(" "))
    }

    /// What a block of a part leaves to its pages, and how it is in other looks.
    fn shared(&mut self, kind: &str, value: &Value) -> Value {
        let mut value = self.names_in(value.clone());
        let looks = value.get_mut("looks").and_then(Value::as_object_mut);
        for look in looks.into_iter().flat_map(Map::values_mut) {
            let Some(look) = look.as_object_mut() else {
                continue;
            };
            let worn = |look: &Map<String, Value>, key| look.get(key)?.as_str().map(str::to_owned);
            if let Some(ids) = worn(look, "classes") {
                match self.classes(&ids) {
                    Some(ids) => look.insert("classes".into(), ids.into()),
                    None => look.remove("classes"),
                };
            }
            if let Some(id) = worn(look, "look") {
                let family = blocks::block(kind).and_then(|block| block.looks);
                if family.is_none_or(|family| self.design.look(family, &id).is_none()) {
                    self.notes.add(Left::Style, &id);
                    look.remove("look");
                }
            }
        }
        value
    }

    /// The names that people read, of a look or a field, without what cannot be seen.
    fn names_in(&self, mut value: Value) -> Value {
        fn walk(value: &mut Value) {
            match value {
                Value::Array(all) => all.iter_mut().for_each(walk),
                Value::Object(map) => {
                    if let Some(Value::String(name)) = map.get_mut("name") {
                        *name = names::clean(name).unwrap_or_default();
                    }
                }
                _ => {}
            }
        }
        walk(&mut value);
        value
    }

    /// The picture of the file that `value` names.
    fn picture(&mut self, value: &str) -> Option<&Picture> {
        if let Some(name) = value.strip_prefix("picture:") {
            let found = self.pictures.get(name);
            if found.is_none() {
                self.notes.add(Left::PictureMissing, name);
            }
            return found;
        }
        match host(value) {
            Some(host) => self.notes.add(Left::PictureElsewhere, &host),
            None => self.notes.add(Left::PictureMissing, value),
        }
        None
    }

    fn link(&mut self, href: &str) -> Option<String> {
        if is_media(href) {
            self.notes.add(Left::File, href);
            return None;
        }
        if !looks_like_href(href) || href.starts_with("//") {
            self.notes.add(Left::Link, href);
            return None;
        }
        self.leads_to.extend(leads_to(href));
        Some(href.to_owned())
    }

    /// A formatted text, with the pictures of the file in place.
    fn rich(&mut self, html: &str) -> String {
        const PICTURE: &str = "\"picture:";
        let mut out = String::with_capacity(html.len());
        let mut rest = html;
        while let Some(at) = rest.find(PICTURE) {
            let (before, from) = rest.split_at(at + 1);
            let end = from.find('"').unwrap_or(from.len());
            out.push_str(before);
            if let Some(picture) = self.picture(&from[..end]) {
                out.push_str(&picture.src());
            }
            rest = &from[end..];
        }
        out.push_str(rest);
        let mut clean = gesso_render::sanitize_rich_text(&names::plain(&out));
        // Every other address in the library is a guess about files of the site.
        let guessed: BTreeSet<String> = media_in(&clean)
            .filter(|src| !self.pictures.values().any(|p| p.src() == *src))
            .map(str::to_owned)
            .collect();
        if !guessed.is_empty() {
            for src in guessed {
                self.notes.add(Left::File, &src);
                clean = clean.replace(&format!("\"{src}\""), "\"\"");
            }
            clean = gesso_render::sanitize_rich_text(&clean);
        }
        for href in clean.split("href=\"").skip(1) {
            let href = href.split('"').next().unwrap_or_default();
            self.leads_to.extend(leads_to(&href.replace("&amp;", "&")));
        }
        clean
    }

    /// Whether the site has every name of the theme that the blocks use.
    fn names_known(&self, node: &changes::Node) -> Result<(), String> {
        let looks = node.props.get(parts::SHARED).map(|shared| &shared["looks"]);
        let looks = looks.and_then(Value::as_object).into_iter().flatten();
        let worn = looks.filter_map(|(_, look)| look["style"].as_object());
        let all = node.style.values().chain(worn.flat_map(Map::values));
        for css in all.filter_map(Value::as_str) {
            if let Some(name) = self.design.unknown_name(css) {
                return Err(format!("it uses “{name}”, which is not in the file"));
            }
        }
        node.children
            .iter()
            .try_for_each(|child| self.names_known(child))
    }

    fn collection(
        &mut self,
        spec: &TemplateCollection,
    ) -> Result<(Collection, Vec<Field>), Refused> {
        let bad = |why: &str| Refused::at(&spec.name, why);
        let mut spec = TemplateCollection {
            name: names::clean(&spec.name).ok_or_else(|| bad("its name is not valid"))?,
            singular_name: names::clean(&spec.singular_name).unwrap_or_default(),
            description: names::plain(&spec.description),
            items: Vec::new(),
            template: None,
            ..spec.clone()
        };
        for field in &mut spec.fields {
            field.name = names::clean(&field.name).unwrap_or_default();
            field.help = names::plain(&field.help);
            options(&mut field.options, field.field_type.parse().ok());
        }
        let made = templates::materialize_collection(&spec, &self.site.id, None);
        let (collection, fields) = made.map_err(|_| bad("its fields are not valid"))?;
        let mut keys = HashSet::new();
        if !fields.iter().all(|field| keys.insert(field.key.as_str())) {
            return Err(bad("two of its fields have the same key"));
        }
        collection
            .check_fields(&fields)
            .map_err(|(_, why)| bad(why.trim_end_matches('.')))?;
        Ok((collection, fields))
    }

    /// An example. It is a draft, and its day lies as far back as in the file.
    fn item(
        &mut self,
        of: &TemplateCollection,
        spec: &TemplateItem,
        collection: &str,
        fields: &[Field],
        ids: &HashMap<String, String>,
    ) -> Result<Item, Refused> {
        let now = gesso_db::now_ms();
        let day = spec.published.as_deref();
        let at = day.and_then(|day| templates::day(day, now)).unwrap_or(now);
        let mut data = Map::new();
        for field in fields {
            let Some(value) = spec.data.get(&field.key) else {
                continue;
            };
            let value = self.value(field.field_type, &field.options, value, ids);
            if let Some(value) = value {
                data.insert(field.key.clone(), value);
            }
        }
        let id = ids.get(&format!("{}/{}", of.slug, spec.slug));
        let item = Item {
            id: id.cloned().unwrap_or_else(new_id),
            collection_id: collection.into(),
            slug: spec.slug.clone(),
            data,
            seo: Map::from_iter([(PUBLISHED_AT.to_owned(), value::utc_from_ms(at).into())]),
            status: ItemStatus::Draft,
            created_at: now,
            updated_at: at,
            ..Item::default()
        };
        let bad = |why: &str| Refused::at(&format!("{}: {}", of.name, spec.slug), why);
        item.validate(fields).map_err(|e| bad(&e.to_string()))?;
        if let Some(problem) = value::check_draft(fields, &item.data).first() {
            return Err(bad(problem.message.trim_end_matches('.')));
        }
        Ok(item)
    }

    fn value(
        &mut self,
        of: FieldType,
        options: &FieldOptions,
        value: &Value,
        ids: &HashMap<String, String>,
    ) -> Option<Value> {
        let text = value.as_str();
        match of {
            FieldType::Image => {
                let picture = self.picture(text.filter(|text| !text.is_empty())?)?;
                Some(picture.hash.as_str().into())
            }
            FieldType::File => {
                self.notes.add(Left::File, text.filter(|t| !t.is_empty())?);
                None
            }
            FieldType::Reference => {
                let name = text?.strip_prefix("{item:")?.strip_suffix('}')?;
                ids.get(name).map(|id| id.as_str().into())
            }
            FieldType::Gallery | FieldType::MultiRef => {
                let one = match of {
                    FieldType::Gallery => FieldType::Image,
                    _ => FieldType::Reference,
                };
                let all = value.as_array()?.iter();
                Some(
                    all.filter_map(|v| self.value(one, options, v, ids))
                        .collect(),
                )
            }
            FieldType::RichText => text.map(|text| self.rich(text).into()),
            FieldType::Url => self.link(text.filter(|t| !t.is_empty())?).map(Value::from),
            FieldType::Repeater => {
                let mut rows = Vec::new();
                for row in value.as_array()?.iter().filter_map(Value::as_object) {
                    let mut out = Map::new();
                    for sub in &options.fields {
                        let value = row
                            .get(&sub.key)
                            .and_then(|value| self.value(sub.field_type, &sub.options, value, ids));
                        out.extend(value.map(|value| (sub.key.clone(), value)));
                    }
                    rows.push(Value::from(out));
                }
                Some(rows.into())
            }
            _ => Some(match text {
                Some(text) => names::plain(text).into(),
                None => value.clone(),
            }),
        }
    }
}

/// Settings for search that a template brings along, and how long they can be.
/// Addresses and pictures of another site are not among them.
pub(super) const SEO: &[(&str, usize)] = &[
    ("title", 160),
    ("description", 500),
    ("social_title", 160),
    ("social_description", 500),
];

/// Take out what an option of a field would point at in another library.
pub(super) fn options(options: &mut FieldOptions, of: Option<FieldType>) {
    let points = |of| {
        matches!(
            of,
            FieldType::Image
                | FieldType::Gallery
                | FieldType::File
                | FieldType::Reference
                | FieldType::MultiRef
        )
    };
    if of.is_none_or(points) {
        options.default = None;
    }
    for sub in &mut options.fields {
        self::options(&mut sub.options, Some(sub.field_type));
    }
}

fn style(from: &Map<String, Value>) -> BTreeMap<String, Value> {
    from.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// The addresses of files in a text that was sanitized.
pub(super) fn media_in(html: &str) -> impl Iterator<Item = &str> {
    let quoted = html.split("=\"").skip(1);
    let values = quoted.map(|rest| rest.split('"').next().unwrap_or_default());
    values.filter(|value| is_media(value))
}

/// An address in the library of a site.
pub(super) fn is_media(href: &str) -> bool {
    let path = href.trim().trim_start_matches('/');
    path.to_ascii_lowercase().starts_with("media/")
}

/// What people have to know about a link: the host of a website, a mail address or
/// a phone number.
fn leads_to(href: &str) -> Option<String> {
    let url = url::Url::parse(href.trim()).ok()?;
    match url.scheme() {
        "http" | "https" => url.host_str().map(str::to_owned),
        "mailto" | "tel" | "sms" => {
            let to = names::plain(url.path());
            (!to.is_empty()).then(|| to.chars().take(100).collect())
        }
        _ => None,
    }
}

fn host(href: &str) -> Option<String> {
    let url = url::Url::parse(href.trim()).ok()?;
    let web = matches!(url.scheme(), "http" | "https");
    web.then(|| url.host_str().map(str::to_owned))?
}
