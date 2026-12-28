//! Opening hours that somebody wrote in a line, such as "Monday to Friday, 9:00
//! to 17:30; Saturday 10 am to 2 pm", in the languages of the editor.
//!
//! Whoever reads them wrongly sends people to a closed door, so a line with
//! anything that is not understood is not read at all.

use unicode_normalization::UnicodeNormalization;

/// Some days and when it is open on them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    /// From 0 for Monday.
    pub days: Vec<usize>,
    /// Like `09:00`, as from and until. None: closed.
    pub times: Vec<(String, String)>,
    /// The words for the days and for the times, as they were written.
    pub said: (String, String),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Token {
    Day(usize),
    All,
    Week,
    Weekend,
    /// Minutes, whether it says am or pm, and whether it is surely of 24 hours.
    Time(u32, Option<bool>, bool),
    To,
    And,
    End,
    Closed,
    Skip,
}

const DAYS: [&[&str]; 7] = [
    &[
        "monday", "mondays", "mon", "segunda", "segundas", "seg", "lunes", "lun",
    ],
    &[
        "tuesday", "tuesdays", "tue", "tues", "terca", "tercas", "ter", "martes", "mar",
    ],
    &[
        "wednesday",
        "wednesdays",
        "wed",
        "quarta",
        "quartas",
        "qua",
        "miercoles",
        "mie",
    ],
    &[
        "thursday",
        "thursdays",
        "thu",
        "thur",
        "thurs",
        "quinta",
        "quintas",
        "qui",
        "jueves",
        "jue",
    ],
    &[
        "friday", "fridays", "fri", "sexta", "sextas", "sex", "viernes", "vie",
    ],
    &["saturday", "saturdays", "sat", "sabado", "sabados", "sab"],
    &["sunday", "sundays", "sun", "domingo", "domingos", "dom"],
];

fn word(word: &str) -> Option<Token> {
    if let Some(day) = DAYS.iter().position(|names| names.contains(&word)) {
        return Some(Token::Day(day));
    }
    Some(match word {
        "daily" => Token::All,
        "weekdays" => Token::Week,
        "weekend" | "weekends" => Token::Weekend,
        "to" | "until" | "till" | "through" | "a" | "as" | "ao" | "ate" | "al" | "hasta" => {
            Token::To
        }
        "and" | "e" | "y" => Token::And,
        "closed" | "fechado" | "cerrado" => Token::Closed,
        "every" | "open" | "from" | "on" | "aberto" | "abierto" | "das" | "de" | "da" | "del"
        | "la" | "las" | "los" | "el" | "h" | "hs" | "hrs" | "feira" | "feiras" => Token::Skip,
        _ => return None,
    })
}

/// Said in several words.
const PHRASES: [(&str, Token); 6] = [
    ("every day", Token::All),
    ("todos os dias", Token::All),
    ("todos los dias", Token::All),
    ("fim de semana", Token::Weekend),
    ("fin de semana", Token::Weekend),
    ("fines de semana", Token::Weekend),
];

/// The time at the start of `text`, and its bytes.
fn time(text: &str) -> Option<(Token, usize)> {
    let number = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let digits = number(text);
    if !(1..=2).contains(&digits) {
        return None;
    }
    let hour: u32 = text[..digits].parse().ok()?;
    let mut at = digits;
    let mut minutes = 0;
    let mut whole = false;
    let rest = &text[at..];
    if rest.starts_with([':', '.', 'h']) && number(&rest[1..]) == 2 {
        minutes = rest[1..3].parse().ok()?;
        at += 3;
        whole = true;
    } else if rest.starts_with('h') {
        at += 1;
        whole = true;
    }
    let rest = &text[at..];
    let near = rest.trim_start_matches(' ');
    let gap = rest.len() - near.len();
    let mut half = None;
    for (name, late) in [("a.m.", false), ("p.m.", true), ("am", false), ("pm", true)] {
        let more = near.strip_prefix(name);
        if more.is_some_and(|more| !more.starts_with(char::is_alphanumeric)) {
            half = Some(late);
            at += gap + name.len();
            break;
        }
    }
    let hour = match half {
        Some(_) if !(1..=12).contains(&hour) => return None,
        Some(late) => hour % 12 + if late { 12 } else { 0 },
        None => hour,
    };
    if minutes > 59 || hour > 24 || (hour == 24 && minutes > 0) {
        return None;
    }
    let sure = half.is_some() || whole || hour > 12;
    Some((Token::Time(hour * 60 + minutes, half, sure), at))
}

/// Every token with its place in `text`. `plain` has the same number of
/// characters, and each stands for the one at its place.
fn tokens(text: &str, plain: &str) -> Option<Vec<(Token, usize, usize)>> {
    let places: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
    let place = |at: usize| {
        let nth = plain[..at].chars().count();
        places.get(nth).copied().unwrap_or(text.len())
    };
    let mut out: Vec<(Token, usize, usize)> = Vec::new();
    let mut at = 0;
    while let Some(first) = plain[at..].chars().next() {
        let rest = &plain[at..];
        let phrase = PHRASES.iter().find(|(said, _)| rest.starts_with(said));
        let (token, bytes) = if let Some((said, token)) = phrase {
            (*token, said.len())
        } else if first.is_ascii_digit() {
            time(rest)?
        } else if first.is_alphabetic() {
            let bytes = rest
                .find(|c: char| !c.is_alphabetic())
                .unwrap_or(rest.len());
            (word(&rest[..bytes])?, bytes)
        } else {
            let token = match first {
                ' ' | ':' | '.' | '(' | ')' | '|' => Token::Skip,
                // "segunda-feira"
                '-' if rest[1..].starts_with("feira") => Token::Skip,
                '-' | '–' | '—' | '−' => Token::To,
                ',' | '&' | '+' | '/' | '·' => Token::And,
                ';' | '\n' => Token::End,
                _ => return None,
            };
            (token, first.len_utf8())
        };
        if token != Token::Skip {
            out.push((token, place(at), place(at + bytes)));
        }
        at += bytes;
    }
    Some(out)
}

/// Read the opening hours in `text`. `None` when there is anything in it that is
/// not clear, or when it names no days.
#[must_use]
pub fn read(text: &str) -> Option<Vec<Span>> {
    // One letter for each, so that places stay the same.
    let plain = text.chars().map(|c| {
        let c = std::iter::once(c).nfd().next().unwrap_or(c);
        let mut small = c.to_lowercase();
        small.next().filter(|_| small.next().is_none()).unwrap_or(c)
    });
    let plain: String = plain.collect();
    let tokens = tokens(text, &plain)?;
    let mut spans: Vec<Span> = Vec::new();
    let mut at = 0;
    let peek = |at: usize| tokens.get(at).map(|(token, ..)| *token);
    let said = |from: usize, to: usize| text[tokens[from].1..tokens[to - 1].2].to_owned();
    while at < tokens.len() {
        while matches!(peek(at), Some(Token::And | Token::End)) {
            at += 1;
        }
        if at == tokens.len() {
            break;
        }
        let start = at;
        let mut days = Vec::new();
        loop {
            match peek(at) {
                Some(Token::Day(from)) => {
                    at += 1;
                    let to = match (peek(at), peek(at + 1)) {
                        (Some(Token::To), Some(Token::Day(to))) => {
                            at += 2;
                            to
                        }
                        _ => from,
                    };
                    days.extend((0..=(to + 7 - from) % 7).map(|n| (from + n) % 7));
                }
                Some(Token::All) => (at, days) = (at + 1, (0..7).collect()),
                Some(Token::Week) => (at += 1, days.extend(0..5)).1,
                Some(Token::Weekend) => (at += 1, days.extend(5..7)).1,
                _ => return None,
            }
            let more = |token| {
                matches!(
                    token,
                    Some(Token::Day(_) | Token::All | Token::Week | Token::Weekend)
                )
            };
            if peek(at) == Some(Token::And) && more(peek(at + 1)) {
                at += 1;
            } else if !more(peek(at)) {
                break;
            }
        }
        let on = said(start, at);
        if peek(at) == Some(Token::And) {
            at += 1;
        }
        let start = at;
        let mut times = Vec::new();
        if peek(at) == Some(Token::Closed) {
            at += 1;
        } else {
            loop {
                let (from, to) = match (peek(at), peek(at + 1), peek(at + 2)) {
                    (Some(from), Some(Token::To), Some(to)) => (from, to),
                    _ => return None,
                };
                let next = span(from, to)?;
                // "9:00 to 12:00, 2:00 to 6:00" means the afternoon and does not say so.
                if times.last().is_some_and(|(_, until)| next.0 < *until) {
                    return None;
                }
                times.push(next);
                at += 3;
                let and = peek(at) == Some(Token::And);
                if and && matches!(peek(at + 1), Some(Token::Time(..))) {
                    at += 1;
                } else {
                    break;
                }
            }
        }
        // Said twice for one day: nobody knows which is right.
        if (spans.iter()).any(|span| span.days.iter().any(|day| days.contains(day))) {
            return None;
        }
        days.sort_unstable();
        days.dedup();
        let said = (on, said(start, at));
        spans.push(Span { days, times, said });
    }
    (!spans.is_empty()).then_some(spans)
}

fn span(from: Token, to: Token) -> Option<(String, String)> {
    let (Token::Time(mut from, half, sure), Token::Time(to, late, sure_to)) = (from, to) else {
        return None;
    };
    from %= 24 * 60;
    let hours = |minutes: u32| (minutes / 60 + 11) % 12;
    // Whether this can be a time of a clock with twelve hours that does not say
    // which half of the day it means.
    let either = |minutes: u32| (60..13 * 60).contains(&minutes);
    match (half, late) {
        // "9 to 5 pm" begins in the morning, and "2 to 5 pm" could be either.
        (None, Some(true)) if from <= 12 * 60 => {
            if hours(from) < hours(to) && from >= 60 {
                return None;
            }
        }
        // "10 to 3 am" begins in the evening, or in the morning before.
        (None, Some(false)) if either(from) && to <= from => return None,
        (None, None) if !sure && !sure_to => return None,
        // "9:00 to 5:00" ends at 17:00, and nobody opens for "2:00 to 5:00" at
        // night. From 18:00 to 2:00 is a night.
        (None, None) if either(from) && either(to) && (to < from || from < 5 * 60) => return None,
        (Some(_), None) if !sure_to => return None,
        // "9 am to 5:00", and "1 pm to 5:00". From 6 pm to 2:00 is a night.
        (Some(false), None) if either(to) && to < from => return None,
        (Some(true), None) if either(to) && hours(to) > hours(from) => return None,
        _ => {}
    }
    if from == to {
        return None;
    }
    // From 00:00 to 00:00 would say that it is closed.
    let to = match (from, to) {
        (0, 1440) => 1439,
        (_, to) => to,
    };
    let write = |minutes: u32| format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60);
    Some((write(from), write(to)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(text: &str) -> Option<Vec<String>> {
        let spans = read(text)?.into_iter().map(|span| {
            let days: String = span.days.iter().map(|day| day.to_string()).collect();
            let times: Vec<String> = (span.times.iter())
                .map(|(from, to)| format!("{from}-{to}"))
                .collect();
            format!("{days} {}", times.join("+"))
        });
        Some(spans.collect())
    }

    #[test]
    fn hours_are_read_as_people_write_them() {
        for (text, want) in [
            (
                "Tuesday to Saturday, 9:00 to 18:00",
                vec!["12345 09:00-18:00"],
            ),
            ("Every Saturday, 10:00 to 13:00", vec!["5 10:00-13:00"]),
            (
                "Mon–Fri 8:30–17:00; Sat 10–14h, Sunday closed",
                vec!["01234 08:30-17:00", "5 10:00-14:00", "6 "],
            ),
            (
                "Monday to Friday 9 am to 5:30 pm",
                vec!["01234 09:00-17:30"],
            ),
            (
                "Mon, Wed and Fri: 9:00-12:00, 14:00-18:00",
                vec!["024 09:00-12:00+14:00-18:00"],
            ),
            ("Every day, 18:00 to 2:00", vec!["0123456 18:00-02:00"]),
            ("Friday to Monday 18:00 - 24:00", vec!["0456 18:00-00:00"]),
            ("Every day, 0:00 to 24:00", vec!["0123456 00:00-23:59"]),
            ("Todos os dias, das 0h às 24h", vec!["0123456 00:00-23:59"]),
            ("Friday 6 pm to 2 am", vec!["4 18:00-02:00"]),
            ("Friday 6 pm to 2:00", vec!["4 18:00-02:00"]),
            ("Friday 22 to 3 am", vec!["4 22:00-03:00"]),
            ("Monday 8 to 11 am", vec!["0 08:00-11:00"]),
            ("Monday 5:00 to 12:00", vec!["0 05:00-12:00"]),
            ("Monday 12:00 to 5 pm", vec!["0 12:00-17:00"]),
            ("Segunda a sexta, das 9h às 18h", vec!["01234 09:00-18:00"]),
            (
                "Terça-feira a sábado: 9h30 às 19h; domingo fechado",
                vec!["12345 09:30-19:00", "6 "],
            ),
            (
                "Lunes a viernes de 9:00 a 14:00 y de 17:00 a 20:00",
                vec!["01234 09:00-14:00+17:00-20:00"],
            ),
            ("Todos los días, 10.00 a 22.00", vec!["0123456 10:00-22:00"]),
        ] {
            let want: Vec<String> = want.into_iter().map(str::to_owned).collect();
            assert_eq!(said(text), Some(want), "{text}");
        }
    }

    #[test]
    fn what_is_not_clear_is_not_read() {
        for text in [
            "",
            "9:00 to 18:00",
            "Monday to Friday",
            "By appointment",
            "Monday to Friday, 9 to 5",
            "Monday 2 to 5 pm",
            "Monday to Friday, 9:00 to 5:00",
            "Mon-Fri 8:30 - 6:00",
            "Friday 10 to 3 am",
            "Friday 10:00 to 3 am",
            "Monday 9 am to 5:00",
            "Monday 1 pm to 5:00",
            "Monday 12:30 to 5:00",
            "Monday 2:00 to 5:00",
            "Monday 9:00 to 12:00, 2:00 to 6:00",
            "Monday to Friday, 9:00 to 18:00, or call us",
            "Monday 9:00 to 25:00",
            "Monday 9:00 to 12:00; Monday 14:00 to 18:00",
            "Summer: Monday 9:00 to 12:00",
        ] {
            assert_eq!(said(text), None, "{text}");
        }
    }

    #[test]
    fn the_words_stay_as_they_were_written() {
        let spans = read("Terça a Sábado, 9h às 18h; Domingo: fechado").unwrap();
        let said: Vec<_> = spans.into_iter().map(|span| span.said).collect();
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            said,
            [
                pair("Terça a Sábado", "9h às 18h"),
                pair("Domingo", "fechado")
            ]
        );
    }
}
