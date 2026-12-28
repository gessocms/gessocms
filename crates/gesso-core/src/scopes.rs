//! What a key for the API may do. A person gives it part of what they may do
//! themselves, and it never gets more than they have at the moment.

use crate::roles::Permission;
use serde::{Deserialize, Serialize};

/// One thing a key is allowed. The names are part of the API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Scope {
    /// Read pages and entries with their drafts and versions.
    #[serde(rename = "content:read")]
    ContentRead,
    /// Create and change drafts, and move what was never live to the trash.
    #[serde(rename = "content:write")]
    ContentWrite,
    /// Change what visitors see: publish, unpublish, plan.
    #[serde(rename = "content:publish")]
    ContentPublish,
    #[serde(rename = "media:read")]
    MediaRead,
    /// Upload, describe and delete files.
    #[serde(rename = "media:write")]
    MediaWrite,
    #[serde(rename = "schema:read")]
    SchemaRead,
    /// Create, change and delete collections and their fields.
    #[serde(rename = "schema:write")]
    SchemaWrite,
    /// Read forms and the messages people sent.
    #[serde(rename = "forms:read")]
    FormsRead,
    /// Read the menu, old addresses and how publishing goes.
    #[serde(rename = "site:read")]
    SiteRead,
    /// Change the menu and old addresses.
    #[serde(rename = "site:write")]
    SiteWrite,
    /// Bring another design, which is what `gesso promote` does. It goes into a
    /// release, so somebody publishes it like everything else.
    #[serde(rename = "site:design")]
    SiteDesign,
}

use Scope::*;

impl Scope {
    pub const ALL: [Scope; 11] = [
        ContentRead,
        ContentWrite,
        ContentPublish,
        MediaRead,
        MediaWrite,
        SchemaRead,
        SchemaWrite,
        FormsRead,
        SiteRead,
        SiteWrite,
        SiteDesign,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            ContentRead => "content:read",
            ContentWrite => "content:write",
            ContentPublish => "content:publish",
            MediaRead => "media:read",
            MediaWrite => "media:write",
            SchemaRead => "schema:read",
            SchemaWrite => "schema:write",
            FormsRead => "forms:read",
            SiteRead => "site:read",
            SiteWrite => "site:write",
            SiteDesign => "site:design",
        }
    }

    pub fn parse(name: &str) -> Option<Scope> {
        Scope::ALL.into_iter().find(|scope| scope.as_str() == name)
    }

    /// What a person needs to give this away. Everybody who signs in can read
    /// the drafts, files, fields and settings that `None` stands for.
    pub const fn needs(self) -> Option<Permission> {
        match self {
            ContentRead | MediaRead | SchemaRead | SiteRead => None,
            ContentWrite | MediaWrite => Some(Permission::Edit),
            ContentPublish | SiteWrite => Some(Permission::Publish),
            SchemaWrite => Some(Permission::ManageSchema),
            SiteDesign => Some(Permission::ManageAppearance),
            FormsRead => Some(Permission::Messages),
        }
    }

    /// Whether it makes sense for a key that only knows some collections. All
    /// others are about the whole site.
    pub const fn fits_collections(self) -> bool {
        matches!(
            self,
            ContentRead | ContentWrite | ContentPublish | MediaRead | MediaWrite | SchemaRead
        )
    }

    /// The permissions of the person that work through this scope.
    const fn opens(self) -> &'static [Permission] {
        use Permission::*;
        match self {
            ContentRead | MediaRead | SchemaRead | SiteRead => &[],
            ContentWrite => &[Edit, Design, Delete],
            ContentPublish => &[Publish],
            MediaWrite => &[Edit, Delete],
            SchemaWrite => &[Edit, ManageSchema],
            FormsRead => &[Messages],
            SiteWrite => &[Edit, Publish],
            SiteDesign => &[ManageAppearance],
        }
    }
}

/// The scopes of one key, without repeats and in the order of [`Scope::ALL`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Scopes(Vec<Scope>);

impl Scopes {
    pub fn new(chosen: impl IntoIterator<Item = Scope>) -> Self {
        let mut all: Vec<Scope> = chosen.into_iter().collect();
        all.sort_unstable();
        all.dedup();
        Self(all)
    }

    /// As it is stored. A name this version does not know gives nothing.
    pub fn read(text: &str) -> Self {
        Self::new(text.split(' ').filter_map(Scope::parse))
    }

    pub fn text(&self) -> String {
        let names: Vec<&str> = self.0.iter().map(|scope| scope.as_str()).collect();
        names.join(" ")
    }

    pub fn iter(&self) -> impl Iterator<Item = Scope> + '_ {
        self.0.iter().copied()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn has(&self, scope: Scope) -> bool {
        self.0.contains(&scope)
    }

    /// Whether a permission of the person reaches through any of them. Never
    /// what a program should not do for somebody: deciding a review, skipping
    /// one, deleting for good, the settings, and the team.
    pub fn open(&self, permission: Permission) -> bool {
        self.iter().any(|scope| scope.opens().contains(&permission))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_round_trip() {
        for scope in Scope::ALL {
            assert_eq!(Scope::parse(scope.as_str()), Some(scope));
            let name = serde_json::to_value(scope).unwrap();
            assert_eq!(name, serde_json::json!(scope.as_str()));
        }
        let all = Scopes::new(Scope::ALL.into_iter().rev().chain(Scope::ALL));
        assert_eq!(Scopes::read(&all.text()), all);
        assert_eq!(all.iter().count(), 11);
        let some = Scopes::read("content:read everything site:read");
        assert_eq!(some.text(), "content:read site:read");
    }

    #[test]
    fn no_key_decides_reviews_or_manages_people() {
        let all = Scopes::new(Scope::ALL);
        for permission in Permission::ALL {
            use Permission::*;
            let never = matches!(
                permission,
                Comment | Approve | BypassApproval | Purge | ManageTeam | ManageSettings
            );
            assert_eq!(all.open(permission), !never, "{permission:?}");
        }
    }

    #[test]
    fn reading_opens_nothing_and_every_scope_opens_what_it_needs() {
        for scope in Scope::ALL {
            let one = Scopes::new([scope]);
            match scope.needs() {
                Some(needed) => assert!(one.open(needed), "{scope:?}"),
                None => assert!(!Permission::ALL.into_iter().any(|p| one.open(p))),
            }
        }
    }
}
