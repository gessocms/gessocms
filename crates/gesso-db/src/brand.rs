//! One brand, many websites. [`office`] is the side of head office: what it
//! shares, with whom, and what it sent. [`home`] is the side of a location: what
//! came from head office and what of it stays as it is.
//!
//! What is fixed is kept by triggers of the database (migration 99), so no way
//! to write a page, an entry or the look gets around it. Tables are empty and
//! cost one look at an index on a site that uses none of this.

pub mod home;
pub mod office;

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Why a location cannot change something.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lock {
    Fixed,
    /// Not one of the blocks that may be added here.
    Blocks,
    /// Head office writes all entries of this type.
    Entries,
    /// Head office reads it before visitors do.
    Asks,
}

impl Lock {
    pub(crate) fn of(message: &str) -> Option<Self> {
        match message {
            "brand_fixed" => Some(Self::Fixed),
            "brand_blocks" => Some(Self::Blocks),
            "brand_no_entries" => Some(Self::Entries),
            "brand_asks" => Some(Self::Asks),
            _ => None,
        }
    }

    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::Fixed => "Head office keeps this the same at all locations. See Head office for what you can change here.",
            Self::Blocks => "Head office does not allow this kind of block here.",
            Self::Asks => "Head office reads this before it goes online. Ask on the screen Head office.",
            Self::Entries => "Only head office adds entries of this type.",
        }
    }
}

/// What a location can do with a shared thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sharing {
    #[default]
    Fixed,
    Free,
    /// Head office says where it is, and each location fills it in.
    Own,
}

impl Sharing {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Free => "free",
            Self::Own => "own",
        }
    }

    pub(crate) fn read(text: &str) -> Self {
        match text {
            "free" => Self::Free,
            "own" => Self::Own,
            _ => Self::Fixed,
        }
    }
}

/// What is free in a thing that is fixed otherwise.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Rules {
    /// Fields that each location can fill in differently, of a content type.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<String>,
    /// A location can have entries of its own.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub adds: bool,
    /// Blocks that can be put into a place. Absent: all of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blocks: Option<Vec<String>>,
    /// Head office reads what is put there before visitors do.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub approve: bool,
}

/// Where something is: everywhere except at those named, or only there.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Audience {
    pub only: bool,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub groups: BTreeSet<String>,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub locations: BTreeSet<String>,
    /// Locations of these groups that are not meant.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub but: BTreeSet<String>,
}

impl Audience {
    fn names(&self, location: &str, groups: &BTreeSet<String>) -> bool {
        self.locations.contains(location)
            || (!self.groups.is_disjoint(groups) && !self.but.contains(location))
    }

    #[must_use]
    pub fn includes(&self, location: &str, groups: &BTreeSet<String>) -> bool {
        self.names(location, groups) == self.only
    }

    /// Everywhere, also at locations that come later.
    #[must_use]
    pub fn is_all(&self) -> bool {
        *self == Self::default()
    }

    /// Switch it on or off for one location. For all others it stays.
    pub fn switch(&mut self, location: &str, groups: &BTreeSet<String>, on: bool) {
        let named = on == self.only;
        if named {
            self.but.remove(location);
            if !self.names(location, groups) {
                self.locations.insert(location.to_owned());
            }
        } else {
            self.locations.remove(location);
            if self.names(location, groups) {
                self.but.insert(location.to_owned());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(all: &[&str]) -> BTreeSet<String> {
        all.iter().map(|one| (*one).to_owned()).collect()
    }

    #[test]
    fn everybody_except_stays_true_for_those_who_come_later() {
        let mut where_ = Audience::default();
        for one in ["a", "b"] {
            where_.switch(one, &set(&[]), false);
        }
        assert!(!where_.includes("a", &set(&[])));
        assert!(where_.includes("new", &set(&[])));
        where_.switch("a", &set(&[]), true);
        where_.switch("b", &set(&[]), true);
        assert!(where_.is_all());
    }

    #[test]
    fn one_location_can_differ_from_its_group() {
        let texas = set(&["texas"]);
        let mut only = Audience {
            only: true,
            groups: texas.clone(),
            ..Audience::default()
        };
        assert!(only.includes("austin", &texas));
        only.switch("austin", &texas, false);
        assert!(!only.includes("austin", &texas));
        assert!(only.includes("dallas", &texas));
        only.switch("reno", &set(&[]), true);
        assert!(only.includes("reno", &set(&[])));
        only.switch("austin", &texas, true);
        assert!(only.includes("austin", &texas) && only.but.is_empty());
        let mut except = Audience {
            groups: texas.clone(),
            ..Audience::default()
        };
        assert!(!except.includes("austin", &texas) && except.includes("reno", &set(&[])));
        except.switch("austin", &texas, true);
        assert!(except.includes("austin", &texas) && !except.includes("dallas", &texas));
    }
}
