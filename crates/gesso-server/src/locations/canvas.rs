//! What the blocks about a location show while somebody designs a page: the
//! location that the layout is shown with, or a few of them.

use super::{text, title_of};
use crate::http::ApiError;
use gesso_core::content::address::url_path;
use gesso_core::places::Spot;
use gesso_db::locations::{self, Entry, ListKind};
use gesso_db::{collections, DbError};
use gesso_render::addon::Given;
use gesso_render::local::{self, Priced};
use gesso_render::{CollectionItem, FieldValue, RenderNode};
use sqlx::SqliteConnection;

/// More tell nothing about a design.
const SHOWN: i64 = 12;
/// So many services are looked at to find those of one location.
const LOOKED_AT: i64 = 200;

/// Fill the `blocks` that are about locations. `item` is the entry of the
/// layout, which may be something else.
pub(crate) async fn fill_in(
    conn: &mut SqliteConnection,
    (site, lang): (&str, &str),
    item: Option<&CollectionItem>,
    blocks: &mut [&mut RenderNode],
) -> Result<(), ApiError> {
    let mut asked: Vec<&mut Given> = blocks
        .iter_mut()
        .filter_map(|node| local::shown_in(node))
        .collect();
    if asked.is_empty() || !locations::on_in(conn, site).await? {
        return Ok(());
    }
    let Some(setup) = locations::setup_in(conn, site).await? else {
        return Ok(());
    };
    let desk = collections::get_in(conn, &setup.collection).await?;
    let desk = desk.ok_or(DbError::NotFound)?;
    let own = match item {
        Some(item) => gesso_db::items::get_in(conn, &item.id).await?,
        None => None,
    };
    let own = own.filter(|own| own.collection_id == setup.collection);
    let place = |entry: &Entry| CollectionItem {
        id: entry.id.clone(),
        title: title_of(&desk, entry),
        data: (entry.data.iter())
            .filter_map(|(key, value)| Some((key.clone(), value.as_str()?)))
            .map(|(key, value)| (key, FieldValue::Text(value.to_owned())))
            .collect(),
        // Names lead somewhere, as on the page that visitors get.
        url: desk.path_of(&entry.slug).map(|path| url_path(&path)),
        ..CollectionItem::default()
    };
    let zone = gesso_db::sites::zone_in(conn, site).await?;
    let now = zone.local_ms(gesso_db::now_ms());
    let today = now.get(..10).unwrap_or_default();
    let mut priced = Vec::new();
    if let Some(own) = asked
        .iter()
        .any(|given| given.block == local::PRICES)
        .then_some(own.as_ref())
        .flatten()
    {
        let spot = Spot::of(&own.id, &own.data);
        for list in setup.lists.iter().filter(|l| l.kind == ListKind::Services) {
            let Some(of) = collections::get_in(conn, &list.collection).await? else {
                continue;
            };
            let mut entries = locations::first_in(conn, &list.collection, LOOKED_AT).await?;
            entries.retain(|entry| setup.offers(&spot, &entry.id, today));
            entries.sort_by_cached_key(|entry| title_of(&of, entry));
            priced.extend(entries.iter().take(12).map(|entry| Priced {
                name: title_of(&of, entry),
                page: of.path_of(&entry.slug).map(|path| url_path(&path)),
                about: text(&entry.data, "summary").to_owned(),
                price: text(&entry.data, "price").to_owned(),
            }));
        }
    }
    let places: Vec<CollectionItem> = match asked.iter().any(|g| g.block == local::FINDER) {
        true => {
            let few = locations::first_in(conn, &setup.collection, SHOWN).await?;
            few.iter().map(place).collect()
        }
        false => Vec::new(),
    };
    for given in &mut asked {
        let shown = match (given.block == local::FINDER, item.filter(|_| own.is_some())) {
            (true, _) => Some(local::finder(
                &places.iter().collect::<Vec<_>>(),
                None,
                lang,
            )),
            (false, Some(item)) => {
                let priced = || priced.clone();
                local::given(&given.block, item, &priced, lang, today)
            }
            (false, None) => None,
        };
        if let Some(shown) = shown {
            given.fields = shown.fields;
            given.images = shown.images;
        }
    }
    Ok(())
}
