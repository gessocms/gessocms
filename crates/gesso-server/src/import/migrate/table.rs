//! Rows with named values, whatever file they come from, as collections.
//! Well-known names such as `title` or `pubDate` are understood; the others
//! become fields with a type taken from their values.

use super::assets::Assets;
use super::build::{article_fields, authors_collection, field_key, label, some, Budget, Parts};
use super::bundle::*;
use super::infer::{self, Column, Guess};
use super::notes::{NoteKind, Origin};
use super::richtext::{self, Options};
use super::slug::{slugify, Taken};
use super::{dates, markdown, markup, Limits, ParseError};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

/// Choices a list field may have before it is kept as plain data.
const MAX_CHOICES: usize = 100;

pub struct Table {
    /// Name for people, and the key once it is a slug.
    pub name: String,
    pub kind: CollectionKind,
    /// Column names as written, unique.
    pub names: Vec<String>,
    pub rows: Vec<Row>,
    /// What a row without any status is.
    pub status: Status,
    /// Folder at the old site its items were in, when addresses are a guess.
    pub folder: Option<String>,
}

/// One row, and what is known about it from outside its columns.
#[derive(Default)]
pub struct Row {
    pub id: String,
    /// In the order of [`Table::names`]. May be shorter.
    pub cells: Vec<Value>,
    pub title: Option<String>,
    pub slug: Option<String>,
    /// HTML, not cleaned yet.
    pub body: Option<String>,
    pub address: Option<String>,
    pub published: Option<i64>,
    pub is_draft: bool,
    /// Folder relative files are looked up in.
    pub dir: String,
}

/// A row whose values still have their names.
pub type Keyed = (Row, Map<String, Value>);

/// Columns with a meaning of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    Id,
    Title,
    Slug,
    Body,
    Excerpt,
    Description,
    Image,
    ImageAlt,
    Author,
    Tags,
    Categories,
    Created,
    Updated,
    Published,
    /// `draft`, `published`, …
    Status,
    Draft,
    Archived,
    SeoTitle,
    SeoDescription,
    SeoImage,
    Canonical,
    Noindex,
    /// Path at the old site.
    Address,
    /// Older paths that were redirects already.
    Aliases,
    /// Of use to the old system only.
    Ignored,
}

fn role(name: &str) -> Option<Role> {
    let name: String = name
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    Some(match name.as_str() {
        "id" | "itemid" | "uuid" | "key" => Role::Id,
        "title" | "name" | "headline" | "posttitle" | "heading" => Role::Title,
        "slug" | "handle" | "postname" | "urlslug" => Role::Slug,
        "body" | "content" | "html" | "postbody" | "postcontent" | "text" | "bodyhtml"
        | "contenthtml" | "markdown" => Role::Body,
        "excerpt" | "summary" | "postsummary" | "teaser" | "intro" | "postexcerpt" => Role::Excerpt,
        "description" | "shortdescription" => Role::Description,
        "image" | "featuredimage" | "featureimage" | "mainimage" | "heroimage" | "coverimage"
        | "cover" | "photo" | "picture" | "avatar" | "thumbnail" | "thumbnailimage" | "banner"
        | "hero" | "ogimageurl" | "featuredimg" => Role::Image,
        "imagealt" | "heroimagealt" | "featuredimagealt" | "coverimagealt" | "alt" => {
            Role::ImageAlt
        }
        "author" | "authors" | "writer" | "byline" | "creator" => Role::Author,
        "tags" | "tag" | "keywords" | "labels" => Role::Tags,
        "category" | "categories" | "section" | "topics" | "topic" => Role::Categories,
        "created" | "createdat" | "createdon" | "createddate" | "datecreated" | "createdtime" => {
            Role::Created
        }
        "updated" | "updatedat" | "updatedon" | "lastmod" | "lastmodified" | "lastmodifiedat"
        | "modified" | "modifiedat" | "updateddate" | "dateupdated" | "datemodified" => {
            Role::Updated
        }
        "date" | "pubdate" | "publishdate" | "published" | "publishedat" | "publishedon"
        | "datepublished" | "publisheddate" | "postdate" => Role::Published,
        "status" | "state" | "poststatus" => Role::Status,
        "draft" | "isdraft" => Role::Draft,
        "archived" | "isarchived" => Role::Archived,
        "seotitle" | "metatitle" | "titletag" => Role::SeoTitle,
        "seodescription" | "metadescription" => Role::SeoDescription,
        "ogimage" | "opengraphimage" | "socialimage" | "seoimage" => Role::SeoImage,
        "canonical" | "canonicalurl" => Role::Canonical,
        "noindex" => Role::Noindex,
        "permalink" | "path" => Role::Address,
        "aliases" | "alias" | "redirectfrom" | "redirects" => Role::Aliases,
        "collectionid" | "localeid" | "layout" | "template" | "createdby" | "updatedby"
        | "publishedby" | "locale" | "cmslocaleid" => Role::Ignored,
        _ => return None,
    })
}

/// Whether a name has a meaning of its own.
pub fn is_known(name: &str) -> bool {
    role(name).is_some()
}

/// Groupings and authors shared by all tables of an export.
#[derive(Default)]
struct Shared {
    tags: Group,
    categories: Group,
    authors: Group,
}

/// Terms by their name.
#[derive(Default)]
struct Group {
    by_name: BTreeMap<String, String>,
    taken: Taken,
}

impl Group {
    fn slug(&mut self, name: &str, fallback: &str) -> String {
        let key = name.to_lowercase();
        if let Some(slug) = self.by_name.get(&key) {
            return slug.clone();
        }
        let base = match slugify(name) {
            s if s.is_empty() => fallback.to_owned(),
            s => s,
        };
        let slug = self.taken.unique(&base);
        self.by_name.insert(key, slug.clone());
        slug
    }
}

/// Turn tables into collections and add them to `parts`.
pub fn convert(
    tables: Vec<Table>,
    parts: &mut Parts,
    limits: &Limits,
    budget: &mut Budget,
    assets: &mut Assets,
) -> Result<(), ParseError> {
    let mut prepared: Vec<Prepared> = tables
        .into_iter()
        .filter(|t| !t.rows.is_empty())
        .map(Prepared::new)
        .collect();
    // Slugs of every table, to recognise columns that point at another one.
    let sets: Vec<BTreeSet<String>> = prepared.iter().map(Prepared::targets).collect();
    for table in &mut prepared {
        table.free_references(&sets);
    }
    let mut keys = Taken::default();
    for (role, key) in [
        (Role::Tags, "tags"),
        (Role::Categories, "categories"),
        (Role::Author, AUTHORS),
    ] {
        if prepared.iter().any(|p| p.find(role).is_some()) {
            keys.reserve(key);
        }
    }
    for table in &mut prepared {
        let base = match slugify(&table.table.name) {
            s if s.is_empty() => "items".to_owned(),
            s => s,
        };
        table.key = keys.unique(&base);
    }
    let slugs: BTreeMap<String, BTreeSet<String>> = prepared
        .iter()
        .zip(sets)
        .filter(|(_, set)| !set.is_empty())
        .map(|(p, set)| (p.key.clone(), set))
        .collect();
    let mut shared = Shared::default();
    let mut names = Names::default();
    for table in prepared {
        for _ in &table.table.rows {
            budget.item()?;
        }
        let collection = table.convert(&slugs, &mut shared, &mut names, parts, limits, assets);
        parts.collections.push(collection);
    }
    names.collections(parts);
    Ok(())
}

/// Names as first written, by slug.
#[derive(Default)]
struct Names {
    tags: BTreeMap<String, String>,
    categories: BTreeMap<String, String>,
    authors: BTreeMap<String, Author>,
}

impl Names {
    fn collections(self, parts: &mut Parts) {
        for (key, name, singular, terms) in [
            ("tags", "Tags", "Tag", self.tags),
            ("categories", "Categories", "Category", self.categories),
        ] {
            let items = terms
                .into_iter()
                .map(|(slug, title)| BundleItem {
                    id: slug.clone(),
                    slug,
                    title,
                    status: Status::Published,
                    ..BundleItem::default()
                })
                .collect();
            parts.collections.push(BundleCollection {
                template: None,
                is_silent: false,
                key: key.into(),
                kind: CollectionKind::Terms,
                name: name.into(),
                singular: singular.into(),
                route: None,
                fields: vec![FieldSpec::new(TITLE, "Name", FieldKind::Text).required()],
                items,
            });
        }
        parts.authors.extend(self.authors.into_values());
        if !parts.authors.is_empty() {
            let collection = authors_collection(&parts.authors, |_| None);
            parts.collections.push(collection);
        }
    }
}

struct Prepared {
    table: Table,
    key: String,
    roles: BTreeMap<usize, Role>,
    /// By row.
    slugs: Vec<String>,
    /// `None`: the file has none for this row.
    titles: Vec<Option<String>>,
}

impl Prepared {
    fn new(table: Table) -> Self {
        let mut roles: BTreeMap<usize, Role> = BTreeMap::new();
        let mut used = BTreeSet::new();
        for (i, name) in table.names.iter().enumerate() {
            // The first column of a kind has the role; later ones are fields.
            if let Some(role) = role(name) {
                if role == Role::Ignored || used.insert(role) {
                    roles.insert(i, role);
                }
            }
        }
        let find = |role: Role| roles.iter().find(|(_, r)| **r == role).map(|(i, _)| *i);
        let (title, slug) = (find(Role::Title), find(Role::Slug));
        // Without a title the first text column names the rows.
        let title = title.or_else(|| {
            let is_free = |i: &usize| !roles.contains_key(i);
            (0..table.names.len()).filter(is_free).find(|i| {
                table.rows.iter().any(|r| {
                    r.cells
                        .get(*i)
                        .is_some_and(|v| v.as_str().is_some_and(|s| !s.is_empty()))
                })
            })
        });
        if let Some(i) = title.filter(|_| table.rows.iter().all(|r| r.title.is_none())) {
            roles.insert(i, Role::Title);
        }
        let mut taken = Taken::default();
        let mut slugs = Vec::with_capacity(table.rows.len());
        let mut titles = Vec::with_capacity(table.rows.len());
        for (i, row) in table.rows.iter().enumerate() {
            let cell = |at: Option<usize>| at.and_then(|at| words(row.cells.get(at)?));
            let own = cell(slug).or_else(|| row.slug.clone());
            let name = cell(title)
                .or_else(|| row.title.clone())
                .map(|t| markup::plain(&t));
            let base = own
                .iter()
                .map(|s| slugify(s.rsplit('/').find(|s| !s.is_empty()).unwrap_or(s)))
                .chain(name.iter().map(|n| slugify(n)))
                .chain(std::iter::once(slugify(&format!("item-{}", row.id))))
                .find(|s| !s.is_empty())
                .unwrap_or_else(|| format!("item-{}", i + 1));
            slugs.push(taken.unique(&base));
            titles.push(name.filter(|name| !name.is_empty()));
        }
        Self {
            table,
            key: String::new(),
            roles,
            slugs,
            titles,
        }
    }

    fn find(&self, role: Role) -> Option<usize> {
        self.roles
            .iter()
            .find(|(_, r)| **r == role)
            .map(|(i, _)| *i)
    }

    /// What a column of another table can point at.
    fn targets(&self) -> BTreeSet<String> {
        match self.find(Role::Slug) {
            Some(_) => self.slugs.iter().cloned().collect(),
            None => BTreeSet::new(),
        }
    }

    /// `author` holds names in most files, but slugs of a table of authors in
    /// a relational one.
    fn free_references(&mut self, sets: &[BTreeSet<String>]) {
        for role in [Role::Author, Role::Tags, Role::Categories] {
            let Some(i) = self.find(role) else { continue };
            let values = || {
                self.table
                    .rows
                    .iter()
                    .filter_map(|r| r.cells.get(i))
                    .flat_map(list)
            };
            let points = |set: &&BTreeSet<String>| values().all(|v| set.contains(&v));
            if values().next().is_some() && sets.iter().any(|s| points(&s)) {
                self.roles.remove(&i);
            }
        }
    }

    fn convert(
        self,
        slugs: &BTreeMap<String, BTreeSet<String>>,
        shared: &mut Shared,
        names: &mut Names,
        parts: &mut Parts,
        limits: &Limits,
        assets: &mut Assets,
    ) -> BundleCollection {
        let Self {
            table,
            key,
            roles,
            slugs: own_slugs,
            titles,
        } = self;
        let mut taken = Taken::default();
        for name in ["slug", "status", "id", "url"] {
            taken.reserve(name);
        }
        let mut specs = article_fields();
        let has = |role: Role| roles.values().any(|r| *r == role);
        if has(Role::Author) {
            specs.extend([
                FieldSpec::new(AUTHOR, "Author", FieldKind::Ref).target(AUTHORS),
                FieldSpec::new("co_authors", "Co-authors", FieldKind::MultiRef)
                    .source("authors")
                    .target(AUTHORS),
            ]);
        }
        for (role, key, name) in [
            (Role::Tags, "tags", "Tags"),
            (Role::Categories, "categories", "Categories"),
        ] {
            if has(role) {
                specs.push(FieldSpec::new(key, name, FieldKind::MultiRef).target(key));
            }
        }
        for spec in &specs {
            taken.reserve(&spec.key);
        }
        // The column with the day of publication is shown with the others, so
        // that people see what becomes of it.
        let day = roles.iter().find(|(_, r)| **r == Role::Published);
        let day = day.map(|(i, _)| *i);
        let mut fields: Vec<(usize, Field)> = Vec::new();
        for (i, name) in table.names.iter().enumerate() {
            if roles.contains_key(&i) && day != Some(i) {
                continue;
            }
            let cells = || table.rows.iter().filter_map(|r| r.cells.get(i));
            let filled = cells().filter(|v| !is_blank(v)).count();
            if filled == 0 || (day == Some(i) && cells().all(|v| is_blank(v) || is_flag(v))) {
                continue;
            }
            if fields.len() + specs.len() >= limits.max_fields {
                assets.notes.add_many(
                    NoteKind::Field,
                    name,
                    "The content type has too many fields. This one was left out.",
                    None,
                    filled,
                );
                continue;
            }
            let mut field = Field::find(name, cells, slugs, &mut taken);
            if day == Some(i) {
                field.spec.day = match name.trim().eq_ignore_ascii_case("date") {
                    true => Day::Maybe,
                    false => Day::Yes,
                };
                let read = cells().filter_map(words);
                let read = read.filter(|t| dates::millis(t).is_some()).count();
                if !is_day(field.spec.kind) && read * 2 > filled {
                    (field.spec.kind, field.guess.kind) =
                        (FieldKind::DateTime, FieldKind::DateTime);
                }
            }
            if field.ambiguous {
                assets.notes.add_many(
                    NoteKind::Field,
                    name,
                    "These look like dates, but nothing tells the day from the month. They stay text.",
                    None,
                    filled,
                );
            }
            fields.push((i, field));
        }
        specs.extend(fields.iter().map(|(_, f)| f.spec.clone()));

        // `url` may be the page itself or a link to anywhere.
        let address = roles
            .iter()
            .find(|(_, r)| **r == Role::Address)
            .map(|(i, _)| *i);
        let mut items = Vec::with_capacity(table.rows.len());
        let mut is_silent = table.status == Status::Draft;
        for ((row, slug), title) in table.rows.into_iter().zip(own_slugs).zip(titles) {
            let is_untitled = title.is_none();
            let title = title.unwrap_or_else(|| label(&slug));
            let origin = Origin {
                collection: key.clone(),
                id: row.id.clone(),
                title: title.clone(),
            };
            let old = address
                .and_then(|i| words(row.cells.get(i)?))
                .filter(|a| a.starts_with(['/', 'h']) && !a.contains(['{', ' ']))
                .and_then(|a| path_of(&a))
                .or_else(|| row.address.clone())
                .or_else(|| Some(format!("/{}/{slug}/", table.folder.as_ref()?)));
            assets.begin(origin, old.as_deref());
            assets.files().dir.clone_from(&row.dir);
            let mut item = BundleItem {
                id: row.id.clone(),
                slug,
                title,
                is_untitled,
                ..BundleItem::default()
            };
            let cell = |role: Role| {
                roles
                    .iter()
                    .find(|(_, r)| **r == role)
                    .and_then(|(i, _)| row.cells.get(*i))
                    .filter(|v| !is_blank(v))
            };
            let text = |role: Role| cell(role).and_then(words);
            let moment = |role: Role| text(role).and_then(|t| dates::millis(&t));
            let mut published = || {
                let (_, field) = fields.iter().find(|(i, _)| Some(*i) == day)?;
                match field.value(cell(Role::Published)?, assets)? {
                    FieldValue::Date(day) => dates::millis(&day),
                    FieldValue::DateTime(ms) => Some(ms),
                    _ => None,
                }
            };

            item.dates = Dates {
                created: moment(Role::Created),
                updated: moment(Role::Updated),
                published: published().or(row.published),
                scheduled: None,
            };
            let said = match row.is_draft {
                true => Some(Status::Draft),
                false => status(&cell, assets),
            };
            is_silent &= said.is_none();
            item.status = said.unwrap_or(table.status);
            if is_untitled {
                item.status = Status::Draft;
                assets.note(
                    NoteKind::Visibility,
                    "untitled",
                    "The file has no title for it. It comes in as a draft with a name made for it, so nobody sees that name before you.",
                );
            }
            let body = match cell(Role::Body) {
                Some(v) => words(v).map(|t| as_html(&t)),
                None => row.body,
            };
            item.body = body
                .map(|html| {
                    let autop = !html.contains("<p");
                    richtext::clean(
                        &html,
                        Options {
                            autop,
                            titles: false,
                        },
                        assets,
                    )
                })
                .map(|html| without_title(html, &item.title))
                .filter(|h| !h.is_empty());
            let description = text(Role::Description).map(|t| markup::plain(&t));
            item.excerpt = text(Role::Excerpt)
                .map(|t| markup::plain(&t))
                .or_else(|| description.clone())
                .and_then(|t| some(&t));
            item.seo = SeoFields {
                title: text(Role::SeoTitle),
                description: text(Role::SeoDescription).or(description),
                image: cell(Role::SeoImage).and_then(|v| image(v, "", assets)),
                canonical: text(Role::Canonical).filter(|u| infer::is_url(u)),
                noindex: cell(Role::Noindex).and_then(flag) == Some(true),
            };
            let alt = text(Role::ImageAlt).unwrap_or_default();
            item.image = cell(Role::Image).and_then(|v| image(v, &alt, assets));
            if let Some(v) = cell(Role::Author) {
                let mut slugs: Vec<String> = Vec::new();
                for name in people(v) {
                    let slug = shared.authors.slug(&name, "author");
                    names.authors.entry(slug.clone()).or_insert_with(|| Author {
                        slug: slug.clone(),
                        name,
                        ..Author::default()
                    });
                    if !slugs.contains(&slug) {
                        slugs.push(slug);
                    }
                }
                let mut slugs = slugs.into_iter();
                item.author = slugs.next();
                let others: Vec<String> = slugs.collect();
                if !others.is_empty() {
                    item.values
                        .insert("co_authors".to_owned(), FieldValue::Refs(others));
                }
            }
            for (role, field, group, titles) in [
                (Role::Tags, "tags", &mut shared.tags, &mut names.tags),
                (
                    Role::Categories,
                    "categories",
                    &mut shared.categories,
                    &mut names.categories,
                ),
            ] {
                let Some(v) = cell(role) else { continue };
                let mut refs: Vec<String> = Vec::new();
                for name in list(v) {
                    let slug = group.slug(&name, field.trim_end_matches('s'));
                    titles.entry(slug.clone()).or_insert(name);
                    if !refs.contains(&slug) {
                        refs.push(slug);
                    }
                }
                if !refs.is_empty() {
                    item.values.insert(field.to_owned(), FieldValue::Refs(refs));
                }
            }
            for (i, field) in &fields {
                let Some(raw) = row.cells.get(*i).filter(|v| !is_blank(v)) else {
                    continue;
                };
                match field.value(raw, assets) {
                    Some(value) => {
                        item.values.insert(field.spec.key.clone(), value);
                    }
                    None => assets.note(
                        NoteKind::Field,
                        &field.spec.source,
                        "A value could not be read as the type of its field and was left out.",
                    ),
                }
            }
            item.old_address = old;
            if let Some(v) = cell(Role::Aliases) {
                for from in list(v).iter().filter_map(|a| path_of(a)) {
                    parts.redirects.push(Redirect {
                        from,
                        to: Target::Item {
                            collection: key.clone(),
                            slug: item.slug.clone(),
                        },
                    });
                }
            }
            items.push(item);
        }
        for item in items.iter_mut().filter(|_| !is_silent) {
            if item.status == Status::Draft {
                item.old_address = None;
            }
        }
        BundleCollection {
            template: None,
            is_silent,
            route: super::build::common_route(&items),
            kind: table.kind,
            singular: singular(&table.name),
            name: table.name,
            key,
            fields: specs,
            items,
        }
    }
}

/// A path with its leading slash from a path or a full address.
pub fn path_of(address: &str) -> Option<String> {
    let address = address.trim();
    if let Ok(url) = url::Url::parse(address) {
        return matches!(url.scheme(), "http" | "https").then(|| url.path().to_owned());
    }
    some(address).map(|a| format!("/{}", a.trim_start_matches('/')))
}

/// What a row says about who could see it.
fn status<'a>(cell: &dyn Fn(Role) -> Option<&'a Value>, assets: &mut Assets) -> Option<Status> {
    let is_public = |v: bool| if v { Status::Published } else { Status::Draft };
    if cell(Role::Archived).and_then(flag) == Some(true) {
        assets.note(
            NoteKind::Visibility,
            "archived",
            "It was archived. It comes in as a draft, so nothing becomes public.",
        );
        return Some(Status::Draft);
    }
    if let Some(draft) = cell(Role::Draft).and_then(flag) {
        return Some(is_public(!draft));
    }
    if let Some(text) = cell(Role::Status).and_then(words) {
        let text = text.to_lowercase();
        let live = ["published", "publish", "live", "public", "active"];
        return Some(is_public(live.contains(&text.as_str())));
    }
    // `published: false` in Jekyll; elsewhere the same name holds a date.
    let public = cell(Role::Published).filter(|v| is_flag(v));
    public.and_then(flag).map(is_public)
}

/// `true` or `no`, where `1` may be anything.
fn is_flag(v: &Value) -> bool {
    match v {
        Value::Bool(_) => true,
        Value::String(s) => infer::boolean(s.trim()).is_some(),
        _ => false,
    }
}

fn is_day(kind: FieldKind) -> bool {
    matches!(kind, FieldKind::Date | FieldKind::DateTime)
}

/// `Posts` → `Post`, `Stories` → `Story`, `Menu` → `Entry`.
fn singular(name: &str) -> String {
    if let Some(stem) = name.strip_suffix("ies").filter(|s| s.len() > 1) {
        return format!("{stem}y");
    }
    match name.strip_suffix('s') {
        Some(stem) if stem.len() > 2 && !stem.ends_with(['s', 'u', 'i']) => stem.to_owned(),
        // "Publish this entry?" is right for every name, and "this simple?" for
        // hardly any.
        _ => "Entry".to_owned(),
    }
}

/// Text that is HTML already, Markdown, or plain.
fn as_html(text: &str) -> String {
    if infer::has_markup(text) {
        return text.to_owned();
    }
    let signs = [
        "\n# ", "\n## ", "\n- ", "\n* ", "\n1. ", "**", "](", "\n```", "\n> ",
    ];
    let looks = text.starts_with('#') || signs.iter().any(|s| text.contains(s));
    match looks {
        true => markdown::to_html(text),
        false => markup::escape_text(text),
    }
}

/// Themes show the title above the text, so a first heading that repeats it
/// would stand there twice.
pub fn without_title(html: String, title: &str) -> String {
    let rest = html.strip_prefix("<h2>").and_then(|r| {
        let (heading, rest) = r.split_once("</h2>")?;
        (markup::plain(heading) == title).then(|| rest.to_owned())
    });
    rest.unwrap_or(html)
}

fn is_blank(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.trim().is_empty(),
        Value::Array(list) => list.iter().all(is_blank),
        Value::Object(map) => map.is_empty(),
        Value::Bool(_) | Value::Number(_) => false,
    }
}

/// A scalar as text.
fn words(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => some(s),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        Value::Array(list) if list.len() == 1 => words(&list[0]),
        _ => None,
    }
}

fn flag(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => Some(n.as_i64() == Some(1)),
        Value::String(s) if s == "1" => Some(true),
        Value::String(s) if s == "0" => Some(false),
        Value::String(s) => infer::boolean(s),
        _ => None,
    }
}

/// `[a, b]`, or `a, b` and `a; b` in one cell.
pub fn list(v: &Value) -> Vec<String> {
    match v {
        Value::Array(list) => list.iter().filter_map(words_or_name).collect(),
        Value::String(s) => {
            let sep = [';', '|', ','].into_iter().find(|c| s.contains(*c));
            s.split(sep.unwrap_or('\n')).filter_map(some).collect()
        }
        other => words_or_name(other).into_iter().collect(),
    }
}

/// `{name: "Ann"}` is how nested exports write a person or a term.
fn words_or_name(v: &Value) -> Option<String> {
    match v {
        Value::Object(map) => ["name", "title", "label", "slug"]
            .iter()
            .find_map(|k| words(map.get(*k)?)),
        other => words(other),
    }
}

fn people(v: &Value) -> Vec<String> {
    let names = match v {
        // A name may hold a comma: `Lind, Mara`.
        Value::String(s) => some(s).into_iter().collect(),
        Value::Array(list) => list.iter().filter_map(words_or_name).collect(),
        other => words_or_name(other).into_iter().collect::<Vec<_>>(),
    };
    names
        .into_iter()
        .filter(|n| !infer::is_email(n))
        .map(|n| markup::plain(&n))
        .collect()
}

/// `a.png`, `{src: a.png, alt: "…"}` or a list of them.
fn image(v: &Value, alt: &str, assets: &mut Assets) -> Option<MediaRef> {
    match v {
        Value::String(s) => assets.media_ref(s.split("; ").next()?, alt),
        Value::Array(list) => image(list.first()?, alt, assets),
        Value::Object(map) => {
            let get = |keys: &[&str]| keys.iter().find_map(|k| words(map.get(*k)?));
            let alt = get(&["alt", "alternativeText"]).unwrap_or_else(|| alt.to_owned());
            assets.media_ref(&get(&["src", "url", "image", "path", "file"])?, &alt)
        }
        _ => None,
    }
}

struct Field {
    spec: FieldSpec,
    guess: Guess,
    /// Values are lists, written with this between them in text.
    separator: Option<char>,
    is_list: bool,
    ambiguous: bool,
}

impl Field {
    fn find<'a, I: Iterator<Item = &'a Value>>(
        name: &str,
        cells: impl Fn() -> I,
        slugs: &BTreeMap<String, BTreeSet<String>>,
        taken: &mut Taken,
    ) -> Self {
        let mut spec =
            FieldSpec::new(&field_key(name, taken), &label(name), FieldKind::Text).source(name);
        let filled = || cells().filter(|v| !is_blank(v));
        let plain = Guess {
            kind: FieldKind::Json,
            day_first: false,
        };
        let is_scalar = |v: &Value| !matches!(v, Value::Array(_) | Value::Object(_));
        let is_list = filled().any(Value::is_array);
        let is_data = filled().any(|v| match v {
            Value::Object(_) => true,
            Value::Array(list) => !list.iter().all(is_scalar),
            _ => false,
        });
        let mut field = Self {
            spec: spec.clone(),
            guess: plain,
            separator: None,
            is_list,
            ambiguous: false,
        };
        if is_data {
            field.spec.kind = FieldKind::Json;
            return field;
        }
        // Webflow writes `a; b` for several pictures or references.
        let separated = !is_list && filled().any(|v| v.as_str().is_some_and(|s| s.contains("; ")));
        for (separator, several) in [(None, is_list), (Some(';'), separated)] {
            if several || separator.is_none() {
                let parts = || filled().flat_map(move |v| split(v, separator));
                let target = slugs
                    .iter()
                    .find(|(_, slugs)| parts().all(|p| slugs.contains(&p)))
                    .map(|(key, _)| key.clone());
                let images = several && parts().all(|p| infer::is_url(&p) && infer::is_image(&p));
                if target.is_some() || images {
                    field.separator = separator;
                    field.is_list = several;
                    spec.kind = match (images && target.is_none(), several) {
                        (true, _) => FieldKind::Gallery,
                        (_, true) => FieldKind::MultiRef,
                        (_, false) => FieldKind::Ref,
                    };
                    spec.target = target;
                    field.guess.kind = spec.kind;
                    field.spec = spec;
                    return field;
                }
            }
        }
        if is_list {
            let choices: BTreeSet<String> = filled()
                .flat_map(|v| split(v, None))
                .take(100_000)
                .collect();
            if choices.len() <= MAX_CHOICES && choices.iter().all(|c| c.len() <= 100) {
                spec.kind = FieldKind::Select;
                spec.multiple = true;
                spec.choices = choices.into_iter().collect();
            } else {
                spec.kind = FieldKind::Json;
            }
            field.guess.kind = spec.kind;
            field.spec = spec;
            return field;
        }
        let mut column = Column::default();
        for text in filled().filter_map(words) {
            column.observe(&text);
        }
        field.guess = column.guess();
        field.ambiguous = column.is_ambiguous_date();
        spec.kind = field.guess.kind;
        if spec.kind == FieldKind::Select {
            spec.choices = column.choices();
        }
        field.spec = spec;
        field
    }

    fn value(&self, raw: &Value, assets: &mut Assets) -> Option<FieldValue> {
        let parts = || split(raw, self.separator);
        Some(match self.spec.kind {
            FieldKind::Json => FieldValue::Json(raw.clone()),
            FieldKind::Ref | FieldKind::MultiRef => {
                let mut refs = parts();
                refs.dedup();
                FieldValue::Refs(refs)
            }
            FieldKind::Gallery => {
                let list: Vec<MediaRef> = parts()
                    .iter()
                    .filter_map(|p| assets.media_ref(p, ""))
                    .collect();
                (!list.is_empty()).then_some(FieldValue::Gallery(list))?
            }
            FieldKind::Select if self.spec.multiple => FieldValue::Choices(parts()),
            _ => infer::value(&words(raw)?, self.guess, assets)?,
        })
    }
}

fn split(v: &Value, separator: Option<char>) -> Vec<String> {
    match v {
        Value::Array(list) => list.iter().filter_map(words).collect(),
        Value::String(s) => match separator {
            Some(sep) => s.split(sep).filter_map(some).collect(),
            None => some(s).into_iter().collect(),
        },
        other => words(other).into_iter().collect(),
    }
}

/// Memory a parsed value takes, roughly.
pub fn weight(v: &Value) -> usize {
    32 + match v {
        Value::String(s) => s.len(),
        Value::Array(list) => list.iter().map(weight).sum(),
        Value::Object(map) => map.iter().map(|(k, v)| 32 + k.len() + weight(v)).sum(),
        _ => 0,
    }
}

/// Column names of rows with keys, in the order they first appear.
pub fn columns(rows: Vec<Keyed>, max: usize) -> (Vec<String>, Vec<Row>) {
    let mut names: Vec<String> = Vec::new();
    let mut at: BTreeMap<String, usize> = BTreeMap::new();
    let rows = rows
        .into_iter()
        .map(|(mut row, map)| {
            for (key, value) in map {
                let i = match at.get(&key) {
                    Some(i) => *i,
                    None if names.len() >= max => continue,
                    None => {
                        at.insert(key.clone(), names.len());
                        names.push(key);
                        names.len() - 1
                    }
                };
                if row.cells.len() <= i {
                    row.cells.resize(i + 1, Value::Null);
                }
                row.cells[i] = value;
            }
            row
        })
        .collect();
    (names, rows)
}
