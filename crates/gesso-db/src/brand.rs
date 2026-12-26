//! One brand, many websites. [`office`] is the side of head office: what it
//! shares, with whom, and what it sent. [`home`] is the side of a location: what
//! came from head office and what of it stays as it is.
//!
//! What is fixed is kept by triggers of the database (migration 99), so no way
//! to write a page, an entry or the look gets around it. Tables are empty and
//! cost one look at an index on a site that uses none of this.

/// Sites that have the extension on. Nothing is due at the others.
macro_rules! on {
    () => {
        "site_id IN (SELECT site_id FROM site_extensions
                     WHERE extension_id = 'brand' AND enabled = 1)"
    };
}

pub mod home;
pub mod office;

use crate::targets::Doc;
use crate::DbError;
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;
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
    /// Switched off by head office.
    Off,
    /// A value of a location stands in it, and this is head office.
    Values,
    /// A value of the websites has the name of a field of the locations.
    Names,
}

impl Lock {
    pub(crate) fn of(message: &str) -> Option<Self> {
        match message {
            "brand_fixed" => Some(Self::Fixed),
            "brand_blocks" => Some(Self::Blocks),
            "brand_no_entries" => Some(Self::Entries),
            "brand_asks" => Some(Self::Asks),
            "brand_off" => Some(Self::Off),
            "brand_values" => Some(Self::Values),
            _ => None,
        }
    }

    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::Fixed => "Head office keeps this the same at all locations. See Head office for what you can change here.",
            Self::Blocks => "Head office does not allow this kind of block here.",
            Self::Asks => "Head office reads this before it goes online. Ask on the screen Head office.",
            Self::Off => "Head office switched this off for this location. Ask for it on the screen Head office.",
            Self::Values => "This has a value of a location in it, such as {city}. Only websites of locations can show it, so send it to them instead of publishing it here.",
            Self::Names => "The websites of your network have a value with the same name as a field of the locations here, such as {phone}. Give one of the two another name.",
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

/// Which rule for names in braces stops a page of head office, if one does.
pub(crate) async fn names_in_page(
    conn: &mut SqliteConnection,
    page: &gesso_core::content::Page,
) -> Result<Option<Lock>, DbError> {
    let text = serde_json::to_string(&(&page.title, &page.tree, &page.seo))?;
    let Some(keys) = keys_in(conn, &page.site_id, &text).await? else {
        return Ok(None);
    };
    // A layout of the locations in this website fills in their values.
    let of = crate::pages::kind_in(conn, &page.id).await?.1;
    let own = match &of {
        Some(of) => crate::locations::names_of_in(conn, &page.site_id, Some(of)).await?,
        None => std::collections::BTreeSet::new(),
    };
    Ok(Some(match keys.iter().all(|key| own.contains(key)) {
        true => Lock::Names,
        false => Lock::Values,
    }))
}

/// The values of a network that stand in a text of head office.
async fn keys_in(
    conn: &mut SqliteConnection,
    site: &str,
    text: &str,
) -> Result<Option<Vec<String>>, DbError> {
    let Some(office) = office::get_in(conn, site).await? else {
        return Ok(None);
    };
    let mut keys = office.keys();
    keys.retain(|key| text.contains(&format!("{{{key}}}")));
    Ok((!keys.is_empty()).then_some(keys))
}

/// What the triggers would say about publishing this draft, before it happens.
pub(crate) async fn check_ready(conn: &mut SqliteConnection, doc: &Doc) -> Result<(), DbError> {
    let lock = match doc {
        Doc::Page(page) => names_in_page(conn, page).await?,
        Doc::Item { site_id, item } => {
            let text = serde_json::to_string(&(&item.data, &item.seo))?;
            let keys = keys_in(conn, site_id, &text).await?;
            keys.map(|_| Lock::Values)
        }
    };
    if let Some(lock) = lock {
        return Err(DbError::Brand(lock));
    }
    let asks: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM brand_kept WHERE id = ? AND off = 0 AND asks = 1)",
    )
    .bind(doc.target().id)
    .fetch_one(conn)
    .await?;
    match asks {
        true => Err(DbError::Brand(Lock::Asks)),
        false => Ok(()),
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
