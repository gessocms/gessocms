//! The few words Gesso itself puts on a published site.

/// Words in the language of the site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Phrases {
    pub menu: &'static str,
    pub close: &'static str,
    pub missing: &'static str,
    pub missing_text: &'static str,
    pub home: &'static str,
    pub skip: &'static str,
}

const fn p(
    menu: &'static str,
    close: &'static str,
    missing: &'static str,
    missing_text: &'static str,
    home: &'static str,
    skip: &'static str,
) -> Phrases {
    Phrases {
        menu,
        close,
        missing,
        missing_text,
        home,
        skip,
    }
}

pub(crate) const ENGLISH: Phrases = p(
    "Menu",
    "Close",
    "Page not found",
    "There is nothing at this address. The page may have moved, or the link may be wrong.",
    "Go to the home page",
    "Skip to content",
);

/// `None` when the words exist only in English.
pub(crate) fn of(lang: &str) -> Option<Phrases> {
    let lang = lang.to_ascii_lowercase();
    let mut parts = lang.split(['-', '_']);
    let primary = parts.next().unwrap_or_default();
    Some(match primary {
        "en" => ENGLISH,
        "ar" => p(
            "القائمة",
            "إغلاق",
            "الصفحة غير موجودة",
            "لا يوجد شيء في هذا العنوان. ربما نُقلت الصفحة أو أن الرابط غير صحيح.",
            "الذهاب إلى الصفحة الرئيسية",
            "الانتقال إلى المحتوى",
        ),
        "ca" => p(
            "Menú",
            "Tanca",
            "Pàgina no trobada",
            "No hi ha res en aquesta adreça. Potser la pàgina s’ha mogut o l’enllaç és incorrecte.",
            "Ves a la pàgina d’inici",
            "Ves al contingut",
        ),
        "cs" => p(
            "Nabídka",
            "Zavřít",
            "Stránka nenalezena",
            "Na této adrese nic není. Stránka mohla být přesunuta, nebo je odkaz chybný.",
            "Přejít na úvodní stránku",
            "Přejít k obsahu",
        ),
        "da" => p(
            "Menu",
            "Luk",
            "Siden blev ikke fundet",
            "Der er ikke noget på denne adresse. Siden kan være flyttet, eller linket kan være forkert.",
            "Gå til forsiden",
            "Gå til indholdet",
        ),
        "de" => p(
            "Menü",
            "Schließen",
            "Seite nicht gefunden",
            "Unter dieser Adresse gibt es nichts. Vielleicht wurde die Seite verschoben oder der Link ist falsch.",
            "Zur Startseite",
            "Zum Inhalt springen",
        ),
        "el" => p(
            "Μενού",
            "Κλείσιμο",
            "Η σελίδα δεν βρέθηκε",
            "Δεν υπάρχει τίποτα σε αυτή τη διεύθυνση. Η σελίδα ίσως μετακινήθηκε ή ο σύνδεσμος είναι λάθος.",
            "Μετάβαση στην αρχική σελίδα",
            "Μετάβαση στο περιεχόμενο",
        ),
        "es" => p(
            "Menú",
            "Cerrar",
            "Página no encontrada",
            "No hay nada en esta dirección. Puede que la página se haya movido o que el enlace sea incorrecto.",
            "Ir a la página de inicio",
            "Saltar al contenido",
        ),
        "fi" => p(
            "Valikko",
            "Sulje",
            "Sivua ei löytynyt",
            "Tässä osoitteessa ei ole mitään. Sivu on ehkä siirretty tai linkki on väärä.",
            "Siirry etusivulle",
            "Siirry sisältöön",
        ),
        "fr" => p(
            "Menu",
            "Fermer",
            "Page introuvable",
            "Il n’y a rien à cette adresse. La page a peut-être été déplacée, ou le lien est erroné.",
            "Aller à la page d’accueil",
            "Aller au contenu",
        ),
        "he" => p(
            "תפריט",
            "סגירה",
            "הדף לא נמצא",
            "אין דבר בכתובת הזאת. ייתכן שהדף הועבר או שהקישור שגוי.",
            "מעבר לדף הבית",
            "דילוג לתוכן",
        ),
        "hi" => p(
            "मेन्यू",
            "बंद करें",
            "पेज नहीं मिला",
            "इस पते पर कुछ नहीं है। हो सकता है पेज कहीं और चला गया हो या लिंक ग़लत हो।",
            "होम पेज पर जाएँ",
            "सीधे सामग्री पर जाएँ",
        ),
        "hu" => p(
            "Menü",
            "Bezárás",
            "Az oldal nem található",
            "Ezen a címen nincs semmi. Lehet, hogy az oldalt áthelyezték, vagy hibás a hivatkozás.",
            "Ugrás a kezdőlapra",
            "Ugrás a tartalomhoz",
        ),
        "id" => p(
            "Menu",
            "Tutup",
            "Halaman tidak ditemukan",
            "Tidak ada apa pun di alamat ini. Halaman mungkin sudah dipindahkan atau tautannya salah.",
            "Ke halaman beranda",
            "Langsung ke konten",
        ),
        "it" => p(
            "Menu",
            "Chiudi",
            "Pagina non trovata",
            "Non c’è nulla a questo indirizzo. La pagina potrebbe essere stata spostata o il link potrebbe essere errato.",
            "Vai alla pagina iniziale",
            "Vai al contenuto",
        ),
        "ja" => p(
            "メニュー",
            "閉じる",
            "ページが見つかりません",
            "このアドレスにはページがありません。移動したか、リンクが間違っている可能性があります。",
            "ホームページへ",
            "本文へ移動",
        ),
        "ko" => p(
            "메뉴",
            "닫기",
            "페이지를 찾을 수 없습니다",
            "이 주소에는 아무것도 없습니다. 페이지가 이동했거나 링크가 잘못되었을 수 있습니다.",
            "홈페이지로 이동",
            "본문으로 건너뛰기",
        ),
        "nl" => p(
            "Menu",
            "Sluiten",
            "Pagina niet gevonden",
            "Er staat niets op dit adres. Misschien is de pagina verplaatst of klopt de link niet.",
            "Naar de startpagina",
            "Naar de inhoud",
        ),
        "no" | "nb" | "nn" => p(
            "Meny",
            "Lukk",
            "Fant ikke siden",
            "Det er ingenting på denne adressen. Siden kan være flyttet, eller lenken kan være feil.",
            "Gå til forsiden",
            "Gå til innholdet",
        ),
        "pl" => p(
            "Menu",
            "Zamknij",
            "Nie znaleziono strony",
            "Pod tym adresem nic nie ma. Strona mogła zostać przeniesiona albo link jest błędny.",
            "Przejdź do strony głównej",
            "Przejdź do treści",
        ),
        "pt" => p(
            "Menu",
            "Fechar",
            "Página não encontrada",
            "Não há nada neste endereço. A página pode ter mudado de lugar ou o link pode estar errado.",
            "Ir para a página inicial",
            "Ir para o conteúdo",
        ),
        "ro" => p(
            "Meniu",
            "Închide",
            "Pagina nu a fost găsită",
            "Nu există nimic la această adresă. Este posibil ca pagina să fi fost mutată sau ca linkul să fie greșit.",
            "Mergi la pagina principală",
            "Sari la conținut",
        ),
        "ru" => p(
            "Меню",
            "Закрыть",
            "Страница не найдена",
            "По этому адресу ничего нет. Возможно, страницу перенесли или в ссылке ошибка.",
            "Перейти на главную",
            "Перейти к содержимому",
        ),
        "sv" => p(
            "Meny",
            "Stäng",
            "Sidan hittades inte",
            "Det finns inget på den här adressen. Sidan kan ha flyttats eller så är länken fel.",
            "Gå till startsidan",
            "Gå till innehållet",
        ),
        "tr" => p(
            "Menü",
            "Kapat",
            "Sayfa bulunamadı",
            "Bu adreste bir şey yok. Sayfa taşınmış veya bağlantı hatalı olabilir.",
            "Ana sayfaya git",
            "İçeriğe geç",
        ),
        "uk" => p(
            "Меню",
            "Закрити",
            "Сторінку не знайдено",
            "За цією адресою нічого немає. Можливо, сторінку перенесли або в посиланні помилка.",
            "Перейти на головну",
            "Перейти до вмісту",
        ),
        "vi" => p(
            "Trình đơn",
            "Đóng",
            "Không tìm thấy trang",
            "Không có gì ở địa chỉ này. Trang có thể đã được chuyển đi hoặc liên kết bị sai.",
            "Về trang chủ",
            "Chuyển đến nội dung",
        ),
        "zh" if parts.any(|p| matches!(p, "hant" | "tw" | "hk" | "mo")) => p(
            "選單",
            "關閉",
            "找不到頁面",
            "這個網址沒有內容。頁面可能已移動，或連結有誤。",
            "前往首頁",
            "跳至主要內容",
        ),
        "zh" => p(
            "菜单",
            "关闭",
            "找不到页面",
            "此地址没有内容。页面可能已移动，或者链接有误。",
            "前往首页",
            "跳到主要内容",
        ),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The list in `editor/src/pages/siteLanguages.ts`.
    #[test]
    fn every_language_the_editor_offers_has_its_own_words() {
        let source = include_str!("../../../editor/src/pages/siteLanguages.ts");
        let list = source
            .split("const SITE_LANGUAGES = [")
            .nth(1)
            .and_then(|s| s.split(']').next())
            .unwrap();
        let tags: Vec<&str> = list.split('\'').skip(1).step_by(2).collect();
        assert!(tags.len() > 20, "{tags:?}");
        for tag in tags {
            let words = of(tag).unwrap_or_else(|| panic!("no words for {tag}"));
            assert!(crate::speaks(tag), "{tag}");
            let english = tag.starts_with("en");
            assert_eq!(words == ENGLISH, english, "{tag}");
        }
    }

    #[test]
    fn regions_and_scripts_are_understood() {
        assert_eq!(of("pt-BR"), of("pt"));
        assert_eq!(of("zh-TW"), of("zh-Hant"));
        assert_ne!(of("zh-CN"), of("zh-Hant"));
        assert_eq!(of("eu"), None);
    }
}
