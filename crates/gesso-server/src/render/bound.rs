//! `/api/editor/pages/{id}/bound`: what the nodes of a page show from the items
//! of its collections, by node id. For an item template it is shown for one
//! real item, which may be a draft.
//!
//! The canvas draws a node itself and takes only its text, address or image
//! from here, so that it shows what the published page will.

use super::canvas::as_published;
use super::MediaSource;
use crate::http::wire::{Res, Wire, WireBody};
use crate::http::{ApiError, AppState};
use crate::publish::media::MediaFiles;
use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use gesso_core::content::{
    address, validate_id, validate_media_id, Collection, FieldType, Item, Schema, Shape,
};
use gesso_db::published::{self, PublishedItem};
use gesso_db::{bindings, items, DbError};
use gesso_render::{
    sanitize_rich_text, At, Bound, CollectionItem, Current, FileAsset, ImageAsset, Resolver, View,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn router() -> Router<AppState> {
    Router::new().route("/pages/{id}/bound", get(stored).post(unsaved))
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ask {
    /// The item a template shows. Without it, the first one of a list.
    #[serde(default)]
    item: Option<String>,
    /// Page of the list that is spread over pages.
    #[serde(default)]
    page: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Unsaved {
    /// The tree on the canvas, in the shape `GET /pages/{id}` gives it.
    tree: Value,
    #[serde(default)]
    item: Option<String>,
    #[serde(default)]
    page: Option<u32>,
}

impl WireBody for Unsaved {
    // A page tree and room for the names around it.
    const MAX_BYTES: usize = 2 * gesso_core::content::MAX_PAGE_BYTES;

    fn validate(&self) -> Res<()> {
        Ok(())
    }
}

#[derive(Serialize)]
struct Shown {
    /// What a template is shown for. `null` on other pages, and while the
    /// collection has no items.
    item: Option<Sample>,
    /// Node id → what it shows. Nodes without a binding are not here, and
    /// neither are nodes of a template without an item.
    nodes: BTreeMap<String, View>,
    /// Node id → why its binding does not work, for example because the field
    /// was deleted.
    problems: BTreeMap<String, String>,
}

#[derive(Serialize)]
struct Sample {
    id: String,
    title: String,
    slug: String,
    /// Its address once it is published, `null` for a collection without pages.
    path: Option<String>,
    /// Visitors can see it now.
    live: bool,
}

async fn stored(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(ask): Query<Ask>,
) -> Res<Json<Shown>> {
    show(&state, &id, None, ask).await
}

async fn unsaved(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Wire(body): Wire<Unsaved>,
) -> Res<Json<Shown>> {
    let Unsaved { tree, item, page } = body;
    show(&state, &id, Some(tree), Ask { item, page }).await
}

async fn show(state: &AppState, id: &str, tree: Option<Value>, ask: Ask) -> Res<Json<Shown>> {
    validate_id(id).map_err(|_| ApiError::bad_request("invalid id"))?;
    let page = gesso_db::pages::get(&state.pool, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let tree = match tree {
        Some(tree) => tree,
        None => super::tree_with_props(&as_published(&page)?),
    };
    let schema = published::site_schema(&state.pool, &page.site_id).await?;
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let template = bindings::template_of(&mut conn, id).await?;
    let template = schema
        .iter()
        .find(|s| Some(&s.collection.slug) == template.as_ref());
    let mut wanted = Vec::new();
    super::listed_collections(&tree, &mut wanted);
    let own = template.map(|s| s.collection.slug.as_str());
    let wanted = wanted.iter().map(String::as_str).chain(own);
    let reached = super::reached(&schema, wanted);

    let sample = match (template, ask.item.as_deref()) {
        (Some(shape), chosen) => sample(&mut conn, &shape.collection, chosen).await?,
        (None, Some(_)) => {
            return Err(ApiError::bad_request("This page does not lay out items.").into());
        }
        (None, None) => None,
    };
    let mut loaded = Vec::new();
    let mut files = Vec::new();
    let is_file = |ty| ty == FieldType::File;
    for shape in &schema {
        if reached.contains(shape.collection.slug.as_str()) {
            let items = published::all_items(&mut conn, &shape.collection.id).await?;
            super::media_field_values(&shape.fields, &items, is_file, &mut files);
            loaded.push((shape, items));
        }
    }
    if let Some((shape, (item, _))) = template.zip(sample.as_ref()) {
        let item = std::slice::from_ref(item);
        super::media_field_values(&shape.fields, item, is_file, &mut files);
    }
    let lang = gesso_db::sites::get_in(&mut conn, &page.site_id)
        .await?
        .map_or_else(String::new, |site| crate::publish::language(&site));
    drop(conn);
    let media = Later {
        files: MediaFiles::load(&state.pool, &state.media_dir, &[], &files).await?,
    };
    let collections: Vec<_> = loaded
        .iter()
        .map(|(shape, items)| super::collection(shape, items, &media))
        .collect();
    let resolver = Resolver::new(&collections, &lang);
    let current: Option<(&Shape, CollectionItem)> = template
        .zip(sample.as_ref())
        .map(|(shape, (item, _))| (shape, super::item(shape, item, &media)));
    let at = At {
        item: current.as_ref().map(|(shape, item)| Current {
            collection: &shape.collection.slug,
            item,
        }),
        page: ask.page.unwrap_or(1),
    };
    let root = super::node(&tree, &media, 0, &mut super::MAX_NODES.clone())
        .ok_or_else(|| ApiError::bad_request("invalid tree"))?;
    let mut nodes = resolver.view(&root, at);

    // Only now is it known which few images are on the page.
    let mut srcs = BTreeSet::new();
    each(&mut nodes, &mut |bound| {
        let text = bound.text_images.values();
        srcs.extend(bound.image.iter().chain(text).map(|i| i.src.clone()));
    });
    let ids: Vec<String> = srcs
        .iter()
        .filter_map(|s| later(s))
        .map(str::to_owned)
        .collect();
    let media = MediaFiles::load(&state.pool, &state.media_dir, &srcs, &ids).await?;
    each(&mut nodes, &mut |bound| finish(bound, &media));

    let problems = problems(&tree, &schema, own);
    let item = current
        .zip(sample)
        .map(|((shape, item), (_, live))| Sample {
            path: shape
                .collection
                .path_of(&item.slug)
                .map(|path| address::url_path(&path)),
            id: item.id,
            title: item.title,
            slug: item.slug,
            live,
        });
    Ok(Json(Shown {
        item,
        nodes,
        problems,
    }))
}

/// Node id → why its binding does not work. `own` is the collection whose items
/// the page lays out.
pub(crate) fn problems(
    tree: &Value,
    schema: &[Shape],
    own: Option<&str>,
) -> BTreeMap<String, String> {
    let schema = Schema {
        collections: schema.to_vec(),
    };
    let mut out = BTreeMap::new();
    super::walk(tree, 0, &mut |n| {
        let binding = super::list_binding(n).or_else(|| super::binding(n));
        let (Some(binding), Some(id)) = (binding, n.get("id").and_then(Value::as_str)) else {
            return;
        };
        let kind = n.get("kind").and_then(Value::as_str).unwrap_or_default();
        if let Err(why) = schema.check(kind, &binding, own) {
            out.insert(id.to_owned(), why);
        }
    });
    out
}

/// The draft of the item a template is shown for, and whether it is online.
pub(crate) async fn sample(
    conn: &mut sqlx::SqliteConnection,
    collection: &Collection,
    chosen: Option<&str>,
) -> Result<Option<(PublishedItem, bool)>, ApiError> {
    let id = match chosen {
        Some(id) => {
            validate_id(id).map_err(|_| ApiError::bad_request("invalid item"))?;
            id.to_owned()
        }
        None => match items::sample_in(conn, &collection.id).await? {
            Some(id) => id,
            None => return Ok(None),
        },
    };
    let item: Item = items::get_in(conn, &id)
        .await?
        .filter(|item| item.collection_id == collection.id)
        .ok_or_else(ApiError::not_found)?;
    let author = match &item.created_by {
        Some(user) => gesso_db::users::shown_name_in(conn, user).await?,
        None => None,
    };
    let live = item.live.is_some();
    let first = item
        .live
        .map_or(item.updated_at, |live| live.first_published_at);
    let draft = PublishedItem {
        id: item.id,
        slug: item.slug,
        data: item.data,
        seo: item.seo,
        updated_at: item.updated_at,
        published_at: first,
        position: item.position,
        author,
    };
    Ok(Some((draft, live)))
}

const LATER: &str = "/media/";

/// Stands for the media library until it is known which images are shown: a
/// collection can have thousands, and each costs several looks at the disk.
struct Later {
    files: MediaFiles,
}

impl MediaSource for Later {
    fn resolve(&self, src: &str) -> Option<ImageAsset> {
        let src = match validate_media_id(src) {
            Ok(()) => format!("{LATER}{src}"),
            Err(_) => src.to_owned(),
        };
        Some(ImageAsset::new(src, ""))
    }

    fn file(&self, id: &str) -> Option<FileAsset> {
        self.files.file(id)
    }
}

/// The media id in an address made by [`Later`].
fn later(src: &str) -> Option<&str> {
    src.strip_prefix(LATER)
        .filter(|id| validate_media_id(id).is_ok())
}

fn each(nodes: &mut BTreeMap<String, View>, work: &mut dyn FnMut(&mut Bound)) {
    for view in nodes.values_mut() {
        match view {
            View::Node(bound) => work(bound),
            View::List { rows, .. } => rows.iter_mut().for_each(|row| each(row, work)),
        }
    }
}

fn finish(bound: &mut Bound, media: &MediaFiles) {
    let find = |image: &ImageAsset| match later(&image.src) {
        Some(id) => media.resolve(id),
        None => Some(media.resolve(&image.src).unwrap_or_else(|| image.clone())),
    };
    if let Some(image) = &bound.image {
        let alt = Some(image.alt.clone()).filter(|alt| !alt.is_empty());
        let found = find(image).map(|found| ImageAsset {
            alt: alt.unwrap_or(found.alt),
            ..found
        });
        bound.hidden |= found.is_none();
        bound.image = found;
    }
    if let Some(href) = bound.href.as_deref().and_then(later) {
        bound.href = media.resolve(href).map(|image| image.src);
    }
    if bound.rich {
        if let Some(html) = &mut bound.text {
            *html = sanitize_rich_text(html);
        }
    }
    bound.text_images.clear();
}
