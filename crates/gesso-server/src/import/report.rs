//! Structured import result: what was written and what could not be mapped.

use serde::Serialize;

pub const MAX_WARNINGS: usize = 200;

/// Outcome of a successful import. Failures use [`crate::http::ApiError`].
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub site_id: String,
    pub pages: Vec<ImportedPage>,
    pub collections: Vec<ImportedCollection>,
    pub media: Vec<ImportedMedia>,
    pub warnings: Vec<Warning>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportedPage {
    pub id: String,
    pub slug: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportedCollection {
    pub id: String,
    pub slug: String,
    pub name: String,
    pub items: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ImportedMedia {
    pub id: String,
    pub name: String,
    pub src: String,
}

/// One dropped or skipped piece of the export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Warning {
    pub path: String,
    pub kind: WarningKind,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WarningKind {
    Element,
    Css,
    Asset,
    Remote,
    Collection,
    Link,
    /// Only a script would show it.
    Script,
}

impl Warning {
    pub fn element(path: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            kind: WarningKind::Element,
            detail: detail.into(),
        }
    }

    pub fn css(path: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            kind: WarningKind::Css,
            detail: detail.into(),
        }
    }

    pub fn asset(path: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            kind: WarningKind::Asset,
            detail: detail.into(),
        }
    }

    pub fn remote(path: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            kind: WarningKind::Remote,
            detail: detail.into(),
        }
    }

    pub fn collection(path: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            kind: WarningKind::Collection,
            detail: detail.into(),
        }
    }

    pub fn script(path: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            kind: WarningKind::Script,
            detail: detail.into(),
        }
    }

    pub fn link(path: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            kind: WarningKind::Link,
            detail: detail.into(),
        }
    }
}

/// Bounded warning list. Extra items become a trailing `"and N more"` entry.
#[derive(Debug, Default)]
pub struct Warnings {
    items: Vec<Warning>,
    extra: usize,
}

impl Warnings {
    /// The same thing twice says nothing new.
    pub fn push(&mut self, w: Warning) {
        if self.items.contains(&w) {
            return;
        }
        if self.items.len() < MAX_WARNINGS {
            self.items.push(w);
        } else {
            self.extra += 1;
        }
    }

    #[cfg(test)]
    pub fn iter(&self) -> impl Iterator<Item = &Warning> {
        self.items.iter()
    }

    pub fn finish(self) -> Vec<Warning> {
        let mut items = self.items;
        if self.extra > 0 {
            items.push(Warning::css("", format!("and {} more", self.extra)));
        }
        items
    }
}
