//! Locations of an import: the add-on that they need, what each has beside its
//! entry, and which of them offers what.

use super::*;
use crate::locations::{self as desk, Moved};
use gesso_core::local::PARTS;
use gesso_core::places::{How, Where};
use gesso_db::locations::{self, For, Offer};

/// Where the own sections of a location go.
pub(super) enum Room {
    /// The design of the import comes with it.
    Own,
    /// The site has a design. Locations may add something at this block.
    Theirs(Option<String>),
}

impl Run<'_> {
    fn places_at(&self) -> Option<usize> {
        let is_it = |e: &Entry| e.step == Step::Collection && e.collection == LOCATIONS;
        (self.bundle.places.is_some())
            .then(|| self.entries.iter().position(is_it))
            .flatten()
    }

    fn moved(&self, at: usize) -> Option<Moved> {
        serde_json::from_str(self.entries[at].memo.as_deref()?).ok()
    }

    /// Say that these are the locations of the site, and turn on the add-on.
    pub(super) async fn open_places(&mut self, tx: &mut Tx) -> Result<(), Stop> {
        let Some(at) = self.places_at().filter(|at| self.moved(*at).is_none()) else {
            return Ok(());
        };
        let Some((places, _)) = self.collections.get(LOCATIONS) else {
            return Ok(());
        };
        let places = places.clone();
        let services = self.collections.get(SERVICES).map(|(c, _)| c);
        let language = self.bundle.site.language.as_deref();
        let made = desk::move_in(tx, &places, services, language).await?;
        let by = Some(self.user.as_str());
        audit::record(
            &mut **tx,
            "location.setup",
            by,
            Some(&places.id),
            None,
            None,
        )
        .await?;
        self.entries[at].memo = Some(to_json(&made)?);
        self.settle(tx, at).await?;
        let fields = collections::list_fields_on(tx, &places.id).await?;
        self.collections
            .insert(LOCATIONS.to_owned(), (places, fields));
        Ok(())
    }

    pub(super) async fn room_for_parts(&self) -> Result<Room, Stop> {
        let is_there = |e: &Entry| {
            e.step == Step::Collection && e.collection == LOCATIONS && e.outcome == Outcome::Reused
        };
        match self.collections.get(LOCATIONS) {
            Some((places, _)) if self.entries.iter().any(is_there) => {
                let mut conn = self.state.pool.acquire().await?;
                let place = desk::place_in(&mut conn, places).await;
                let place = place.map_err(|_| {
                    Stop::problem("The layout of the locations of this site cannot be read.")
                })?;
                Ok(Room::Theirs(place))
            }
            _ => Ok(Room::Own),
        }
    }

    /// What a location says in its own words, and sections only it has.
    pub(super) fn put_parts(
        &self,
        e: &Entry,
        source: &BundleItem,
        room: &Room,
        draft: &mut Draft,
    ) -> Result<(), Stop> {
        let places = self.bundle.places.as_ref();
        let parts = places.and_then(|all| all.parts.get(&source.slug));
        let Some(parts) = parts.filter(|_| e.collection == LOCATIONS) else {
            return Ok(());
        };
        let mut parts = parts.clone();
        if let Room::Theirs(place) = room {
            let words = std::mem::take(&mut parts.own).len();
            let mut left = words;
            match place {
                Some(place) => {
                    for section in &mut parts.added {
                        section.at.clone_from(place);
                    }
                }
                None => left += std::mem::take(&mut parts.added).len(),
            }
            if left > 0 {
                draft.lost.part(format!(
                    "The layout of this site has no room for {left} of its own texts. They are in the old website."
                ));
            }
        }
        if !parts.is_empty() {
            draft.data.insert(
                PARTS.to_owned(),
                serde_json::to_value(parts).map_err(DbError::from)?,
            );
        }
        Ok(())
    }

    /// Which location offers what, and what it costs there.
    pub(super) async fn say_offers(&mut self) -> Result<(), Stop> {
        let Some(at) = self.places_at() else {
            return Ok(());
        };
        let Some(mut moved) = self.moved(at).filter(|moved| !moved.is_said) else {
            return Ok(());
        };
        let bundle = Arc::clone(&self.bundle);
        let places = bundle.places.as_ref();
        let items = &self.items;
        let ids = |key: &'static str| {
            let of = bundle.collections.iter().filter(move |c| c.key == key);
            of.flat_map(|c| &c.items).filter_map(move |item| {
                let id = items.get(&(key.to_owned(), item.slug.clone()))?;
                Some((item.slug.as_str(), id.clone()))
            })
        };
        let there: BTreeMap<&str, String> = ids(LOCATIONS).collect();
        // What the site had before has its own rules.
        let new: HashSet<&str> = (self.of(Step::Item))
            .filter(|e| e.outcome == Outcome::Done)
            .filter_map(|e| e.target_id.as_deref())
            .collect();
        let services: Vec<(&str, String)> = ids(SERVICES)
            .filter(|(_, id)| new.contains(id.as_str()))
            .collect();
        let mut tx = super::super::begin(self.state, &self.job.id, State::Running).await?;
        let language = bundle.site.language.as_deref();
        desk::move_on(&mut tx, &self.site.id, language, &mut moved).await?;
        let total = locations::entries_of_site_in(&mut tx, &self.site.id).await?;
        let is_all = total <= there.len() as i64;
        for (slug, id) in &services {
            let Some(offered) = places.and_then(|all| all.offers.get(*slug)) else {
                continue;
            };
            let at = whose(&there, offered, is_all);
            locations::set_for_in(&mut tx, id, &For { owner: None, at }).await?;
            let own = places.and_then(|all| all.prices.get(*slug));
            for (place, price) in own.into_iter().flatten() {
                let Some(place) = there.get(place.as_str()) else {
                    continue;
                };
                let offer = Offer {
                    price: Some(price.clone()),
                    ..Offer::default()
                };
                locations::set_offer_in(&mut tx, place, id, &offer, Some(&self.user)).await?;
            }
        }
        moved.is_said = true;
        self.entries[at].memo = Some(to_json(&moved)?);
        self.settle(&mut tx, at).await?;
        tx.commit().await?;
        Ok(())
    }
}

/// `is_all` when the site has no other locations than those in `there`. A rule
/// that says who does not offer something also holds for the next one.
fn whose(there: &BTreeMap<&str, String>, offered: &BTreeSet<String>, is_all: bool) -> Where {
    let named = |has: bool| -> BTreeSet<String> {
        let all = there
            .iter()
            .filter(|(slug, _)| offered.contains(**slug) == has);
        all.map(|(_, id)| id.clone()).collect()
    };
    let (with, without) = (named(true), named(false));
    if is_all && without.is_empty() {
        return Where::default();
    }
    let most = is_all && with.len() >= without.len();
    Where {
        how: if most { How::Except } else { How::Only },
        places: if most { without } else { with },
        ..Where::default()
    }
}
