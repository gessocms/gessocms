//! Shared steps of all parsers: caps, unique names and the finished bundle.

use super::assets::Assets;
use super::bundle::*;
use super::notes::NoteKind;
use super::slug::{slugify, Taken};
use super::theme::Theme;
use super::{Limits, ParseError};
use std::collections::BTreeMap;

/// Counts what is kept, so that no export can fill the memory.
#[derive(Debug)]
pub struct Budget {
    text: usize,
    items: usize,
}

impl Budget {
    pub fn new(limits: &Limits) -> Self {
        Self {
            text: limits.max_kept,
            items: limits.max_items,
        }
    }

    pub fn text(&mut self, bytes: usize) -> Result<(), ParseError> {
        self.text = self
            .text
            .checked_sub(bytes)
            .ok_or(ParseError::TooLarge("text"))?;
        Ok(())
    }

    pub fn item(&mut self) -> Result<(), ParseError> {
        self.items = self
            .items
            .checked_sub(1)
            .ok_or(ParseError::TooLarge("number of items"))?;
        Ok(())
    }
}

/// `value` unless it is blank.
pub fn some(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

/// A field key for `name`: `[a-z][a-z0-9_]*`, at most 64 bytes.
pub fn field_key(name: &str, taken: &mut Taken) -> String {
    let slug = slugify(name);
    let slug = match slug.bytes().next() {
        None => "field".to_owned(),
        Some(b) if b.is_ascii_digit() => format!("n-{slug}"),
        Some(_) => slug,
    };
    let slug: String = slug.chars().take(60).collect();
    taken.unique(slug.trim_end_matches('-')).replace('-', "_")
}

/// `event_type` → `Event type`.
pub fn label(name: &str) -> String {
    let words = name.replace(['_', '-'], " ");
    let words = words.trim();
    let mut chars = words.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Fields every article-like collection starts with.
pub fn article_fields() -> Vec<FieldSpec> {
    vec![
        FieldSpec::new(TITLE, "Title", FieldKind::Text).required(),
        FieldSpec::new(BODY, "Body", FieldKind::RichText),
        FieldSpec::new(EXCERPT, "Excerpt", FieldKind::LongText),
        FieldSpec::new(IMAGE, "Image", FieldKind::Image),
    ]
}

/// Keep only fields some item uses. The title always stays.
pub fn drop_unused_fields(collection: &mut BundleCollection) {
    let BundleCollection { fields, items, .. } = collection;
    fields.retain(|f| f.key == TITLE || items.iter().any(|i| i.has(&f.key)));
}

/// Characters of an excerpt made from the text.
const EXCERPT_CHARS: usize = 180;

/// Posts without an excerpt get the first words of their first paragraph. Lists
/// of posts would look half empty otherwise. The page of the post itself leaves
/// them out, see `render::item_page`.
fn fill_excerpts(collection: &mut BundleCollection) {
    let has_words = |f: &FieldSpec| matches!(f.key.as_str(), "description" | "summary");
    if collection.kind != CollectionKind::Posts || collection.fields.iter().any(has_words) {
        return;
    }
    let mut filled = false;
    for item in &mut collection.items {
        if item.excerpt.is_none() {
            item.excerpt = item.body.as_deref().and_then(first_words);
            filled |= item.excerpt.is_some();
        }
    }
    if filled && !collection.fields.iter().any(|f| f.key == EXCERPT) {
        let body = collection.fields.iter().position(|f| f.key == BODY);
        let at = body.map_or(collection.fields.len(), |at| at + 1);
        let spec = FieldSpec::new(EXCERPT, "Excerpt", FieldKind::LongText);
        collection.fields.insert(at, spec);
    }
}

/// Texts are looked through for a paragraph up to here.
const MAX_LOOK: usize = 64 * 1024;

fn first_words(html: &str) -> Option<String> {
    // Pictures have no address of this site yet, so their captions would be left
    // over as paragraphs.
    let mut pieces = html.split("<figure");
    let mut plain = pieces.next().unwrap_or_default().to_owned();
    for piece in pieces {
        plain.push_str(piece.split_once("</figure>").map_or("", |(_, after)| after));
        if plain.len() > MAX_LOOK {
            break;
        }
    }
    let text = gesso_render::first_paragraph(&plain)?;
    let mut out = String::new();
    let mut chars = 0;
    for word in text.split_whitespace() {
        chars += word.chars().count() + 1;
        if chars > EXCERPT_CHARS && !out.is_empty() {
            let end = out.trim_end_matches([',', ';', ':', '.', '-', '\u{2013}', '\u{2014}']);
            return Some(format!("{end}\u{2026}"));
        }
        if !out.is_empty() {
            out.push(' ');
        }
        // Without spaces, as in Japanese, the text is one word.
        out.extend(word.chars().take(EXCERPT_CHARS));
    }
    (!out.is_empty()).then_some(out)
}

/// The authors as a collection. Email addresses stay out of it: visitors can
/// read collections.
pub fn authors_collection(
    authors: &[Author],
    address: impl Fn(&Author) -> Option<String>,
) -> BundleCollection {
    let items = authors
        .iter()
        .map(|a| {
            let mut values = BTreeMap::new();
            if let Some(bio) = some(&a.bio) {
                values.insert("bio".to_owned(), FieldValue::Text(bio));
            }
            if let Some(website) = &a.website {
                values.insert("website".to_owned(), FieldValue::Text(website.clone()));
            }
            BundleItem {
                id: a.slug.clone(),
                slug: a.slug.clone(),
                title: a.name.clone(),
                status: Status::Published,
                image: a.image.clone(),
                values,
                old_address: address(a),
                ..BundleItem::default()
            }
        })
        .collect();
    let mut collection = BundleCollection {
        template: None,
        is_silent: false,
        key: AUTHORS.into(),
        kind: CollectionKind::Authors,
        name: "Authors".into(),
        singular: "Author".into(),
        route: None,
        fields: vec![
            FieldSpec::new(TITLE, "Name", FieldKind::Text).required(),
            FieldSpec::new("bio", "Bio", FieldKind::LongText),
            FieldSpec::new("website", "Website", FieldKind::Url),
            FieldSpec::new(IMAGE, "Photo", FieldKind::Image),
        ],
        items,
    };
    drop_unused_fields(&mut collection);
    collection
}

/// The path all published items share in front of their slug, if there is one.
pub fn common_route(items: &[BundleItem]) -> Option<String> {
    let mut route: Option<&str> = None;
    for item in items {
        let Some(address) = &item.old_address else {
            continue;
        };
        let path = address.split(['?', '#']).next()?.trim_matches('/');
        let (parent, last) = path.rsplit_once('/').unwrap_or(("", path));
        if last.is_empty() {
            return None;
        }
        match route {
            None => route = Some(parent),
            Some(route) if route == parent => {}
            Some(_) => return None,
        }
    }
    // `2024/03` is when the articles were written, not where they belong.
    let is_date = |r: &str| r.split('/').any(|s| s.bytes().all(|b| b.is_ascii_digit()));
    route
        .filter(|r| super::slug::is_path(r) && !is_date(r))
        .map(str::to_owned)
}

/// Everything a parser found, still to be checked as a whole.
pub struct Parts {
    pub format: Format,
    pub site: SiteInfo,
    pub authors: Vec<Author>,
    pub collections: Vec<BundleCollection>,
    pub pages: Vec<BundlePage>,
    pub menus: Vec<Menu>,
    pub redirects: Vec<Redirect>,
    pub forms: Vec<BundleForm>,
    pub theme: Theme,
    pub comments: Comments,
}

impl Parts {
    pub fn new(format: Format) -> Self {
        Self {
            format,
            site: SiteInfo::default(),
            authors: Vec::new(),
            collections: Vec::new(),
            pages: Vec::new(),
            menus: Vec::new(),
            redirects: Vec::new(),
            forms: Vec::new(),
            theme: Theme::default(),
            comments: Comments::default(),
        }
    }

    /// Settle what only the whole export shows, and put it in a fixed order.
    pub fn finish(mut self, mut assets: Assets) -> Result<ImportBundle, ParseError> {
        self.collections.retain(|c| !c.items.is_empty());
        if self.collections.is_empty() && self.pages.is_empty() {
            return Err(ParseError::Empty);
        }
        self.drop_missing_refs(&mut assets);
        for collection in &mut self.collections {
            fill_excerpts(collection);
            drop_unused_fields(collection);
        }
        let rank = |k: CollectionKind| match k {
            CollectionKind::Posts => 0,
            CollectionKind::Other => 1,
            CollectionKind::Terms => 2,
            CollectionKind::Authors => 3,
        };
        self.collections
            .sort_by(|a, b| (rank(a.kind), &a.key).cmp(&(rank(b.kind), &b.key)));
        self.pages
            .sort_by(|a, b| (&a.path, &a.id).cmp(&(&b.path, &b.id)));
        self.redirects.sort();
        self.redirects.dedup();
        if self.comments.total > 0 {
            assets.notes.add_many(
                NoteKind::Comments,
                "comments",
                "Comments are not imported. They stay in the export file.",
                None,
                self.comments.total,
            );
        }
        let (media, notes) = assets.finish();
        Ok(ImportBundle {
            format: self.format,
            site: self.site,
            authors: self.authors,
            collections: self.collections,
            pages: self.pages,
            media,
            menus: self.menus,
            redirects: self.redirects,
            forms: self.forms,
            theme: self.theme,
            decisions: Vec::new(),
            places: None,
            comments: self.comments,
            notes: notes.finish(),
        })
    }

    /// A reference has to point at an item that is part of the import.
    fn drop_missing_refs(&mut self, assets: &mut Assets) {
        let known: BTreeMap<String, std::collections::BTreeSet<String>> = self
            .collections
            .iter()
            .map(|c| {
                let slugs = c.items.iter().map(|i| i.slug.clone()).collect();
                (c.key.clone(), slugs)
            })
            .collect();
        for collection in &mut self.collections {
            let refs: Vec<(String, String)> = collection
                .fields
                .iter()
                .filter_map(|f| Some((f.key.clone(), f.target.clone()?)))
                .collect();
            for item in &mut collection.items {
                for (field, target) in &refs {
                    let slugs = known.get(target);
                    let has = |slug: &String| slugs.is_some_and(|s| s.contains(slug));
                    if field == AUTHOR && item.author.as_ref().is_some_and(|a| !has(a)) {
                        item.author = None;
                    }
                    let Some(FieldValue::Refs(list)) = item.values.get_mut(field) else {
                        continue;
                    };
                    let before = list.len();
                    list.retain(has);
                    let missing = before - list.len();
                    if list.is_empty() {
                        item.values.remove(field);
                    }
                    if missing > 0 {
                        let origin = super::Origin {
                            collection: collection.key.clone(),
                            id: item.id.clone(),
                            title: item.title.clone(),
                        };
                        assets.notes.add_many(
                            NoteKind::Reference,
                            field,
                            "It points at something the export does not have.",
                            Some(&origin),
                            missing,
                        );
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_keys_are_identifiers_and_unique() {
        let mut taken = Taken::default();
        let mut key = |s| field_key(s, &mut taken);
        assert_eq!(key("Main image"), "main_image");
        assert_eq!(key("main-image"), "main_image_2");
        assert_eq!(key("2nd line"), "n_2nd_line");
        assert_eq!(key("日本"), "field");
        assert!(key(&"x".repeat(300)).len() <= 64);
        assert_eq!(label("event_type"), "Event type");
        assert_eq!(label("élan-vital"), "Élan vital");
    }

    #[test]
    fn posts_without_an_excerpt_get_their_first_words() {
        let body = |html: &str| BundleItem {
            body: Some(html.into()),
            ..BundleItem::default()
        };
        let long = format!("<p>{}</p>", "Rye &amp; oats, ".repeat(30));
        let own = BundleItem {
            excerpt: Some("Mine".into()),
            ..body("<p>Text</p>")
        };
        let picture = "<figure><img src=\"a.jpg\" alt=\"\"></figure>";
        let mut posts = BundleCollection {
            template: None,
            is_silent: false,
            key: "posts".into(),
            kind: CollectionKind::Posts,
            name: "Posts".into(),
            singular: "Post".into(),
            route: None,
            fields: vec![
                FieldSpec::new(TITLE, "Title", FieldKind::Text),
                FieldSpec::new(BODY, "Body", FieldKind::RichText),
                FieldSpec::new(IMAGE, "Image", FieldKind::Image),
            ],
            items: vec![
                own,
                body("<h2>One</h2><p>two</p>"),
                body(&long),
                body(picture),
                body("<figure><img src=\"a.jpg\" alt=\"\"><figcaption>Late light</figcaption></figure><blockquote><p>Said</p></blockquote><ul><li><p>Clay</p></li></ul><p><a href=\"/x\">Read</a></p><p> </p><p>We <b>walked</b> on.</p><p>More</p>"),
                body("<h2>Only</h2><ul><li>Lists</li></ul>"),
            ],
        };
        let mut other = posts.clone();
        fill_excerpts(&mut posts);
        let of = |i: usize| posts.items[i].excerpt.as_deref();
        assert_eq!((of(0), of(1), of(3)), (Some("Mine"), Some("two"), None));
        assert_eq!((of(4), of(5)), (Some("We walked on."), None));
        let cut = of(2).unwrap();
        assert!(cut.starts_with("Rye & oats, Rye") && cut.chars().count() <= 180);
        assert!(
            cut.ends_with("\u{2026}") && !cut.contains(",\u{2026}"),
            "{cut}"
        );
        let keys: Vec<&str> = posts.fields.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(keys, [TITLE, BODY, EXCERPT, IMAGE]);

        other.kind = CollectionKind::Other;
        fill_excerpts(&mut other);
        assert!(other.items[1].excerpt.is_none());
    }

    #[test]
    fn the_route_is_what_all_addresses_share() {
        let at = |a: &str| BundleItem {
            old_address: Some(a.into()),
            ..BundleItem::default()
        };
        let route = |list: &[&str]| common_route(&list.iter().map(|a| at(a)).collect::<Vec<_>>());
        assert_eq!(route(&["/blog/a/", "/blog/b/"]).as_deref(), Some("blog"));
        assert_eq!(route(&["/2024/01/a/", "/2024/02/b/"]), None);
        assert_eq!(route(&["/2024/01/a/", "/2024/01/b/"]), None);
        assert_eq!(route(&["/a/", "/b/"]), None);
        assert_eq!(route(&["/?p=1"]), None);
        assert_eq!(common_route(&[]), None);
    }
}
