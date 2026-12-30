//! What an installation says about itself, and how it takes over what another
//! one sends.
//!
//! Everything arrives as drafts and as one release, in one transaction, with
//! the rights of the person whose key it is. So the site asks for the same
//! reviews as always, visitors see nothing before the release is published, and
//! what was there before can be put back.

use super::{content, half, Carried, Line, Manifest, Over, FORMAT};
use crate::appearance;
use crate::auth::AuthUser;
use crate::brand::thing::{self, What};
use crate::content::live::Actor;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::media::store::is_hash;
use crate::policy::Bypass;
use crate::publish::releases::{self as held, Seen};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::changes::{check_page, to_stored};
use gesso_core::content::{part_slug, template_slug, validate_id, Page, Target};
use gesso_core::roles::Permission;
use gesso_db::promotions::{self, Entry};
use gesso_db::rights::Right;
use gesso_db::targets::Doc;
use gesso_db::{
    approvals, audit, collections, pages, parts, published, releases, revisions, standing,
    translations, DbError,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet};

/// One place of a release is for the look.
const MAX_THINGS: usize = releases::MAX_ENTRIES - 1;
const MAX_FILES: usize = 2000;
/// The largest promotion. A page has at most a few hundred kilobytes.
pub(crate) const MAX_BODY: usize = 24 * 1024 * 1024;

pub(crate) fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site}/promotion", get(manifest))
        .route("/sites/{site}/promotion/{kind}/{id}", get(read))
        .route(
            "/sites/{site}/promotions",
            post(promote).layer(axum::extract::DefaultBodyLimit::max(MAX_BODY)),
        )
        .route("/promotions/{id}/publish", post(publish))
        .route("/promotions/{id}/undo", post(undo))
}

// ---- What is here --------------------------------------------------------

async fn manifest(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    Path(site): Path<String>,
) -> Res<Json<Manifest>> {
    let _turn = state.heavy.turn(&user.0.user_id).await;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let named = gesso_db::sites::get_in(&mut conn, &site).await?;
    let named = named.ok_or_else(ApiError::not_found)?;
    let mut things = Vec::new();
    for (target, kind, of) in promotions::pages_in(&mut conn, &site).await? {
        // One page at a time, so that a large site does not stand in memory.
        let Some(doc) = Doc::get_in(&mut conn, &target).await? else {
            continue;
        };
        let live = doc.live_in(&mut conn).await?;
        let Doc::Page(page) = doc else { continue };
        if kind == "page" && !page.has_address() {
            continue;
        }
        let live = match live {
            Some(Doc::Page(live)) => Some(content(&thing::written_page(&mut conn, *live).await?)),
            _ => None,
        };
        let slug = (kind == "page").then(|| page.slug.clone());
        let written = thing::written_page(&mut conn, *page).await?;
        things.push(Line {
            kind: match kind.as_str() {
                "item_template" => "layout".to_owned(),
                kind => kind.to_owned(),
            },
            draft: content(&written),
            title: written.title,
            slug,
            of,
            live,
            revision: revisions::current_in(&mut conn, &target).await?,
            release: releases::holding_in(&mut conn, &target)
                .await?
                .map(|(_, name)| name),
            id: target.id,
        });
    }
    let forms: Vec<String> = sqlx::query_scalar("SELECT id FROM forms WHERE site_id = ?")
        .bind(&site)
        .fetch_all(&mut *conn)
        .await
        .map_err(DbError::from)?;
    for id in forms {
        let Some(form) = thing::form_in(&mut conn, &site, &id).await? else {
            continue;
        };
        let name = content(&form);
        things.push(Line {
            kind: "form".to_owned(),
            id,
            title: form.title,
            draft: name.clone(),
            live: Some(name),
            ..Line::default()
        });
    }
    let types = collections::list_in(&mut conn, &site).await?;
    Ok(Json(Manifest {
        format: FORMAT,
        version: env!("CARGO_PKG_VERSION").to_owned(),
        site: named.name,
        things,
        look: appearance::load_in(&mut conn, &site).await?.shared(),
        files: promotions::files_in(&mut conn).await?,
        collections: types.into_iter().map(|of| of.slug).collect(),
    }))
}

#[derive(Deserialize)]
struct Which {
    /// What visitors see, and not the draft.
    #[serde(default)]
    live: bool,
}

async fn read(
    State(state): State<AppState>,
    Path((site, kind, id)): Path<(String, String, String)>,
    Query(which): Query<Which>,
) -> Res<Json<Carried>> {
    validate_id(&id).map_err(|_| ApiError::not_found())?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    if kind == "form" {
        let form = thing::form_in(&mut conn, &site, &id).await?;
        return Ok(Json(Carried {
            thing: form.ok_or_else(ApiError::not_found)?,
            of: None,
            over: None,
        }));
    }
    let target = Target::page(&id);
    let doc = Doc::get_in_site(&mut conn, &site, &target).await?;
    let mut doc = doc.ok_or_else(ApiError::not_found)?;
    if which.live {
        let live = doc.live_in(&mut conn).await?;
        doc = live.ok_or_else(ApiError::not_found)?;
    }
    let Doc::Page(page) = doc else {
        return Err(ApiError::not_found().into());
    };
    let written = thing::written_page(&mut conn, *page).await?;
    if written.what.kind() != kind {
        return Err(ApiError::not_found().into());
    }
    let of = match &written.what {
        What::Layout { of, .. } => collections::get_in(&mut conn, of).await?,
        _ => None,
    };
    Ok(Json(Carried {
        thing: written,
        of: of.map(|of| of.slug),
        over: None,
    }))
}

// ---- What arrives --------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Promotion {
    /// Where it comes from, for people.
    source: String,
    #[serde(default)]
    things: Vec<Carried>,
    #[serde(default)]
    menu: Option<Map<String, Value>>,
    #[serde(default)]
    design: Option<Map<String, Value>>,
    /// The menu and design that somebody compared with.
    #[serde(default)]
    look: Option<Map<String, Value>>,
    /// What files of the other installation became here.
    #[serde(default)]
    files: BTreeMap<String, String>,
    /// Only see whether it would work.
    #[serde(default)]
    check: bool,
}

impl WireBody for Promotion {
    const MAX_BYTES: usize = MAX_BODY;

    fn validate(&self) -> Res<()> {
        let source = self.source.trim();
        if source.is_empty() || source.chars().count() > 90 || source.chars().any(char::is_control)
        {
            return Err(Fail::field("source", "Say where it comes from."));
        }
        if self.things.len() > MAX_THINGS {
            let message = "One promotion holds at most 99 pages and parts. Choose fewer.";
            return Err(Fail::field("things", message));
        }
        if self.things.is_empty() && self.menu.is_none() && self.design.is_none() {
            return Err(Fail::field("things", "There is nothing in it."));
        }
        let ids = self.files.iter().flat_map(|(a, b)| [a, b]);
        if self.files.len() > MAX_FILES || !ids.into_iter().all(|id| is_hash(id)) {
            return Err(Fail::field("files", "These are not files."));
        }
        Ok(())
    }
}

/// 409, for whoever compared with something that is not there any more.
fn moved(title: &str) -> Fail {
    let message = format!("“{title}” was changed here in the meantime. Compare again.");
    let body = json!({ "error": "conflict", "message": message });
    Fail::Body(StatusCode::CONFLICT, Box::new(body))
}

fn refused(title: &str, why: &str) -> Fail {
    let message = format!("“{title}” cannot be stored here: {why}");
    let body = json!({ "error": "promotion", "message": message });
    Fail::Body(StatusCode::UNPROCESSABLE_ENTITY, Box::new(body))
}

/// The same refusal with the name of what it is about.
fn about(title: &str, fail: Fail) -> Fail {
    let (status, mut body) = fail.body();
    if status.is_client_error() {
        if let Some(message) = body["message"].as_str() {
            body["message"] = json!(format!("“{title}”: {message}"));
        }
    }
    Fail::Body(status, Box::new(body))
}

async fn promote(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Path(site): Path<String>,
    Wire(input): Wire<Promotion>,
) -> Res<(StatusCode, Json<Value>)> {
    user.require(Permission::Edit)?;
    // Asked here once more by the release. Before anything is fetched for it.
    if input.menu.is_some() {
        user.require(appearance::MENU)?;
    }
    if input.design.is_some() {
        user.require(Permission::ManageAppearance)?;
    }
    let mut look = None;
    if input.menu.is_some() || input.design.is_some() {
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        let now = appearance::load_in(&mut conn, &site).await?;
        drop(conn);
        let seen = input.look.as_ref();
        let chosen = [(true, &input.menu), (false, &input.design)];
        for (menu, _) in chosen.iter().filter(|(_, half)| half.is_some()) {
            let same = |seen: &Map<String, Value>| half(seen, *menu) == half(&now.shared(), *menu);
            if !seen.is_none_or(same) {
                return Err(moved(if *menu { "The menu" } else { "The design" }));
            }
        }
        let next = now.with_halves(input.menu.as_ref(), input.design.as_ref());
        let mut next = next.map_err(|why| refused("The design", &why))?;
        appearance::prepare(&state, &user, &site, &mut next).await?;
        look = Some(next);
    }
    let me = user.0.user_id.as_str();
    let ip = ip.to_string();
    let source = input.source.trim();
    let mut tx = user.begin(&state.pool).await?;
    gesso_db::sites::get_in(&mut tx, &site)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if releases::open_count(&mut *tx, &site).await? >= releases::MAX_OPEN {
        let message = "A site can have 50 releases that are not online yet. Publish or delete one.";
        return Err(ApiError::conflict(message).into());
    }
    for (theirs, ours) in &input.files {
        if !promotions::keep_file_in(&mut tx, theirs, ours).await? {
            return Err(Fail::field(
                "files",
                "One of the files is not in the library.",
            ));
        }
    }
    let name = format!("From {source}");
    let release = releases::create_in(&mut tx, &site, (&name, ""), me).await?;
    let mut run = Run {
        conn: &mut tx,
        user: &user,
        bypass: &bypass,
        site: &site,
        ip: &ip,
        entries: Vec::new(),
    };
    run.all(input.things).await?;
    let entries = run.entries;
    for entry in entries.iter().filter(|entry| entry.kind == "page") {
        let target = Target::page(&entry.id);
        if !standing::settled_in(&mut tx, &target).await? {
            let put = held::put_draft_in(&mut tx, &user, &release, &entry.id).await;
            put.map_err(|fail| about(&entry.title, fail))?;
        }
    }
    if let Some(mut look) = look {
        look.keep_names_in(&mut tx, &site).await?;
        held::put_look_in(&mut tx, &user, (&site, &release), look).await?;
    }
    let id = promotions::note_in(&mut tx, (&site, &release), source, &entries, me).await?;
    let detail = format!("{source}: {}", counted(&entries));
    let event = "promotion.create";
    audit::record(
        &mut *tx,
        event,
        Some(me),
        Some(&release),
        Some(&ip),
        Some(&detail),
    )
    .await?;
    let shown = held::shown_in(&mut tx, &user, &release).await?;
    // Everything was the same already, so there is nothing to publish.
    let empty = shown["entries"].as_array().is_none_or(Vec::is_empty);
    if empty && entries.iter().all(|entry| !entry.made) {
        return Err(ApiError::conflict("All of this is here already, and online.").into());
    }
    let answer = json!({
        "id": id,
        "check": input.check,
        "release": shown,
        "entries": entries,
    });
    if input.check {
        tx.rollback().await.map_err(DbError::from)?;
        return Ok((StatusCode::OK, Json(answer)));
    }
    tx.commit().await.map_err(DbError::from)?;
    Ok((StatusCode::CREATED, Json(answer)))
}

/// `3 changed, 1 new`.
fn counted(entries: &[Entry]) -> String {
    let made = entries.iter().filter(|entry| entry.made).count();
    let all = [(entries.len() - made, "changed"), (made, "new")];
    let all = all.iter().filter(|(count, _)| *count > 0);
    let all: Vec<String> = all.map(|(n, word)| format!("{n} {word}")).collect();
    match all.is_empty() {
        true => "menu or design".to_owned(),
        false => all.join(", "),
    }
}

struct Run<'a> {
    conn: &'a mut SqliteConnection,
    user: &'a AuthUser,
    bypass: &'a Bypass,
    site: &'a str,
    ip: &'a str,
    entries: Vec<Entry>,
}

impl Run<'_> {
    /// Store all of them, and what something points at before it.
    async fn all(&mut self, mut left: Vec<Carried>) -> Res<()> {
        left.sort_by_key(|one| thing::order(one.thing.what.kind()));
        while !left.is_empty() {
            let waiting: BTreeSet<String> = left.iter().map(|one| one.thing.id.clone()).collect();
            let ready = |one: &Carried| {
                let needs = thing::needs(&one.thing).0;
                !needs
                    .iter()
                    .any(|id| *id != one.thing.id && waiting.contains(id))
            };
            // Parts in a circle are refused when the first of them is stored.
            let next = left.iter().position(ready).unwrap_or(0);
            let one = left.remove(next);
            let title = one.thing.title.clone();
            let done = self.one(one).await;
            done.map_err(|fail| about(&title, fail))?;
        }
        Ok(())
    }

    async fn one(&mut self, one: Carried) -> Res<()> {
        let Carried { thing, of, over } = one;
        if thing.gesso != thing::FORMAT {
            return Err(refused(
                &thing.title,
                "it comes from another version of Gesso.",
            ));
        }
        let ids = [Some(&thing.id), over.as_ref().map(|over| &over.id)];
        if ids.into_iter().flatten().any(|id| validate_id(id).is_err()) {
            return Err(refused(&thing.title, "its id is not valid."));
        }
        for slug in thing::needs(&thing).1 {
            let there = collections::by_slug_in(self.conn, self.site, &slug).await?;
            if there.is_none() {
                return Err(no_type(&slug));
            }
        }
        if matches!(thing.what, What::Form { .. }) {
            return self.form(thing, over).await;
        }
        let Some(page) = self.page_of(&thing, over.as_ref())? else {
            return Err(refused(&thing.title, "this is nothing that has blocks."));
        };
        let after = content(&thing);
        let kind = thing.what.kind();
        let layout = match &thing.what {
            What::Layout { .. } => {
                let slug = of.unwrap_or_default();
                let of = collections::by_slug_in(self.conn, self.site, &slug).await?;
                Some(of.ok_or_else(|| no_type(&slug))?)
            }
            _ => None,
        };
        let right = Right::of(self.user.0.access());
        let me = self.user.0.user_id.as_str();
        let shown = match &over {
            Some(over) => {
                let target = Target::page(&over.id);
                match published::live_version_in(self.conn, &target).await {
                    Err(DbError::NotFound) => None,
                    live => live?,
                }
            }
            None => None,
        };
        let entry = |before, made, slug| Entry {
            kind: "page".to_owned(),
            id: page.id.clone(),
            title: page.title.clone(),
            before,
            made,
            slug,
            shown: Some(shown.clone().unwrap_or_default()),
            after: after.clone(),
        };
        if let Some(over) = over {
            let target = Target::page(&over.id);
            let doc = Doc::get_in_site(self.conn, self.site, &target).await?;
            let Some(Doc::Page(stored)) = doc else {
                return Err(moved(&page.title));
            };
            let (is, for_type) = pages::kind_in(self.conn, &over.id).await?;
            let fits = match kind {
                "layout" => {
                    is == "item_template"
                        && for_type.as_deref() == layout.as_ref().map(|of| of.id.as_str())
                }
                kind => is == kind,
            };
            if !fits || revisions::current_in(self.conn, &target).await? != over.revision {
                return Err(moved(&page.title));
            }
            let mut next = page.clone();
            // What this installation knows about it stays.
            for own in ["canonical", "gesso_redirects"] {
                let kept = stored.seo.get(own).cloned();
                next.seo.extend(kept.map(|value| (own.to_owned(), value)));
            }
            next.slug = match kind {
                "page" => next.slug,
                _ => stored.slug.clone(),
            };
            let now = thing::written_page(self.conn, (*stored).clone()).await?;
            if content(&now) == after {
                self.entries.push(entry(None, false, None));
                return Ok(());
            }
            let slug = (stored.slug != next.slug).then(|| stored.slug.clone());
            let (doc, next) = (Doc::Page(stored), Doc::Page(Box::new(next)));
            let kept =
                promotions::replace_in(self.conn, &doc, &next, (me, right), Some(self.ip)).await?;
            self.entries.push(entry(Some(kept), false, slug));
            return Ok(());
        }
        let known: Option<bool> =
            sqlx::query_scalar("SELECT deleted_at IS NOT NULL FROM pages WHERE id = ?")
                .bind(&page.id)
                .fetch_optional(&mut *self.conn)
                .await
                .map_err(DbError::from)?;
        match known {
            Some(true) => {
                let why = "it is in the trash. Restore it there, or delete it for good.";
                return Err(refused(&page.title, why));
            }
            Some(false) => return Err(moved(&page.title)),
            None => {}
        }
        match (&layout, kind) {
            (Some(of), _) => {
                pages::copy_template_in(self.conn, &of.id, page.clone(), right).await?;
                if of.template_page_id.is_none() && thing.says.is_none() {
                    let mut of = of.clone();
                    of.template_page_id = Some(page.id.clone());
                    collections::update_in(self.conn, &of).await?;
                }
            }
            (None, "part") => drop(parts::store_in(self.conn, page.clone(), right).await?),
            _ => drop(pages::create_in(self.conn, page.clone(), right).await?),
        }
        let event = "page.create";
        approvals::note_editor(self.conn, &Target::page(&page.id), me).await?;
        let (me, ip) = (Some(me), Some(self.ip));
        audit::record(&mut *self.conn, event, me, Some(&page.id), ip, None).await?;
        if let Some(says) = &thing.says {
            let of = Target::page(&says.of);
            if pages::get_in_site(self.conn, self.site, &says.of)
                .await?
                .is_none()
            {
                let why =
                    "it is a translation, and the page it translates is not here. Take that along.";
                return Err(refused(&page.title, why));
            }
            let new = Target::page(&page.id);
            let (of, new) = ((&of, &*says.from), (&new, &*says.lang));
            translations::link_in(self.conn, self.site, of, new, &Default::default()).await?;
        }
        self.entries.push(entry(None, true, None));
        Ok(())
    }

    /// The page, part or layout as it would be stored here.
    fn page_of(&self, thing: &thing::Written, over: Option<&Over>) -> Res<Option<Page>> {
        let id = over.map_or(&thing.id, |over| &over.id);
        let (slug, seo, tree) = match &thing.what {
            What::Page { slug, seo, tree } => {
                if !crate::publish::is_publishable_slug(slug) {
                    return Err(refused(&thing.title, "its address is not valid."));
                }
                (slug.clone(), thing::shared_seo(seo), tree)
            }
            What::Part { tree } => (part_slug(id), Map::new(), tree),
            What::Layout { tree, .. } => (template_slug(id), Map::new(), tree),
            _ => return Ok(None),
        };
        if tree.id != thing.id {
            return Err(refused(&thing.title, "its blocks belong to another page."));
        }
        let mut tree = tree.clone();
        tree.id.clone_from(id);
        check_page(&tree).map_err(|why| refused(&thing.title, &format!("{why}.")))?;
        let (tree, mut all) = to_stored(&tree);
        all.extend(seo);
        Ok(Some(Page {
            id: id.clone(),
            site_id: self.site.to_owned(),
            slug,
            title: thing.title.clone(),
            tree,
            seo: all,
            updated_at: 0,
        }))
    }

    /// A form takes answers as soon as it is there, and its questions are not a
    /// draft. So one that exists is changed by a person, in the editor.
    async fn form(&mut self, thing: thing::Written, over: Option<Over>) -> Res<()> {
        if over.is_some() {
            return Err(refused(
                &thing.title,
                "a form that is here already is changed in the editor.",
            ));
        }
        self.user.require(Permission::Publish)?;
        let after = content(&thing);
        let thing::Written {
            id, title, what, ..
        } = thing;
        let What::Form { fields, words } = what else {
            return Ok(());
        };
        let form = (id.as_str(), title.as_str());
        thing::store_form(self.conn, self.site, form.0, form.1, &fields, &words, false)
            .await
            .map_err(|why| refused(&title, &format!("{}.", why.text().trim_end_matches('.'))))?;
        let (event, me) = ("form.create", self.user.0.user_id.as_str());
        audit::record(
            &mut *self.conn,
            event,
            Some(me),
            Some(&id),
            Some(self.ip),
            None,
        )
        .await?;
        self.bypass
            .live(self.conn, self.user, self.site, &id, event)
            .await?;
        self.entries.push(Entry {
            kind: "form".to_owned(),
            id,
            title,
            before: None,
            made: true,
            slug: None,
            shown: None,
            after,
        });
        Ok(())
    }
}

fn no_type(slug: &str) -> Fail {
    let message = format!(
        "There is no content type “{slug}” here. Bring the content types first, with gesso schema push."
    );
    let body = json!({ "error": "promotion", "message": message });
    Fail::Body(StatusCode::UNPROCESSABLE_ENTITY, Box::new(body))
}

// ---- Online, and back ----------------------------------------------------

async fn find_in(conn: &mut SqliteConnection, id: &str) -> Res<promotions::Promotion> {
    validate_id(id).map_err(|_| ApiError::not_found())?;
    let found = promotions::get_in(conn, id).await?;
    let found = found.ok_or_else(ApiError::not_found)?;
    match found.undone_at {
        None => Ok(found),
        Some(_) => Err(ApiError::conflict("This was taken back already.").into()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Publish {
    /// What the answer of the promotion said about each entry.
    seen: Vec<Seen>,
}

impl WireBody for Publish {
    const MAX_BYTES: usize = 64 * 1024;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

/// Publish its release, as somebody does in the calendar.
async fn publish(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ip: ClientIp,
    bypass: Bypass,
    Path(id): Path<String>,
    Wire(input): Wire<Publish>,
) -> Res<Json<Value>> {
    let found = find_in(
        &mut *state.pool.acquire().await.map_err(DbError::from)?,
        &id,
    )
    .await?;
    let release = found.release_id.ok_or_else(|| {
        ApiError::conflict("Its release was deleted. The drafts are still there.")
    })?;
    held::publish_as(state, user, ip, bypass, release, input.seen).await
}

/// Everything as it was before: what visitors see, and the drafts. All of it or
/// nothing.
async fn undo(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
) -> Res<Json<Value>> {
    user.require(Permission::Edit)?;
    let (me, ip) = (user.0.user_id.as_str(), ip.to_string());
    let mut tx = user.begin(&state.pool).await?;
    let found = find_in(&mut tx, &id).await?;
    let mut owed = None;
    if let Some(id) = &found.release_id {
        owed = held::take_back_in(&mut tx, &state, &user, id, &ip).await?;
    }
    let (went, site) = (found.went()?, found.site_id.as_str());
    if !went.is_empty() {
        let back = held::take_back_deleted_in(&mut tx, &state, &user, site, went, &ip).await?;
        owed = Some(back);
    }
    let actor = Actor {
        user: me,
        ip: Some(&ip),
    };
    let mut stay = Vec::new();
    for entry in found.entries()?.iter().rev() {
        if entry.kind == "form" {
            // Somebody may have answered it, and answers are never deleted.
            stay.push(entry.title.clone());
            continue;
        }
        let target = Target::page(&entry.id);
        let doc = Doc::get_in_site(&mut tx, &found.site_id, &target).await?;
        let Some(Doc::Page(page)) = doc else {
            continue;
        };
        let now = thing::written_page(&mut tx, (*page).clone()).await?;
        let touched = entry.made || entry.before.is_some();
        if touched && content(&now) != entry.after {
            let why = "it was changed since. Go back in its history.";
            return Err(cannot(&entry.title, why));
        }
        // Somebody can have put it online by itself, without the release.
        if let Some(earlier) = earlier_in(&mut tx, entry, &page, touched).await? {
            user.require(Permission::Publish)?;
            let back = held::show_earlier_in(&mut tx, &state, actor, &target, earlier).await;
            back.map_err(|fail| about(&entry.title, fail))?;
            owed = Some(crate::publish::owe(&state));
        }
        if entry.made {
            user.require(Permission::Delete)?;
            let gone = pages::trash_in(&mut tx, &entry.id).await;
            gone.map_err(|err| about(&entry.title, err.into()))?;
            let event = "page.trash";
            audit::record(&mut *tx, event, Some(me), Some(&entry.id), Some(&ip), None).await?;
        } else if let Some(before) = &entry.before {
            let doc = Doc::Page(page);
            let to = (before.as_str(), entry.slug.as_deref());
            if !promotions::back_in(&mut tx, &doc, to, me, Some(&ip)).await? {
                let why = "the version from before is gone from its history.";
                return Err(cannot(&entry.title, why));
            }
        }
    }
    promotions::undone_in(&mut tx, &id).await?;
    let event = "promotion.undo";
    let subject = found.release_id.as_deref().unwrap_or(&found.site_id);
    audit::record(
        &mut *tx,
        event,
        Some(me),
        Some(subject),
        Some(&ip),
        Some(&found.source),
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    if let Some(owed) = owed {
        crate::webhooks::wake(&state);
        owed.pay().await;
    }
    Ok(Json(json!({ "undone": true, "stay": stay })))
}

/// What visitors should see instead of what came with the promotion: a version,
/// or nothing. `None` when they see what they saw before it.
async fn earlier_in<'e>(
    conn: &mut SqliteConnection,
    entry: &'e Entry,
    page: &Page,
    touched: bool,
) -> Res<Option<Option<&'e str>>> {
    let target = Target::page(&entry.id);
    let live = published::live_version_in(conn, &target).await?;
    let before = entry.shown.as_deref().filter(|id| !id.is_empty());
    let same = match (&live, before) {
        (Some(live), Some(before)) => published::shows_the_same_in(conn, live, before).await?,
        (live, before) => live.is_none() && before.is_none(),
    };
    if same {
        return Ok(None);
    }
    let shown = Doc::Page(Box::new(page.clone())).live_in(conn).await?;
    let promoted = match shown {
        Some(Doc::Page(shown)) => content(&thing::written_page(conn, *shown).await?) == entry.after,
        _ => false,
    };
    // Somebody went on with it, and this left it alone.
    if !promoted && !touched {
        return Ok(None);
    }
    let why = match (live, &entry.shown) {
        (None, _) => "somebody took it off the site since.",
        (Some(_), _) if !promoted => "something newer was published since. Go back in its history.",
        (Some(_), None) => "what visitors saw before is not known. Go back in its history.",
        (Some(_), Some(_)) => return Ok(Some(before)),
    };
    Err(cannot(&entry.title, why))
}

fn cannot(title: &str, why: &str) -> Fail {
    let message = format!("Nothing was taken back. “{title}”: {why}");
    let body = json!({ "error": "conflict", "message": message });
    Fail::Body(StatusCode::CONFLICT, Box::new(body))
}
