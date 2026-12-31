//! HTTP routes for the media library, except uploading and serving files.

use super::sniff::{Group, Kind};
use super::store;
use super::{clean_alt, clean_name, marks, serve, ALT_TOO_LONG};
use crate::auth::{AuthUser, Part};
use crate::content::live::Actor;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{ApiError, AppState, ClientIp, Turn};
use crate::reviews::{AtOnce, By, Face, On};
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use gesso_core::roles::Permission;
use gesso_db::media::{Caption, Cursor, Filter, Media as Row};
use gesso_db::sessions::SessionUser;
use gesso_db::usage::{self, Usage};
use gesso_db::{approvals, own_roles};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sqlx::SqliteConnection;
use std::collections::HashSet;

/// Mounted under `/api/editor` (session + role guard + CSRF apply).
pub fn editor_router() -> Router<AppState> {
    Router::new()
        .route("/media", get(list))
        .route("/media/{id}", get(show).delete(remove).patch(describe))
        .route("/media/{id}/usage", get(usage))
        .route("/media/{id}/replace", post(super::replace::replace))
}

/// Public, cacheable file route.
pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/media/{name}", get(serve::file))
        .route("/media/fonts/{name}", get(serve::font))
}

/// What to change. Left out: stays as it is.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Description {
    alt: Option<String>,
    name: Option<String>,
    captions: Option<Vec<NewCaption>>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewCaption {
    media_id: String,
    language: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    default: bool,
}

const MAX_CAPTIONS: usize = 40;
const MAX_LABEL_CHARS: usize = 60;

impl WireBody for Description {
    const MAX_BYTES: usize = 32 * 1024;

    fn validate(&self) -> Res<()> {
        if let Some(alt) = &self.alt {
            clean_alt(alt).map_err(|_| Fail::field("alt", ALT_TOO_LONG))?;
        }
        if self
            .name
            .as_ref()
            .is_some_and(|name| gesso_core::names::clean(name).is_none())
        {
            return Err(Fail::field("name", "A file needs a name."));
        }
        let captions = self.captions.as_deref().unwrap_or_default();
        if captions.len() > MAX_CAPTIONS {
            return Err(Fail::field("captions", "too many"));
        }
        let mut languages = HashSet::new();
        for caption in captions {
            let Some(language) = crate::publish::parse_language(&caption.language) else {
                return Err(Fail::field(
                    "captions",
                    "The language has to be a tag such as en or pt-BR.",
                ));
            };
            if !languages.insert(language.to_ascii_lowercase()) {
                return Err(Fail::field(
                    "captions",
                    format!("There are two captions for \"{language}\"."),
                ));
            }
            if caption.label.chars().count() > MAX_LABEL_CHARS {
                return Err(Fail::field(
                    "captions",
                    "The name of a language is too long.",
                ));
            }
        }
        if captions.iter().filter(|caption| caption.default).count() > 1 {
            return Err(Fail::field(
                "captions",
                "Only one language can be shown first.",
            ));
        }
        Ok(())
    }
}

/// The caption files of a video, checked against the library.
async fn captions_for(
    conn: &mut sqlx::SqliteConnection,
    video: &Row,
    wanted: Vec<NewCaption>,
) -> Res<Vec<Caption>> {
    let mut out = Vec::with_capacity(wanted.len());
    if video.kind != Group::Video.as_str() && !wanted.is_empty() {
        return Err(Fail::field("captions", "Only a video can have captions."));
    }
    for caption in wanted {
        let file = gesso_db::media::get_in(conn, &caption.media_id).await?;
        if file.is_none_or(|file| file.ext != Kind::Vtt.ext()) {
            return Err(Fail::field(
                "captions",
                "Captions have to be a WebVTT file of the library.",
            ));
        }
        let language = crate::publish::parse_language(&caption.language).unwrap_or_default();
        let label: String = caption.label.chars().filter(|c| !c.is_control()).collect();
        let label = label.trim();
        out.push(Caption {
            media_id: caption.media_id,
            label: if label.is_empty() { &language } else { label }.to_owned(),
            language,
            is_default: caption.default,
        });
    }
    Ok(out)
}

/// "en, pt-BR", for the activity log.
fn languages(captions: &[Caption]) -> String {
    let all: Vec<&str> = captions.iter().map(|c| c.language.as_str()).collect();
    all.join(", ")
}

/// The library belongs to everybody. Somebody who works on a part of the site
/// changes a file there only while nothing outside that part uses it, and one
/// that nothing uses only when they uploaded it.
pub(super) async fn check_theirs_in(
    conn: &mut sqlx::SqliteConnection,
    user: &SessionUser,
    file: &Row,
    used: &Usage,
) -> Result<(), ApiError> {
    let reach = user.reach();
    if !reach.is_limited() {
        return Ok(());
    }
    let ids: Vec<String> = used.places.iter().map(|place| place.id.clone()).collect();
    let own = own_roles::within_in(conn, &reach, &ids).await?;
    let theirs = file.uploaded_by.as_deref() == Some(user.user_id.as_str());
    let inside = ids.iter().all(|id| own.contains(id)) && (theirs || !ids.is_empty());
    inside.then_some(()).ok_or(ApiError::outside())
}

/// Change what is known about a file. Pages keep the alt text they were given,
/// but an image that has none of its own, such as one in a collection item,
/// shows the one from here, and a file field shows the name: for those it is a
/// live change.
async fn describe(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: crate::policy::Bypass,
    Path(id): Path<String>,
    Wire(body): Wire<Description>,
) -> Res<Json<Item>> {
    if !store::is_hash(&id) {
        return Err(ApiError::not_found().into());
    }
    let mut tx = user.begin(&state.pool).await?;
    let before = gesso_db::media::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let used = usage::shown(&mut tx, &id).await?;
    check_theirs_in(&mut tx, &user.0, &before, &used).await?;
    let after = body.onto(&mut tx, &before).await?;
    if before == after {
        return Ok(Json(Item::from(&before)));
    }
    let sites = used.live_sites();
    for site in &sites {
        bypass
            .live_or_ask(&mut tx, &user, site, &id, "media.update")
            .await?;
    }
    let ip = ip.to_string();
    describe_in(&mut tx, Actor::of(&user, &ip), &before, &after).await?;
    let owed = crate::publish::owe_if(&state, !sites.is_empty());
    tx.commit().await.map_err(gesso_db::DbError::from)?;
    owed.pay().await;
    Ok(Json(Item::from(&after)))
}

impl Description {
    /// What the file is like with this.
    async fn onto(&self, conn: &mut SqliteConnection, before: &Row) -> Res<Row> {
        let mut after = before.clone();
        if let Some(alt) = &self.alt {
            after.alt = clean_alt(alt)?;
        }
        if let Some(name) = &self.name {
            let name = clean_name(name);
            after.original_name = match Kind::from_ext(&before.ext) {
                Some(kind) => kind.file_name(&name),
                None => name,
            };
        }
        if let Some(captions) = &self.captions {
            after.captions = captions_for(conn, before, captions.clone()).await?;
        }
        Ok(after)
    }
}

async fn describe_in(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    before: &Row,
    after: &Row,
) -> Result<(), gesso_db::DbError> {
    let id = before.id.as_str();
    if before.alt != after.alt {
        gesso_db::media::set_alt_in(conn, id, &after.alt).await?;
    }
    if before.original_name != after.original_name {
        gesso_db::media::set_name_in(conn, id, &after.original_name).await?;
    }
    if before.captions != after.captions {
        gesso_db::media::set_captions_in(conn, id, &after.captions).await?;
    }
    let (was, now) = (languages(&before.captions), languages(&after.captions));
    let changes = [
        ("alt text", before.alt.as_str(), after.alt.as_str()),
        ("name", &before.original_name, &after.original_name),
        ("captions", &was, &now),
    ];
    let detail = gesso_db::audit::changes(&changes);
    let (by, id) = (Some(actor.user), Some(id));
    gesso_db::audit::record(&mut *conn, "media.update", by, id, actor.ip, Some(&detail)).await
}

impl AtOnce for Description {
    const NEEDS: Permission = Permission::Publish;

    async fn check(&self, conn: &mut SqliteConnection, on: On<'_>, user: &AuthUser) -> Res<()> {
        let file = gesso_db::media::get_in(conn, on.target).await?;
        let file = file.ok_or_else(ApiError::not_found)?;
        let used = usage::shown(conn, &file.id).await?;
        Ok(check_theirs_in(conn, &user.0, &file, &used).await?)
    }

    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let Some(file) = gesso_db::media::get_in(conn, on.target).await? else {
            return Ok(None);
        };
        let mut captions = Vec::with_capacity(file.captions.len());
        let mut each = Vec::with_capacity(file.captions.len());
        for caption in &file.captions {
            each.push(json!([caption.media_id, caption.is_default]));
            let of = gesso_db::media::get_in(conn, &caption.media_id).await?;
            let name = of.map(|of| of.original_name).unwrap_or_default();
            captions.push(format!("{}: {name} {}", caption.language, caption.label));
        }
        let title = format!("Describe the file \"{}\"", file.original_name);
        let shown =
            json!({ "fileName": file.original_name, "alt": file.alt, "captions": captions });
        let each = self.captions.as_ref().map(|_| each);
        Ok(Some(Face::new(title, shown).on(json!(each))))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        let before = gesso_db::media::get_in(conn, on.target).await?;
        let before = before.ok_or_else(ApiError::not_found)?;
        let after = self.onto(conn, &before).await?;
        Ok(describe_in(conn, by.actor, &before, &after).await?)
    }

    /// Words for a picture say nothing to somebody who does not see it.
    async fn look(&self, conn: &mut SqliteConnection, on: On<'_>, _: &str) -> Res<Value> {
        let file = gesso_db::media::get_in(conn, on.target).await?;
        let file = file
            .filter(|file| file.kind == "image")
            .map(|file| Item::from(&file));
        Ok(file.map_or(Value::Null, |file| json!({ "picture": file.src() })))
    }
}

// ------------------------------------------------------------------ list

/// Matches `gesso_render::ImageAsset` (`src`, `alt`, `width`, `height`,
/// `variants[].{src,width}`), plus what the picker needs.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Item {
    pub(crate) id: String,
    /// `image`, `video`, `audio` or `document`.
    kind: String,
    mime: String,
    bytes: i64,
    name: String,
    alt: String,
    width: i64,
    height: i64,
    /// Of audio and video, when the file says.
    duration_ms: Option<i64>,
    src: String,
    variants: Vec<ItemVariant>,
    /// Of a video.
    captions: Vec<ItemCaption>,
    created_at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ItemCaption {
    media_id: String,
    src: String,
    language: String,
    label: String,
    default: bool,
}

#[derive(Debug, Serialize)]
struct ItemVariant {
    src: String,
    width: i64,
    height: i64,
}

impl From<&Row> for Item {
    fn from(r: &Row) -> Self {
        let kind = Kind::from_ext(&r.ext);
        let url = |w: Option<u32>| match kind {
            Some(k) => format!("/media/{}", store::file_name(&r.id, w, k)),
            None => String::new(),
        };
        Item {
            id: r.id.clone(),
            kind: r.kind.clone(),
            mime: r.mime.clone(),
            bytes: r.bytes,
            name: r.original_name.clone(),
            alt: r.alt.clone(),
            width: r.width,
            height: r.height,
            duration_ms: r.duration_ms,
            src: url(None),
            variants: r
                .variants
                .iter()
                .filter_map(|v| {
                    Some(ItemVariant {
                        src: url(Some(u32::try_from(v.width).ok()?)),
                        width: v.width,
                        height: v.height,
                    })
                })
                .collect(),
            captions: r
                .captions
                .iter()
                .map(|c| ItemCaption {
                    src: format!("/media/{}", store::file_name(&c.media_id, None, Kind::Vtt)),
                    media_id: c.media_id.clone(),
                    language: c.language.clone(),
                    label: c.label.clone(),
                    default: c.is_default,
                })
                .collect(),
            created_at: r.created_at,
        }
    }
}

impl Item {
    /// Address of the full file.
    pub(crate) fn src(&self) -> &str {
        &self.src
    }
}

/// The files with these ids, as the library shows them. Unknown ids are left
/// out.
pub(crate) async fn named_in(
    conn: &mut sqlx::SqliteConnection,
    ids: impl IntoIterator<Item = &String>,
) -> Result<Vec<Item>, gesso_db::DbError> {
    let mut out = Vec::new();
    for id in ids {
        out.extend(
            gesso_db::media::get_in(conn, id)
                .await?
                .as_ref()
                .map(Item::from),
        );
    }
    Ok(out)
}

#[derive(Deserialize)]
struct ListQuery {
    q: Option<String>,
    kind: Option<String>,
    mime: Option<String>,
    limit: Option<i64>,
    before: Option<String>,
    unused: Option<bool>,
}

#[derive(Serialize)]
struct Page {
    items: Vec<Item>,
    next: Option<String>,
    /// The most bytes a new file of each kind can have.
    limits: MaxBytes,
    /// Only where there is a limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    space: Option<Space>,
}

/// Bytes of all pictures and files, and how many they may have.
#[derive(Serialize)]
struct Space {
    used: u64,
    limit: u64,
}

#[derive(Serialize)]
struct MaxBytes {
    image: usize,
    document: usize,
    audio: usize,
    video: usize,
}

fn parse_cursor(s: &str) -> Option<Cursor> {
    let (at, id) = s.split_once('.')?;
    store::is_hash(id).then_some(())?;
    Some(Cursor {
        created_at: at.parse().ok()?,
        id: id.to_owned(),
    })
}

async fn list(
    State(state): State<AppState>,
    query: Result<Query<ListQuery>, QueryRejection>,
) -> Result<Json<Page>, ApiError> {
    let Query(q) = query.map_err(|_| ApiError::bad_request("invalid query"))?;
    let after = match q.before.as_deref() {
        Some(s) => Some(parse_cursor(s).ok_or(ApiError::bad_request("invalid cursor"))?),
        None => None,
    };
    let limit = q.limit.unwrap_or(0);
    // One below the database clamp (200), so the extra row that signals a next
    // page is never cut off.
    let page_size = if limit <= 0 { 50 } else { limit.min(199) };
    // One extra row tells us whether another page exists.
    let text = q.q.as_deref().unwrap_or_default().trim();
    let mime = q.mime.as_deref().unwrap_or_default();
    let kind = q.kind.as_deref().unwrap_or_default();
    if text.chars().count() > 300
        || !(mime.is_empty() || Kind::ALL.iter().any(|known| known.mime() == mime))
        || !(kind.is_empty() || Group::parse(kind).is_some())
    {
        return Err(ApiError::bad_request("invalid media filter"));
    }
    let filter = Filter {
        text,
        kind,
        mime,
        unused: q.unused.unwrap_or_default(),
    };
    let mut rows =
        gesso_db::media::search(&state.pool, page_size + 1, after.as_ref(), filter).await?;
    let more = i64::try_from(rows.len()).unwrap_or(i64::MAX) > page_size;
    rows.truncate(usize::try_from(page_size).unwrap_or(50));
    let next = match (more, rows.last()) {
        (true, Some(last)) => Some(format!("{}.{}", last.created_at, last.id)),
        _ => None,
    };
    let limits = &state.media.limits;
    let space = match state.media.space.limit() {
        Some(limit) => Some(Space {
            used: state.media.space.used().await,
            limit,
        }),
        None => None,
    };
    Ok(Json(Page {
        space,
        items: rows.iter().map(Item::from).collect(),
        next,
        limits: MaxBytes {
            image: limits.of(Group::Image),
            document: limits.of(Group::Document),
            audio: limits.of(Group::Audio),
            video: limits.of(Group::Video),
        },
    }))
}

async fn show(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<Item>, ApiError> {
    if !store::is_hash(&id) {
        return Err(ApiError::not_found());
    }
    let row = gesso_db::media::get(&state.pool, &id)
        .await?
        .ok_or(ApiError::not_found())?;
    Ok(Json(Item::from(&row)))
}

#[derive(Serialize)]
struct PageUsage {
    id: String,
    title: String,
    draft: bool,
    published: bool,
}

/// A use outside the pages, such as the site header.
#[derive(Serialize)]
struct OtherUsage {
    kind: &'static str,
    id: String,
    /// Of an item or a field.
    collection_id: Option<String>,
    title: String,
    /// `title` in words, for example `the site header`.
    name: String,
    draft: bool,
    published: bool,
    trashed: bool,
}

#[derive(Serialize)]
struct UsageOut {
    pages: Vec<PageUsage>,
    places: Vec<OtherUsage>,
    /// Pages and items with a saved version that shows the file.
    versions: usize,
    more: bool,
    /// How many more places there are outside the part of the site that whoever
    /// asks works on.
    #[serde(skip_serializing_if = "is_none")]
    others: usize,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_none(count: &usize) -> bool {
    *count == 0
}

async fn usage(
    State(state): State<AppState>,
    Part(reach): Part,
    _turn: Turn,
    Path(id): Path<String>,
) -> Result<Json<UsageOut>, ApiError> {
    const LIMIT: usize = 50;
    if !store::is_hash(&id) {
        return Err(ApiError::not_found());
    }
    gesso_db::media::get(&state.pool, &id)
        .await?
        .ok_or(ApiError::not_found())?;
    let mut conn = state
        .pool
        .acquire()
        .await
        .map_err(gesso_db::DbError::from)?;
    let mut found = usage::shown(&mut conn, &id).await?;
    let ids: Vec<String> = found.places.iter().map(|place| place.id.clone()).collect();
    let own = own_roles::within_in(&mut conn, &reach, &ids).await?;
    found.places.retain(|place| own.contains(&place.id));
    let mut out = UsageOut {
        others: ids.len() - found.places.len(),
        pages: Vec::new(),
        places: Vec::new(),
        versions: found.versions,
        more: false,
    };
    for place in found.places {
        if place.kind == "page" {
            out.pages.push(PageUsage {
                id: place.id,
                title: place.title,
                draft: place.draft,
                published: place.live,
            });
        } else {
            out.places.push(OtherUsage {
                name: place.name(),
                kind: place.kind,
                id: place.id,
                collection_id: place.collection.map(|c| c.id),
                title: place.title,
                draft: place.draft,
                published: place.live,
                trashed: place.trashed,
            });
        }
    }
    out.more = out.pages.len() > LIMIT || out.places.len() > LIMIT;
    out.pages.truncate(LIMIT);
    out.places.truncate(LIMIT);
    Ok(Json(out))
}

// ---------------------------------------------------------------- delete

#[derive(Deserialize)]
struct RemoveQuery {
    force: Option<u8>,
}

/// Delete the row and record it. Hold the hash lock from before this until
/// [`remove_files`] is done, or an upload of the same file could lose its files.
pub(crate) async fn delete_row(
    conn: &mut sqlx::SqliteConnection,
    actor: Actor<'_>,
    row: &Row,
) -> Result<(), gesso_db::DbError> {
    gesso_db::audit::record(
        &mut *conn,
        "media.delete",
        Some(actor.user),
        Some(&row.id),
        actor.ip,
        None,
    )
    .await?;
    gesso_db::media::delete_in(conn, &row.id).await?;
    Ok(())
}

pub(crate) async fn remove_files(state: &AppState, row: &Row) {
    if let Some(kind) = Kind::from_ext(&row.ext) {
        let widths: Vec<u32> = row
            .variants
            .iter()
            .filter_map(|v| u32::try_from(v.width).ok())
            .collect();
        let freed = store::remove_all(&state.media.dir, &row.id, kind, &widths).await;
        state.media.space.give_back(freed).await;
    }
    marks::clear(&state.media.spool_dir, &row.id).await;
}

/// Call before the deletion of the row is stored, so that the files follow
/// also when the server stops between the two. Hold the lock of the hash.
pub(crate) async fn going(state: &AppState, id: &str) {
    // A full disk is a reason to delete something, not one to refuse it.
    if let Err(e) = marks::set(&state.media.spool_dir, id).await {
        tracing::warn!(error = %e, "could not mark a file that is deleted");
    }
}

async fn remove(
    State(state): State<AppState>,
    Extension(person): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: crate::policy::Bypass,
    Path(id): Path<String>,
    Query(q): Query<RemoveQuery>,
) -> Result<Response, ApiError> {
    person.require(Permission::Delete)?;
    if !store::is_hash(&id) {
        return Err(ApiError::not_found());
    }
    let ip = ip.to_string();
    let force = q.force == Some(1);
    // Row and files go together, under the hash lock, in a task a dropped
    // request cannot cancel half way.
    let task = tokio::spawn(gesso_db::audit::carried(async move {
        let lock = state
            .media
            .locks
            .lock_timeout(&id, super::HASH_LOCK_WAIT)
            .await
            .map_err(|_| ApiError::busy())?;
        // Not for a second click on a file that is gone.
        if gesso_db::media::get(&state.pool, &id).await?.is_none() {
            return Err(ApiError::not_found());
        }
        // Every document is read, so others can save meanwhile.
        let look = usage::last_look(&state.pool, &[&id]).await?;
        let mut tx = person.begin(&state.pool).await?;
        let row = gesso_db::media::get_in(&mut tx, &id)
            .await?
            .ok_or(ApiError::not_found())?;
        let used = look.find(&mut tx, &id).await?;
        check_theirs_in(&mut tx, &person.0, &row, &used).await?;
        if !used.is_empty() && !force {
            let mut message = format!("This file is still used in {}.", used.summary());
            if !used.live_sites().is_empty() {
                message = format!("{message} Visitors will no longer see it there.");
            }
            return Ok(Fail::in_use(message, &used).into_response());
        }
        // Taking a file away from the live site is a live change.
        let live = used.live_sites();
        for site in &live {
            if approvals::required(&mut tx, site).await? {
                bypass.admit(&mut tx, &person, &id, "media.delete").await?;
            }
        }
        delete_row(&mut tx, Actor::of(&person, &ip), &row).await?;
        // The published files still have a copy.
        let owed = crate::publish::owe_if(&state, !live.is_empty());
        going(&state, &id).await;
        tx.commit().await.map_err(gesso_db::DbError::from)?;
        remove_files(&state, &row).await;
        drop(lock);
        owed.pay().await;
        Ok::<_, ApiError>(StatusCode::NO_CONTENT.into_response())
    }));
    task.await.map_err(|_| ApiError::internal())?
}
