//! Why something was refused, and how long an answer may be.

use super::outline::seen;
use gesso_db::DbError;

/// Most characters and bytes of the text of an answer. Apps cut longer ones,
/// or refuse them.
pub(crate) const MAX_CHARS: usize = 40_000;
pub(crate) const MAX_BYTES: usize = 48_000;
/// Added when an answer was cut at the size limit.
pub(crate) const CUT: &str = "\n[Cut here: the answer was too long. Ask for a smaller part.]";
const NOTHING: &str = "Nothing was changed.";

/// Why a call was refused, as a word that never changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Code {
    RefNotFound,
    ChangedSince,
    TextNotFound,
    UnknownKind,
    ValueRefused,
    UnknownField,
    WouldLose,
    NeedsDesign,
    NeedsPerson,
    NotPublic,
    SlowDown,
    ReadOnly,
}

impl Code {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Code::RefNotFound => "ref_not_found",
            Code::ChangedSince => "changed_since",
            Code::TextNotFound => "text_not_found",
            Code::UnknownKind => "unknown_kind",
            Code::ValueRefused => "value_refused",
            Code::UnknownField => "unknown_field",
            Code::WouldLose => "would_lose",
            Code::NeedsDesign => "needs_design",
            Code::NeedsPerson => "needs_person",
            Code::NotPublic => "not_public",
            Code::SlowDown => "slow_down",
            Code::ReadOnly => "read_only",
        }
    }
}

impl Code {
    /// What to do when a refusal says neither what is allowed nor what is next.
    fn next(self) -> &'static str {
        match self {
            Code::RefNotFound | Code::ChangedSince | Code::TextNotFound => {
                "Read it again, and use what is there now."
            }
            Code::UnknownKind | Code::UnknownField => "Send the call again without it.",
            Code::ValueRefused | Code::WouldLose => "Correct this and send the call again.",
            Code::NeedsDesign | Code::NeedsPerson | Code::NotPublic => {
                "Tell the person, who can do it in the editor."
            }
            Code::SlowDown => "Wait a minute, then go on.",
            Code::ReadOnly => "Send it again when the site is open.",
        }
    }
}

/// A refused call. The app reads: what is wrong, what is allowed, what to do
/// next, and that nothing was changed. So a tool that returns one must not
/// have written anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub code: Code,
    what: String,
    allowed: String,
    next: String,
}

impl Refusal {
    pub(crate) fn new(code: Code, what: impl Into<String>) -> Self {
        Self {
            code,
            what: what.into(),
            allowed: String::new(),
            next: String::new(),
        }
    }

    pub(crate) fn allowed(mut self, allowed: impl Into<String>) -> Self {
        self.allowed = allowed.into();
        self
    }

    pub(crate) fn next(mut self, next: impl Into<String>) -> Self {
        self.next = next.into();
        self
    }

    /// The same, with where it was in front.
    #[must_use]
    pub(crate) fn before(mut self, place: &str) -> Self {
        self.what.insert_str(0, place);
        self
    }

    /// For somebody who reads it in the editor: what is wrong and what is
    /// allowed, without what only an app can do about it.
    pub(crate) fn plain(&self) -> String {
        let mut text = self.what.clone();
        if !self.allowed.is_empty() {
            text = format!("{text} {}", self.allowed);
        }
        cut(&mut text, 600, 1_200);
        text
    }

    /// Within the same size as every answer, whatever a tool put into it.
    pub(crate) fn text(&self) -> String {
        let mut text = format!("{}: {}", self.code.as_str(), self.what);
        for part in [&self.allowed, &self.next] {
            if !part.is_empty() {
                text.push(' ');
                text.push_str(part);
            }
        }
        if self.allowed.is_empty() && self.next.is_empty() {
            text.push(' ');
            text.push_str(self.code.next());
        }
        // It may quote what was sent.
        let mut text = seen(text);
        let end = NOTHING.len() + 1;
        cut(&mut text, MAX_CHARS - end, MAX_BYTES - end);
        text.push(' ');
        text.push_str(NOTHING);
        text
    }
}

/// How a call can fail.
#[derive(Debug)]
pub(crate) enum Problem {
    /// The app can do something about it.
    Refused(Refusal),
    /// It cannot. The reason goes to the log of the server.
    Broken(DbError),
}

impl Problem {
    /// See [`Refusal::before`].
    #[must_use]
    pub(crate) fn before(self, place: &str) -> Self {
        match self {
            Self::Refused(refusal) => Self::Refused(refusal.before(place)),
            broken => broken,
        }
    }
}

impl From<Refusal> for Problem {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<DbError> for Problem {
    fn from(error: DbError) -> Self {
        Self::Broken(error)
    }
}

impl From<sqlx::Error> for Problem {
    fn from(error: sqlx::Error) -> Self {
        Self::Broken(error.into())
    }
}

/// A tool that forgets to page must not cost the app its whole context.
pub(crate) fn cut(text: &mut String, chars: usize, bytes: usize) {
    if text.len() <= bytes && text.chars().count() <= chars {
        return;
    }
    let room = bytes - CUT.len();
    let most = chars - CUT.chars().count();
    let end = text
        .char_indices()
        .take(most + 1)
        .map(|(at, _)| at)
        .take_while(|at| *at <= room)
        .last()
        .unwrap_or(0);
    let end = text[..end].rfind('\n').unwrap_or(end);
    text.truncate(end);
    text.push_str(CUT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_answer_is_cut_at_a_line_and_says_so() {
        let mut short = "a line\n".repeat(10);
        cut(&mut short, MAX_CHARS, MAX_BYTES);
        assert_eq!(short, "a line\n".repeat(10));
        for line in ["a line\n", "zwölf Äpfel\n", "日本語\n"] {
            let mut long = line.repeat(20_000);
            cut(&mut long, MAX_CHARS, MAX_BYTES);
            assert!(long.len() <= MAX_BYTES && long.chars().count() <= MAX_CHARS);
            assert!(long.len() > MAX_BYTES / 2, "{line}");
            let kept = long.strip_suffix(CUT).expect("it says so");
            assert!(kept.ends_with(line.trim_end()));
        }
    }

    #[test]
    fn a_refusal_says_what_is_allowed_and_that_nothing_changed() {
        let refusal = Refusal::new(Code::UnknownField, "There is no x.")
            .allowed("Use y.")
            .next("Try again.");
        assert_eq!(
            refusal.text(),
            "unknown_field: There is no x. Use y. Try again. Nothing was changed."
        );
        for code in [
            Code::RefNotFound,
            Code::ChangedSince,
            Code::TextNotFound,
            Code::UnknownKind,
            Code::ValueRefused,
            Code::UnknownField,
            Code::WouldLose,
            Code::NeedsDesign,
            Code::NeedsPerson,
            Code::NotPublic,
            Code::SlowDown,
        ] {
            let bare = Refusal::new(code, "That is wrong.").text();
            let (name, next) = bare.split_once(": That is wrong. ").unwrap();
            assert_eq!(name, code.as_str());
            assert!(next.len() > NOTHING.len() + 10, "{bare}");
        }
        for part in ["a line\n", "日本語\n"] {
            let long = part.repeat(20_000);
            let text = Refusal::new(Code::WouldLose, long.clone())
                .allowed(long.clone())
                .next(long)
                .text();
            assert!(text.len() <= MAX_BYTES && text.chars().count() <= MAX_CHARS);
            assert!(text.starts_with("would_lose: ") && text.ends_with("Nothing was changed."));
        }
    }
}
