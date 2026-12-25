//! Every word that visitors of the demo read, and the page they read it on.

pub(super) const PATH: &str = "/demo";
pub(super) const STYLE_PATH: &str = "/demo/style.css";

pub(super) const FULL: &str =
    "The demo is full at the moment. Please come back when it starts over.";
pub(super) const TOO_MANY: &str = "Many people have opened the demo from your network. Please try again in some minutes, or when it starts over.";
pub(super) const FAILED: &str = "That did not work. Please try again.";
pub(super) const TOO_FAST: &str = "Too many people at once. Please try again in a few seconds.";
pub(super) const NO_ROOM: &str = "The demo has taken in all it can this hour. It starts over soon.";
pub(super) const NO_SHARE: &str =
    "You have used all the room the demo has for you this hour. The others need the rest.";
pub(super) const DOOR: &str = "The demo signs you in by itself, so passwords, passkeys, codes and other ways to sign in are switched off here.";
pub(super) const OWNER: &str =
    "Only the owner of a site can do this, and in the demo you are an editor.";
pub(super) const APPS: &str =
    "AI apps and keys are switched off in the demo, so nothing can connect to this address.";
pub(super) const KEYS: &str =
    "API keys are switched off in the demo, so no program can use this site.";
pub(super) const SHARING: &str =
    "Preview links are switched off in the demo, so no draft can be opened from outside.";
pub(super) const STREAM: &str =
    "The demo keeps no connection open. What others do is on the screen after a few seconds.";
pub(super) const MAIL: &str = "The demo sends no mail.";
pub(super) const AI: &str = "The demo contacts nobody, so there is no AI here.";
pub(super) const IMPORT: &str = "The demo contacts nobody. Choose a file: its texts come in, and the pictures that are inside it. Feeds and pictures on other sites are left out.";
/// Somebody whose account went with the site, or who was away while others came.
pub(super) const OVER: &str =
    "The demo starts over every hour, and everything in it is gone then. Open it again to go on.";
pub(super) const UNDECIDED: &str = "This is switched off in the demo.";
pub(super) const AWAY: &str = "The demo is being set up again. Please try again in a minute.";

/// Minutes in words, never "in 0 minutes".
pub(super) fn minutes(ms: i64) -> String {
    match ms / 60_000 + i64::from(ms % 60_000 > 0) {
        ..=1 => "in a minute".into(),
        n => format!("in {n} minutes"),
    }
}

/// What the page says besides its fixed text.
pub(super) enum Case {
    Welcome,
    /// This browser has an account already.
    Inside,
    /// Sent here from a page of the site or the editor without one.
    Sent,
    Refused(&'static str),
    /// An address that does not work in the demo.
    Off(&'static str),
    /// There is no site to open.
    Away,
}

pub(super) fn page(case: &Case, ms_left: i64) -> String {
    let when = minutes(ms_left);
    let note = match case {
        Case::Welcome | Case::Inside => String::new(),
        Case::Sent => "<p class=\"note\" role=\"status\">This is a demo that starts over every hour. Open it here to go on. What was made before the last start is gone.</p>".into(),
        Case::Refused(why) | Case::Off(why) => {
            format!("<p class=\"note\" role=\"alert\">{why}</p>")
        }
        Case::Away => format!("<p class=\"note\" role=\"alert\">{AWAY}</p>"),
    };
    let (label, action) = match case {
        Case::Inside | Case::Off(_) => ("Back to the editor", "/editor/"),
        Case::Away => ("Try again", PATH),
        _ => ("Open the editor", PATH),
    };
    let method = match case {
        Case::Inside | Case::Off(_) | Case::Away => "get",
        _ => "post",
    };
    let time = match case {
        Case::Away => String::new(),
        _ => format!("<p class=\"time\">No account needed. This demo starts over {when}, and everything in it is deleted then.</p>"),
    };
    // The icon comes from the program of the site.
    let icon = match case {
        Case::Away => "",
        _ => "<img src=\"/editor/icon.svg\" alt=\"\" width=\"40\" height=\"40\">",
    };
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Gesso demo</title>
<link rel="icon" href="/editor/icon.svg">
<link rel="stylesheet" href="{STYLE_PATH}">
</head>
<body>
<main>
{icon}
<h1>Try Gesso</h1>
<p class="lead">A real site you can change: write a post, move things around, publish, and look at the result.</p>
{note}
<form method="{method}" action="{action}"><button>{label}</button></form>
{time}
<h2>Good to know</h2>
<ul>
<li>Everybody here works on the same site. Do not write anything private.</li>
<li>The pages are made by visitors, not by the Gesso project. Never enter a password or a card number on them.</li>
<li>This server contacts nobody: no mail, no imports from other sites, no AI.</li>
<li>Nobody gets in from outside: AI apps, links to a preview, passwords and passkeys are switched off.</li>
<li>Pictures, fonts and scripts from other sites are not loaded. Embedded videos, maps and calendars are: they come from YouTube, Vimeo, Google and Calendly.</li>
<li>Pictures can be up to 5 MB and 12 megapixels, such as a photo from a phone. Other files can be up to 2 MB.</li>
<li>People, backups and some settings belong to the owner of a site. Here you are an editor and cannot change them.</li>
</ul>
</main>
</body>
</html>
"#
    )
}

pub(super) const STYLE: &str = r#":root{color-scheme:light dark;--ink:#18181b;--muted:#62626b;--bg:#fafafa;--surface:#fff;--line:#e4e4e7;--accent:#aa361b;--on-accent:#fff}
@media (prefers-color-scheme:dark){:root{--ink:#f4f4f5;--muted:#a9a9b2;--bg:#18181b;--surface:#27272a;--line:#3f3f46;--accent:#ff7a5c;--on-accent:#18181b}}
*{box-sizing:border-box}
body{margin:0;min-height:100vh;display:grid;place-items:center;padding:24px;background:var(--bg);color:var(--ink);font:400 1rem/1.5 "Helvetica Neue",Arial,sans-serif}
main{width:100%;max-width:34rem;padding:32px;background:var(--surface);border:1px solid var(--line);border-radius:12px}
h1{margin:16px 0 8px;font-size:2rem;line-height:1.25;letter-spacing:-.035em}
h2{margin:32px 0 8px;font-size:1rem}
p{margin:0 0 16px}
.lead{font-size:1.125rem}
.time,li{color:var(--muted);font-size:.875rem}
.time{margin:12px 0 0}
.note{padding:12px 16px;border:1px solid var(--line);border-left:3px solid var(--accent);border-radius:6px}
ul{margin:0;padding-left:20px}
li{margin:6px 0}
button{width:100%;min-height:48px;padding:12px 24px;border:0;border-radius:8px;background:var(--accent);color:var(--on-accent);font:inherit;font-weight:500;cursor:pointer}
button:hover{opacity:.92}
button:focus-visible{outline:3px solid var(--ink);outline-offset:2px}
@media (max-width:30rem){body{padding:0;place-items:stretch}main{border:0;border-radius:0;padding:24px}}
"#;
