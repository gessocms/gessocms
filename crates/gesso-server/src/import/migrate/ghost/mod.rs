//! Ghost exports: one JSON file with the tables of the site.

mod cards;

use super::assets::Assets;
use super::build::{article_fields, authors_collection, some, Budget, Parts};
use super::bundle::*;
use super::json::{self, text, Count, Row, Rows};
use super::notes::{NoteKind, Origin};
use super::slug::{is_path, slugify, Taken};
use super::{dates, markup, Limits, ParseError};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;

/// Ghost writes this where the address of the site belongs.
const SITE: &str = "__GHOST_URL__";

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    db: Vec<Export>,
    data: Option<Tables>,
}

#[derive(Deserialize)]
struct Export {
    data: Option<Tables>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Tables {
    posts: Rows<Post>,
    posts_meta: Rows<PostMeta>,
    posts_tags: Rows<Link>,
    posts_authors: Rows<Link>,
    tags: Rows<Tag>,
    users: Rows<User>,
    settings: Rows<Setting>,
    comments: Count,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Post {
    #[serde(deserialize_with = "text")]
    id: String,
    #[serde(deserialize_with = "text")]
    title: String,
    #[serde(deserialize_with = "text")]
    slug: String,
    #[serde(deserialize_with = "text")]
    html: String,
    #[serde(deserialize_with = "text")]
    lexical: String,
    #[serde(deserialize_with = "text")]
    mobiledoc: String,
    #[serde(deserialize_with = "text")]
    feature_image: String,
    #[serde(deserialize_with = "text")]
    featured: String,
    #[serde(rename = "type", deserialize_with = "text")]
    kind: String,
    /// Before Ghost 3 pages were posts with a flag.
    #[serde(deserialize_with = "text")]
    page: String,
    #[serde(deserialize_with = "text")]
    status: String,
    #[serde(deserialize_with = "text")]
    visibility: String,
    #[serde(deserialize_with = "text")]
    created_at: String,
    #[serde(deserialize_with = "text")]
    updated_at: String,
    #[serde(deserialize_with = "text")]
    published_at: String,
    #[serde(deserialize_with = "text")]
    custom_excerpt: String,
    #[serde(deserialize_with = "text")]
    canonical_url: String,
    #[serde(deserialize_with = "text")]
    author_id: String,
    #[serde(deserialize_with = "text")]
    meta_title: String,
    #[serde(deserialize_with = "text")]
    meta_description: String,
    #[serde(deserialize_with = "text")]
    codeinjection_head: String,
    #[serde(deserialize_with = "text")]
    codeinjection_foot: String,
}

impl Row for Post {
    fn settle(&mut self) {
        // The same article up to three times: one is enough.
        if !self.html.trim().is_empty() {
            self.lexical = String::new();
            self.mobiledoc = String::new();
        } else if !self.lexical.is_empty() {
            self.mobiledoc = String::new();
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct PostMeta {
    #[serde(deserialize_with = "text")]
    post_id: String,
    #[serde(deserialize_with = "text")]
    meta_title: String,
    #[serde(deserialize_with = "text")]
    meta_description: String,
    #[serde(deserialize_with = "text")]
    og_image: String,
    #[serde(deserialize_with = "text")]
    feature_image_alt: String,
    #[serde(deserialize_with = "text")]
    feature_image_caption: String,
}

/// A row that joins a post with a tag or an author.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Link {
    #[serde(deserialize_with = "text")]
    post_id: String,
    #[serde(deserialize_with = "text")]
    tag_id: String,
    #[serde(deserialize_with = "text")]
    author_id: String,
    #[serde(deserialize_with = "text")]
    sort_order: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Tag {
    #[serde(deserialize_with = "text")]
    id: String,
    #[serde(deserialize_with = "text")]
    name: String,
    #[serde(deserialize_with = "text")]
    slug: String,
    #[serde(deserialize_with = "text")]
    description: String,
    #[serde(deserialize_with = "text")]
    feature_image: String,
    #[serde(deserialize_with = "text")]
    visibility: String,
    #[serde(deserialize_with = "text")]
    meta_title: String,
    #[serde(deserialize_with = "text")]
    meta_description: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct User {
    #[serde(deserialize_with = "text")]
    id: String,
    #[serde(deserialize_with = "text")]
    name: String,
    #[serde(deserialize_with = "text")]
    slug: String,
    #[serde(deserialize_with = "text")]
    email: String,
    #[serde(deserialize_with = "text")]
    bio: String,
    #[serde(deserialize_with = "text")]
    website: String,
    #[serde(deserialize_with = "text")]
    profile_image: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Setting {
    #[serde(deserialize_with = "text")]
    key: String,
    #[serde(deserialize_with = "text")]
    value: String,
}

impl Row for PostMeta {}
impl Row for Link {}
impl Row for Tag {}
impl Row for User {}
impl Row for Setting {
    fn settle(&mut self) {
        // Settings hold keys and passwords of other services.
        let used = [
            "title",
            "description",
            "lang",
            "locale",
            "navigation",
            "secondary_navigation",
        ];
        if !used.contains(&self.key.as_str()) {
            self.value = String::new();
        }
    }
}

/// Files of the site, when they come in the same archive.
pub fn read<R: Read>(
    input: R,
    limits: &Limits,
    budget: &mut Budget,
    mut assets: Assets,
) -> Result<ImportBundle, ParseError> {
    let file: File = json::from_reader(input, limits)?;
    let mut tables = file
        .data
        .or_else(|| file.db.into_iter().find_map(|e| e.data))
        .ok_or(ParseError::Unknown)?;
    for _ in 0..tables.posts.list.len() + tables.tags.list.len() + tables.users.list.len() {
        budget.item()?;
    }
    let site = assets
        .site()
        .map(|u| u.as_str().trim_end_matches('/').to_owned());
    let site = site.as_deref();
    let mut parts = Parts::new(Format::Ghost);
    let setting = |key: &str| {
        tables
            .settings
            .list
            .iter()
            .find(|s| s.key == key)
            .and_then(|s| some(&s.value))
    };
    parts.site = SiteInfo {
        title: setting("title").unwrap_or_default(),
        description: setting("description").unwrap_or_default(),
        url: site.map(str::to_owned),
        language: setting("locale").or_else(|| setting("lang")),
    };
    let menus = [
        ("Navigation", setting("navigation")),
        ("Secondary navigation", setting("secondary_navigation")),
    ];
    parts.comments.total = tables.comments.0;

    let users = authors(&tables, &mut assets, &mut parts, site);
    let tags = tags(&tables, &mut assets, &mut parts, site);
    let posts = std::mem::take(&mut tables.posts.list);
    articles(
        posts,
        &tables,
        &users,
        &tags,
        limits,
        &mut assets,
        &mut parts,
        site,
    )?;

    for (name, json) in menus {
        let items = json
            .map(|j| menu(&j, &parts, &mut assets, site))
            .unwrap_or_default();
        if !items.is_empty() {
            parts.menus.push(Menu {
                name: name.into(),
                items,
            });
        }
    }
    parts.finish(assets)
}

/// Fill in the address of the site. Without one, links stay root-relative.
fn placed(text: &str, site: Option<&str>) -> String {
    text.replace(SITE, site.unwrap_or(""))
}

fn picture(src: &str, alt: &str, assets: &mut Assets, site: Option<&str>) -> Option<MediaRef> {
    assets.media_ref(&placed(&some(src)?, site), alt)
}

fn origin(collection: &str, id: &str, title: &str) -> Origin {
    Origin {
        collection: collection.into(),
        id: id.into(),
        title: title.into(),
    }
}

fn first_slug(names: [&str; 2], fallback: &str) -> String {
    names
        .iter()
        .map(|n| slugify(n))
        .find(|s| !s.is_empty())
        .unwrap_or_else(|| fallback.to_owned())
}

/// Everyone who wrote something. Returns slugs by user id.
fn authors(
    tables: &Tables,
    assets: &mut Assets,
    parts: &mut Parts,
    site: Option<&str>,
) -> BTreeMap<String, String> {
    let wrote: BTreeSet<&str> = tables
        .posts_authors
        .list
        .iter()
        .map(|l| l.author_id.as_str())
        .chain(tables.posts.list.iter().map(|p| p.author_id.as_str()))
        .collect();
    let mut taken = Taken::default();
    let mut slugs = BTreeMap::new();
    for user in tables
        .users
        .list
        .iter()
        .filter(|u| wrote.contains(u.id.as_str()))
    {
        assets.begin(origin(AUTHORS, &user.id, &user.name), None);
        let slug = taken.unique(&first_slug([&user.slug, &user.name], "author"));
        slugs.insert(user.id.clone(), slug.clone());
        parts.authors.push(Author {
            slug,
            name: user.name.clone(),
            email: some(&user.email),
            bio: user.bio.clone(),
            website: some(&user.website).and_then(|w| assets.link(&w)),
            image: picture(&user.profile_image, &user.name, assets, site),
        });
    }
    if !parts.authors.is_empty() {
        let collection =
            authors_collection(&parts.authors, |a| Some(format!("/author/{}/", a.slug)));
        parts.collections.push(collection);
    }
    slugs
}

fn tags(
    tables: &Tables,
    assets: &mut Assets,
    parts: &mut Parts,
    site: Option<&str>,
) -> BTreeMap<String, String> {
    let mut taken = Taken::default();
    let mut slugs = BTreeMap::new();
    let mut items = Vec::new();
    for tag in &tables.tags.list {
        assets.begin(origin("tags", &tag.id, &tag.name), None);
        if tag.visibility == "internal" || tag.name.starts_with('#') {
            assets.note(
                NoteKind::ContentType,
                "internal tag",
                "Internal tags steer the old theme and are left out.",
            );
            continue;
        }
        let slug = taken.unique(&first_slug([&tag.slug, &tag.name], "tag"));
        slugs.insert(tag.id.clone(), slug.clone());
        let mut values = BTreeMap::new();
        if let Some(text) = some(&markup::plain(&tag.description)) {
            values.insert("description".to_owned(), FieldValue::Text(text));
        }
        items.push(BundleItem {
            id: tag.id.clone(),
            old_address: Some(format!("/tag/{}/", tag.slug)),
            slug,
            title: tag.name.clone(),
            status: Status::Published,
            seo: SeoFields {
                title: some(&tag.meta_title),
                description: some(&tag.meta_description),
                ..SeoFields::default()
            },
            image: picture(&tag.feature_image, "", assets, site),
            values,
            ..BundleItem::default()
        });
    }
    parts.collections.push(BundleCollection {
        template: None,
        is_silent: false,
        key: "tags".into(),
        kind: CollectionKind::Terms,
        name: "Tags".into(),
        singular: "Tag".into(),
        route: None,
        fields: vec![
            FieldSpec::new(TITLE, "Name", FieldKind::Text).required(),
            FieldSpec::new("description", "Description", FieldKind::LongText),
            FieldSpec::new(IMAGE, "Image", FieldKind::Image),
        ],
        items,
    });
    slugs
}

/// Ids joined with each post, in their order.
fn joined<'a>(
    links: &'a [Link],
    id: impl Fn(&'a Link) -> &'a str,
) -> BTreeMap<&'a str, Vec<&'a str>> {
    let mut map: BTreeMap<&str, Vec<(i64, &str)>> = BTreeMap::new();
    for link in links {
        let order = link.sort_order.parse().unwrap_or(0);
        map.entry(&link.post_id)
            .or_default()
            .push((order, id(link)));
    }
    map.into_iter()
        .map(|(post, mut list)| {
            list.sort_by_key(|(order, _)| *order);
            (post, list.into_iter().map(|(_, id)| id).collect())
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn articles(
    posts: Vec<Post>,
    tables: &Tables,
    users: &BTreeMap<String, String>,
    tags: &BTreeMap<String, String>,
    limits: &Limits,
    assets: &mut Assets,
    parts: &mut Parts,
    site: Option<&str>,
) -> Result<(), ParseError> {
    let meta: BTreeMap<&str, &PostMeta> = tables
        .posts_meta
        .list
        .iter()
        .map(|m| (m.post_id.as_str(), m))
        .collect();
    let empty = PostMeta::default();
    let post_tags = joined(&tables.posts_tags.list, |l| &l.tag_id);
    let post_authors = joined(&tables.posts_authors.list, |l| &l.author_id);
    let mut taken = Taken::default();
    let mut paths = Taken::default();
    let mut items = Vec::new();
    for post in posts {
        let is_page = post.kind == "page" || post.page == "1";
        let collection = if is_page { "" } else { "posts" };
        let address = format!("/{}/", post.slug);
        assets.begin(origin(collection, &post.id, &post.title), Some(&address));
        let meta = meta.get(post.id.as_str()).copied().unwrap_or(&empty);
        let status = status(&post, assets);
        let millis = |s: &str| dates::millis(s).or_else(|| s.parse().ok());
        let published = millis(&post.published_at);
        let dates = Dates {
            created: millis(&post.created_at),
            updated: millis(&post.updated_at),
            published: published.filter(|_| post.status != "scheduled"),
            // Not what only members were going to read.
            scheduled: published.filter(|_| {
                post.status == "scheduled" && matches!(post.visibility.as_str(), "public" | "")
            }),
        };
        if !post.codeinjection_head.is_empty() || !post.codeinjection_foot.is_empty() {
            assets.note(
                NoteKind::Element,
                "code injection",
                "Scripts and styles added to this page are not imported.",
            );
        }
        let source = if !post.html.trim().is_empty() {
            post.html.clone()
        } else if !post.lexical.is_empty() {
            cards::from_lexical(&post.lexical, assets)
        } else {
            cards::from_mobiledoc(&post.mobiledoc, assets)
        };
        let body = cards::clean(&placed(&source, site), assets);
        if body.len() > limits.max_text {
            return Err(ParseError::TooLarge("text"));
        }
        let image = picture(&post.feature_image, &meta.feature_image_alt, assets, site);
        let seo = SeoFields {
            title: some(&meta.meta_title).or_else(|| some(&post.meta_title)),
            description: some(&meta.meta_description).or_else(|| some(&post.meta_description)),
            image: picture(&meta.og_image, "", assets, site),
            canonical: some(&placed(&post.canonical_url, site)).filter(|u| super::infer::is_url(u)),
            noindex: false,
        };
        let mut authors: Vec<String> = post_authors
            .get(post.id.as_str())
            .map(Vec::as_slice)
            .unwrap_or(&[post.author_id.as_str()])
            .iter()
            .filter_map(|id| users.get(*id).cloned())
            .collect();
        let author = (!authors.is_empty()).then(|| authors.remove(0));
        let old_address = (status == Status::Published).then_some(address);
        if is_page {
            let slug = first_slug([&post.slug, &post.title], "page");
            let path = paths.unique(if is_path(&slug) { &slug } else { "page" });
            parts.pages.push(BundlePage {
                layout: None,
                id: post.id,
                path,
                title: post.title,
                status,
                dates,
                author,
                seo,
                body,
                image,
                old_address,
                position: 0,
                comments: 0,
            });
            continue;
        }
        let slug = taken.unique(&first_slug([&post.slug, &post.title], "post"));
        let mut values = BTreeMap::new();
        let refs: Vec<String> = post_tags
            .get(post.id.as_str())
            .into_iter()
            .flatten()
            .filter_map(|id| tags.get(*id).cloned())
            .collect();
        if !refs.is_empty() {
            values.insert("tags".to_owned(), FieldValue::Refs(refs));
        }
        if !authors.is_empty() {
            values.insert("co_authors".to_owned(), FieldValue::Refs(authors));
        }
        if post.featured == "1" {
            values.insert("featured".to_owned(), FieldValue::Bool(true));
        }
        if let Some(caption) = some(&markup::plain(&meta.feature_image_caption)) {
            values.insert("image_caption".to_owned(), FieldValue::Text(caption));
        }
        items.push(BundleItem {
            id: post.id,
            slug,
            title: post.title,
            is_untitled: false,
            status,
            dates,
            author,
            seo,
            excerpt: some(&post.custom_excerpt),
            body: some(&body),
            image,
            values,
            old_address,
            comments: 0,
        });
    }
    let mut fields = article_fields();
    fields.extend([
        FieldSpec::new("image_caption", "Image caption", FieldKind::LongText)
            .source("feature_image_caption"),
        FieldSpec::new(AUTHOR, "Author", FieldKind::Ref).target(AUTHORS),
        FieldSpec::new("co_authors", "Co-authors", FieldKind::MultiRef)
            .source("authors")
            .target(AUTHORS),
        FieldSpec::new("tags", "Tags", FieldKind::MultiRef).target("tags"),
        FieldSpec::new("featured", "Featured", FieldKind::Bool),
    ]);
    parts.collections.push(BundleCollection {
        template: None,
        is_silent: false,
        key: "posts".into(),
        kind: CollectionKind::Posts,
        name: "Posts".into(),
        singular: "Post".into(),
        route: None,
        fields,
        items,
    });
    Ok(())
}

fn status(post: &Post, assets: &mut Assets) -> Status {
    let (name, detail) = match (post.status.as_str(), post.visibility.as_str()) {
        ("published", "public" | "") => return Status::Published,
        ("published", _) => (
            "members only",
            "Only members could read it. It comes in as a draft, so nothing becomes public.",
        ),
        ("sent", _) => (
            "newsletter",
            "It was sent by email and never on the site. It comes in as a draft.",
        ),
        ("scheduled", _) => ("scheduled", "It was waiting for its day at the old site."),
        _ => return Status::Draft,
    };
    assets.note(NoteKind::Visibility, name, detail);
    Status::Draft
}

fn menu(json: &str, parts: &Parts, assets: &mut Assets, site: Option<&str>) -> Vec<MenuItem> {
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct Entry {
        label: String,
        url: String,
    }
    let entries: Vec<Entry> = serde_json::from_str(json).unwrap_or_default();
    entries
        .into_iter()
        .take(200)
        .filter_map(|e| {
            let href = assets.link(&placed(&e.url, site))?;
            let page = parts.pages.iter().find(|p| {
                p.old_address
                    .as_deref()
                    .is_some_and(|a| a.trim_matches('/') == href.trim_matches('/'))
            });
            Some(MenuItem {
                label: e.label,
                target: match page {
                    Some(page) => Target::Page(page.path.clone()),
                    None => Target::Url(href),
                },
                children: Vec::new(),
            })
        })
        .collect()
}
