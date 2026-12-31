//! The look of a site as names with values, such as `color.accent` and
//! `footer.text`, for whoever reads and suggests it name by name.
//!
//! A value goes through the same checks as on the screen "Design".

use super::{Appearance, Footer, HeaderButton, MenuEntry, MAX_LINKS};
use gesso_core::design::{Dark, Design, Group, Named};
use gesso_render::{dark_colors, theme_colors, theme_font, theme_fonts, weak_contrast};
use std::collections::HashSet;

/// One name, what people call it, and its value. `None` when it has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Setting {
    pub name: String,
    pub title: String,
    pub value: Option<String>,
}

/// Why a name does not take a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Wrong {
    Name,
    /// In one sentence.
    Value(String),
}

const FONT: &str = "font";
const LABEL: &str = "header.button.label";
pub(crate) const TO: &str = "header.button.to";

/// Whether other names take their value from this one, as long as they have none.
pub(crate) fn is_followed(name: &str) -> bool {
    let id = name.strip_prefix("color.").or_else(|| dark_of(name));
    id.is_some_and(|id| matches!(id, "ink" | "paper" | "accent"))
}
pub(crate) const SWITCH: &str = "header.switch";
const FOOTER: &str = "footer.text";
/// Whether visitors see the site in dark colors, and in front of the id of a
/// color, what it is there.
pub(crate) const DARK: &str = "dark";
const YES: &str = "yes";
const MODES: [(&str, Option<Dark>); 3] = [
    ("off", None),
    ("device", Some(Dark::Device)),
    ("choice", Some(Dark::Choice)),
];

fn wrong(why: impl Into<String>) -> Wrong {
    Wrong::Value(why.into())
}

fn group_of(name: &str) -> Option<(Group, &str)> {
    let (group, id) = name.split_once('.')?;
    let group = Group::ALL.into_iter().find(|g| g.as_str() == group)?;
    Some((group, id))
}

/// The id of a color whose value in dark mode `name` stands for.
fn dark_of(name: &str) -> Option<&str> {
    name.strip_prefix(DARK)?.strip_prefix('.')
}

impl Appearance {
    /// Everything that can be set by name, as it is now.
    pub(crate) fn settings(&self) -> Vec<Setting> {
        let mut out = Vec::new();
        let mut add = |name: String, title: &str, value: Option<String>| {
            out.push(Setting {
                name,
                title: title.to_owned(),
                value,
            });
        };
        if let Some(theme) = self
            .theme
            .as_ref()
            .filter(|_| self.webfont_family.is_none())
        {
            add(FONT.into(), "Font", Some(theme.font.clone()));
        }
        let shell = self.shell(&HashSet::new());
        let theme = shell.theme.unwrap_or_default();
        let colors = theme_colors(&theme, &self.design);
        for group in Group::ALL {
            for named in self.design.all_names(group) {
                let shown = colors.iter().find(|(id, _)| *id == named.id);
                let shown = shown.filter(|_| group == Group::Color);
                let value = shown.map(|(_, value)| value.clone());
                let name = format!("{}.{}", group.as_str(), named.id);
                let own = || self.design.value(group, &named.id).map(str::to_owned);
                add(name, &named.name, value.or_else(own));
            }
        }
        let mode = MODES.iter().find(|(_, dark)| *dark == self.design.dark);
        let mode = mode.map(|(name, _)| (*name).to_owned());
        add(DARK.into(), "Dark mode for visitors", mode);
        let dark = dark_colors(&theme, &self.design);
        for named in self.design.all_names(Group::Color) {
            let shown = dark.iter().find(|(id, _)| *id == named.id);
            let value = shown.map(|(_, value)| value.clone());
            let title = format!("{}, in dark mode", named.name);
            let value = value.or_else(|| named.dark.clone());
            add(format!("{DARK}.{}", named.id), &title, value);
        }
        if let Some(header) = &self.header {
            let button = header.button.as_ref();
            // While both are set one after the other, the second is not there yet.
            let there = |text: &String| (!text.is_empty()).then(|| text.clone());
            let label = button.and_then(|button| there(&button.label));
            add(LABEL.into(), "Button in the header", label);
            let to = button.and_then(|button| there(&button.href));
            add(TO.into(), "Where the button leads", to);
            let switch = header.modes.then(|| YES.to_owned());
            add(SWITCH.into(), "Switch between light and dark", switch);
        }
        if let Some(footer) = &self.footer {
            add(
                FOOTER.into(),
                "Text of the footer",
                Some(footer.text.clone()),
            );
        }
        out
    }

    /// Give a name another value; `None` takes the site's own value away. Ask
    /// [`Self::settled`] after the last one.
    pub(crate) fn set_named(&mut self, name: &str, value: Option<&str>) -> Result<(), Wrong> {
        if !self.settings().iter().any(|known| known.name == name) {
            return Err(Wrong::Name);
        }
        let value = value.map(str::trim);
        match name {
            FOOTER => {
                let footer = self.footer.as_mut().ok_or(Wrong::Name)?;
                value.unwrap_or_default().clone_into(&mut footer.text);
                return Ok(());
            }
            LABEL | TO => {
                let header = self.header.as_mut().ok_or(Wrong::Name)?;
                let Some(value) = value.filter(|value| !value.is_empty()) else {
                    header.button = None;
                    return Ok(());
                };
                let button = header.button.get_or_insert_with(|| HeaderButton {
                    label: String::new(),
                    href: String::new(),
                });
                let place = match name {
                    LABEL => &mut button.label,
                    _ => &mut button.href,
                };
                value.clone_into(place);
                return Ok(());
            }
            _ => {}
        }
        if name == SWITCH {
            let header = self.header.as_mut().ok_or(Wrong::Name)?;
            header.modes = match value.unwrap_or_default() {
                "" => false,
                YES => true,
                _ => return Err(wrong("The switch is \"yes\", or nothing for none.")),
            };
            return Ok(());
        }
        if name == DARK {
            let wanted = value.unwrap_or(MODES[0].0);
            let found = MODES.iter().find(|(name, _)| *name == wanted);
            let Some((_, dark)) = found else {
                return Err(wrong(
                    "Dark mode is off, device (as the device of a visitor is set) or choice (visitors choose as well).",
                ));
            };
            self.design.dark = *dark;
            return Ok(());
        }
        if self.theme.is_none() && matches!(name, "color.ink" | "color.paper" | "color.accent") {
            return Err(wrong(
                "This site has no colors yet. A person chooses them under Design.",
            ));
        }
        if let (Some(theme), Some(value)) = (&mut self.theme, value) {
            let place = match name {
                FONT if theme_font(value).is_none() => {
                    let all: Vec<&str> = theme_fonts().collect();
                    return Err(wrong(format!("A font is one of {}.", all.join(", "))));
                }
                FONT => Some(&mut theme.font),
                "color.ink" => Some(&mut theme.ink),
                "color.paper" => Some(&mut theme.paper),
                "color.accent" => Some(theme.accent.get_or_insert_default()),
                _ => None,
            };
            if let Some(place) = place {
                if name != FONT && !super::color(value) {
                    return Err(wrong("A color of the theme is written like #0c6b4d."));
                }
                value.clone_into(place);
                return Ok(());
            }
        }
        if let Some(id) = dark_of(name) {
            return self.set_dark(id, value);
        }
        let (group, id) = group_of(name).ok_or(Wrong::Name)?;
        let built_in = Design::built_in().names(group).iter().find(|n| n.id == id);
        let before = self.design.clone();
        let names = self.design.names_mut(group);
        let at = names.iter().position(|named| named.id == id);
        match (value, built_in, at) {
            (None, None, _) => return Err(wrong("Only a person can take this name away.")),
            (None, Some(_), _) if matches!(id, "ink" | "paper") && group == Group::Color => {
                return Err(wrong("This color always has a value."));
            }
            (None, Some(_), at) => {
                if let (Group::Color, "accent", Some(theme)) = (group, id, &mut self.theme) {
                    theme.accent = None;
                } else if let Some(at) = at {
                    names.remove(at);
                }
            }
            (Some(value), _, Some(at)) => names[at].value = Some(value.to_owned()),
            (Some(value), Some(named), None) => names.push(Named {
                value: Some(value.to_owned()),
                ..named.clone()
            }),
            (Some(_), None, None) => return Err(Wrong::Name),
        }
        self.design.check(&before).map_err(Wrong::Value)
    }

    /// What a color is in dark mode. Without a value it is worked out from the
    /// one in light mode.
    fn set_dark(&mut self, id: &str, value: Option<&str>) -> Result<(), Wrong> {
        let before = self.design.clone();
        let mut known = before.all_names(Group::Color).into_iter();
        let known = known.find(|named| named.id == id);
        let known = known.ok_or(Wrong::Name)?;
        let names = self.design.names_mut(Group::Color);
        let at = names.iter().position(|named| named.id == id);
        let at = at.unwrap_or_else(|| {
            // Only what the site says of it, not what it has from the start.
            names.push(Named {
                value: None,
                ..known.clone()
            });
            names.len() - 1
        });
        names[at].dark = value.map(str::to_owned);
        self.design.check(&before).map_err(Wrong::Value)
    }

    /// Take these as the whole menu. Otherwise which entry does not fit, and
    /// why.
    pub(crate) fn set_menu(
        &mut self,
        links: Vec<MenuEntry>,
    ) -> Result<(), (Option<usize>, &'static str)> {
        if links.len() > MAX_LINKS {
            return Err((None, "A menu can have at most 40 entries."));
        }
        for (at, link) in links.iter().enumerate() {
            if let Some(why) = link.problem(at == 0) {
                return Err((Some(at), why));
            }
        }
        self.start_current();
        self.links = links;
        Ok(())
    }

    /// Whether everything fits together after the last [`Self::set_named`].
    pub(crate) fn settled(&self) -> Result<(), Wrong> {
        let button = self.header.iter().find_map(|header| header.button.as_ref());
        if let Some(HeaderButton { label, href }) = button {
            if !super::label(label) {
                return Err(wrong(
                    "The button of the header needs a label of at most 60 characters.",
                ));
            }
            if !(super::address(href) || super::mail_or_phone(href)) {
                return Err(wrong("The button of the header needs a page, an https:// address, mailto: or tel: to lead to."));
            }
        }
        if let Some(Footer { text, .. }) = &self.footer {
            if text.chars().count() > super::MAX_FOOTER_TEXT || text.chars().any(char::is_control) {
                return Err(wrong(
                    "The text of the footer is one line of at most 300 characters.",
                ));
            }
        }
        match self.valid() {
            true => Ok(()),
            false => Err(wrong("These values do not fit together.")),
        }
    }

    /// Texts that are hard to read with these colours.
    pub(crate) fn hard_to_read(&self) -> Vec<String> {
        let theme = self.shell(&HashSet::new()).theme.unwrap_or_default();
        let weak = weak_contrast(&theme, &self.design).into_iter();
        weak.map(|weak| {
            let (name, ratio, needed) = (weak.name, weak.ratio, weak.needed);
            let dark = if weak.dark { " in dark mode" } else { "" };
            format!(
                "\"{name}\" is hard to read{dark}: contrast {ratio:.1}, and {needed} is needed."
            )
        })
        .collect()
    }
}
