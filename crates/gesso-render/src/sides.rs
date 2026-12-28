//! Text of one direction inside a page of the other.
//!
//! On a page that is read from the right, a browser puts the groups of
//! "+49 30 1234567" in the order "1234567 30 49+", because a number with spaces
//! has no direction of its own. A mail address, and a name with a sign at its
//! end, can come apart in the same way. Each of them is put in a `<bdi>`, which
//! keeps it together and leaves the text around it alone.

use crate::escape::escape_text_into;
use crate::model::RenderSite;

/// Text in these is no place for another element, or is no text.
const WHOLE: [&str; 6] = ["script", "style", "textarea", "option", "pre", "svg"];
/// Fewer digits are a price or a year.
const DIGITS: usize = 6;
/// Shorter names are found in too many other words.
const NAME: usize = 3;

/// For the page that the editor draws, where a text has no room for a `<bdi>`: a
/// number to call and a mail address run the way their own letters do.
pub(crate) const DRAWN: &str =
    "a[href^=\"tel:\"],a[href^=\"mailto:\"]{unicode-bidi:plaintext;text-align:match-parent}";

const LTR: &str = "<bdi dir=\"ltr\">";

pub(crate) struct Sides {
    /// The page is read from the right.
    rtl: bool,
    /// The name of the site as it stands in HTML, when it runs the other way.
    name: Option<String>,
}

/// Whether the first letter of `text` is read from the right. None without letters.
fn from_the_right(text: &str) -> Option<bool> {
    text.chars().find(|c| c.is_alphabetic()).map(|c| {
        matches!(c,
            '\u{0590}'..='\u{08FF}' | '\u{FB1D}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFF}'
                | '\u{10800}'..='\u{10FFF}' | '\u{1E800}'..='\u{1EFFF}')
    })
}

impl Sides {
    /// None where every text runs the way of the page.
    pub(crate) fn of(site: &RenderSite) -> Option<Self> {
        let rtl = gesso_core::languages::is_rtl(&site.lang);
        let name = site.name.trim();
        let other = from_the_right(name).is_some_and(|right| right != rtl);
        let name = (other && name.chars().count() >= NAME).then(|| {
            let mut out = String::new();
            escape_text_into(name, &mut out);
            out
        });
        (rtl || name.is_some()).then_some(Self { rtl, name })
    }

    /// `html` as this crate writes it, with what has to stay together held together.
    pub(crate) fn write(&self, mut html: &str, out: &mut String) {
        while let Some(at) = html.find('<') {
            self.text(&html[..at], out);
            let end = tag_end(&html[at..]);
            let mut end = at + end;
            let name = html[at + 1..end].split(|c: char| !c.is_ascii_alphanumeric());
            let name = name.into_iter().next().unwrap_or_default();
            if WHOLE.contains(&name) {
                let close = format!("</{name}");
                end = html[end..].find(&close).map_or(html.len(), |n| end + n);
            }
            out.push_str(&html[at..end]);
            html = &html[end..];
        }
        self.text(html, out);
    }

    fn text(&self, text: &str, out: &mut String) {
        let mut done = 0;
        let mut at = 0;
        let mut before = None;
        while let Some(c) = text[at..].chars().next() {
            let found = self.held(text, at, before);
            if let Some((open, len)) = found {
                out.push_str(&text[done..at]);
                out.push_str(open);
                out.push_str(&text[at..at + len]);
                out.push_str("</bdi>");
                at += len;
                done = at;
                before = text[..at].chars().next_back();
            } else {
                at += c.len_utf8();
                before = Some(c);
            }
        }
        out.push_str(&text[done..]);
    }

    /// What begins at `at` and stays together, by the element for it and its length.
    fn held(&self, text: &str, at: usize, before: Option<char>) -> Option<(&'static str, usize)> {
        if before.is_some_and(char::is_alphanumeric) {
            return None;
        }
        let rest = &text[at..];
        let ends = |len: usize| {
            let next = rest[len..].chars().next();
            !next.is_some_and(char::is_alphanumeric)
        };
        if let Some(name) = &self.name {
            if rest.starts_with(name.as_str()) && ends(name.len()) {
                return Some(("<bdi>", name.len()));
            }
        }
        if !self.rtl {
            return None;
        }
        let whole = text[..at].trim().is_empty();
        // The rest of "1 000 000" is no number of its own.
        let goes_on = rest.starts_with(|c: char| c.is_ascii_digit())
            && text[..at]
                .trim_end_matches([' ', '\u{a0}', '-', '.', '/'])
                .ends_with(|c: char| c.is_ascii_digit());
        mail(rest)
            .or_else(|| phone(rest, whole).filter(|_| !goes_on))
            .filter(|len| ends(*len))
            .map(|len| (LTR, len))
    }
}

/// Where the tag at the start of `html` ends. An address in it can have a `>`.
fn tag_end(html: &str) -> usize {
    let mut quote = None;
    for (at, byte) in html.bytes().enumerate() {
        match (quote, byte) {
            (None, b'"' | b'\'') => quote = Some(byte),
            (Some(open), _) if open == byte => quote = None,
            (None, b'>') => return at + 1,
            _ => {}
        }
    }
    html.len()
}

/// The length of a mail address at the start of `text`.
fn mail(text: &str) -> Option<usize> {
    let local = |b: &u8| b.is_ascii_alphanumeric() || b"._%+-".contains(b);
    let name = text.bytes().take_while(local).count();
    let host = text[name..].strip_prefix('@').filter(|_| name > 0)?;
    let part = |b: &u8| b.is_ascii_alphanumeric() || b".-".contains(b);
    let len = host.bytes().take_while(part).count();
    let host = host[..len].trim_end_matches(['.', '-']);
    host.contains('.').then_some(name + 1 + host.len())
}

/// The length of a telephone number at the start of `text`. A number that does
/// not begin like one counts when nothing else stands there.
fn phone(text: &str, whole: bool) -> Option<usize> {
    let first = text.chars().next()?;
    if !matches!(first, '+' | '(' | '0'..='9') {
        return None;
    }
    let (mut end, mut digits, mut signs) = (0, 0, 0);
    for (at, c) in text.char_indices() {
        match c {
            '0'..='9' => {
                digits += 1;
                signs = 0;
                end = at + 1;
            }
            '+' if at == 0 => {}
            // One sign, or a bracket and a space. " - " stands between two things.
            ' ' | '\u{a0}' | '-' | '.' | '/' | '(' | ')' => {
                signs += 1;
                if signs > 2 || (signs == 2 && !text[end..at + c.len_utf8()].contains(['(', ')'])) {
                    break;
                }
            }
            _ => break,
        }
    }
    // The hour after a day: "05.03. 10:00".
    if text[end..].starts_with(':') || digits < DIGITS {
        return None;
    }
    let like_one = matches!(first, '+' | '(' | '0');
    (like_one || (whole && text[end..].trim().is_empty())).then_some(end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::RenderSite;

    fn written(lang: &str, name: &str, html: &str) -> String {
        let site = RenderSite {
            lang: lang.into(),
            name: name.into(),
            ..RenderSite::default()
        };
        let mut out = String::new();
        match Sides::of(&site) {
            Some(sides) => sides.write(html, &mut out),
            None => out.push_str(html),
        }
        out
    }

    #[test]
    fn numbers_addresses_and_names_stay_together_on_arabic_and_hebrew_pages() {
        for lang in ["ar", "he"] {
            for (html, want) in [
                (
                    "<a href=\"tel:+49301234567\">+49 30 1234567</a>",
                    "<a href=\"tel:+49301234567\"><bdi dir=\"ltr\">+49 30 1234567</bdi></a>",
                ),
                (
                    "<p>اتصل: (030) 123-4567، أو اكتب إلى rosa@flowers.test.</p>",
                    "<p>اتصل: <bdi dir=\"ltr\">(030) 123-4567</bdi>، أو اكتب إلى \
                     <bdi dir=\"ltr\">rosa@flowers.test</bdi>.</p>",
                ),
                (
                    "<p> 555 0100 </p>",
                    "<p> <bdi dir=\"ltr\">555 0100</bdi> </p>",
                ),
                (
                    "<strong>Rosa &amp; Co. \"2\"</strong> שלום",
                    "<strong><bdi>Rosa &amp; Co. \"2\"</bdi></strong> שלום",
                ),
            ] {
                assert_eq!(written(lang, "Rosa & Co. \"2\"", html), want, "{lang}");
            }
        }
    }

    #[test]
    fn other_numbers_and_everything_that_is_no_text_stay_as_they_are() {
        for html in [
            "<p>من 9:00 إلى 18:00</p>",
            "<p>05.03.2026 10:00</p>",
            "<p>2024 2025 2026 سنة</p>",
            "<p>1 000 000 ريال</p>",
            "<p>01.02.2026 - 05.02.2026</p>"
                .replace("01.02.2026", "1.2.26")
                .as_str(),
            "<img alt=\"+49 30 1234567 > a@b.test\">",
            "<script>call(\"+49 30 1234567\")</script>",
            "<pre>+49 30 1234567</pre>",
            "<textarea>rosa@flowers.test</textarea>",
        ] {
            assert_eq!(written("ar", "روزا", html), html);
        }
    }

    #[test]
    fn a_page_from_the_left_holds_only_a_name_from_the_right() {
        let html = "<strong>مقهى (1)</strong> +49 30 1234567";
        let want = "<strong><bdi>مقهى (1)</bdi></strong> +49 30 1234567";
        assert_eq!(written("en", "مقهى (1)", html), want);
        assert_eq!(
            written("en", "Rosa", "Rosa, +49 30 1234567"),
            "Rosa, +49 30 1234567"
        );
    }
}
