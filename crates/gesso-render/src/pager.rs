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
    /// The ends of a list that has the newest first.
    ends: [&'static str; 2],
}

const fn w(
    pages: &'static str,
    page: &'static str,
    previous: &'static str,
    next: &'static str,
    ends: [&'static str; 2],
) -> Words {
    Words {
        pages,
        page,
        previous,
        next,
        ends,
    }
}

/// English for a language without words of its own.
fn words(lang: &str) -> Words {
    let lang = lang.to_ascii_lowercase();
    let mut parts = lang.split(['-', '_']);
    match parts.next().unwrap_or_default() {
        "ar" => w(
            "الصفحات",
            "الصفحة {}",
            "السابق",
            "التالي",
            ["الأحدث", "الأقدم"],
        ),
        "ca" => w(
            "Pàgines",
            "Pàgina {}",
            "Anterior",
            "Següent",
            ["Més recents", "Més antics"],
        ),
        "cs" => w(
            "Stránky",
            "Strana {}",
            "Předchozí",
            "Další",
            ["Nejnovější", "Nejstarší"],
        ),
        "da" => w("Sider", "Side {}", "Forrige", "Næste", ["Nyeste", "Ældste"]),
        "de" => w(
            "Seiten",
            "Seite {}",
            "Zurück",
            "Weiter",
            ["Neueste", "Älteste"],
        ),
        "el" => w(
            "Σελίδες",
            "Σελίδα {}",
            "Προηγούμενη",
            "Επόμενη",
            ["Νεότερα", "Παλαιότερα"],
        ),
        "es" => w(
            "Páginas",
            "Página {}",
            "Anterior",
            "Siguiente",
            ["Más recientes", "Más antiguos"],
        ),
        "fi" => w(
            "Sivut",
            "Sivu {}",
            "Edellinen",
            "Seuraava",
            ["Uusimmat", "Vanhimmat"],
        ),
        "fr" => w(
            "Pages",
            "Page {}",
            "Précédent",
            "Suivant",
            ["Plus récents", "Plus anciens"],
        ),
        "he" => w(
            "עמודים",
            "עמוד {}",
            "הקודם",
            "הבא",
            ["החדשים ביותר", "הישנים ביותר"],
        ),
        "hi" => w("पेज", "पेज {}", "पिछला", "अगला", ["सबसे नए", "सबसे पुराने"]),
        "hu" => w(
            "Oldalak",
            "{}. oldal",
            "Előző",
            "Következő",
            ["Legújabb", "Legrégebbi"],
        ),
        "id" => w(
            "Halaman",
            "Halaman {}",
            "Sebelumnya",
            "Berikutnya",
            ["Terbaru", "Terlama"],
        ),
        "it" => w(
            "Pagine",
            "Pagina {}",
            "Precedente",
            "Successiva",
            ["Più recenti", "Meno recenti"],
        ),
        "ja" => w("ページ", "{}ページ", "前へ", "次へ", ["最新", "最古"]),
        "ko" => w(
            "페이지",
            "{}페이지",
            "이전",
            "다음",
            ["최신", "가장 오래된"],
        ),
        "nl" => w(
            "Pagina’s",
            "Pagina {}",
            "Vorige",
            "Volgende",
            ["Nieuwste", "Oudste"],
        ),
        "no" | "nb" | "nn" => w("Sider", "Side {}", "Forrige", "Neste", ["Nyeste", "Eldste"]),
        "pl" => w(
            "Strony",
            "Strona {}",
            "Poprzednia",
            "Następna",
            ["Najnowsze", "Najstarsze"],
        ),
        "pt" => w(
            "Páginas",
            "Página {}",
            "Anterior",
            "Seguinte",
            ["Mais recentes", "Mais antigos"],
        ),
        "ro" => w(
            "Pagini",
            "Pagina {}",
            "Anterioară",
            "Următoare",
            ["Cele mai noi", "Cele mai vechi"],
        ),
        "ru" => w(
            "Страницы",
            "Страница {}",
            "Назад",
            "Вперёд",
            ["Самые новые", "Самые старые"],
        ),
        "sv" => w(
            "Sidor",
            "Sida {}",
            "Föregående",
            "Nästa",
            ["Nyaste", "Äldsta"],
        ),
        "tr" => w(
            "Sayfalar",
            "Sayfa {}",
            "Önceki",
            "Sonraki",
            ["En yeni", "En eski"],
        ),
        "uk" => w(
            "Сторінки",
            "Сторінка {}",
            "Назад",
            "Далі",
            ["Найновіші", "Найстаріші"],
        ),
        "vi" => w(
            "Các trang",
            "Trang {}",
            "Trước",
            "Tiếp",
            ["Mới nhất", "Cũ nhất"],
        ),
        "zh" if parts.any(|p| matches!(p, "hant" | "tw" | "hk" | "mo")) => {
            w("頁面", "第 {} 頁", "上一頁", "下一頁", ["最新", "最舊"])
        }
        "zh" => w("页面", "第 {} 页", "上一页", "下一页", ["最新", "最早"]),
        _ => w("Pages", "Page {}", "Previous", "Next", ["Newest", "Oldest"]),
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

/// The numbers to link to when the pages are counted from the oldest end: the
/// first page, the numbers around this one, and page 2 with the oldest entries.
/// It says nothing about how many there are, which would be another number on
/// every page as soon as one is added.
fn down(page: u32, pages: u32) -> Vec<Option<u32>> {
    let (high, low) = match page {
        0 | 1 => (pages, pages.saturating_sub(1)),
        page => ((page + 1).min(pages), page - 1),
    };
    let low = low.max(2);
    let mut out = vec![Some(1)];
    if high < pages {
        out.push(None);
    }
    out.extend((low..=high).rev().map(Some));
    match low {
        2 => {}
        // A gap that hides a single number may as well show it.
        3 => out.push(Some(2)),
        _ => out.extend([None, Some(2)]),
    }
    out
}

/// Addresses of the pages before and after this one.
pub(crate) fn around(slug: &str, links: &PageLinks) -> (Option<String>, Option<String>) {
    let at = |n: u32| url_path(&page_path(slug, n));
    let (page, pages) = (links.page, links.pages);
    if links.from_oldest {
        let previous = match page {
            0 | 1 => None,
            page if page < pages => Some(page + 1),
            _ => Some(1),
        };
        let next = match page {
            0 | 1 => (pages > 1).then_some(pages),
            page => (page > 2).then(|| page - 1),
        };
        return (previous.map(at), next.map(at));
    }
    (
        (page > 1).then(|| at(page - 1)),
        (page < pages).then(|| at(page + 1)),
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
    let shown = match links.from_oldest {
        true => down(links.page, links.pages),
        false => numbers(links.page, links.pages),
    };
    for number in shown {
        let Some(n) = number else {
            out.push_str("<li aria-hidden=\"true\"><span>…</span></li>");
            continue;
        };
        let current = if n == links.page {
            " aria-current=\"page\""
        } else {
            ""
        };
        let href = url_path(&page_path(slug, n));
        if links.from_oldest && n < 3 {
            let end = words.ends[n as usize - 1];
            let _ = write!(out, "<li><a href=\"{href}\"{current}>{end}</a></li>");
            continue;
        }
        let _ = write!(
            out,
            "<li><a href=\"{href}\" aria-label=\"{}\"{current}>{n}</a></li>",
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
        said(numbers(page, pages))
    }

    fn said(numbers: Vec<Option<u32>>) -> String {
        let each = numbers.into_iter();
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
            from_oldest: false,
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

    #[test]
    fn a_list_counted_from_its_oldest_end_never_says_how_long_it_is() {
        assert_eq!(said(down(1, 2)), "1 2");
        assert_eq!(said(down(2, 2)), "1 2");
        assert_eq!(said(down(1, 9)), "1 9 8 - 2");
        assert_eq!(said(down(9, 9)), "1 9 8 - 2");
        assert_eq!(said(down(8, 9)), "1 9 8 7 - 2");
        assert_eq!(said(down(4, 9)), "1 - 5 4 3 2");
        assert_eq!(said(down(2, 9)), "1 - 3 2");
        // Two pages from the first one on, one more page is no news.
        for page in 2..40 {
            let said = |pages| said(down(page, pages));
            assert_eq!(said(page + 2), said(page + 900), "{page}");
        }

        let links = |page| PageLinks {
            node: "l".into(),
            page,
            pages: 4,
            from_oldest: true,
        };
        let at = |page| around("blog", &links(page));
        let some = |path: &str| Some(path.to_owned());
        assert_eq!(at(1), (None, some("/blog/page/4/")));
        assert_eq!(at(4), (some("/blog/"), some("/blog/page/3/")));
        assert_eq!(at(3), (some("/blog/page/4/"), some("/blog/page/2/")));
        assert_eq!(at(2), (some("/blog/page/3/"), None));
        assert_eq!(
            page_links("de", "blog", &links(3)),
            "<nav class=\"gesso-pages\" aria-label=\"Seiten\"><ul>\
             <li><a href=\"/blog/page/4/\" rel=\"prev\">Zurück</a></li>\
             <li><a href=\"/blog/\">Neueste</a></li>\
             <li><a href=\"/blog/page/4/\" aria-label=\"Seite 4\">4</a></li>\
             <li><a href=\"/blog/page/3/\" aria-label=\"Seite 3\" aria-current=\"page\">3</a></li>\
             <li><a href=\"/blog/page/2/\">Älteste</a></li>\
             <li><a href=\"/blog/page/2/\" rel=\"next\">Weiter</a></li></ul></nav>"
        );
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
