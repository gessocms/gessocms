//! The page of an item: its template, or the built-in layout while there is
//! none, and what search engines, social cards and feeds are told about it.

use super::layout::{self, Layout};
use super::{MediaSource, MAX_NODES};
use gesso_core::content::{FieldType, Shape};
use gesso_core::zone::Zone;
use gesso_db::published::PublishedPage;
use gesso_render::{
    excerpt, rich_text_plain, CollectionItem, FieldValue, ImageAsset, ItemInfo, Person, RenderNode,
    RenderNodeKind, RenderPage, Resolver, RichText, Seo,
};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

/// Characters of a description taken from a longer text.
const DESCRIPTION: usize = 200;
/// Characters of a summary in a feed.
const SUMMARY: usize = 400;
/// Key of the field that names who wrote an item, as text or as a reference.
const AUTHOR: &str = "author";

/// What a published template says about every item it lays out.
pub(crate) struct Template {
    tree: RenderNode,
    noindex: bool,
    social_image: Option<String>,
}

impl Template {
    pub(crate) fn of(page: &PublishedPage, media: &dyn MediaSource) -> Self {
        let seo = super::seo(&page.seo);
        Self {
            tree: root(&super::tree_with_props(page), media),
            noindex: seo.noindex,
            social_image: seo.social_image,
        }
    }
}

fn root(tree: &Value, media: &dyn MediaSource) -> RenderNode {
    super::node(tree, media, 0, &mut MAX_NODES.clone())
        .unwrap_or_else(|| RenderNode::new("root", RenderNodeKind::Unknown))
}

/// One item with what its page is made from.
#[derive(Clone, Copy)]
pub(crate) struct Subject<'a> {
    pub schema: &'a [Shape],
    pub shape: &'a Shape,
    pub item: &'a CollectionItem,
    /// The search settings of the item itself.
    pub seo: &'a Map<String, Value>,
    pub template: Option<&'a Template>,
}

/// Take out the texts of the current item whose field `is_gone`.
fn without(node: &mut RenderNode, slug: &str, is_gone: &mut dyn FnMut(&str) -> bool) {
    node.children.retain(|child| {
        let bound = child.binding.as_ref();
        let field = bound.filter(|bound| {
            child.kind == RenderNodeKind::Text && bound.collection == slug && bound.list.is_none()
        });
        let field = field.and_then(|bound| bound.field.as_deref());
        !field.is_some_and(&mut *is_gone)
    });
    let children = node.children.iter_mut();
    for child in children.filter(|child| child.kind != RenderNodeKind::CollectionList) {
        without(child, slug, is_gone);
    }
}

impl<'a> Subject<'a> {
    /// The page before its bindings are filled in.
    pub(crate) fn page(&self, slug: String, resolver: &Resolver<'_>) -> RenderPage {
        let tree = match self.template {
            Some(template) => template.tree.clone(),
            None => self.built_in(),
        };
        let mut page = RenderPage::new(&*self.item.id, slug, &*self.item.title, tree);
        page.updated_at = Some(self.item.updated_at.clone());
        page.seo = self.seo(resolver.zone());
        page.item = Some(ItemInfo {
            section: self.shape.collection.name.clone(),
            article: self.is_article(),
            published_at: self.item.published_at.clone(),
            updated_at: self.item.updated_at.clone(),
            authors: self.authors(resolver),
            private: !self.shape.collection.settings.public_api,
            place: None,
        });
        page
    }

    fn built_in(&self) -> RenderNode {
        let layout = Layout {
            schema: self.schema,
            shape: self.shape,
            item: Some(self.item),
            aligned: false,
        };
        let mut n = 0;
        let tree = layout.tree(&mut || {
            n += 1;
            format!("item-{n}")
        });
        root(&layout::json(&tree), &super::NoMedia)
    }

    /// Take the summary off its own page where it only repeats how the text
    /// begins. An import makes one like that for a post that has none, and lists
    /// need it.
    pub(crate) fn once(&self, tree: &mut RenderNode) {
        let text = |value: &FieldValue| match value {
            FieldValue::RichText(text) => gesso_render::first_paragraph(&text.html.get()),
            _ => None,
        };
        let mut firsts: Option<Vec<String>> = None;
        let mut repeats = |key: &str| {
            let long = |f: &gesso_core::content::Field| {
                f.key == key && f.field_type == FieldType::LongText
            };
            if !self.shape.fields.iter().any(long) {
                return false;
            }
            let Some(FieldValue::LongText(summary)) = self.item.data.get(key) else {
                return false;
            };
            let summary: Vec<&str> = summary.split_whitespace().collect();
            let summary = summary.join(" ");
            let whole = summary.trim_end_matches('\u{2026}');
            let firsts = firsts.get_or_insert_with(|| {
                self.item.data.values().filter_map(text).collect::<Vec<_>>()
            });
            let mut firsts = firsts.iter();
            !whole.is_empty()
                && firsts.any(|first| {
                    *first == summary || (whole != summary && first.starts_with(whole))
                })
        };
        without(tree, &self.shape.collection.slug, &mut repeats);
    }

    /// Something to read, not a product or a person.
    fn is_article(&self) -> bool {
        let rich = |f: &gesso_core::content::Field| f.field_type == FieldType::RichText;
        self.shape.collection.settings.feed || self.shape.fields.iter().any(rich)
    }

    /// The item's own settings, then the fields its collection names for them.
    /// A collection that names none has its first long text and first picture.
    pub(crate) fn seo(&self, zone: &Zone) -> Seo {
        let mut seo = super::seo(self.seo);
        let fields = &self.shape.collection.settings.seo;
        let first = |types: &[FieldType]| {
            let mut all = self.shape.fields.iter();
            let field = all.find(|f| types.contains(&f.field_type))?;
            Some(field.key.as_str())
        };
        let empty = |s: &Option<String>| s.as_deref().is_none_or(|s| s.trim().is_empty());
        if empty(&seo.title) {
            let key = fields.title.as_deref();
            seo.title = key.and_then(|key| self.text(key, DESCRIPTION, zone));
        }
        if empty(&seo.description) {
            let key = fields.description.as_deref();
            let key = key.or_else(|| first(&[FieldType::LongText]));
            seo.description = key.and_then(|key| self.text(key, DESCRIPTION, zone));
        }
        let key = fields.image.as_deref();
        let key = key.or_else(|| first(&[FieldType::Image, FieldType::Gallery]));
        seo.image = key.and_then(|key| self.image(key));
        if empty(&seo.social_image) {
            let shared = self.template.and_then(|t| t.social_image.clone());
            seo.social_image = shared.filter(|_| seo.image.is_none());
        }
        seo.noindex |= self.template.is_some_and(|t| t.noindex);
        seo.metadata_enabled = true;
        seo
    }

    /// A field in plain words, on one line.
    fn text(&self, key: &str, max: usize, zone: &Zone) -> Option<String> {
        let text = match self.item.data.get(key)? {
            FieldValue::RichText(text) => excerpt(&rich_text_plain(&text.html.get()), max),
            FieldValue::Time(at) => {
                let local = zone.local(at).unwrap_or_else(|| at.clone());
                FieldValue::Time(local).display()
            }
            value => excerpt(&value.display(), max),
        };
        Some(text).filter(|text| !text.is_empty())
    }

    fn image(&self, key: &str) -> Option<ImageAsset> {
        match self.item.data.get(key)? {
            FieldValue::Image(image) => Some(image.clone()),
            FieldValue::Images(images) => images.first().cloned(),
            _ => None,
        }
    }

    /// Ids of the items that [`Self::authors`] looks up.
    pub(crate) fn author_ids(&self) -> &'a [String] {
        match self.item.data.get(AUTHOR) {
            Some(FieldValue::Ref(id)) => std::slice::from_ref(id),
            Some(FieldValue::Refs(ids)) => ids,
            _ => &[],
        }
    }

    pub(crate) fn authors(&self, resolver: &Resolver<'_>) -> Vec<Person> {
        if let Some(FieldValue::Text(name)) = self.item.data.get(AUTHOR) {
            let name = name.trim().to_owned();
            return match name.is_empty() {
                true => Vec::new(),
                false => vec![Person { name, url: None }],
            };
        }
        let found = self.author_ids().iter().filter_map(|id| resolver.item(id));
        found
            .map(|author| Person {
                name: author.item.title.clone(),
                url: author.item.url.clone(),
            })
            .collect()
    }

    /// What a feed says about the item in a few lines.
    pub(crate) fn summary(&self, seo: &Seo) -> String {
        let own = seo.description.clone().filter(|d| !d.trim().is_empty());
        let first = |ty: FieldType| {
            let field = self.shape.fields.iter().find(|f| f.field_type == ty)?;
            self.text(&field.key, SUMMARY, &Zone::default())
        };
        own.or_else(|| first(FieldType::LongText))
            .or_else(|| first(FieldType::RichText))
            .unwrap_or_default()
    }

    /// Everything there is to read, for a feed with whole articles.
    pub(crate) fn full_text(&self) -> Option<RichText> {
        let mut html = String::new();
        let mut all = BTreeMap::new();
        for field in &self.shape.fields {
            if let Some(FieldValue::RichText(text)) = self.item.data.get(&field.key) {
                html.push_str(&text.html.get());
                let images = text.images.iter().map(|(k, v)| (k.clone(), v.clone()));
                all.extend(images);
            }
        }
        (!html.is_empty()).then(|| RichText {
            html: html.into(),
            images: all,
        })
    }

    /// Address of the picture for a feed.
    pub(crate) fn picture(seo: &Seo) -> Option<String> {
        let own = seo.social_image.clone().filter(|s| !s.is_empty());
        own.or_else(|| Some(seo.image.as_ref()?.src.clone()))
    }
}
