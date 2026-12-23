//! HTTP routes for the media library.

use super::raster::{self, Processed};
use super::sniff::{sniff, Kind, SNIFF_LEN};
use super::store::{self, FileName};
use super::svg;
use super::{MediaError, BODY_OVERHEAD, MAX_ALT_CHARS, MAX_NAME_CHARS};
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::encoding::none_match;
use crate::http::wire::{Fail, Res, Wire, WireBody};
use crate::http::{range, ApiError, AppState, ClientIp};
use axum::body::Body;
use axum::extract::multipart::{Multipart, MultipartError, MultipartRejection};
use axum::extract::rejection::QueryRejection;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::header::{self, HeaderMap, HeaderName, HeaderValue};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use gesso_core::roles::Permission;
use gesso_db::approvals;
use gesso_db::media::{Cursor, Media as Row, NewMedia, Variant};
use gesso_db::usage::{self, Target};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::net::IpAddr;
use tokio_util::io::ReaderStream;

const ALT_TOO_LONG: &str = "alt text is too long";

/// Mounted under `/api/editor` (session + role guard + CSRF apply).
pub fn editor_router(state: &AppState) -> Router<AppState> {
    let cap = state.media.limits.max_bytes.saturating_add(BODY_OVERHEAD);
    Router::new()
        .route(
            "/media",
            get(list).post(upload).layer(DefaultBodyLimit::max(cap)),
        )
        .route("/media/{id}", delete(remove).patch(describe))
        .route("/media/{id}/usage", get(usage))
        .route("/media/{id}/replace", post(super::replace::replace))
}

/// Public, cacheable file route.
pub fn public_router() -> Router<AppState> {
    Router::new()
        .route("/media/{name}", get(serve))
        .route("/media/fonts/{name}", get(serve_font))
}

// ---------------------------------------------------------------- upload

/// A spooled upload body; the file is removed when this is dropped.
struct Spool(std::path::PathBuf);

impl Drop for Spool {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

async fn create_spool(dir: &std::path::Path) -> std::io::Result<(Spool, tokio::fs::File)> {
    let mut nonce = [0u8; 8];
    getrandom::fill(&mut nonce).map_err(|_| std::io::Error::other("no randomness"))?;
    tokio::fs::create_dir_all(dir).await?;
    let path = dir.join(format!("upload-{:016x}.part", u64::from_le_bytes(nonce)));
    let file = tokio::fs::File::create(&path).await?;
    Ok((Spool(path), file))
}

fn spool_io(e: std::io::Error) -> ApiError {
    tracing::error!(error = %e, "upload spool failed");
    ApiError::internal()
}

pub(super) struct UploadMeta {
    pub(super) hash: String,
    pub(super) name: String,
    pub(super) alt: String,
}

struct Upload {
    spool: Spool,
    hash: String,
    kind: Kind,
    name: String,
    alt: String,
}

fn multipart_err(e: &MultipartError) -> ApiError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        ApiError::payload_too_large()
    } else {
        ApiError::bad_request("malformed multipart body")
    }
}

/// Stream the multipart body: the file part is hashed and spooled to disk up
/// to the byte cap, and the request is refused the moment it goes over. A file
/// that does not even start like an image is refused after the first 512 bytes.
async fn read_upload(
    mut mp: Multipart,
    max: usize,
    spool_dir: &std::path::Path,
) -> Result<Upload, ApiError> {
    use tokio::io::AsyncWriteExt;
    let mut file: Option<(Spool, String, Kind, String)> = None;
    let mut alt = String::new();
    let mut fields = 0;
    while let Some(mut field) = mp.next_field().await.map_err(|e| multipart_err(&e))? {
        fields += 1;
        if fields > 8 {
            return Err(ApiError::bad_request("too many form fields"));
        }
        match field.name() {
            Some("file") => {
                if file.is_some() {
                    return Err(ApiError::bad_request("send exactly one file"));
                }
                let name = clean_name(field.file_name().unwrap_or(""));
                let (spool, mut out) = create_spool(spool_dir).await.map_err(spool_io)?;
                // Only the first bytes stay in memory, for type sniffing.
                let mut head: Vec<u8> = Vec::with_capacity(SNIFF_LEN);
                let mut len = 0usize;
                let mut hasher = Sha256::new();
                let mut kind = None;
                while let Some(chunk) = field.chunk().await.map_err(|e| multipart_err(&e))? {
                    if len + chunk.len() > max {
                        return Err(MediaError::TooLarge.into());
                    }
                    len += chunk.len();
                    hasher.update(&chunk);
                    if head.len() < SNIFF_LEN {
                        let take = (SNIFF_LEN - head.len()).min(chunk.len());
                        head.extend_from_slice(&chunk[..take]);
                    }
                    if kind.is_none() && head.len() >= SNIFF_LEN {
                        kind = Some(sniff(&head).ok_or(MediaError::Unsupported)?);
                    }
                    out.write_all(&chunk).await.map_err(spool_io)?;
                }
                out.flush().await.map_err(spool_io)?;
                drop(out);
                let kind = match kind {
                    Some(k) => k,
                    None if len == 0 => return Err(MediaError::Invalid("the file is empty").into()),
                    None => sniff(&head).ok_or(MediaError::Unsupported)?,
                };
                file = Some((spool, hex(&hasher.finalize()), kind, name));
            }
            Some("alt") => {
                let mut raw = Vec::new();
                while let Some(chunk) = field.chunk().await.map_err(|e| multipart_err(&e))? {
                    // Four bytes per char is the UTF-8 ceiling.
                    if raw.len() + chunk.len() > MAX_ALT_CHARS * 4 {
                        return Err(ApiError::unprocessable(ALT_TOO_LONG));
                    }
                    raw.extend_from_slice(&chunk);
                }
                let text = String::from_utf8(raw)
                    .map_err(|_| ApiError::bad_request("alt text must be UTF-8"))?;
                alt = clean_alt(&text)?;
            }
            _ => {
                // Unknown fields are ignored but still drained under the body limit.
                while field
                    .chunk()
                    .await
                    .map_err(|e| multipart_err(&e))?
                    .is_some()
                {}
            }
        }
    }
    let (spool, hash, kind, name) =
        file.ok_or(ApiError::bad_request("a `file` part is required"))?;
    Ok(Upload {
        spool,
        hash,
        kind,
        name,
        alt,
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Description {
    alt: String,
}

impl WireBody for Description {
    const MAX_BYTES: usize = 8 * 1024;

    fn validate(&self) -> Res<()> {
        clean_alt(&self.alt)
            .map(|_| ())
            .map_err(|_| Fail::field("alt", ALT_TOO_LONG))
    }
}

/// Change the alt text of an image. Pages keep the text they were given, but
/// an image that has none of its own, such as one in a collection item, shows
/// this one: for those it is a live change.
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
    let alt = clean_alt(&body.alt)?;
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let before = gesso_db::media::get_in(&mut tx, &id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    if before.alt == alt {
        return Ok(Json(Item::from(&before)));
    }
    let used = usage::find(&mut tx, Target::Media(&id)).await?;
    let sites = used.live_sites();
    for site in &sites {
        bypass
            .live(&mut tx, &user, site, &id, "media.update")
            .await?;
    }
    gesso_db::media::set_alt_in(&mut tx, &id, &alt).await?;
    let ip = ip.to_string();
    gesso_db::audit::record(
        &mut *tx,
        "media.update",
        Some(&user.0.user_id),
        Some(&id),
        Some(&ip),
        Some(&gesso_db::audit::changes(&[(
            "alt text",
            &before.alt,
            &alt,
        )])),
    )
    .await?;
    tx.commit().await.map_err(gesso_db::DbError::from)?;
    if !sites.is_empty() {
        crate::publish::export_and_deploy(&state).await;
    }
    Ok(Json(Item::from(&Row { alt, ..before })))
}

fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0xf) as usize] as char);
    }
    s
}

pub(crate) fn content_hash(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Display name only: last path component, no control characters, bounded.
fn clean_name(raw: &str) -> String {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let name: String = base
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '<' | '>' | '"' | '\u{202e}'))
        .take(MAX_NAME_CHARS)
        .collect();
    let name = name.trim().to_owned();
    if name.is_empty() || name == "." || name == ".." {
        "upload".to_owned()
    } else {
        name
    }
}

fn clean_alt(raw: &str) -> Result<String, ApiError> {
    let alt: String = raw.chars().filter(|c| !c.is_control()).collect();
    let alt = alt.trim().to_owned();
    if alt.chars().count() > MAX_ALT_CHARS {
        return Err(ApiError::unprocessable(ALT_TOO_LONG));
    }
    Ok(alt)
}

pub(super) struct Stored {
    mime: &'static str,
    ext: &'static str,
    original: Vec<u8>,
    width: u32,
    height: u32,
    variants: Vec<(u32, u32, Vec<u8>)>,
    /// WebP sidecar for the original (`None` width) and each variant width.
    webp: Vec<(Option<u32>, Vec<u8>)>,
}

impl Stored {
    pub(super) fn into_webp(self) -> Vec<(Option<u32>, Vec<u8>)> {
        self.webp
    }
}

/// CPU-heavy part: runs on the blocking pool behind the semaphore.
pub(super) fn transform(
    kind: Kind,
    data: &[u8],
    limits: &super::Limits,
) -> Result<Stored, MediaError> {
    if kind == Kind::Svg {
        let s = svg::sanitize(data)?;
        return Ok(Stored {
            mime: kind.mime(),
            ext: kind.ext(),
            original: s.bytes,
            width: s.width,
            height: s.height,
            variants: vec![],
            webp: vec![],
        });
    }
    let Processed { original, variants } = raster::process(kind, data, limits)?;
    let mut webp = Vec::new();
    if let Some(bytes) = original.webp {
        webp.push((None, bytes));
    }
    let mut out_variants = Vec::with_capacity(variants.len());
    for v in variants {
        if let Some(bytes) = v.webp {
            webp.push((Some(v.width), bytes));
        }
        out_variants.push((v.width, v.height, v.bytes));
    }
    Ok(Stored {
        mime: kind.mime(),
        ext: kind.ext(),
        width: original.width,
        height: original.height,
        original: original.bytes,
        variants: out_variants,
        webp,
    })
}

fn media_io(e: std::io::Error) -> ApiError {
    tracing::error!(error = %e, "media write failed");
    ApiError::internal()
}

/// Write the variants, then the original. The original's presence implies the rest.
async fn write_files(
    media: &super::Media,
    hash: &str,
    stored: &Stored,
    kind: Kind,
) -> Result<Vec<Variant>, ApiError> {
    for (w, _, bytes) in &stored.variants {
        let name = FileName {
            hash: hash.to_owned(),
            width: Some(*w),
            kind,
        };
        store::write_atomic(&media.dir, &name, bytes)
            .await
            .map_err(media_io)?;
    }
    for (width, bytes) in &stored.webp {
        let name = FileName {
            hash: hash.to_owned(),
            width: *width,
            kind: Kind::Webp,
        };
        store::write_atomic(&media.dir, &name, bytes)
            .await
            .map_err(media_io)?;
    }
    let name = FileName {
        hash: hash.to_owned(),
        width: None,
        kind,
    };
    store::write_atomic(&media.dir, &name, &stored.original)
        .await
        .map_err(media_io)?;
    Ok(stored
        .variants
        .iter()
        .map(|(w, h, b)| Variant {
            width: i64::from(*w),
            height: i64::from(*h),
            bytes: i64::try_from(b.len()).unwrap_or(i64::MAX),
        })
        .collect())
}

/// Write the variants, then the original, then the row. The original's
/// presence implies the rest, and the row comes last.
async fn persist(
    state: &AppState,
    up: &UploadMeta,
    stored: &Stored,
    user_id: &str,
    kind: Kind,
) -> Result<(Row, bool), ApiError> {
    let variants = write_files(&state.media, &up.hash, stored, kind).await?;
    Ok(gesso_db::media::insert(
        &state.pool,
        &NewMedia {
            id: &up.hash,
            mime: stored.mime,
            ext: stored.ext,
            bytes: i64::try_from(stored.original.len()).unwrap_or(i64::MAX),
            width: i64::from(stored.width),
            height: i64::from(stored.height),
            original_name: &up.name,
            alt: &up.alt,
            uploaded_by: Some(user_id),
            variants: &variants,
        },
    )
    .await?)
}

/// Write the files and the row for one upload, holding the lock of its hash.
/// If that fails and no row exists, the files are removed. The lock makes the
/// "is there a row?" check and the removal atomic with respect to another
/// upload or a delete of the same bytes, so neither can lose its files.
pub(super) async fn commit_upload(
    state: AppState,
    up: UploadMeta,
    stored: Stored,
    user_id: String,
    kind: Kind,
    ip: IpAddr,
    detail: String,
) -> Result<(Row, bool), ApiError> {
    let media = &state.media;
    let _lock = media
        .locks
        .lock_timeout(&up.hash, super::HASH_LOCK_WAIT)
        .await
        .map_err(|_| ApiError::busy())?;
    match persist(&state, &up, &stored, &user_id, kind).await {
        Ok((row, created)) => {
            // Row and audit entry go together, even if the client is gone.
            if created {
                audit(&state, "media.upload", &user_id, &row.id, ip, &detail).await;
            }
            Ok((row, created))
        }
        Err(e) => {
            // When the lookup itself fails we cannot tell, so keep the files:
            // a leftover file is harmless, a row without files is a broken image.
            let has_row = match gesso_db::media::get(&state.pool, &up.hash).await {
                Ok(row) => row.is_some(),
                Err(_) => true,
            };
            if !has_row {
                let widths: Vec<u32> = stored.variants.iter().map(|v| v.0).collect();
                store::remove_all(&media.dir, &up.hash, kind, &widths).await;
            }
            Err(e)
        }
    }
}

async fn upload(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    multipart: Result<Multipart, MultipartRejection>,
) -> Result<Response, ApiError> {
    let media = &state.media;
    let max = media.limits.max_bytes;
    // Refuse an honest oversized upload before reading a byte of it.
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    if declared.is_some_and(|n| n > max.saturating_add(BODY_OVERHEAD)) {
        return Err(MediaError::TooLarge.into());
    }
    let multipart = multipart.map_err(|_| ApiError::bad_request("expected a multipart upload"))?;
    // Take an upload slot before reading any of the body; if the server is
    // saturated, answer 503 and leave the body unread.
    let slot = tokio::time::timeout(super::UPLOAD_WAIT, media.uploads.clone().acquire_owned())
        .await
        .map_err(|_| ApiError::busy())?
        .map_err(|_| ApiError::internal())?;
    let up = read_upload(multipart, max, &media.spool_dir).await?;

    // Same bytes as before: nothing to decode, and the answer is idempotent.
    if let Some(existing) = gesso_db::media::get(&state.pool, &up.hash).await? {
        return Ok((StatusCode::OK, Json(Item::from(&existing))).into_response());
    }

    let permit = media
        .cpu
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| ApiError::internal())?;
    let limits = media.limits;
    let (kind, spool) = (up.kind, up.spool);
    let up_meta = UploadMeta {
        hash: up.hash,
        name: up.name,
        alt: up.alt,
    };
    // The file is read into memory only here, at most `cpu` jobs at a time.
    // Both jobs own their permits: if this request is cancelled (client gone,
    // timeout) they keep holding the caps until the decode really ends.
    let held = (permit, slot);
    let probe = tokio::task::spawn_blocking(move || {
        let data = std::fs::read(&spool.0).map_err(|e| {
            tracing::error!(error = %e, "upload spool read failed");
            MediaError::Internal
        })?;
        drop(spool);
        // Header only: how much memory would decoding this take?
        let cost = if kind == Kind::Svg {
            0
        } else {
            super::pixel_cost(raster::pixels(kind, &data, &limits)?)
        };
        Ok::<_, MediaError>((data, cost, held))
    })
    .await
    .map_err(|_| ApiError::internal())??;
    let (data, cost, held) = probe;
    if cost > media.memory_total {
        return Err(MediaError::TooManyPixels.into());
    }
    let mem = if cost == 0 {
        None
    } else {
        Some(
            media
                .memory
                .clone()
                .acquire_many_owned(cost)
                .await
                .map_err(|_| ApiError::internal())?,
        )
    };
    #[cfg(test)]
    let gate = media.gate.clone();
    let stored = tokio::task::spawn_blocking(move || {
        let _held = (held, mem); // freed when the job ends, not the request
        #[cfg(test)]
        gate.enter();
        transform(kind, &data, &limits)
    })
    .await
    .map_err(|_| ApiError::internal())?;
    let stored = stored?;

    let detail = format!(
        "{} {}B {} variants",
        stored.mime,
        stored.original.len(),
        stored.variants.len()
    );
    // Writing files and the row, and cleaning up after a failure, run as one
    // task that a dropped request cannot cancel half way.
    let task = tokio::spawn(commit_upload(
        state.clone(),
        up_meta,
        stored,
        user.user_id.clone(),
        kind,
        ip,
        detail,
    ));
    let (row, created) = task.await.map_err(|_| ApiError::internal())??;
    if created {
        back_on_the_site(&state, [row.id.as_str()]).await;
    }
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(Item::from(&row))).into_response())
}

/// A file that was deleted while live pages used it comes back under the same
/// name when it is uploaded again. Those pages need it in the published folder.
pub(crate) async fn back_on_the_site<'a>(state: &AppState, new: impl IntoIterator<Item = &'a str>) {
    let live = async {
        let mut conn = state.pool.acquire().await?;
        for id in new {
            if usage::is_live(&mut conn, id).await? {
                return Ok(true);
            }
        }
        Ok::<_, gesso_db::DbError>(false)
    };
    // The upload itself is done, and the next publish makes up for this.
    match live.await {
        Ok(true) => drop(crate::publish::export_and_deploy(state).await),
        Ok(false) => {}
        Err(e) => tracing::warn!(error = %e, "could not check where an uploaded file is used"),
    }
}

/// Image files written for an import, with the per-hash lock still held when
/// this call created them. The row is inserted in the import transaction so a
/// concurrent same-hash upload cannot observe a row that import later rolls back.
pub(crate) struct Ingested<'a> {
    pub row: Row,
    commit: Option<IngestCommit<'a>>,
}

struct IngestCommit<'a> {
    _lock: super::HashGuard<'a>,
    kind: Kind,
    widths: Vec<u32>,
    mime: &'static str,
    ext: &'static str,
    bytes: i64,
    width: i64,
    height: i64,
    original_name: String,
    alt: String,
    uploaded_by: String,
    variants: Vec<Variant>,
}

impl Ingested<'_> {
    pub(crate) fn new_row(&self) -> Option<NewMedia<'_>> {
        self.commit.as_ref().map(|c| NewMedia {
            id: &self.row.id,
            mime: c.mime,
            ext: c.ext,
            bytes: c.bytes,
            width: c.width,
            height: c.height,
            original_name: &c.original_name,
            alt: &c.alt,
            uploaded_by: Some(&c.uploaded_by),
            variants: &c.variants,
        })
    }
}

/// Validate, re-encode and store image bytes using the same pipeline as
/// an HTTP upload. Used by the site importer for local assets in a zip.
/// Files are written under the hash lock; the database row is left to the
/// import transaction.
pub(crate) async fn ingest_bytes<'a>(
    state: &'a AppState,
    bytes: &[u8],
    name: &str,
    alt: &str,
    user_id: &str,
) -> Result<Ingested<'a>, ApiError> {
    let media = &state.media;
    if bytes.is_empty() {
        return Err(MediaError::Invalid("the file is empty").into());
    }
    if bytes.len() > media.limits.max_bytes {
        return Err(MediaError::TooLarge.into());
    }
    let kind = sniff(bytes).ok_or(MediaError::Unsupported)?;
    let hash = content_hash(bytes);
    let lock = media
        .locks
        .lock_timeout(&hash, super::HASH_LOCK_WAIT)
        .await
        .map_err(|_| ApiError::busy())?;
    if let Some(existing) = gesso_db::media::get(&state.pool, &hash).await? {
        return Ok(Ingested {
            row: existing,
            commit: None,
        });
    }
    let slot = tokio::time::timeout(super::UPLOAD_WAIT, media.uploads.clone().acquire_owned())
        .await
        .map_err(|_| ApiError::busy())?
        .map_err(|_| ApiError::internal())?;
    let permit = media
        .cpu
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| ApiError::internal())?;
    let limits = media.limits;
    let data = bytes.to_vec();
    let held = (permit, slot);
    let probe_kind = kind;
    let probe_limits = limits;
    let probe = tokio::task::spawn_blocking(move || {
        let cost = if probe_kind == Kind::Svg {
            0
        } else {
            super::pixel_cost(raster::pixels(probe_kind, &data, &probe_limits)?)
        };
        Ok::<_, MediaError>((data, cost, held))
    })
    .await
    .map_err(|_| ApiError::internal())??;
    let (data, cost, held) = probe;
    if cost > media.memory_total {
        return Err(MediaError::TooManyPixels.into());
    }
    let mem = if cost == 0 {
        None
    } else {
        Some(
            media
                .memory
                .clone()
                .acquire_many_owned(cost)
                .await
                .map_err(|_| ApiError::internal())?,
        )
    };
    let stored = tokio::task::spawn_blocking(move || {
        let _held = (held, mem);
        transform(kind, &data, &limits)
    })
    .await
    .map_err(|_| ApiError::internal())??;
    let original_name = clean_name(name);
    let alt = clean_alt(alt)?;
    let variants = write_files(media, &hash, &stored, kind).await?;
    let widths: Vec<u32> = stored.variants.iter().map(|(w, _, _)| *w).collect();
    let bytes = i64::try_from(stored.original.len()).unwrap_or(i64::MAX);
    let width = i64::from(stored.width);
    let height = i64::from(stored.height);
    let row = Row {
        id: hash,
        mime: stored.mime.to_owned(),
        ext: stored.ext.to_owned(),
        bytes,
        width,
        height,
        original_name: original_name.clone(),
        alt: alt.clone(),
        uploaded_by: Some(user_id.to_owned()),
        created_at: 0,
        variants: variants.clone(),
    };
    Ok(Ingested {
        commit: Some(IngestCommit {
            _lock: lock,
            kind,
            widths,
            mime: stored.mime,
            ext: stored.ext,
            bytes,
            width,
            height,
            original_name,
            alt,
            uploaded_by: user_id.to_owned(),
            variants,
        }),
        row,
    })
}

/// Remove files written for a rolled-back import. Skips a hash if a live row
/// exists (another upload of the same bytes committed while we held the lock
/// is impossible; a row after we drop the lock is left alone).
pub(crate) async fn rollback_ingested(state: &AppState, pending: Vec<Ingested<'_>>) {
    for item in pending {
        let Some(commit) = item.commit else {
            continue;
        };
        let id = item.row.id;
        let IngestCommit {
            _lock,
            kind,
            widths,
            ..
        } = commit;
        match gesso_db::media::get(&state.pool, &id).await {
            Ok(Some(_)) => {}
            Ok(None) => {
                store::remove_all(&state.media.dir, &id, kind, &widths).await;
            }
            Err(e) => tracing::error!(error = %e, id, "import media cleanup lookup failed"),
        }
        drop(_lock);
    }
}

async fn audit(
    state: &AppState,
    event: &str,
    actor: &str,
    subject: &str,
    ip: IpAddr,
    detail: &str,
) {
    let ip = ip.to_string();
    if let Err(e) = gesso_db::audit::record(
        &state.pool,
        event,
        Some(actor),
        Some(subject),
        Some(&ip),
        Some(detail),
    )
    .await
    {
        tracing::error!(error = %e, "audit write failed");
    }
}

// ------------------------------------------------------------------ list

/// Matches `gesso_render::ImageAsset` (`src`, `alt`, `width`, `height`,
/// `variants[].{src,width}`), plus what the picker needs.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Item {
    pub(crate) id: String,
    mime: String,
    bytes: i64,
    name: String,
    alt: String,
    width: i64,
    height: i64,
    src: String,
    variants: Vec<ItemVariant>,
    created_at: i64,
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
            mime: r.mime.clone(),
            bytes: r.bytes,
            name: r.original_name.clone(),
            alt: r.alt.clone(),
            width: r.width,
            height: r.height,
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
    mime: Option<String>,
    limit: Option<i64>,
    before: Option<String>,
    unused: Option<bool>,
}

#[derive(Serialize)]
struct Page {
    items: Vec<Item>,
    next: Option<String>,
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
    if text.chars().count() > 300
        || !matches!(
            mime,
            "" | "image/png" | "image/jpeg" | "image/webp" | "image/gif" | "image/svg+xml"
        )
    {
        return Err(ApiError::bad_request("invalid media filter"));
    }
    let mut rows = gesso_db::media::search_filtered(
        &state.pool,
        page_size + 1,
        after.as_ref(),
        text,
        mime,
        q.unused.unwrap_or_default(),
    )
    .await?;
    let more = i64::try_from(rows.len()).unwrap_or(i64::MAX) > page_size;
    rows.truncate(usize::try_from(page_size).unwrap_or(50));
    let next = match (more, rows.last()) {
        (true, Some(last)) => Some(format!("{}.{}", last.created_at, last.id)),
        _ => None,
    };
    Ok(Json(Page {
        items: rows.iter().map(Item::from).collect(),
        next,
    }))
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
}

async fn usage(
    State(state): State<AppState>,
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
    let found = usage::find(&mut conn, Target::Media(&id)).await?;
    let mut out = UsageOut {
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
        store::remove_all(&state.media.dir, &row.id, kind, &widths).await;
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
    let task = tokio::spawn(async move {
        let lock = state
            .media
            .locks
            .lock_timeout(&id, super::HASH_LOCK_WAIT)
            .await
            .map_err(|_| ApiError::busy())?;
        let mut tx = gesso_db::begin_immediate(&state.pool).await?;
        let row = gesso_db::media::get_in(&mut tx, &id)
            .await?
            .ok_or(ApiError::not_found())?;
        let used = usage::find(&mut tx, Target::Media(&id)).await?;
        if !used.is_empty() && !force {
            let mut message = format!("This file is still used in {}.", used.summary());
            if !used.live_sites().is_empty() {
                message.push_str(" Visitors will no longer see it there.");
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
        tx.commit().await.map_err(gesso_db::DbError::from)?;
        remove_files(&state, &row).await;
        drop(lock);
        if !live.is_empty() {
            // The published files still have a copy.
            crate::publish::export_and_deploy(&state).await;
        }
        Ok::<_, ApiError>(StatusCode::NO_CONTENT.into_response())
    });
    task.await.map_err(|_| ApiError::internal())?
}

// ----------------------------------------------------------------- serve

const CORP: HeaderName = HeaderName::from_static("cross-origin-resource-policy");
/// SVG is data, never a document: no script, no network, no navigation.
const SVG_CSP: HeaderValue =
    HeaderValue::from_static("default-src 'none'; style-src 'unsafe-inline'; sandbox");

fn not_found() -> Response {
    ApiError::not_found().into_response()
}

async fn serve(
    State(state): State<AppState>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Response {
    // Everything after this line only sees a validated, server-shaped name.
    let Some(file) = store::parse_name(&name) else {
        return not_found();
    };
    let stored = LibraryFile {
        path: file.path(&state.media.dir),
        etag: file.etag(),
        mime: file.kind.mime(),
        // SVG is text; the other formats are compressed already.
        text: (file.kind == Kind::Svg).then_some(name),
    };
    let mut res = send(&state, stored, &headers).await;
    if file.kind == Kind::Svg && !res.status().is_client_error() {
        let h = res.headers_mut();
        h.insert(header::CONTENT_SECURITY_POLICY, SVG_CSP);
        // Images embed fine as attachments; opening one directly downloads it.
        if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{}.svg\"", file.hash))
        {
            h.insert(header::CONTENT_DISPOSITION, v);
        }
    }
    res
}

/// A stored web font. The public pages and the editor canvas load the same
/// address, so a new font shows on the canvas before anything is published.
async fn serve_font(
    State(state): State<AppState>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Response {
    let Some(path) = crate::site::font_file(&state.media.dir, &name) else {
        return not_found();
    };
    let stylesheet = name.ends_with(".css");
    let stored = LibraryFile {
        etag: format!("\"{}\"", &name[..32]),
        mime: crate::site::content_type(&path),
        path,
        text: stylesheet.then(|| format!("fonts/{name}")),
    };
    let mut res = send(&state, stored, &headers).await;
    // Browsers fetch fonts with CORS, and the canvas has an opaque origin.
    res.headers_mut().insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    res
}

/// A file of the library whose name holds a hash of its content.
struct LibraryFile {
    path: std::path::PathBuf,
    /// Quoted.
    etag: String,
    mime: &'static str,
    /// Set for text: its name under `media/`, where a publish puts compressed
    /// copies.
    text: Option<String>,
}

async fn send(state: &AppState, file: LibraryFile, headers: &HeaderMap) -> Response {
    let copy = match &file.text {
        Some(name) => {
            let published = state.public_dir.join("media").join(name);
            crate::site::copy_of(state.site_cache.clone(), published, headers).await
        }
        None => None,
    };
    let mut etag = file.etag;
    if let Some((coding, ..)) = &copy {
        etag.insert_str(etag.len() - 1, &format!("-{}", coding.suffix()));
    }
    let mut res = if none_match(headers, &etag) {
        let mut r = Response::new(Body::empty());
        *r.status_mut() = StatusCode::NOT_MODIFIED;
        r
    } else if let Some((coding, f, len)) = copy {
        let mut r = Response::new(Body::from_stream(ReaderStream::new(f)));
        r.headers_mut().insert(header::CONTENT_LENGTH, len.into());
        r.headers_mut().insert(
            header::CONTENT_ENCODING,
            HeaderValue::from_static(coding.token()),
        );
        r
    } else {
        let Ok(f) = tokio::fs::File::open(&file.path).await else {
            return not_found();
        };
        let Ok(meta) = f.metadata().await else {
            return not_found();
        };
        if !meta.is_file() {
            return not_found();
        }
        let span = range::requested(headers, &etag, meta.len());
        let Ok(body) = span.body(f, meta.len()).await else {
            return not_found();
        };
        let mut r = Response::new(body);
        *r.status_mut() = span.status();
        span.write_headers(meta.len(), r.headers_mut());
        r
    };
    let h = res.headers_mut();
    if file.text.is_some() {
        h.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    }
    if let Ok(v) = HeaderValue::from_str(&etag) {
        h.insert(header::ETAG, v);
    }
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(file.mime));
    h.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=31536000, immutable"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // Opaque canvas origin (sandbox without allow-same-origin) can embed these.
    h.insert(CORP, HeaderValue::from_static("cross-origin"));
    res
}
