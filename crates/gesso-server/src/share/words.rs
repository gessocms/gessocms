//! What guests read. Kept apart so that it can be translated in one place.

pub(super) const BADGE: &str = "Draft preview";
/// The list of drafts that the link leads to.
pub(super) const DRAFTS: &str = "Drafts to look at";
pub(super) const UNTITLED: &str = "Untitled";
pub(super) const UNTIL: &str = "Until";
pub(super) const COMMENTS: &str = "Comments";
pub(super) const CLOSE: &str = "Close";
pub(super) const FRAME: &str = "The draft";

pub(super) const NAME: &str = "Your name";
pub(super) const COMMENT: &str = "Your comment";
pub(super) const POINT: &str = "Point at a place";
pub(super) const SEND: &str = "Send";
pub(super) const WHO_READS: &str = "The team and everyone with this link can read it.";
/// For the script of the page, as JSON.
pub(super) const SCRIPT: &[(&str, &str)] = &[
    ("guest", "guest"),
    ("former", "Former member"),
    ("reply", "Reply"),
    ("point", POINT),
    (
        "pointing",
        "Choose a text on the page. The arrow keys go from one to the next, Enter takes it and Escape goes back.",
    ),
    (
        "touching",
        "Choose a text on the page. Swipe to see more of it.",
    ),
    ("about", "About: "),
    ("nowhere", "This text is not on the page any more."),
    ("whole", "The whole page"),
    ("cancel", "Cancel"),
    ("resolved", "Resolved"),
    ("none", "No comments on this page yet."),
    ("sent", "Comment sent."),
    ("often", TOO_FAST),
    (
        "failed",
        "That did not work. Check your connection and try again.",
    ),
    ("loading", "Loading…"),
];

pub(super) const ENDED: &str = "This link does not work any more";
pub(super) const ENDED_WHY: &str =
    "It has run out or was withdrawn. Ask the person who sent it to you for a new one.";

pub(super) const LOCKED: &str = "This preview has a password";
pub(super) const LOCKED_WHY: &str = "Ask the person who sent you the link for it.";
pub(super) const PASSWORD: &str = "Password";
pub(super) const OPEN: &str = "Open the preview";
pub(super) const WRONG: &str = "That is not the password.";
pub(super) const TOO_OFTEN: &str = "Too many attempts. Wait a moment and try again.";

pub(super) const ELSEWHERE: &str = "This page is not part of the preview";
pub(super) const ELSEWHERE_WHY: &str = "The link shows one draft only.";
pub(super) const MISSING: &str = "There is no page here";
pub(super) const MISSING_WHY: &str = "It may have moved or been deleted since.";
pub(super) const BACK: &str = "Back to the draft";
pub(super) const FAILED: &str = "The draft cannot be shown right now";
pub(super) const FAILED_WHY: &str = "Try again in a moment.";
pub(super) const BUSY: &str = "Many people are opening this preview";
pub(super) const BUSY_WHY: &str = "Wait a few seconds and try again.";
pub(super) const AGAIN: &str = "Try again";

// In the comments, below the form or instead of the list.
pub(super) const ENDED_HERE: &str = "This link does not work any more. It has run out or was \
    withdrawn. Ask the person who sent it to you for a new one.";
pub(super) const LOCKED_HERE: &str = "Load this page again to enter the password.";
pub(super) const NOT_HERE: &str = "This page has moved or takes no comments. \
    Go back to the start of the preview.";
pub(super) const FAILED_HERE: &str = "That did not work. Try again in a moment.";
pub(super) const TOO_FAST: &str = "That was a lot at once. Wait a few minutes and send it again.";
pub(super) const NAME_LENGTH: &str = "Enter a name of 1 to 60 characters.";
pub(super) const QUOTE_LENGTH: &str = "Point at a shorter text.";
pub(super) const BODY_LENGTH: &str = "Enter a comment of 1 to 2000 characters.";
pub(super) const NO_COMMENTS: &str = "This link does not take comments.";
pub(super) const FULL: &str = "This link has taken as many comments as it can.";
pub(super) const THREAD_GONE: &str = "This conversation has ended. Start a new comment.";
