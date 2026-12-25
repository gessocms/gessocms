//! Which part of a site somebody works on.
//!
//! A permission says what a person may do, and the reach says where. Most
//! people have no limit. Somebody with one sees and changes only the places
//! that are named, such as the pages of one branch. What is outside does not
//! exist for them, except as visitors see it.

use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// One place that somebody is limited to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
pub enum Place {
    /// The page at this address and everything below it, today and later.
    /// Without an address: every page.
    Folder {
        at: String,
    },
    Page {
        id: String,
    },
    /// Every entry, today and later.
    Collection {
        id: String,
    },
    Item {
        collection: String,
        id: String,
    },
}

/// Nobody can keep an eye on more than this.
pub const MAX_PLACES: usize = 200;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Reach {
    #[default]
    Everywhere,
    /// Only these. An empty list is nowhere.
    Only(Arc<[Place]>),
}

fn is_below(folder: &str, address: &str) -> bool {
    let rest = address.strip_prefix(folder);
    folder.is_empty() || rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

impl Reach {
    pub fn only(places: Vec<Place>) -> Self {
        Self::Only(places.into())
    }

    pub fn is_limited(&self) -> bool {
        matches!(self, Self::Only(_))
    }

    /// The places, or `None` without a limit.
    pub fn places(&self) -> Option<&[Place]> {
        match self {
            Self::Everywhere => None,
            Self::Only(places) => Some(places),
        }
    }

    fn any(&self, is: impl Fn(&Place) -> bool) -> bool {
        self.places().is_none_or(|places| places.iter().any(is))
    }

    /// Whether a page may be at this address, which is without slashes around.
    pub fn has_address(&self, address: &str) -> bool {
        self.any(|place| matches!(place, Place::Folder { at } if is_below(at, address)))
    }

    /// Where a new page goes when nobody says: the first folder.
    pub fn folder(&self) -> Option<&str> {
        self.places()?.iter().find_map(|place| match place {
            Place::Folder { at } => Some(at.as_str()),
            _ => None,
        })
    }

    /// A page for visitors. Layouts and shared parts are for the whole site.
    pub fn has_page(&self, page: &str, address: &str) -> bool {
        self.has_address(address)
            || self.any(|place| matches!(place, Place::Page { id } if id == page))
    }

    /// The whole collection, so that entries can be made and put in order.
    pub fn has_collection(&self, collection: &str) -> bool {
        self.any(|place| matches!(place, Place::Collection { id } if id == collection))
    }

    /// Anything of the collection.
    pub fn touches_collection(&self, wanted: &str) -> bool {
        self.has_collection(wanted)
            || self.any(
                |place| matches!(place, Place::Item { collection, .. } if collection == wanted),
            )
    }

    pub fn has_item(&self, item: &str, collection: &str) -> bool {
        self.has_collection(collection)
            || self.any(|place| matches!(place, Place::Item { id, .. } if id == item))
    }

    /// Whether everything in `other` is in here too. A page counts only by its
    /// own name: where it is now says nothing about tomorrow.
    pub fn covers(&self, other: &Self) -> bool {
        let (Some(_), Some(theirs)) = (self.places(), other.places()) else {
            return !self.is_limited();
        };
        theirs.iter().all(|place| match place {
            Place::Folder { at } => self.has_address(at),
            Place::Page { .. } => self.any(|own| own == place),
            Place::Collection { id } => self.has_collection(id),
            Place::Item { collection, id } => self.has_item(id, collection),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(at: &str) -> Place {
        Place::Folder { at: at.into() }
    }

    #[test]
    fn a_folder_is_a_page_and_what_is_below_it() {
        let austin = Reach::only(vec![folder("branches/austin")]);
        for (address, inside) in [
            ("branches/austin", true),
            ("branches/austin/team", true),
            ("branches/austin-north", false),
            ("branches", false),
            ("", false),
        ] {
            assert_eq!(austin.has_page("p", address), inside, "{address}");
        }
        let pages = Reach::only(vec![folder("")]);
        assert!(pages.has_page("p", "") && pages.has_page("p", "a/b"));
        assert!(!pages.touches_collection("c"));
    }

    #[test]
    fn single_things_do_not_open_what_they_are_in() {
        let reach = Reach::only(vec![
            Place::Page { id: "p1".into() },
            Place::Item {
                collection: "c1".into(),
                id: "i1".into(),
            },
        ]);
        assert!(reach.has_page("p1", "anywhere") && !reach.has_page("p2", "anywhere"));
        assert!(!reach.has_address("anywhere"));
        assert!(reach.has_item("i1", "c1") && !reach.has_item("i2", "c1"));
        assert!(reach.touches_collection("c1") && !reach.has_collection("c1"));
        let nowhere = Reach::only(vec![]);
        assert!(!nowhere.has_page("p1", "") && !nowhere.touches_collection("c1"));
        assert!(Reach::Everywhere.has_page("p", "x") && Reach::Everywhere.has_collection("c"));
    }

    #[test]
    fn nobody_gives_a_place_they_do_not_have() {
        let branches = Reach::only(vec![
            folder("branches"),
            Place::Collection { id: "c".into() },
        ]);
        let austin = Reach::only(vec![
            folder("branches/austin"),
            Place::Item {
                collection: "c".into(),
                id: "i".into(),
            },
        ]);
        assert!(branches.covers(&austin) && !austin.covers(&branches));
        assert!(Reach::Everywhere.covers(&branches) && !branches.covers(&Reach::Everywhere));
        let page = Reach::only(vec![Place::Page { id: "p".into() }]);
        assert!(!branches.covers(&page) && page.covers(&page));
    }

    #[test]
    fn places_read_as_they_are_written() {
        let raw = r#"[{"kind":"folder","at":"branches/austin"},{"kind":"item","collection":"c","id":"i"}]"#;
        let places: Vec<Place> = serde_json::from_str(raw).unwrap();
        assert_eq!(serde_json::to_string(&places).unwrap(), raw);
        assert!(serde_json::from_str::<Place>(r#"{"kind":"site"}"#).is_err());
    }
}
