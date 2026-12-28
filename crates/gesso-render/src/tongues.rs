//! The way from a page to the same one in another language.

use crate::blocks::attr;
use crate::model::{Alternate, RenderPage, RenderSite, SiteLanguage};
use crate::paths::{page_url, url_path};

/// Language and address of every version of this page, for its head. Search
/// engines want the whole address, and each version has to name all of them.
/// The main language is also for people whose language the site does not have.
pub(crate) fn alternates(site: &RenderSite, page: &RenderPage) -> Vec<(String, String)> {
    let own = page.seo.canonical.is_none() && page.alternates.len() > 1;
    let all = page.alternates.iter().filter(|_| own);
    let mut out: Vec<(String, String)> = all
        .filter_map(|a| Some((a.lang.clone(), page_url(&site.base_url, &a.slug)?)))
        .collect();
    let main = site.languages.first().map(|main| &main.lang);
    let main = out.iter().find(|(lang, _)| Some(lang) == main);
    out.extend(main.map(|(_, href)| ("x-default".to_owned(), href.clone())));
    out
}

/// The languages that a page leads to, with where. The page itself is among them.
fn shown<'a>(
    site: &'a RenderSite,
    alternates: &[Alternate],
) -> Vec<(&'a SiteLanguage, String, bool)> {
    let shown = site.languages.iter().filter_map(|language| {
        let here = language.folder == site.folder;
        let same = alternates.iter().find(|a| a.lang == language.lang);
        let href = match same {
            Some(same) => url_path(&same.slug),
            None if here || language.home => url_path(match language.home {
                true => &language.folder,
                false => "",
            }),
            None => return None,
        };
        Some((language, href, here))
    });
    let shown: Vec<_> = shown.collect();
    match shown.len() {
        0 | 1 => Vec::new(),
        _ => shown,
    }
}

/// Whether a page leads to any other language.
pub(crate) fn leads(site: &RenderSite, alternates: &[Alternate]) -> bool {
    !shown(site, alternates).is_empty()
}

/// Links to this page in the other languages, or to their front pages where it
/// has not been translated. Nothing while there is no other one.
pub(crate) fn write_switch(
    out: &mut String,
    site: &RenderSite,
    alternates: &[Alternate],
    class: &str,
) {
    let shown = shown(site, alternates);
    if shown.is_empty() {
        return;
    }
    let names: Vec<&str> = shown.iter().map(|(l, ..)| l.name.as_str()).collect();
    out.push_str("<nav");
    attr(out, "class", class);
    attr(out, "aria-label", &names.join(", "));
    out.push('>');
    for (language, href, here) in &shown {
        out.push_str("<a");
        attr(out, "href", href);
        attr(out, "lang", &language.lang);
        attr(out, "hreflang", &language.lang);
        if *here {
            attr(out, "aria-current", "true");
        }
        out.push('>');
        crate::escape::escape_text_into(&language.name, out);
        out.push_str("</a>");
    }
    out.push_str("</nav>");
}

#[cfg(test)]
mod tests {
    use crate::model::{Alternate, RenderNode, RenderNodeKind, SiteLanguage};
    use crate::{render_page, RenderOptions, RenderPage, RenderSite};

    fn site(node: RenderNode, folder: &str, lang: &str) -> RenderSite {
        let mut site = RenderSite::single(RenderPage::new("p", "about", "About", node));
        let language = |lang: &str, folder: &str, name: &str| SiteLanguage {
            lang: lang.into(),
            folder: folder.into(),
            name: name.into(),
            home: folder != "he",
        };
        site.languages = vec![
            language("en", "", "English"),
            language("pt-BR", "pt-br", "Português"),
            language("ar", "ar", "العربية"),
            language("he", "he", "עברית"),
        ];
        (site.folder, site.lang) = (folder.into(), lang.into());
        site.base_url = "https://example.com".into();
        site
    }

    fn alternate(lang: &str, slug: &str) -> Alternate {
        Alternate {
            lang: lang.into(),
            slug: slug.into(),
        }
    }

    #[test]
    fn a_page_names_itself_in_every_language() {
        let mut site = site(RenderNode::new("n", RenderNodeKind::Languages), "", "en");
        let draw = |site: &RenderSite| {
            render_page(site, &site.pages[0], &RenderOptions::default())
                .unwrap()
                .html
        };
        let alone = draw(&site);
        assert!(!alone.contains("rel=\"alternate\""));
        // The others have a front page at least, and Hebrew has not even that.
        assert!(
            alone.contains("<a href=\"/pt-br/\" lang=\"pt-BR\" hreflang=\"pt-BR\">Português</a>")
        );
        assert!(!alone.contains("עברית"));
        site.pages[0].alternates =
            vec![alternate("en", "about"), alternate("pt-BR", "pt-br/sobre")];
        let html = draw(&site);
        for part in [
            "<link rel=\"alternate\" hreflang=\"en\" href=\"https://example.com/about/\">",
            "<link rel=\"alternate\" hreflang=\"pt-BR\" href=\"https://example.com/pt-br/sobre/\">",
            "<link rel=\"alternate\" hreflang=\"x-default\" href=\"https://example.com/about/\">",
            "<a href=\"/about/\" lang=\"en\" hreflang=\"en\" aria-current=\"true\">English</a>",
            "href=\"/pt-br/sobre/\" lang=\"pt-BR\"",
            "href=\"/ar/\" lang=\"ar\"",
        ] {
            assert!(html.contains(part), "{part}\n{html}");
        }
        assert!(!html.contains("<script"));
        site.languages.clear();
        assert!(!draw(&site).contains("<nav"));
    }

    #[test]
    fn a_design_turns_around_for_a_page_that_is_read_from_the_right() {
        let node = RenderNode::new("n", RenderNodeKind::Text)
            .with_text("سلام")
            .with_style_prop("padding", "1px 2px 3px 4px")
            .with_style_prop("text-align", "left");
        let mut site = site(node, "ar", "ar");
        let draw = |site: &RenderSite| {
            render_page(site, &site.pages[0], &RenderOptions::default())
                .unwrap()
                .html
        };
        assert!(draw(&site).contains("padding:1px 2px 3px 4px"));
        site.mirrored = true;
        let html = draw(&site);
        assert!(html.contains("<html lang=\"ar\" dir=\"rtl\">"));
        assert!(html.contains("padding:1px 4px 3px 2px") && html.contains("text-align:right"));
    }

    #[test]
    fn a_number_keeps_its_order_on_a_page_that_is_read_from_the_right() {
        for lang in ["ar", "he"] {
            let number = "+49 30 1234567";
            let node = RenderNode::new("n", RenderNodeKind::Text).with_text(number);
            let mut site = site(node, lang, lang);
            let draw = |site: &RenderSite| {
                let page = render_page(site, &site.pages[0], &RenderOptions::default());
                page.unwrap().html
            };
            // A page that is online already stays as it is until it is published again.
            assert!(!draw(&site).contains("<bdi"));
            site.pages[0].tells = true;
            let html = draw(&site);
            let held = format!("<bdi dir=\"ltr\">{number}</bdi>");
            assert_eq!(html.matches(&held).count(), 1, "{html}");
            assert!(crate::draw_shell(&site, "", &[], &Default::default())
                .css
                .contains("unicode-bidi:plaintext"));
        }
    }
}
