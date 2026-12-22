//! Dates and numbers written the way the language of the site writes them.
//!
//! A language without an entry gets the international forms, which are never
//! wrong: `2026-12-31` and `1234.50`.

use gesso_core::content::value::is_date;

struct Language {
    code: &'static str,
    /// As they stand next to a day.
    months: [&'static str; 12],
    short: [&'static str; 12],
    /// `{d}` day, `{m}` month name, `{s}` short name, `{n}` month, `{y}` year.
    long: &'static str,
    medium: &'static str,
}

#[rustfmt::skip]
const LANGUAGES: &[Language] = &[
    Language { code: "en", months: ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
        short: ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
        long: "{m} {d}, {y}", medium: "{s} {d}, {y}" },
    Language { code: "de", months: ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"],
        short: [""; 12], long: "{d}. {m} {y}", medium: "{dd}.{nn}.{y}" },
    Language { code: "fr", months: ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"],
        short: ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."],
        long: "{d} {m} {y}", medium: "{d} {s} {y}" },
    Language { code: "es", months: ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"],
        short: ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"],
        long: "{d} de {m} de {y}", medium: "{d} {s} {y}" },
    Language { code: "it", months: ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"],
        short: ["gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic"],
        long: "{d} {m} {y}", medium: "{d} {s} {y}" },
    Language { code: "pt", months: ["janeiro", "fevereiro", "março", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"],
        short: ["jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez."],
        long: "{d} de {m} de {y}", medium: "{d} de {s} de {y}" },
    Language { code: "nl", months: ["januari", "februari", "maart", "april", "mei", "juni", "juli", "augustus", "september", "oktober", "november", "december"],
        short: ["jan", "feb", "mrt", "apr", "mei", "jun", "jul", "aug", "sep", "okt", "nov", "dec"],
        long: "{d} {m} {y}", medium: "{d} {s} {y}" },
    Language { code: "da", months: ["januar", "februar", "marts", "april", "maj", "juni", "juli", "august", "september", "oktober", "november", "december"],
        short: ["jan.", "feb.", "mar.", "apr.", "maj", "jun.", "jul.", "aug.", "sep.", "okt.", "nov.", "dec."],
        long: "{d}. {m} {y}", medium: "{d}. {s} {y}" },
    Language { code: "no", months: ["januar", "februar", "mars", "april", "mai", "juni", "juli", "august", "september", "oktober", "november", "desember"],
        short: ["jan.", "feb.", "mars", "apr.", "mai", "juni", "juli", "aug.", "sep.", "okt.", "nov.", "des."],
        long: "{d}. {m} {y}", medium: "{d}. {s} {y}" },
    Language { code: "sv", months: ["januari", "februari", "mars", "april", "maj", "juni", "juli", "augusti", "september", "oktober", "november", "december"],
        short: ["jan.", "feb.", "mars", "apr.", "maj", "juni", "juli", "aug.", "sep.", "okt.", "nov.", "dec."],
        long: "{d} {m} {y}", medium: "{d} {s} {y}" },
    Language { code: "fi", months: ["tammikuuta", "helmikuuta", "maaliskuuta", "huhtikuuta", "toukokuuta", "kesäkuuta", "heinäkuuta", "elokuuta", "syyskuuta", "lokakuuta", "marraskuuta", "joulukuuta"],
        short: [""; 12], long: "{d}. {m} {y}", medium: "{d}.{n}.{y}" },
    Language { code: "pl", months: ["stycznia", "lutego", "marca", "kwietnia", "maja", "czerwca", "lipca", "sierpnia", "września", "października", "listopada", "grudnia"],
        short: ["sty", "lut", "mar", "kwi", "maj", "cze", "lip", "sie", "wrz", "paź", "lis", "gru"],
        long: "{d} {m} {y}", medium: "{d} {s} {y}" },
    Language { code: "cs", months: ["ledna", "února", "března", "dubna", "května", "června", "července", "srpna", "září", "října", "listopadu", "prosince"],
        short: [""; 12], long: "{d}. {m} {y}", medium: "{d}. {n}. {y}" },
    Language { code: "sk", months: ["januára", "februára", "marca", "apríla", "mája", "júna", "júla", "augusta", "septembra", "októbra", "novembra", "decembra"],
        short: [""; 12], long: "{d}. {m} {y}", medium: "{d}. {n}. {y}" },
    Language { code: "hu", months: ["január", "február", "március", "április", "május", "június", "július", "augusztus", "szeptember", "október", "november", "december"],
        short: ["jan.", "febr.", "márc.", "ápr.", "máj.", "jún.", "júl.", "aug.", "szept.", "okt.", "nov.", "dec."],
        long: "{y}. {m} {d}.", medium: "{y}. {s} {d}." },
    Language { code: "ro", months: ["ianuarie", "februarie", "martie", "aprilie", "mai", "iunie", "iulie", "august", "septembrie", "octombrie", "noiembrie", "decembrie"],
        short: ["ian.", "feb.", "mar.", "apr.", "mai", "iun.", "iul.", "aug.", "sept.", "oct.", "nov.", "dec."],
        long: "{d} {m} {y}", medium: "{d} {s} {y}" },
    Language { code: "tr", months: ["Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim", "Kasım", "Aralık"],
        short: ["Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara"],
        long: "{d} {m} {y}", medium: "{d} {s} {y}" },
    Language { code: "ru", months: ["января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря"],
        short: ["янв.", "февр.", "мар.", "апр.", "мая", "июн.", "июл.", "авг.", "сент.", "окт.", "нояб.", "дек."],
        long: "{d} {m} {y} г.", medium: "{d} {s} {y} г." },
    Language { code: "uk", months: ["січня", "лютого", "березня", "квітня", "травня", "червня", "липня", "серпня", "вересня", "жовтня", "листопада", "грудня"],
        short: ["січ.", "лют.", "бер.", "квіт.", "трав.", "черв.", "лип.", "серп.", "вер.", "жовт.", "лист.", "груд."],
        long: "{d} {m} {y} р.", medium: "{d} {s} {y} р." },
    Language { code: "el", months: ["Ιανουαρίου", "Φεβρουαρίου", "Μαρτίου", "Απριλίου", "Μαΐου", "Ιουνίου", "Ιουλίου", "Αυγούστου", "Σεπτεμβρίου", "Οκτωβρίου", "Νοεμβρίου", "Δεκεμβρίου"],
        short: ["Ιαν", "Φεβ", "Μαρ", "Απρ", "Μαΐ", "Ιουν", "Ιουλ", "Αυγ", "Σεπ", "Οκτ", "Νοε", "Δεκ"],
        long: "{d} {m} {y}", medium: "{d} {s} {y}" },
    Language { code: "ca", months: ["de gener", "de febrer", "de març", "d’abril", "de maig", "de juny", "de juliol", "d’agost", "de setembre", "d’octubre", "de novembre", "de desembre"],
        short: ["gen.", "febr.", "març", "abr.", "maig", "juny", "jul.", "ag.", "set.", "oct.", "nov.", "des."],
        long: "{d} {m} del {y}", medium: "{d} {s} {y}" },
    Language { code: "hr", months: ["siječnja", "veljače", "ožujka", "travnja", "svibnja", "lipnja", "srpnja", "kolovoza", "rujna", "listopada", "studenoga", "prosinca"],
        short: ["sij", "velj", "ožu", "tra", "svi", "lip", "srp", "kol", "ruj", "lis", "stu", "pro"],
        long: "{d}. {m} {y}.", medium: "{d}. {s} {y}." },
    Language { code: "id", months: ["Januari", "Februari", "Maret", "April", "Mei", "Juni", "Juli", "Agustus", "September", "Oktober", "November", "Desember"],
        short: ["Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des"],
        long: "{d} {m} {y}", medium: "{d} {s} {y}" },
    Language { code: "vi", months: [""; 12], short: [""; 12], long: "{d} tháng {n}, {y}", medium: "{d} thg {n}, {y}" },
    Language { code: "ja", months: [""; 12], short: [""; 12], long: "{y}年{n}月{d}日", medium: "{y}/{nn}/{dd}" },
    Language { code: "zh", months: [""; 12], short: [""; 12], long: "{y}年{n}月{d}日", medium: "{y}年{n}月{d}日" },
    Language { code: "ko", months: [""; 12], short: [""; 12], long: "{y}년 {n}월 {d}일", medium: "{y}. {n}. {d}." },
    Language { code: "he", months: ["ינואר", "פברואר", "מרץ", "אפריל", "מאי", "יוני", "יולי", "אוגוסט", "ספטמבר", "אוקטובר", "נובמבר", "דצמבר"],
        short: ["ינו׳", "פבר׳", "מרץ", "אפר׳", "מאי", "יוני", "יולי", "אוג׳", "ספט׳", "אוק׳", "נוב׳", "דצמ׳"],
        long: "{d} ב{m} {y}", medium: "{d} ב{s} {y}" },
    Language { code: "ar", months: ["يناير", "فبراير", "مارس", "أبريل", "مايو", "يونيو", "يوليو", "أغسطس", "سبتمبر", "أكتوبر", "نوفمبر", "ديسمبر"],
        short: [""; 12], long: "{d} {m} {y}", medium: "{d} {m} {y}" },
];

/// Thousands and decimal separators, and from how many digits on thousands
/// are set apart.
fn separators(primary: &str) -> (&'static str, &'static str, usize) {
    match primary {
        "en" | "he" | "ja" | "zh" | "ko" | "ar" => (",", ".", 4),
        "de" | "it" | "nl" | "da" | "id" | "tr" | "el" | "vi" | "ro" | "hr" | "ca" => (".", ",", 4),
        "pt" => (".", ",", 4),
        "es" => (".", ",", 5),
        "fr" => ("\u{202f}", ",", 4),
        "ru" | "uk" | "cs" | "sk" | "hu" | "fi" | "sv" | "no" => ("\u{a0}", ",", 4),
        "pl" => ("\u{a0}", ",", 5),
        _ => ("", ".", usize::MAX),
    }
}

/// Formats for one site language, like `de` or `pt-BR`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Formats {
    primary: String,
    region: String,
}

impl Formats {
    #[must_use]
    pub fn new(lang: &str) -> Self {
        let lang = if lang.is_empty() { "en" } else { lang };
        let mut parts = lang.split(['-', '_']).map(str::to_ascii_lowercase);
        let primary = parts.next().unwrap_or_default();
        Self {
            primary: match primary.as_str() {
                "nb" | "nn" => "no".into(),
                _ => primary,
            },
            region: parts.next_back().unwrap_or_default(),
        }
    }

    /// `value` in one of the formats a node can ask for. `None` when this
    /// format is not for such a value.
    #[must_use]
    pub fn date(&self, format: &str, date: &str) -> Option<String> {
        let day = date.get(..10).filter(|d| is_date(d))?;
        let language = LANGUAGES.iter().find(|l| l.code == self.primary);
        // Everywhere but the United States and a few others.
        let day_first = self.primary == "en"
            && !matches!(self.region.as_str(), "" | "us" | "ph" | "ca" | "latn");
        let pattern = match (format, language) {
            ("date:iso", _) | ("date:long" | "date:medium", None) => return Some(day.to_owned()),
            ("date:long", _) if day_first => "{d} {m} {y}",
            ("date:medium", _) if day_first => "{d} {s} {y}",
            ("date:long", Some(l)) => l.long,
            ("date:medium", Some(l)) => l.medium,
            _ => return None,
        };
        let (year, month, d) = (&day[..4], &day[5..7], &day[8..]);
        let at = month.parse::<usize>().unwrap_or(1) - 1;
        let name = |list: &[&'static str; 12]| list[at.min(11)];
        let plain = |s: &str| s.trim_start_matches('0').to_owned();
        let mut out = pattern
            .replace("{dd}", d)
            .replace("{nn}", month)
            .replace("{d}", &plain(d))
            .replace("{n}", &plain(month))
            .replace("{y}", &plain(year));
        if let Some(l) = language {
            out = out
                .replace("{m}", name(&l.months))
                .replace("{s}", name(&l.short));
        }
        Some(out)
    }

    #[must_use]
    pub fn number(&self, format: &str, n: f64) -> Option<String> {
        let text = match format {
            "number:0" => format!("{n:.0}"),
            "number:2" => format!("{n:.2}"),
            _ => return None,
        };
        let (sign, text) = match text.strip_prefix('-') {
            Some(rest) if rest.bytes().any(|b| (b'1'..=b'9').contains(&b)) => ("-", rest),
            Some(rest) => ("", rest),
            None => ("", text.as_str()),
        };
        let (whole, part) = text.split_once('.').unwrap_or((text, ""));
        let (group, point, from) = separators(&self.primary);
        let mut out = sign.to_owned();
        for (i, c) in whole.chars().enumerate() {
            if i > 0 && whole.len() >= from && (whole.len() - i).is_multiple_of(3) {
                out.push_str(group);
            }
            out.push(c);
        }
        if !part.is_empty() {
            out.push_str(point);
            out.push_str(part);
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_follow_the_language_of_the_site() {
        for (lang, long, medium) in [
            ("en", "March 5, 2026", "Mar 5, 2026"),
            ("", "March 5, 2026", "Mar 5, 2026"),
            ("en-GB", "5 March 2026", "5 Mar 2026"),
            ("de-CH", "5. März 2026", "05.03.2026"),
            ("pt-BR", "5 de março de 2026", "5 de mar. de 2026"),
            ("nb", "5. mars 2026", "5. mars 2026"),
            ("ru", "5 марта 2026 г.", "5 мар. 2026 г."),
            ("hu", "2026. március 5.", "2026. márc. 5."),
            ("zh-Hant-TW", "2026年3月5日", "2026年3月5日"),
            ("tlh", "2026-03-05", "2026-03-05"),
        ] {
            let f = Formats::new(lang);
            let day = "2026-03-05T23:59:00Z";
            assert_eq!(f.date("date:long", day).as_deref(), Some(long), "{lang}");
            let got = f.date("date:medium", day);
            assert_eq!(got.as_deref(), Some(medium), "{lang}");
            let got = f.date("date:iso", day);
            assert_eq!(got.as_deref(), Some("2026-03-05"));
        }
        let en = Formats::new("en");
        assert_eq!(en.date("date:long", "soon"), None);
        assert_eq!(en.date("number:0", "2026-03-05"), None);
        for l in LANGUAGES {
            let used = format!("{}{}", l.long, l.medium);
            let named = |list: &[&str; 12]| list.iter().all(|m| !m.is_empty());
            assert!(!used.contains("{m}") || named(&l.months), "{}", l.code);
            assert!(!used.contains("{s}") || named(&l.short), "{}", l.code);
        }
    }

    #[test]
    fn numbers_follow_the_language_of_the_site() {
        for (lang, whole, cents) in [
            ("en", "1,234,568", "1,234,567.89"),
            ("de", "1.234.568", "1.234.567,89"),
            (
                "fr",
                "1\u{202f}234\u{202f}568",
                "1\u{202f}234\u{202f}567,89",
            ),
            ("tlh", "1234568", "1234567.89"),
        ] {
            let f = Formats::new(lang);
            let n = 1_234_567.89;
            assert_eq!(f.number("number:0", n).as_deref(), Some(whole));
            assert_eq!(f.number("number:2", n).as_deref(), Some(cents));
        }
        let es = Formats::new("es");
        assert_eq!(es.number("number:0", 1234.0).as_deref(), Some("1234"));
        assert_eq!(es.number("number:0", -12345.0).as_deref(), Some("-12.345"));
        assert_eq!(es.number("number:2", -0.001).as_deref(), Some("0,00"));
        assert_eq!(es.number("date:iso", 1.0), None);
    }
}
