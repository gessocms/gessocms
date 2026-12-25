//! The names of a site theme: colours, type sizes, spaces and so on, and the
//! text, button and block styles made from them.
//!
//! A block refers to a name with `var(--site-...)`, or wears a style through
//! its `look` or `classes`. So a value changed here changes everywhere. Every site has the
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
    Shadow,
    Width,
    Font,
    Weight,
    Line,
    Gradient,
}

impl Group {
    pub const ALL: [Self; 10] = [
        Self::Color,
        Self::Type,
        Self::Space,
        Self::Radius,
        Self::Shadow,
        Self::Width,
        Self::Font,
        Self::Weight,
        Self::Line,
        Self::Gradient,
    ];

    /// As in `styles.json`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Color => "color",
            Self::Type => "type",
            Self::Space => "space",
            Self::Radius => "radius",
            Self::Shadow => "shadow",
            Self::Width => "width",
            Self::Font => "font",
            Self::Weight => "weight",
            Self::Line => "line",
            Self::Gradient => "gradient",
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
            Self::Shadow => "box-shadow",
            Self::Width => "max-width",
            Self::Font => "font-family",
            Self::Weight => "font-weight",
            Self::Line => "line-height",
            Self::Gradient => "background-image",
        }
    }

    /// The custom property behind a name, without `var()`.
    #[must_use]
    pub fn variable(self, id: &str) -> String {
        match self {
            Self::Color if is_built_in(self, id) => format!("--site-{id}"),
            Self::Color => format!("--site-c-{id}"),
            Self::Type => format!("--site-text-{id}"),
            other => format!("--site-{}-{id}", other.as_str()),
        }
    }
}

/// Whether visitors see the site in dark colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dark {
    /// As their device is set.
    Device,
    /// As their device is set, until they choose on the site.
    Choice,
}

/// A name and its value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    /// Never changes, so blocks can be found again after a new `name`.
    pub id: String,
    pub name: String,
    /// Absent for a built-in name that is only called differently, and for a colour
    /// that is worked out from the theme. See [`Design::value`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// Of a colour, in dark mode. Worked out from the theme when it is absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark: Option<String>,
    /// Keys of a later version. See [`Design::check`].
    #[serde(flatten)]
    pub later: Map<String, Value>,
}

/// A text, button or block style.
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dark: Option<Dark>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<Named>,
    #[serde(rename = "type", skip_serializing_if = "Vec::is_empty")]
    pub sizes: Vec<Named>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub space: Vec<Named>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub radius: Vec<Named>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shadow: Vec<Named>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub width: Vec<Named>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub font: Vec<Named>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub weight: Vec<Named>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub line: Vec<Named>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub gradient: Vec<Named>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub text: Vec<Look>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub buttons: Vec<Look>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub classes: Vec<Look>,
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
            Group::Shadow => &self.shadow,
            Group::Width => &self.width,
            Group::Font => &self.font,
            Group::Weight => &self.weight,
            Group::Line => &self.line,
            Group::Gradient => &self.gradient,
        }
    }

    pub fn names_mut(&mut self, group: Group) -> &mut Vec<Named> {
        match group {
            Group::Color => &mut self.colors,
            Group::Type => &mut self.sizes,
            Group::Space => &mut self.space,
            Group::Radius => &mut self.radius,
            Group::Shadow => &mut self.shadow,
            Group::Width => &mut self.width,
            Group::Font => &mut self.font,
            Group::Weight => &mut self.weight,
            Group::Line => &mut self.line,
            Group::Gradient => &mut self.gradient,
        }
    }

    #[must_use]
    pub fn looks(&self, family: Looks) -> &[Look] {
        match family {
            Looks::Text => &self.text,
            Looks::Button => &self.buttons,
            Looks::Block => &self.classes,
        }
    }

    pub fn looks_mut(&mut self, family: Looks) -> &mut Vec<Look> {
        match family {
            Looks::Text => &mut self.text,
            Looks::Button => &mut self.buttons,
            Looks::Block => &mut self.classes,
        }
    }

    /// The names of the site in the order they are offered: the built-in ones
    /// with their changes, then its own.
    #[must_use]
    pub fn all_names(&self, group: Group) -> Vec<&Named> {
        merged(BUILT_IN.names(group), self.names(group), |n| &n.id)
    }

    /// The value a site gives a name, or the one every site starts with.
    #[must_use]
    pub fn value(&self, group: Group, id: &str) -> Option<&str> {
        let names = self.names(group).iter().chain(BUILT_IN.names(group));
        names
            .filter(|n| n.id == id)
            .find_map(|n| n.value.as_deref())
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
                    Some(value) => self.known(value, &n.name, previous)?,
                    None if !is_built_in(group, &n.id) => {
                        return Err(format!("\"{}\" has no value.", n.name));
                    }
                    _ => {}
                }
                if let Some(dark) = &n.dark {
                    if group != Group::Color || !is_plain(group, dark) {
                        return Err(format!("\"{dark}\" is no dark value for \"{}\".", n.name));
                    }
                }
            }
        }
        for family in Looks::ALL {
            let looks = self.looks(family);
            check_ids(looks.iter().map(|l| (l.id.as_str(), l.name.as_str())))?;
            // A block says only the id of its look, so one id cannot mean both.
            // Its block styles stand elsewhere.
            let other = match family {
                Looks::Text => Some(Looks::Button),
                Looks::Button => Some(Looks::Text),
                Looks::Block => None,
            };
            for look in looks {
                if other.is_some_and(|other| self.look(other, &look.id).is_some()) {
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
                    self.known(value, &look.name, previous)?;
                }
            }
        }
        Ok(())
    }

    /// Whether every name in `value` is there. `user` is what holds the value.
    fn known(&self, value: &str, user: &str, previous: &Self) -> Result<(), String> {
        let Some(name) = self.unknown_name(value) else {
            return Ok(());
        };
        let called = previous.label_of(name).unwrap_or(name);
        Err(format!(
            "\"{user}\" uses \"{called}\", which is gone. Choose something else there first."
        ))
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
        for family in Looks::ALL {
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
                    let Some(look) = from.looks(*family).iter().find(|l| l.id == *id) else {
                        continue;
                    };
                    let refers = look.style.values().flat_map(|css| self::variables(css));
                    variables.extend(refers.map(str::to_owned));
                    self.looks_mut(*family).push(look.clone());
                }
            }
        }
        // A gradient or a shadow refers to colours.
        let used = |group: Group, name: &Named| variables.contains(&group.variable(&name.id));
        let values = Group::ALL.iter().flat_map(|group| {
            let names = from.names(*group).iter();
            names.filter(|n| used(*group, n))
        });
        let refers = values.flat_map(|n| self::variables(n.value.as_deref().unwrap_or_default()));
        let colors: Vec<String> = refers.map(str::to_owned).collect();
        variables.extend(colors);
        for group in Group::ALL {
            for name in from.names(group) {
                let variable = group.variable(&name.id);
                if variables.contains(&variable) && !self.names_variable(&variable) {
                    self.names_mut(group).push(name.clone());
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

/// A value of its own. Only a gradient or a shadow may refer to a name, and
/// then to a colour.
fn is_plain(group: Group, value: &str) -> bool {
    let value = value.trim();
    let mixed = matches!(group, Group::Gradient | Group::Shadow);
    let is_color = |name: &str| {
        let id = name.strip_prefix("--site-").unwrap_or_default();
        is_built_in(Group::Color, id) || id.starts_with("c-")
    };
    let lower = value.to_ascii_lowercase();
    let refers = lower.contains("var(");
    if refers && !(mixed && !lower.starts_with("var(") && variables(value).all(is_color)) {
        return false;
    }
    let one = mixed || group == Group::Font || !value.contains(' ') || value.contains('(');
    let fits = group != Group::Gradient || lower.contains("-gradient(");
    one && fits
        && sanitize_css(group.property(), value).is_some()
        && !matches!(
            &*lower,
            "auto" | "none" | "inherit" | "initial" | "unset" | "normal" | "bold"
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
        for family in Looks::ALL {
            for look in all.looks(family) {
                for key in look.style.keys() {
                    let state = crate::css::Key::split(key).state.is_some();
                    assert!(!state || family == Looks::Button, "{}", look.id);
                }
            }
        }
    }

    #[test]
    fn a_name_that_every_site_has_takes_another_one() {
        let own = design(json!({
            "colors": [{"id": "ink", "name": "Night"}],
            "shadow": [{"id": "m", "name": "Lifted"}],
        }));
        assert_eq!(own.check(&Design::default()), Ok(()));
        let ink = own.all_names(Group::Color)[0];
        assert_eq!((&*ink.id, &*ink.name), ("ink", "Night"));
        assert!(own.names_variable("--site-ink"), "blocks still find it");
        let plain = Design::built_in().value(Group::Shadow, "m");
        assert!(plain.is_some() && own.value(Group::Shadow, "m") == plain);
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
        assert_eq!(was.colors, now.colors, "with the dark value");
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
            (
                json!({"space": [{"id": "x", "name": "X", "value": "4px", "dark": "#000000"}]}),
                "no dark value",
            ),
            (
                json!({"colors": [{"id": "ink", "name": "Text", "dark": "red()"}]}),
                "no dark value",
            ),
            (
                json!({"gradient": [{"id": "x", "name": "X", "value": "linear-gradient(var(--site-c-mud), #ffffff)"}]}),
                "which is gone",
            ),
            (
                json!({"gradient": [{"id": "x", "name": "X", "value": "#ffffff"}]}),
                "no value for",
            ),
            (
                json!({"classes": [{"id": "x", "name": "X", "style": {"color": "var(--site-c-mud)"}}]}),
                "which is gone",
            ),
        ] {
            let refused = design(value.clone()).check(&Design::default()).unwrap_err();
            assert!(refused.contains(why), "{value}: {refused}");
        }
    }

    #[test]
    fn dark_values_block_styles_and_every_kind_of_name_are_taken() {
        let own = design(json!({
            "dark": "choice",
            "colors": [{"id": "ink", "name": "Words", "dark": "#eeeeee"},
                       {"id": "sand", "name": "Sand", "value": "#eeddcc", "dark": "#332211"}],
            "shadow": [{"id": "deep", "name": "Deep", "value": "0 1px 2px rgb(0 0 0 / 20%), 0 8px 24px var(--site-c-sand)"}],
            "width": [{"id": "read", "name": "Column", "value": "64ch"}],
            "font": [{"id": "head", "name": "Headings", "value": "Georgia, serif"}],
            "weight": [{"id": "fat", "name": "Fat", "value": "800"}],
            "line": [{"id": "airy", "name": "Airy", "value": "1.8"}],
            "gradient": [{"id": "dusk", "name": "Dusk", "value": "linear-gradient(90deg, var(--site-accent), #000000)"}],
            "classes": [{"id": "main", "name": "Card", "style": {
                "box-shadow": "var(--site-shadow-deep)", "dark:hover:opacity": "0.9", "enter:opacity": "0"}}],
        }));
        assert_eq!(own.check(&Design::default()), Ok(()));
        let dropped = own.dropped(&Design::default());
        assert!(dropped.contains(&Used::Look(Looks::Block, "main".into(), "Card".into())));
        let mut next = Design::default();
        next.take(&own, &dropped[7..]);
        assert_eq!(next.classes, own.classes);
        assert_eq!(next.shadow, own.shadow);
        assert_eq!(next.colors, own.colors[1..], "that the shadow refers to");
    }

    /// More states and new settings arrive in a later version. A
    /// site that has them keeps them through an edit made without knowing them.
    #[test]
    fn settings_of_a_later_version_are_kept_and_cannot_be_written() {
        let stored = json!({
            "colors": [{"id": "sand", "name": "Sand", "value": "#eeddcc", "print": "#332211"}],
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
        next.colors[0]
            .later
            .insert("print".into(), json!("#000000"));
        assert!(next.check(&previous).unwrap_err().contains("does not know"));
    }
}
