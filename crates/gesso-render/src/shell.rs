//! What the site puts around every page: its theme colours, the header with
//! the site name and menu, and the footer.
//!
//! The menu needs no script. On a wide window it is a row of links. Where that
//! row no longer fits, a link to `#site-menu` opens it: the menu shows while it
//! is the target of the address, so following any link in it, also one to a
//! section of the same page, closes it again.

use crate::dark::Mode;
use crate::escape::{escape_attr_into, escape_text_into};
use crate::ext::{self, ExtensionRuntime};
use crate::model::{
    Alternate, ImageAsset, ImageVariant, RenderNode, RenderNodeKind, RenderPage, RenderSite,
};
use crate::modes::{modes_script, write_modes};
use crate::phrases::{self, Phrases, ENGLISH};
use crate::sanitize::{sanitize_url, UrlKind};
use crate::theme::{self, SiteTheme};
use crate::tongues::{leads, write_switch};
use gesso_core::design::Design;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::fmt::Write as _;

/// The theme, header and footer of a site.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteShell {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<SiteTheme>,
    /// Paint the whole window in the paper colour of the theme. Sites from
    /// before this existed keep a white window around their pages.
    #[serde(default)]
    pub fill: bool,
    /// Give buttons that lead nowhere the type of the site. On sites from
    /// before this existed they keep the one of the browser.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub buttons: bool,
    /// Names and styles of the theme that the site changed or added.
    #[serde(default, skip_serializing_if = "Design::is_empty")]
    pub design: Design,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub menu: Vec<MenuLink>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header: Option<SiteHeader>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footer: Option<SiteFooter>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MenuLink {
    pub label: String,
    pub href: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<MenuLink>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteHeader {
    /// Site name above the menu, both centred.
    pub center: bool,
    /// Line under the header.
    pub line: bool,
    /// The buttons for light and dark colours, on a site that offers them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub modes: bool,
    /// The other languages, on a site that has some.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub languages: bool,
    /// Shown instead of the name, which describes it. Its own `alt` is not used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<ImageAsset>,
    /// Button after the menu. Its `children` are not used.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<MenuLink>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteFooter {
    pub text: String,
    /// Repeat the links of the menu.
    pub menu: bool,
}

const CSS: &str = include_str!("shell.css");
/// Only for a header with a logo.
const LOGO_CSS: &str = ".site-name img{display:block;width:auto;height:44px;max-width:min(240px,52vw);object-fit:contain;object-position:0}.site-center .site-name img{height:72px;margin-inline:auto;object-position:50%}";
/// Twice the height of the largest logo, for sharp screens.
const LOGO_HEIGHT: u64 = 144;
const PHONE_CSS: &str = include_str!("shell-phone.css");

/// Around what is the page's own, so that a screen reader can go there.
pub(crate) const MAIN: &str = "<main id=\"site-content\">";
pub(crate) const MAIN_END: &str = "</main>";
/// The HTML of a page before, in and after what is its own.
#[must_use]
pub fn own_part(html: &str) -> (&str, &str, &str) {
    let found = html.split_once(MAIN).and_then(|(before, rest)| {
        let (own, after) = rest.rsplit_once(MAIN_END)?;
        Some((before, own, after))
    });
    found.unwrap_or(("", html, ""))
}

/// Out of sight until the keyboard reaches it.
pub(crate) const SKIP_CSS: &str = ".site-skip{position:absolute;z-index:20;inset:-99em auto auto 8px;padding:12px 18px;border-radius:6px;font:600 1rem/1.5 system-ui,sans-serif;color:#fff;background:#111}.site-skip:focus{top:8px;outline:2px solid #fff;outline-offset:-5px}";

/// Whether something of the site stands before the content of the page.
pub(crate) fn leads_up(tree: &RenderNode) -> bool {
    let at = (tree.children.iter()).position(|c| c.kind == RenderNodeKind::Content);
    at.is_some_and(|at| at > 0)
}

/// The first thing the Tab key finds on such a page.
pub(crate) fn write_skip(out: &mut String, site: &RenderSite) {
    out.push_str("<a class=\"site-skip\" href=\"#site-content\">");
    escape_text_into(words(site).skip, out);
    out.push_str("</a>");
}

fn words(site: &RenderSite) -> Phrases {
    phrases::of(&site.lang).unwrap_or(ENGLISH)
}

/// Rough width of a run of text in ems. Only decides where the menu folds.
fn ems(text: &str) -> f64 {
    text.chars()
        .map(|c| if c >= '\u{1100}' { 1.0 } else { 0.58 })
        .sum()
}

/// Window width up to which the header folds its menu behind a button.
fn fold_at(site: &RenderSite, header: &SiteHeader) -> u32 {
    let links: f64 = site.shell.menu.iter().map(|l| ems(&l.label) * 16.0).sum();
    let gaps = site.shell.menu.len() as f64 * 36.0;
    let action = header
        .action
        .as_ref()
        .map_or(0.0, |a| ems(&a.label) * 16.0 + 64.0);
    let name = if header.center {
        0.0
    } else if header.logo.is_some() {
        240.0 + 32.0
    } else {
        ems(&site.name) * 19.0 + 32.0
    };
    let modes = if header.modes && modes_script(&site.shell).is_some() {
        150.0
    } else {
        0.0
    };
    (links + gaps + action + modes + name + 48.0).clamp(480.0, 1120.0) as u32
}

/// Of a header without a menu, whose switch for light and dark is always in sight.
const TOOLS_CSS: &str = ".site-tools{display:flex;align-items:center;gap:8px 16px}.site-tools .site-action{padding:9px 18px;border-radius:6px;font-weight:600;color:var(--site-on-accent);background:var(--site-accent)}";

/// Styles of the theme, header and footer of a page whose other CSS is `css`.
/// Without it, every name of the theme is there.
pub(crate) fn stylesheet(
    site: &RenderSite,
    alternates: &[Alternate],
    header: bool,
    footer: bool,
    css: Option<&[&str]>,
) -> String {
    let shell = &site.shell;
    let fallback = SiteTheme::default();
    let theme = shell.theme.as_ref().unwrap_or(&fallback);
    let mut out = String::new();
    // The canvas has every name, and turns dark when it is asked to.
    let dark = match css {
        Some(_) => Mode::of(shell),
        None => Mode::of(shell).map(|_| Mode::Preview),
    };
    let fill = (shell.fill || dark.is_some()) && shell.theme.is_some();
    let uses = css.is_none_or(|css| css.iter().any(|css| css.contains(theme::TOKEN)));
    if fill || header || footer || uses {
        out.push_str(&theme::tokens(theme, &shell.design, css, dark));
    }
    if fill {
        out.push_str(&theme::fill(theme, dark));
    }
    if !header && !footer {
        return out;
    }
    out.extend(CSS.lines());
    if shell.theme.is_none() {
        // Nothing around them sets a font or background.
        out.push_str(".site-header,.site-footer{font-family:system-ui,sans-serif;background:var(--site-paper)}");
    }
    if let Some(h) = shell.header.as_ref().filter(|_| header) {
        if h.logo.is_some() {
            out.push_str(LOGO_CSS);
        }
        let modes = h.modes && modes_script(shell).is_some();
        if css.is_some() && modes {
            out.extend(crate::blocks::rules_of("gesso-modes"));
        }
        let languages = h.languages && leads(site, alternates);
        if css.is_some() && languages {
            out.extend(crate::blocks::rules_of("gesso-languages"));
        }
        if (modes || languages) && shell.menu.is_empty() {
            out.push_str(TOOLS_CSS);
        }
        let _ = write!(out, "@media (max-width:{}px){{", fold_at(site, h));
        out.extend(PHONE_CSS.lines());
        out.push('}');
    }
    out
}

pub(crate) fn has(node: &RenderNode, kind: RenderNodeKind) -> bool {
    node.kind == kind || node.children.iter().any(|c| has(c, kind))
}

/// `/about/#team` and `/about` are both the page `about`.
pub(crate) fn is_page(href: &str, slug: &str) -> bool {
    href.strip_prefix('/')
        .is_some_and(|path| path.trim_end_matches('/') == slug.trim_matches('/'))
}

fn link(
    out: &mut String,
    site: &RenderSite,
    ext: &ExtensionRuntime,
    slug: Option<&str>,
    class: &str,
    link: &MenuLink,
) {
    link_around(out, site, ext, (slug, class, &link.href), |out| {
        escape_text_into(&link.label, out);
    });
}

fn link_around(
    out: &mut String,
    site: &RenderSite,
    ext: &ExtensionRuntime,
    (slug, class, href): (Option<&str>, &str, &str),
    inside: impl FnOnce(&mut String),
) {
    let Some(href) = sanitize_url(href, UrlKind::Link) else {
        return;
    };
    out.push_str("<a");
    if !class.is_empty() {
        let _ = write!(out, " class=\"{class}\"");
    }
    out.push_str(" href=\"");
    escape_attr_into(&href, out);
    out.push('"');
    if slug.is_some_and(|slug| is_page(&href, slug)) {
        out.push_str(" aria-current=\"page\"");
    }
    if let Some((rel, new_tab)) = ext::external_rel(ext, site, &href) {
        let target = if new_tab { " target=\"_blank\"" } else { "" };
        let _ = write!(out, " rel=\"{rel}\"{target}");
    }
    out.push('>');
    inside(out);
    out.push_str("</a>");
}

/// The logo of a site. A stored picture can be far larger than a header, so the
/// smallest copy that is sharp enough stands for it.
fn write_logo(out: &mut String, logo: &ImageAsset, name: &str) {
    let size = logo
        .width
        .zip(logo.height)
        .filter(|(w, h)| *w > 0 && *h > 0);
    let enough = |v: &&ImageVariant| {
        size.is_some_and(|(w, h)| u64::from(v.width) * u64::from(h) >= LOGO_HEIGHT * u64::from(w))
    };
    let copies = logo.variants.iter().filter(enough);
    let src = copies
        .min_by_key(|v| (v.width, !v.is_webp()))
        .map_or(&logo.src, |v| &v.src);
    let Some(src) = sanitize_url(src, UrlKind::Resource) else {
        return escape_text_into(name, out);
    };
    out.push_str("<img src=\"");
    escape_attr_into(&src, out);
    out.push('"');
    if let Some((w, h)) = size {
        let _ = write!(out, " width=\"{w}\" height=\"{h}\"");
    }
    out.push_str(" alt=\"");
    escape_attr_into(name, out);
    out.push_str("\">");
}

/// The links of the menu, each with those below it.
fn write_menu(out: &mut String, site: &RenderSite, slug: Option<&str>, ext: &ExtensionRuntime) {
    if site.shell.menu.is_empty() {
        return;
    }
    out.push_str("<ul>");
    for group in &site.shell.menu {
        let more = !group.children.is_empty();
        out.push_str(if more {
            "<li class=\"site-more\">"
        } else {
            "<li>"
        });
        link(out, site, ext, slug, "", group);
        if more {
            out.push_str("<ul>");
            for child in &group.children {
                out.push_str("<li>");
                link(out, site, ext, slug, "", child);
                out.push_str("</li>");
            }
            out.push_str("</ul>");
        }
        out.push_str("</li>");
    }
    out.push_str("</ul>");
}

/// The menu on its own, wherever a page has it.
pub(crate) fn write_links(
    out: &mut String,
    site: &RenderSite,
    slug: Option<&str>,
    class: &str,
    ext: &ExtensionRuntime,
) {
    if site.shell.menu.is_empty() {
        return;
    }
    let label = words(site).menu;
    let _ = write!(out, "<nav class=\"{class}\" aria-label=\"{label}\">");
    write_menu(out, site, slug, ext);
    out.push_str("</nav>");
}

/// `slug` is the page around the header, or `None` on the 404 page.
pub(crate) fn write_header(
    out: &mut String,
    site: &RenderSite,
    (slug, alternates): (Option<&str>, &[Alternate]),
    ext: &ExtensionRuntime,
) {
    let Some(header) = &site.shell.header else {
        return;
    };
    let menu = &site.shell.menu;
    out.push_str("<header class=\"site-header");
    if header.center {
        out.push_str(" site-center");
    }
    if header.line {
        out.push_str(" site-line");
    }
    out.push_str("\">");
    link_around(
        out,
        site,
        ext,
        (slug, "site-name", &site.home()),
        |out| match &header.logo {
            Some(logo) => write_logo(out, logo, &site.name),
            None => escape_text_into(&site.name, out),
        },
    );
    let modes = header.modes && modes_script(&site.shell).is_some();
    let languages = header.languages && leads(site, alternates);
    let more = |out: &mut String| {
        if languages {
            write_switch(out, site, alternates, "gesso-languages");
        }
        if modes {
            write_modes(out, site, "gesso-modes");
        }
    };
    if (modes || languages) && menu.is_empty() {
        // A menu button would open nothing but the switch.
        out.push_str("<div class=\"site-tools\">");
        if let Some(action) = &header.action {
            link(out, site, ext, None, "site-action", action);
        }
        more(out);
        out.push_str("</div>");
    } else if !menu.is_empty() || header.action.is_some() {
        let words = words(site);
        let _ = write!(
            out,
            "<a class=\"site-menu-button\" href=\"#site-menu\">{}</a><nav class=\"site-menu\" id=\"site-menu\" tabindex=\"-1\" aria-label=\"{}\"><a class=\"site-menu-button\" href=\"#\">{}</a>",
            words.menu, words.menu, words.close
        );
        write_menu(out, site, slug, ext);
        if let Some(action) = &header.action {
            link(out, site, ext, None, "site-action", action);
        }
        more(out);
        // A tap next to the open menu closes it.
        out.push_str(
            "</nav><a class=\"site-shade\" href=\"#\" tabindex=\"-1\" aria-hidden=\"true\"></a>",
        );
    }
    out.push_str("</header>");
}

pub(crate) fn write_footer(
    out: &mut String,
    site: &RenderSite,
    slug: Option<&str>,
    ext: &ExtensionRuntime,
) {
    let Some(footer) = &site.shell.footer else {
        return;
    };
    out.push_str("<footer class=\"site-footer\"><p><strong>");
    escape_text_into(&site.name, out);
    out.push_str("</strong>");
    escape_text_into(&footer.text, out);
    out.push_str("</p>");
    if footer.menu && !site.shell.menu.is_empty() {
        out.push_str("<nav aria-label=\"");
        escape_attr_into(&site.name, out);
        out.push_str("\">");
        write_menu(out, site, slug, ext);
        out.push_str("</nav>");
    }
    out.push_str("</footer>");
}

/// Header, footer and styles for a page the editor draws itself.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DrawnShell {
    pub css: String,
    /// Of galleries, callouts, folds and buttons in rich text. They belong after
    /// the other styles of rich text, which the canvas has itself.
    pub parts: String,
    pub header: String,
    pub footer: String,
}

/// The same markup and styles a published page gets. All names and styles of
/// the theme are there, because the open draft may start to use them.
#[must_use]
pub fn draw_shell(
    site: &RenderSite,
    slug: &str,
    alternates: &[Alternate],
    ext: &ExtensionRuntime,
) -> DrawnShell {
    let shell = &site.shell;
    let mut out = DrawnShell {
        css: crate::css::all_looks(&shell.design)
            + &stylesheet(
                site,
                alternates,
                shell.header.is_some(),
                shell.footer.is_some(),
                None,
            )
            + &crate::blocks::whole_stylesheet(shell.buttons),
        parts: crate::richtext::parts_stylesheet().collect(),
        ..DrawnShell::default()
    };
    write_header(&mut out.header, site, (Some(slug), alternates), ext);
    write_footer(&mut out.footer, site, Some(slug), ext);
    if gesso_core::languages::is_rtl(&site.lang) {
        out.css.push_str(crate::sides::DRAWN);
    }
    if let Some(sides) = crate::sides::Sides::of(site) {
        for part in [&mut out.header, &mut out.footer] {
            sides.write(&std::mem::take(part), part);
        }
    }
    out
}

/// The page for an address without a page, in the language of the site.
#[must_use]
pub fn not_found(site: &RenderSite) -> RenderPage {
    let words = words(site);
    let node = |id: &str, kind, text: &str| RenderNode::new(id, kind).with_text(text);
    let tree = standing("clamp(72px, 16vh, 160px)").with_children(vec![
        node("h", RenderNodeKind::Heading, words.missing)
            .with_level(1)
            .with_style_prop("margin", "0")
            .with_style_prop("font-size", "clamp(2.25rem, 6vw, 3.75rem)")
            .with_style_prop("line-height", "1.1"),
        node("p", RenderNodeKind::Text, words.missing_text)
            .with_style_prop("margin", "20px 0 32px")
            .with_style_prop("max-width", "34em")
            .with_style_prop("font-size", "1.125rem")
            .with_style_prop("line-height", "1.6")
            .with_style_prop("color", "var(--site-muted)"),
        node("home", RenderNodeKind::Link, words.home)
            .with_href(site.home())
            .with_style_prop("color", "var(--site-link)")
            .with_style_prop("font-size", "1.125rem"),
    ]);
    let mut page = RenderPage::new(NOT_FOUND, "", words.missing, tree);
    page.seo.noindex = true;
    page
}

/// The section of a page that Gesso writes itself.
fn standing(top: &str) -> RenderNode {
    RenderNode::new("root", RenderNodeKind::Section)
        .with_style_prop("padding-top", top)
        .with_style_prop("padding-bottom", "96px")
        .with_style_prop("padding-left", "var(--site-gutter)")
        .with_style_prop("padding-right", "var(--site-gutter)")
}

const NOT_FOUND: &str = "404";
const OWN: &str = "gesso";

/// Pages without an address of their own have no canonical one, and are not
/// what any link in the menu leads to.
pub(crate) fn has_address(page: &RenderPage) -> bool {
    page.id != NOT_FOUND && page.id != OWN
}

/// Never part of what somebody typed: text is escaped, and formatted text has
/// no comments.
pub(crate) const SLOT: &str = "<!--gesso-->";
const NO_TITLE: &str = "<title></title>";

/// For what the server puts in the slot. Fonts and colours are the site's.
pub(crate) const FORM_CSS: &str = include_str!("form.css");

/// A page in the look of the site whose title and content are only known when
/// somebody asks for it, such as one with a form. See [`fill_slot`].
#[must_use]
pub fn own_page() -> RenderPage {
    let slot = RenderNode::new("slot", RenderNodeKind::Slot);
    let tree = standing("clamp(48px, 10vh, 96px)").with_children(vec![slot]);
    RenderPage::new(OWN, "", "", tree)
}

/// Put `content`, which is HTML, and `title`, which is text, into the HTML of
/// a written [`own_page`].
#[must_use]
pub fn fill_slot(html: &str, title: &str, content: &str) -> String {
    let mut head = String::from("<title>");
    escape_text_into(title, &mut head);
    head.push_str("</title>");
    // From the end, so that nothing put in is searched.
    html.replacen(SLOT, content, 1).replacen(NO_TITLE, &head, 1)
}

/// The site with English as its language when the 404 page can only be in
/// English, so that browsers and screen readers read it as what it is.
#[must_use]
pub fn not_found_site(site: &RenderSite) -> Cow<'_, RenderSite> {
    if phrases::of(&site.lang).is_some() {
        return Cow::Borrowed(site);
    }
    Cow::Owned(RenderSite {
        lang: "en".into(),
        ..site.emptied()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{render_page, RenderOptions};

    fn link(label: &str, href: &str) -> MenuLink {
        MenuLink {
            label: label.into(),
            href: href.into(),
            children: Vec::new(),
        }
    }

    fn site(slug: &str) -> RenderSite {
        let tree = RenderNode::new("root", RenderNodeKind::Container).with_children(vec![
            RenderNode::new("top", RenderNodeKind::SiteHeader),
            RenderNode::new("h", RenderNodeKind::Heading).with_text("Hi"),
            RenderNode::new("end", RenderNodeKind::SiteFooter),
        ]);
        let mut site = RenderSite::single(RenderPage::new("p", slug, "Home", tree));
        site.name = "Casa <Lume>".into();
        site.shell = SiteShell {
            theme: Some(SiteTheme::default()),
            fill: true,
            buttons: false,
            design: Design::default(),
            menu: vec![
                MenuLink {
                    children: vec![link("Oak & ash", "/oak")],
                    ..link("Work", "/work")
                },
                link("About", "/about/"),
                link("Team", "/about#team"),
            ],
            header: Some(SiteHeader {
                action: Some(link("Book", "https://book.example.com/")),
                ..SiteHeader::default()
            }),
            footer: Some(SiteFooter {
                text: "Lisbon".into(),
                menu: true,
            }),
        };
        site
    }

    fn html(site: &RenderSite) -> String {
        let page = render_page(site, &site.pages[0], &RenderOptions::default());
        page.unwrap().html
    }

    #[test]
    fn a_keyboard_and_a_screen_reader_find_the_content() {
        use RenderNodeKind::{Container, Content, SiteFooter, SiteHeader, Text};
        let mut site = site("home");
        let own = RenderNode::new("p", Text).with_text("Own");
        let own = RenderNode::new("own", Content).with_child(own);
        let with = |children| RenderNode::new("root", Container).with_children(children);
        site.pages[0].tree = with(vec![
            RenderNode::new("top", SiteHeader),
            own.clone(),
            RenderNode::new("end", SiteFooter),
        ]);
        let page = html(&site);
        let body = page.split("<body>").nth(1).unwrap();
        let skip = "<a class=\"site-skip\" href=\"#site-content\">Skip to content</a>";
        assert!(body.starts_with(skip), "{body}");
        assert!(body.contains("</header><main id=\"site-content\"><p>Own</p></main><footer"));
        assert!(page.contains(".site-skip:focus{"));

        // With nothing before the content there is nothing to skip.
        site.pages[0].tree = with(vec![own, RenderNode::new("end", SiteFooter)]);
        let page = html(&site);
        assert!(!page.contains("site-skip"));
        assert_eq!(page.matches("<main").count(), 1);

        for page in [not_found(&site), own_page()] {
            let page = render_page(&site, &page, &RenderOptions::default()).unwrap();
            assert_eq!(page.html.matches("<main ").count(), 1);
        }
        site.lang = "pt-BR".into();
        site.pages[0].tree = with(vec![RenderNode::new("top", SiteHeader)]);
        site.pages[0]
            .tree
            .children
            .push(RenderNode::new("own", Content));
        assert!(html(&site).contains(">Ir para o conteúdo</a>"));
    }

    #[test]
    fn header_has_name_menu_and_a_button_that_needs_no_script() {
        let html = html(&site("about"));
        assert!(html.contains("<a class=\"site-name\" href=\"/\">Casa &lt;Lume&gt;</a>"));
        assert!(html.contains("<a class=\"site-menu-button\" href=\"#site-menu\">Menu</a>"));
        assert!(html.contains("<nav class=\"site-menu\" id=\"site-menu\" tabindex=\"-1\""));
        assert!(html.contains("<li class=\"site-more\"><a href=\"/work\">Work</a><ul><li><a href=\"/oak\">Oak &amp; ash</a></li></ul></li>"));
        assert!(html.contains("<a href=\"/about/\" aria-current=\"page\">About</a>"));
        assert!(html.contains("<a href=\"/about#team\">Team</a>"));
        assert!(html.contains("<a class=\"site-action\" href=\"https://book.example.com/\">"));
        assert!(html.contains("<p><strong>Casa &lt;Lume&gt;</strong>Lisbon</p>"));
        assert!(!html.contains("<script"), "{html}");
    }

    #[test]
    fn a_switch_for_the_colours_needs_no_menu_around_it() {
        let mut site = site("about");
        site.shell.design = serde_json::from_value(serde_json::json!({"dark": "choice"})).unwrap();
        site.shell.header.as_mut().unwrap().modes = true;
        let full = html(&site);
        assert!(
            full.contains("href=\"#site-menu\"") && !full.contains("site-tools"),
            "{full}"
        );
        site.shell.menu.clear();
        let bare = html(&site);
        assert!(!bare.contains("href=\"#site-menu\""), "{bare}");
        let tools = "<div class=\"site-tools\"><a class=\"site-action\" href=\"https://book.example.com/\">";
        assert!(
            bare.contains(tools) && bare.contains(".site-tools{display:flex"),
            "{bare}"
        );
        assert!(
            bare.contains("<div class=\"gesso-modes\" role=\"group\""),
            "{bare}"
        );
    }

    #[test]
    fn the_footer_repeats_every_link_of_the_menu() {
        let html = html(&site(""));
        let footer = html.split("<footer").nth(1).unwrap();
        assert!(footer.contains(
            "<a href=\"/work\">Work</a><ul><li><a href=\"/oak\">Oak &amp; ash</a></li></ul></li>"
        ));
        // The arrow belongs to a menu that opens, and a phone shows none.
        for css in [CSS, PHONE_CSS] {
            assert!(css.contains("\n.site-menu .site-more>a::after{"));
        }
    }

    #[test]
    fn a_page_without_a_shell_gets_none_of_its_styles() {
        let page = RenderPage::new(
            "p",
            "",
            "Home",
            RenderNode::new("h", RenderNodeKind::Heading).with_text("Hi"),
        );
        let html = html(&RenderSite::single(page));
        assert!(!html.contains("--site-") && !html.contains("site-header"));
    }

    #[test]
    fn tokens_come_with_the_first_block_that_uses_one() {
        let button = RenderNode::new("b", RenderNodeKind::Button)
            .with_text("Go")
            .with_href("/go")
            .with_style_prop("background-color", "var(--site-accent)");
        let html = html(&RenderSite::single(RenderPage::new(
            "p", "", "Home", button,
        )));
        assert!(html.contains("--site-accent:#18181b;"), "{html}");
        assert!(!html.contains("html{background"));
    }

    /// A site that knows nothing of names and styles gets nothing of them.
    #[test]
    fn a_page_has_only_the_looks_and_names_it_uses() {
        let page = |tree| {
            let mut site = site("");
            site.pages[0].tree = tree;
            html(&site)
        };
        let text = |id: &str| RenderNode::new(id, RenderNodeKind::Text).with_text("Words");
        let bare = page(text("a"));
        assert!(
            !bare.contains("--site-text") && !bare.contains(".t-") && !bare.contains("--site-c-")
        );
        let mut lead = text("a").with_style_prop("color", "#ff0000");
        lead.look = Some("lead".into());
        let dressed = page(lead);
        assert!(dressed.contains("class=\"t-lead a\""), "{dressed}");
        assert!(
            dressed.contains(";--site-text-lead:1.3125rem}"),
            "{dressed}"
        );
        assert!(!dressed.contains(".t-title"));
        // A look that is gone leaves the block as it is without one.
        let mut gone = text("a");
        gone.look = Some("gone".into());
        assert_eq!(page(gone), bare);
    }

    #[test]
    fn the_menu_folds_earlier_when_it_is_longer() {
        let mut site = site("");
        let header = SiteHeader::default();
        let short = fold_at(&site, &header);
        site.name = "Bundesverband der Schornsteinfegerinnen und Schornsteinfeger".into();
        assert!(fold_at(&site, &header) > short + 200);
        site.shell.menu.clear();
        site.name = "A".into();
        assert_eq!(fold_at(&site, &header), 480);
    }

    #[test]
    fn unsafe_addresses_are_left_out() {
        let mut site = site("");
        site.shell.menu = vec![link("Bad", "javascript:alert(1)")];
        assert!(!html(&site).contains("javascript"));
    }

    #[test]
    fn a_page_of_the_server_has_the_look_of_the_site_and_no_address() {
        let mut site = site("");
        let page = |tree| RenderPage { tree, ..own_page() };
        let tree = std::mem::replace(
            &mut site.pages[0].tree,
            RenderNode::new("root", RenderNodeKind::Container),
        );
        let mut around = tree.children.into_iter();
        let around = [around.next().unwrap(), own_page().tree];
        let page =
            page(RenderNode::new("r", RenderNodeKind::Container).with_children(around.into()));
        let empty = render_page(&site, &page, &RenderOptions::default()).unwrap();
        let html = fill_slot(&empty.html, "Q & <A>", "<p>$1 <title></title></p>");
        assert!(html.contains("<title>Q &amp; &lt;A&gt;</title>"), "{html}");
        assert!(
            html.contains("<p>$1 <title></title></p></section>"),
            "{html}"
        );
        assert!(html.contains("class=\"site-name\"") && html.contains(".site-form"));
        assert!(html.contains("--site-accent:"));
        assert!(!html.contains(SLOT) && !html.contains("canonical"));
        assert!(!html.contains("aria-current="));
        // The words of a site cannot open a slot of their own.
        site.name = SLOT.into();
        let twice = render_page(&site, &page, &RenderOptions::default()).unwrap();
        assert_eq!(twice.html.matches(SLOT).count(), 1);
    }

    #[test]
    fn missing_page_speaks_the_language_of_the_site() {
        let mut site = site("");
        site.lang = "pt-BR".into();
        let page = not_found(&site);
        assert_eq!(page.title, "Página não encontrada");
        assert!(page.seo.noindex);
        assert_eq!(not_found_site(&site).lang, "pt-BR");
        site.lang = "eu".into();
        assert_eq!(not_found(&site).title, "Page not found");
        assert_eq!(not_found_site(&site).lang, "en");
    }
}
