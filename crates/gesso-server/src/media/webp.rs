//! WebP versions for photos that were uploaded before the server made them.
//! Runs in the background after a start, one image at a time, and remembers
//! how far it got.

use super::store::{self, FileName};
use super::{decode_cost, raster, sniff::Kind, upload};
use crate::http::AppState;

/// Give every listed image its WebP versions. Returns how many got one.
pub(crate) async fn catch_up(state: &AppState) -> usize {
    let mut improved = 0;
    loop {
        let id = match gesso_db::media::next_without_webp(&state.pool).await {
            Ok(Some(id)) => id,
            Ok(None) => return improved,
            Err(e) => {
                tracing::warn!(error = %e, "could not look for images without WebP");
                return improved;
            }
        };
        match convert(state, &id).await {
            Ok(made) => improved += usize::from(made),
            // A file that cannot be read stays as it is; never block the rest.
            Err(e) => tracing::warn!(media = %id, error = %e, "no WebP version made"),
        }
        if let Err(e) = gesso_db::media::webp_done(&state.pool, &id).await {
            tracing::warn!(error = %e, "could not record a WebP conversion");
            return improved;
        }
    }
}

type Error = Box<dyn std::error::Error + Send + Sync>;

async fn convert(state: &AppState, id: &str) -> Result<bool, Error> {
    let media = &state.media;
    let row = gesso_db::media::get(&state.pool, id).await?;
    let Some((row, kind)) = row.and_then(|r| Kind::from_ext(&r.ext).map(|k| (r, k))) else {
        return Ok(false);
    };
    let file = FileName {
        hash: row.id,
        width: None,
        kind,
    };
    let path = file.path(&media.dir);
    // The same two limits an upload waits for, so uploads are never starved.
    let cpu = media.cpu.clone().acquire_owned().await?;
    let limits = media.limits;
    let (data, cost, cpu) = tokio::task::spawn_blocking(move || {
        let data = std::fs::read(path)?;
        let pixels = raster::pixels(kind, &data, &limits).map_err(|e| format!("{e:?}"))?;
        let cost = decode_cost(pixels, data.len() as u64);
        Ok::<_, Error>((data, cost, cpu))
    })
    .await??;
    let share = media.share(cost).ok_or("too large to convert")?;
    let memory = media.memory.clone().acquire_many_owned(share).await?;
    let files = tokio::task::spawn_blocking(move || {
        let _held = (cpu, memory);
        upload::transform(kind, data, &limits).map(upload::Decoded::into_webp)
    })
    .await?
    .map_err(|e| format!("{e:?}"))?;

    let _lock = media
        .locks
        .lock_timeout(id, super::HASH_LOCK_WAIT)
        .await
        .map_err(|_| "the image is busy")?;
    if gesso_db::media::get(&state.pool, id).await?.is_none() {
        return Ok(false); // deleted meanwhile
    }
    for (width, bytes) in &files {
        let name = FileName {
            width: *width,
            kind: Kind::Webp,
            ..file.clone()
        };
        let write = store::write_atomic(&media.dir, &name, bytes);
        media.space.add(bytes.len() as u64, write).await?;
    }
    Ok(!files.is_empty())
}
