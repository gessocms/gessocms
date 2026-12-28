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
    /// A role of the site's own. By itself it may do nothing: what it holds is
    /// in [`Access::own`], so code that asks only the role refuses.
    Custom,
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
    /// Site settings, mail, webhooks, plugins, deploys and the audit log.
    /// Backups hold everything, also keys and passwords: they are for owners.
    ManageSettings,
    /// Read, download and delete what visitors sent with forms. A switch on the
    /// person for editors: ask [`Access::can`].
    Messages,
    /// Skip a required approval. Every use is recorded.
    BypassApproval,
}

impl Permission {
    pub const ALL: [Permission; 13] = [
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
        Permission::Messages,
        Permission::BypassApproval,
    ];

    /// The name stored in the database and used by the API.
    pub fn as_str(self) -> &'static str {
        use Permission::*;
        match self {
            Edit => "edit",
            Comment => "comment",
            Publish => "publish",
            Approve => "approve",
            ManageSchema => "manageSchema",
            Design => "design",
            ManageAppearance => "manageAppearance",
            Delete => "delete",
            Purge => "purge",
            ManageTeam => "manageTeam",
            ManageSettings => "manageSettings",
            Messages => "messages",
            BypassApproval => "bypassApproval",
        }
    }

    /// What else somebody needs for this to be of any use.
    pub fn needs(self) -> &'static [Permission] {
        use Permission::*;
        match self {
            Publish | Delete | Design => &[Edit],
            Purge => &[Edit, Delete],
            ManageSchema | ManageAppearance => &[Edit, Design],
            BypassApproval => &[Edit, Publish],
            Edit | Comment | Approve | ManageTeam | ManageSettings | Messages => &[],
        }
    }

    /// Belongs to the whole site, so nobody who is limited to a part can have
    /// it.
    pub fn is_for_the_whole_site(self) -> bool {
        use Permission::*;
        matches!(
            self,
            ManageSchema | ManageAppearance | ManageTeam | ManageSettings | Messages
        )
    }
}

/// A set of permissions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Permissions(u32);

impl Permissions {
    pub const NONE: Self = Self(0);

    pub fn has(self, permission: Permission) -> bool {
        self.0 & (1 << permission as u32) != 0
    }

    pub fn has_all(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    pub fn list(self) -> Vec<Permission> {
        let all = Permission::ALL.into_iter();
        all.filter(|permission| self.has(*permission)).collect()
    }

    /// The set with everything that its parts [need](Permission::needs).
    #[must_use]
    pub fn complete(self) -> Self {
        let needed = self.list().into_iter().flat_map(Permission::needs);
        needed.copied().chain(self.list()).collect()
    }
}

impl FromIterator<Permission> for Permissions {
    fn from_iter<T: IntoIterator<Item = Permission>>(all: T) -> Self {
        Self(all.into_iter().fold(0, |set, one| set | 1 << one as u32))
    }
}

impl Serialize for Permissions {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        self.list().serialize(to)
    }
}

impl<'de> Deserialize<'de> for Permissions {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        Ok(Vec::<Permission>::deserialize(from)?.into_iter().collect())
    }
}

impl Role {
    /// The roles that every site has.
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
            Role::Custom => "custom",
        }
    }

    pub fn parse(name: &str) -> Option<Role> {
        let mut all = Role::ALL.into_iter().chain([Role::Custom]);
        all.find(|role| role.as_str() == name)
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
            Role::Viewer | Role::Custom => false,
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
}

/// What one person may do: the role, and what was switched on for them. Where
/// they may do it is their [`crate::reach::Reach`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Access {
    pub role: Role,
    /// "May change the design". Only editors need it: owners always may, and
    /// it does not lift the other roles.
    pub design: bool,
    /// "May read form messages", a switch for editors like the one above.
    pub messages: bool,
    /// What a role of the site's own holds. Nothing for the others.
    pub own: Permissions,
}

impl Access {
    /// Somebody with one of the roles that every site has.
    pub fn of(role: Role, design: bool) -> Self {
        Self {
            role,
            design,
            messages: false,
            own: Permissions::NONE,
        }
    }

    /// The same person with the other switch as it is given.
    #[must_use]
    pub fn reading_messages(self, messages: bool) -> Self {
        Self { messages, ..self }
    }

    pub fn can(self, permission: Permission) -> bool {
        use Permission::*;
        match (self.role, permission) {
            (Role::Custom, permission) => self.own.has(permission),
            (Role::Editor, Design) => self.design,
            (Role::Editor, Messages) => self.messages,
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

    /// Whether this person may give somebody the rights of `other`. Nobody
    /// gives more than they have, and only an owner makes an owner.
    pub fn may_give(self, other: Access) -> bool {
        let all = |access: Access| access.permissions().into_iter().collect::<Permissions>();
        let owner = other.role == Role::Owner && self.role != Role::Owner;
        !owner && all(self).has_all(all(other))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_design_is_a_switch_for_editors_only() {
        use Permission::*;
        let access = |role, design| Access::of(role, design).permissions();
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
    fn an_editor_reads_messages_when_an_owner_says_so() {
        let editor = Access::of(Role::Editor, true);
        assert!(!editor.can(Permission::Messages));
        let reads = editor.reading_messages(true);
        assert!(reads.can(Permission::Messages));
        // Only somebody who has it gives it.
        assert!(!editor.may_give(reads));
        assert!(reads.may_give(editor));
        assert!(Access::of(Role::Owner, false).may_give(reads));
        for role in [Role::Contributor, Role::Reviewer, Role::Viewer] {
            let access = Access::of(role, false).reading_messages(true);
            assert!(!access.can(Permission::Messages), "{role:?}");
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
    fn a_role_of_ones_own_holds_what_it_names_and_nothing_by_itself() {
        use Permission::*;
        let own = |all: &[Permission]| Access {
            role: Role::Custom,
            design: true,
            messages: false,
            own: all.iter().copied().collect(),
        };
        assert_eq!(own(&[Edit, Messages]).permissions(), [Edit, Messages]);
        assert_eq!(own(&[]).permissions(), []);
        for permission in Permission::ALL {
            assert!(!Role::Custom.can(permission));
            assert!(own(&[permission]).can(permission));
            let name = serde_json::to_value(permission).unwrap();
            assert_eq!(name, permission.as_str());
            // What a permission needs is complete by itself.
            let needs: Permissions = permission.needs().iter().copied().collect();
            assert_eq!(needs.complete(), needs, "{permission:?}");
        }
        assert_eq!(Role::parse("custom"), Some(Role::Custom));
        assert!(!Role::ALL.contains(&Role::Custom));
    }

    #[test]
    fn nobody_gives_more_than_they_have() {
        use Permission::*;
        let owner = Access::of(Role::Owner, false);
        let people = Access {
            role: Role::Custom,
            design: false,
            messages: false,
            own: [Edit, Comment, ManageTeam].into_iter().collect(),
        };
        let everything = Access {
            own: Permission::ALL.into_iter().collect(),
            ..people
        };
        assert!(owner.may_give(owner) && owner.may_give(everything));
        assert!(people.may_give(people));
        assert!(people.may_give(Access::of(Role::Contributor, false)));
        assert!(people.may_give(Access::of(Role::Viewer, true)));
        for role in [Role::Owner, Role::Editor, Role::Reviewer] {
            assert!(!people.may_give(Access::of(role, false)), "{role:?}");
        }
        assert!(!people.may_give(everything));
        // Every permission together still makes no owner.
        assert!(everything.may_give(Access::of(Role::Editor, true)));
        assert!(!everything.may_give(owner));
    }
}
