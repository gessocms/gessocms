//! Events as a message for a chat room. Slack and Discord take a POST of their
//! own shape; what is said is the same for both.
//!
//! Titles, notes and answers were written by people, also by visitors. Marks
//! that would call somebody or hide a link are taken out of them.

use super::Event;
use gesso_core::content::address::url_path;
use gesso_core::content::Target;
use gesso_core::names;
use gesso_core::zone::Zone;
use gesso_db::webhooks::Format;
use gesso_db::{drafts, sites, targets, DbError};
use serde_json::{json, Value};
use sqlx::SqliteConnection;

/// Discord refuses a longer one, and nobody reads it in Slack either.
const MAX_CHARS: usize = 1900;
/// Most of one title, note or answer.
const MAX_PART: usize = 600;

/// The body for `format`, or `None` where the event goes out as it is.
pub(super) async fn body(
    conn: &mut SqliteConnection,
    format: Format,
    event: &Event,
    name: &str,
) -> Result<Option<String>, DbError> {
    if format == Format::Gesso {
        return Ok(None);
    }
    let about = About::of(conn, event).await?;
    let mut text = say(name, &about, &|written| quote(format, written));
    if let Some(url) = &about.url {
        text.push('\n');
        text.push_str(url);
    }
    let text = cut(&text, MAX_CHARS);
    let body = match format {
        Format::Slack => json!({ "text": text }),
        _ => json!({ "content": text, "allowed_mentions": { "parse": [] } }),
    };
    Ok(Some(body.to_string()))
}

/// What the sentence needs to know.
#[derive(Default)]
struct About {
    title: String,
    /// The name of its collection.
    collection: Option<String>,
    /// Where visitors find it.
    url: Option<String>,
    /// The clock of the site.
    zone: Zone,
    data: Value,
}

impl About {
    async fn of(conn: &mut SqliteConnection, event: &Event) -> Result<Self, DbError> {
        let data = event.data();
        let text = |key: &str| data[key].as_str().map(str::to_owned);
        let page = text("pageId").or_else(|| text("id").filter(|_| data["kind"] == "page"));
        let item = text("itemId").or_else(|| text("id").filter(|_| data["kind"] == "item"));
        let target = page.map(Target::page).or_else(|| item.map(Target::item));
        let mut about = Self {
            title: text("title").or_else(|| text("slug")).unwrap_or_default(),
            ..Self::default()
        };
        if let Some(target) = &target {
            if let Some(info) = targets::info_in(conn, target).await? {
                about.title = info.title;
                about.zone = sites::zone_in(conn, &info.site_id).await?;
                if let Some(id) = &info.collection_id {
                    about.collection =
                        sqlx::query_scalar("SELECT name FROM collections WHERE id = ?")
                            .bind(id)
                            .fetch_optional(&mut *conn)
                            .await?;
                }
                if matches!(event.name(), "page.published" | "item.published") {
                    about.url = address(conn, &info.site_id, target).await?;
                }
            }
        }
        about.data = data;
        Ok(about)
    }
}

/// The public address, if the site has one.
async fn address(
    conn: &mut SqliteConnection,
    site: &str,
    target: &Target,
) -> Result<Option<String>, DbError> {
    let site = sites::get_in(conn, site).await?;
    let base = site.map(|site| crate::publish::public_url(&site, None, None));
    let Some(base) = base.filter(|base| !base.is_empty()) else {
        return Ok(None);
    };
    let path = drafts::path_of(conn, target).await?;
    Ok(path.map(|path| format!("{base}{}", url_path(&path))))
}

/// The words of every event. `safe` makes something that a person wrote fit to
/// stand between them.
fn say(name: &str, about: &About, safe: &dyn Fn(&str) -> String) -> String {
    let title = match about.title.trim() {
        "" => "Untitled".to_owned(),
        title => safe(title),
    };
    let text = |key: &str| {
        let text = about.data[key].as_str().map(str::trim);
        text.filter(|text| !text.is_empty()).map(safe)
    };
    let who = || {
        let name = text("by").unwrap_or_else(|| "A team member".to_owned());
        match about.data["guest"] == true {
            true => format!("{name} (guest)"),
            false => name,
        }
    };
    // A note or a comment goes on a line of its own.
    let with = |line: String, more: Option<String>| match more {
        Some(more) => format!("{line}\n{more}"),
        None => line,
    };
    let when = || {
        let at = about.data["publishAt"].as_str();
        at.map(|at| crate::notify::readable(at, &about.zone))
            .unwrap_or_default()
    };
    match name {
        "page.published" | "item.published" => format!("“{title}” is live."),
        "page.unpublished" | "item.unpublished" => format!("“{title}” was taken off the site."),
        "page.trashed" | "item.trashed" => format!("“{title}” was moved to the trash."),
        "page.restored" | "item.restored" => format!("“{title}” came back from the trash."),
        "page.deleted" | "item.deleted" => format!("“{title}” was deleted."),
        "item.created" => match &about.collection {
            Some(collection) => format!("“{title}” was added to {}.", safe(collection)),
            None => format!("“{title}” was added."),
        },
        "item.updated" => format!("“{title}” was changed."),
        "content.updated" if about.title.is_empty() => "Content was changed.".to_owned(),
        "content.updated" => format!("“{title}” was changed."),
        "appearance.updated" => "The design of the site was changed.".to_owned(),
        "form.submitted" => {
            let fields = about.data["fields"].as_array().into_iter().flatten();
            let answers = fields.filter_map(|field| {
                let value = match &field["value"] {
                    Value::Null => return None,
                    Value::Bool(yes) => if *yes { "Yes" } else { "No" }.to_owned(),
                    Value::String(text) if text.trim().is_empty() => return None,
                    Value::String(text) => safe(text.trim()),
                    other => safe(&other.to_string()),
                };
                Some(format!("{}: {value}", safe(field["label"].as_str()?)))
            });
            let answers: Vec<String> = answers.collect();
            let answers = (!answers.is_empty()).then(|| answers.join("\n"));
            with(format!("New response to “{title}”."), answers)
        }
        "review.submitted" => with(
            format!("{} asks for a review of “{title}”.", who()),
            text("note"),
        ),
        "review.approved" => with(format!("{} approved “{title}”.", who()), text("note")),
        "review.changes_requested" => with(
            format!("{} asks for changes to “{title}”.", who()),
            text("note"),
        ),
        "review.declined" => with(format!("{} declined “{title}”.", who()), text("note")),
        "review.withdrawn" => format!("{} withdrew the review of “{title}”.", who()),
        "comment.created" => with(format!("{} commented on “{title}”.", who()), text("body")),
        "comment.resolved" => format!("{} resolved a comment on “{title}”.", who()),
        "comment.reopened" => format!("{} reopened a comment on “{title}”.", who()),
        "schedule.created" => format!("“{title}” is set to go live on {}.", when()),
        "schedule.cancelled" => {
            format!("“{title}” does not go live by itself any more.")
        }
        "schedule.stale" | "schedule.failed" => with(
            format!("“{title}” did not go live as planned."),
            text("reason"),
        ),
        "webhook.test" => "Gesso can write here.".to_owned(),
        other => format!("{other}: “{title}”."),
    }
}

/// Text of a person, without a meaning of its own in the chat.
fn quote(format: Format, text: &str) -> String {
    // Nor may it turn the words around it, or pass for one of them.
    let text = cut(&names::plain(text), MAX_PART);
    match format {
        // The three characters that Slack asks to write like this. With them
        // gone there is no `<!channel>`, `<@U1>` or `<https://…|text>`.
        Format::Slack => text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;"),
        // Mentions are switched off for the whole message as well.
        _ => {
            let mut out = String::with_capacity(text.len());
            for c in text.chars() {
                if matches!(
                    c,
                    '\\' | '*' | '_' | '~' | '`' | '|' | '>' | '<' | '[' | ']' | '#' | '@'
                ) {
                    out.push('\\');
                }
                out.push(c);
            }
            out
        }
    }
}

fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", text[..end].trim_end()),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::EVENTS;
    use super::*;

    fn about(title: &str, data: Value) -> About {
        About {
            title: title.to_owned(),
            data,
            ..About::default()
        }
    }

    #[test]
    fn every_event_has_a_sentence() {
        let data = json!({ "by": "Ann", "note": "Please look", "body": "Nice",
            "publishAt": "2026-12-30T09:00:00Z", "reason": "the draft changed" });
        let about = about("About", data);
        for name in EVENTS.iter().chain(&["webhook.test"]) {
            let text = say(name, &about, &|text| text.to_owned());
            assert!(!text.contains(name) && text.contains('.'), "{name}: {text}");
            assert!(!text.contains("on ."), "{name}: {text}");
        }
    }

    #[test]
    fn answers_are_listed_with_their_labels() {
        let fields = json!([
            { "key": "name", "label": "Your name", "value": "Ann <!channel>" },
            { "key": "news", "label": "Newsletter", "value": true },
            { "key": "phone", "label": "Phone", "value": "" },
        ]);
        let about = about("Contact", json!({ "fields": fields }));
        let text = say("form.submitted", &about, &|text| quote(Format::Slack, text));
        assert_eq!(
            text,
            "New response to “Contact”.\nYour name: Ann &lt;!channel&gt;\nNewsletter: Yes"
        );
    }

    #[test]
    fn what_people_write_calls_nobody_and_hides_nothing() {
        let text = "@everyone <@1> [bank](https://evil.test) **now**";
        let made = quote(Format::Discord, text);
        assert_eq!(
            made,
            "\\@everyone \\<\\@1\\> \\[bank\\](https://evil.test) \\*\\*now\\*\\*"
        );
        assert_eq!(quote(Format::Slack, "a & <b|c>"), "a &amp; &lt;b|c&gt;");
        assert_eq!(cut("ééé", 2), "éé…");
        for format in [Format::Slack, Format::Discord] {
            assert_eq!(quote(format, "\u{202E}nnA\u{2066}"), "nnA");
        }
    }
}
