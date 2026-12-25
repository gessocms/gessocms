//! Blocks that are one element with a shape of their own: icon, video, form,
//! logo, menu and dividing line. The server also draws them for the canvas, so
//! that both show the same.

use crate::escape::{escape_attr_into, escape_text_into};
use crate::ext::ExtensionRuntime;
use crate::html::{write_href, write_picture, ImageView};
use crate::model::{ImageAsset, RenderNode, RenderNodeKind, RenderSite};
use crate::modes;
use crate::sanitize::{sanitize_url, UrlKind};
use crate::shell;
use serde::{Deserialize, Serialize};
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
    /// start, or a menu with its links below each other.
    On,
}

const CSS: &str = include_str!("blocks.css");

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
        RenderNodeKind::Modes => "gesso-modes",
        _ => return None,
    })
}

/// Styles of the blocks on this page.
pub(crate) fn stylesheet(tree: &RenderNode) -> String {
    const KINDS: [RenderNodeKind; 7] = [
        RenderNodeKind::Icon,
        RenderNodeKind::Video,
        RenderNodeKind::Divider,
        RenderNodeKind::Accordion,
        RenderNodeKind::Logo,
        RenderNodeKind::Menu,
        RenderNodeKind::Modes,
    ];
    let used = KINDS.into_iter().filter(|kind| shell::has(tree, *kind));
    let mut out: String = used.filter_map(class_of).flat_map(rules_of).collect();
    if shell::has(tree, RenderNodeKind::Form) || shell::has(tree, RenderNodeKind::Slot) {
        out.extend(shell::FORM_CSS.lines());
    }
    out
}

/// Styles of all of them, for the canvas.
pub(crate) fn whole_stylesheet() -> String {
    let rules = CSS.lines().filter(|line| !line.starts_with("/*"));
    // No script shows them there.
    let shown = [".gesso-modes[hidden]{display:inline-flex}"];
    rules.chain(shell::FORM_CSS.lines()).chain(shown).collect()
}

/// Write `node` if it is one of these. `classes` are those of its style and
/// `slug` is the page around it. One that has nothing to show is left out.
pub(crate) fn write(
    out: &mut String,
    site: &RenderSite,
    slug: Option<&str>,
    node: &RenderNode,
    classes: &str,
    ext: &ExtensionRuntime,
) -> bool {
    let Some(own) = class_of(node.kind) else {
        return false;
    };
    let mut class = String::with_capacity(classes.len() + own.len() + 16);
    if !classes.is_empty() {
        class.push_str(classes);
        class.push(' ');
    }
    class.push_str(own);
    match node.kind {
        RenderNodeKind::Icon => write_icon(out, site, node, &class, ext),
        RenderNodeKind::Video => write_video(out, node, &class),
        RenderNodeKind::Divider => {
            let _ = write!(out, "<hr class=\"{class}\">");
        }
        RenderNodeKind::Form => {
            if let Some(Special::Form(html)) = &node.special {
                let _ = write!(out, "<div class=\"{class}\">{html}</div>");
            }
        }
        RenderNodeKind::Logo => write_logo(out, site, slug, node, &class, ext),
        RenderNodeKind::Menu => {
            if node.special == Some(Special::On) {
                class.push_str(" gesso-stack");
            }
            shell::write_links(out, site, slug, &class, ext);
        }
        RenderNodeKind::Modes => modes::write_modes(out, site, &class),
        _ => return false,
    }
    true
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

/// Works without a script: the browser brings the buttons.
fn write_video(out: &mut String, node: &RenderNode, class: &str) {
    let Some(Special::Film(film)) = &node.special else {
        return;
    };
    let Some(src) = sanitize_url(&film.src, UrlKind::Resource) else {
        return;
    };
    let _ = write!(out, "<video class=\"{class}\"");
    attr(out, "src", &src);
    let poster = node.image.as_ref().map(|image| image.src.as_str());
    let poster = poster.and_then(|src| sanitize_url(src, UrlKind::Resource));
    if let Some(poster) = &poster {
        attr(out, "poster", poster);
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
    write_href(out, site, ext, "/");
    if slug.is_some_and(crate::paths::is_home) {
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

fn attr(out: &mut String, name: &str, value: &str) {
    let _ = write!(out, " {name}=\"");
    escape_attr_into(value, out);
    out.push('"');
}

/// One of these blocks as a published page has it, without the classes of its
/// style. Empty when there is nothing to show.
#[must_use]
pub fn draw_block(
    site: &RenderSite,
    slug: &str,
    node: &RenderNode,
    ext: &ExtensionRuntime,
) -> String {
    let mut out = String::new();
    let look = crate::html::worn_classes(node, &site.shell.design);
    write(&mut out, site, Some(slug), node, &look, ext);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CaptionAsset;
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
        let with = html(video.with_image(ImageAsset::new("/media/b.jpg", "")));
        assert!(with.contains(" poster=\"/media/b.jpg\""));
        assert!(with.contains("preload=\"none\""));
        assert!(!html(node(RenderNodeKind::Video)).contains("<video"));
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
        ] {
            assert!(rules_of(class_of(kind).unwrap()).count() > 0, "{kind:?}");
        }
    }
}
