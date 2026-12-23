//! Rich text of items, in memory or out of the way.
//!
//! A build knows every item of a site, and thousands of articles are more than
//! a small server has room for. Long ones can wait on a [`Shelf`], such as a
//! file, until a page shows them.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::borrow::Cow;
use std::fmt::Debug;
use std::sync::Arc;

/// Where long texts wait.
pub trait Shelf: Debug + Send + Sync {
    /// The text that was put at `at`. A shelf that cannot read it any more
    /// remembers so, for whoever finishes the build.
    fn read(&self, at: u64, bytes: usize) -> String;
}

/// HTML as it is stored.
#[derive(Debug, Clone)]
pub enum Html {
    Here(String),
    Away {
        shelf: Arc<dyn Shelf>,
        at: u64,
        bytes: usize,
    },
}

impl Html {
    #[must_use]
    pub fn get(&self) -> Cow<'_, str> {
        match self {
            Self::Here(html) => Cow::Borrowed(html),
            Self::Away { shelf, at, bytes } => Cow::Owned(shelf.read(*at, *bytes)),
        }
    }
}

impl Default for Html {
    fn default() -> Self {
        Self::Here(String::new())
    }
}

impl From<String> for Html {
    fn from(html: String) -> Self {
        Self::Here(html)
    }
}

impl PartialEq for Html {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
    }
}

/// The same wherever it is.
impl Serialize for Html {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(&self.get())
    }
}

impl<'de> Deserialize<'de> for Html {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        String::deserialize(from).map(Self::Here)
    }
}
