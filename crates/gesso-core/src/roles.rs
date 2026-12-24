//! Roles for people who sign in to the editor, and what each may do.

use serde::{Deserialize, Serialize};

/// What a signed-in user may do. The rules live in [`Role::can`]; code asks for
/// a permission and never compares roles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    /// Everything, including people, settings and permanent deletion.
    Owner,
    /// Edit content and design, publish, and review other people's work.
    Editor,
    /// Edit drafts and send them for review. Nothing reaches the live site.
    Contributor,
    /// Comment and decide reviews. Cannot change content.
    Reviewer,
    /// Read-only.
    Viewer,
}

/// One thing a person may be allowed to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Permission {
    /// Change drafts and upload media.
    Edit,
    /// Start, answer and resolve comment threads.
    Comment,
    /// Change what visitors see: publish, unpublish, schedule, live items.
    Publish,
    /// Decide a review that someone else asked for.
    Approve,
    /// Create, change and delete collections and their fields.
    ManageSchema,
    /// Change how pages look, not only what they say. A switch on the person
    /// for editors: ask [`Access::can`].
    Design,
    /// Change the theme, header, footer and shared components.
    ManageAppearance,
    /// Move pages to trash, and delete items, media and saved versions.
    Delete,
    /// Delete a page for good.
    Purge,
    /// Invite people, change roles and remove access.
    ManageTeam,
    /// Site settings, mail, webhooks, plugins, deploys, backups, form data and
    /// the audit log.
    ManageSettings,
    /// Skip a required approval. Every use is recorded.
    BypassApproval,
}

impl Permission {
    pub const ALL: [Permission; 12] = [
        Permission::Edit,
        Permission::Comment,
        Permission::Publish,
        Permission::Approve,
        Permission::ManageSchema,
        Permission::Design,
        Permission::ManageAppearance,
        Permission::Delete,
        Permission::Purge,
        Permission::ManageTeam,
        Permission::ManageSettings,
        Permission::BypassApproval,
    ];
}

impl Role {
    pub const ALL: [Role; 5] = [
        Role::Owner,
        Role::Editor,
        Role::Contributor,
        Role::Reviewer,
        Role::Viewer,
    ];

    /// The name stored in the database and used by the API.
    pub fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Editor => "editor",
            Role::Contributor => "contributor",
            Role::Reviewer => "reviewer",
            Role::Viewer => "viewer",
        }
    }

    pub fn parse(name: &str) -> Option<Role> {
        Role::ALL.into_iter().find(|role| role.as_str() == name)
    }

    pub fn can(self, permission: Permission) -> bool {
        use Permission::*;
        match self {
            Role::Owner => true,
            Role::Editor => matches!(
                permission,
                Edit | Comment | Publish | Approve | ManageSchema | ManageAppearance | Delete
            ),
            Role::Contributor => matches!(permission, Edit | Comment),
            Role::Reviewer => matches!(permission, Comment | Approve),
            Role::Viewer => false,
        }
    }

    /// Everything this role may do.
    pub fn permissions(self) -> Vec<Permission> {
        Permission::ALL
            .into_iter()
            .filter(|permission| self.can(*permission))
            .collect()
    }

    /// Whether this role may change drafts. This alone does not allow
    /// publishing, deleting or changing the design: ask [`Role::can`] for those.
    pub fn can_edit(self) -> bool {
        self.can(Permission::Edit)
    }

    /// Roles that hold `permission`, for queries that pick recipients.
    pub fn with(permission: Permission) -> Vec<&'static str> {
        Role::ALL
            .into_iter()
            .filter(|role| role.can(permission))
            .map(Role::as_str)
            .collect()
    }
}

/// What one person may do: the role, and what was switched on for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Access {
    pub role: Role,
    /// "May change the design". Only editors need it: owners always may, and
    /// it does not lift the other roles.
    pub design: bool,
}

impl Access {
    pub fn can(self, permission: Permission) -> bool {
        use Permission::*;
        match (self.role, permission) {
            (Role::Editor, Design) => self.design,
            (Role::Editor, ManageSchema | ManageAppearance) if !self.design => false,
            (role, permission) => role.can(permission),
        }
    }

    /// Everything this person may do.
    pub fn permissions(self) -> Vec<Permission> {
        Permission::ALL
            .into_iter()
            .filter(|permission| self.can(*permission))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_design_is_a_switch_for_editors_only() {
        use Permission::*;
        let access = |role, design| Access { role, design }.permissions();
        assert_eq!(access(Role::Owner, false), Permission::ALL);
        let content = [Edit, Comment, Publish, Approve, Delete];
        assert_eq!(access(Role::Editor, false), content);
        let mut all = Role::permissions(Role::Editor);
        all.insert(5, Design);
        assert_eq!(access(Role::Editor, true), all);
        for role in [Role::Contributor, Role::Reviewer, Role::Viewer] {
            assert_eq!(access(role, true), role.permissions());
        }
    }

    #[test]
    fn owners_may_do_everything_and_viewers_nothing() {
        assert_eq!(Role::permissions(Role::Owner), Permission::ALL);
        assert_eq!(Role::permissions(Role::Viewer), []);
    }

    #[test]
    fn editors_keep_what_they_could_do_before_permissions_existed() {
        use Permission::*;
        assert_eq!(
            Role::permissions(Role::Editor),
            [
                Edit,
                Comment,
                Publish,
                Approve,
                ManageSchema,
                ManageAppearance,
                Delete
            ]
        );
    }

    #[test]
    fn contributors_edit_but_never_reach_the_live_site() {
        use Permission::*;
        assert_eq!(Role::permissions(Role::Contributor), [Edit, Comment]);
    }

    #[test]
    fn reviewers_decide_without_editing() {
        use Permission::*;
        assert_eq!(Role::permissions(Role::Reviewer), [Comment, Approve]);
        assert!(!Role::Reviewer.can_edit());
    }

    #[test]
    fn names_round_trip() {
        for role in Role::ALL {
            assert_eq!(Role::parse(role.as_str()), Some(role));
            assert_eq!(
                serde_json::to_value(role).unwrap(),
                serde_json::json!(role.as_str())
            );
        }
        assert_eq!(Role::parse("admin"), None);
        assert_eq!(Role::parse("Owner"), None);
    }

    #[test]
    fn recipients_for_a_permission() {
        assert_eq!(
            Role::with(Permission::Approve),
            ["owner", "editor", "reviewer"]
        );
    }
}
