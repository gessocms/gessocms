//! From bytes sent by a client, or files found by an import, to a file and a
//! row in the library.
//!
//! A body is streamed to a temp file and hashed on the way. Images are then
//! decoded and written again; every other file is checked by `inspect` and
//! moved into place as it is, without ever being held in memory.

use super::inspect::{self, Facts};
use super::raster::{self, Processed};
use super::sniff::{family, Family, Group, Kind, SNIFF_LEN};
use super::store::{self, FileName};
use super::{clean_alt, clean_name, marks, svg, Item, MediaError, BODY_OVERHEAD, MAX_ALT_CHARS};
use crate::auth::AuthUser;
use crate::http::wire::Res;
use crate::http::{ApiError, AppState, ClientIp};
use axum::body::{Body, BodyDataStream, Bytes};
use axum::extract::multipart::{Field, Multipart, MultipartError, MultipartRejection};
use axum::extract::{DefaultBodyLimit, State};
use axum::http::header::{self, HeaderMap};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Extension, Json, Router};
use gesso_db::media::{Media as Row, NewMedia, Variant};
use gesso_db::sessions::{Asked, SessionUser};
use sha2::{Digest, Sha256};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::OwnedSemaphorePermit;
use tokio_stream::StreamExt;

/// A body that stops coming for this long is given up. There is no limit on
/// the whole upload but the one of the router: a video takes minutes on a slow
/// line.
const IDLE: Duration = Duration::from_secs(30);

/// Mounted under `/api/editor`, outside the short request timeout.
pub fn upload_router(state: &AppState) -> Router<AppState> {
    let cap = state.media.limits.largest().saturating_add(BODY_OVERHEAD);
    Router::new().route("/media", post(upload).layer(DefaultBodyLimit::max(cap)))
}

/// A file being received or checked; removed when this is dropped.
pub(crate) struct Spool(PathBuf);

impl Spool {
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Spool {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

pub(crate) const SPOOL_PREFIX: &str = "upload-";

pub(crate) async fn create_spool(dir: &Path) -> std::io::Result<(Spool, tokio::fs::File)> {
    let mut nonce = [0u8; 8];
    getrandom::fill(&mut nonce).map_err(|_| std::io::Error::other("no randomness"))?;
    tokio::fs::create_dir_all(dir).await?;
    let name = format!("{SPOOL_PREFIX}{:016x}.part", u64::from_le_bytes(nonce));
    let path = dir.join(name);
    let file = tokio::fs::File::create(&path).await?;
    Ok((Spool(path), file))
}

/// Delete what uploads left behind when the server was stopped half way: in
/// the folder they arrive in, and in the folders of the library.
pub(crate) async fn sweep(spool: &Path, library: &Path) {
    sweep_dir(spool, SPOOL_PREFIX).await;
    let Ok(mut shards) = tokio::fs::read_dir(library).await else {
        return;
    };
    while let Ok(Some(shard)) = shards.next_entry().await {
        sweep_dir(&shard.path(), store::TEMP_PREFIX).await;
    }
}

async fn sweep_dir(dir: &Path, prefix: &str) {
    const STALE: Duration = Duration::from_secs(24 * 60 * 60);
    let Ok(mut entries) = tokio::fs::read_dir(dir).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let ours = entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(prefix));
        let old = match entry.metadata().await.and_then(|meta| meta.modified()) {
            Ok(at) => at.elapsed().is_ok_and(|age| age > STALE),
            Err(_) => false,
        };
        if ours && old {
            let _ = tokio::fs::remove_file(entry.path()).await;
        }
    }
}

fn spool_io(e: std::io::Error) -> ApiError {
    if crate::startup::is_full(&e) {
        tracing::error!("an upload did not fit: no space is left");
        return ApiError::disk_full();
    }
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
    len: u64,
    family: Family,
    meta: UploadMeta,
}

fn multipart_err(e: &MultipartError) -> ApiError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        ApiError::payload_too_large()
    } else {
        ApiError::bad_request("malformed multipart body")
    }
}

/// The next piece of a field, unless the client went silent.
async fn next_chunk(field: &mut Field<'_>) -> Result<Option<Bytes>, ApiError> {
    match tokio::time::timeout(IDLE, field.chunk()).await {
        Ok(chunk) => chunk.map_err(|e| multipart_err(&e)),
        Err(_) => Err(ApiError::bad_request("the upload stopped before its end")),
    }
}

/// Where a file comes from while it arrives.
enum Pieces<'a> {
    /// A part of a form.
    Part(Field<'a>),
    /// The whole body.
    Body(BodyDataStream),
}

impl Pieces<'_> {
    async fn next(&mut self) -> Result<Option<Bytes>, ApiError> {
        let body = match self {
            Self::Part(field) => return next_chunk(field).await,
            Self::Body(body) => body,
        };
        match tokio::time::timeout(IDLE, body.next()).await {
            Ok(None) => Ok(None),
            Ok(Some(Ok(chunk))) => Ok(Some(chunk)),
            _ => Err(ApiError::bad_request("the upload stopped before its end")),
        }
    }
}

/// A file that has arrived, before anything looked into it.
struct Received {
    spool: Spool,
    len: u64,
    hash: String,
    family: Family,
}

/// Write the pieces of a file to disk and hash them on the way, up to the cap
/// of its type. It is refused the moment it goes over. A file that does not
/// even start like an accepted one is refused after the first 512 bytes.
async fn receive(limits: &super::Limits, spool_dir: &Path, mut from: Pieces<'_>) -> Res<Received> {
    use tokio::io::AsyncWriteExt;
    let (spool, mut out) = create_spool(spool_dir).await.map_err(spool_io)?;
    // Only the first bytes stay in memory, for type sniffing.
    let mut head: Vec<u8> = Vec::with_capacity(SNIFF_LEN);
    let mut len = 0usize;
    let mut max = limits.largest();
    let mut hasher = Sha256::new();
    let mut found = None;
    while let Some(chunk) = from.next().await? {
        len += chunk.len();
        if len > max {
            return Err(limits.refuse(MediaError::TooLarge));
        }
        hasher.update(&chunk);
        if head.len() < SNIFF_LEN {
            let take = (SNIFF_LEN - head.len()).min(chunk.len());
            head.extend_from_slice(&chunk[..take]);
        }
        if found.is_none() && head.len() >= SNIFF_LEN {
            let family = family(&head).ok_or(MediaError::Unsupported)?;
            max = limits.of(family.group());
            found = Some(family);
        }
        out.write_all(&chunk).await.map_err(spool_io)?;
    }
    // The file is renamed into the library, so it has to be whole.
    out.sync_all().await.map_err(spool_io)?;
    drop(out);
    let family = match found {
        Some(family) => family,
        None if len == 0 => return Err(MediaError::Invalid("the file is empty").into()),
        None => family(&head).ok_or(MediaError::Unsupported)?,
    };
    if len > limits.of(family.group()) {
        return Err(limits.refuse(MediaError::TooLarge));
    }
    Ok(Received {
        spool,
        len: len as u64,
        hash: hex(&hasher.finalize()),
        family,
    })
}

/// Refuse an honest oversized upload before reading a byte of it, and take an
/// upload slot before reading any of the body; if the server is saturated,
/// answer 503 and leave the body unread. Films have their own slots, so a few
/// of them never keep somebody from adding a photo.
async fn admit(state: &AppState, headers: &HeaderMap) -> Res<OwnedSemaphorePermit> {
    let media = &state.media;
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<usize>().ok());
    let over = |max: usize| declared.is_some_and(|n| n > max.saturating_add(BODY_OVERHEAD));
    if over(media.limits.largest()) {
        return Err(media.limits.refuse(MediaError::TooLarge));
    }
    // Nobody waits for a long upload that is refused in the end.
    let coming = declared.unwrap_or_default().saturating_sub(BODY_OVERHEAD) as u64;
    media.space.check(coming.max(1)).await?;
    let slots = if over(media.limits.of(Group::Image)) {
        &media.large_uploads
    } else {
        &media.uploads
    };
    let slot = tokio::time::timeout(super::UPLOAD_WAIT, slots.clone().acquire_owned()).await;
    let slot = slot.map_err(|_| ApiError::busy())?;
    Ok(slot.map_err(|_| ApiError::internal())?)
}

/// Like [`ingest_bytes`], for a body that is the file and nothing else.
pub(crate) async fn ingest_body<'a>(
    state: &'a AppState,
    headers: &HeaderMap,
    body: Body,
    (name, alt): (&str, &str),
    user_id: &str,
) -> Res<Ingested<'a>> {
    let limits = state.media.limits;
    let _slot = admit(state, headers).await?;
    let body = Pieces::Body(body.into_data_stream());
    let file = receive(&limits, &state.media.spool_dir, body).await?;
    let source = Source::Spool(file.spool);
    let about = (file.hash, file.len);
    let done = ingest(state, source, file.family, about, (name, alt), user_id).await;
    done.map_err(|error| limits.refuse(error))
}

/// Read the multipart body: one file, and what it shows.
async fn read_upload(mut mp: Multipart, limits: &super::Limits, spool_dir: &Path) -> Res<Upload> {
    let mut file: Option<(Received, String)> = None;
    let mut alt = String::new();
    let mut fields = 0;
    while let Some(mut field) = mp.next_field().await.map_err(|e| multipart_err(&e))? {
        fields += 1;
        if fields > 8 {
            return Err(ApiError::bad_request("too many form fields").into());
        }
        match field.name() {
            Some("file") => {
                if file.is_some() {
                    return Err(ApiError::bad_request("send exactly one file").into());
                }
                let name = clean_name(field.file_name().unwrap_or(""));
                file = Some((receive(limits, spool_dir, Pieces::Part(field)).await?, name));
            }
            Some("alt") => {
                let mut raw = Vec::new();
                while let Some(chunk) = next_chunk(&mut field).await? {
                    // Four bytes per char is the UTF-8 ceiling.
                    if raw.len() + chunk.len() > MAX_ALT_CHARS * 4 {
                        return Err(ApiError::unprocessable(super::ALT_TOO_LONG).into());
                    }
                    raw.extend_from_slice(&chunk);
                }
                let text = String::from_utf8(raw)
                    .map_err(|_| ApiError::bad_request("alt text must be UTF-8"))?;
                alt = clean_alt(&text)?;
            }
            _ => {
                // Unknown fields are ignored but still drained under the body limit.
                while next_chunk(&mut field).await?.is_some() {}
            }
        }
    }
    let (file, name) = file.ok_or(ApiError::bad_request("a `file` part is required"))?;
    let hash = file.hash;
    Ok(Upload {
        spool: file.spool,
        len: file.len,
        family: file.family,
        meta: UploadMeta { hash, name, alt },
    })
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

pub(super) struct Decoded {
    original: Vec<u8>,
    width: u32,
    height: u32,
    variants: Vec<(u32, u32, Vec<u8>)>,
    /// WebP sidecar for the original (`None` width) and each variant width.
    webp: Vec<(Option<u32>, Vec<u8>)>,
}

impl Decoded {
    pub(super) fn into_webp(self) -> Vec<(Option<u32>, Vec<u8>)> {
        self.webp
    }
}

/// CPU-heavy part: runs on the blocking pool behind the semaphore.
pub(super) fn transform(
    kind: Kind,
    data: Vec<u8>,
    limits: &super::Limits,
) -> Result<Decoded, MediaError> {
    if kind == Kind::Svg {
        let s = svg::sanitize(&data)?;
        return Ok(Decoded {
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
    Ok(Decoded {
        width: original.width,
        height: original.height,
        original: original.bytes,
        variants: out_variants,
        webp,
    })
}

/// Where the bytes of a new file are.
enum Source {
    Bytes(Vec<u8>),
    /// Our own copy, gone after use.
    Spool(Spool),
    /// Somebody else's file, left where it is.
    File(PathBuf),
}

impl Source {
    fn read(self) -> std::io::Result<Vec<u8>> {
        match self {
            Source::Bytes(bytes) => Ok(bytes),
            Source::Spool(spool) => std::fs::read(spool.path()),
            Source::File(path) => std::fs::read(path),
        }
    }
}

/// A checked file, ready to be written into the library.
pub(super) struct Stored {
    facts: Facts,
    bytes: i64,
    content: Content,
}

enum Content {
    Image(Decoded),
    /// Taken over as it is.
    File(Source),
}

impl Stored {
    #[cfg(test)]
    pub(super) fn image(kind: Kind, decoded: Decoded) -> Self {
        Self::of_image(kind, decoded)
    }

    fn of_image(kind: Kind, decoded: Decoded) -> Self {
        Self {
            facts: Facts {
                width: decoded.width,
                height: decoded.height,
                ..kind.into()
            },
            bytes: i64::try_from(decoded.original.len()).unwrap_or(i64::MAX),
            content: Content::Image(decoded),
        }
    }

    pub(super) fn kind(&self) -> Kind {
        self.facts.kind
    }

    /// Of all files that are written for it.
    fn size(&self) -> u64 {
        match &self.content {
            Content::Image(image) => {
                let sizes = image.variants.iter().map(|v| v.2.len());
                let webp = image.webp.iter().map(|w| w.1.len());
                (image.original.len() + sizes.chain(webp).sum::<usize>()) as u64
            }
            Content::File(_) => self.bytes.unsigned_abs(),
        }
    }

    fn widths(&self) -> Vec<u32> {
        match &self.content {
            Content::Image(image) => image.variants.iter().map(|v| v.0).collect(),
            Content::File(_) => Vec::new(),
        }
    }

    fn files(&self) -> Files {
        Files {
            kind: self.kind(),
            widths: self.widths(),
            size: self.size(),
        }
    }

    fn row<'a>(&self, up: &'a UploadMeta, user: &'a str, variants: &'a [Variant]) -> NewMedia<'a> {
        let kind = self.kind();
        NewMedia {
            id: &up.hash,
            kind: kind.group().as_str(),
            mime: kind.mime(),
            ext: kind.ext(),
            bytes: self.bytes,
            width: i64::from(self.facts.width),
            height: i64::from(self.facts.height),
            duration_ms: self.facts.duration_ms.and_then(|ms| i64::try_from(ms).ok()),
            original_name: &up.name,
            alt: &up.alt,
            uploaded_by: Some(user),
            variants,
        }
    }
}

fn read_failed(e: &std::io::Error) -> MediaError {
    tracing::error!(error = %e, "upload spool read failed");
    MediaError::Internal
}

/// Check and decode a new file. `slot` is held until the work really ends, even
/// when the request is cancelled.
async fn prepare(
    media: &super::Media,
    source: Source,
    family: Family,
    len: u64,
    name: &str,
    slot: Option<OwnedSemaphorePermit>,
) -> Result<Stored, MediaError> {
    let internal = |_| MediaError::Internal;
    let Family::Image(kind) = family else {
        let name = name.to_owned();
        return tokio::task::spawn_blocking(move || {
            let _slot = slot;
            let failed = |e| read_failed(&e);
            let facts = match &source {
                Source::Bytes(bytes) => {
                    inspect::inspect(std::io::Cursor::new(bytes), len, family, &name)?
                }
                Source::Spool(Spool(path)) | Source::File(path) => {
                    let file = std::fs::File::open(path).map_err(failed)?;
                    inspect::inspect(file, len, family, &name)?
                }
            };
            Ok(Stored {
                facts,
                bytes: i64::try_from(len).unwrap_or(i64::MAX),
                content: Content::File(source),
            })
        })
        .await
        .map_err(|_| MediaError::Internal)?;
    };
    let permit = media.cpu.clone().acquire_owned().await.map_err(internal)?;
    let limits = media.limits;
    // The file is read into memory only here, at most `cpu` jobs at a time.
    // Both jobs own their permits: if this request is cancelled (client gone,
    // timeout) they keep holding the caps until the decode really ends.
    let held = (permit, slot);
    let (data, cost, held) = tokio::task::spawn_blocking(move || {
        let data = source.read().map_err(|e| read_failed(&e))?;
        // Header only: how much memory would decoding this take?
        let cost = if kind == Kind::Svg {
            0
        } else {
            super::decode_cost(raster::pixels(kind, &data, &limits)?, data.len() as u64)
        };
        Ok::<_, MediaError>((data, cost, held))
    })
    .await
    .map_err(|_| MediaError::Internal)??;
    let share = media.share(cost).ok_or(MediaError::TooMuchMemory)?;
    let mem = if share == 0 {
        None
    } else {
        let memory = media.memory.clone();
        Some(memory.acquire_many_owned(share).await.map_err(internal)?)
    };
    #[cfg(test)]
    let gate = media.gate.clone();
    tokio::task::spawn_blocking(move || {
        let _held = (held, mem); // freed when the job ends, not the request
        #[cfg(test)]
        gate.enter();
        transform(kind, data, &limits).map(|image| Stored::of_image(kind, image))
    })
    .await
    .map_err(|_| MediaError::Internal)?
}

fn media_io(e: std::io::Error) -> MediaError {
    tracing::error!(error = %e, "media write failed");
    MediaError::Internal
}

/// Write the files of a hash that has no row. If that fails, nothing of them
/// stays. Otherwise the mark does until the row is stored: see [`marks`].
async fn write_files(
    media: &super::Media,
    hash: &str,
    stored: &Stored,
) -> Result<Vec<Variant>, MediaError> {
    // A stop can have left some of them.
    let there = store::size_of(&media.dir, hash, stored.kind(), &stored.widths()).await;
    media.space.take(stored.size(), there).await?;
    let written = async {
        marks::set(&media.spool_dir, hash).await.map_err(media_io)?;
        write_each(media, hash, stored).await
    };
    let written = written.await;
    if written.is_err() {
        take_back(media, hash, &stored.files()).await;
    }
    written
}

/// What was written for one hash, without the bytes.
struct Files {
    kind: Kind,
    widths: Vec<u32>,
    size: u64,
}

/// Remove files that were counted and have no row.
async fn take_back(media: &super::Media, hash: &str, files: &Files) {
    store::remove_all(&media.dir, hash, files.kind, &files.widths).await;
    media.space.give_back(files.size).await;
    marks::clear(&media.spool_dir, hash).await;
}

/// Remove whatever is there of a hash without a row. Returns how much it was.
pub(super) async fn remove_unknown(media: &super::Media, hash: &str) -> u64 {
    let freed = store::remove_any(&media.dir, hash).await;
    media.space.give_back(freed).await;
    freed
}

/// Write the variants, then the original. The original's presence implies the rest.
async fn write_each(
    media: &super::Media,
    hash: &str,
    stored: &Stored,
) -> Result<Vec<Variant>, MediaError> {
    let kind = stored.kind();
    let name = |width, kind| FileName {
        hash: hash.to_owned(),
        width,
        kind,
    };
    let image = match &stored.content {
        Content::Image(image) => image,
        Content::File(source) => {
            let to = name(None, kind);
            let done = match source {
                Source::Bytes(bytes) => store::write_atomic(&media.dir, &to, bytes).await,
                Source::Spool(Spool(path)) | Source::File(path) => {
                    store::link_atomic(&media.dir, &to, path).await
                }
            };
            return done.map(|()| Vec::new()).map_err(media_io);
        }
    };
    for (w, _, bytes) in &image.variants {
        store::write_atomic(&media.dir, &name(Some(*w), kind), bytes)
            .await
            .map_err(media_io)?;
    }
    for (width, bytes) in &image.webp {
        store::write_atomic(&media.dir, &name(*width, Kind::Webp), bytes)
            .await
            .map_err(media_io)?;
    }
    store::write_atomic(&media.dir, &name(None, kind), &image.original)
        .await
        .map_err(media_io)?;
    Ok(image
        .variants
        .iter()
        .map(|(w, h, b)| Variant {
            width: i64::from(*w),
            height: i64::from(*h),
            bytes: i64::try_from(b.len()).unwrap_or(i64::MAX),
        })
        .collect())
}

/// Write the files, then the row. If there is no row in the end, the files are
/// removed.
async fn persist(
    state: &AppState,
    up: &UploadMeta,
    stored: &Stored,
    user: &SessionUser,
) -> Result<(Row, bool), ApiError> {
    // Somebody else has sent it while this one was looked through.
    if let Some(row) = gesso_db::media::get(&state.pool, &up.hash).await? {
        return Ok((row, false));
    }
    let variants = write_files(&state.media, &up.hash, stored).await?;
    let row = stored.row(up, &user.user_id, &variants);
    let noted = async {
        // A film can take an hour to arrive, and a while to look through.
        let mut tx = Asked::By(user).begin(&state.pool).await?;
        state.switch.still_open()?;
        let created = gesso_db::media::insert_in(&mut tx, &row).await?;
        let row = gesso_db::media::get_in(&mut tx, row.id).await?;
        tx.commit().await.map_err(gesso_db::DbError::from)?;
        Ok((row.ok_or_else(ApiError::internal)?, created))
    };
    let noted = noted.await;
    let has_row = match &noted {
        Ok(_) => Ok(true),
        Err(_) => (gesso_db::media::get(&state.pool, &up.hash).await).map(|row| row.is_some()),
    };
    match has_row {
        Ok(true) => marks::clear(&state.media.spool_dir, &up.hash).await,
        Ok(false) => take_back(&state.media, &up.hash, &stored.files()).await,
        // We cannot tell, so the files and their mark stay: a leftover file is
        // harmless until the next start, a row without files is a broken image.
        Err(_) => {}
    }
    noted
}

/// Write the files and the row for one upload, holding the lock of its hash.
/// The lock makes the "is there a row?" check and the removal of files atomic
/// with respect to another upload or a delete of the same bytes, so neither can
/// lose its files.
pub(super) async fn commit_upload(
    state: AppState,
    up: UploadMeta,
    stored: Stored,
    user: SessionUser,
    ip: IpAddr,
) -> Result<(Row, bool), ApiError> {
    let media = &state.media;
    let _lock = media
        .locks
        .lock_timeout(&up.hash, super::HASH_LOCK_WAIT)
        .await
        .map_err(|_| ApiError::busy())?;
    let (row, created) = persist(&state, &up, &stored, &user).await?;
    // Row and audit entry go together, even if the client is gone.
    if created {
        let detail = format!(
            "{} {}B {} variants",
            row.mime,
            row.bytes,
            row.variants.len()
        );
        audit(&state, "media.upload", &user.user_id, &row.id, ip, &detail).await;
    }
    Ok((row, created))
}

async fn upload(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    headers: HeaderMap,
    multipart: Result<Multipart, MultipartRejection>,
) -> Res<Response> {
    if state.config.playground {
        return Err(ApiError::forbidden(crate::demo::NO_UPLOADS).into());
    }
    let media = &state.media;
    let limits = media.limits;
    let slot = admit(&state, &headers).await?;
    let multipart = multipart.map_err(|_| ApiError::bad_request("expected a multipart upload"))?;
    let up = read_upload(multipart, &limits, &media.spool_dir).await?;

    // Same bytes as before: nothing to decode, and the answer is idempotent.
    if let Some(existing) = gesso_db::media::get(&state.pool, &up.meta.hash).await? {
        return Ok((StatusCode::OK, Json(Item::from(&existing))).into_response());
    }
    let mut meta = up.meta;
    let source = Source::Spool(up.spool);
    let stored = prepare(media, source, up.family, up.len, &meta.name, Some(slot)).await;
    let stored = stored.map_err(|e| limits.refuse(e))?;
    meta.name = shown_name(&meta.name, stored.kind());

    // Writing files and the row, and cleaning up after a failure, run as one
    // task that a dropped request cannot cancel half way.
    let task = tokio::spawn(gesso_db::audit::carried(async move {
        let done = commit_upload(state.clone(), meta, stored, user, ip).await?;
        if done.1 {
            look_later(&state, done.0.id.clone());
        }
        Ok::<_, ApiError>(done)
    }));
    let (row, created) = task.await.map_err(|_| ApiError::internal())??;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(Item::from(&row))).into_response())
}

/// How long the first of several files waits for the others before a look. The editor
/// sends a folder one file after the other.
const GATHER: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 500 });

/// Files that came into the library and that nobody has looked for on live pages.
#[derive(Default)]
pub(crate) struct Arrived {
    ids: std::sync::Mutex<Vec<String>>,
    /// Held during a look and the publish that follows from it. Whoever waits for
    /// it mostly finds nothing left to do.
    pub(crate) turn: tokio::sync::Mutex<()>,
}

impl Arrived {
    fn ids(&self) -> std::sync::MutexGuard<'_, Vec<String>> {
        self.ids.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Wait until every file was looked for, and is on the pages that wait for it.
    #[cfg(test)]
    pub(crate) async fn settled(&self) {
        loop {
            let turn = self.turn.lock().await;
            if self.ids().is_empty() {
                return;
            }
            drop(turn);
            tokio::task::yield_now().await;
        }
    }
}

/// See whether live pages wait for this file ([`is_awaited`]), and publish them if
/// so, while nobody waits for the answer. Its row has to be stored. A look reads
/// every text that is online, so files that arrive during one share the next.
///
/// This is noted nowhere: a server that stops before it compares the whole site
/// with the library when it starts again.
pub(crate) fn look_later(state: &AppState, id: String) {
    state.media.arrived.ids().push(id);
    let state = state.clone();
    tokio::spawn(async move {
        let arrived = &state.media.arrived;
        // Also during the publish: what arrives meanwhile shares the next one too.
        let _turn = arrived.turn.lock().await;
        if arrived.ids().is_empty() {
            return;
        }
        tokio::select! {
            () = tokio::time::sleep(GATHER) => {}
            () = state.leaving.going() => return,
        }
        let new = std::mem::take(&mut *arrived.ids());
        let new: Vec<&str> = new.iter().map(String::as_str).collect();
        if is_awaited(&state, &new).await {
            crate::publish::owe(&state).pay().await;
        }
    });
}

/// Whether live pages show one of these new files. One that was deleted while
/// they used it comes back under the same name when it is uploaded again, and
/// they need it in the published folder.
pub(crate) async fn is_awaited(state: &AppState, new: &[&str]) -> bool {
    let live = async {
        let mut conn = state.pool.acquire().await?;
        gesso_db::usage::is_live(&mut conn, new).await
    };
    // The upload itself is done, and the next publish makes up for this.
    live.await.unwrap_or_else(|e| {
        tracing::warn!(error = %e, "could not check where an uploaded file is used");
        false
    })
}

/// A visitor downloads a file under this name, so it has to end in what the
/// file is. Images keep the name they came with.
fn shown_name(name: &str, kind: Kind) -> String {
    if kind.group() == Group::Image {
        name.to_owned()
    } else {
        kind.file_name(name)
    }
}

/// A file written for an import, with the per-hash lock still held when this
/// call created it. The row is inserted in the import transaction so a
/// concurrent same-hash upload cannot observe a row that import later rolls back.
pub(crate) struct Ingested<'a> {
    pub row: Row,
    commit: Option<IngestCommit<'a>>,
}

struct IngestCommit<'a> {
    _lock: super::HashGuard<'a>,
    media: &'a super::Media,
    files: Files,
}

impl Ingested<'_> {
    /// Its row is stored.
    pub(crate) async fn settled(self) {
        if let Some(commit) = &self.commit {
            marks::clear(&commit.media.spool_dir, &self.row.id).await;
        }
    }

    /// `None` when the library had the file already.
    pub(crate) fn new_row(&self) -> Option<NewMedia<'_>> {
        let row = &self.row;
        self.commit.as_ref().map(|_| NewMedia {
            id: &row.id,
            kind: &row.kind,
            mime: &row.mime,
            ext: &row.ext,
            bytes: row.bytes,
            width: row.width,
            height: row.height,
            duration_ms: row.duration_ms,
            original_name: &row.original_name,
            alt: &row.alt,
            uploaded_by: row.uploaded_by.as_deref(),
            variants: &row.variants,
        })
    }
}

/// Validate, re-encode and store bytes using the same pipeline as an HTTP
/// upload. Files are written under the hash lock; the database row is left to
/// the caller's transaction.
pub(crate) async fn ingest_bytes<'a>(
    state: &'a AppState,
    bytes: &[u8],
    name: &str,
    alt: &str,
    user_id: &str,
) -> Result<Ingested<'a>, MediaError> {
    let head = &bytes[..bytes.len().min(SNIFF_LEN)];
    let found = check_head(&state.media.limits, head, bytes.len() as u64)?;
    let hash = content_hash(bytes);
    let len = bytes.len() as u64;
    let source = Source::Bytes(bytes.to_vec());
    ingest(state, source, found, (hash, len), (name, alt), user_id).await
}

/// Like [`ingest_bytes`], for a file on this machine. It is not moved, so a run
/// that is cut off can start over with it.
pub(crate) async fn ingest_file<'a>(
    state: &'a AppState,
    path: &Path,
    name: &str,
    alt: &str,
    user_id: &str,
) -> Result<Ingested<'a>, MediaError> {
    let (family, hash, len) = look_through(state.media.limits, path).await?;
    let source = Source::File(path.to_owned());
    ingest(state, source, family, (hash, len), (name, alt), user_id).await
}

/// Like [`ingest_file`], for a file that another site has under `id`. A picture
/// was written anew there, so its bytes do not lead to its id any more. `sum` is
/// what they have to be.
pub(crate) async fn ingest_known<'a>(
    state: &'a AppState,
    path: &Path,
    (id, sum): (&str, &str),
    (name, alt): (&str, &str),
) -> Result<Ingested<'a>, MediaError> {
    let (family, hash, len) = look_through(state.media.limits, path).await?;
    if hash != sum || !super::store::is_hash(id) {
        return Err(MediaError::Invalid("the file did not arrive whole"));
    }
    let source = Source::File(path.to_owned());
    let found = ingest(state, source, family, (id.to_owned(), len), (name, alt), "").await;
    found.map(|mut done| {
        done.row.uploaded_by = done.row.uploaded_by.filter(|by| !by.is_empty());
        done
    })
}

/// What a file is, its SHA-256 and its length.
async fn look_through(
    limits: super::Limits,
    path: &Path,
) -> Result<(Family, String, u64), MediaError> {
    let from = path.to_owned();
    tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let failed = |e: std::io::Error| read_failed(&e);
        let mut file = std::fs::File::open(from).map_err(failed)?;
        let len = file.metadata().map_err(failed)?.len();
        let mut buf = vec![0u8; 64 * 1024];
        let mut hasher = Sha256::new();
        let mut head = Vec::new();
        loop {
            let n = file.read(&mut buf).map_err(failed)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            if head.len() < SNIFF_LEN {
                let more = (SNIFF_LEN - head.len()).min(n);
                head.extend_from_slice(&buf[..more]);
            }
        }
        let family = check_head(&limits, &head, len)?;
        Ok::<_, MediaError>((family, hex(&hasher.finalize()), len))
    })
    .await
    .map_err(|_| MediaError::Internal)?
}

fn check_head(limits: &super::Limits, head: &[u8], len: u64) -> Result<Family, MediaError> {
    if len == 0 {
        return Err(MediaError::Invalid("the file is empty"));
    }
    let family = family(head).ok_or(MediaError::Unsupported)?;
    if len > limits.of(family.group()) as u64 {
        return Err(MediaError::TooLarge);
    }
    Ok(family)
}

async fn ingest<'a>(
    state: &'a AppState,
    source: Source,
    family: Family,
    (hash, len): (String, u64),
    (name, alt): (&str, &str),
    user_id: &str,
) -> Result<Ingested<'a>, MediaError> {
    let media = &state.media;
    let lock = media
        .locks
        .lock_timeout(&hash, super::HASH_LOCK_WAIT)
        .await
        .map_err(|_| MediaError::Busy)?;
    let existing = gesso_db::media::get(&state.pool, &hash).await;
    if let Some(row) = existing.map_err(|e| {
        tracing::error!(error = %e, "media lookup failed");
        match e {
            gesso_db::DbError::Busy => MediaError::Busy,
            _ => MediaError::Internal,
        }
    })? {
        return Ok(Ingested { row, commit: None });
    }
    let name = clean_name(name);
    let stored = prepare(media, source, family, len, &name, None).await?;
    let kind = stored.kind();
    let up = UploadMeta {
        name: shown_name(&name, kind),
        alt: clean_alt(alt).map_err(|_| MediaError::Invalid(super::ALT_TOO_LONG))?,
        hash,
    };
    let variants = write_files(media, &up.hash, &stored).await?;
    let new = stored.row(&up, user_id, &variants);
    let row = Row {
        id: new.id.to_owned(),
        kind: new.kind.to_owned(),
        mime: new.mime.to_owned(),
        ext: new.ext.to_owned(),
        bytes: new.bytes,
        width: new.width,
        height: new.height,
        duration_ms: new.duration_ms,
        original_name: new.original_name.to_owned(),
        alt: new.alt.to_owned(),
        uploaded_by: Some(user_id.to_owned()),
        created_at: 0,
        variants: variants.clone(),
        captions: Vec::new(),
    };
    Ok(Ingested {
        commit: Some(IngestCommit {
            _lock: lock,
            media,
            files: stored.files(),
        }),
        row,
    })
}

/// The transaction with the rows of these files is over.
pub(crate) async fn end_ingested(state: &AppState, files: Vec<Ingested<'_>>, stored: bool) {
    if !stored {
        return rollback_ingested(state, files).await;
    }
    for file in files {
        file.settled().await;
    }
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
        match gesso_db::media::get(&state.pool, &id).await {
            Ok(Some(_)) => {}
            Ok(None) => {
                take_back(&state.media, &id, &commit.files).await;
            }
            Err(e) => tracing::error!(error = %e, id, "import media cleanup lookup failed"),
        }
        drop(commit);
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
    let done = async {
        gesso_db::audit::record(
            &mut *gesso_db::turn(&state.pool).await?,
            event,
            Some(actor),
            Some(subject),
            Some(&ip),
            Some(detail),
        )
        .await
    };
    if let Err(e) = done.await {
        tracing::error!(error = %e, "audit write failed");
    }
}
