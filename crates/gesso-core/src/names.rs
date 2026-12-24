//! Names that people choose for themselves. Others go by them, so a name must
//! not turn the text around it or look like nobody.

/// Characters that change the direction of the text after them, and line breaks
/// that are no control characters.
pub fn turns_text(c: char) -> bool {
    matches!(c, '\u{61C}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Without what turns text and control characters, except line breaks and tabs.
pub fn plain(text: &str) -> String {
    let stays = |c: &char| !turns_text(*c) && (!c.is_control() || matches!(c, '\n' | '\t'));
    text.chars().filter(stays).collect()
}

/// The name on one line, or `None` when nothing of it can be seen. A gap is one
/// space, so that what is said after a name, such as "(guest)", stays beside it.
pub fn clean(raw: &str) -> Option<String> {
    let name = plain(raw);
    let words = name.split(|c: char| c.is_whitespace() || is_blank(c));
    let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
    let name = words.join(" ");
    name.chars().any(is_seen).then_some(name)
}

/// Letters by their class that look like a space.
fn is_blank(c: char) -> bool {
    matches!(
        c,
        '\u{115F}' | '\u{1160}' | '\u{2800}' | '\u{3164}' | '\u{FFA0}'
    )
}

/// Not for blanks, nor for characters that only change their neighbours. Those
/// stay in names that need them, such as Persian ones and joined emoji.
fn is_seen(c: char) -> bool {
    let unseen = matches!(c,
        '\u{AD}' | '\u{34F}' | '\u{17B4}' | '\u{17B5}'
        | '\u{180B}'..='\u{180F}' | '\u{200B}'..='\u{200D}' | '\u{2060}'..='\u{206F}'
        | '\u{FE00}'..='\u{FE0F}' | '\u{FEFF}' | '\u{FFF0}'..='\u{FFFB}' | '\u{1BCA0}'..='\u{1BCA3}' | '\u{1D173}'..='\u{1D17A}'
        | '\u{E0000}'..='\u{E0FFF}');
    !unseen && !c.is_whitespace() && !c.is_control()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_turns_nothing_and_can_be_seen() {
        assert_eq!(
            clean(" \u{202E}enimda\u{202C}\u{200F} ").as_deref(),
            Some("enimda")
        );
        assert_eq!(clean("Ann\n\u{2028}  Lee\u{7}").as_deref(), Some("Ann Lee"));
        for nobody in [
            "",
            " \t",
            "\u{200B}",
            "\u{200D}\u{FE0F}",
            "\u{3164}",
            "\u{2800}",
            "\u{E0041}",
        ] {
            assert_eq!(clean(nobody), None, "{nobody:?}");
        }
    }

    #[test]
    fn a_gap_is_one_space_whatever_it_is_made_of() {
        for blank in ['\u{3164}', '\u{FFA0}', '\u{115F}', '\u{1160}', '\u{2800}'] {
            let gap = blank.to_string().repeat(48);
            let name = format!("{gap}Olga{gap}Owner{gap}");
            assert_eq!(clean(&name).as_deref(), Some("Olga Owner"), "{blank:?}");
            assert_eq!(clean(&gap), None, "{blank:?}");
        }
    }

    #[test]
    fn names_of_every_script_stay_as_they_are() {
        let names = [
            "محمد",
            "نیم\u{200C}فاصله",
            "Zoë O’Neil",
            "李雷",
            "\u{1F469}\u{200D}\u{1F4BB}",
            "\u{2764}\u{FE0F}",
        ];
        for name in names {
            assert_eq!(clean(name).as_deref(), Some(name));
        }
    }

    #[test]
    fn plain_text_keeps_its_lines() {
        assert_eq!(plain("One\r\n\u{202E}two\u{0}\tthree"), "One\ntwo\tthree");
    }
}
