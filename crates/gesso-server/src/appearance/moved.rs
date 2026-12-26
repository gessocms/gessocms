//! The colours, fonts and sizes of an old website, as those of a site here.

use super::{Appearance, Theme, CURRENT_LOOK};
use crate::import::migrate;
use gesso_core::design::{Design, Group, Named};
use gesso_db::DbError;
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;
use std::collections::BTreeMap;

/// Colours and names as they were, to go back to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct Worn {
    theme: Option<Theme>,
    design: Design,
}

/// The font of ours that stands for `family`. No page loads a font of another
/// website because of an import, so it is one that devices have.
pub(crate) fn font_like(family: &str) -> &'static str {
    let family = family.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| family.contains(w));
    if has(&["mono", "code", "courier", "console"]) {
        return "code";
    }
    if has(&[
        "montserrat",
        "poppins",
        "raleway",
        "jost",
        "nunito",
        "avenir",
        "futura",
        "josefin",
        "quicksand",
        "outfit",
    ]) {
        return "geometric";
    }
    if has(&[
        "open sans",
        "source sans",
        "lato",
        "ubuntu",
        "gill",
        "calibri",
        "cabin",
        "hind",
    ]) {
        return "humanist";
    }
    if has(&[
        "garamond",
        "palatino",
        "cormorant",
        "baskerville",
        "crimson",
        "spectral",
        "cardo",
    ]) {
        return "oldstyle";
    }
    let is_serif = has(&[
        "serif",
        "lora",
        "merriweather",
        "playfair",
        "georgia",
        "times",
        "bitter",
        "slab",
        "cambria",
        "charter",
        "libre caslon",
        "frank ruhl",
        "newsreader",
        "literata",
    ]) && !has(&["sans"]);
    match is_serif {
        true => "georgia",
        false if has(&["system"]) => "system",
        false => "grotesque",
    }
}

/// Black or white, whichever can be read on or below `color`.
fn against(color: &str) -> String {
    let part = |at: usize| {
        color
            .get(at..at + 2)
            .and_then(|h| u8::from_str_radix(h, 16).ok())
    };
    let light = [(1, 299), (3, 587), (5, 114)]
        .iter()
        .map(|(at, weight)| u32::from(part(*at).unwrap_or(0)) * weight)
        .sum::<u32>();
    match light > 140_000 {
        true => "#18181b".into(),
        false => "#ffffff".into(),
    }
}

/// `#0a5cff` out of what a theme calls a colour. One that lets something
/// through cannot be the colour of all text.
fn solid(color: Option<&String>) -> Option<String> {
    let color = color?.to_lowercase();
    let digits = color.strip_prefix('#')?;
    let is_hex = digits.bytes().all(|b| b.is_ascii_hexdigit());
    match digits.len() {
        6 if is_hex => Some(color),
        3 if is_hex => Some(
            digits
                .chars()
                .fold("#".to_owned(), |all, c| format!("{all}{c}{c}")),
        ),
        _ => None,
    }
}

impl Appearance {
    pub(crate) fn worn(&self) -> Worn {
        Worn {
            theme: self.theme.clone(),
            design: self.design.clone(),
        }
    }

    /// Take over what `old` says. Names of the site keep their values.
    pub(crate) fn take_on(&mut self, old: &migrate::Theme) {
        let (ink, paper) = (solid(old.ink.as_ref()), solid(old.paper.as_ref()));
        let accent = solid(old.accent.as_ref());
        if ink.is_some() || paper.is_some() || accent.is_some() || old.font.is_some() {
            let was = self.theme.clone();
            let paper_now = paper
                .clone()
                .or_else(|| was.as_ref().map(|t| t.paper.clone()));
            let paper_now = paper_now.unwrap_or_else(|| match &ink {
                Some(ink) => against(ink),
                None => "#ffffff".into(),
            });
            let ink_now = match (&ink, &paper) {
                (Some(ink), _) => ink.clone(),
                (None, Some(paper)) => against(paper),
                (None, None) => was
                    .as_ref()
                    .map_or_else(|| against(&paper_now), |t| t.ink.clone()),
            };
            self.theme = Some(Theme {
                font: match &old.font {
                    Some(family) => font_like(family).to_owned(),
                    None => was
                        .as_ref()
                        .map_or_else(|| "system".to_owned(), |t| t.font.clone()),
                },
                ink: ink_now,
                paper: paper_now,
                spacing: was.as_ref().map_or(0, |t| t.spacing),
                accent: accent.or_else(|| was.and_then(|t| t.accent)),
            });
            self.look = Some(CURRENT_LOOK);
        }
        for (group, names) in [(Group::Color, &old.colors), (Group::Type, &old.sizes)] {
            for one in names {
                if self.design.names(group).iter().any(|n| n.id == one.id) {
                    continue;
                }
                let before = self.design.clone();
                self.design.names_mut(group).push(Named {
                    id: one.id.clone(),
                    name: one.name.clone(),
                    value: Some(one.value.clone()),
                    ..Named::default()
                });
                if self.design.check(&before).is_err() {
                    self.design = before;
                }
            }
        }
    }

    /// What to write instead of the names of `old` that this site does not
    /// have, or has for something else.
    pub(crate) fn stand_ins(&self, old: &migrate::Theme) -> BTreeMap<String, String> {
        let has = |variable: &str, value: &str| {
            [Group::Color, Group::Type].iter().any(|group| {
                let mut names = self.design.names(*group).iter();
                names.any(|n| {
                    format!("var({})", group.variable(&n.id)) == variable
                        && n.value.as_deref() == Some(value)
                })
            })
        };
        let missing = old
            .values()
            .filter(|(variable, value)| !has(variable, value));
        missing
            .map(|(variable, value)| (variable, value.to_owned()))
            .collect()
    }

    /// Whether nothing on the site uses a name that this change takes away.
    pub(crate) async fn lets_go(
        &self,
        conn: &mut SqliteConnection,
        site: &str,
    ) -> Result<bool, DbError> {
        let previous = super::load_in(conn, site).await?;
        for gone in previous.design.dropped(&self.design) {
            if !super::design::uses(conn, site, &gone).await?.is_empty() {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Go back to `was`, as long as nobody changed what the import set.
    pub(crate) fn take_off(&mut self, was: Worn, then: &Worn) -> bool {
        let is_as_then = self.worn() == *then;
        if is_as_then {
            self.theme = was.theme;
            self.design = was.design;
        }
        is_as_then
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn old() -> migrate::Theme {
        let mut old = migrate::Theme::default();
        old.add_color("paper", "Paper", "#102030");
        old.add_color("sand", "Sand", "#f0e6d2");
        old.add_size("hero", "Hero", "4rem");
        old.font = Some("Lora".into());
        old
    }

    #[test]
    fn a_site_looks_like_the_old_one_and_can_go_back() {
        let mut site = Appearance::default();
        let was = site.worn();
        let old = old();
        assert_eq!(site.stand_ins(&old).len(), 2);
        site.take_on(&old);
        assert!(site.valid());
        let theme = site.theme.clone().unwrap();
        // Nothing said the colour of the text, so it is one people can read.
        assert_eq!(
            (theme.paper.as_str(), theme.ink.as_str()),
            ("#102030", "#ffffff")
        );
        assert_eq!(theme.font, "georgia");
        assert!(site.stand_ins(&old).is_empty());
        let then = site.worn();
        let mut changed = Appearance {
            theme: site.theme.clone(),
            design: site.design.clone(),
            ..Appearance::default()
        };
        changed.design.colors[0].name = "Beach".into();
        assert!(!changed.take_off(was.clone(), &then));
        assert!(site.take_off(was.clone(), &then));
        assert_eq!(site.worn(), was);
    }

    #[test]
    fn names_of_the_site_keep_their_values() {
        let mut site = Appearance::default();
        let mut other = migrate::Theme::default();
        other.add_color("sand", "My sand", "#aaaaaa");
        site.take_on(&other);
        site.take_on(&old());
        assert_eq!(site.design.colors.len(), 1);
        assert_eq!(site.stand_ins(&old())["var(--site-c-sand)"], "#f0e6d2");
    }

    #[test]
    fn every_font_named_is_one_of_ours() {
        for family in [
            "Lora",
            "Open Sans",
            "Poppins",
            "EB Garamond",
            "Fira Code",
            "Inter",
            "-apple-system",
            "PT Serif",
        ] {
            assert!(
                gesso_render::theme_font(font_like(family)).is_some(),
                "{family}"
            );
        }
        assert_eq!(font_like("Open Sans"), "humanist");
        assert_eq!(font_like("Noto Sans"), "grotesque");
    }
}
