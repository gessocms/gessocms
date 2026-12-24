//! The names of a site theme: colours, type sizes, spaces and corners, and the
//! text and button styles made from them.
//!
//! A block refers to a name with `var(--site-...)`, or wears a style through
//! its `look`. So a value changed here changes everywhere. Every site has the
//! names of `design.json`; it stores only what it changed or added.

use crate::blocks::{is_name, Looks};
use crate::css::{normalize_style_key, sanitize_css, sanitize_style};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

const MAX_NAMES: usize = 40;
const MAX_LABEL: usize = 40;
/// Colours that the owner picks in the theme itself.
const PICKED: &[&str] = &["ink", "paper", "accent"];

/// The kinds of name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    Color,
    Type,
    Space,
    Radius,
}

impl Group {
    pub const ALL: [Self; 4] = [Self::Color, Self::Type, Self::Space, Self::Radius];

    /// As in `styles.json`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Color => "color",
            Self::Type => "type",
            Self::Space => "space",
            Self::Radius => "radius",
        }
    }

    /// A property that takes every value of the group.
    #[must_use]
    pub fn property(self) -> &'static str {
        match self {
            Self::Color => "color",
            Self::Type => "font-size",
            Self::Space => "padding-top",
            Self::Radius => "border-radius",
        }
    }

    /// The custom property behind a name, without `var()`.
    #[must_use]
    pub fn variable(self, id: &str) -> String {
        match self {
            Self::Color if is_built_in(self, id) => format!("--site-{id}"),
            Self::Color => format!("--site-c-{id}"),
            Self::Type => format!("--site-text-{id}"),
            Self::Space => format!("--site-space-{id}"),
            Self::Radius => format!("--site-radius-{id}"),
        }
    }
}

/// A name and its value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    /// Never changes, so blocks can be found again after a new `name`.
    pub id: String,
    pub name: String,
    /// Absent for a colour that is worked out from the theme.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Keys of a later version, such as `dark`. See [`Design::check`].
    #[serde(flatten)]
    pub later: Map<String, Value>,
}

/// A text or button style.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Look {
    pub id: String,
    pub name: String,
    /// Like the style of a block, with the same keys.
    pub style: BTreeMap<String, String>,
    #[serde(flatten)]
    pub later: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Design {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<Named>,
    #[serde(rename = "type", skip_serializing_if = "Vec::is_empty")]
    pub sizes: Vec<Named>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub space: Vec<Named>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub radius: Vec<Named>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub text: Vec<Look>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<Look>,
    #[serde(flatten)]
    pub later: Map<String, Value>,
}

static BUILT_IN: LazyLock<Design> = LazyLock::new(|| {
    serde_json::from_str(include_str!("design.json")).expect("design.json lists the built-in names")
});

fn is_built_in(group: Group, id: &str) -> bool {
    BUILT_IN.names(group).iter().any(|n| n.id == id)
}

impl Design {
    /// The names every site starts with.
    #[must_use]
    pub fn built_in() -> &'static Self {
        &BUILT_IN
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    #[must_use]
    pub fn names(&self, group: Group) -> &[Named] {
        match group {
            Group::Color => &self.colors,
            Group::Type => &self.sizes,
            Group::Space => &self.space,
            Group::Radius => &self.radius,
        }
    }

    #[must_use]
    pub fn looks(&self, family: Looks) -> &[Look] {
        match family {
            Looks::Text => &self.text,
            Looks::Button => &self.buttons,
        }
    }

    /// The names of the site in the order they are offered: the built-in ones
    /// with their changes, then its own.
    #[must_use]
    pub fn all_names(&self, group: Group) -> Vec<&Named> {
        merged(BUILT_IN.names(group), self.names(group), |n| &n.id)
    }

    #[must_use]
    pub fn all_looks(&self, family: Looks) -> Vec<&Look> {
        merged(BUILT_IN.looks(family), self.looks(family), |l| &l.id)
    }

    #[must_use]
    pub fn look(&self, family: Looks, id: &str) -> Option<&Look> {
        let mut looks = self.looks(family).iter().chain(BUILT_IN.looks(family));
        looks.find(|look| look.id == id)
    }

    /// What a custom property of this site means, or `None` when it has no such
    /// name.
    #[must_use]
    pub fn names_variable(&self, variable: &str) -> bool {
        variable == "--site-gutter"
            || Group::ALL.iter().any(|group| {
                let mut names = self.all_names(*group).into_iter();
                names.any(|n| group.variable(&n.id) == variable)
            })
    }

    /// The name behind a custom property of this site.
    fn label_of(&self, variable: &str) -> Option<&str> {
        Group::ALL.iter().find_map(|group| {
            let mut names = self.all_names(*group).into_iter();
            let found = names.find(|n| group.variable(&n.id) == variable)?;
            Some(found.name.as_str())
        })
    }

    /// Whether this may replace `previous`. The error is a sentence for the
    /// person who made the change.
    ///
    /// Keys this version does not know, such as a value for dark mode, are kept
    /// where they are and cannot be added or changed.
    pub fn check(&self, previous: &Self) -> Result<(), String> {
        const LATER: &str = "This version of Gesso does not know one of the settings.";
        if self.later != previous.later {
            return Err(LATER.into());
        }
        for group in Group::ALL {
            let names = self.names(group);
            check_ids(names.iter().map(|n| (n.id.as_str(), n.name.as_str())))?;
            for n in names {
                let was = previous.names(group).iter().find(|p| p.id == n.id);
                if n.later != was.map(|p| p.later.clone()).unwrap_or_default() {
                    return Err(LATER.into());
                }
                let picked = group == Group::Color && PICKED.contains(&n.id.as_str());
                match &n.value {
                    Some(_) if picked => {
                        return Err(format!("Choose \"{}\" in the theme.", n.name));
                    }
                    Some(value) if !is_plain(group, value) => {
                        return Err(format!("\"{value}\" is no value for \"{}\".", n.name));
                    }
                    None if group != Group::Color || !is_built_in(group, &n.id) => {
                        return Err(format!("\"{}\" has no value.", n.name));
                    }
                    _ => {}
                }
            }
        }
        for family in [Looks::Text, Looks::Button] {
            let looks = self.looks(family);
            check_ids(looks.iter().map(|l| (l.id.as_str(), l.name.as_str())))?;
            let other = match family {
                Looks::Text => Looks::Button,
                Looks::Button => Looks::Text,
            };
            for look in looks {
                // A block says only the id, so one id cannot mean both.
                if self.look(other, &look.id).is_some() {
                    return Err(format!("\"{}\" cannot be used as an id.", look.id));
                }
                let was = previous.looks(family).iter().find(|p| p.id == look.id);
                if look.later != was.map(|p| p.later.clone()).unwrap_or_default() {
                    return Err(LATER.into());
                }
                for (key, value) in &look.style {
                    let kept = was.is_some_and(|was| was.style.get(key) == Some(value));
                    let known = normalize_style_key(key).as_deref() == Some(key);
                    if !kept && !(known && sanitize_style(key, value).is_some()) {
                        return Err(format!("\"{}\" cannot have {key}: {value}.", look.name));
                    }
                    if let Some(name) = self.unknown_name(value) {
                        let called = previous.label_of(name).unwrap_or(name);
                        return Err(format!(
                            "\"{}\" uses \"{called}\", which is gone. Choose something else there first.",
                            look.name
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    /// The first name in a style value that this site does not have.
    #[must_use]
    pub fn unknown_name<'a>(&self, value: &'a str) -> Option<&'a str> {
        variables(value).find(|name| !self.names_variable(name))
    }

    /// Ids that `self` has and `next` has not, by what a page would hold.
    #[must_use]
    pub fn dropped(&self, next: &Self) -> Vec<Used> {
        let mut out = Vec::new();
        for group in Group::ALL {
            let left: HashSet<&str> = next.all_names(group).iter().map(|n| &*n.id).collect();
            let gone = self.names(group).iter().filter(|n| !left.contains(&*n.id));
            out.extend(gone.map(|n| Used::Variable(group.variable(&n.id), n.name.clone())));
        }
        for family in [Looks::Text, Looks::Button] {
            let left: HashSet<&str> = next.all_looks(family).iter().map(|l| &*l.id).collect();
            let gone = self.looks(family).iter().filter(|l| !left.contains(&*l.id));
            out.extend(gone.map(|l| Used::Look(family, l.id.clone(), l.name.clone())));
        }
        out
    }

    /// Take over from `from` what `keep` names, and the names that these
    /// styles refer to.
    pub fn take(&mut self, from: &Self, keep: &[Used]) {
        let mut variables: Vec<String> = Vec::new();
        for used in keep {
            match used {
                Used::Variable(variable, _) => variables.push(variable.clone()),
                Used::Look(family, id, _) => {
                    let looks = match family {
                        Looks::Text => &mut self.text,
                        Looks::Button => &mut self.buttons,
                    };
                    let Some(look) = from.looks(*family).iter().find(|l| l.id == *id) else {
                        continue;
                    };
                    let refers = look.style.values().flat_map(|css| self::variables(css));
                    variables.extend(refers.map(str::to_owned));
                    looks.push(look.clone());
                }
            }
        }
        for group in Group::ALL {
            for name in from.names(group) {
                let variable = group.variable(&name.id);
                if variables.contains(&variable) && !self.names_variable(&variable) {
                    match group {
                        Group::Color => &mut self.colors,
                        Group::Type => &mut self.sizes,
                        Group::Space => &mut self.space,
                        Group::Radius => &mut self.radius,
                    }
                    .push(name.clone());
                }
            }
        }
    }
}

/// A name as a page refers to it, and what people call it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Used {
    Variable(String, String),
    Look(Looks, String, String),
}

/// `own` in the places of `built_in`, and what is left of it after them.
fn merged<'a, T>(built_in: &'a [T], own: &'a [T], id: fn(&T) -> &String) -> Vec<&'a T> {
    let find = |of: &T| own.iter().find(|o| id(o) == id(of));
    let changed = built_in.iter().map(|b| find(b).unwrap_or(b));
    let added = own
        .iter()
        .filter(|o| !built_in.iter().any(|b| id(b) == id(o)));
    changed.chain(added).collect()
}

fn check_ids<'a>(names: impl Iterator<Item = (&'a str, &'a str)>) -> Result<(), String> {
    let mut seen = HashSet::new();
    let mut count = 0;
    for (id, name) in names {
        count += 1;
        if !is_name(id) || !seen.insert(id) {
            return Err(format!("\"{id}\" cannot be used as an id."));
        }
        let length = name.chars().count();
        if name.trim().is_empty() || length > MAX_LABEL || name.chars().any(char::is_control) {
            return Err(format!("A name has 1 to {MAX_LABEL} characters."));
        }
    }
    if count > MAX_NAMES {
        return Err(format!("A site can have {MAX_NAMES} of a kind."));
    }
    Ok(())
}

/// A value of its own, not another name.
fn is_plain(group: Group, value: &str) -> bool {
    let one = !value.contains("var(") && !value.trim().contains(' ');
    let function = value.contains('(');
    (one || function && !value.contains("var("))
        && sanitize_css(group.property(), value).is_some()
        && !matches!(
            value.trim(),
            "auto" | "none" | "inherit" | "initial" | "unset"
        )
}

/// The custom properties of a theme that a text of CSS refers to. Browsers take
/// `VAR(` for `var(`, but every name as it is written.
pub fn variables(css: &str) -> impl Iterator<Item = &str> {
    let is_var = |at: usize| {
        let word = css.get(at.wrapping_sub(3)..at);
        word.is_some_and(|word| word.eq_ignore_ascii_case("var"))
    };
    let opens = css.match_indices('(').filter(move |(at, _)| is_var(*at));
    opens.filter_map(|(at, _)| {
        let rest = css[at + 1..].trim_start();
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .unwrap_or(rest.len());
        let name = &rest[..end];
        let start = name.get(..7).unwrap_or_default();
        start.eq_ignore_ascii_case("--site-").then_some(name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn design(value: Value) -> Design {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn the_built_in_names_are_valid() {
        let all = Design::built_in();
        assert_eq!(all.check(&Design::default()), Ok(()));
        for family in [Looks::Text, Looks::Button] {
            for look in all.looks(family) {
                for key in look.style.keys() {
                    let state = !crate::css::Key::split(key).state.is_empty();
                    assert!(!state || family == Looks::Button, "{}", look.id);
                }
            }
        }
    }

    #[test]
    fn a_site_stores_only_its_changes() {
        let own = design(json!({
            "type": [{"id": "normal", "name": "Normal", "value": "18px"},
                     {"id": "note", "name": "Notes", "value": "clamp(12px, 2vw, 15px)"}],
            "colors": [{"id": "sand", "name": "Sand", "value": "#eeddcc"}],
        }));
        assert_eq!(own.check(&Design::default()), Ok(()));
        let ids: Vec<&str> = own.all_names(Group::Type).iter().map(|n| &*n.id).collect();
        assert_eq!(
            ids,
            [
                "small",
                "normal",
                "lead",
                "heading-s",
                "heading-m",
                "heading-l",
                "note"
            ]
        );
        assert_eq!(own.all_names(Group::Type)[1].value.as_deref(), Some("18px"));
        assert!(own.names_variable("--site-c-sand") && own.names_variable("--site-ink"));
        assert_eq!(
            own.unknown_name("1px solid var(--site-c-mud)"),
            Some("--site-c-mud")
        );
        for gone in [
            "VAR(--site-c-mud)",
            "var( --site-c-mud )",
            "calc(1px + Var(--site-c-mud, 2px))",
        ] {
            assert_eq!(own.unknown_name(gone), Some("--site-c-mud"), "{gone}");
        }
        assert_eq!(
            own.unknown_name("var(--SITE-c-sand)"),
            Some("--SITE-c-sand"),
            "a browser tells them apart"
        );
        assert_eq!(
            own.dropped(&Design::default()),
            [
                Used::Variable("--site-c-sand".into(), "Sand".into()),
                Used::Variable("--site-text-note".into(), "Notes".into())
            ]
        );
    }

    #[test]
    fn what_is_taken_over_brings_the_names_it_refers_to() {
        let now = design(json!({
            "space": [{"id": "wide", "name": "Wide", "value": "96px"},
                      {"id": "far", "name": "Far", "value": "128px"}],
            "colors": [{"id": "sand", "name": "Sand", "value": "#ffeecc", "dark": "#332211"}],
            "buttons": [{"id": "soft", "name": "Soft",
                         "style": {"padding": "var(--site-space-wide)", "color": "var(--site-c-sand)"}}],
        }));
        let mut was = design(json!({"space": [{"id": "s", "name": "Tight", "value": "4px"}]}));
        let gone = now.dropped(&was);
        assert_eq!(gone.len(), 4);
        let looks: Vec<Used> = gone
            .into_iter()
            .filter(|used| matches!(used, Used::Look(..)))
            .collect();
        was.take(&now, &looks);
        assert_eq!(was.buttons, now.buttons);
        assert_eq!(was.colors, now.colors, "with the value of a later version");
        let space: Vec<&str> = was.space.iter().map(|n| &*n.id).collect();
        assert_eq!(space, ["s", "wide"]);
        assert_eq!(was.check(&now), Ok(()));
    }

    #[test]
    fn what_does_not_fit_is_refused_in_words() {
        for (value, why) in [
            (
                json!({"type": [{"id": "x", "name": "X", "value": "red"}]}),
                "no value for",
            ),
            (
                json!({"space": [{"id": "x", "name": "X", "value": "1px 2px"}]}),
                "no value for",
            ),
            (
                json!({"colors": [{"id": "x", "name": "X", "value": "var(--site-ink)"}]}),
                "no value for",
            ),
            (
                json!({"colors": [{"id": "x", "name": "X"}]}),
                "has no value",
            ),
            (
                json!({"colors": [{"id": "ink", "name": "Text", "value": "#000000"}]}),
                "in the theme",
            ),
            (
                json!({"colors": [{"id": "X y", "name": "X", "value": "#000000"}]}),
                "as an id",
            ),
            (
                json!({"radius": [{"id": "x", "name": " ", "value": "4px"}]}),
                "characters",
            ),
            (
                json!({"text": [{"id": "x", "name": "X", "style": {"color": "url(x)"}}]}),
                "cannot have",
            ),
            (
                json!({"text": [{"id": "x", "name": "X", "style": {"color": "var(--site-c-mud)"}}]}),
                "which is gone",
            ),
            (
                json!({"buttons": [{"id": "x", "name": "X", "style": {"disabled:color": "#fff"}}]}),
                "cannot have",
            ),
        ] {
            let refused = design(value.clone()).check(&Design::default()).unwrap_err();
            assert!(refused.contains(why), "{value}: {refused}");
        }
    }

    /// Dark values, more states and new settings arrive in a later version. A
    /// site that has them keeps them through an edit made without knowing them.
    #[test]
    fn settings_of_a_later_version_are_kept_and_cannot_be_written() {
        let stored = json!({
            "colors": [{"id": "sand", "name": "Sand", "value": "#eeddcc", "dark": "#332211"}],
            "buttons": [{"id": "main", "name": "Main", "ease": "fast",
                         "style": {"color": "#ffffff", "disabled:opacity": "0.5"}}],
            "shadows": [{"id": "soft", "name": "Soft", "value": "0 1px 2px"}],
        });
        let previous = design(stored.clone());
        assert_eq!(json!(previous), stored);
        let mut next = previous.clone();
        next.colors[0].name = "Beach".into();
        assert_eq!(next.check(&previous), Ok(()));
        assert!(next.check(&Design::default()).is_err());
        next.colors[0].later.insert("dark".into(), json!("#000000"));
        assert!(next.check(&previous).unwrap_err().contains("does not know"));
    }
}
