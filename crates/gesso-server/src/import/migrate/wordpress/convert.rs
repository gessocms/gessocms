//! From the raw export to the bundle.

use super::builders::{self, Around, Templates};
use super::fields::{self, Context, Definitions, Links, MetaFields, Upload, Uploads};
use super::forms::Forms;
use super::shortcodes::{self, Library};
use super::{look, menus, Export, RawAuthor, RawPost, RawTerm};
use crate::import::migrate::assets::{Assets, Packed};
use crate::import::migrate::build::{
    article_fields, authors_collection, common_route, field_key, label, some, Parts,
};
use crate::import::migrate::bundle::*;
use crate::import::migrate::markup;
use crate::import::migrate::notes::{NoteKind, Origin};
use crate::import::migrate::richtext::{self, Options};
use crate::import::migrate::slug::{is_path, percent_decode, slugify, Taken};
use crate::import::migrate::theme::Theme;
use crate::import::migrate::words::{self, Said};
use crate::import::migrate::{Limits, ParseError};
use serde_json::Value;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use url::Url;

/// Groupings WordPress keeps for itself.
const HIDDEN_TAXONOMIES: &[&str] = &[
    "nav_menu",
    "post_format",
    "wp_theme",
    "wp_template_part_area",
    "wp_pattern_category",
    "link_category",
    "product_visibility",
    "product_type",
    "product_shipping_class",
    "post_translations",
    "term_translations",
    "term_language",
    "elementor_library_type",
    "elementor_library_category",
    "action-group",
];

/// A post type that becomes a collection of its own.
struct Kind {
    collection: String,
    name: String,
    singular: String,
    posts: Vec<usize>,
}

pub fn convert(
    mut export: Export,
    limits: &Limits,
    packed: Packed,
) -> Result<ImportBundle, ParseError> {
    let address = if export.blog_url.is_empty() {
        &export.link
    } else {
        &export.blog_url
    };
    let site = Url::parse(address).ok().filter(Url::has_host);
    let mut assets = Assets::new(site.clone(), limits);
    *assets.packed() = packed;
    let mut parts = Parts::new(Format::WordPress);
    parts.site = SiteInfo {
        title: markup::plain(&export.title),
        description: markup::plain(&export.description),
        url: site
            .as_ref()
            .map(|u| u.as_str().trim_end_matches('/').to_owned()),
        language: some(&export.language),
    };
    report_skipped(&export, &mut assets);

    let mut keys = Taken::default();
    for key in ["posts", AUTHORS, "categories", "tags"] {
        keys.reserve(key);
    }
    let kinds = kinds(&export.posts, &mut keys);
    let uploads = uploads(&mut export.posts, &mut assets);
    number(&export.posts, &uploads, &mut assets);
    let attached = attached(&export.posts);
    let definitions = Definitions::read(&export.posts);
    let mut links = Links::default();
    let taxonomies = terms(&export, &mut keys, &mut links, site.as_ref());
    let pages = page_paths(&export.posts, site.as_ref(), &mut links, &mut assets);
    let slugs = post_slugs(&export.posts, &kinds, &mut links);
    let blocks = reusable_blocks(&mut export.posts);
    let (authors, author_slugs) = authors(&export);
    parts.authors = authors;

    let titles: BTreeMap<u64, String> = export
        .posts
        .iter()
        .filter(|p| links.posts.contains_key(&p.id))
        .map(|p| (p.id, p.title.clone()))
        .collect();
    let term_names: BTreeMap<u64, String> = taxonomies
        .iter()
        .flat_map(|t| &t.names)
        .map(|(id, name)| (*id, name.clone()))
        .collect();
    parts.menus = menus::read(&export.posts, &links, &titles, &term_names, &mut assets);

    let theme = look::read(&export.posts, &export.theme_json);
    let templates = builders::templates(&export.posts);
    let mut forms = Forms::read(&export.posts, &export.gravity);
    let cx = Context {
        uploads: &uploads,
        links: &links,
        definitions: &definitions,
    };
    let mut convert = Convert {
        cx,
        blocks: &blocks,
        attached: &attached,
        author_slugs: &author_slugs,
        site_title: parts.site.title.clone(),
        theme: &theme,
        templates: &templates,
        forms: &mut forms,
        assets: &mut assets,
        parts: &mut parts,
    };
    for kind in &kinds {
        let posts: Vec<&RawPost> = kind.posts.iter().map(|i| &export.posts[*i]).collect();
        let collection = convert.collection(kind, &posts, &slugs, &taxonomies, limits);
        convert.parts.collections.push(collection);
    }
    for (index, path) in &pages {
        convert.page(&export.posts[*index], path);
    }
    for (tool, count) in &forms.unread {
        let detail = "The form could not be read. Build it again here.";
        assets
            .notes
            .add_many(NoteKind::ContentType, tool, detail, None, *count);
    }
    parts.forms = forms.finish();
    parts.theme = theme;
    parts
        .redirects
        .extend(leads(&export, site.as_ref(), &links, &mut assets));
    if !parts.authors.is_empty() {
        let logins: BTreeMap<&str, &str> = author_slugs
            .iter()
            .map(|(login, slug)| (slug.as_str(), login.as_str()))
            .collect();
        let site = site.as_ref().filter(|_| uses_paths(&export.posts));
        let collection = authors_collection(&parts.authors, |a| {
            let login = logins.get(a.slug.as_str()).filter(|l| !l.contains('@'))?;
            Some(format!("{}author/{}/", base(site?), slugify(login)))
        });
        parts.collections.push(collection);
    }
    parts
        .collections
        .extend(taxonomies.into_iter().map(|t| t.collection));
    if export.repaired {
        assets.notes.add(
            NoteKind::File,
            "encoding",
            "Some characters were not valid UTF-8 and were read as Windows-1252.",
            None,
        );
    }
    parts.finish(assets)
}

/// Redirects that somebody set up at the old site.
fn leads(export: &Export, site: Option<&Url>, links: &Links, assets: &mut Assets) -> Vec<Redirect> {
    let same = |path: &str| path.trim_matches('/').to_lowercase();
    let known: BTreeMap<String, &Target> = export
        .posts
        .iter()
        .filter_map(|p| Some((same(&relative(&p.link)?), links.posts.get(&p.id)?)))
        .collect();
    let host = site
        .and_then(Url::host_str)
        .map(|h| h.trim_start_matches("www.").to_owned());
    // `old`, `/old/` and `https://site/old/` name the same page.
    let path = |raw: &str| -> Result<String, Url> {
        match Url::parse(raw) {
            Ok(url) => {
                let own = url
                    .host_str()
                    .map(|h| h.trim_start_matches("www.").to_owned());
                match own == host {
                    true => Ok(relative(raw).unwrap_or_default()),
                    false => Err(url),
                }
            }
            Err(_) => Ok(format!("/{}", raw.trim_start_matches('/'))),
        }
    };
    let mut out = Vec::new();
    let mut left_out = export.unread_leads;
    for lead in &export.leads {
        let Ok(from) = path(&lead.from) else {
            continue;
        };
        let to = match path(&lead.to) {
            Ok(to) => known.get(&same(&to)).map(|t| (*t).clone()),
            Err(url) if matches!(url.scheme(), "http" | "https") => Some(Target::Url(url.into())),
            Err(_) => None,
        };
        match to.filter(|_| !same(&from).is_empty()) {
            Some(to) => out.push(Redirect { from, to }),
            None => left_out += 1,
        }
    }
    if left_out > 0 {
        assets.notes.add_many(
            NoteKind::Address,
            "redirects",
            "These rules of the old site are patterns, or lead to nothing in the export.",
            None,
            left_out,
        );
    }
    out
}

fn report_skipped(export: &Export, assets: &mut Assets) {
    for (kind, count) in &export.skipped {
        let detail = match kind.as_str() {
            "feedback" => "What people sent through forms is not imported.",
            "mc4wp-form" => "This form is not imported. Build it again here.",
            "shop_order" | "shop_order_refund" | "shop_coupon" | "shop_subscription" => {
                "Shop data is not imported."
            }
            "custom_css" => "The CSS of the old theme is not imported.",
            _ => "Settings of the old theme or a plugin, not content.",
        };
        assets
            .notes
            .add_many(NoteKind::ContentType, kind, detail, None, *count);
    }
    if export.is_cut {
        assets.notes.add(
            NoteKind::ContentType,
            "large site",
            "The site has more than Gesso reads from an address. Use its export for the rest.",
            None,
        );
    }
    if export.trashed > 0 {
        assets.notes.add_many(
            NoteKind::ContentType,
            "trash",
            "Items in the trash are left out.",
            None,
            export.trashed,
        );
    }
}

/// Handled on their own, or parts of something else.
fn is_internal(kind: &str) -> bool {
    matches!(
        kind,
        "attachment"
            | "page"
            | "nav_menu_item"
            | "wp_block"
            | "wp_navigation"
            | "wp_global_styles"
            | "acf-field"
            | "elementor_library"
            | "wpcf7_contact_form"
            | "wpforms"
    )
}

fn kinds(posts: &[RawPost], keys: &mut Taken) -> Vec<Kind> {
    let mut by_type: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, post) in posts.iter().enumerate() {
        if !is_internal(&post.kind) {
            by_type.entry(&post.kind).or_default().push(i);
        }
    }
    by_type
        .into_iter()
        .map(|(kind, posts)| {
            if kind == "post" {
                return Kind {
                    collection: "posts".into(),
                    name: "Posts".into(),
                    singular: "Post".into(),
                    posts,
                };
            }
            let singular = label(kind);
            let name = plural(&singular);
            let base = match slugify(&name) {
                s if s.is_empty() => "items".into(),
                s => s,
            };
            Kind {
                collection: keys.unique(&base),
                name,
                singular,
                posts,
            }
        })
        .collect()
}

fn plural(word: &str) -> String {
    let vowel_before_y = || {
        word.chars()
            .rev()
            .nth(1)
            .is_some_and(|c| "aeiou".contains(c))
    };
    match word.chars().last() {
        Some('s') | None => word.to_owned(),
        Some('y') if !vowel_before_y() => format!("{}ies", &word[..word.len() - 1]),
        Some(_) => format!("{word}s"),
    }
}

/// The media library, known before any text is read, so that resized copies in
/// the text lead back to it.
fn uploads(posts: &mut [RawPost], assets: &mut Assets) -> Uploads {
    let of = posts.iter().filter(|p| p.kind == "attachment");
    assets.packed().uploads(of.map(|p| &*p.upload));
    let mut uploads = Uploads::new();
    for post in posts.iter_mut().filter(|p| p.kind == "attachment") {
        if post.upload.is_empty() {
            continue;
        }
        let alt = markup::plain(post.meta("_wp_attachment_image_alt").unwrap_or(""));
        let caption = markup::plain(&post.excerpt);
        let title = markup::plain(&post.title);
        assets.begin(
            Origin {
                collection: String::new(),
                id: post.id.to_string(),
                title: title.clone(),
            },
            None,
        );
        let Some(url) = assets.library(&post.upload, &title, &alt, &caption) else {
            continue;
        };
        uploads.insert(post.id, Upload { url, alt, caption });
    }
    uploads
}

/// WordPress answers at the number of every page, post and upload too, and links
/// made with its editor often use that. From here on they have the real address.
fn number(posts: &[RawPost], uploads: &Uploads, assets: &mut Assets) {
    for post in posts.iter().filter(|p| p.kind != "nav_menu_item") {
        let address = match uploads.get(&post.id) {
            Some(upload) => Some(upload.url.clone()),
            None => relative(&post.link).filter(|to| to.starts_with('/')),
        };
        if let Some(address) = address {
            assets.numbers().insert(post.id, address);
        }
    }
}

/// Uploads by the post they were made for.
fn attached(posts: &[RawPost]) -> BTreeMap<u64, Vec<u64>> {
    let mut list: Vec<&RawPost> = posts
        .iter()
        .filter(|p| p.kind == "attachment" && p.parent != 0)
        .collect();
    list.sort_by_key(|p| (p.order, p.id));
    let mut map: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    for post in list {
        map.entry(post.parent).or_default().push(post.id);
    }
    map
}

/// Content of synced patterns, which posts only refer to.
fn reusable_blocks(posts: &mut [RawPost]) -> BTreeMap<u64, String> {
    posts
        .iter_mut()
        .filter(|p| p.kind == "wp_block")
        .map(|p| (p.id, std::mem::take(&mut p.content)))
        .collect()
}

struct Taxonomy {
    /// As WordPress calls it.
    source: String,
    collection: BundleCollection,
    /// Slug there → slug here.
    slugs: BTreeMap<String, String>,
    names: BTreeMap<u64, String>,
}

fn terms(
    export: &Export,
    keys: &mut Taken,
    links: &mut Links,
    site: Option<&Url>,
) -> Vec<Taxonomy> {
    let mut by_taxonomy: BTreeMap<&str, Vec<RawTerm>> = BTreeMap::new();
    let mut known: BTreeSet<(&str, &str)> = BTreeSet::new();
    for term in &export.terms {
        if known.insert((&term.taxonomy, &term.slug)) {
            by_taxonomy
                .entry(&term.taxonomy)
                .or_default()
                .push(term.clone());
        }
    }
    let mut used: BTreeSet<(&str, &str)> = BTreeSet::new();
    // An export of a few posts names terms only where they are used.
    for (taxonomy, slug, name) in export
        .posts
        .iter()
        .filter(|p| !is_internal(&p.kind))
        .flat_map(|p| &p.terms)
    {
        used.insert((taxonomy, slug));
        if known.insert((taxonomy, slug)) {
            by_taxonomy.entry(taxonomy).or_default().push(RawTerm {
                taxonomy: taxonomy.clone(),
                slug: slug.clone(),
                name: name.clone(),
                ..RawTerm::default()
            });
        }
    }
    let paths = site.filter(|_| uses_paths(&export.posts));
    let mut out = Vec::new();
    for (source, mut terms) in by_taxonomy {
        if HIDDEN_TAXONOMIES.contains(&source) {
            continue;
        }
        // Every WordPress site has it; it says nothing when no post does.
        terms.retain(|t| t.slug != "uncategorized" || used.contains(&(source, "uncategorized")));
        terms.sort_by(|a, b| (&a.name, &a.slug).cmp(&(&b.name, &b.slug)));
        let (key, name, singular) = match source {
            "category" => (
                "categories".to_owned(),
                "Categories".into(),
                "Category".into(),
            ),
            "post_tag" => ("tags".to_owned(), "Tags".into(), "Tag".into()),
            _ => {
                let singular = label(source.strip_prefix("pa_").unwrap_or(source));
                let name = plural(&singular);
                let base = match slugify(&name) {
                    s if s.is_empty() => "terms".into(),
                    s => s,
                };
                (keys.unique(&base), name, singular)
            }
        };
        let mut taken = Taken::default();
        let slugs: BTreeMap<String, String> = terms
            .iter()
            .map(|t| {
                let slug = first_slug(&[&t.slug, &t.name], "term", t.id);
                (t.slug.clone(), taken.unique(&slug))
            })
            .collect();
        let parents: BTreeMap<&str, &str> = terms
            .iter()
            .filter(|t| !t.parent.is_empty())
            .map(|t| (t.slug.as_str(), t.parent.as_str()))
            .collect();
        let items = terms
            .iter()
            .map(|t| {
                let slug = slugs.get(&t.slug).cloned().unwrap_or_default();
                if t.id != 0 {
                    links.terms.insert(t.id, (key.clone(), slug.clone()));
                }
                let mut values = BTreeMap::new();
                if let Some(text) = some(&markup::plain(&t.description)) {
                    values.insert("description".to_owned(), FieldValue::Text(text));
                }
                if let Some(parent) = slugs.get(&t.parent).filter(|p| **p != slug) {
                    values.insert("parent".to_owned(), FieldValue::Refs(vec![parent.clone()]));
                }
                BundleItem {
                    id: if t.id == 0 {
                        t.slug.clone()
                    } else {
                        t.id.to_string()
                    },
                    slug,
                    title: match markup::plain(&t.name) {
                        name if name.is_empty() => label(&t.slug),
                        name => name,
                    },
                    status: Status::Published,
                    values,
                    old_address: paths.map(|site| term_address(site, source, &t.slug, &parents)),
                    ..BundleItem::default()
                }
            })
            .collect();
        out.push(Taxonomy {
            source: source.to_owned(),
            names: terms.iter().map(|t| (t.id, t.name.clone())).collect(),
            slugs,
            collection: BundleCollection {
                template: None,
                is_silent: false,
                fields: vec![
                    FieldSpec::new(TITLE, "Name", FieldKind::Text).required(),
                    FieldSpec::new("description", "Description", FieldKind::LongText),
                    FieldSpec::new("parent", "Parent", FieldKind::Ref).target(&key),
                ],
                key,
                kind: CollectionKind::Terms,
                name,
                singular,
                route: None,
                items,
            },
        });
    }
    out
}

/// The first of `names` that can be spelled as a slug, else `term-12`.
fn first_slug(names: &[&str], fallback: &str, id: u64) -> String {
    names
        .iter()
        .map(|n| slugify(&percent_decode(n)))
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| format!("{fallback}-{id}"))
}

/// `/` or `/blog/`: where the old site started.
fn base(site: &Url) -> String {
    match site.path().trim_matches('/') {
        "" => "/".into(),
        path => format!("/{path}/"),
    }
}

/// The export leaves out where archives of a term were. These are the defaults
/// of WordPress and WooCommerce.
fn term_address(site: &Url, taxonomy: &str, slug: &str, parents: &BTreeMap<&str, &str>) -> String {
    let (prefix, nested) = match taxonomy {
        "category" => ("category", true),
        "post_tag" => ("tag", false),
        "product_cat" => ("product-category", true),
        "product_tag" => ("product-tag", false),
        other => (other, false),
    };
    let mut path = vec![slug];
    if nested {
        while let Some(parent) = path.last().and_then(|s| parents.get(s)) {
            if path.contains(parent) || path.len() > 10 {
                break;
            }
            path.push(parent);
        }
    }
    path.reverse();
    format!("{}{prefix}/{}/", base(site), path.join("/"))
}

/// Whether posts had readable addresses, not `/?p=12`.
fn uses_paths(posts: &[RawPost]) -> bool {
    posts
        .iter()
        .filter(|p| p.status == "publish" && !is_internal(&p.kind))
        .any(|p| !p.link.contains('?'))
}

/// Path and query of an address at the old site.
fn relative(link: &str) -> Option<String> {
    // Squarespace writes the same export with paths in place of addresses.
    let url = match link.starts_with('/') && !link.starts_with("//") {
        true => Url::parse("http://localhost").ok()?.join(link).ok()?,
        false => Url::parse(link).ok()?,
    };
    Some(match url.query() {
        Some(query) => format!("{}?{query}", url.path()),
        None => url.path().to_owned(),
    })
}

/// Pages as a tree, from their parents.
fn page_paths(
    posts: &[RawPost],
    site: Option<&Url>,
    links: &mut Links,
    assets: &mut Assets,
) -> Vec<(usize, String)> {
    let pages: BTreeMap<u64, &RawPost> = posts
        .iter()
        .filter(|p| p.kind == "page")
        .map(|p| (p.id, p))
        .collect();
    let home = site.map(base);
    let slug = |p: &RawPost| first_slug(&[&p.name, &p.title], "page", p.id);
    let mut taken = Taken::default();
    let mut out = Vec::new();
    for (index, post) in posts.iter().enumerate().filter(|(_, p)| p.kind == "page") {
        let is_home = post.status == "publish"
            && home.is_some()
            && relative(&post.link) == home
            && taken.reserve("");
        let path = if is_home {
            String::new()
        } else {
            let mut chain = vec![slug(post)];
            let mut seen = BTreeSet::from([post.id]);
            let mut parent = post.parent;
            while let Some(page) = pages.get(&parent).filter(|p| seen.insert(p.id)) {
                chain.push(slug(page));
                parent = page.parent;
            }
            chain.reverse();
            let path = chain.join("/");
            if is_path(&path) {
                taken.unique(&path)
            } else {
                assets.begin(origin("", post), None);
                assets.note(
                    NoteKind::Address,
                    "depth",
                    "The page was nested too deep. It moves to the top level.",
                );
                taken.unique(&slug(post))
            }
        };
        links.posts.insert(post.id, Target::Page(path.clone()));
        out.push((index, path));
    }
    out
}

/// Slugs by position in the export.
fn post_slugs(posts: &[RawPost], kinds: &[Kind], links: &mut Links) -> BTreeMap<usize, String> {
    let mut out = BTreeMap::new();
    for kind in kinds {
        let mut taken = Taken::default();
        for index in &kind.posts {
            let post = &posts[*index];
            let slug = first_slug(
                &[&post.name, &post.title],
                &slugify(&kind.singular),
                post.id,
            );
            let slug = taken.unique(slug.trim_matches('-'));
            links.posts.insert(
                post.id,
                Target::Item {
                    collection: kind.collection.clone(),
                    slug: slug.clone(),
                },
            );
            out.insert(*index, slug);
        }
    }
    out
}

fn origin(collection: &str, post: &RawPost) -> Origin {
    Origin {
        collection: collection.to_owned(),
        id: post.id.to_string(),
        title: markup::plain(&post.title),
    }
}

/// Everyone who wrote something, and their slugs by login.
fn authors(export: &Export) -> (Vec<Author>, BTreeMap<String, String>) {
    let mut taken = Taken::default();
    let mut slugs = BTreeMap::new();
    let mut authors = Vec::new();
    let unnamed = export
        .posts
        .iter()
        .filter(|p| !is_internal(&p.kind) || p.kind == "page")
        .filter(|p| !p.creator.is_empty())
        .map(|p| RawAuthor {
            login: p.creator.clone(),
            ..RawAuthor::default()
        });
    for raw in export.authors.iter().cloned().chain(unnamed) {
        if let Entry::Vacant(slot) = slugs.entry(raw.login.clone()) {
            let author = author(&raw, &mut taken);
            slot.insert(author.slug.clone());
            authors.push(author);
        }
    }
    (authors, slugs)
}

/// Many people sign in with their email address, which must not end up in a
/// public name or address.
fn author(raw: &RawAuthor, taken: &mut Taken) -> Author {
    let full = format!("{} {}", raw.first, raw.last);
    let login = raw.login.split('@').next().unwrap_or("");
    let name = [raw.name.as_str(), full.trim(), login]
        .into_iter()
        .find(|n| !n.is_empty() && !n.contains('@'))
        .unwrap_or("Author")
        .to_owned();
    let slug = match raw.login.contains('@') {
        true => first_slug(&[&name], "author", 0),
        false => first_slug(&[&raw.login, &name], "author", 0),
    };
    Author {
        slug: taken.unique(&slug),
        name: markup::plain(&name),
        email: some(&raw.email),
        ..Author::default()
    }
}

struct Images<'a> {
    uploads: &'a Uploads,
    attached: &'a [u64],
}

impl Library for Images<'_> {
    fn upload(&self, id: u64) -> Option<(&str, &str, &str)> {
        let u = self.uploads.get(&id)?;
        Some((&u.url, &u.alt, &u.caption))
    }

    fn attached(&self) -> Vec<u64> {
        self.attached.to_vec()
    }
}

struct Convert<'a> {
    cx: Context<'a>,
    blocks: &'a BTreeMap<u64, String>,
    attached: &'a BTreeMap<u64, Vec<u64>>,
    /// By login.
    author_slugs: &'a BTreeMap<String, String>,
    site_title: String,
    theme: &'a Theme,
    templates: &'a Templates,
    forms: &'a mut Forms,
    assets: &'a mut Assets,
    parts: &'a mut Parts,
}

/// What pages and items have in common.
struct Common {
    title: String,
    status: Status,
    dates: Dates,
    author: Option<String>,
    seo: SeoFields,
    image: Option<MediaRef>,
    old_address: Option<String>,
}

impl Convert<'_> {
    fn collection(
        &mut self,
        kind: &Kind,
        posts: &[&RawPost],
        slugs: &BTreeMap<usize, String>,
        taxonomies: &[Taxonomy],
        limits: &Limits,
    ) -> BundleCollection {
        let mut taken = reserved_fields();
        let mut specs = article_fields();
        specs.push(FieldSpec::new(AUTHOR, "Author", FieldKind::Ref).target(AUTHORS));
        let used: BTreeSet<&str> = posts
            .iter()
            .flat_map(|p| p.terms.iter().map(|(t, _, _)| t.as_str()))
            .collect();
        let groups: Vec<(&Taxonomy, String)> = taxonomies
            .iter()
            .filter(|t| used.contains(t.source.as_str()))
            .map(|t| {
                let key = field_key(&t.collection.key, &mut taken);
                specs.push(
                    FieldSpec::new(&key, &t.collection.name, FieldKind::MultiRef)
                        .source(&t.source)
                        .target(&t.collection.key),
                );
                (t, key)
            })
            .collect();
        let featured = field_key("featured", &mut taken);
        specs.push(FieldSpec::new(&featured, "Featured", FieldKind::Bool).source("sticky"));
        let room = limits.max_fields.saturating_sub(specs.len());
        let meta = MetaFields::find(posts, &self.cx, &mut taken, room, self.assets);
        specs.extend(meta.specs());

        let mut items = Vec::with_capacity(posts.len());
        for (index, post) in kind.posts.iter().zip(posts) {
            let slug = slugs.get(index).cloned().unwrap_or_default();
            let target = Target::Item {
                collection: kind.collection.clone(),
                slug: slug.clone(),
            };
            let common = self.common(&kind.collection, post, target);
            let body = self.body(post);
            let mut values = meta.values(post, &self.cx, self.assets);
            for (taxonomy, key) in &groups {
                let mut refs: Vec<String> = post
                    .terms
                    .iter()
                    .filter(|(t, _, _)| *t == taxonomy.source)
                    .filter_map(|(_, slug, _)| taxonomy.slugs.get(slug).cloned())
                    .collect();
                refs.dedup();
                if !refs.is_empty() {
                    values.insert(key.clone(), FieldValue::Refs(refs));
                }
            }
            if post.sticky {
                values.insert(featured.clone(), FieldValue::Bool(true));
            }
            items.push(BundleItem {
                id: post.id.to_string(),
                slug,
                title: common.title,
                is_untitled: false,
                status: common.status,
                dates: common.dates,
                author: common.author,
                seo: common.seo,
                excerpt: some(&markup::plain(&post.excerpt)),
                body: some(&body),
                image: common.image,
                values,
                old_address: common.old_address,
                comments: post.approved,
            });
        }
        BundleCollection {
            template: None,
            is_silent: false,
            key: kind.collection.clone(),
            kind: if kind.collection == "posts" {
                CollectionKind::Posts
            } else {
                CollectionKind::Other
            },
            name: kind.name.clone(),
            singular: kind.singular.clone(),
            route: common_route(&items),
            fields: specs,
            items,
        }
    }

    fn page(&mut self, post: &RawPost, path: &str) {
        let common = self.common("", post, Target::Page(path.to_owned()));
        let own = self.own_fields(post);
        let layout = self.layout(post, path, &common.title, &own);
        let body = match &layout {
            Some(_) => String::new(),
            None => self.body(post),
        };
        self.unsaid(post, layout.as_ref(), &body);
        self.parts.pages.push(BundlePage {
            layout,
            id: post.id.to_string(),
            path: path.to_owned(),
            title: common.title,
            status: common.status,
            dates: common.dates,
            author: common.author,
            seo: common.seo,
            body,
            image: common.image,
            old_address: common.old_address,
            position: post.order,
            comments: post.approved,
        });
    }

    /// Compare the page with what the old site kept as its text. Page builders
    /// keep the words there as well, for search engines and for the day
    /// somebody removes the builder.
    fn unsaid(&mut self, post: &RawPost, layout: Option<&Layout>, body: &str) {
        const LISTED: usize = 20;
        let mut said = match layout {
            Some(layout) => Said::layout(layout),
            None => Said::default(),
        };
        said.html(body);
        said.add(&markup::plain(&post.title));
        for words in self.forms.words() {
            said.add(words);
        }
        let old = shortcodes::without(&self.with_patterns(post));
        let missing = said.missing(&words::lines(&old));
        for line in missing.iter().take(LISTED) {
            let line: String = line.chars().take(120).collect();
            self.assets.note(
                NoteKind::Words,
                &line,
                "The old page says this and the new one does not.",
            );
        }
        if missing.len() > LISTED {
            self.assets
                .note(NoteKind::Words, "", "More lines of this page are missing.");
        }
    }

    /// What a form beside the page asked, in the order of the form. Only of a
    /// plugin that shows such forms: other settings of a page are no words.
    fn own_fields(&mut self, post: &RawPost) -> Vec<(FieldSpec, FieldValue)> {
        let is_asked = |key: &str| {
            post.meta(&format!("_{key}"))
                .is_some_and(|v| v.starts_with("field_"))
        };
        for (key, _) in &post.meta {
            let is_known = key.starts_with('_') || fields::is_seo(key) || key == "footnotes";
            if !is_known && !is_asked(key) {
                self.assets.note(
                    NoteKind::Field,
                    key,
                    "Pages have no custom fields. The value stays in the export file.",
                );
            }
        }
        if !post.meta.iter().any(|(key, _)| is_asked(key)) {
            return Vec::new();
        }
        let found = MetaFields::find(&[post], &self.cx, &mut Taken::default(), 100, self.assets);
        let mut values = found.values(post, &self.cx, self.assets);
        let place = |f: &FieldSpec| post.meta.iter().position(|(key, _)| *key == f.source);
        let mut specs: Vec<FieldSpec> = found.specs().filter(|f| is_asked(&f.source)).collect();
        specs.sort_by_key(place);
        let pairs = specs.into_iter().filter_map(|f| {
            let value = values.remove(&f.key)?;
            Some((f, value))
        });
        pairs.collect()
    }

    fn common(&mut self, collection: &str, post: &RawPost, target: Target) -> Common {
        self.assets
            .begin(origin(collection, post), Some(&post.link));
        self.parts.comments.total += post.comments;
        self.parts.comments.approved += post.approved;
        let status = self.status(post);
        let mut dates = Dates {
            created: post.created,
            updated: post.updated,
            ..Dates::default()
        };
        match post.status.as_str() {
            "publish" | "private" => dates.published = post.created,
            "future" if !post.has_password => dates.scheduled = post.created,
            _ => {}
        }
        let old_address = (status == Status::Published)
            .then(|| relative(&post.link))
            .flatten();
        if let Some(address) = &old_address {
            self.old_slugs(post, address, &target);
        }
        let image = post
            .meta("_thumbnail_id")
            .and_then(|id| self.cx.uploads.get(&id.parse().ok()?))
            .and_then(|u| self.assets.media_ref(&u.url, &u.alt));
        if image.is_none() && post.meta("_thumbnail_id").is_some() {
            self.assets.note(
                NoteKind::Media,
                "featured image",
                "The export does not have this picture in its media library.",
            );
        }
        Common {
            title: markup::plain(&post.title),
            status,
            dates,
            author: self.author(&post.creator),
            seo: fields::seo(post, &self.site_title, self.assets),
            image,
            old_address,
        }
    }

    fn status(&mut self, post: &RawPost) -> Status {
        let (name, detail) = match post.status.as_str() {
            "publish" | "future" if post.has_password => (
                "password",
                "It was behind a password. It comes in as a draft, so nothing becomes public.",
            ),
            "publish" => return Status::Published,
            "private" => (
                "private",
                "It was private. It comes in as a draft, so nothing becomes public.",
            ),
            "future" => ("scheduled", "It was waiting for its day at the old site."),
            _ => return Status::Draft,
        };
        self.assets.note(NoteKind::Visibility, name, detail);
        Status::Draft
    }

    fn author(&self, login: &str) -> Option<String> {
        self.author_slugs.get(login).cloned()
    }

    /// Addresses the post had before somebody renamed it.
    fn old_slugs(&mut self, post: &RawPost, address: &str, target: &Target) {
        if post.name.is_empty() || address.contains('?') {
            return;
        }
        for (_, old) in post.all_meta("_wp_old_slug").iter().take(50) {
            let old = old.trim();
            if old.is_empty() || old.contains(['/', '?', '#']) || old == post.name {
                continue;
            }
            let last = format!("/{}", post.name);
            let Some(at) = address.rfind(&last) else {
                continue;
            };
            self.parts.redirects.push(Redirect {
                from: format!("{}/{old}{}", &address[..at], &address[at + last.len()..]),
                to: target.clone(),
            });
        }
    }

    /// The page as sections and blocks, when it is more than a text.
    fn layout(
        &mut self,
        post: &RawPost,
        path: &str,
        title: &str,
        own: &[(FieldSpec, FieldValue)],
    ) -> Option<Layout> {
        let content = self.with_patterns(post);
        let library = Images {
            uploads: self.cx.uploads,
            attached: self.attached.get(&post.id).map_or(&[], Vec::as_slice),
        };
        let around = Around {
            library: &library,
            theme: self.theme,
            templates: self.templates,
        };
        // Themes leave the title of the home page out.
        let title = (!path.is_empty()).then_some(title);
        builders::page(post, &content, own, title, &around, self.forms, self.assets)
    }

    fn body(&mut self, post: &RawPost) -> String {
        let source = self.with_patterns(post);
        let library = Images {
            uploads: self.cx.uploads,
            attached: self.attached.get(&post.id).map_or(&[], Vec::as_slice),
        };
        let html = shortcodes::expand(&source, &library, self.assets);
        richtext::clean(
            &html,
            Options {
                autop: true,
                titles: false,
            },
            self.assets,
        )
    }

    /// Put synced patterns and footnotes where the text refers to them.
    fn with_patterns(&mut self, post: &RawPost) -> String {
        const MARK: &str = "<!-- wp:block {";
        const NOTES: &str = "<!-- wp:footnotes /-->";
        let mut text = post.content.clone();
        for _ in 0..3 {
            if !text.contains(MARK) {
                break;
            }
            let mut room = 8 * 1024 * 1024;
            let mut out = String::with_capacity(text.len());
            let mut rest = text.as_str();
            while let Some(at) = rest.find(MARK) {
                out.push_str(&rest[..at]);
                rest = &rest[at..];
                let end = rest.find("-->").map_or(rest.len(), |n| n + 3);
                let id = rest[..end]
                    .find('{')
                    .zip(rest[..end].rfind('}'))
                    .and_then(|(a, b)| serde_json::from_str::<Value>(rest.get(a..=b)?).ok())
                    .and_then(|v| v.get("ref")?.as_u64());
                match id.and_then(|id| self.blocks.get(&id)) {
                    Some(block) if block.len() <= room => {
                        room -= block.len();
                        out.push_str(block);
                    }
                    _ => self.assets.note(
                        NoteKind::Block,
                        "block",
                        "It shows a synced pattern the export does not have.",
                    ),
                }
                rest = &rest[end..];
            }
            out.push_str(rest);
            text = out;
        }
        if text.contains(NOTES) {
            let notes: Vec<Value> = post
                .meta("footnotes")
                .and_then(|v| serde_json::from_str(v).ok())
                .unwrap_or_default();
            let items: String = notes
                .iter()
                .filter_map(|n| n.get("content")?.as_str())
                .map(|n| format!("<li>{n}</li>"))
                .collect();
            text = text.replacen(NOTES, &format!("<ol>{items}</ol>"), 1);
        }
        text
    }
}

fn reserved_fields() -> Taken {
    let mut taken = Taken::default();
    for key in [
        TITLE, BODY, EXCERPT, IMAGE, AUTHOR, "slug", "status", "id", "url",
    ] {
        taken.reserve(key);
    }
    taken
}
