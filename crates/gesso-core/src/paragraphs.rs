//! Two people in one text: put the changes of both together, paragraph by
//! paragraph.
//!
//! [`merge`] is given the text both started from and what each made of it. What
//! only one of them changed is taken. Where both changed the same paragraph, or
//! one changed what the other took out, the two versions stand beside each
//! other as [`Both`], and a person decides.
//!
//! A paragraph is whatever stands at the top of the text: a heading, a list, a
//! picture. A text without tags is taken line by line.

use serde::{Deserialize, Serialize};
use std::ops::Range;

/// Comparing two texts takes a table of this many cells at most: 2,000
/// paragraphs that all changed. Above it both changed the whole text.
const MAX_CELLS: usize = 4_000_000;

/// Whose version of a paragraph that both changed is taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Prefer {
    Ours,
    Theirs,
}

/// One place that both changed, as each of them left it. Empty for whoever
/// took it out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Both {
    pub ours: String,
    pub theirs: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merged {
    pub text: String,
    /// Places where `text` holds one version of two.
    pub both: Vec<Both>,
}

/// What a text said before an edit, as the part that the edit replaced.
/// Positions count UTF-16 units, as a browser does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Was {
    /// How much of the new text stood there already, from its start.
    pub start: usize,
    /// The same from its end.
    pub end: usize,
    pub text: String,
}

impl Was {
    /// The text before the edit that made `now` of it. `None` when it does not
    /// belong to `now`.
    pub fn before(&self, now: &str) -> Option<String> {
        let units: usize = now.chars().map(char::len_utf16).sum();
        let kept = units.checked_sub(self.end)?;
        if self.start > kept {
            return None;
        }
        let (start, end) = (byte_at(now, self.start)?, byte_at(now, kept)?);
        Some([&now[..start], &self.text, &now[end..]].concat())
    }
}

/// `None` inside of a character.
fn byte_at(text: &str, units: usize) -> Option<usize> {
    let mut seen = 0;
    for (at, char) in text.char_indices() {
        if seen >= units {
            return (seen == units).then_some(at);
        }
        seen += char.len_utf16();
    }
    (seen == units).then_some(text.len())
}

/// Elements that stand by themselves. Everything else runs along in a line.
const INLINE: &[&str] = &[
    "a", "abbr", "b", "br", "code", "em", "i", "kbd", "mark", "s", "small", "span", "strong",
    "sub", "sup", "u",
];
const VOID: &[&str] = &["br", "hr", "img", "source", "track", "wbr", "col", "input"];

/// What stands at the top of a cleaned rich text, in order. Space between
/// blocks says nothing and is left out.
fn blocks(html: &str) -> Vec<&str> {
    let mut out = Vec::new();
    // Where the piece that is being read began, and how deep it is by now.
    let (mut start, mut depth, mut at) = (0, 0usize, 0);
    let mut line = true;
    let mut push = |from: usize, to: usize| {
        let piece = &html[from..to];
        if !piece.trim().is_empty() {
            out.push(piece);
        }
    };
    while let Some(open) = html[at..].find('<').map(|i| at + i) {
        // The cleaner writes `>` in a value as `&gt;`.
        let Some(end) = html[open..].find('>').map(|i| open + i + 1) else {
            break;
        };
        let tag = &html[open + 1..end - 1];
        let closes = tag.starts_with('/');
        let name = tag.trim_start_matches('/');
        let name = &name[..name
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(name.len())];
        let alone = VOID.contains(&name) || tag.ends_with('/');
        if depth == 0 && !closes && !INLINE.contains(&name) {
            if line {
                push(start, open);
            }
            (start, line) = (open, false);
        }
        if closes {
            depth = depth.saturating_sub(1);
        } else if !alone {
            depth += 1;
        }
        if depth == 0 && !line {
            push(start, end);
            (start, line) = (end, true);
        }
        at = end;
    }
    push(start, html.len());
    out
}

/// A text with tags has paragraphs, another one has lines.
fn pieces(text: &str, rich: bool) -> Vec<&str> {
    match rich {
        _ if text.is_empty() => Vec::new(),
        true => blocks(text),
        false => text.split('\n').collect(),
    }
}

/// One change: this part of the old text became that part of the new one.
#[derive(Debug, Clone)]
struct Hunk {
    old: Range<usize>,
    new: Range<usize>,
}

fn hunks(old: &[&str], new: &[&str]) -> Vec<Hunk> {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let most = old.len().min(new.len()) - head;
    let tail = (old.iter().rev().zip(new.iter().rev()))
        .take(most)
        .take_while(|(a, b)| a == b)
        .count();
    let (a, b) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    if a.is_empty() && b.is_empty() {
        return Vec::new();
    }
    if a.is_empty() || b.is_empty() || a.len() * b.len() > MAX_CELLS {
        return vec![Hunk {
            old: head..old.len() - tail,
            new: head..new.len() - tail,
        }];
    }
    // The longest common part, from the back, so that it is read forwards.
    let wide = b.len() + 1;
    let mut best = vec![0u32; (a.len() + 1) * wide];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            best[i * wide + j] = match a[i] == b[j] {
                true => best[(i + 1) * wide + j + 1] + 1,
                false => best[(i + 1) * wide + j].max(best[i * wide + j + 1]),
            };
        }
    }
    let mut out: Vec<Hunk> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            (i, j) = (i + 1, j + 1);
            continue;
        }
        let (from_i, from_j) = (i, j);
        while i < a.len() || j < b.len() {
            if i < a.len() && j < b.len() && a[i] == b[j] {
                break;
            }
            let down =
                i < a.len() && (j == b.len() || best[(i + 1) * wide + j] >= best[i * wide + j + 1]);
            if down {
                i += 1;
            } else {
                j += 1;
            }
        }
        cut(head + from_i..head + i, head + from_j..head + j, &mut out);
    }
    out
}

/// As many paragraphs as before means that each of them was changed by itself,
/// and somebody else can have changed the one beside it.
fn cut(old: Range<usize>, new: Range<usize>, out: &mut Vec<Hunk>) {
    if old.len() != new.len() {
        return out.push(Hunk { old, new });
    }
    out.extend(old.zip(new).map(|(i, j)| Hunk {
        old: i..i + 1,
        new: j..j + 1,
    }));
}

/// Both changed the same paragraphs. Two who only added something at the same
/// place did not: both stay, theirs first, since it is there already.
fn meet(a: &Range<usize>, b: &Range<usize>) -> bool {
    match (a.is_empty(), b.is_empty()) {
        (true, true) => false,
        (true, false) => b.start < a.start && a.start < b.end,
        (false, true) => a.start < b.start && b.start < a.end,
        (false, false) => a.start < b.end && b.start < a.end,
    }
}

/// Put `ours` and `theirs`, which were both made of `was`, together. `rich`
/// says that the texts are cleaned HTML.
pub fn merge(was: &str, theirs: &str, ours: &str, rich: bool, prefer: Prefer) -> Merged {
    let plain = |text: &str| Merged {
        text: text.to_owned(),
        both: Vec::new(),
    };
    if ours == theirs || theirs == was {
        return plain(ours);
    }
    if ours == was {
        return plain(theirs);
    }
    let old = pieces(was, rich);
    let (t, o) = (pieces(theirs, rich), pieces(ours, rich));
    let (by_them, by_us) = (hunks(&old, &t), hunks(&old, &o));
    let glue = if rich { "" } else { "\n" };
    let (mut out, mut both): (Vec<&str>, Vec<Both>) = Default::default();
    let (mut i, mut j, mut at) = (0, 0, 0);
    while i < by_them.len() || j < by_us.len() {
        let next = [by_them.get(i), by_us.get(j)];
        let from = next.iter().flatten().map(|h| h.old.start).min();
        let from = from.unwrap_or(old.len());
        out.extend(&old[at..from]);
        // Everything that hangs together, however often the two take turns.
        let (first_i, first_j) = (i, j);
        let takes =
            |hunk: Option<&Hunk>, span: &Range<usize>| hunk.is_some_and(|h| meet(&h.old, span));
        // What was only added stands before what was changed there.
        let theirs_first = match next {
            [Some(a), Some(b)] if a.old.start == b.old.start => {
                a.old.is_empty() || !b.old.is_empty()
            }
            [Some(a), _] => a.old.start == from,
            _ => false,
        };
        let mut span;
        if let [Some(a), Some(b)] = next {
            if a.old.is_empty() && a.old == b.old {
                let (their, mine) = (&t[a.new.clone()], &o[b.new.clone()]);
                // What both added alike stands there once.
                let alike = their.iter().zip(mine).take_while(|(a, b)| a == b);
                out.extend(their.iter().chain(&mine[alike.count()..]));
                (i, j, at) = (i + 1, j + 1, from);
                continue;
            }
        }
        if theirs_first {
            span = by_them[i].old.clone();
            i += 1;
        } else {
            span = by_us[j].old.clone();
            j += 1;
        }
        loop {
            if takes(by_them.get(i), &span) {
                span.end = span.end.max(by_them[i].old.end);
                i += 1;
            } else if takes(by_us.get(j), &span) {
                span.end = span.end.max(by_us[j].old.end);
                j += 1;
            } else {
                break;
            }
        }
        let mine = side(&by_us[first_j..j], &span, &o, &by_us[..first_j]);
        let their = side(&by_them[first_i..i], &span, &t, &by_them[..first_i]);
        match (i > first_i, j > first_j) {
            (true, false) => out.extend(their),
            (false, _) => out.extend(mine),
            (true, true) if mine == their => out.extend(mine),
            (true, true) => {
                both.push(Both {
                    ours: mine.join(glue),
                    theirs: their.join(glue),
                });
                out.extend(match prefer {
                    Prefer::Ours => mine,
                    Prefer::Theirs => their,
                });
            }
        }
        at = span.end;
    }
    out.extend(&old[at..]);
    Merged {
        text: out.join(glue),
        both,
    }
}

/// What one side made of `span` of the old text. `before` are its changes
/// further up, which say how far its text has moved.
fn side<'a>(hunks: &[Hunk], span: &Range<usize>, new: &[&'a str], before: &[Hunk]) -> Vec<&'a str> {
    let moved = |hunk: Option<&Hunk>, at: usize| hunk.map_or(at, |h| h.new.end + (at - h.old.end));
    let start = moved(before.last(), span.start);
    let end = moved(hunks.last().or(before.last()), span.end);
    new[start..end].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "<h2>One</h2><p>Two</p><p>Three</p><ul><li><p>a</p></li></ul><p>Four</p>";

    fn both(theirs: &str, ours: &str) -> Merged {
        merge(BASE, theirs, ours, true, Prefer::Ours)
    }

    #[test]
    fn blocks_are_what_stands_at_the_top() {
        assert_eq!(
            blocks(BASE),
            [
                "<h2>One</h2>",
                "<p>Two</p>",
                "<p>Three</p>",
                "<ul><li><p>a</p></li></ul>",
                "<p>Four</p>"
            ]
        );
        let odd = "Bare <b>text</b><br>on<p>a</p>\n<hr>\n<figure><img src=\"/a\"><figcaption>c</figcaption></figure>end";
        assert_eq!(
            blocks(odd),
            [
                "Bare <b>text</b><br>on",
                "<p>a</p>",
                "<hr>",
                "<figure><img src=\"/a\"><figcaption>c</figcaption></figure>",
                "end"
            ]
        );
        assert!(blocks("").is_empty());
    }

    #[test]
    fn different_paragraphs_go_together() {
        let theirs = BASE.replace("Two", "Two by Ana");
        let ours = BASE.replace("Four", "Four by Bo");
        let made = both(&theirs, &ours);
        assert_eq!(made.text, theirs.replace("Four", "Four by Bo"));
        assert!(made.both.is_empty());
        // Neighbours too.
        let ours = BASE.replace("Three", "Three by Bo");
        let made = both(&theirs, &ours);
        assert_eq!(made.text, theirs.replace("Three", "Three by Bo"));
        assert!(made.both.is_empty());
    }

    #[test]
    fn what_both_added_at_one_place_stays() {
        let theirs = format!("{BASE}<p>Ana</p>");
        let ours = format!("{BASE}<p>Bo</p>");
        let made = both(&theirs, &ours);
        assert_eq!(made.text, format!("{BASE}<p>Ana</p><p>Bo</p>"));
        assert!(made.both.is_empty());
        assert_eq!(both(&theirs, &format!("{theirs}<p>Bo</p>")).text, made.text);
        let made = merge("", "<p>Ana</p>", "<p>Bo</p>", true, Prefer::Ours);
        assert_eq!(made.text, "<p>Ana</p><p>Bo</p>");
    }

    #[test]
    fn adding_beside_a_changed_paragraph_is_no_question() {
        let theirs = BASE.replace("<p>Three</p>", "<p>Three!</p>");
        for (from, to) in [
            ("<p>Three</p>", "<p>new</p><p>Three</p>"),
            ("<p>Three</p>", "<p>Three</p><p>new</p>"),
        ] {
            let ours = BASE.replace(from, to);
            let made = both(&theirs, &ours);
            assert!(made.both.is_empty(), "{:?}", made.both);
            assert_eq!(made.text, ours.replace("Three", "Three!"));
            // And the other way round.
            assert_eq!(both(&ours, &theirs).text, made.text);
        }
    }

    #[test]
    fn the_same_paragraph_is_a_question() {
        let theirs = BASE.replace("Two", "Ana").replace("Four", "Fourth");
        let ours = BASE.replace("Two", "Bo").replace("Three", "Third");
        let asked = vec![Both {
            ours: "<p>Bo</p>".into(),
            theirs: "<p>Ana</p>".into(),
        }];
        let made = both(&theirs, &ours);
        assert_eq!(made.both, asked);
        // The rest of both is there, whoever is chosen.
        assert_eq!(
            made.text,
            BASE.replace("Two", "Bo")
                .replace("Three", "Third")
                .replace("Four", "Fourth")
        );
        let made = merge(BASE, &theirs, &ours, true, Prefer::Theirs);
        assert_eq!(
            made.text,
            BASE.replace("Two", "Ana")
                .replace("Three", "Third")
                .replace("Four", "Fourth")
        );
    }

    #[test]
    fn a_changed_paragraph_that_the_other_took_out_is_a_question() {
        let theirs = BASE.replace("<p>Two</p>", "");
        let ours = BASE.replace("Two", "Bo");
        let made = both(&theirs, &ours);
        assert_eq!(
            made.both,
            [Both {
                ours: "<p>Bo</p>".into(),
                theirs: String::new()
            }]
        );
        assert_eq!(made.text, ours);
    }

    #[test]
    fn lines_of_a_plain_text_work_the_same() {
        let made = merge("a\nb\nc", "a\nb!\nc", "a\nb\nc\nd", false, Prefer::Ours);
        assert_eq!(made.text, "a\nb!\nc\nd");
        assert!(made.both.is_empty());
        let made = merge("a", "b", "c", false, Prefer::Ours);
        assert_eq!((made.text.as_str(), made.both.len()), ("c", 1));
    }

    /// Every way to change four paragraphs on one side meets every way on the
    /// other. Nothing that only one of them wrote may go missing.
    #[test]
    fn nothing_that_one_of_them_wrote_goes_missing() {
        fn ways(who: &str) -> Vec<Vec<String>> {
            // Per paragraph: leave, change, take out, add one before.
            let mut out = vec![Vec::new()];
            for n in 0..4 {
                out = (out.iter())
                    .flat_map(|done: &Vec<String>| {
                        let p = format!("<p>{n}</p>");
                        [
                            vec![p.clone()],
                            vec![format!("<p>{n}{who}</p>")],
                            vec![],
                            vec![format!("<p>+{n}{who}</p>"), p],
                        ]
                        .into_iter()
                        .map(|more| [done.clone(), more].concat())
                        .collect::<Vec<_>>()
                    })
                    .collect();
            }
            out
        }
        let base = "<p>0</p><p>1</p><p>2</p><p>3</p>";
        for theirs in ways("a") {
            for ours in ways("b") {
                let (t, o) = (theirs.concat(), ours.concat());
                let made = merge(base, &t, &o, true, Prefer::Ours);
                let other = merge(base, &t, &o, true, Prefer::Theirs);
                let shown = |own: &str, all: &str| {
                    all.contains(own)
                        || made
                            .both
                            .iter()
                            .any(|b| b.ours.contains(own) || b.theirs.contains(own))
                };
                for own in ours.iter().chain(&theirs) {
                    if base.contains(own.as_str()) {
                        continue;
                    }
                    assert!(shown(own, &made.text), "{own} of\n{t}\n{o}\n{}", made.text);
                    assert!(
                        shown(own, &other.text),
                        "{own} of\n{t}\n{o}\n{}",
                        other.text
                    );
                }
                // What neither of them touched is there once, and what one took
                // out does not come back unless somebody is asked.
                for n in 0..4 {
                    let p = format!("<p>{n}</p>");
                    let (a, b) = (theirs.contains(&p), ours.contains(&p));
                    let found = made.text.matches(&p).count();
                    if a && b {
                        assert_eq!(found, 1, "{p} of\n{t}\n{o}\n{}", made.text);
                    } else if made.both.is_empty() {
                        assert_eq!(found, 0, "{p} of\n{t}\n{o}\n{}", made.text);
                    }
                }
            }
        }
    }

    #[test]
    fn the_text_before_an_edit_comes_from_what_it_replaced() {
        let was = |start, end, text: &str| Was {
            start,
            end,
            text: text.into(),
        };
        assert_eq!(was(1, 1, "b").before("aXYc").as_deref(), Some("abc"));
        assert_eq!(was(0, 0, "").before("abc").as_deref(), Some(""));
        // Two units, one character.
        assert_eq!(was(2, 1, "").before("😀xé").as_deref(), Some("😀é"));
        assert_eq!(was(1, 0, "").before("😀"), None);
        assert_eq!(was(2, 2, "").before("abc"), None);
        assert_eq!(was(0, 9, "").before("abc"), None);
    }
}
