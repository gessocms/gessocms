//! Versioned site presentation. Library copies stay private until explicitly placed.
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::{
    wire::{Fail, Res, Wire, WireBody},
    ApiError, AppState, ClientIp,
};
use crate::policy::Bypass;
use crate::publish::{owe, Owed};
use crate::webhooks::Event;
use around::Around;
use axum::{
    extract::{Path, State},
    routing::{get, post},
    Extension, Json, Router,
};
use gesso_core::blocks;
use gesso_core::changes::{apply_mut, looks_like_href, Node, Op, MAX_NODES};
use gesso_core::content::address;
use gesso_core::design::{Design, Group, Named};
use gesso_core::roles::Permission;
use gesso_db::{approvals, parts::Version, DbError};
use gesso_render::{
    check_head_html_with, sanitize_favicon, sanitize_head_html, sanitize_webfont_family,
    sanitize_webfont_href, theme_font, webfont_host, AnalyticsProvider, AnalyticsTag, ImageAsset,
    MenuLink, RemovedTag, RenderNode, RenderNodeKind, SiteFooter, SiteHeader, SiteShell, SiteTheme,
    MAX_ANALYTICS_TAGS, MAX_HEAD_HTML,
};
pub(crate) use moved::Worn;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::{SqliteConnection, SqlitePool};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;

mod around;
mod brand;
mod code;
pub(crate) use code::placeable_in;
mod design;
pub(crate) mod history;
pub(crate) mod languages;
mod menu;
mod moved;
mod named;
mod overrides;
mod promoted;

pub(crate) use brand::{fetch_font, own_parts_in, take_over_in, SHARED};
pub(crate) use languages::Same;
pub(crate) use menu::{add_to_menu_in, addresses, in_menu, is_menu, waits_in, MENU};
pub(crate) use named::{Wrong, SWITCH, TO as BUTTON_TO};

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/sites/{site_id}/appearance", get(read).put(save))
        .route(
            "/sites/{site_id}/appearance/webfont",
            post(store_webfont_again),
        )
        .route(
            "/sites/{site_id}/analytics/providers",
            get(read_analytics).put(save_analytics),
        )
        .merge(design::router())
        .merge(code::router())
        .merge(history::router())
        .merge(menu::router())
        .merge(languages::router())
        .merge(overrides::router())
}

/// How a site made by this version is drawn: the menu is part of a header with
/// the site name, and the paper colour fills the window. Documents without a
/// `look` are from before, and keep the plain list of links they had. A later
/// number has what would change the pages of a site that is online already.
const CURRENT_LOOK: u8 = SIZES_LOOK;
/// Buttons that lead nowhere yet have the type of the site.
const BUTTONS_LOOK: u8 = 2;
/// The sizes that the site has not chosen follow the text size that a visitor
/// set in the browser. A site from before has them from the next change of its
/// design on.
const SIZES_LOOK: u8 = 3;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Appearance {
    revision: u32,
    /// How sites kept shared parts before they were pages. They are drawn as
    /// before, and the next write makes parts of them.
    #[serde(default)]
    components: Vec<Component>,
    /// Shared parts on every page. Absent keeps them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    around: Option<Around>,
    /// The blocks of those parts, as visitors get them.
    #[serde(skip)]
    placed: (Vec<Value>, Vec<Value>),
    pub(crate) links: Vec<MenuEntry>,
    theme: Option<Theme>,
    /// Names and styles the site changed or added. What a client sends back
    /// here is ignored: it says in `own` when it means to change them.
    #[serde(default, skip_serializing_if = "Design::is_empty")]
    design: Design,
    /// Names and styles to store with this change, as in [`design`]. On write
    /// only.
    #[serde(default, skip_serializing)]
    own: Option<Design>,
    /// Up to [`CURRENT_LOOK`], or absent on a site from before. Absent keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    look: Option<u8>,
    /// Absent keeps it, like the footer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    header: Option<Header>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    footer: Option<Footer>,
    /// What the menu, the header and the footer say in the other languages of
    /// the site. Absent keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    languages: Option<BTreeMap<String, languages::Saying>>,
    /// Legacy appearance plugins. Accepted on read/write, migrated into
    /// `site_extensions` once, then stripped from the stored document.
    #[serde(default, skip_serializing)]
    plugins: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    favicon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    head_html: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    webfont_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    webfont_family: Option<String>,
    /// How the web font reaches visitors. Set by the server; ignored on write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    webfont: Option<Webfont>,
    /// Providers from the Analytics page. Absent keeps them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    analytics: Option<Vec<AnalyticsTag>>,
    /// Code from other services. Set by the server; ignored on write.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    code: Option<gesso_render::OutsideCode>,
    /// Head tags the last save left out. In replies only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    removed: Vec<RemovedTag>,
    /// No page and no post is online, so nobody sees any of this. In the reply to a read
    /// only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    offline: bool,
    /// The site has more than one language. Said by the server, and not stored.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    several: bool,
}

/// The document as the editor gets it, in every answer that has all of it. Code
/// from other services is for owners, on a screen of its own.
#[derive(Serialize)]
#[serde(transparent)]
struct Shown(Appearance);

impl From<Appearance> for Shown {
    fn from(mut doc: Appearance) -> Self {
        doc.code = None;
        Self(doc)
    }
}

/// Where the web font's files come from.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Webfont {
    /// Stylesheet hash when the site serves the font itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    css: Option<String>,
    #[serde(default)]
    files: usize,
    #[serde(default)]
    bytes: usize,
    /// Why visitors still load it from the font service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Component {
    name: String,
    node: Node,
    placement: String,
}
/// Entries a menu can have.
pub(crate) const MAX_LINKS: usize = 40;
const MAX_LABEL: usize = 60;

/// An entry of the menu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MenuEntry {
    pub label: String,
    pub href: String,
    /// 1 below the entry before it.
    #[serde(default)]
    pub depth: u8,
}

impl MenuEntry {
    /// Why this cannot be in a menu.
    fn problem(&self, first: bool) -> Option<&'static str> {
        if !label(&self.label) {
            Some("Give this entry a name of at most 60 characters.")
        } else if !address(&self.href) {
            Some("Choose a page, or enter an address that starts with https://.")
        } else if self.depth > 1 || (first && self.depth > 0) {
            Some("This entry has nothing above it to stand under.")
        } else {
            None
        }
    }

    /// A text from elsewhere as a label. Empty when nothing is left of it.
    pub fn label(raw: &str) -> String {
        let words = raw.split(|c: char| c.is_whitespace() || c.is_control());
        let text = words
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        match text.char_indices().nth(MAX_LABEL) {
            None => text,
            Some(_) => {
                let cut: String = text.chars().take(MAX_LABEL - 1).collect();
                format!("{}…", cut.trim_end())
            }
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Theme {
    font: String,
    ink: String,
    paper: String,
    #[serde(default)]
    spacing: u8,
    /// Buttons and links; the text colour when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    accent: Option<String>,
}

fn yes() -> bool {
    true
}

/// The bar with the site name and menu on top of every page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    #[serde(default = "yes")]
    show: bool,
    /// Site name above the menu, both centred.
    #[serde(default)]
    center: bool,
    #[serde(default)]
    line: bool,
    /// A picture of the library that stands for the name of the site.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    logo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    button: Option<HeaderButton>,
    /// The buttons for light and dark colours. They need `design.dark`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    modes: bool,
    /// Links to the other languages, on a site that has some.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    languages: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HeaderButton {
    label: String,
    href: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Footer {
    #[serde(default = "yes")]
    show: bool,
    #[serde(default)]
    text: String,
    /// Repeat the links of the menu.
    #[serde(default)]
    menu: bool,
}

const MAX_FOOTER_TEXT: usize = 300;

/// What a starter sets up around its pages.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StarterLook {
    theme: Theme,
    #[serde(default)]
    links: Vec<MenuEntry>,
    #[serde(default)]
    header: Option<Header>,
    #[serde(default)]
    footer: Option<Footer>,
}

impl StarterLook {
    fn document(&self) -> Appearance {
        Appearance {
            links: self.links.clone(),
            theme: Some(self.theme.clone()),
            look: Some(CURRENT_LOOK),
            header: self.header.clone(),
            footer: self.footer.clone(),
            ..Appearance::default()
        }
    }

    pub(crate) fn valid(&self) -> bool {
        self.document().valid()
    }

    /// Leave out the picture that stands for the name of a site. True when
    /// there was one.
    pub(crate) fn take_logo(&mut self) -> bool {
        let logo = self.header.as_mut().and_then(|header| header.logo.take());
        logo.is_some()
    }

    /// Leave out what it says and where it leads: the menu, the button in the
    /// header and the text of the footer. True when there was any of it.
    pub(crate) fn take_words(&mut self) -> bool {
        let button = self.header.as_mut().and_then(|header| header.button.take());
        let text = self.footer.as_mut().map(|footer| &mut footer.text);
        let text = text.map(std::mem::take).unwrap_or_default();
        let links = std::mem::take(&mut self.links);
        // Without a text it is only there for the menu.
        self.footer.take_if(|footer| !footer.menu);
        button.is_some() || !text.is_empty() || !links.is_empty()
    }

    pub(crate) fn footer_text(&self) -> Option<&str> {
        self.footer.as_ref().map(|footer| footer.text.as_str())
    }

    /// Paths of the menu and the header button.
    #[cfg(test)]
    pub(crate) fn addresses(&self) -> Vec<&str> {
        let button = self.header.iter().flat_map(|h| &h.button);
        let links = self.links.iter().map(|l| l.href.as_str());
        links.chain(button.map(|b| b.href.as_str())).collect()
    }

    /// Theme, header and footer as published, with the site called `name`.
    pub(crate) fn preview(&self, name: &str) -> (Appearance, SiteShell) {
        let mut doc = self.document();
        doc.name_site(name);
        let shell = doc.shell(&HashSet::new());
        (doc, shell)
    }
}
impl WireBody for Appearance {
    const MAX_BYTES: usize = 256 * 1024;
    fn validate(&self) -> Res<()> {
        if self.valid() {
            Ok(())
        } else {
            Err(ApiError::bad_request("Invalid component, link or theme.").into())
        }
    }
}

fn label(s: &str) -> bool {
    !s.trim().is_empty() && s.chars().count() <= MAX_LABEL && !s.chars().any(char::is_control)
}
fn address(s: &str) -> bool {
    s.len() <= 2048
        && looks_like_href(s)
        && (s.starts_with('/') || (s.starts_with("https://") && url::Url::parse(s).is_ok()))
}
fn color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}
fn valid_node(n: &Node) -> bool {
    blocks::block(&n.kind).is_some() && n.children.iter().all(valid_node)
}
impl Appearance {
    fn valid(&self) -> bool {
        if self.plugins.len() > 16 || self.components.len() > 20 || self.links.len() > MAX_LINKS {
            return false;
        }
        let languages = self.languages.iter().flatten();
        if languages.clone().count() > gesso_core::languages::MAX_MORE
            || languages.into_iter().any(|(lang, own)| {
                gesso_core::languages::parse(lang).is_none() || own.problem().is_some()
            })
        {
            return false;
        }
        if let Some(icon) = self.favicon.as_deref().filter(|s| !s.is_empty()) {
            if sanitize_favicon(icon).is_none() {
                return false;
            }
        }
        if let Some(html) = self.head_html.as_deref() {
            if html.len() > MAX_HEAD_HTML || sanitize_head_html(html).is_none() {
                return false;
            }
        }
        if let Some(family) = self.webfont_family.as_deref().filter(|s| !s.is_empty()) {
            if sanitize_webfont_family(family).is_none() {
                return false;
            }
        }
        for c in &self.components {
            if !label(&c.name)
                || !matches!(c.placement.as_str(), "library" | "header" | "footer")
                || !valid_node(&c.node)
            {
                return false;
            }
            let mut root = Node {
                id: "component-root".into(),
                kind: "page".into(),
                props: Default::default(),
                style: Default::default(),
                content: None,
                binding: None,
                children: vec![],
            };
            if apply_mut(
                &mut root,
                &[Op::Insert {
                    parent: "component-root".into(),
                    index: 0,
                    node: c.node.clone(),
                }],
            )
            .is_err()
            {
                return false;
            }
        }
        let mut links = self.links.iter().enumerate();
        links.all(|(i, link)| link.problem(i == 0).is_none())
            && self.theme.as_ref().is_none_or(|t| {
                theme_font(&t.font).is_some()
                    && color(&t.ink)
                    && color(&t.paper)
                    && t.accent.as_deref().is_none_or(color)
                    && t.spacing <= 96
            })
            && self.look.is_none_or(|look| look <= CURRENT_LOOK)
            && (self.header.iter().flat_map(|h| &h.logo))
                .all(|logo| sanitize_favicon(logo).is_some())
            && self
                .header
                .iter()
                .flat_map(|h| &h.button)
                .all(|b| label(&b.label) && (address(&b.href) || mailbox(&b.href)))
            && self.footer.as_ref().is_none_or(|f| {
                f.text.chars().count() <= MAX_FOOTER_TEXT && !f.text.chars().any(char::is_control)
            })
    }

    /// Put the name of the site where a starter leaves room for it.
    fn name_site(&mut self, name: &str) {
        if let Some(footer) = &mut self.footer {
            footer.text = footer.text.replace(SITE_NAME, name);
        }
    }

    fn is_current(&self) -> bool {
        self.look.is_some_and(|look| look > 0)
    }

    /// A site that shows nothing yet gets the menu of new sites with its first
    /// entry.
    fn start_current(&mut self) {
        if self.is_blank() {
            self.look = Some(CURRENT_LOOK);
        }
    }

    /// Nothing visitors would notice has been set yet.
    fn is_blank(&self) -> bool {
        self.theme.is_none()
            && self.links.is_empty()
            && self.components.is_empty()
            && self.around.is_none()
            && self.webfont_url.is_none()
            && self.webfont_family.is_none()
            && self.design.is_empty()
    }

    /// What people wrote above and below every page, and where it leads.
    pub(crate) fn own_words(&mut self) -> Vec<&mut String> {
        let button = self.header.iter_mut().flat_map(|header| &mut header.button);
        let button = button.flat_map(|button| [&mut button.label, &mut button.href]);
        let text = self.footer.iter_mut().map(|footer| &mut footer.text);
        button.chain(text).collect()
    }

    /// Those of them that visitors read.
    pub(crate) fn shown_words(&self) -> Vec<&str> {
        let header = self.header.iter().filter(|header| header.show);
        let button = header.flat_map(|header| &header.button);
        let button = button.flat_map(|button| [&*button.label, &*button.href]);
        let footer = self.footer.iter().filter(|footer| footer.show);
        button
            .chain(footer.map(|footer| footer.text.as_str()))
            .collect()
    }

    /// The shared parts that stand above and below every page.
    pub(crate) fn parts_around(&self) -> Vec<String> {
        let around = self.around.iter();
        around
            .flat_map(|around| [&around.header, &around.footer])
            .flatten()
            .cloned()
            .collect()
    }

    pub(crate) fn revision(&self) -> u32 {
        self.revision
    }

    /// Whether the pages stand alone: no menu, header or footer.
    pub(crate) fn has_no_frame(&self) -> bool {
        self.links.is_empty() && self.header.is_none() && self.footer.is_none()
    }

    /// Lead visitors with this menu. Pages that stood alone get a header and a
    /// footer with it, and the type and colours of `look` when nobody has
    /// chosen others than those of `plain`.
    pub(crate) fn frame(
        &mut self,
        links: Vec<MenuEntry>,
        footer: &str,
        look: &StarterLook,
        plain: &StarterLook,
    ) {
        if self.has_no_frame() {
            self.look = Some(CURRENT_LOOK);
            self.header = Some(Header {
                show: true,
                center: false,
                line: true,
                logo: None,
                button: None,
                modes: false,
                languages: false,
            });
            self.footer = Some(Footer {
                show: true,
                text: footer
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(MAX_FOOTER_TEXT)
                    .collect(),
                menu: true,
            });
            let is_plain = self.theme.as_ref().is_none_or(|t| *t == plain.theme);
            if is_plain && self.webfont_url.is_none() && self.webfont_family.is_none() {
                self.theme = Some(look.theme.clone());
            }
        } else if let Some(header) = &mut self.header {
            header.show = true;
        }
        self.links = links;
    }

    /// The document `was` again, as a change of this one. What the pages need
    /// of this one stays, and shared parts that are gone stay away.
    pub(crate) async fn back_to(
        &self,
        conn: &mut SqliteConnection,
        site: &str,
        mut was: Self,
    ) -> Result<Self, DbError> {
        // Its components are shared parts by now.
        if self.around.is_some() && was.around.is_none() {
            was.components.clear();
            was.around.clone_from(&self.around);
        }
        if let Some(around) = &mut was.around {
            around.keep_existing(conn, site).await?;
        }
        design::keep_used(conn, site, &self.design, &mut was.design).await?;
        was.revision = self.revision;
        Ok(was)
    }

    /// Take links out of the menu that `was` did not have. True if there were
    /// any.
    pub(crate) fn drop_links(&mut self, was: &Self, gone: impl Fn(&str) -> bool) -> bool {
        let before = self.links.len();
        self.links
            .retain(|l| was.links.contains(l) || page_slug(&l.href).is_none_or(|slug| !gone(slug)));
        // Nothing can be below an entry that is not there.
        if let Some(first) = self.links.first_mut() {
            first.depth = 0;
        }
        self.links.len() != before
    }

    pub(crate) fn links(&self) -> &[MenuEntry] {
        &self.links
    }

    /// The design as the pages have it: a site from before keeps the sizes it
    /// did not choose as they were.
    fn drawn_design(&self) -> Design {
        let mut design = self.design.clone();
        if self.look >= Some(SIZES_LOOK) {
            return design;
        }
        for built_in in Design::built_in().names(Group::Type) {
            let was = built_in.value.as_deref().and_then(design::in_pixels);
            match design.sizes.iter_mut().find(|own| own.id == built_in.id) {
                Some(own) if own.value.is_none() => own.value = was,
                Some(_) => {}
                None => design.sizes.push(Named {
                    value: was,
                    ..built_in.clone()
                }),
            }
        }
        design
    }

    /// Theme colours, header and footer. Links to `offline` pages (their slugs)
    /// stay out of the menu until the pages are published.
    pub fn shell(&self, offline: &HashSet<String>) -> SiteShell {
        let theme = self.theme.as_ref().map(|t| SiteTheme {
            ink: t.ink.clone(),
            paper: t.paper.clone(),
            accent: t.accent.clone(),
        });
        if !self.is_current() {
            return SiteShell {
                theme,
                design: self.drawn_design(),
                ..SiteShell::default()
            };
        }
        let header = self.header.as_ref();
        SiteShell {
            fill: theme.is_some(),
            buttons: self.look >= Some(BUTTONS_LOOK),
            theme,
            design: self.drawn_design(),
            menu: menu(&self.links, offline),
            header: header
                .map_or(!self.links.is_empty(), |h| h.show)
                .then(|| SiteHeader {
                    center: header.is_some_and(|h| h.center),
                    line: header.is_some_and(|h| h.line),
                    modes: header.is_some_and(|h| h.modes),
                    languages: header.is_some_and(|h| h.languages),
                    logo: self.logo().map(|src| ImageAsset::new(src, "")),
                    action: header
                        .and_then(|h| h.button.as_ref())
                        .filter(|b| !is_offline(&b.href, offline))
                        .map(|b| menu_link(&b.label, &b.href)),
                }),
            footer: self.footer.as_ref().filter(|f| f.show).map(|f| SiteFooter {
                text: f.text.clone(),
                menu: f.menu,
            }),
        }
    }

    /// Slugs of the pages that the menu and the button of the header lead to.
    pub(crate) fn leads_to(&self) -> impl Iterator<Item = &str> {
        let button = self.header.as_ref().and_then(|h| h.button.as_ref());
        let hrefs = self.links.iter().map(|l| l.href.as_str());
        hrefs
            .chain(button.map(|b| b.href.as_str()))
            .filter_map(page_slug)
    }

    /// Its menus and buttons lead on from `led`, addresses where visitors find
    /// nothing any more, to what took their place. Not where `stays` knows
    /// something else for them.
    pub(crate) fn follow(
        &self,
        led: &HashMap<String, String>,
        stays: impl Fn(&str) -> bool,
    ) -> Cow<'_, Self> {
        if led.is_empty() {
            return Cow::Borrowed(self);
        }
        let mut next = self.clone();
        let links = next.links.iter_mut().map(|link| &mut link.href);
        let button = next.header.as_mut().and_then(|h| h.button.as_mut());
        let others = next.languages.iter_mut().flat_map(|all| all.values_mut());
        let others = others.flat_map(|own| {
            let links = own.links.iter_mut().flatten().map(|link| &mut link.href);
            links.chain(own.button.as_mut().map(|button| &mut button.href))
        });
        let all = links.chain(button.map(|button| &mut button.href));
        for href in all.chain(others) {
            let to = page_slug(href).filter(|path| !stays(path));
            if let Some(to) = to.and_then(|path| led.get(path)) {
                let behind = href.find(['#', '?']).map_or("", |at| &href[at..]);
                *href = address::url_path(to) + behind;
            }
        }
        Cow::Owned(next)
    }

    /// The picture in place of the site name, while the header is there.
    fn logo(&self) -> Option<String> {
        let header = self.header.as_ref().filter(|h| h.show)?;
        header.logo.as_deref().and_then(sanitize_favicon)
    }

    /// Pictures around every page that are not blocks.
    pub(crate) fn pictures(&self) -> impl Iterator<Item = String> {
        let logo = self.logo().filter(|_| self.is_current());
        self.favicon().into_iter().chain(logo)
    }

    pub fn favicon(&self) -> Option<String> {
        self.favicon
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(sanitize_favicon)
    }

    pub fn webfont_href(&self) -> Option<String> {
        self.webfont_url
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(sanitize_webfont_href)
    }

    pub fn webfont_family(&self) -> Option<String> {
        self.webfont_family
            .as_deref()
            .filter(|s| !s.is_empty())
            .and_then(sanitize_webfont_family)
    }

    /// Hash of the stored stylesheet when the site serves its font itself.
    pub fn hosted_font(&self) -> Option<&str> {
        self.webfont_href()?;
        self.webfont.as_ref()?.css.as_deref()
    }

    pub fn analytics(&self) -> Vec<AnalyticsTag> {
        self.analytics.clone().unwrap_or_default()
    }

    pub fn head_html(&self) -> Option<String> {
        self.head_html
            .as_deref()
            .and_then(|raw| check_head_html_with(raw, self.code().page_hosts()))
            .map(|head| head.html)
            .filter(|s| !s.is_empty())
    }

    /// Blocks before and after the page: shared parts, and the plain menu
    /// of a site without a `look`.
    // Use the same rendering, URL and CSS policies as the page body.
    pub fn globals(&self) -> (Vec<Value>, Vec<Value>) {
        let (mut before, mut after) = (self.stored("header"), self.stored("footer"));
        before.extend(self.placed.0.iter().cloned());
        after.extend(self.placed.1.iter().cloned());
        if !self.links.is_empty() && !self.is_current() {
            let mut groups: Vec<Value> = vec![];
            for (i, l) in self.links.iter().enumerate() {
                let link = json!({"id":format!("nav-link-{i}"),"kind":"link","props":{"text":l.label,"href":l.href},"children":[]});
                if l.depth == 0 {
                    groups.push(json!({"id":format!("nav-group-{i}"),"kind":"container","style":{"display":"flex","flex-direction":"column","gap":"8px"},"children":[link]}));
                } else if let Some(children) =
                    groups.last_mut().and_then(|v| v["children"].as_array_mut())
                {
                    children.push(link)
                }
            }
            before.push(json!({"id":"site-nav","kind":"container","style":{"display":"flex","flex-wrap":"wrap","gap":"24px","padding":"16px"},"children":groups}));
        }
        (before, after)
    }

    fn stored(&self, placement: &str) -> Vec<Value> {
        self.components
            .iter()
            .filter(|c| c.placement == placement)
            .map(|c| json!(c.node))
            .collect()
    }

    /// Styles of the element around every page, or `None` when the site has no
    /// theme or web font.
    pub fn root_style(&self) -> Option<BTreeMap<String, String>> {
        let mut style = BTreeMap::new();
        if let Some(font) = self.webfont_family() {
            style.insert("font-family".into(), font);
        }
        if let Some(t) = &self.theme {
            style.entry("font-family".into()).or_insert_with(|| {
                let font = theme_font(&t.font).unwrap_or("system-ui");
                font.into()
            });
            let (ink, paper) = match self.design.dark {
                // The names of the colours change with the mode.
                Some(_) => ("var(--site-ink)", "var(--site-paper)"),
                None => (&*t.ink, &*t.paper),
            };
            style.insert("color".into(), ink.into());
            style.insert("background-color".into(), paper.into());
            style.insert("padding".into(), format!("{}px", t.spacing));
        }
        if self.is_current() && (self.theme.is_some() || self.footer.is_some()) {
            // The footer of a short page stands at the bottom of the window.
            style.insert("min-height".into(), "100vh".into());
        }
        (!style.is_empty()).then_some(style)
    }

    pub fn decorate(
        &self,
        page: &mut gesso_render::RenderPage,
        globals: &(Vec<Value>, Vec<Value>),
        shell: &SiteShell,
        media: &dyn crate::render::MediaSource,
    ) {
        let style = self.root_style();
        let bare = shell.header.is_none() && shell.footer.is_none();
        if style.is_none() && globals.0.is_empty() && globals.1.is_empty() && bare {
            return;
        }
        let mut root = RenderNode::new("site-root", RenderNodeKind::Container);
        root.style.props = style.unwrap_or_default();
        let block = |v: &Value| crate::render::node(v, media, 0, &mut MAX_NODES.clone());
        root.children.extend(globals.0.iter().filter_map(block));
        if shell.header.is_some() {
            root.children
                .push(RenderNode::new("site-header", RenderNodeKind::SiteHeader));
        }
        let own = std::mem::replace(&mut page.tree, root);
        let own = RenderNode::new("site-content", RenderNodeKind::Content).with_child(own);
        page.tree.children.push(own);
        page.tree
            .children
            .extend(globals.1.iter().filter_map(block));
        if shell.footer.is_some() {
            page.tree
                .children
                .push(RenderNode::new("site-footer", RenderNodeKind::SiteFooter));
        }
    }
}

/// Stands for the name of the site in the texts of a starter.
pub(crate) const SITE_NAME: &str = "{site}";

fn mailbox(s: &str) -> bool {
    s.len() <= 2048 && s.starts_with("mailto:") && looks_like_href(s)
}

fn menu_link(label: &str, href: &str) -> MenuLink {
    MenuLink {
        label: label.to_owned(),
        href: href.to_owned(),
        children: Vec::new(),
    }
}

/// Slug of the page an address on this site leads to.
pub(crate) fn page_slug(href: &str) -> Option<&str> {
    let path = href.strip_prefix('/')?.split(['#', '?']).next()?;
    Some(path.trim_end_matches('/'))
}

fn is_offline(href: &str, offline: &HashSet<String>) -> bool {
    page_slug(href).is_some_and(|slug| offline.contains(slug))
}

/// The stored flat list as groups. Links nested under one that is left out
/// move up, so that none is lost with it.
fn menu(links: &[MenuEntry], offline: &HashSet<String>) -> Vec<MenuLink> {
    let mut out: Vec<MenuLink> = Vec::new();
    let mut parent = false;
    for l in links {
        let shown = !is_offline(&l.href, offline);
        if l.depth == 0 {
            parent = shown;
        }
        if !shown {
            continue;
        }
        let link = menu_link(&l.label, &l.href);
        match out.last_mut() {
            Some(group) if l.depth > 0 && parent => group.children.push(link),
            _ => out.push(link),
        }
    }
    out
}

/// What a template file does with the look of a site.
impl Appearance {
    pub(crate) fn design(&self) -> &Design {
        &self.design
    }

    pub(crate) fn set_design(&mut self, design: Design) {
        self.design = design;
    }

    pub(crate) fn has_web_font(&self) -> bool {
        self.webfont_url.is_some()
    }

    /// Theme, menu, header and footer as a starter has them. Nothing on a site
    /// without a theme.
    pub(crate) fn to_starter(&self) -> Option<StarterLook> {
        Some(StarterLook {
            theme: self.theme.clone()?,
            links: self.links.clone(),
            header: self.header.clone(),
            footer: self.footer.clone(),
        })
    }

    /// Take over how `look` looks. What this site says of its own stays: its
    /// menu, the button and the logo in its header, and the text of its footer.
    pub(crate) fn wear(&mut self, look: &StarterLook) {
        self.start_current();
        self.theme = Some(look.theme.clone());
        self.webfont_url = None;
        self.webfont_family = None;
        self.webfont = None;
        if let Some(mut header) = look.header.clone() {
            if let Some(own) = self.header.take() {
                header.logo = own.logo;
                header.button = own.button.or(header.button);
            }
            self.header = Some(header);
        }
        if self.footer.is_none() {
            self.footer.clone_from(&look.footer);
        }
        if self.links.is_empty() {
            self.links.clone_from(&look.links);
        }
    }
}

/// Give a new site the look of its starter, in the transaction that makes it.
pub(crate) async fn start_in(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    site_id: &str,
    name: &str,
    look: &StarterLook,
) -> Res<()> {
    let mut doc = look.document();
    doc.name_site(name);
    write_in(conn, actor, site_id, doc).await?;
    Ok(())
}

async fn migrate_legacy_plugins(
    conn: &mut SqliteConnection,
    site_id: &str,
    plugins: &[String],
) -> Result<(), gesso_db::DbError> {
    for plugin in plugins {
        let (extension_id, config): (&str, Map<String, Value>) = match plugin.as_str() {
            "reading-time" => (
                "reading-time",
                json!({ "wordsPerMinute": 200 })
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
            ),
            "home-link" => (
                "home-link",
                json!({ "label": "Back to home", "href": "/" })
                    .as_object()
                    .cloned()
                    .unwrap_or_default(),
            ),
            _ => continue,
        };
        let now = gesso_db::now_ms();
        let config_json = serde_json::to_string(&config)?;
        sqlx::query(
            "INSERT INTO site_extensions (site_id, extension_id, enabled, config_json, updated_at)
             VALUES (?, ?, 1, ?, ?)
             ON CONFLICT(site_id, extension_id) DO NOTHING",
        )
        .bind(site_id)
        .bind(extension_id)
        .bind(config_json)
        .bind(now)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Whether the site sets a font for all pages, read inside a transaction.
pub async fn has_font_in(conn: &mut SqliteConnection, id: &str) -> Result<bool, DbError> {
    let style = load_in(conn, id).await?.root_style();
    Ok(style.is_some_and(|style| style.contains_key("font-family")))
}

impl Appearance {
    /// The words of the menu, the header and the footer, for a search.
    pub(crate) fn texts(&self) -> Vec<gesso_db::search::Entry> {
        let entry = |id: String, text: &str, href: &str| gesso_db::search::Entry {
            id,
            text: text.to_owned(),
            href: href.to_owned(),
        };
        let menu = self.links.iter().enumerate();
        let mut texts: Vec<_> = menu
            .map(|(nr, link)| entry(format!("link-{nr}"), &link.label, &link.href))
            .collect();
        let button = self
            .header
            .as_ref()
            .and_then(|header| header.button.as_ref());
        texts.extend(button.map(|button| entry("button".into(), &button.label, &button.href)));
        let footer = self
            .footer
            .as_ref()
            .filter(|footer| !footer.text.is_empty());
        texts.extend(footer.map(|footer| entry("footer".into(), &footer.text, "")));
        texts
    }
}

pub async fn load(pool: &SqlitePool, id: &str) -> Result<Appearance, DbError> {
    let mut conn = pool.acquire().await?;
    load_in(&mut conn, id).await
}

/// The look around a draft site: with the drafts of the shared parts in its
/// header and footer.
pub(crate) async fn load_drafts(pool: &SqlitePool, id: &str) -> Result<Appearance, DbError> {
    let mut conn = pool.acquire().await?;
    let mut appearance = load_in(&mut conn, id).await?;
    if let Some(around) = &appearance.around {
        appearance.placed = around::blocks(&mut conn, id, None, around, Version::Draft).await?;
    }
    Ok(appearance)
}

impl Appearance {
    /// The blocks of the shared parts on every page, for the pages in `lang`.
    pub(crate) async fn globals_in(
        &self,
        conn: &mut SqliteConnection,
        id: &str,
        lang: &str,
        version: Version,
    ) -> Result<(Vec<Value>, Vec<Value>), DbError> {
        match &self.around {
            Some(around) => around::blocks(conn, id, Some(lang), around, version).await,
            None => Ok(self.globals()),
        }
    }
}

pub(crate) async fn load_in(conn: &mut SqliteConnection, id: &str) -> Result<Appearance, DbError> {
    let doc: Option<String> =
        sqlx::query_scalar("SELECT document FROM site_appearance WHERE site_id=?")
            .bind(id)
            .fetch_optional(&mut *conn)
            .await?;
    let mut appearance: Appearance = doc
        .map(|s| serde_json::from_str(&s))
        .transpose()?
        .unwrap_or_default();
    if !appearance.plugins.is_empty() {
        migrate_legacy_plugins(conn, id, &appearance.plugins).await?;
        appearance.plugins.clear();
        let body = serde_json::to_string(&appearance)?;
        sqlx::query("UPDATE site_appearance SET document=? WHERE site_id=?")
            .bind(body)
            .bind(id)
            .execute(&mut *conn)
            .await?;
    }
    if let Some(around) = &appearance.around {
        appearance.placed = around::blocks(conn, id, None, around, Version::Live).await?;
    }
    Ok(appearance)
}
/// Make shared parts of the components that sites had before, in one
/// transaction for each site. The pages stay as they are.
pub(crate) async fn make_parts(pool: &SqlitePool) -> Result<(), DbError> {
    let sites: Vec<String> = sqlx::query_scalar(
        "SELECT site_id FROM site_appearance
         WHERE json_array_length(document, '$.components') > 0",
    )
    .fetch_all(pool)
    .await?;
    for id in sites {
        let mut tx = gesso_db::begin_immediate(pool).await?;
        let mut doc = load_in(&mut tx, &id).await?;
        around::from_components(&mut tx, &id, &mut doc).await?;
        sqlx::query("UPDATE site_appearance SET document = ? WHERE site_id = ?")
            .bind(serde_json::to_string(&doc)?)
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        tracing::info!(site = %id, "the shared parts of the site have drafts of their own now");
    }
    Ok(())
}

async fn read(State(s): State<AppState>, Path(id): Path<String>) -> Res<Json<Shown>> {
    let mut doc = load_site(&s, &id).await?;
    let mut conn = s.pool.acquire().await.map_err(DbError::from)?;
    doc.offline = !crate::home::is_public(&mut conn, &id).await?;
    doc.several = gesso_db::translations::languages_in(&mut conn, &id)
        .await?
        .several();
    Ok(Json(doc.into()))
}
impl Appearance {
    /// Normalize a change before it is stored. `trusted` people may also change
    /// the custom head HTML and analytics, and turn on plugins. Returns the head
    /// tags that were left out.
    fn clean(&mut self, previous: &Appearance, trusted: bool) -> Res<Vec<RemovedTag>> {
        self.removed.clear();
        self.offline = false;
        self.several = false;
        // It has a screen of its own.
        self.code = previous.code.clone();
        let removed = apply_head_html(self, previous, trusted)?;
        apply_analytics(self, previous, trusted)?;
        if !self.plugins.is_empty() && !trusted {
            return Err(ApiError::forbidden("Only an owner can turn on plugins.").into());
        }
        let current = previous.is_blank().then_some(CURRENT_LOOK);
        self.design = match self.own.take() {
            Some(own) => {
                own.check(&previous.design)
                    .map_err(|message| Fail::field("own", message))?;
                own
            }
            None => previous.design.clone(),
        };
        self.around = self.around.take().or_else(|| previous.around.clone());
        self.look = self.look.or(previous.look).or(current);
        self.header = self.header.take().or_else(|| previous.header.clone());
        self.footer = self.footer.take().or_else(|| previous.footer.clone());
        let languages = self.languages.take();
        let languages = languages.or_else(|| previous.languages.clone());
        self.languages = languages.filter(|all| !all.is_empty());
        let favicon = self.favicon.take().filter(|s| !s.is_empty());
        self.favicon = favicon.and_then(|s| sanitize_favicon(&s));
        apply_webfont(self, previous)?;
        Ok(removed)
    }

    /// The menu as somebody reads it: one entry to a line, with its address.
    pub(crate) fn menu_lines(&self) -> Vec<String> {
        lines_of(&self.links)
    }

    /// Names of the parts that differ, for the audit log and webhooks.
    fn changed(&self, next: &Appearance) -> Vec<String> {
        let parts = |doc: &Appearance| json!(doc).as_object().cloned().unwrap_or_default();
        let (mut old, mut new) = (parts(self), parts(next));
        if self.is_blank() || self.look >= Some(BUTTONS_LOOK) {
            // Every site starts out with it, or gets it with a change that has a
            // name of its own, so it says nothing about the change.
            old.remove("look");
            new.remove("look");
        }
        let mut names: Vec<String> = old
            .keys()
            .chain(new.keys())
            .filter(|key| *key != "revision" && old.get(*key) != new.get(*key))
            .cloned()
            .collect();
        names.sort();
        names.dedup();
        names
    }
}

fn lines_of(links: &[MenuEntry]) -> Vec<String> {
    let line = |link: &MenuEntry| {
        let below = "– ".repeat(usize::from(link.depth));
        format!("{below}{} ({})", link.label, link.href)
    };
    links.iter().map(line).collect()
}

/// The page of the site at this address that visitors can open, to show a
/// change of what is around it: its id and its title.
pub(crate) async fn page_at(
    conn: &mut SqliteConnection,
    site: &str,
    slug: &str,
) -> Result<Option<(String, String)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, published_title FROM pages
         WHERE site_id = ? AND page_kind = 'page' AND published_at IS NOT NULL
           AND deleted_at IS NULL
         ORDER BY published_slug = ? DESC, published_slug <> '', id LIMIT 1",
    )
    .bind(site)
    .bind(slug)
    .fetch_optional(conn)
    .await?)
}

/// What a request about the look shows: the front page as it will be.
pub(crate) async fn front_frame(
    conn: &mut SqliteConnection,
    site: &str,
    slug: &str,
    request: &str,
) -> Result<Value, DbError> {
    let page = page_at(conn, site, slug).await?;
    let frame = |(id, title): (String, String)| crate::reviews::frame_of(request, &id, &title);
    Ok(json!({ "frames": page.map(frame).into_iter().collect::<Vec<_>>() }))
}

/// Store a cleaned document, record it, and tell the webhooks. Its `revision`
/// must be the current one.
pub(crate) async fn write_in(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    id: &str,
    mut doc: Appearance,
) -> Res<Appearance> {
    let previous = load_in(conn, id).await?;
    if !doc.plugins.is_empty() {
        migrate_legacy_plugins(conn, id, &doc.plugins).await?;
        doc.plugins.clear();
    }
    if doc.revision != previous.revision {
        return Err(stale());
    }
    for gone in previous.design.dropped(&doc.design) {
        design::check_unused(conn, id, &gone).await?;
    }
    around::settle(conn, id, &previous, &mut doc).await?;
    let designed = doc.design != previous.design || doc.theme != previous.theme;
    if designed && doc.look == Some(BUTTONS_LOOK) {
        doc.look = Some(SIZES_LOOK);
    }
    doc.revision = doc.revision.checked_add(1).ok_or_else(ApiError::internal)?;
    sqlx::query(
        "INSERT INTO site_appearance (site_id, revision, document) VALUES (?, ?, ?)
         ON CONFLICT(site_id) DO UPDATE SET revision = excluded.revision,
            document = excluded.document",
    )
    .bind(id)
    .bind(doc.revision)
    .bind(serde_json::to_string(&doc).map_err(DbError::from)?)
    .execute(&mut *conn)
    .await
    .map_err(DbError::from)?;
    if gesso_db::menus::refresh_in(conn, id).await? {
        let now = load_in(conn, id).await?;
        doc.links = now.links;
        doc.header = now.header;
        doc.languages = now.languages;
        doc.revision = now.revision;
    }
    let changed = previous.changed(&doc);
    if let Some(around) = &doc.around {
        doc.placed = around::blocks(conn, id, None, around, Version::Live).await?;
    }
    if changed.iter().any(|part| history::is_look(part)) {
        history::keep_in(conn, id, &previous, &doc, actor.user).await?;
    }
    gesso_db::audit::record(
        &mut *conn,
        "appearance.update",
        Some(actor.user),
        Some(id),
        actor.ip,
        Some(&changed.join(", ")),
    )
    .await?;
    let data = json!({ "siteId": id, "revision": doc.revision, "changed": changed });
    let name = "appearance.updated";
    crate::webhooks::queue_in(conn, &Event::Named { name, data }).await?;
    Ok(doc)
}

/// Check a change to the document of a site, and store the files of a new web
/// font. That can wait for the font service, so it happens before the
/// transaction that writes the change; [`write_in`] refuses the change if the
/// stored document is a newer one by then. Returns the head tags left out.
pub(crate) async fn prepare(
    s: &AppState,
    user: &AuthUser,
    id: &str,
    doc: &mut Appearance,
) -> Res<Vec<RemovedTag>> {
    let previous = load_site(s, id).await?;
    if doc.revision != previous.revision {
        return Err(stale());
    }
    if s.config.sandbox() && doc.webfont_url.is_some() {
        let why = if s.config.playground {
            "The playground loads no fonts from other sites. Choose one of the fonts that come with Gesso."
        } else {
            "The demo loads no fonts from other sites. Choose one of the fonts that come with Gesso."
        };
        return Err(Fail::field("webfont_url", why));
    }
    if s.config.sandbox() {
        if doc.head_html.is_some() && doc.head_html != previous.head_html {
            return Err(Fail::field(
                "head_html",
                "Custom head HTML is switched off here.",
            ));
        }
        if let Some(tags) = doc.analytics.as_ref() {
            if tags != &previous.analytics() {
                return Err(Fail::field(
                    "analytics",
                    "Analytics from other sites are switched off here.",
                ));
            }
        }
    }
    let removed = doc.clean(
        &previous,
        user.can(Permission::ManageSettings) && !s.config.sandbox(),
    )?;
    if doc.webfont.is_none() {
        fetch_webfont(s, doc).await;
    }
    Ok(removed)
}

fn stale() -> Fail {
    ApiError::conflict("Reload to see newer site changes.").into()
}

/// Write a checked document in one transaction. With `bypass`, only if the
/// site asks for no approval or an owner gave a reason to go ahead. The rebuild is
/// left to the caller.
async fn commit(
    s: &AppState,
    user: &AuthUser,
    ip: IpAddr,
    bypass: Option<&Bypass>,
    id: &str,
    doc: Appearance,
) -> Res<(Appearance, Owed)> {
    let mut tx = user.begin(&s.pool).await?;
    if let Some(bypass) = bypass {
        if approvals::required(&mut tx, id).await? {
            bypass
                .admit(&mut tx, user, id, "appearance.update")
                .await
                .map_err(Fail::from)?;
        }
    }
    let ip = ip.to_string();
    let actor = Actor::of(user, &ip);
    let doc = write_in(&mut tx, actor, id, doc).await?;
    let owed = owe(s);
    tx.commit().await.map_err(DbError::from)?;
    crate::webhooks::wake(s);
    Ok((doc, owed))
}

async fn save(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Wire(mut doc): Wire<Appearance>,
) -> Res<Json<Shown>> {
    user.require(Permission::ManageAppearance)?;
    let removed = prepare(&s, &user, &id, &mut doc).await?;
    let (mut doc, owed) = commit(&s, &user, ip, Some(&bypass), &id, doc).await?;
    owed.pay().await;
    doc.removed = removed;
    Ok(Json(doc.into()))
}

/// Returns the tags that were left out.
fn apply_head_html(
    doc: &mut Appearance,
    previous: &Appearance,
    owner: bool,
) -> Res<Vec<RemovedTag>> {
    if doc.head_html.is_none() {
        doc.head_html = previous.head_html.clone();
    } else if !owner {
        if doc.head_html != previous.head_html {
            return Err(ApiError::forbidden("only the owner can edit custom head HTML").into());
        }
    } else if let Some(head) = (doc.head_html.take())
        .and_then(|raw| check_head_html_with(&raw, previous.code().page_hosts()))
    {
        doc.head_html = Some(head.html).filter(|s| !s.is_empty());
        return Ok(head.removed);
    }
    Ok(Vec::new())
}

fn apply_analytics(doc: &mut Appearance, previous: &Appearance, owner: bool) -> Res<()> {
    let Some(tags) = doc.analytics.take() else {
        doc.analytics = previous.analytics.clone();
        return Ok(());
    };
    let tags = checked_tags(&tags)?;
    if !owner && tags != previous.analytics() {
        return Err(ApiError::forbidden("only the owner can change analytics").into());
    }
    doc.analytics = Some(tags).filter(|t| !t.is_empty());
    Ok(())
}

fn checked_tags(tags: &[AnalyticsTag]) -> Res<Vec<AnalyticsTag>> {
    if tags.len() > MAX_ANALYTICS_TAGS {
        return Err(Fail::field(
            "tags",
            "A site can have at most 8 analytics tags.",
        ));
    }
    let mut out: Vec<AnalyticsTag> = Vec::with_capacity(tags.len());
    for (i, tag) in tags.iter().enumerate() {
        let tag = tag
            .normalize()
            .map_err(|message| Fail::field(format!("tags.{i}"), message))?;
        if !out.contains(&tag) {
            out.push(tag);
        }
    }
    Ok(out)
}

/// Check the font settings. A new address leaves `webfont` empty until
/// [`fetch_webfont`] has seen to its files.
fn apply_webfont(doc: &mut Appearance, previous: &Appearance) -> Res<()> {
    let family = doc.webfont_family.take().filter(|f| !f.trim().is_empty());
    doc.webfont_family = family.and_then(|f| sanitize_webfont_family(&quote_families(&f)));
    doc.webfont = None;
    let Some(raw) = doc.webfont_url.take().filter(|url| !url.trim().is_empty()) else {
        return Ok(());
    };
    let Some(url) = sanitize_webfont_href(&raw) else {
        // A saved address from before the list existed must not block
        // unrelated changes, so it is dropped instead of refused.
        if previous.webfont_url.as_deref() == Some(raw.as_str()) {
            return Ok(());
        }
        return Err(Fail::field("webfont_url", UNSUPPORTED_FONT));
    };
    if previous.webfont_url.as_deref() == Some(url.as_str()) {
        doc.webfont.clone_from(&previous.webfont);
    }
    doc.webfont_url = Some(url);
    Ok(())
}

const UNSUPPORTED_FONT: &str = "Paste the address of a font from Google Fonts, Bunny Fonts, Fontshare or Adobe Fonts. It begins with https://.";

/// Store the font's files, or note why the page links to the service.
async fn fetch_webfont(s: &AppState, doc: &mut Appearance) {
    let Some(url) = doc.webfont_href() else {
        return;
    };
    let stored = crate::site::store_font(
        &url,
        &s.media_dir,
        s.config.webfont_test_base_url.as_deref(),
    )
    .await;
    let name = match &stored {
        Ok(font) => Some(font.family.clone()),
        Err(_) => crate::site::family_in_address(&url),
    };
    if doc.webfont_family.is_none() {
        doc.webfont_family = name.and_then(|name| {
            let generic = if name.ends_with("Mono") || name.ends_with("Code") {
                "monospace"
            } else if name.contains("Serif") && !name.contains("Sans") {
                "serif"
            } else {
                "sans-serif"
            };
            sanitize_webfont_family(&format!("\"{name}\", {generic}"))
        });
    }
    doc.webfont = Some(match stored {
        Ok(font) => Webfont {
            css: Some(font.css),
            files: font.files,
            bytes: font.bytes,
            reason: None,
        },
        Err(reason) => {
            let host = webfont_host(&url).map_or("", |h| h.host);
            tracing::warn!(host, reason, "web font is linked, not stored");
            Webfont {
                reason: Some(reason),
                ..Webfont::default()
            }
        }
    });
}

/// `Source Serif 4, serif` is not valid CSS without quotes: a bare name may
/// not have a word that starts with a digit. Quote every name with a space.
fn quote_families(list: &str) -> String {
    list.split(',')
        .map(str::trim)
        .map(|name| {
            if name.contains(' ') && !name.contains(['"', '\'']) {
                format!("\"{name}\"")
            } else {
                name.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Fetch the saved font again, after the service or the network was down.
async fn store_webfont_again(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
) -> Res<Json<Shown>> {
    user.require(Permission::ManageAppearance)?;
    let mut doc = load_site(&s, &id).await?;
    if doc.webfont_href().is_none() {
        return Err(ApiError::bad_request("This site has no web font.").into());
    }
    fetch_webfont(&s, &mut doc).await;
    // Pages look the same, so there is nothing to approve.
    let (doc, owed) = commit(&s, &user, ip, None, &id, doc).await?;
    owed.pay().await;
    Ok(Json(doc.into()))
}

async fn load_site(s: &AppState, id: &str) -> Res<Appearance> {
    gesso_db::sites::get(&s.pool, id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(load(&s.pool, id).await?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Analytics {
    tags: Vec<AnalyticsTag>,
}

impl WireBody for Analytics {
    const MAX_BYTES: usize = 16 * 1024;
    fn validate(&self) -> Res<()> {
        checked_tags(&self.tags).map(|_| ())
    }
}

fn analytics_json(doc: &Appearance) -> Value {
    let providers: Vec<Value> = AnalyticsProvider::ALL
        .iter()
        .map(|p| json!({ "id": p, "label": p.label() }))
        .collect();
    json!({ "tags": doc.analytics(), "providers": providers })
}

async fn read_analytics(State(s): State<AppState>, Path(id): Path<String>) -> Res<Json<Value>> {
    Ok(Json(analytics_json(&load_site(&s, &id).await?)))
}

async fn save_analytics(
    State(s): State<AppState>,
    Path(id): Path<String>,
    Extension(user): Extension<AuthUser>,
    ClientIp(ip): ClientIp,
    bypass: Bypass,
    Wire(body): Wire<Analytics>,
) -> Res<Json<Value>> {
    user.require(Permission::ManageSettings)?;
    if s.config.sandbox() {
        return Err(
            ApiError::forbidden("Analytics from other sites are switched off here.").into(),
        );
    }
    let mut doc = load_site(&s, &id).await?;
    doc.analytics = Some(checked_tags(&body.tags)?).filter(|t| !t.is_empty());
    let (doc, owed) = commit(&s, &user, ip, Some(&bypass), &id, doc).await?;
    let mut reply = analytics_json(&doc);
    reply["staticExport"] = owed.pay().await.into();
    Ok(Json(reply))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gesso_core::content::{new_id, Site};
    use serde_json::json;

    const HEAD: &str = r#"<meta name="google-site-verification" content="abc">"#;

    async fn site(pool: &SqlitePool) -> String {
        gesso_db::sites::create(
            pool,
            Site {
                id: new_id(),
                name: "Acme".into(),
                domain: "acme.test".into(),
                settings: Default::default(),
                created_at: 0,
            },
        )
        .await
        .unwrap()
        .id
    }

    /// Its pages are written out again after an update, though nobody edited them.
    #[tokio::test]
    async fn a_site_from_before_keeps_its_sizes_until_its_design_changes() {
        let app = crate::testkit::App::new().await;
        let olga = app.person("olga", "owner").await;
        let own = json!([{ "id": "lead", "name": "Large", "value": "30px" }, { "id": "small", "name": "Fine print" }]);
        let doc =
            json!({ "revision": 1, "links": [], "look": BUTTONS_LOOK, "design": { "type": own } });
        sqlx::query("INSERT INTO site_appearance(site_id,revision,document) VALUES(?,1,?)")
            .bind(crate::testkit::SITE)
            .bind(doc.to_string())
            .execute(&app.pool)
            .await
            .unwrap();
        let mut conn = app.pool.acquire().await.unwrap();
        let sizes = |doc: &Appearance| {
            let design = doc.shell(&HashSet::new()).design;
            ["small", "normal", "lead", "heading-l"]
                .map(|id| design.value(Group::Type, id).unwrap().to_owned())
        };
        let mut doc = load_in(&mut conn, crate::testkit::SITE).await.unwrap();
        assert_eq!(sizes(&doc), ["14px", "17px", "30px", "56px"]);
        doc.footer = Some(Footer {
            show: true,
            text: "Salem".into(),
            menu: false,
        });
        let actor = Actor {
            user: &olga.id,
            ip: None,
        };
        let mut doc = write_in(&mut conn, actor, crate::testkit::SITE, doc)
            .await
            .ok()
            .unwrap();
        assert_eq!(sizes(&doc), ["14px", "17px", "30px", "56px"]);

        doc.design.sizes.pop();
        let doc = write_in(&mut conn, actor, crate::testkit::SITE, doc)
            .await
            .ok()
            .unwrap();
        assert_eq!(
            sizes(&doc),
            ["0.875rem", "1.0625rem", "30px", "3.5rem"],
            "what the site chose stays"
        );
    }

    #[test]
    fn owner_empty_string_clears_saved_head_html() {
        let previous = Appearance {
            head_html: Some(HEAD.into()),
            ..Appearance::default()
        };
        let mut doc = Appearance {
            head_html: Some(String::new()),
            ..Appearance::default()
        };
        assert!(apply_head_html(&mut doc, &previous, true).is_ok());
        assert!(doc.head_html.is_none());
    }

    #[test]
    fn missing_head_html_keeps_the_previous_value() {
        let previous = Appearance {
            head_html: Some(HEAD.into()),
            ..Appearance::default()
        };
        let mut doc = Appearance::default();
        assert!(apply_head_html(&mut doc, &previous, true).is_ok());
        assert_eq!(doc.head_html.as_deref(), Some(HEAD));
    }

    #[tokio::test]
    async fn disabling_a_migrated_extension_survives_reload() {
        let pool = crate::http::test_pool().await;
        let site_id = site(&pool).await;
        let doc = json!({
            "revision": 1,
            "plugins": ["reading-time", "home-link"],
            "components": [],
            "links": []
        });
        sqlx::query("INSERT INTO site_appearance(site_id,revision,document) VALUES(?,1,?)")
            .bind(&site_id)
            .bind(doc.to_string())
            .execute(&pool)
            .await
            .unwrap();

        let conn = || async { pool.acquire().await.unwrap() };
        load(&pool, &site_id).await.unwrap();
        let reading = gesso_db::extensions::get(&mut *conn().await, &site_id, "reading-time")
            .await
            .unwrap()
            .unwrap();
        assert!(reading.enabled);
        gesso_db::extensions::set_enabled(&mut *conn().await, &site_id, "reading-time", false)
            .await
            .unwrap();

        load(&pool, &site_id).await.unwrap();
        let reading = gesso_db::extensions::get(&mut *conn().await, &site_id, "reading-time")
            .await
            .unwrap()
            .unwrap();
        assert!(
            !reading.enabled,
            "a later load must not turn a disabled migrated extension back on"
        );
        let home = gesso_db::extensions::get(&mut *conn().await, &site_id, "home-link")
            .await
            .unwrap()
            .unwrap();
        assert!(home.enabled);
        let stored: String =
            sqlx::query_scalar("SELECT document FROM site_appearance WHERE site_id=?")
                .bind(&site_id)
                .fetch_one(&pool)
                .await
                .unwrap();
        assert!(
            !stored.contains("plugins"),
            "legacy plugins must be stripped from the stored document: {stored}"
        );
    }
}
