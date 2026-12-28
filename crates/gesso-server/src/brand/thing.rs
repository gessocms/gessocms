//! How a page, a part, a content type, an entry, a form or the look is written
//! down for other websites, and how a website stores it.
//!
//! Every thing keeps the id that it has at head office, so what points at it
//! still does. What is stored goes through the same functions and checks as a
//! write in the editor: a package can hold nothing that somebody who writes on
//! the site could not have made, and no scripts.

use super::Trouble;
use crate::forms::languages::Said;
use gesso_core::changes::{self, check_page, editor_page_tree, to_stored};
use gesso_core::content::{
    part_slug, template_slug, Collection, Field, FieldType, Item, Page, Settings, Target,
    PUBLISHED_AT, SEO_KEYS,
};
use gesso_core::values::{Filler, Reads, Values};
use gesso_db::locations::{self, ListKind, Rules};
use gesso_db::published::{self, Approval};
use gesso_db::revisions::Author;
use gesso_db::rights::{Because, Right};
use gesso_db::{collections, items, pages, parts, translations, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet};

/// Rises when a location with an older Gesso could misunderstand a package.
pub(crate) const FORMAT: u8 = 1;
/// The largest thing that travels.
pub(super) const MAX_THING: usize = 4 * 1024 * 1024;

pub(super) const RIGHT: Right<'static> = Right::Allowed(Because::Brand);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Written {
    pub gesso: u8,
    pub id: String,
    pub title: String,
    pub what: What,
    /// Pictures and files that stand in it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<File>,
    /// What it is a translation of, and into which language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub says: Option<Says>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum What {
    Page {
        slug: String,
        seo: Map<String, Value>,
        tree: changes::Node,
    },
    Part {
        tree: changes::Node,
    },
    /// The page that lays out the entries of a content type.
    Layout {
        of: String,
        main: bool,
        tree: changes::Node,
    },
    Type {
        slug: String,
        route: Option<String>,
        title_field: Option<String>,
        singular_name: String,
        description: String,
        settings: Settings,
        fields: Vec<Field>,
        /// What the add-on for locations does with it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        chain: Option<Chain>,
    },
    Entry {
        of: String,
        slug: String,
        data: Map<String, Value>,
        seo: Map<String, Value>,
        position: i64,
    },
    Form {
        fields: Vec<crate::forms::Field>,
        words: Said,
    },
    Look {
        document: Map<String, Value>,
    },
}

/// A content type of the add-on for many locations in one website.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Chain {
    /// Its entries are the locations.
    Locations { rules: Rules },
    /// Locations offer from it.
    List {
        kind: ListKind,
        #[serde(rename = "ownPages")]
        own_pages: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct File {
    /// SHA-256 of what is in it.
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub alt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Says {
    pub lang: String,
    /// The original, and its language.
    pub of: String,
    pub from: String,
}

impl What {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Page { .. } => "page",
            Self::Part { .. } => "part",
            Self::Layout { .. } => "layout",
            Self::Type { .. } => "type",
            Self::Entry { .. } => "entry",
            Self::Form { .. } => "form",
            Self::Look { .. } => "look",
        }
    }
}

/// In which order they are stored, so that most of what a thing points at is
/// there before it.
pub(crate) fn order(kind: &str) -> u8 {
    match kind {
        "type" => 0,
        "form" => 1,
        "part" => 2,
        "layout" => 3,
        "look" => 4,
        "page" => 5,
        _ => 6,
    }
}

// ---- Writing down --------------------------------------------------------

/// Search settings that are true on another website too.
pub(crate) fn shared_seo(seo: &Map<String, Value>) -> Map<String, Value> {
    let own = ["canonical", PUBLISHED_AT];
    seo.iter()
        .filter(|(key, value)| {
            SEO_KEYS.contains(&key.as_str())
                && !own.contains(&key.as_str())
                && (value.is_string() || value.is_boolean())
        })
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// The draft of a page, a part or a layout.
pub(crate) async fn page_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<Option<Written>, DbError> {
    match pages::get_in_site(conn, site, id).await? {
        Some(page) => written_page(conn, page).await.map(Some),
        None => Ok(None),
    }
}

/// What visitors see of it.
pub(super) async fn live_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<Option<Written>, DbError> {
    let live: Option<(String, String)> = sqlx::query_as(
        "SELECT published_tree_json, published_title FROM pages
         WHERE id = ? AND published_at IS NOT NULL AND published_tree_json IS NOT NULL",
    )
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?;
    let (Some(mut page), Some((tree, title))) = (pages::get_in_site(conn, site, id).await?, live)
    else {
        return Ok(None);
    };
    page.tree = serde_json::from_str(&tree)?;
    page.title = title;
    written_page(conn, page).await.map(Some)
}

pub(crate) async fn written_page(
    conn: &mut SqliteConnection,
    page: Page,
) -> Result<Written, DbError> {
    let id = page.id.as_str();
    let (kind, of) = pages::kind_in(conn, id).await?;
    let tree = editor_page_tree(id, &page.tree, &page.seo);
    let what = match (kind.as_str(), of) {
        ("part", _) => What::Part { tree },
        ("item_template", Some(of)) => {
            let owner = collections::get_in(conn, &of).await?;
            let main = owner.is_some_and(|owner| owner.template_page_id.as_deref() == Some(id));
            What::Layout { of, main, tree }
        }
        _ => What::Page {
            slug: page.slug,
            seo: shared_seo(&page.seo),
            tree,
        },
    };
    written(conn, id, page.title, what).await
}

pub(crate) async fn type_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<Option<Written>, DbError> {
    let Some(of) = collections::get_in(conn, id).await? else {
        return Ok(None);
    };
    if of.site_id != site {
        return Ok(None);
    }
    let mut fields = collections::list_fields_on(conn, id).await?;
    for field in &mut fields {
        let points = matches!(
            field.field_type,
            FieldType::Image | FieldType::Gallery | FieldType::File
        );
        if points {
            field.options.default = None;
        }
    }
    let chain = chain_in(conn, site, id).await?;
    let what = What::Type {
        chain,
        slug: of.slug,
        route: of.route,
        title_field: of.title_field,
        singular_name: of.singular_name,
        description: of.description,
        settings: of.settings,
        fields,
    };
    written(conn, id, of.name, what).await.map(Some)
}

async fn chain_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<Option<Chain>, DbError> {
    if let Some((_, rules)) = (locations::site_in(conn, site).await?).filter(|(of, _)| of == id) {
        return Ok(Some(Chain::Locations { rules }));
    }
    let lists = locations::lists_in(conn, site).await?;
    let list = lists.into_iter().find(|list| list.collection == id);
    Ok(list.map(|list| Chain::List {
        kind: list.kind,
        own_pages: list.own_pages,
    }))
}

/// Say here what head office says about a content type of the add-on for many
/// locations. That is turned on when nobody ever decided about it here, or the
/// blocks of the layout would show nothing.
async fn store_chain(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
    chain: Option<Chain>,
) -> Result<(), DbError> {
    let now = chain_in(conn, site, id).await?;
    if now == chain {
        return Ok(());
    }
    match chain {
        None => return locations::set_list_in(conn, site, id, None).await,
        Some(Chain::Locations { rules }) => {
            let there = locations::site_in(conn, site).await?;
            // Those of this website stay the locations of it.
            if there.is_some_and(|(of, _)| of != id) {
                return Ok(());
            }
            locations::set_site_in(conn, site, id, &rules).await?;
        }
        Some(Chain::List { kind, own_pages }) => {
            locations::set_list_in(conn, site, id, Some((kind, own_pages))).await?;
        }
    }
    let addon = locations::EXTENSION;
    if gesso_db::extensions::get(conn, site, addon)
        .await?
        .is_none()
    {
        gesso_db::extensions::install(conn, site, addon, &Map::new()).await?;
    }
    Ok(())
}

/// The names in braces that a layout of the locations fills in for each of its
/// pages. They are no values of the website, even when that has one of them.
pub(super) async fn own_names_in(
    conn: &mut SqliteConnection,
    site: &str,
    written: &Written,
) -> Result<BTreeSet<String>, DbError> {
    match &written.what {
        What::Layout { of, .. } => locations::names_of_in(conn, site, Some(of)).await,
        _ => Ok(BTreeSet::new()),
    }
}

pub(crate) async fn entry_in(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<Option<Written>, DbError> {
    let Some(item) = items::get_in(conn, id).await? else {
        return Ok(None);
    };
    let of = collections::get_in(conn, &item.collection_id).await?;
    let title = of.and_then(|of| of.title_field);
    let title = title.and_then(|key| item.data.get(&key)?.as_str().map(str::to_owned));
    let what = What::Entry {
        of: item.collection_id,
        slug: item.slug.clone(),
        data: item.data,
        seo: shared_seo(&item.seo),
        position: item.position,
    };
    let title = title.filter(|title| !title.is_empty()).unwrap_or(item.slug);
    written(conn, id, title, what).await.map(Some)
}

pub(crate) async fn form_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<Option<Written>, DbError> {
    let row: Option<(String, String, String)> =
        sqlx::query_as("SELECT title, fields, words FROM forms WHERE id = ? AND site_id = ?")
            .bind(id)
            .bind(site)
            .fetch_optional(&mut *conn)
            .await?;
    let Some((title, fields, words)) = row else {
        return Ok(None);
    };
    let what = What::Form {
        fields: serde_json::from_str(&fields)?,
        words: serde_json::from_str(&words)?,
    };
    written(conn, id, title, what).await.map(Some)
}

/// The look, under the id of the site that has it.
pub(crate) async fn look_in(conn: &mut SqliteConnection, site: &str) -> Result<Written, DbError> {
    let document = crate::appearance::load_in(conn, site).await?.shared();
    written(conn, site, "Look".into(), What::Look { document }).await
}

pub(super) async fn any_in(
    conn: &mut SqliteConnection,
    site: &str,
    kind: &str,
    id: &str,
) -> Result<Option<Written>, DbError> {
    match kind {
        "type" => type_in(conn, site, id).await,
        "entry" => entry_in(conn, id).await,
        "form" => form_in(conn, site, id).await,
        "look" => look_in(conn, site).await.map(Some),
        _ => page_in(conn, site, id).await,
    }
}

/// Whether a page or an entry of this site with this id is in the trash.
pub(super) async fn is_trashed_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM pages WHERE id = ?1 AND site_id = ?2
                        AND deleted_at IS NOT NULL)
             OR EXISTS (SELECT 1 FROM items i JOIN collections c ON c.id = i.collection_id
                        WHERE i.id = ?1 AND c.site_id = ?2 AND i.deleted_at IS NOT NULL)",
    )
    .bind(id)
    .bind(site)
    .fetch_one(conn)
    .await?)
}

async fn written(
    conn: &mut SqliteConnection,
    id: &str,
    title: String,
    what: What,
) -> Result<Written, DbError> {
    let own = match what {
        What::Page { .. } | What::Part { .. } | What::Layout { .. } | What::Entry { .. } => {
            translations::get_in(conn, id).await?
        }
        _ => None,
    };
    let mut says = None;
    if let Some((own, of)) = own.and_then(|own| own.original.clone().map(|of| (own, of))) {
        let from = translations::get_in(conn, &of).await?;
        says = from.map(|from| Says {
            lang: own.lang,
            of,
            from: from.lang,
        });
    }
    let mut files = Vec::new();
    for file in files_of(&what)? {
        if let Some(file) = gesso_db::media::get_in(conn, &file).await? {
            files.push(File {
                id: file.id,
                name: file.original_name,
                alt: file.alt,
            });
        }
    }
    Ok(Written {
        gesso: FORMAT,
        id: id.to_owned(),
        title,
        what,
        files,
        says,
    })
}

/// The ids of files, wherever they stand.
fn files_of(what: &What) -> Result<BTreeSet<String>, DbError> {
    let text = serde_json::to_string(what)?;
    let runs = text.split(|c: char| !(c.is_ascii_digit() || ('a'..='f').contains(&c)));
    let ids = runs.filter(|run| crate::media::store::is_hash(run));
    Ok(ids.map(str::to_owned).collect())
}

/// Other things that this one cannot be without: shared parts, content types
/// and forms, by their id, and content types by the name in their address.
pub(crate) fn needs(written: &Written) -> (BTreeSet<String>, BTreeSet<String>) {
    fn walk(node: &changes::Node, ids: &mut BTreeSet<String>, slugs: &mut BTreeSet<String>) {
        let text = |key: &str| node.props.get(key).and_then(Value::as_str);
        ids.extend(
            text("part")
                .filter(|_| node.kind == "part")
                .map(str::to_owned),
        );
        ids.extend(
            text("form")
                .filter(|_| node.kind == "form")
                .map(str::to_owned),
        );
        if let Some(binding) = &node.binding {
            let binding = serde_json::to_value(binding).unwrap_or_default();
            slugs.extend(binding["collection"].as_str().map(str::to_owned));
        }
        node.children
            .iter()
            .for_each(|child| walk(child, ids, slugs));
    }
    let (mut ids, mut slugs) = (BTreeSet::new(), BTreeSet::new());
    match &written.what {
        What::Page { tree, .. } | What::Part { tree } => walk(tree, &mut ids, &mut slugs),
        What::Layout { of, tree, .. } => {
            ids.insert(of.clone());
            walk(tree, &mut ids, &mut slugs);
        }
        What::Entry { of, .. } => {
            ids.insert(of.clone());
        }
        What::Type { fields, .. } => {
            slugs.extend(fields.iter().filter_map(|f| f.options.collection.clone()));
        }
        What::Look { document } => {
            let around = document.get("around");
            for place in ["header", "footer"] {
                let all = around.and_then(|around| around[place].as_array());
                let all = all.into_iter().flatten().filter_map(Value::as_str);
                ids.extend(all.map(str::to_owned));
            }
        }
        What::Form { .. } => {}
    }
    ids.extend(written.says.iter().map(|says| says.of.clone()));
    (ids, slugs)
}

// ---- Values --------------------------------------------------------------

/// Put the values of a location into every text. What is left in the filler
/// says which of them are missing.
pub(super) fn fill(written: &mut Written, values: &Values, fields: &[Field]) -> Filled {
    let mut filler = Filler::new(values);
    match &mut written.what {
        What::Page { seo, tree, .. } => {
            filler.seo(seo);
            filler.block(tree);
        }
        What::Part { tree } | What::Layout { tree, .. } => filler.block(tree),
        What::Entry { data, seo, .. } => {
            filler.seo(seo);
            filler.data(fields, data);
        }
        What::Form { fields, .. } => {
            for field in fields {
                filler.text(&mut field.label, Reads::Plain);
                for option in &mut field.options {
                    filler.text(option, Reads::Plain);
                }
            }
        }
        What::Look { document } => {
            for key in ["header", "footer", "links", "languages"] {
                if let Some(value) = document.get_mut(key) {
                    filler.json(value);
                }
            }
        }
        What::Type { .. } => {}
    }
    if !matches!(written.what, What::Type { .. }) {
        filler.text(&mut written.title, Reads::Plain);
    }
    let used = filler.used.iter();
    let used = used.map(|key| format!("{key}={}", values.get(key).map_or("", |v| v)));
    Filled {
        by: used.collect::<Vec<_>>().join("\n"),
        missing: filler.missing.into_iter().collect(),
    }
}

pub(super) struct Filled {
    /// The values that stand in it now, to notice when one of them changes.
    pub by: String,
    pub missing: Vec<String>,
}

// ---- Storing -------------------------------------------------------------

pub(super) const AUTHOR: Author<'static> = Author {
    user: None,
    client: None,
    batch: None,
    change: None,
    agent: Some("Head office"),
    suggestion: None,
    also: None,
    back: None,
};

fn no(why: impl Into<String>) -> Trouble {
    Trouble::Said(why.into())
}

/// Store a thing at a location and put it online.
///
/// It fails without a trace when the caller goes back to a savepoint. `known`
/// says that it is from head office already; if not, nothing else may stand
/// there.
pub(super) async fn store_in(
    conn: &mut SqliteConnection,
    site: &str,
    written: Written,
    known: bool,
) -> Result<Option<Target>, Trouble> {
    let Written {
        id, title, what, ..
    } = written;
    gesso_core::content::validate_id(&id).map_err(|_| no("its id is not valid"))?;
    let says = written.says;
    let target = match what {
        What::Page { slug, seo, tree } => {
            let slug_ok = crate::publish::is_publishable_slug(&slug);
            if !slug_ok {
                return Err(no("its address is not valid"));
            }
            let page = page_of(site, &id, title, slug, seo, &tree)?;
            store_page(conn, page, "page", None, known).await?;
            Some(Target::page(&id))
        }
        What::Part { tree } => {
            let page = page_of(site, &id, title, part_slug(&id), Map::new(), &tree)?;
            store_page(conn, page, "part", None, known).await?;
            Some(Target::page(&id))
        }
        What::Layout { of, main, tree } => {
            let owner = collections::get_in(conn, &of).await?;
            let mut owner = owner
                .filter(|owner| owner.site_id == site)
                .ok_or_else(|| no("its content type is not here"))?;
            let page = page_of(site, &id, title, template_slug(&id), Map::new(), &tree)?;
            store_page(conn, page, "item_template", Some(&of), known).await?;
            if main && owner.template_page_id.as_deref() != Some(&id) {
                owner.template_page_id = Some(id.clone());
                collections::update_in(conn, &owner).await?;
            }
            Some(Target::page(&id))
        }
        What::Type {
            slug,
            route,
            title_field,
            singular_name,
            description,
            settings,
            fields,
            chain,
        } => {
            let of = id.clone();
            let next = Collection {
                id,
                site_id: site.to_owned(),
                name: title,
                slug,
                route,
                template_page_id: None,
                title_field,
                singular_name,
                description,
                settings,
            };
            store_type(conn, next, fields, known).await?;
            store_chain(conn, site, &of, chain).await?;
            None
        }
        What::Entry {
            of,
            slug,
            data,
            seo,
            position,
        } => {
            let target = Target::item(&id);
            store_entry(conn, site, (&id, &of), (slug, data, seo), known).await?;
            sqlx::query("UPDATE items SET position = ? WHERE id = ? AND position <> ?")
                .bind(position)
                .bind(&id)
                .bind(position)
                .execute(&mut *conn)
                .await
                .map_err(DbError::from)?;
            Some(target)
        }
        What::Form { fields, words } => {
            store_form(conn, site, &id, &title, &fields, &words, known).await?;
            None
        }
        What::Look { .. } => return Err(no("the look is stored in another way")),
    };
    if let (Some(target), Some(says)) = (&target, says) {
        if translations::get_in(conn, &target.id).await?.is_none() {
            let of = Target {
                kind: target.kind,
                id: says.of,
            };
            let (of, new) = ((&of, &*says.from), (target, &*says.lang));
            translations::link_in(conn, site, of, new, &Default::default()).await?;
        }
    }
    Ok(target)
}

/// What head office shares is online, or it would not have been sent.
pub(super) async fn put_online(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<(), DbError> {
    published::publish_in(conn, target, Approval::Bypassed, None).await?;
    gesso_db::schedules::cancel_in(conn, target).await?;
    Ok(())
}

fn page_of(
    site: &str,
    id: &str,
    title: String,
    slug: String,
    seo: Map<String, Value>,
    tree: &changes::Node,
) -> Result<Page, Trouble> {
    if tree.id != id {
        return Err(no("its blocks belong to another page"));
    }
    check_page(tree).map_err(|why| no(why.to_string()))?;
    let (tree, mut all) = to_stored(tree);
    all.extend(shared_seo(&seo));
    Ok(Page {
        id: id.to_owned(),
        site_id: site.to_owned(),
        slug,
        title,
        tree,
        seo: all,
        updated_at: 0,
    })
}

async fn store_page(
    conn: &mut SqliteConnection,
    page: Page,
    kind: &str,
    of: Option<&str>,
    known: bool,
) -> Result<(), Trouble> {
    let there: Option<(String, String, bool)> =
        sqlx::query_as("SELECT site_id, page_kind, deleted_at IS NOT NULL FROM pages WHERE id = ?")
            .bind(&page.id)
            .fetch_optional(&mut *conn)
            .await
            .map_err(DbError::from)?;
    match there {
        Some((site, is, _)) if site != page.site_id || is != kind || !known => {
            return Err(no("something of this website has its place"));
        }
        Some((.., trashed)) => {
            if trashed {
                pages::restore_in(conn, &page.id).await?;
            }
            let stored = pages::get_in(conn, &page.id).await?;
            let mut stored = stored.ok_or(DbError::NotFound)?;
            // What this website knows about it stays: old addresses, and which
            // one is the original for search engines.
            let mut seo = page.seo;
            for own in ["canonical", "gesso_redirects"] {
                seo.extend(stored.seo.remove(own).map(|value| (own.to_owned(), value)));
            }
            let next = Page { seo, ..page };
            let (now, new) = ((&stored.slug, &stored.title), (&next.slug, &next.title));
            let same = now == new
                && changes::same_page(
                    &next.id,
                    (&stored.tree, &stored.seo),
                    (&next.tree, &next.seo),
                );
            if !same {
                pages::update_by(conn, &next, &AUTHOR, RIGHT).await?;
            }
        }
        None => {
            match kind {
                "part" => parts::store_in(conn, page, RIGHT).await?,
                "item_template" => {
                    pages::copy_template_in(conn, of.unwrap_or_default(), page, RIGHT).await?
                }
                _ => pages::create_in(conn, page, RIGHT).await?,
            };
        }
    }
    Ok(())
}

async fn store_type(
    conn: &mut SqliteConnection,
    mut next: Collection,
    fields: Vec<Field>,
    known: bool,
) -> Result<(), Trouble> {
    let stored = collections::get_in(conn, &next.id).await?;
    let mut keys = BTreeSet::new();
    let ok = fields
        .iter()
        .all(|f| f.collection_id == next.id && keys.insert(f.key.clone()));
    if !ok {
        return Err(no("its fields are not valid"));
    }
    let have = match &stored {
        Some(stored) if !known || stored.site_id != next.site_id => {
            return Err(no("something of this website has its place"));
        }
        Some(_) => collections::list_fields_on(conn, &next.id).await?,
        None => {
            let bare = Collection {
                title_field: None,
                settings: Settings::default(),
                ..next.clone()
            };
            collections::create_in(conn, bare).await?;
            Vec::new()
        }
    };
    let have: BTreeMap<&str, &Field> = have.iter().map(|f| (f.id.as_str(), f)).collect();
    for field in &fields {
        match have.get(field.id.as_str()) {
            Some(same) if *same == field => {}
            Some(_) => drop(collections::update_field_in(conn, field, true).await?),
            None => drop(collections::create_field_in(conn, field.clone()).await?),
        }
    }
    let now = collections::get_in(conn, &next.id).await?;
    next.template_page_id = now.and_then(|now| now.template_page_id);
    collections::update_in(conn, &next).await?;
    for gone in have
        .keys()
        .filter(|id| !fields.iter().any(|f| f.id == **id))
    {
        collections::delete_field_in(conn, gone).await?;
    }
    Ok(())
}

async fn store_entry(
    conn: &mut SqliteConnection,
    site: &str,
    (id, of): (&str, &str),
    (slug, data, seo): (String, Map<String, Value>, Map<String, Value>),
    known: bool,
) -> Result<(), Trouble> {
    let owner = collections::get_in(conn, of).await?;
    if owner.is_none_or(|owner| owner.site_id != site) {
        return Err(no("its content type is not here"));
    }
    let mut next = Item {
        id: id.to_owned(),
        collection_id: of.to_owned(),
        slug,
        data,
        seo: shared_seo(&seo),
        ..Item::default()
    };
    match items::get_any_in(conn, id).await? {
        Some(stored) if !known || stored.collection_id != of => {
            return Err(no("something of this website has its place"));
        }
        Some(stored) => {
            if stored.deleted_at.is_some() {
                items::restore_in(conn, id).await?;
            }
            for own in ["canonical", PUBLISHED_AT] {
                let value = stored.seo.get(own).cloned();
                next.seo.extend(value.map(|value| (own.to_owned(), value)));
            }
            items::update_by(conn, &next, &AUTHOR).await?;
        }
        None => drop(items::create_in(conn, next).await?),
    }
    Ok(())
}

pub(crate) async fn store_form(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
    title: &str,
    fields: &[crate::forms::Field],
    words: &Said,
    known: bool,
) -> Result<(), Trouble> {
    if title.trim().is_empty() || title.chars().count() > 100 {
        return Err(no("its name is not valid"));
    }
    if !(1..=crate::forms::MAX_FIELDS).contains(&fields.len()) {
        return Err(no("a form has 1 to 30 fields"));
    }
    for field in fields {
        field
            .validate_definition()
            .map_err(|(_, why)| no(why.trim_end_matches('.').to_owned()))?;
    }
    let at: Option<String> = sqlx::query_scalar("SELECT site_id FROM forms WHERE id = ?")
        .bind(id)
        .fetch_optional(&mut *conn)
        .await
        .map_err(DbError::from)?;
    if at.as_ref().is_some_and(|at| !known || at != site) {
        return Err(no("something of this website has its place"));
    }
    let fields = serde_json::to_string(fields).map_err(DbError::from)?;
    let words = serde_json::to_string(words).map_err(DbError::from)?;
    // Where its messages go is up to the location, so the settings stay.
    let done = sqlx::query(
        "INSERT INTO forms (id, site_id, title, fields, words, created_at)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6
         WHERE EXISTS (SELECT 1 FROM forms WHERE id = ?1)
            OR (SELECT count(*) FROM forms WHERE site_id = ?2) < 100
         ON CONFLICT (id) DO UPDATE SET title = excluded.title, fields = excluded.fields,
             words = excluded.words",
    )
    .bind(id)
    .bind(site)
    .bind(title)
    .bind(fields)
    .bind(words)
    .bind(gesso_db::now_ms())
    .execute(conn)
    .await
    .map_err(DbError::from)?;
    match done.rows_affected() {
        0 => Err(no("this website has 100 forms already")),
        _ => Ok(()),
    }
}
