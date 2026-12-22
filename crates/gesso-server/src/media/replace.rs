//! Bulk replacement of images in the drafts of pages and items.

use super::{sniff::Kind, store, HASH_LOCK_WAIT};
use crate::auth::AuthUser;
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Path, State};
use axum::{Extension, Json};
use gesso_core::changes::{extras_from_seo, extras_into_seo, NodeExtras};
use gesso_core::content::Node;
use gesso_db::{items, media, pages, revisions::Author, DbError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Request {
    replacement_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Response {
    pages_updated: usize,
    items_updated: usize,
    references_updated: usize,
    page_ids: Vec<String>,
    item_ids: Vec<String>,
}

pub(super) async fn replace(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    Path(id): Path<String>,
    Json(request): Json<Request>,
) -> Result<Json<Response>, ApiError> {
    let replacement_id = request.replacement_id;
    if !store::is_hash(&id) || !store::is_hash(&replacement_id) {
        return Err(ApiError::bad_request("invalid media id"));
    }
    if replacement_id == id {
        return Err(ApiError::bad_request(
            "choose a different replacement image",
        ));
    }

    // Share the upload and delete locks. A consistent lock order also lets
    // simultaneous requests replace A with B and B with A safely.
    let mut ids = [id.as_str(), replacement_id.as_str()];
    ids.sort_unstable();
    let _first = state
        .media
        .locks
        .lock_timeout(ids[0], HASH_LOCK_WAIT)
        .await
        .map_err(|_| ApiError::busy())?;
    let _second = state
        .media
        .locks
        .lock_timeout(ids[1], HASH_LOCK_WAIT)
        .await
        .map_err(|_| ApiError::busy())?;

    let source = media::get(&state.pool, &id)
        .await?
        .ok_or(ApiError::not_found())?;
    let replacement = media::get(&state.pool, &replacement_id)
        .await?
        .ok_or(ApiError::not_found())?;
    let source_kind = Kind::from_ext(&source.ext).ok_or(ApiError::internal())?;
    let replacement_kind = Kind::from_ext(&replacement.ext).ok_or(ApiError::internal())?;
    let original = path(&replacement, replacement_kind, None);
    let mut urls = Urls::from([(path(&source, source_kind, None), original.clone())]);
    for variant in &source.variants {
        let width = u32::try_from(variant.width).map_err(|_| ApiError::internal())?;
        let target = if replacement
            .variants
            .iter()
            .any(|v| v.width == variant.width)
        {
            path(&replacement, replacement_kind, Some(width))
        } else {
            original.clone()
        };
        urls.insert(path(&source, source_kind, Some(width)), target);
    }

    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    let references =
        serde_json::to_string(&urls.keys().collect::<Vec<_>>()).map_err(DbError::from)?;
    let candidates: Vec<String> = sqlx::query_scalar(
        "WITH urls AS (SELECT value FROM json_each(?))
         SELECT id FROM pages
         WHERE EXISTS (SELECT 1 FROM json_tree(tree_json) WHERE atom IN urls)
            OR EXISTS (SELECT 1 FROM json_tree(seo_json, '$.import.nodes') WHERE atom IN urls)
         ORDER BY id",
    )
    .bind(references)
    .fetch_all(&mut *tx)
    .await
    .map_err(DbError::from)?;

    let mut page_ids = Vec::new();
    let mut references_updated = 0;
    for page_id in candidates {
        let mut page = pages::get_in(&mut tx, &page_id)
            .await?
            .ok_or(ApiError::not_found())?;
        let mut extras = extras_from_seo(&page.seo);
        let count = replace_images(&mut page.tree, &mut extras, &urls);
        if count > 0 {
            extras_into_seo(&mut page.seo, &extras);
            pages::update_by(&mut tx, &page, &Author::user(&user.user_id)).await?;
            page_ids.push(page_id);
            references_updated += count;
        }
    }
    let mut item_ids = Vec::new();
    for item_id in items::referencing_media(&mut *tx, &id).await? {
        let Some(mut item) = items::get_in(&mut tx, &item_id).await? else {
            continue;
        };
        let count = replace_ids(item.data.values_mut(), (&id, &replacement_id), &urls);
        if count > 0 {
            items::update_by(&mut tx, &item, &Author::user(&user.user_id)).await?;
            item_ids.push(item_id);
            references_updated += count;
        }
    }
    gesso_db::audit::record(
        &mut *tx,
        "media.replace",
        Some(&user.user_id),
        Some(&id),
        Some(&ip.to_string()),
        Some(&replacement_id),
    )
    .await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Json(Response {
        pages_updated: page_ids.len(),
        items_updated: item_ids.len(),
        references_updated,
        page_ids,
        item_ids,
    }))
}

fn path(row: &media::Media, kind: Kind, width: Option<u32>) -> String {
    format!("/media/{}", store::file_name(&row.id, width, kind))
}

type Urls = std::collections::HashMap<String, String>;

/// Fields hold the id of a file, alone, in a list or in the rows of a repeater.
/// Formatted text holds its path.
fn replace_ids<'a>(
    values: impl Iterator<Item = &'a mut Value>,
    (from, to): (&str, &str),
    urls: &Urls,
) -> usize {
    let one = |value: &mut Value| match value {
        Value::String(id) if id == from => {
            to.clone_into(id);
            1
        }
        Value::String(text) if text.contains(from) => {
            let mut count = 0;
            for (old, new) in urls {
                let old = format!("src=\"{old}\"");
                count += text.matches(&old).count();
                *text = text.replace(&old, &format!("src=\"{new}\""));
            }
            count
        }
        Value::Array(list) => replace_ids(list.iter_mut(), (from, to), urls),
        Value::Object(row) => replace_ids(row.values_mut(), (from, to), urls),
        _ => 0,
    };
    values.map(one).sum()
}

fn replace_images(node: &mut Node, extras: &mut NodeExtras, urls: &Urls) -> usize {
    let mut replaced = 0;
    if node.kind == "image" {
        let source = extras
            .get_mut(&node.id)
            .and_then(|props| props.get_mut("src"))
            .or_else(|| node.style.get_mut("src"));
        if let Some(source) = source {
            if let Some(target) = source.as_str().and_then(|src| urls.get(src)) {
                *source = Value::String(target.clone());
                replaced += 1;
            }
        } else if let Some(target) = node.text.as_ref().and_then(|src| urls.get(src)) {
            node.text = Some(target.clone());
            replaced += 1;
        }
    }
    for child in &mut node.children {
        replaced += replace_images(child, extras, urls);
    }
    replaced
}
