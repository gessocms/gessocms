//! The look of a site as names with values, such as `color.accent` and
//! `footer.text`, for whoever reads and suggests it name by name.
//!
//! A value goes through the same checks as on the screen "Design".

use super::{Appearance, Footer, HeaderButton, MenuEntry, MAX_LINKS};
use gesso_core::design::{Design, Group, Named};
use gesso_render::{theme_colors, theme_font, theme_fonts, weak_contrast};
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
const FOOTER: &str = "footer.text";

fn wrong(why: impl Into<String>) -> Wrong {
    Wrong::Value(why.into())
}

fn group_of(name: &str) -> Option<(Group, &str)> {
    let (group, id) = name.split_once('.')?;
    let group = Group::ALL.into_iter().find(|g| g.as_str() == group)?;
    Some((group, id))
}

fn own(design: &mut Design, group: Group) -> &mut Vec<Named> {
    match group {
        Group::Color => &mut design.colors,
        Group::Type => &mut design.sizes,
        Group::Space => &mut design.space,
        Group::Radius => &mut design.radius,
    }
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
        let colors = theme_colors(&shell.theme.unwrap_or_default(), &self.design);
        for group in Group::ALL {
            for named in self.design.all_names(group) {
                let shown = colors.iter().find(|(id, _)| *id == named.id);
                let shown = shown.filter(|_| group == Group::Color);
                let value = shown.map(|(_, value)| value.clone());
                let name = format!("{}.{}", group.as_str(), named.id);
                add(name, &named.name, value.or_else(|| named.value.clone()));
            }
        }
        if let Some(header) = &self.header {
            let button = header.button.as_ref();
            let label = button.map(|button| button.label.clone());
            add(LABEL.into(), "Button in the header", label);
            let to = button.map(|button| button.href.clone());
            add(TO.into(), "Where the button leads", to);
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
        if self.theme.is_none() && matches!(name, "color.ink" | "color.paper" | "color.accent") {
            return Err(wrong(
                "This site has no colours yet. A person chooses them under Design.",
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
                    return Err(wrong("A colour of the theme is written like #0c6b4d."));
                }
                value.clone_into(place);
                return Ok(());
            }
        }
        let (group, id) = group_of(name).ok_or(Wrong::Name)?;
        let built_in = Design::built_in().names(group).iter().find(|n| n.id == id);
        let before = self.design.clone();
        let names = own(&mut self.design, group);
        let at = names.iter().position(|named| named.id == id);
        match (value, built_in, at) {
            (None, None, _) => return Err(wrong("Only a person can take this name away.")),
            (None, Some(_), _) if matches!(id, "ink" | "paper") && group == Group::Color => {
                return Err(wrong("This colour always has a value."));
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
            if !(super::address(href) || super::mailbox(href)) {
                return Err(wrong("The button of the header needs a page, an https:// address or mailto: to lead to."));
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
            format!("\"{name}\" is hard to read: contrast {ratio:.1}, and {needed} is needed.")
        })
        .collect()
    }

    /// Names of the text and button styles that a block can have as `look`.
    pub(crate) fn styles(&self) -> (Vec<&str>, Vec<&str>) {
        use gesso_core::blocks::Looks;
        let ids = |family| {
            let all = self.design.all_looks(family).into_iter();
            all.map(|look| look.id.as_str()).collect()
        };
        (ids(Looks::Text), ids(Looks::Button))
    }
}
