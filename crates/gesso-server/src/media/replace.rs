//! Bulk replacement of a file in the drafts of pages and items.

use super::{sniff::Kind, store, HASH_LOCK_WAIT};
use crate::auth::AuthUser;
use crate::http::{ApiError, AppState, ClientIp};
use axum::extract::{Path, State};
use axum::{Extension, Json};
use gesso_core::content::{Node, Target};
use gesso_db::rights::{Because, Right};
use gesso_db::sessions::Asked;
use gesso_db::versions::{self, BEFORE_BULK};
use gesso_db::{audit, items, media, pages, revisions::Author, usage, DbError};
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
        return Err(ApiError::bad_request("choose a different file"));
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
    if source.kind != replacement.kind {
        return Err(ApiError::unprocessable(
            "a file can only be replaced by one of the same kind",
        ));
    }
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

    let mut tx = Asked::By(&user).begin(&state.pool).await?;
    state.switch.still_open()?;
    super::handlers::check_theirs_in(&mut tx, &user, &source).await?;
    let used = usage::find(&mut tx, usage::Target::Media(&id)).await?;
    let mut candidates: Vec<String> = used
        .pages()
        .filter(|page| page.draft && !page.trashed)
        .map(|page| page.id.clone())
        .collect();
    candidates.sort_unstable();

    let by = Some(user.user_id.as_str());
    let mut page_ids = Vec::new();
    let mut references_updated = 0;
    for page_id in candidates {
        // The other uses can wait for a moment: nobody can delete the file.
        tx = tx.pass(&state.pool).await?;
        let mut page = pages::get_in(&mut tx, &page_id)
            .await?
            .ok_or(ApiError::not_found())?;
        let swap = Swap {
            from: &id,
            to: &replacement_id,
            urls: &urls,
        };
        let count = swap.node(&mut page.tree) + swap.values(page.seo.values_mut());
        if count > 0 {
            let target = Target::page(&page_id);
            versions::safety_in(&mut tx, &page.site_id, &target, by, BEFORE_BULK).await?;
            let right = Right::Allowed(Because::NoLook);
            pages::update_by(&mut tx, &page, &Author::user(&user.user_id), right).await?;
            page_ids.push(page_id);
            references_updated += count;
        }
    }
    let mut item_ids = Vec::new();
    for place in used.places.iter().filter(|place| place.kind == "item") {
        tx = tx.pass(&state.pool).await?;
        let Some(mut item) = items::get_in(&mut tx, &place.id).await? else {
            continue;
        };
        let swap = Swap {
            from: &id,
            to: &replacement_id,
            urls: &urls,
        };
        let count = swap.values(item.data.values_mut()) + swap.values(item.seo.values_mut());
        if count > 0 {
            let site = crate::content::live::site_of(&mut tx, &item.collection_id).await?;
            let target = Target::item(&item.id);
            versions::safety_in(&mut tx, &site, &target, by, BEFORE_BULK).await?;
            items::update_by(&mut tx, &item, &Author::user(&user.user_id)).await?;
            item_ids.push(item.id);
            references_updated += count;
        }
    }
    let mut places = audit::counted(page_ids.len(), "page");
    if !item_ids.is_empty() {
        places = format!("{places} and {}", audit::counted(item_ids.len(), "item"));
    }
    audit::record(
        &mut *tx,
        "media.replace",
        Some(&user.user_id),
        Some(&id),
        Some(&ip.to_string()),
        Some(&format!("by \"{}\" on {places}", replacement.original_name)),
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

/// One file taking the place of another in stored documents.
struct Swap<'a> {
    from: &'a str,
    to: &'a str,
    /// Every address of the old file with the one that fits best.
    urls: &'a Urls,
}

impl Swap<'_> {
    fn node(&self, node: &mut Node) -> usize {
        let text = node.text.as_mut().map_or(0, |text| self.text(text));
        let children = node.children.iter_mut().map(|child| self.node(child));
        text + children.sum::<usize>() + self.values(node.style.values_mut())
    }

    /// Fields hold the id of a file, alone, in a list or in the rows of a
    /// repeater. Links, images and formatted text hold its address.
    fn values<'v>(&self, values: impl Iterator<Item = &'v mut Value>) -> usize {
        let one = |value: &mut Value| match value {
            Value::String(text) => self.text(text),
            Value::Array(list) => self.values(list.iter_mut()),
            Value::Object(row) => self.values(row.values_mut()),
            _ => 0,
        };
        values.map(one).sum()
    }

    fn text(&self, text: &mut String) -> usize {
        if text == self.from {
            self.to.clone_into(text);
            return 1;
        }
        // A hash is not found by chance, and no address contains another.
        if !text.contains(self.from) {
            return 0;
        }
        let mut count = 0;
        for (old, new) in self.urls {
            count += text.matches(old.as_str()).count();
            *text = text.replace(old.as_str(), new);
        }
        count
    }
}
