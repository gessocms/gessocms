//! `search.json`: the site in one small file, for a search box somebody makes.
//! The one of Gesso looks in [`crate::lookup`].
//!
//! ```json
//! {"version":1,"language":"en","fields":["url","title","section","description","text"],
//!  "pages":[["/blog/bread/","Bread","Posts","How to bake it","Flour, water…"]]}
//! ```

use crate::model::{PageMeta, RenderNode, RenderNodeKind, RenderSite};
use crate::paths::url_path;
use serde_json::json;

pub(crate) const FILE: &str = "search.json";
/// Most characters kept of the words on one page.
const MAX_TEXT: usize = 1000;
/// Characters shared by all pages, so that a large site still loads quickly.
const BUDGET: usize = 1_000_000;

/// The first words on a page, at most [`MAX_TEXT`] characters.
pub(crate) fn words_of(tree: &RenderNode) -> String {
    let mut out = String::new();
    texts_of(tree, &mut |text| {
        if out.len() <= 8 * MAX_TEXT {
            out.push_str(text);
            out.push(' ');
        }
    });
    excerpt(&out, MAX_TEXT)
}

/// Every text on a page. Lists are left out: what they show has pages of its own.
pub(crate) fn texts_of(tree: &RenderNode, found: &mut dyn FnMut(&str)) {
    collect(crate::ext::own_content(tree), found);
}

fn collect(node: &RenderNode, found: &mut dyn FnMut(&str)) {
    if matches!(
        node.kind,
        RenderNodeKind::CollectionList | RenderNodeKind::SiteHeader | RenderNodeKind::SiteFooter
    ) {
        return;
    }
    if let Some(text) = node.text.as_deref() {
        match node.rich {
            true => found(&crate::rich_text_plain(text)),
            false => found(text),
        }
    }
    if let Some(crate::Special::Addon(given)) = &node.special {
        given.words(found);
    }
    for child in &node.children {
        collect(child, found);
    }
}

/// `text` on one line and at most `max` characters long, ending after a word.
#[must_use]
pub fn excerpt(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut len = 0;
    for word in text.split_whitespace() {
        let more = word.chars().count() + usize::from(len > 0);
        if len + more > max {
            // A language without spaces, or one very long word.
            if len == 0 {
                out.extend(word.chars().take(max));
            }
            out.push('…');
            return out;
        }
        if len > 0 {
            out.push(' ');
        }
        out.push_str(word);
        len += more;
    }
    out
}

/// One file for each language, in its folder.
pub(crate) fn files(site: &RenderSite, pages: &[PageMeta]) -> Vec<(String, String)> {
    if site.languages.is_empty() {
        return vec![(FILE.to_owned(), index(&site.lang, pages.iter()))];
    }
    let each = site.languages.iter().map(|language| {
        let own = pages
            .iter()
            .filter(|page| site.language_at(&page.slug) == Some(language));
        (name_in(&language.folder), index(&language.lang, own))
    });
    each.collect()
}

fn name_in(folder: &str) -> String {
    match folder {
        "" => FILE.to_owned(),
        folder => format!("{folder}/{FILE}"),
    }
}

/// The names of [`files`], whatever pages there are.
pub(crate) fn names(site: &RenderSite) -> Vec<String> {
    match site.languages.as_slice() {
        [] => vec![FILE.to_owned()],
        all => all.iter().map(|one| name_in(&one.folder)).collect(),
    }
}

fn index<'p>(lang: &str, pages: impl Iterator<Item = &'p PageMeta>) -> String {
    let listed: Vec<&PageMeta> = pages
        .filter(|p| !p.noindex && !p.private && !p.continued)
        .collect();
    let share = (BUDGET / listed.len().max(1)).min(MAX_TEXT);
    let rows: Vec<_> = listed
        .iter()
        .map(|p| {
            json!([
                url_path(&p.slug),
                p.title,
                p.section.as_deref().unwrap_or_default(),
                p.description.as_deref().unwrap_or_default(),
                excerpt(p.text.as_deref().unwrap_or_default(), share),
            ])
        })
        .collect();
    let index = json!({
        "version": 1,
        "language": lang,
        "fields": ["url", "title", "section", "description", "text"],
        "pages": rows,
    });
    index.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excerpts_end_after_a_word() {
        assert_eq!(excerpt("  one\n two  three", 20), "one two three");
        assert_eq!(excerpt("one two three", 9), "one two…");
        assert_eq!(excerpt("one two", 7), "one two");
        assert_eq!(excerpt("日本語のとても長い文", 4), "日本語の…");
        assert_eq!(excerpt("", 4), "");
    }

    #[test]
    fn the_words_of_a_page_leave_out_what_the_site_puts_around_it() {
        let text = |id: &str, s: &str| RenderNode::new(id, RenderNodeKind::Text).with_text(s);
        let page = RenderNode::new("root", RenderNodeKind::Section).with_children(vec![
            text("a", "Fresh bread"),
            text("b", "").with_rich("<p>every <strong>day</strong></p>"),
            RenderNode::new("l", RenderNodeKind::CollectionList).with_child(text("c", "Recipe")),
        ]);
        let around = RenderNode::new("site-root", RenderNodeKind::Container).with_children(vec![
            text("nav", "Menu"),
            RenderNode::new("own", RenderNodeKind::Content).with_child(page.clone()),
        ]);
        assert_eq!(words_of(&around), "Fresh bread every day");
        assert_eq!(words_of(&page), "Fresh bread every day");
    }
}
