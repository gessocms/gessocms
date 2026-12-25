//! A template on a site: what it would look like there, and putting it there.

use super::build::{build, Built};
use super::fit::{fit, Site};
use super::open::Opened;
use super::Notes;
use crate::appearance::Appearance;
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::wire::{Fail, Res};
use crate::http::{ApiError, AppState};
use crate::media::Ingested;
use crate::policy::Bypass;
use gesso_core::changes::{extras_from_seo, part_tree};
use gesso_core::content::{value, Page, Shape, Target};
use gesso_core::parts;
use gesso_core::roles::Permission;
use gesso_db::published::{PublishedItem, PublishedPage};
use gesso_db::revisions::Author;
use gesso_db::{approvals, audit, pending, DbError};
use gesso_render::addon::Blocks;
use gesso_render::{render_page_with, ExtensionRuntime, RenderOptions, RenderSite};
use serde::Serialize;
use sqlx::SqliteConnection;
use std::collections::HashSet;

/// A template as it would stand on a site.
pub(super) struct Arranged {
    pub built: Built,
    /// The look the site would have.
    pub look: Appearance,
    /// Whether that is another one than now.
    pub changes_look: bool,
    name: String,
    addons: Blocks,
}

pub(super) async fn arrange(
    conn: &mut SqliteConnection,
    site: &str,
    mut opened: Opened,
    look: bool,
    notes: &mut Notes,
) -> Res<Arranged> {
    let name = gesso_db::sites::get_in(conn, site)
        .await?
        .ok_or_else(ApiError::not_found)?
        .name;
    let mut appearance = crate::appearance::load_in(conn, site).await?;
    let on = Site {
        id: site.to_owned(),
        design: appearance.design().clone(),
        shapes: gesso_db::published::site_schema_in(conn, site).await?,
        addons: gesso_db::addons::blocks_in(conn, site).await?,
    };
    let design = fit(conn, &on, &mut opened.file, look).await?;
    let built = build(opened, &on, &design, notes)?;
    let worn = built.look.as_ref().filter(|_| look);
    let changes_look = worn.is_some() || design != on.design;
    appearance.set_design(design);
    if let Some(look) = worn {
        appearance.wear(look);
    }
    Ok(Arranged {
        built,
        look: appearance,
        changes_look,
        name,
        addons: on.addons,
    })
}

/// One page of the template, or one of its parts after them, as visitors would
/// get it. The library has none of its pictures yet, so they come from `folder`,
/// an address below that of the file. They are not put into the page itself: one
/// picture can stand there hundreds of times.
pub(super) fn draw(arranged: &Arranged, at: usize, folder: &str) -> Res<String> {
    let built = &arranged.built;
    let page = built.pages.iter().chain(&built.parts).nth(at);
    let page = page.ok_or_else(ApiError::not_found)?;
    let media = &crate::render::NoMedia;
    let tree = |page: &Page| serde_json::to_value(&page.tree).map_err(DbError::from);
    let mut all = parts::Parts::new();
    for part in &built.parts {
        let whole = part_tree(&tree(part)?, &part.seo);
        all.insert(part.id.clone(), whole);
    }
    let mut drawn = crate::render::page(
        &PublishedPage {
            id: page.id.clone(),
            site_id: page.site_id.clone(),
            slug: String::new(),
            title: page.title.clone(),
            tree: parts::expand(&tree(page)?, &page.seo, &all),
            seo: page.seo.clone(),
            published_at: 0,
        },
        media,
    );
    let look = &arranged.look;
    let shell = look.shell(&HashSet::new());
    look.decorate(&mut drawn, &look.globals(), &shell, media);
    let mut site = RenderSite::single(drawn);
    site.name.clone_from(&arranged.name);
    site.shell = shell;
    let collections = built.collections.iter().map(|(collection, fields)| {
        let shape = Shape {
            collection: collection.clone(),
            fields: fields.clone(),
        };
        let items = built.items.iter();
        let items: Vec<PublishedItem> = items
            .filter(|item| item.collection_id == collection.id)
            .map(crate::templates::published_item)
            .collect();
        crate::render::collection(&shape, &items, media)
    });
    site.collections = collections.collect();
    let mut ext = ExtensionRuntime::empty();
    ext.blocks = arranged.addons.clone();
    let rendered = render_page_with(&site, &site.pages[0], &RenderOptions::default(), &ext);
    let mut html = rendered.map_err(|_| ApiError::internal())?.html;
    for picture in built.pictures.values() {
        let src = picture.src();
        if html.contains(&src) {
            html = html.replace(&src, &format!("{folder}{}", picture.waits_at()));
        }
    }
    Ok(html)
}

/// What came of it.
#[derive(Debug, Serialize)]
pub(super) struct Placed {
    pages: Vec<Made>,
    parts: Vec<Made>,
    collections: Vec<Made>,
    forms: usize,
    pictures: usize,
}

#[derive(Debug, Serialize)]
struct Made {
    id: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    slug: Option<String>,
}

impl Made {
    fn of(page: &Page) -> Self {
        Self {
            id: page.id.clone(),
            name: page.title.clone(),
            slug: page.has_address().then(|| page.slug.clone()),
        }
    }
}

/// Put the template on the site, all of it or nothing. Its pages, parts and
/// entries are drafts. The look is live at once, as every change of it.
pub(super) async fn place(
    state: &AppState,
    (user, ip): (&AuthUser, &str),
    bypass: &Bypass,
    site: &str,
    opened: Opened,
    look: bool,
) -> Res<Placed> {
    let mut files = Vec::with_capacity(opened.pictures.len());
    let mut stored = Ok(());
    for picture in opened.pictures.values() {
        let (bytes, name, alt) = (&picture.bytes, &picture.file, &picture.alt);
        let kept = crate::media::ingest_bytes(state, bytes, name, alt, &user.0.user_id);
        match kept.await {
            // The blocks refer to it by this name.
            Ok(file) if file.row.ext == picture.ext && file.row.id == picture.hash => {
                files.push(file);
            }
            Ok(file) => {
                files.push(file);
                stored = Err(ApiError::internal());
                break;
            }
            Err(e) => {
                stored = Err(e.into());
                break;
            }
        }
    }
    let placed = match stored {
        Ok(()) => store(state, (user, ip), bypass, site, opened, look, &files).await,
        Err(e) => Err(e.into()),
    };
    crate::media::end_ingested(state, files, placed.is_ok()).await;
    placed
}

async fn store(
    state: &AppState,
    (user, ip): (&AuthUser, &str),
    bypass: &Bypass,
    site: &str,
    opened: Opened,
    look: bool,
    files: &[Ingested<'_>],
) -> Res<Placed> {
    let actor = Actor::of(user, ip);
    let right = user.design();
    let template = opened.file.template.name.clone();
    let mut tx = user.begin(&state.pool).await?;
    state.switch.still_open()?;
    // The site may have changed since the preview, so it is fitted again.
    let Arranged {
        built,
        look: appearance,
        changes_look,
        ..
    } = arrange(&mut tx, site, opened, look, &mut Notes::default()).await?;
    if !built.collections.is_empty() {
        user.require(Permission::ManageSchema)?;
    }
    if changes_look {
        user.require(Permission::ManageAppearance)?;
        if approvals::required(&mut tx, site).await? {
            let admitted = bypass.admit(&mut tx, user, site, "appearance.update");
            admitted.await.map_err(Fail::from)?;
        }
        crate::appearance::write_in(&mut tx, actor, site, appearance).await?;
    }
    for file in files.iter().filter_map(Ingested::new_row) {
        gesso_db::media::insert_in(&mut tx, &file).await?;
    }
    for form in &built.forms {
        crate::forms::create_sample(&mut tx, actor, site, form).await?;
    }
    for (collection, _) in &built.collections {
        gesso_db::collections::create_in(&mut tx, collection.clone()).await?;
    }
    // After all of them, because a field can point at any other type.
    for field in built.collections.iter().flat_map(|(_, fields)| fields) {
        gesso_db::collections::create_field_in(&mut tx, field.clone()).await?;
    }
    entries(&mut tx, actor, &built).await?;
    let mut parts = Vec::with_capacity(built.parts.len());
    for part in &built.parts {
        let mut part = part.clone();
        // Its looks are named on the page around it.
        if !extras_from_seo(&part.seo).contains_key(&part.tree.id) {
            crate::templates::as_stored(&mut part.tree);
        }
        let part = gesso_db::parts::store_in(&mut tx, part, right).await?;
        note(&mut tx, actor, "part.create", &part).await?;
        parts.push(Made::of(&part));
    }
    for (collection, layout) in &built.layouts {
        let mut page = layout.clone();
        crate::templates::as_stored(&mut page.tree);
        let page = gesso_db::pages::create_template_in(&mut tx, collection, page, right).await?;
        note(&mut tx, actor, "page.create", &page).await?;
    }
    let mut pages = Vec::with_capacity(built.pages.len());
    for page in &built.pages {
        let page = crate::templates::create_page_in(&mut tx, page.clone(), right).await?;
        note(&mut tx, actor, "page.create", &page).await?;
        pages.push(Made::of(&page));
    }
    let who = Some(actor.user);
    let name = Some(template.as_str());
    audit::record(&mut *tx, "template.import", who, Some(site), actor.ip, name).await?;
    // Menu entries that led nowhere may wait for one of these pages now.
    let mut waits = false;
    for page in &built.pages {
        waits |= crate::appearance::waits_in(&mut tx, site, &page.slug).await?;
    }
    let owed = crate::publish::owe_if(state, changes_look || waits);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(state);
    owed.pay().await;
    Ok(Placed {
        pages,
        parts,
        collections: built
            .collections
            .iter()
            .map(|(collection, _)| Made {
                id: collection.id.clone(),
                name: collection.name.clone(),
                slug: None,
            })
            .collect(),
        forms: built.forms.len(),
        pictures: files.len(),
    })
}

/// Entries can point at each other, so what points at a later one is written
/// when that one is there.
async fn entries(conn: &mut SqliteConnection, actor: Actor<'_>, built: &Built) -> Res<()> {
    let mut there = HashSet::new();
    let mut late = Vec::new();
    for item in &built.items {
        let mut first = item.clone();
        let fields = built.collections.iter();
        let fields = fields.filter(|(collection, _)| collection.id == item.collection_id);
        for field in fields.flat_map(|(_, fields)| fields) {
            let of = std::slice::from_ref(field);
            let to = value::references(of, &item.data);
            if to.iter().any(|link| !there.contains(link.id)) {
                first.data.remove(&field.key);
            }
        }
        if first.data != item.data {
            late.push(item);
        }
        gesso_db::items::create_in(conn, first).await?;
        there.insert(item.id.as_str());
    }
    for item in late {
        gesso_db::items::complete_in(conn, item, &Author::user(actor.user)).await?;
    }
    for item in &built.items {
        gesso_db::items::mark_sample_in(conn, &item.id).await?;
    }
    Ok(())
}

async fn note(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    event: &str,
    page: &Page,
) -> Result<(), DbError> {
    let made = Target::page(&page.id);
    approvals::note_editor(conn, &made, actor.user).await?;
    pending::made_by_in(conn, &made, Some(actor.user)).await?;
    audit::record(
        conn,
        event,
        Some(actor.user),
        Some(&page.id),
        actor.ip,
        None,
    )
    .await
}
