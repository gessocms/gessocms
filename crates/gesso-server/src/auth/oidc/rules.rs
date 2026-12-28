//! From the claims of a checked token to a person: name, address, role.

use gesso_core::reach::Place;
use gesso_core::roles::Role;
use gesso_db::own_roles::Given;
use gesso_db::sso::ByGroup;
use gesso_db::DbError;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::SqliteConnection;

const MAX_GROUPS: usize = 100;
const MAX_DOMAINS: usize = 50;
/// Which role counts for somebody with several.
const MOST_FIRST: [Role; 6] = [
    Role::Owner,
    Role::Editor,
    Role::Custom,
    Role::Contributor,
    Role::Reviewer,
    Role::Viewer,
];

/// Where anybody can open an account. Coming from there says nothing about
/// belonging to a team.
const PUBLIC: &[&str] = &[
    GOOGLE,
    "https://gitlab.com",
    "https://appleid.apple.com",
    "https://www.linkedin.com/oauth",
    "https://login.microsoftonline.com/9188040d-6c67-4c5b-b112-36a304b66dad/v2.0",
];
const GOOGLE: &str = "https://accounts.google.com";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::auth) struct GroupRole {
    pub group: String,
    pub role: Role,
    /// Which one, for a role of the site's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_id: Option<String>,
    /// Where they work, for a role that leaves it to the person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub places: Option<Vec<Place>>,
}

impl GroupRole {
    fn gives(&self) -> Given {
        given(self.role, self.role_id.as_ref(), self.places.as_ref())
    }
}

/// The switches for the design and for messages are on the person, and no group
/// moves them.
fn given(role: Role, id: Option<&String>, places: Option<&Vec<Place>>) -> Given {
    Given {
        role,
        design: false,
        messages: false,
        role_id: id.cloned(),
        places: places.cloned(),
    }
}

/// What an owner decided about people who come from the provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub(in crate::auth) struct Rules {
    /// Asked for besides `openid email profile`.
    pub scopes: String,
    pub groups_claim: String,
    pub groups: Vec<GroupRole>,
    /// Make an account for somebody who has none.
    pub create: bool,
    /// Their role when no group gives one. Without it they stay out. Not for
    /// people whose role came from a group: when they are in none any more,
    /// they are out.
    pub newcomer_role: Option<Role>,
    /// Which one, for a role of the site's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub newcomer_role_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub newcomer_places: Option<Vec<Place>>,
    /// Only people of these email domains count as newcomers.
    pub domains: Vec<String>,
    /// Connect the account with the same checked address the first time.
    pub match_email: bool,
    /// The provider asks everybody for a second step.
    pub second_step: bool,
    /// Sessions the provider started end after so many hours, because that is
    /// when it is asked again. 0: they last as long as others.
    pub ask_again_hours: u32,
}

impl Default for Rules {
    /// Somebody who left the team in the morning is out by the evening.
    fn default() -> Self {
        Self {
            scopes: String::new(),
            groups_claim: "groups".into(),
            groups: vec![],
            create: false,
            newcomer_role: None,
            newcomer_role_id: None,
            newcomer_places: None,
            domains: vec![],
            match_email: false,
            second_step: false,
            ask_again_hours: 12,
        }
    }
}

const HOUR_MS: i64 = 3_600_000;
const MAX_HOURS: u32 = 90 * 24;

/// The field that is wrong, and what to do about it.
pub(in crate::auth) type Wrong = (&'static str, &'static str);

impl Rules {
    /// Tidy up what was typed, or say what is wrong with it.
    pub(in crate::auth) fn check(mut self, issuer: &str) -> Result<Self, Wrong> {
        self.scopes = self.scopes.split_whitespace().collect::<Vec<_>>().join(" ");
        let scope = |c: u8| c.is_ascii_graphic() && c != b'"' && c != b'\\';
        if self.scopes.len() > 200 || !self.scopes.split(' ').all(|s| s.bytes().all(scope)) {
            return Err((
                "scopes",
                "Scopes are single words with spaces between them.",
            ));
        }
        let word = |s: &str, most: usize| {
            !s.is_empty() && s.chars().count() <= most && !s.chars().any(char::is_control)
        };
        self.groups_claim = self.groups_claim.trim().to_owned();
        if self.groups_claim.is_empty() {
            self.groups_claim = "groups".into();
        }
        if !word(&self.groups_claim, 200) {
            return Err((
                "groupsClaim",
                "Enter the name of the claim, such as groups.",
            ));
        }
        for entry in &mut self.groups {
            entry.group = entry.group.trim().to_owned();
        }
        if self.groups.len() > MAX_GROUPS || !self.groups.iter().all(|g| word(&g.group, 256)) {
            return Err((
                "groups",
                "Give every group a name of up to 256 characters. There can be 100 of them.",
            ));
        }
        for domain in &mut self.domains {
            *domain = domain.trim().trim_start_matches('@').to_ascii_lowercase();
        }
        let is_domain = |d: &str| {
            d.len() <= 253
                && d.contains('.')
                && !d.starts_with('.')
                && !d.ends_with('.')
                && d.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        };
        if self.domains.len() > MAX_DOMAINS || !self.domains.iter().all(|d| is_domain(d)) {
            return Err((
                "domains",
                "Enter domains such as example.com. There can be 50 of them.",
            ));
        }
        let open = (self.create && self.newcomer_role.is_some()) || self.match_email;
        if open && self.domains.is_empty() && is_public(issuer) {
            return Err((
                "domains",
                "Anybody can have an account at this provider. Enter the domains your team uses.",
            ));
        }
        if self.ask_again_hours > MAX_HOURS {
            return Err(("askAgainHours", "Choose at most 90 days."));
        }
        if self.newcomer_role == Some(Role::Owner) {
            return Err((
                "newcomerRole",
                "Not everybody can become an owner. Choose another role, or give it to a group.",
            ));
        }
        Ok(self)
    }

    /// How long a session lasts that the provider starts, when others last
    /// `longest`.
    pub(in crate::auth) fn lifetime(&self, longest: i64) -> i64 {
        match self.ask_again_hours {
            0 => longest,
            hours => longest.min(i64::from(hours) * HOUR_MS),
        }
    }

    /// Whether the groups give the same roles as they do under `other`.
    pub(in crate::auth) fn same_groups(&self, other: &Self) -> bool {
        self.groups == other.groups
            && (self.groups.is_empty() || self.groups_claim == other.groups_claim)
    }

    /// The `scope` parameter.
    pub(in crate::auth) fn scope(&self) -> String {
        format!("openid email profile {}", self.scopes)
            .trim_end()
            .to_owned()
    }

    fn has_domain(&self, email: &str) -> bool {
        let domain = email.rsplit_once('@').map(|(_, domain)| domain);
        domain.is_some_and(|domain| self.is_our_domain(domain))
    }

    fn is_our_domain(&self, domain: &str) -> bool {
        self.domains.iter().any(|d| d.eq_ignore_ascii_case(domain))
    }

    /// Whether this person belongs to the team, as far as the domains say.
    fn is_ours(&self, issuer: &str, claims: &Map<String, Value>, email: Option<&str>) -> bool {
        if self.domains.is_empty() {
            return !is_public(issuer);
        }
        // Google names the organisation an account belongs to. A private
        // account can have a company address too, long after its owner left.
        match text(claims, "hd") {
            Some(domain) => self.is_our_domain(domain),
            None if issuer == GOOGLE => false,
            None => email.is_some_and(|e| self.has_domain(e)),
        }
    }

    /// Whether the groups are needed and the token did not bring them.
    pub(in crate::auth) fn misses_groups(&self, claims: &Map<String, Value>) -> bool {
        !self.groups.is_empty() && find(claims, &self.groups_claim).is_none()
    }

    fn by_group(&self, claims: &Map<String, Value>) -> ByGroup {
        if self.groups.is_empty() {
            return ByGroup::Unused;
        }
        let names: Vec<&str> = match find(claims, &self.groups_claim) {
            Some(Value::Array(all)) => all.iter().filter_map(Value::as_str).collect(),
            Some(Value::String(one)) => vec![one],
            _ => vec![],
        };
        let theirs = self.groups.iter();
        let theirs = theirs.filter(|g| names.contains(&g.group.as_str()));
        let theirs: Vec<&GroupRole> = theirs.collect();
        // The role that may do the most comes first. Of the site's own the one
        // that stands first.
        let first = MOST_FIRST
            .into_iter()
            .find_map(|role| theirs.iter().find(|g| g.role == role));
        let Some(first) = first else {
            return ByGroup::Nothing;
        };
        let mut gives = first.gives();
        // Somebody in the groups of two branches works on both.
        if let Some(places) = &mut gives.places {
            let same = theirs.iter().filter(|g| g.role_id == first.role_id);
            for place in same.filter_map(|g| g.places.as_ref()).flatten() {
                if !places.contains(place) {
                    places.push(place.clone());
                }
            }
        }
        ByGroup::Role(gives)
    }

    /// Every role that these rules can give, to bring them in order against
    /// the roles and places there are.
    pub(in crate::auth) async fn check_roles(
        &mut self,
        conn: &mut SqliteConnection,
    ) -> Result<(), DbError> {
        for group in &mut self.groups {
            let (is, _) = group.gives().check_in(conn).await?;
            (group.role_id, group.places) = (is.role_id, is.places);
        }
        if let Some(is) = self.newcomer() {
            let (is, _) = is.check_in(conn).await?;
            (self.newcomer_role_id, self.newcomer_places) = (is.role_id, is.places);
        }
        Ok(())
    }

    fn newcomer(&self) -> Option<Given> {
        let (id, places) = (
            self.newcomer_role_id.as_ref(),
            self.newcomer_places.as_ref(),
        );
        self.newcomer_role.map(|role| given(role, id, places))
    }

    pub(in crate::auth) fn read(&self, issuer: &str, claims: &Map<String, Value>) -> Answer {
        let shown = text(claims, "email").and_then(crate::auth::handlers::clean_email);
        // One provider writes it as a word.
        let checked = matches!(claims.get("email_verified"), Some(Value::Bool(true)))
            || text(claims, "email_verified") == Some("true");
        let email = shown.clone().filter(|_| checked);
        let ours = self.is_ours(issuer, claims, email.as_deref());
        let by_group = self.by_group(claims);
        let newcomer = |ours: bool| match &by_group {
            _ if !self.create => None,
            ByGroup::Role(role) if ours || self.domains.is_empty() => Some(role.clone()),
            ByGroup::Role(_) => None,
            ByGroup::Nothing | ByGroup::Unused => self.newcomer().filter(|_| ours),
        };
        let expected = newcomer(ours);
        // Not known to be theirs, and that alone makes the difference.
        let would_be_ours = email.is_none()
            && issuer != GOOGLE
            && text(claims, "hd").is_none()
            && (self.domains.is_empty() || shown.as_deref().is_none_or(|e| self.has_domain(e)));
        let unconfirmed = would_be_ours && !self.domains.is_empty() && newcomer(true).is_some();
        let mut addresses: Vec<String> = ["email", "preferred_username", "upn"]
            .into_iter()
            .filter_map(|claim| address(text(claims, claim)?))
            .collect();
        addresses.sort_unstable();
        addresses.dedup();
        let name = ["name", "preferred_username"]
            .into_iter()
            .filter_map(|claim| text(claims, claim))
            .chain(shown.as_deref().and_then(|e| e.split('@').next()))
            .map(tidy)
            .find(|name| !name.is_empty())
            .unwrap_or_else(|| "Member".into());
        let strong = |v: &Value| matches!(v.as_str(), Some("mfa" | "ngcmfa" | "hwk" | "sc"));
        let said = claims.get("amr").and_then(Value::as_array);
        Answer {
            subject: text(claims, "sub").unwrap_or_default().to_owned(),
            match_email: self.match_email && ours,
            would_match: self.match_email && would_be_ours,
            second_step: self.second_step || said.is_some_and(|all| all.iter().any(strong)),
            email,
            shown,
            addresses,
            name,
            by_group,
            newcomer: expected,
            unconfirmed,
        }
    }
}

/// What a token says about a person, under the rules.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::auth) struct Answer {
    pub subject: String,
    pub email: Option<String>,
    pub shown: Option<String>,
    /// Some providers put it in the name for signing in, or in both.
    pub addresses: Vec<String>,
    pub name: String,
    pub by_group: ByGroup,
    pub newcomer: Option<Given>,
    /// The provider did not say whether it checked the address, and its
    /// domain would let them in.
    pub unconfirmed: bool,
    pub match_email: bool,
    pub would_match: bool,
    pub second_step: bool,
}

fn is_public(issuer: &str) -> bool {
    PUBLIC.contains(&issuer.trim_end_matches('/'))
}

/// One provider leaves the groups out when there are too many, and says so.
pub(in crate::auth) fn too_many_groups(claims: &Map<String, Value>, claim: &str) -> bool {
    let elsewhere = claims.get("_claim_names").and_then(Value::as_object);
    elsewhere.is_some_and(|names| names.contains_key(claim))
        || claims.get("hasgroups") == Some(&Value::Bool(true))
}

fn text<'a>(claims: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    claims.get(name).and_then(Value::as_str)
}

/// An address in the form it is compared in. More of them count than somebody
/// could choose for an account here: it only has to be the same one again.
fn address(raw: &str) -> Option<String> {
    let email = raw.trim().to_lowercase();
    let (local, domain) = email.rsplit_once('@')?;
    let odd = |c: char| c.is_whitespace() || c.is_control();
    let fits = !local.is_empty() && !domain.is_empty() && email.len() <= 320;
    (fits && !email.contains(odd)).then_some(email)
}

/// A claim by its name, or by a path such as `realm_access.roles`.
fn find<'a>(claims: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    claims.get(name).or_else(|| {
        let mut parts = name.split('.');
        let first = claims.get(parts.next()?)?;
        let mut deep = false;
        let found = parts.try_fold(first, |value, part| {
            deep = true;
            value.get(part)
        })?;
        deep.then_some(found)
    })
}

/// A name as accounts can have it, with room for a number behind it.
fn tidy(raw: &str) -> String {
    let plain: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let words: Vec<&str> = plain.split_whitespace().collect();
    let short: String = words.join(" ").chars().take(60).collect();
    short.trim_end().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gesso_core::roles::Access;
    use serde_json::json;

    const HERE: &str = "https://id.test";

    fn plain(role: Role) -> Given {
        given(role, None, None)
    }

    fn claims(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    fn rules(value: Value) -> Rules {
        serde_json::from_value::<Rules>(value)
            .unwrap()
            .check(HERE)
            .unwrap()
    }

    #[test]
    fn an_address_counts_only_when_the_provider_checked_it() {
        let r = rules(json!({}));
        for (verified, counts) in [
            (json!(true), true),
            (json!("true"), true),
            (json!(false), false),
            (json!("false"), false),
            (json!(1), false),
            (Value::Null, false),
        ] {
            let c = claims(
                json!({ "sub": "1", "email": "Ann@Example.com", "email_verified": verified }),
            );
            let a = r.read(HERE, &c);
            assert_eq!(a.shown.as_deref(), Some("ann@example.com"));
            assert_eq!(a.email.is_some(), counts, "{verified}");
        }
        let c = claims(json!({ "sub": "1", "email": "a@b\r\nc.com", "email_verified": true }));
        assert_eq!(r.read(HERE, &c).shown, None);
    }

    #[test]
    fn the_group_with_the_most_rights_wins() {
        let r = rules(json!({ "groups": [
            { "group": "readers", "role": "viewer" }, { "group": "staff", "role": "editor" },
            { "group": "Bosses", "role": "owner" },
        ]}));
        let role = |groups: Value| {
            r.read(HERE, &claims(json!({ "sub": "1", "groups": groups })))
                .by_group
        };
        assert_eq!(
            role(json!(["readers", "staff"])),
            ByGroup::Role(plain(Role::Editor))
        );
        assert_eq!(role(json!("Bosses")), ByGroup::Role(plain(Role::Owner)));
        for none in [
            json!([]),
            json!(["bosses", "staf"]),
            json!({ "staff": 1 }),
            Value::Null,
        ] {
            assert_eq!(role(none.clone()), ByGroup::Nothing, "{none}");
        }
        assert_eq!(
            rules(json!({}))
                .read(HERE, &claims(json!({"sub": "1"})))
                .by_group,
            ByGroup::Unused
        );
    }

    #[test]
    fn a_group_can_give_a_role_of_ones_own() {
        let at = |at: &str| json!([{ "kind": "folder", "at": at }]);
        let r = rules(json!({ "groups": [
            { "group": "all", "role": "viewer" },
            { "group": "austin", "role": "custom", "roleId": "r1", "places": at("austin") },
            { "group": "boston", "role": "custom", "roleId": "r1", "places": at("boston") },
            { "group": "press", "role": "custom", "roleId": "r2" },
            { "group": "bosses", "role": "owner" },
        ]}));
        let of = |groups: Value| {
            let who = claims(json!({ "sub": "1", "groups": groups }));
            match r.read(HERE, &who).by_group {
                ByGroup::Role(given) => serde_json::to_value(given).unwrap(),
                other => panic!("{other:?}"),
            }
        };
        let two =
            json!([{ "kind": "folder", "at": "austin" }, { "kind": "folder", "at": "boston" }]);
        for (groups, id, places) in [
            (json!(["all", "austin"]), json!("r1"), at("austin")),
            (json!(["boston", "press", "austin"]), json!("r1"), two),
            (json!(["press", "all"]), json!("r2"), Value::Null),
            (
                json!(["press", "austin", "bosses"]),
                Value::Null,
                Value::Null,
            ),
        ] {
            let is = of(groups.clone());
            assert_eq!((&is["roleId"], &is["places"]), (&id, &places), "{groups}");
        }
    }

    #[test]
    fn groups_can_sit_deeper_or_under_a_name_with_dots() {
        let deep =
            json!({ "sub": "1", "realm_access": { "roles": ["a"] }, "https://x.test/g": ["b"] });
        for (claim, group) in [("realm_access.roles", "a"), ("https://x.test/g", "b")] {
            let r = rules(
                json!({ "groupsClaim": claim, "groups": [{ "group": group, "role": "viewer" }] }),
            );
            assert_eq!(
                r.read(HERE, &claims(deep.clone())).by_group,
                ByGroup::Role(plain(Role::Viewer))
            );
        }
        let c = claims(deep);
        assert!(find(&c, "realm_access.none").is_none() && find(&c, "none.roles").is_none());
    }

    #[test]
    fn newcomers_need_a_rule_that_lets_them_in() {
        let who =
            json!({ "sub": "1", "email": "a@team.test", "email_verified": true, "groups": ["g"] });
        let newcomer = |r: Value, who: &Value| rules(r).read(HERE, &claims(who.clone())).newcomer;
        assert_eq!(newcomer(json!({ "newcomerRole": "viewer" }), &who), None);
        assert_eq!(newcomer(json!({ "create": true }), &who), None);
        let open = json!({ "create": true, "newcomerRole": "viewer" });
        assert_eq!(newcomer(open, &who), Some(plain(Role::Viewer)));
        let team = |d: &str| json!({ "create": true, "newcomerRole": "viewer", "domains": [d] });
        assert_eq!(
            newcomer(team("@Team.test"), &who),
            Some(plain(Role::Viewer))
        );
        for other in ["test", "eam.test", "x.team.test"] {
            if other.contains('.') {
                assert_eq!(newcomer(team(other), &who), None, "{other}");
            }
        }
        let mut unchecked = who.clone();
        unchecked["email_verified"] = json!(false);
        assert_eq!(newcomer(team("team.test"), &unchecked), None);
        let grouped = json!({ "create": true, "domains": ["x.test"], "groups": [{ "group": "g", "role": "editor" }] });
        assert_eq!(newcomer(grouped, &who), None, "domains hold for groups too");
    }

    #[test]
    fn an_address_nobody_confirmed_is_a_reason_of_its_own() {
        let open = json!({ "create": true, "newcomerRole": "viewer", "domains": ["team.test"] });
        let read = |r: &Value, who: Value| {
            let a = rules(r.clone()).read(HERE, &claims(who));
            (a.newcomer, a.unconfirmed)
        };
        let mut who = json!({ "sub": "1", "email": "a@team.test" });
        assert_eq!(read(&open, who.clone()), (None, true));
        assert_eq!(read(&open, json!({ "sub": "1" })), (None, true));
        who["email_verified"] = json!(true);
        let viewer = Some(Given::plain(Access::of(Role::Viewer, false)));
        assert_eq!(read(&open, who.clone()), (viewer, false));
        // Somebody of another domain is not told to have it confirmed, and
        // neither is anybody whom the address would not let in.
        let other = json!({ "sub": "1", "email": "a@other.test" });
        assert_eq!(read(&open, other.clone()), (None, false));
        assert_eq!(read(&json!({}), other.clone()), (None, false));
        // Connecting by address keeps nobody out by itself: whether there is
        // an account with the address is decided where the accounts are.
        let matching = rules(json!({ "matchEmail": true })).read(HERE, &claims(other));
        assert!(matching.would_match && matching.email.is_none() && !matching.unconfirmed);
        let grouped = json!({ "create": true, "domains": ["team.test"],
            "groups": [{ "group": "g", "role": "editor" }] });
        let mut who = json!({ "sub": "1", "email": "a@team.test", "groups": [] });
        assert_eq!(read(&grouped, who.clone()), (None, false));
        who["groups"] = json!(["g"]);
        assert_eq!(read(&grouped, who), (None, true));
    }

    #[test]
    fn sessions_from_the_provider_end_sooner_but_never_later() {
        const HOUR: i64 = 3_600_000;
        let life = |r: Value| rules(r).lifetime(100 * HOUR);
        assert_eq!(life(json!({})), 12 * HOUR);
        assert_eq!(life(json!({ "askAgainHours": 0 })), 100 * HOUR);
        assert_eq!(life(json!({ "askAgainHours": 168 })), 100 * HOUR);
        let long: Rules = serde_json::from_value(json!({ "askAgainHours": 2161 })).unwrap();
        assert_eq!(long.check(HERE).unwrap_err().0, "askAgainHours");
    }

    #[test]
    fn a_provider_open_to_all_needs_domains_and_the_organisation() {
        let open = Rules {
            create: true,
            newcomer_role: Some(Role::Viewer),
            ..Rules::default()
        };
        let matching = Rules {
            match_email: true,
            ..Rules::default()
        };
        for r in [&open, &matching] {
            for issuer in [GOOGLE, "https://accounts.google.com/", "https://gitlab.com"] {
                assert_eq!(r.clone().check(issuer).unwrap_err().0, "domains");
            }
        }
        let r = Rules {
            domains: vec!["team.test".into()],
            ..open
        }
        .check(GOOGLE)
        .unwrap();
        let mut who = json!({ "sub": "1", "email": "a@team.test", "email_verified": true });
        assert_eq!(
            r.read(GOOGLE, &claims(who.clone())).newcomer,
            None,
            "a private account"
        );
        who["hd"] = json!("other.test");
        assert_eq!(r.read(GOOGLE, &claims(who.clone())).newcomer, None);
        who["hd"] = json!("team.test");
        assert_eq!(
            r.read(GOOGLE, &claims(who)).newcomer,
            Some(plain(Role::Viewer))
        );
    }

    #[test]
    fn settings_that_make_no_sense_are_refused() {
        for (field, bad) in [
            ("scopes", json!({ "scopes": "a\u{7}b" })),
            (
                "groups",
                json!({ "groups": [{ "group": " ", "role": "viewer" }] }),
            ),
            ("domains", json!({ "domains": ["example"] })),
            ("domains", json!({ "domains": ["a b.com"] })),
            (
                "newcomerRole",
                json!({ "create": true, "newcomerRole": "owner" }),
            ),
        ] {
            let r: Rules = serde_json::from_value(bad).unwrap();
            assert_eq!(r.check(HERE).unwrap_err().0, field);
        }
    }

    #[test]
    fn names_fit_an_account() {
        let name = |c: Value| rules(json!({})).read(HERE, &claims(c)).name;
        assert_eq!(name(json!({ "name": "  Ann \n Lee " })), "Ann Lee");
        assert_eq!(
            name(json!({ "name": "", "preferred_username": "ann" })),
            "ann"
        );
        assert_eq!(name(json!({ "email": "bo@x.test" })), "bo");
        assert_eq!(name(json!({})), "Member");
        assert_eq!(name(json!({ "name": "x".repeat(500) })).len(), 60);
    }

    #[test]
    fn a_second_step_is_believed_when_the_provider_says_so() {
        let step = |r: Value, amr: Value| {
            rules(r)
                .read(HERE, &claims(json!({ "sub": "1", "amr": amr })))
                .second_step
        };
        assert!(step(json!({}), json!(["pwd", "mfa"])));
        assert!(!step(json!({}), json!(["pwd"])) && !step(json!({}), json!("mfa")));
        assert!(step(json!({ "secondStep": true }), Value::Null));
    }
}
