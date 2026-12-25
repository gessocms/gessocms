//! The links below a list that goes on at other addresses.

use crate::model::PageLinks;
use crate::paths::{page_path, url_path};
use std::fmt::Write as _;

const CSS: &str = include_str!("pager.css");

pub(crate) fn stylesheet() -> impl Iterator<Item = &'static str> {
    CSS.lines().filter(|line| !line.starts_with("/*"))
}

/// Words in the language of the site.
struct Words {
    /// Names the group of links.
    pages: &'static str,
    /// `{}` is the number.
    page: &'static str,
    previous: &'static str,
    next: &'static str,
}

const fn w(
    pages: &'static str,
    page: &'static str,
    previous: &'static str,
    next: &'static str,
) -> Words {
    Words {
        pages,
        page,
        previous,
        next,
    }
}

/// English for a language without words of its own.
fn words(lang: &str) -> Words {
    let lang = lang.to_ascii_lowercase();
    let mut parts = lang.split(['-', '_']);
    match parts.next().unwrap_or_default() {
        "ar" => w("الصفحات", "الصفحة {}", "السابق", "التالي"),
        "ca" => w("Pàgines", "Pàgina {}", "Anterior", "Següent"),
        "cs" => w("Stránky", "Strana {}", "Předchozí", "Další"),
        "da" => w("Sider", "Side {}", "Forrige", "Næste"),
        "de" => w("Seiten", "Seite {}", "Zurück", "Weiter"),
        "el" => w("Σελίδες", "Σελίδα {}", "Προηγούμενη", "Επόμενη"),
        "es" => w("Páginas", "Página {}", "Anterior", "Siguiente"),
        "fi" => w("Sivut", "Sivu {}", "Edellinen", "Seuraava"),
        "fr" => w("Pages", "Page {}", "Précédent", "Suivant"),
        "he" => w("עמודים", "עמוד {}", "הקודם", "הבא"),
        "hi" => w("पेज", "पेज {}", "पिछला", "अगला"),
        "hu" => w("Oldalak", "{}. oldal", "Előző", "Következő"),
        "id" => w("Halaman", "Halaman {}", "Sebelumnya", "Berikutnya"),
        "it" => w("Pagine", "Pagina {}", "Precedente", "Successiva"),
        "ja" => w("ページ", "{}ページ", "前へ", "次へ"),
        "ko" => w("페이지", "{}페이지", "이전", "다음"),
        "nl" => w("Pagina’s", "Pagina {}", "Vorige", "Volgende"),
        "no" | "nb" | "nn" => w("Sider", "Side {}", "Forrige", "Neste"),
        "pl" => w("Strony", "Strona {}", "Poprzednia", "Następna"),
        "pt" => w("Páginas", "Página {}", "Anterior", "Seguinte"),
        "ro" => w("Pagini", "Pagina {}", "Anterioară", "Următoare"),
        "ru" => w("Страницы", "Страница {}", "Назад", "Вперёд"),
        "sv" => w("Sidor", "Sida {}", "Föregående", "Nästa"),
        "tr" => w("Sayfalar", "Sayfa {}", "Önceki", "Sonraki"),
        "uk" => w("Сторінки", "Сторінка {}", "Назад", "Далі"),
        "vi" => w("Các trang", "Trang {}", "Trước", "Tiếp"),
        "zh" if parts.any(|p| matches!(p, "hant" | "tw" | "hk" | "mo")) => {
            w("頁面", "第 {} 頁", "上一頁", "下一頁")
        }
        "zh" => w("页面", "第 {} 页", "上一页", "下一页"),
        _ => w("Pages", "Page {}", "Previous", "Next"),
    }
}

/// "Page 2" in the language of the site.
pub(crate) fn page_name(lang: &str, page: u32) -> String {
    words(lang).page.replace("{}", &page.to_string())
}

/// The numbers to link to: the ends, and those around the page. `None` is a gap.
fn numbers(page: u32, pages: u32) -> Vec<Option<u32>> {
    let near = page.saturating_sub(1).max(1)..=(page + 1).min(pages);
    let mut out = Vec::new();
    let mut last = 0;
    let mut all: Vec<u32> = near.chain([1, pages]).collect();
    all.sort_unstable();
    all.dedup();
    for n in all {
        match n - last {
            0 | 1 => {}
            // A gap that hides a single number may as well show it.
            2 => out.push(Some(n - 1)),
            _ => out.push(None),
        }
        out.push(Some(n));
        last = n;
    }
    out
}

/// Addresses of the pages before and after this one.
pub(crate) fn around(slug: &str, links: &PageLinks) -> (Option<String>, Option<String>) {
    let at = |n: u32| url_path(&page_path(slug, n));
    (
        (links.page > 1).then(|| at(links.page - 1)),
        (links.page < links.pages).then(|| at(links.page + 1)),
    )
}

/// The links below a list, as published. Empty when it fits on one page.
#[must_use]
pub fn page_links(lang: &str, slug: &str, links: &PageLinks) -> String {
    let mut out = String::new();
    write(&mut out, lang, slug, links);
    out
}

/// `slug` is the page the list starts on.
pub(crate) fn write(out: &mut String, lang: &str, slug: &str, links: &PageLinks) {
    if links.pages < 2 {
        return;
    }
    let words = words(lang);
    let (previous, next) = around(slug, links);
    let _ = write!(
        out,
        "<nav class=\"gesso-pages\" aria-label=\"{}\"><ul>",
        words.pages
    );
    if let Some(href) = previous {
        let _ = write!(
            out,
            "<li><a href=\"{href}\" rel=\"prev\">{}</a></li>",
            words.previous
        );
    }
    for number in numbers(links.page, links.pages) {
        let Some(n) = number else {
            out.push_str("<li aria-hidden=\"true\"><span>…</span></li>");
            continue;
        };
        let current = if n == links.page {
            " aria-current=\"page\""
        } else {
            ""
        };
        let _ = write!(
            out,
            "<li><a href=\"{}\" aria-label=\"{}\"{current}>{n}</a></li>",
            url_path(&page_path(slug, n)),
            page_name(lang, n)
        );
    }
    if let Some(href) = next {
        let _ = write!(
            out,
            "<li><a href=\"{href}\" rel=\"next\">{}</a></li>",
            words.next
        );
    }
    out.push_str("</ul></nav>");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(page: u32, pages: u32) -> String {
        let each = numbers(page, pages).into_iter();
        let each: Vec<String> = each
            .map(|n| n.map_or("-".into(), |n| n.to_string()))
            .collect();
        each.join(" ")
    }

    #[test]
    fn long_lists_link_to_the_ends_and_the_neighbours() {
        assert_eq!(shown(1, 2), "1 2");
        assert_eq!(shown(1, 9), "1 2 - 9");
        assert_eq!(shown(3, 9), "1 2 3 4 - 9");
        assert_eq!(shown(5, 9), "1 - 4 5 6 - 9");
        assert_eq!(shown(7, 9), "1 - 6 7 8 9");
        assert_eq!(shown(9, 9), "1 - 8 9");
        assert_eq!(shown(4, 5), "1 2 3 4 5");
    }

    #[test]
    fn links_say_where_they_lead_and_which_page_is_open() {
        let links = PageLinks {
            node: "l".into(),
            page: 2,
            pages: 3,
        };
        let mut html = String::new();
        write(&mut html, "pt-BR", "blog", &links);
        assert_eq!(
            html,
            "<nav class=\"gesso-pages\" aria-label=\"Páginas\"><ul>\
             <li><a href=\"/blog/\" rel=\"prev\">Anterior</a></li>\
             <li><a href=\"/blog/\" aria-label=\"Página 1\">1</a></li>\
             <li><a href=\"/blog/page/2/\" aria-label=\"Página 2\" aria-current=\"page\">2</a></li>\
             <li><a href=\"/blog/page/3/\" aria-label=\"Página 3\">3</a></li>\
             <li><a href=\"/blog/page/3/\" rel=\"next\">Seguinte</a></li></ul></nav>"
        );
        let mut one = String::new();
        write(&mut one, "en", "", &PageLinks { pages: 1, ..links });
        assert_eq!(one, "");
    }

    /// The list in `editor/src/pages/siteLanguages.ts`.
    #[test]
    fn every_language_the_editor_offers_has_its_own_words() {
        let source = include_str!("../../../editor/src/pages/siteLanguages.ts");
        let list = source.split("const SITE_LANGUAGES = [").nth(1).unwrap();
        let list = list.split(']').next().unwrap();
        for tag in list.split('\'').skip(1).step_by(2) {
            let words = words(tag);
            assert_eq!(words.next == "Next", tag.starts_with("en"), "{tag}");
            assert!(words.page.contains("{}"), "{tag}");
        }
    }
}
