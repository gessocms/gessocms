//! Shared parts of a site. A part is edited, published and deleted with the
//! routes of a page; what is here lists them, makes one and says where one is
//! used.

use super::editor_routes::{check_id, require_site};
use super::live::Actor;
use crate::auth::{self, AuthUser};
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp};
use crate::import::{load_editor_by_id, EditorNode, EditorPage};
use crate::render::editor_blocks;
use axum::extract::{Path, Query, State};
use axum::http::header::CONTENT_TYPE;
use axum::http::{HeaderName, StatusCode};
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::blocks::is_name;
use gesso_core::changes::{self, apply_to_page, Op};
use gesso_core::content::{new_id, part_slug, validate_id, Node, Page, Target, MAX_NAME_LEN};
use gesso_core::parts;
use gesso_core::roles::Permission;
use gesso_db::parts::Version;
use gesso_db::standing::{Pending, Standing};
use gesso_db::targets::Doc;
use gesso_db::usage::{parts_shown, Spread};
use gesso_db::{approvals, audit, bindings, own_roles, pending, targets, translations, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet};

/// Parts whose blocks one request can ask for.
const MAX_WITH: usize = 50;

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site_id}/parts", get(list).post(create))
        .route("/sites/{site_id}/parts/{id}/uses", get(uses))
        .route("/sections", get(sections))
}

/// The ready-made sections, for a client that has not the file.
async fn sections() -> ([(HeaderName, &'static str); 1], &'static str) {
    let json = [(CONTENT_TYPE, "application/json")];
    (json, gesso_core::sections::source())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Part {
    id: String,
    name: String,
    revision: i64,
    updated_at: i64,
    published_at: Option<i64>,
    has_unpublished_edits: bool,
    standing: Standing,
    /// Where it is shown, when that was asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    used: Option<Spread>,
    /// Its draft as the canvas draws it, for the parts that were asked for.
    #[serde(skip_serializing_if = "Option::is_none")]
    blocks: Option<Vec<EditorNode>>,
    /// The same in other looks, by the id of the look.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    looks: BTreeMap<String, Vec<EditorNode>>,
    /// Which looks there are beside the usual one, for the parts that were asked for.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    variants: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct With {
    /// Ids of parts to send with their blocks, separated by commas. `id:look`
    /// asks for one in another look.
    #[serde(default)]
    blocks: String,
    /// Also count the places that show each part. This reads every page.
    #[serde(default)]
    used: bool,
    /// The language of the page they stand on.
    #[serde(default)]
    lang: Option<String>,
}

async fn list(
    State(state): State<AppState>,
    Path(site): Path<String>,
    Query(with): Query<With>,
) -> Res<Json<Value>> {
    require_site(&state.pool, &site).await?;
    let asked = with.blocks.split(',').filter(|id| !id.is_empty());
    let asked: Vec<(&str, Option<&str>)> = asked
        .map(|one| {
            one.split_once(':')
                .map_or((one, None), |(id, look)| (id, Some(look)))
        })
        .collect();
    let bad = |(id, look): &(&str, Option<&str>)| {
        validate_id(id).is_err() || look.is_some_and(|look| !is_name(look))
    };
    if asked.len() > MAX_WITH || asked.iter().any(bad) {
        return Err(ApiError::bad_request("invalid ids").into());
    }
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let all = gesso_db::parts::list_in(&mut conn, &site).await?;
    let wanted: BTreeSet<String> = asked.iter().map(|(id, _)| (*id).to_owned()).collect();
    let lang = match &with.lang {
        Some(lang) => translations::languages_in(&mut conn, &site)
            .await?
            .find(lang)
            .map(str::to_owned),
        None => None,
    };
    let lang = lang.as_deref();
    let stored = gesso_db::parts::load_for(&mut conn, &site, lang, wanted, Version::Draft).await?;
    let mut shown = match with.used {
        true => Some(parts_shown(&mut conn, &site).await?),
        false => None,
    };
    drop(conn);
    let mut out = Vec::with_capacity(all.len());
    for part in all {
        let (mut blocks, mut looks, mut variants) = (None, BTreeMap::new(), Vec::new());
        for (_, look) in asked.iter().filter(|(id, _)| *id == part.id) {
            let drawn = editor_blocks(&parts::drawn(&part.id, *look, &stored))?;
            match look {
                Some(look) => drop(looks.insert((*look).to_owned(), drawn)),
                None => blocks = Some(drawn),
            }
            let all = stored
                .get(&part.id)
                .map(parts::variants)
                .unwrap_or_default();
            variants = (all.into_iter())
                .map(|(id, name)| json!({ "id": id, "name": name }))
                .collect();
        }
        out.push(Part {
            blocks,
            looks,
            variants,
            used: (shown.as_mut()).map(|shown| shown.remove(&part.id).unwrap_or_default()),
            id: part.id,
            name: part.title,
            revision: part.revision,
            updated_at: part.updated_at,
            published_at: part.published_at,
            has_unpublished_edits: part.standing.pending != Pending::None,
            standing: part.standing,
        });
    }
    Ok(Json(json!({ "parts": out })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    name: String,
    /// The section it starts from, with everything in it. Its blocks get new ids.
    node: Option<changes::Node>,
}

impl WireBody for Create {
    const MAX_BYTES: usize = 256 * 1024;
    fn validate(&self) -> Res<()> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(Fail::field("name", "required"));
        }
        if name.len() > MAX_NAME_LEN {
            return Err(Fail::field("name", "too long"));
        }
        self.stored().map(|_| ())
    }
}

impl Create {
    /// Tree and settings of the new part. The rules are those for a block that
    /// is put on a page.
    fn stored(&self) -> Res<(Node, Map<String, Value>)> {
        let page = json!({ "id": "part", "kind": "page" });
        let page: Node = serde_json::from_value(page).map_err(|_| ApiError::internal())?;
        let node = match &self.node {
            Some(node) => node.clone(),
            None => serde_json::from_value(json!({ "id": "section", "kind": "section" }))
                .map_err(|_| ApiError::internal())?,
        };
        let insert = Op::Insert {
            parent: page.id.clone(),
            index: 0,
            node,
        };
        let (tree, seo, _) = apply_to_page(&page, &Map::new(), &[insert])
            .map_err(|err| Fail::field("node", err.to_string()))?;
        Ok((tree, seo))
    }
}

async fn create(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(site): Path<String>,
    Wire(body): Wire<Create>,
) -> Res<(StatusCode, Json<EditorPage>)> {
    user.require(Permission::Design)?;
    require_site(&state.pool, &site).await?;
    let (tree, seo) = body.stored()?;
    let id = new_id();
    let start = Page {
        slug: part_slug(&id),
        id,
        site_id: site.clone(),
        title: body.name.trim().to_owned(),
        tree,
        seo,
        updated_at: 0,
    };
    let blocks = start.tree.clone();
    let start = start.with_new_ids();
    let ids = pending::ids_of_copy(&blocks, &start.tree);
    let ip = ip.to_string();
    let actor = Actor::of(&user, &ip);
    let mut tx = user.begin(&state.pool).await?;
    let source = match blocks.children.first() {
        Some(top) => pending::page_with_in(&mut tx, &site, &top.id).await?,
        None => None,
    };
    if let Some(node) = &body.node {
        let from = match &source {
            Some(source) => Doc::get_in(&mut tx, source).await?,
            None => None,
        };
        bindings::check_copy_in(&mut tx, &site, node, from.as_ref()).await?;
    }
    let (title, right) = (&start.title, user.design());
    let part =
        gesso_db::parts::create_in(&mut tx, &site, title, start.tree, start.seo, right).await?;
    let made = Target::page(&part.id);
    pending::made_from_in(&mut tx, &made, actor.user, source.as_ref(), &ids).await?;
    approvals::note_editor(&mut tx, &made, actor.user).await?;
    let who = Some(actor.user);
    audit::record(&mut *tx, "part.create", who, Some(&part.id), actor.ip, None).await?;
    tx.commit().await.map_err(DbError::from)?;
    let page = load_editor_by_id(&state.pool, &part.id).await?;
    Ok((StatusCode::CREATED, Json(page)))
}

/// Where a part stands, also through another part.
async fn uses(
    State(state): State<AppState>,
    auth::Part(reach): auth::Part,
    Path((site, id)): Path<(String, String)>,
) -> Res<Json<Value>> {
    check_id(&id)?;
    require_site(&state.pool, &site).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let used = gesso_db::parts::reach(&mut conn, &site, &id).await?;
    // Somebody who works on a part of the site reads of the others only how
    // many there are.
    let ids: Vec<String> = used.places.iter().map(|place| place.id.clone()).collect();
    let own = own_roles::within_in(&mut conn, &reach, &ids).await?;
    let (own, others): (Vec<_>, Vec<_>) = used
        .places
        .iter()
        .partition(|place| own.contains(&place.id));
    let places = own.into_iter().map(|place| {
        json!({
            "kind": place.kind, "id": place.id, "title": place.title, "name": place.name(),
            "draft": place.draft, "live": place.live, "trashed": place.trashed,
        })
    });
    let mut out = json!({ "places": places.collect::<Vec<_>>() });
    if !others.is_empty() {
        out["others"] = json!(others.len());
    }
    Ok(Json(out))
}

/// Refuse to take a part away while something shows it.
pub(crate) async fn check_unused(conn: &mut SqliteConnection, target: &Target) -> Res<()> {
    unused(conn, target, false).await
}

/// [`check_unused`] for a part that goes offline together with what came online
/// with it. Drafts showed it before too, and they keep it.
pub(crate) async fn check_unseen(conn: &mut SqliteConnection, target: &Target) -> Res<()> {
    unused(conn, target, true).await
}

async fn unused(conn: &mut SqliteConnection, target: &Target, drafts_may: bool) -> Res<()> {
    let Some(info) = targets::info_in(conn, target).await? else {
        return Ok(());
    };
    if !gesso_core::content::is_part_slug(&info.slug) {
        return Ok(());
    }
    let mut used = gesso_db::parts::uses(conn, &info.site_id, &target.id).await?;
    if drafts_may {
        used.places
            .retain(|place| place.live || !matches!(place.kind, "page" | "part" | "item"));
    }
    if used.is_empty() {
        return Ok(());
    }
    let message = format!(
        "“{}” is still used in {}. Take it out there first, or use it there as a normal section.",
        info.title,
        used.summary()
    );
    Err(Fail::in_use(message, &used))
}

#[cfg(test)]
mod tests;
