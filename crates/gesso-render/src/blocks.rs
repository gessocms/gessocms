//! Blocks with a shape of their own. Those that are one element, such as an
//! icon, a film or the menu, the server also draws for the canvas, so that both
//! show the same. Others give a tag and a class to the blocks inside them: a
//! list, a quote, a table, tabs.

use crate::addon::{self, Given};
use crate::escape::{escape_attr_into, escape_text_into};
use crate::ext::{self, ExtensionRuntime, Heading};
use crate::html::{write_href, write_picture, ImageView};
use crate::model::{
    Alternate, Crumb, ImageAsset, RenderNode, RenderNodeKind, RenderPage, RenderSite,
};
use crate::modes;
use crate::sanitize::{sanitize_url, UrlKind};
use crate::shell;
use crate::tongues;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fmt::Write as _;

/// What only some kinds of block have.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Special {
    /// Name of a drawing in the registry.
    Icon(String),
    /// A film of the media library.
    Film(Box<ImageAsset>),
    /// The fields of a form, as HTML that the server wrote.
    Form(String),
    /// The setting that is on or off: fold-out text that is open from the
    /// start, a menu with its links below each other, or a frame of another
    /// site that loads after a click.
    On,
    Marks(Marks),
    /// What it is in the list, quote or table around it.
    Place(Place),
    /// What a block of an add-on shows.
    Addon(Box<Given>),
}

/// What stands in front of each line of a list. Points without it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Marks {
    Numbers,
    Ticks,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Place {
    /// In a list.
    Line,
    /// What somebody said.
    Words,
    /// Who said it.
    Source,
    Row,
    Cell,
    /// Names the column below it.
    ColumnHead,
    /// Names the row beside it.
    RowHead,
}

impl Place {
    pub(crate) fn tag(self) -> &'static str {
        match self {
            Self::Line => "li",
            Self::Words => "blockquote",
            Self::Source => "figcaption",
            Self::Row => "tr",
            Self::Cell => "td",
            Self::ColumnHead | Self::RowHead => "th",
        }
    }
}

/// The page around a block, for those that show something of it.
#[derive(Clone, Copy)]
pub(crate) struct Around<'a> {
    pub slug: Option<&'a str>,
    pub title: &'a str,
    pub crumbs: &'a [Crumb],
    pub alternates: &'a [Alternate],
    pub headings: &'a [Heading],
    /// The whole page.
    pub tree: &'a RenderNode,
}

const CSS: &str = include_str!("blocks.css");

/// A button that leads nowhere yet. A browser gives such an element a font of its own.
pub(crate) const BUTTON: &str = "gesso-button";

/// The styles for one kind of block. Each starts with its class in a comment.
pub(crate) fn rules_of(class: &str) -> impl Iterator<Item = &'static str> {
    let start = format!("/* {class} */");
    let lines = CSS.lines().skip_while(move |line| *line != start).skip(1);
    lines.take_while(|line| !line.starts_with("/*"))
}

fn class_of(kind: RenderNodeKind) -> Option<&'static str> {
    Some(match kind {
        RenderNodeKind::Icon => "gesso-icon",
        RenderNodeKind::Video => "gesso-video",
        RenderNodeKind::Divider => "gesso-line",
        RenderNodeKind::Accordion => "gesso-fold",
        RenderNodeKind::Logo => "gesso-logo",
        RenderNodeKind::Menu => "gesso-menu",
        RenderNodeKind::Form => "site-form",
        RenderNodeKind::List => "gesso-list",
        RenderNodeKind::Quote => "gesso-quote",
        RenderNodeKind::Table => "gesso-sheet",
        RenderNodeKind::Tabs => "gesso-tabs",
        RenderNodeKind::Code => "gesso-code",
        RenderNodeKind::Audio => "gesso-audio",
        RenderNodeKind::Breadcrumbs => "gesso-crumbs",
        RenderNodeKind::Contents => "gesso-toc",
        RenderNodeKind::Search => "gesso-search",
        RenderNodeKind::Modes => "gesso-modes",
        RenderNodeKind::Languages => "gesso-languages",
        RenderNodeKind::Addon => addon::BOX,
        _ => return None,
    })
}

/// The classes of a block that other blocks stand in.
pub(crate) fn class_of_box(node: &RenderNode) -> Option<&'static str> {
    match (node.kind, &node.special) {
        (RenderNodeKind::List, Some(Special::Marks(Marks::Ticks))) => {
            Some("gesso-list gesso-ticks")
        }
        (RenderNodeKind::List, Some(Special::Marks(Marks::None))) => Some("gesso-list gesso-bare"),
        (
            RenderNodeKind::Accordion
            | RenderNodeKind::List
            | RenderNodeKind::Quote
            | RenderNodeKind::Table
            | RenderNodeKind::Tabs,
            _,
        ) => class_of(node.kind),
        _ => None,
    }
}

/// What such a block says about itself besides its class.
pub(crate) fn write_attrs(out: &mut String, node: &RenderNode) {
    match (node.kind, &node.special) {
        // Without a mark Safari does not call it a list.
        (RenderNodeKind::List, Some(Special::Marks(Marks::Ticks | Marks::None))) => {
            out.push_str(" role=\"list\"");
        }
        // It scrolls by itself where it is too wide, also with the keyboard.
        (RenderNodeKind::Table, _) => {
            if let Some(name) = node.text.as_deref().filter(|t| !t.is_empty()) {
                out.push_str(" role=\"region\"");
                attr(out, "aria-label", name);
            }
            out.push_str(" tabindex=\"0\"");
        }
        (_, Some(Special::Place(Place::ColumnHead))) => out.push_str(" scope=\"col\""),
        (_, Some(Special::Place(Place::RowHead))) => out.push_str(" scope=\"row\""),
        _ => {}
    }
}

/// The fold-out texts of one block of tabs. They share a name, so that opening
/// one closes the others, and one is open from the start.
pub(crate) struct Tabs {
    name: usize,
    open: bool,
}

impl Tabs {
    pub(crate) fn of(node: &RenderNode, name: usize) -> Option<Self> {
        (node.kind == RenderNodeKind::Tabs).then(|| Self {
            name,
            open: !(node.children.iter()).any(|c| c.special == Some(Special::On)),
        })
    }

    /// `out` ends with `child`, written from `start` on.
    pub(crate) fn join(&mut self, out: &mut String, start: usize, child: &RenderNode) {
        const TAG: &str = "<details";
        if child.kind != RenderNodeKind::Accordion {
            return;
        }
        if let Some(at) = out[start..].find(TAG) {
            let open = match std::mem::take(&mut self.open) {
                true => " open",
                false => "",
            };
            let more = format!(" name=\"tabs-{}\"{open}", self.name);
            out.insert_str(start + at + TAG.len(), &more);
        }
    }
}

/// Styles of the blocks on this page.
pub(crate) fn stylesheet(tree: &RenderNode, buttons: bool, ext: &ExtensionRuntime) -> String {
    const KINDS: [RenderNodeKind; 18] = [
        RenderNodeKind::Icon,
        RenderNodeKind::Video,
        RenderNodeKind::Divider,
        RenderNodeKind::Accordion,
        RenderNodeKind::Logo,
        RenderNodeKind::Menu,
        RenderNodeKind::List,
        RenderNodeKind::Quote,
        RenderNodeKind::Table,
        RenderNodeKind::Tabs,
        RenderNodeKind::Code,
        RenderNodeKind::Audio,
        RenderNodeKind::Breadcrumbs,
        RenderNodeKind::Contents,
        RenderNodeKind::Search,
        RenderNodeKind::Modes,
        RenderNodeKind::Languages,
        RenderNodeKind::Addon,
    ];
    let used = KINDS.into_iter().filter(|kind| shell::has(tree, *kind));
    let mut out: String = used.filter_map(class_of).flat_map(rules_of).collect();
    if asks(tree) {
        out.extend(rules_of("gesso-ask"));
    }
    if buttons && waits(tree) {
        out.extend(rules_of(BUTTON));
    }
    if shell::has(tree, RenderNodeKind::Form) || shell::has(tree, RenderNodeKind::Slot) {
        out.extend(shell::FORM_CSS.lines());
    }
    if !ext.blocks.is_empty() {
        let mut names = BTreeSet::new();
        addons(tree, &mut |given| {
            names.insert(given.block.as_str());
        });
        let blocks = names.into_iter().filter_map(|name| ext.blocks.get(name));
        blocks.for_each(|block| out.push_str(&block.css));
    }
    out
}

/// Every block of an add-on in `node`.
pub(crate) fn addons<'a>(node: &'a RenderNode, visit: &mut dyn FnMut(&'a Given)) {
    if let Some(Special::Addon(given)) = &node.special {
        visit(given);
    }
    node.children.iter().for_each(|child| addons(child, visit));
}

/// Whether something of another site waits for a click.
fn asks(node: &RenderNode) -> bool {
    (node.kind == RenderNodeKind::Embed && node.special == Some(Special::On))
        || node.children.iter().any(asks)
}

fn waits(node: &RenderNode) -> bool {
    let leads = (node.href.as_deref()).is_some_and(|h| sanitize_url(h, UrlKind::Link).is_some());
    (node.kind == RenderNodeKind::Button && !leads) || node.children.iter().any(waits)
}

/// Styles of all of them, for the canvas.
pub(crate) fn whole_stylesheet(buttons: bool) -> String {
    let rules = CSS.lines().filter(|line| !line.starts_with("/*"));
    let rules = rules.filter(move |line| buttons || !line.contains(BUTTON));
    // No script shows them there.
    let shown = [".gesso-modes[hidden]{display:inline-flex}"];
    rules.chain(shell::FORM_CSS.lines()).chain(shown).collect()
}

/// Write `node` if it is one of these. `classes` are those of its style and
/// `around` is the page. One that has nothing to show is left out.
pub(crate) fn write(
    out: &mut String,
    site: &RenderSite,
    around: &Around<'_>,
    node: &RenderNode,
    classes: &str,
    ext: &ExtensionRuntime,
    first_image: &mut bool,
) -> bool {
    let Some(own) = class_of(node.kind) else {
        return false;
    };
    if let Some(Special::Addon(given)) = &node.special {
        if let Some(block) = ext.blocks.get(&given.block) {
            let anchor = node.anchor.as_deref();
            let html = block.draw(given, anchor, classes, site, ext, first_image);
            let finds = given.block == crate::local::FINDER;
            out.push_str(&match finds {
                true => crate::local::with_box(html, given),
                false => html,
            });
            if let Some(src) = site.head.finder.as_ref().filter(|_| finds) {
                out.push_str("<script type=\"module\"");
                attr(out, "src", src);
                let slug = around.slug.unwrap_or_default();
                let folder = site.language_at(slug).map_or("", |own| &*own.folder);
                attr(out, "data-folder", folder);
                out.push_str("></script>");
            }
        }
        return true;
    }
    let mut class = String::with_capacity(classes.len() + own.len() + 16);
    if !classes.is_empty() {
        class.push_str(classes);
        class.push(' ');
    }
    class.push_str(own);
    match node.kind {
        RenderNodeKind::Icon => write_icon(out, site, node, &class, ext),
        RenderNodeKind::Video => write_video(out, node, &class, first_image),
        RenderNodeKind::Divider => {
            let _ = write!(out, "<hr class=\"{class}\">");
        }
        RenderNodeKind::Form => {
            if let Some(Special::Form(html)) = &node.special {
                let _ = write!(out, "<div class=\"{class}\">{html}</div>");
            }
        }
        RenderNodeKind::Logo => write_logo(out, site, around.slug, node, &class, ext),
        RenderNodeKind::Menu => {
            if node.special == Some(Special::On) {
                class.push_str(" gesso-stack");
            }
            shell::write_links(out, site, around.slug, &class, ext);
        }
        RenderNodeKind::Code => {
            if let Some(lines) = node.text.as_deref().filter(|t| !t.trim().is_empty()) {
                let _ = write!(out, "<pre class=\"{class}\" tabindex=\"0\"><code>");
                escape_text_into(lines, out);
                out.push_str("</code></pre>");
            }
        }
        RenderNodeKind::Audio => write_audio(out, node, &class),
        RenderNodeKind::Breadcrumbs => write_crumbs(out, site, around, &class),
        RenderNodeKind::Contents => {
            let section = (node.special == Some(Special::On))
                .then(|| section_of(around.tree, &node.id))
                .flatten();
            let own: Vec<Heading>;
            let headings = match section {
                Some(section) => {
                    let all = around.headings.iter();
                    let here = all.filter(|heading| holds(section, &heading.node_id));
                    own = here.cloned().collect();
                    &own
                }
                None => around.headings,
            };
            if headings.is_empty() {
                return true;
            }
            let _ = write!(out, "<nav class=\"{class}\"");
            attr(out, "aria-label", &crate::words(&site.lang).contents);
            out.push('>');
            ext::write_contents(out, node, headings);
            out.push_str("</nav>");
        }
        RenderNodeKind::Search => write_search(out, site, &class),
        RenderNodeKind::Modes => modes::write_modes(out, site, &class),
        RenderNodeKind::Languages => tongues::write_switch(out, site, around.alternates, &class),
        _ => return false,
    }
    true
}

fn write_audio(out: &mut String, node: &RenderNode, class: &str) {
    let Some(Special::Film(sound)) = &node.special else {
        return;
    };
    let Some(src) = sanitize_url(&sound.src, UrlKind::Resource) else {
        return;
    };
    let _ = write!(out, "<figure class=\"{class}\">");
    let title = node.text.as_deref().map_or("", str::trim);
    if !title.is_empty() {
        out.push_str("<figcaption>");
        escape_text_into(title, out);
        out.push_str("</figcaption>");
    }
    out.push_str("<audio");
    attr(out, "src", &src);
    if !title.is_empty() {
        attr(out, "aria-label", title);
    }
    out.push_str(" preload=\"metadata\" controls></audio></figure>");
}

/// The home page is the start of every way, so it shows none.
fn write_crumbs(out: &mut String, site: &RenderSite, around: &Around<'_>, class: &str) {
    if around
        .slug
        .is_none_or(|slug| crate::paths::is_home(slug) || slug == site.folder)
    {
        return;
    }
    let words = crate::words(&site.lang);
    let _ = write!(out, "<nav class=\"{class}\"");
    attr(out, "aria-label", &words.here);
    out.push_str("><ol><li><a");
    attr(out, "href", &site.home());
    out.push('>');
    escape_text_into(&words.home, out);
    out.push_str("</a></li>");
    let above = around
        .crumbs
        .iter()
        .filter(|c| !crate::paths::is_home(&c.slug) && c.slug != site.folder);
    for crumb in above {
        out.push_str("<li><a");
        attr(out, "href", &crate::paths::url_path(&crumb.slug));
        out.push('>');
        escape_text_into(&crumb.title, out);
        out.push_str("</a></li>");
    }
    out.push_str("<li aria-current=\"page\">");
    escape_text_into(around.title, out);
    out.push_str("</li></ol></nav>");
}

/// It needs a script. A browser without one gets no box.
fn write_search(out: &mut String, site: &RenderSite, class: &str) {
    let words = crate::words(&site.lang);
    let _ = write!(out, "<form class=\"{class}\" role=\"search\"");
    attr(out, "data-results", &words.results);
    attr(out, "data-nothing", &words.nothing);
    out.push_str("><input type=\"search\" name=\"q\" autocomplete=\"off\"");
    attr(out, "aria-label", &words.search);
    attr(out, "placeholder", &words.search);
    out.push_str("><p role=\"status\"></p><ol></ol>");
    if let Some(src) = &site.head.search {
        out.push_str("<script type=\"module\"");
        attr(out, "src", src);
        out.push_str("></script>");
    }
    out.push_str("</form>");
}

fn write_icon(
    out: &mut String,
    site: &RenderSite,
    node: &RenderNode,
    class: &str,
    ext: &ExtensionRuntime,
) {
    let Some(Special::Icon(name)) = &node.special else {
        return;
    };
    let Some(icon) = gesso_core::icons::icon(name) else {
        return;
    };
    let says = node.text.as_deref().map_or("", str::trim);
    let href = node.href.as_deref();
    let href = href.and_then(|href| sanitize_url(href, UrlKind::Link));
    let tag = if href.is_some() { "a" } else { "span" };
    let _ = write!(out, "<{tag} class=\"{class}\"");
    if let Some(href) = &href {
        write_href(out, site, ext, href);
    } else if !says.is_empty() {
        out.push_str(" role=\"img\"");
    }
    // A link has to say where it leads.
    let says = match (says, &href) {
        ("", Some(_)) => &icon.name,
        (says, _) => says,
    };
    if !says.is_empty() {
        out.push_str(" aria-label=\"");
        escape_attr_into(says, out);
        out.push('"');
    }
    let mark = match icon.sites.is_empty() {
        true => "",
        false => " class=\"gesso-mark\"",
    };
    let _ = write!(
        out,
        "><svg{mark} viewBox=\"0 0 24 24\" width=\"24\" height=\"24\" aria-hidden=\"true\">{}</svg></{tag}>",
        icon.draw
    );
}

/// `poster` takes one address, so the browser cannot choose from the sizes. The
/// largest that is no wider than this stands for the picture, unless its file is
/// larger too.
const POSTER_WIDTH: u32 = 1600;

fn poster_of(image: &ImageAsset) -> &str {
    let copies = image.variants.iter();
    let copies = copies.map(|v| (v.width, v.is_webp(), !v.heavier, v.src.as_str()));
    let own = image
        .width
        .map(|width| (width, false, true, image.src.as_str()));
    copies
        .chain(own)
        .filter(|(width, ..)| (1..=POSTER_WIDTH).contains(width))
        .max_by_key(|(width, webp, ..)| (*width, *webp))
        .filter(|(_, _, lighter, _)| *lighter)
        .map_or(&image.src, |(.., src)| src)
}

/// Works without a script: the browser brings the buttons.
fn write_video(out: &mut String, node: &RenderNode, class: &str, first_image: &mut bool) {
    let Some(Special::Film(film)) = &node.special else {
        return;
    };
    let Some(src) = sanitize_url(&film.src, UrlKind::Resource) else {
        return;
    };
    let _ = write!(out, "<video class=\"{class}\"");
    attr(out, "src", &src);
    let poster = node.image.as_ref().map(poster_of);
    let poster = poster.and_then(|src| sanitize_url(src, UrlKind::Resource));
    if let Some(poster) = &poster {
        attr(out, "poster", poster);
        // As with other pictures, only the first one of a page loads at once.
        if !std::mem::take(first_image) {
            out.push_str(" loading=\"lazy\"");
        }
    }
    if let Some((w, h)) = film.width.zip(film.height) {
        let _ = write!(out, " width=\"{w}\" height=\"{h}\"");
    }
    let says = node.text.as_deref().map_or("", str::trim);
    if !says.is_empty() {
        attr(out, "aria-label", says);
    }
    // With a picture to show, nothing of the film is needed until it plays.
    attr(
        out,
        "preload",
        if poster.is_some() { "none" } else { "metadata" },
    );
    out.push_str(" controls playsinline>");
    for caption in &film.captions {
        out.push_str("<track kind=\"captions\"");
        attr(out, "src", &caption.src);
        attr(out, "srclang", &caption.language);
        attr(out, "label", &caption.label);
        out.push_str(if caption.default { " default>" } else { ">" });
    }
    out.push_str("</video>");
}

fn write_logo(
    out: &mut String,
    site: &RenderSite,
    slug: Option<&str>,
    node: &RenderNode,
    class: &str,
    ext: &ExtensionRuntime,
) {
    let _ = write!(out, "<a class=\"{class}\"");
    write_href(out, site, ext, &site.home());
    if slug.is_some_and(|slug| crate::paths::url_path(slug) == site.home()) {
        out.push_str(" aria-current=\"page\"");
    }
    out.push('>');
    let image = node.image.as_ref();
    let src = image.and_then(|image| sanitize_url(&image.src, UrlKind::Resource));
    if let Some((image, src)) = image.zip(src) {
        let shape = image.width.zip(image.height).filter(|(_, h)| *h > 0);
        let sizes = shape.map_or_else(
            || "200px".to_owned(),
            |(w, h)| format!("{}px", u64::from(w) * 40 / u64::from(h)),
        );
        let mut alt = String::new();
        escape_attr_into(&site.name, &mut alt);
        let view = ImageView {
            class: "",
            sizes: &sizes,
            width: image.width,
            height: image.height,
            alt: &alt,
        };
        write_picture(out, image, &src, &view, &mut false);
    } else {
        escape_text_into(&site.name, out);
    }
    out.push_str("</a>");
}

pub(crate) fn attr(out: &mut String, name: &str, value: &str) {
    let _ = write!(out, " {name}=\"");
    escape_attr_into(value, out);
    out.push('"');
}

fn holds(node: &RenderNode, id: &str) -> bool {
    node.id == id || node.children.iter().any(|child| holds(child, id))
}

/// The innermost section around the block `id`.
fn section_of<'a>(node: &'a RenderNode, id: &str) -> Option<&'a RenderNode> {
    let around = node.children.iter().find(|child| holds(child, id))?;
    let inner = section_of(around, id);
    inner.or((node.kind == RenderNodeKind::Section).then_some(node))
}

/// Draws the blocks of one page as it is published, for the canvas.
pub struct Drawing<'a> {
    site: &'a RenderSite,
    page: &'a RenderPage,
    ext: &'a ExtensionRuntime,
    headings: Vec<Heading>,
}

impl<'a> Drawing<'a> {
    #[must_use]
    pub fn new(site: &'a RenderSite, page: &'a RenderPage, ext: &'a ExtensionRuntime) -> Self {
        let own = ext::own_content(&page.tree);
        Self {
            site,
            page,
            ext,
            headings: ext::outline(&page.slug, own, ext),
        }
    }

    /// One block without the classes of its style. Empty when there is nothing
    /// to show.
    #[must_use]
    pub fn block(&self, node: &RenderNode) -> String {
        let mut out = String::new();
        let look = crate::html::worn_classes(node, &self.site.shell.design);
        let around = Around {
            slug: Some(&self.page.slug),
            title: &self.page.title,
            crumbs: &self.page.crumbs,
            alternates: &self.page.alternates,
            headings: &self.headings,
            tree: &self.page.tree,
        };
        let first = &mut false;
        write(&mut out, self.site, &around, node, &look, self.ext, first);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CaptionAsset, ImageVariant};
    use crate::{render_page, MenuLink, RenderOptions, RenderPage};

    fn node(kind: RenderNodeKind) -> RenderNode {
        RenderNode::new("n", kind)
    }

    fn icon(name: &str) -> RenderNode {
        node(RenderNodeKind::Icon).with_special(Special::Icon(name.into()))
    }

    fn html(node: RenderNode) -> String {
        let page = RenderPage::new("p", "about", "About", node);
        let mut site = RenderSite::single(page);
        site.name = "Rosa & Co".into();
        site.shell.menu = vec![MenuLink {
            label: "Prices".into(),
            href: "/prices".into(),
            children: Vec::new(),
        }];
        render_page(&site, &site.pages[0], &RenderOptions::default())
            .unwrap()
            .html
    }

    #[test]
    fn an_icon_says_what_it_is_for_only_when_somebody_has_to_know() {
        let plain = html(icon("phone"));
        assert!(plain.contains("<span class=\"gesso-icon\"><svg viewBox"));
        assert!(plain.contains("aria-hidden=\"true\""));
        let told = html(icon("phone").with_text("Call us"));
        assert!(told.contains("role=\"img\" aria-label=\"Call us\">"));
        let link = html(icon("instagram").with_href("https://instagram.com/rosa"));
        assert!(link.contains("<a class=\"gesso-icon\" href=\"https://instagram.com/rosa\""));
        assert!(link.contains("aria-label=\"Instagram\""));
        assert!(link.contains("class=\"gesso-mark\""));
        assert!(!html(icon("no-such-icon")).contains("<svg"));
    }

    #[test]
    fn a_film_plays_without_a_script() {
        let mut film = ImageAsset::new("/media/a.mp4", "");
        (film.width, film.height) = (Some(1280), Some(720));
        film.captions.push(CaptionAsset {
            src: "/media/a.vtt".into(),
            language: "en".into(),
            label: "English".into(),
            default: true,
        });
        let video = node(RenderNodeKind::Video).with_special(Special::Film(Box::new(film)));
        let bare = html(video.clone().with_text("Our \"shop\""));
        assert!(
            bare.contains("src=\"/media/a.mp4\" width=\"1280\" height=\"720\" aria-label=\"Our &quot;shop&quot;\" preload=\"metadata\" controls playsinline>"),
            "{bare}"
        );
        assert!(bare.contains("<track kind=\"captions\" src=\"/media/a.vtt\" srclang=\"en\" label=\"English\" default></video>"));
        let with = html(
            video
                .clone()
                .with_image(ImageAsset::new("/media/b.jpg", "")),
        );
        assert!(with.contains(" poster=\"/media/b.jpg\" preload"));
        // Only the first picture of a page loads at once, and a film without one
        // is not it.
        let film = || {
            video
                .clone()
                .with_image(ImageAsset::new("/media/b.jpg", ""))
        };
        let photo = || node(RenderNodeKind::Image).with_image(ImageAsset::new("/media/c.jpg", ""));
        let page = |all: Vec<RenderNode>| {
            let mut page = node(RenderNodeKind::Section);
            page.children = all;
            html(page)
        };
        let two = page(vec![video.clone(), film(), film(), photo()]);
        assert_eq!(two.matches("<video").count(), 3);
        assert_eq!(two.matches(" poster=\"/media/b.jpg\" preload").count(), 1);
        assert_eq!(
            two.matches(" poster=\"/media/b.jpg\" loading=\"lazy\"")
                .count(),
            1
        );
        assert!(!two.contains("loading=\"eager\""), "{two}");
        let after = page(vec![photo(), film()]);
        assert!(after.contains("loading=\"eager\""), "{after}");
        assert!(after.contains(" poster=\"/media/b.jpg\" loading=\"lazy\""));
        assert!(with.contains("preload=\"none\""));
        assert!(!html(node(RenderNodeKind::Video)).contains("<video"));
    }

    #[test]
    fn the_picture_before_a_film_is_no_larger_than_a_page_can_show() {
        let poster = |image: ImageAsset| {
            let film = Box::new(ImageAsset::new("/media/a.mp4", ""));
            let video = node(RenderNodeKind::Video).with_special(Special::Film(film));
            let html = html(video.with_image(image));
            let (_, after) = html.split_once(" poster=\"").unwrap();
            after.split_once('"').unwrap().0.to_owned()
        };
        let webp = |image: &mut ImageAsset, src: &str, width| {
            image.variants.push(ImageVariant::webp(src, width));
        };
        let sizes = |width: u32| {
            let mut image = ImageAsset::new("/media/b.jpg", "").with_size(width, width / 2);
            for size in [480, 960, 1600].into_iter().filter(|size| *size < width) {
                image = image.with_variant(format!("/media/b-{size}.jpg"), size);
            }
            image
        };

        // A photo without WebP, and the same one with it.
        let mut photo = sizes(4000);
        assert_eq!(poster(photo.clone()), "/media/b-1600.jpg");
        for size in [480, 960, 1600] {
            webp(&mut photo, &format!("/media/b-{size}.webp"), size);
        }
        webp(&mut photo, "/media/b.webp", 4000);
        assert_eq!(poster(photo), "/media/b-1600.webp");

        // One that is small enough stays in its own size, never a smaller one.
        let mut small = sizes(1280);
        assert_eq!(poster(small.clone()), "/media/b.jpg");
        webp(&mut small, "/media/b-960.webp", 960);
        assert_eq!(poster(small.clone()), "/media/b.jpg");
        webp(&mut small, "/media/b.webp", 1280);
        assert_eq!(poster(small), "/media/b.webp");
        assert_eq!(poster(sizes(1600)), "/media/b.jpg");
        assert_eq!(poster(sizes(1601)), "/media/b-1600.jpg");

        // Few colors and sharp edges: the copies are larger files. A smaller one
        // that is not would be blurred.
        let mut sharp = sizes(2400);
        for copy in &mut sharp.variants {
            copy.heavier = copy.width > 480;
        }
        assert_eq!(poster(sharp), "/media/b.jpg");

        // Drawings and moving pictures have one file only.
        let drawing = ImageAsset::new("/media/c.svg", "");
        assert_eq!(poster(drawing), "/media/c.svg");
        let moving = ImageAsset::new("/media/d.gif", "").with_size(2000, 1000);
        assert_eq!(poster(moving), "/media/d.gif");
    }

    #[test]
    fn the_logo_and_the_menu_come_from_the_site() {
        let name = html(node(RenderNodeKind::Logo));
        assert!(name.contains("<a class=\"gesso-logo\" href=\"/\">Rosa &amp; Co</a>"));
        let picture = ImageAsset::new("/media/logo.png", "");
        let picture = html(node(RenderNodeKind::Logo).with_image(picture));
        assert!(picture.contains(" alt=\"Rosa &amp; Co\""));
        let menu = html(node(RenderNodeKind::Menu).with_special(Special::On));
        assert!(menu.contains("<nav class=\"gesso-menu gesso-stack\" aria-label=\"Menu\">"));
        assert!(menu.contains("href=\"/prices\""), "{menu}");
    }

    #[test]
    fn a_line_opens_and_shows_what_is_inside() {
        let answer = node(RenderNodeKind::Text).with_text("Yes.");
        let fold = node(RenderNodeKind::Accordion)
            .with_text("Do you deliver?")
            .with_child(answer);
        assert!(html(fold.clone()).contains(
            "<details class=\"gesso-fold\"><summary>Do you deliver?</summary><p>Yes.</p></details>"
        ));
        assert!(
            html(fold.with_special(Special::On)).contains("<details class=\"gesso-fold\" open>")
        );
    }

    #[test]
    fn a_button_that_leads_nowhere_has_the_type_of_the_site() {
        const RULE: &str = ":where(.gesso-button){font:inherit;letter-spacing:inherit}";
        let button = || node(RenderNodeKind::Button).with_text("Show the way");
        let drawn = |node, buttons| {
            let mut site = RenderSite::single(RenderPage::new("p", "about", "About", node));
            site.shell.buttons = buttons;
            render_page(&site, &site.pages[0], &RenderOptions::default())
                .unwrap()
                .html
        };
        let page = drawn(button(), true);
        assert!(
            page.contains(RULE) && page.contains("<button class=\"gesso-button\" type"),
            "{page}"
        );
        let page = drawn(button().with_href("/way"), true);
        assert!(!page.contains("gesso-button"), "{page}");
        // Pages that are online already stay as they are.
        let page = drawn(button(), false);
        assert!(
            page.contains("<button type") && !page.contains("gesso-button"),
            "{page}"
        );
        let canvas = |buttons| whole_stylesheet(buttons).contains(RULE);
        assert!(canvas(true) && !canvas(false));
    }

    /// A page without them stays as it was, and each brings only its own.
    #[test]
    fn styles_come_only_with_their_block() {
        let none = html(node(RenderNodeKind::Section));
        assert!(!none.contains("gesso-") && !none.contains(".site-form"));
        let line = html(node(RenderNodeKind::Divider));
        assert!(line.contains(":where(.gesso-line)"));
        assert!(!line.contains("gesso-icon") && !line.contains("/*"));
        for kind in [
            RenderNodeKind::Icon,
            RenderNodeKind::Video,
            RenderNodeKind::Divider,
            RenderNodeKind::Accordion,
            RenderNodeKind::Logo,
            RenderNodeKind::Menu,
            RenderNodeKind::List,
            RenderNodeKind::Quote,
            RenderNodeKind::Table,
            RenderNodeKind::Tabs,
            RenderNodeKind::Code,
            RenderNodeKind::Audio,
            RenderNodeKind::Breadcrumbs,
            RenderNodeKind::Contents,
            RenderNodeKind::Search,
        ] {
            assert!(rules_of(class_of(kind).unwrap()).count() > 0, "{kind:?}");
        }
    }
}
