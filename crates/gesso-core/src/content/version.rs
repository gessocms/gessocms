use super::id::validate_id;
use super::ValidationError;
use serde::{Deserialize, Serialize};

/// Why a version is kept. Each kind has its own limit, so that none of them
/// takes the place of another.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VersionKind {
    /// Somebody gave it a name.
    #[default]
    Named,
    /// Visitors saw it.
    Published,
    /// The draft that something was about to replace.
    Safety,
    /// The draft as an hour of editing left it.
    Hourly,
}

impl VersionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Named => "named",
            Self::Published => "published",
            Self::Safety => "safety",
            Self::Hourly => "hourly",
        }
    }
}

impl std::str::FromStr for VersionKind {
    type Err = ValidationError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let all = [Self::Named, Self::Published, Self::Safety, Self::Hourly];
        all.into_iter()
            .find(|kind| kind.as_str() == s)
            .ok_or(ValidationError::Empty("kind"))
    }
}

/// Snapshot of a page tree or item, for restore.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub id: String,
    pub site_id: String,
    pub target_kind: TargetKind,
    pub target_id: String,
    #[serde(default)]
    pub kind: VersionKind,
    /// Display name. Empty for what was published.
    #[serde(default)]
    pub name: String,
    pub snapshot: serde_json::Value,
    pub author_id: Option<String>,
    pub created_at: i64,
}

impl Version {
    pub fn validate(&self) -> Result<(), ValidationError> {
        validate_id(&self.id)?;
        validate_id(&self.site_id)?;
        validate_id(&self.target_id)?;
        if self.name.len() > super::MAX_NAME_LEN {
            return Err(ValidationError::TooLong("name"));
        }
        if let Some(author) = &self.author_id {
            validate_id(author)?;
        }
        Ok(())
    }
}

/// History row without the snapshot payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionSummary {
    pub id: String,
    pub site_id: String,
    pub target_kind: TargetKind,
    pub target_id: String,
    #[serde(default)]
    pub kind: VersionKind,
    #[serde(default)]
    pub name: String,
    pub author_id: Option<String>,
    /// Filled in when read. `None` when the account is gone.
    #[serde(default)]
    pub author_name: Option<String>,
    /// It was online before, and somebody put it back.
    pub put_back: bool,
    /// The suggestion of an app that somebody kept after this copy was made.
    #[serde(default)]
    pub suggestion: Option<String>,
    /// Who kept their own words instead, when two people changed the same.
    /// `None` when the author of this version chose the other one.
    #[serde(default)]
    pub decided_by: Option<String>,
    pub created_at: i64,
}

/// A patch on a page or item. Inverse is applied on undo. Format lands in a later issue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub id: String,
    pub site_id: String,
    pub target_kind: TargetKind,
    pub target_id: String,
    pub patch: serde_json::Value,
    pub source: ChangeSource,
    pub status: ChangeStatus,
    pub created_at: i64,
}

impl Change {
    pub fn validate(&self) -> Result<(), ValidationError> {
        validate_id(&self.id)?;
        validate_id(&self.site_id)?;
        validate_id(&self.target_id)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TargetKind {
    Page,
    Item,
}

impl TargetKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Item => "item",
        }
    }
}

/// A page or an item: everything that has a draft, a history and a live
/// version, and goes through the same review, schedule and conflict handling.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Target {
    pub kind: TargetKind,
    pub id: String,
}

impl Target {
    pub fn page(id: impl Into<String>) -> Self {
        Self {
            kind: TargetKind::Page,
            id: id.into(),
        }
    }

    pub fn item(id: impl Into<String>) -> Self {
        Self {
            kind: TargetKind::Item,
            id: id.into(),
        }
    }

    /// Name of an audit entry or webhook event: `item.publish`.
    pub fn event(&self, verb: &str) -> String {
        format!("{}.{verb}", self.kind.as_str())
    }
}

impl std::str::FromStr for TargetKind {
    type Err = ValidationError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "page" => Ok(Self::Page),
            "item" => Ok(Self::Item),
            _ => Err(ValidationError::InvalidTargetKind(s.into())),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeSource {
    User,
    Ai,
}

impl ChangeSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Ai => "ai",
        }
    }
}

impl std::str::FromStr for ChangeSource {
    type Err = ValidationError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "user" => Ok(Self::User),
            "ai" => Ok(Self::Ai),
            _ => Err(ValidationError::InvalidChangeSource(s.into())),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChangeStatus {
    Proposed,
    Kept,
    Undone,
}

impl ChangeStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Proposed => "proposed",
            Self::Kept => "kept",
            Self::Undone => "undone",
        }
    }
}

impl std::str::FromStr for ChangeStatus {
    type Err = ValidationError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "proposed" => Ok(Self::Proposed),
            "kept" => Ok(Self::Kept),
            "undone" => Ok(Self::Undone),
            _ => Err(ValidationError::InvalidChangeStatus(s.into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::new_id;

    #[test]
    fn version_and_change_round_trip() {
        let version = Version {
            id: new_id(),
            site_id: new_id(),
            target_kind: TargetKind::Page,
            target_id: new_id(),
            kind: VersionKind::Named,
            name: "Before launch".into(),
            snapshot: serde_json::json!({"kind": "root"}),
            author_id: None,
            created_at: 1,
        };
        version.validate().unwrap();
        let json = serde_json::to_string(&version).unwrap();
        let back: Version = serde_json::from_str(&json).unwrap();
        assert_eq!(version, back);

        let change = Change {
            id: new_id(),
            site_id: version.site_id.clone(),
            target_kind: TargetKind::Item,
            target_id: new_id(),
            patch: serde_json::json!({"op": "set"}),
            source: ChangeSource::Ai,
            status: ChangeStatus::Proposed,
            created_at: 2,
        };
        change.validate().unwrap();
        let json = serde_json::to_string(&change).unwrap();
        let back: Change = serde_json::from_str(&json).unwrap();
        assert_eq!(change, back);
    }
}
