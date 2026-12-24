//! Telling people about editorial events: always in the editor, and by mail
//! when the site has a mail server and the person wants it.

use crate::http::AppState;
use crate::mail::Cause;
use crate::subject::Facts;
use gesso_core::content::Target;
use gesso_core::roles::{Permission, Role};
use gesso_db::DbError;
use serde_json::json;
use sqlx::SqliteConnection;

/// What a person can switch off for mail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Topic {
    Mentions,
    Comments,
    Reviews,
    Schedules,
    Forms,
}

impl Topic {
    /// Column of `notification_preferences`, with what applies before a person
    /// changed anything.
    fn wanted(self) -> &'static str {
        match self {
            Self::Mentions => "COALESCE(p.mentions, 1)",
            Self::Comments => "COALESCE(p.comments, 1)",
            Self::Reviews => "COALESCE(p.reviews, 1)",
            Self::Schedules => "COALESCE(p.schedules, 1)",
            Self::Forms => "COALESCE(p.forms, 0)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Comment,
    Reply,
    Mention,
    Resolved,
    Reopened,
    ReviewSubmitted,
    ReviewApproved,
    ChangesRequested,
    ReviewWithdrawn,
    RequestSubmitted,
    RequestApproved,
    RequestDeclined,
    RequestStale,
    SchedulePublished,
    ScheduleCancelled,
    ScheduleStale,
    ScheduleFailed,
}

impl Kind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Comment => "comment",
            Self::Reply => "reply",
            Self::Mention => "mention",
            Self::Resolved => "resolved",
            Self::Reopened => "reopened",
            Self::ReviewSubmitted => "review_submitted",
            Self::ReviewApproved => "review_approved",
            Self::ChangesRequested => "changes_requested",
            Self::ReviewWithdrawn => "review_withdrawn",
            Self::RequestSubmitted => "request_submitted",
            Self::RequestApproved => "request_approved",
            Self::RequestDeclined => "request_declined",
            Self::RequestStale => "request_stale",
            Self::SchedulePublished => "schedule_published",
            Self::ScheduleCancelled => "schedule_cancelled",
            Self::ScheduleStale => "schedule_stale",
            Self::ScheduleFailed => "schedule_failed",
        }
    }

    fn topic(self) -> Topic {
        match self {
            Self::Mention => Topic::Mentions,
            Self::Comment | Self::Reply | Self::Resolved | Self::Reopened => Topic::Comments,
            Self::ReviewSubmitted
            | Self::ReviewApproved
            | Self::ChangesRequested
            | Self::ReviewWithdrawn
            | Self::RequestSubmitted
            | Self::RequestApproved
            | Self::RequestDeclined
            | Self::RequestStale => Topic::Reviews,
            Self::SchedulePublished
            | Self::ScheduleCancelled
            | Self::ScheduleStale
            | Self::ScheduleFailed => Topic::Schedules,
        }
    }

    /// One line that says who did what. Also the mail subject.
    fn line(self, who: &str, title: &str) -> String {
        match self {
            Self::Comment => format!("{who} commented on \"{title}\""),
            Self::Reply => format!("{who} replied to a comment on \"{title}\""),
            Self::Mention => format!("{who} mentioned you on \"{title}\""),
            Self::Resolved => format!("{who} resolved a comment on \"{title}\""),
            Self::Reopened => format!("{who} reopened a comment on \"{title}\""),
            Self::ReviewSubmitted => format!("{who} asked for a review of \"{title}\""),
            Self::ReviewApproved => format!("{who} approved \"{title}\""),
            Self::ChangesRequested => format!("{who} asked for changes to \"{title}\""),
            Self::ReviewWithdrawn => format!("{who} withdrew the review of \"{title}\""),
            Self::RequestSubmitted => format!("{who} asks for approval: {title}"),
            Self::RequestApproved => format!("{who} approved your request: {title}"),
            Self::RequestDeclined => format!("{who} declined your request: {title}"),
            Self::RequestStale => format!("Your request is out of date: {title}"),
            Self::SchedulePublished => format!("\"{title}\" was published as scheduled"),
            Self::ScheduleCancelled => {
                format!("{who} cancelled the scheduled publishing of \"{title}\"")
            }
            Self::ScheduleStale => format!("\"{title}\" was not published as scheduled"),
            Self::ScheduleFailed => format!("Scheduled publishing of \"{title}\" failed"),
        }
    }
}

/// What a notification is about.
#[derive(Debug, Clone, Copy)]
pub(crate) enum About<'a> {
    /// A page or an item, or one comment thread on it.
    Draft {
        target: &'a Target,
        thread: Option<&'a str>,
    },
    Request(&'a str),
}

pub(crate) struct Notice<'a> {
    pub kind: Kind,
    pub site: &'a str,
    /// Title of the page, item or request.
    pub title: &'a str,
    pub about: About<'a>,
    /// Who caused it. That person is never told.
    pub actor: Option<&'a str>,
    /// A short fact stored with the notification: a time, or a reason. For a
    /// comment without an actor, the name a guest gave.
    pub detail: &'a str,
    /// What somebody wrote. Mailed, and never stored twice.
    pub quote: &'a str,
}

impl<'a> Notice<'a> {
    fn guest(&self) -> Option<&'a str> {
        let wrote = matches!(self.kind, Kind::Comment | Kind::Reply);
        (wrote && self.actor.is_none() && !self.detail.is_empty()).then_some(self.detail)
    }
}

pub(crate) enum To<'a> {
    /// Everyone who holds this permission, except the listed people.
    Holding(Permission, &'a [String]),
    People(&'a [String]),
}

/// Record the notification and queue its mail, in the caller's transaction.
pub(crate) async fn send(
    conn: &mut SqliteConnection,
    state: &AppState,
    notice: &Notice<'_>,
    to: To<'_>,
) -> Result<(), DbError> {
    let (roles, people, skip) = match to {
        To::Holding(permission, skip) => (json!(Role::with(permission)), json!([]), json!(skip)),
        To::People(ids) => (json!([]), json!(ids), json!([])),
    };
    let recipients: Vec<String> = sqlx::query_scalar(
        "SELECT id FROM users
         WHERE (role IN (SELECT value FROM json_each(?)) OR id IN (SELECT value FROM json_each(?)))
           AND id NOT IN (SELECT value FROM json_each(?)) AND id IS NOT ?
         ORDER BY id",
    )
    .bind(roles.to_string())
    .bind(people.to_string())
    .bind(skip.to_string())
    .bind(notice.actor)
    .fetch_all(&mut *conn)
    .await?;
    if recipients.is_empty() {
        return Ok(());
    }
    let recipients = json!(recipients).to_string();
    let (target, thread, request) = match notice.about {
        About::Draft { target, thread } => (Some(target), thread, None),
        About::Request(id) => (None, None, Some(id)),
    };
    sqlx::query(
        "INSERT INTO editorial_notifications
            (recipient_id, actor_id, kind, target_kind, target_id, thread_id, review_id, detail)
         SELECT value, ?, ?, ?, ?, ?, ?, ? FROM json_each(?)",
    )
    .bind(notice.actor)
    .bind(notice.kind.as_str())
    .bind(target.map(|t| t.kind.as_str()))
    .bind(target.map(|t| &t.id))
    .bind(thread)
    .bind(request)
    .bind(notice.detail)
    .bind(&recipients)
    .execute(&mut *conn)
    .await?;
    mail(conn, state, notice, &recipients, "").await?;
    Ok(())
}

/// Mails about what guests of one link write go out this often at most.
const GUEST_MAIL_EVERY_MS: i64 = 3_600_000;
const GUEST_MAIL_NOTE: &str = "\nNews about this link are mailed once an hour at most. \
    The editor shows every comment.\n";

/// Like [`send`], for something that a guest wrote through a link. Each person
/// has one notice for the link and the draft until it is read, which counts:
/// whoever has the link must not bury the other news or fill mailboxes.
pub(crate) async fn send_from_guest(
    conn: &mut SqliteConnection,
    state: &AppState,
    notice: &Notice<'_>,
    link: &str,
) -> Result<(), DbError> {
    let About::Draft { target, thread } = notice.about else {
        return Ok(());
    };
    let team: Vec<String> =
        sqlx::query_scalar("SELECT id FROM users WHERE role IN (SELECT value FROM json_each(?))")
            .bind(json!(Role::with(Permission::Comment)).to_string())
            .fetch_all(&mut *conn)
            .await?;
    let team = json!(team).to_string();
    sqlx::query(
        "UPDATE editorial_notifications
         SET count = count + 1, kind = ?, thread_id = ?, detail = ?,
             created_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
         WHERE link_id = ? AND target_id = ? AND read_at IS NULL
           AND recipient_id IN (SELECT value FROM json_each(?))",
    )
    .bind(notice.kind.as_str())
    .bind(thread)
    .bind(notice.detail)
    .bind(link)
    .bind(&target.id)
    .bind(&team)
    .execute(&mut *conn)
    .await?;
    sqlx::query(
        "INSERT INTO editorial_notifications
            (recipient_id, kind, target_kind, target_id, thread_id, detail, link_id)
         SELECT value, ?1, ?2, ?3, ?4, ?5, ?6 FROM json_each(?7)
         WHERE NOT EXISTS (SELECT 1 FROM editorial_notifications n
                           WHERE n.link_id = ?6 AND n.target_id = ?3 AND n.read_at IS NULL
                             AND n.recipient_id = value)",
    )
    .bind(notice.kind.as_str())
    .bind(target.kind.as_str())
    .bind(&target.id)
    .bind(thread)
    .bind(notice.detail)
    .bind(link)
    .bind(&team)
    .execute(&mut *conn)
    .await?;

    let now = gesso_db::now_ms();
    let due: Vec<String> = sqlx::query_scalar(
        "SELECT value FROM json_each(?)
         WHERE NOT EXISTS (SELECT 1 FROM editorial_notifications n
                           WHERE n.link_id = ? AND n.recipient_id = value AND n.mailed_at > ?)",
    )
    .bind(&team)
    .bind(link)
    .bind(now - GUEST_MAIL_EVERY_MS)
    .fetch_all(&mut *conn)
    .await?;
    let due = json!(due).to_string();
    if mail(conn, state, notice, &due, GUEST_MAIL_NOTE).await? {
        sqlx::query(
            "UPDATE editorial_notifications SET mailed_at = ?
             WHERE link_id = ? AND target_id = ? AND read_at IS NULL
               AND recipient_id IN (SELECT value FROM json_each(?))",
        )
        .bind(now)
        .bind(link)
        .bind(&target.id)
        .bind(&due)
        .execute(conn)
        .await?;
    }
    Ok(())
}

/// Queue the mail about `notice` to those of `recipients`, a JSON list of ids,
/// who want it. Says whether anybody does. `after` goes below the text.
async fn mail(
    conn: &mut SqliteConnection,
    state: &AppState,
    notice: &Notice<'_>,
    recipients: &str,
    after: &str,
) -> Result<bool, DbError> {
    let topic = notice.kind.topic();
    let addresses = wanting_mail(conn, notice.site, topic, recipients).await?;
    if addresses.is_empty() {
        return Ok(false);
    }
    let guest = notice.guest();
    let who = match notice.actor {
        Some(actor) => name_of(conn, actor).await?,
        None => guest.map(|name| format!("{name} (guest)")),
    };
    let subject = notice
        .kind
        .line(who.as_deref().unwrap_or("A team member"), notice.title);
    let link = match notice.about {
        About::Draft { target, thread } => {
            let what = match thread {
                Some(thread) => format!("comment={thread}"),
                None => "review=1".to_owned(),
            };
            format!("?{}={}&{what}", target.kind.as_str(), target.id)
        }
        About::Request(id) => format!("?request={id}"),
    };
    let mut body = format!("{subject}.\n");
    if !notice.detail.is_empty() && guest.is_none() {
        body.push_str(&format!("\n{}\n", notice.detail));
    }
    if !notice.quote.trim().is_empty() {
        body.push('\n');
        for line in notice.quote.trim().lines() {
            body.push_str(&format!("> {line}\n"));
        }
    }
    body.push_str(after);
    let cause = match guest {
        Some(_) => Cause::Outside,
        None => Cause::Team,
    };
    let mail = (subject.as_str(), body.as_str(), link.as_str());
    queue(conn, state, notice.site, &addresses, mail, cause).await?;
    Ok(true)
}

/// Mail the owners who asked to hear about form responses. The answers stay
/// out of it: they are read in the editor.
pub(crate) async fn form_response(
    conn: &mut SqliteConnection,
    state: &AppState,
    site: &str,
    title: &str,
) -> Result<(), DbError> {
    let owners: Vec<String> =
        sqlx::query_scalar("SELECT id FROM users WHERE role IN (SELECT value FROM json_each(?))")
            .bind(json!(Role::with(Permission::ManageSettings)).to_string())
            .fetch_all(&mut *conn)
            .await?;
    let owners = json!(owners).to_string();
    let addresses = wanting_mail(conn, site, Topic::Forms, &owners).await?;
    let subject = format!("New response to \"{title}\"");
    let body = format!("{subject}.\n");
    let mail = (subject.as_str(), body.as_str(), "?panel=forms");
    queue(conn, state, site, &addresses, mail, Cause::Outside).await
}

async fn wanting_mail(
    conn: &mut SqliteConnection,
    site: &str,
    topic: Topic,
    people: &str,
) -> Result<Vec<String>, DbError> {
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT u.email FROM users u LEFT JOIN notification_preferences p ON p.user_id = u.id
         WHERE u.id IN (SELECT value FROM json_each(?)) AND u.email IS NOT NULL
           AND {} = 1
           AND EXISTS (SELECT 1 FROM site_mail WHERE site_id = ? AND enabled = 1)
         ORDER BY u.id",
        topic.wanted()
    )))
    .bind(people)
    .bind(site)
    .fetch_all(conn)
    .await?)
}

async fn queue(
    conn: &mut SqliteConnection,
    state: &AppState,
    site: &str,
    addresses: &[String],
    (subject, body, link): (&str, &str, &str),
    cause: Cause,
) -> Result<(), DbError> {
    let body = format!(
        "{body}\nOpen it in the editor:\n{}/editor/{link}\n\n\
         You choose what is mailed to you in the editor, under Account.\n",
        state.origin
    );
    for address in addresses {
        crate::mail::queue_in(conn, site, address, subject, &body, cause).await?;
    }
    Ok(())
}

pub(crate) async fn name_of(
    conn: &mut SqliteConnection,
    user: &str,
) -> Result<Option<String>, DbError> {
    Ok(
        sqlx::query_scalar("SELECT COALESCE(display_name, name) FROM users WHERE id = ?")
            .bind(user)
            .fetch_optional(conn)
            .await?,
    )
}

/// Tell the person who scheduled a page or an item that somebody called it off. Nothing
/// is sent when they did it themselves.
pub(crate) async fn schedule_cancelled(
    conn: &mut SqliteConnection,
    state: &AppState,
    about: &Facts,
    schedule: Option<gesso_db::schedules::Cancelled>,
    (actor, ip): (&str, Option<&str>),
    why: &str,
) -> Result<(), DbError> {
    let Some(schedule) = schedule else {
        return Ok(());
    };
    let target = &about.target;
    let detail = format!("It was set for {}. {why}", readable(&schedule.publish_at));
    gesso_db::audit::record(
        &mut *conn,
        &target.event("schedule.cancel"),
        Some(actor),
        Some(&target.id),
        ip,
        Some(why),
    )
    .await?;
    crate::webhooks::queue_in(
        conn,
        &crate::webhooks::Event::Named {
            name: "schedule.cancelled",
            data: about.data_with(json!({ "publishAt": schedule.publish_at, "reason": why })),
        },
    )
    .await?;
    let Some(owner) = schedule.actor else {
        return Ok(());
    };
    let notice = Notice {
        kind: Kind::ScheduleCancelled,
        site: &about.site,
        title: &about.title,
        about: About::Draft {
            target,
            thread: None,
        },
        actor: Some(actor),
        detail: detail.trim_end(),
        quote: "",
    };
    send(conn, state, &notice, To::People(&[owner])).await
}

/// `2030-01-02T03:04:05.000Z` as `2030-01-02 03:04 UTC`.
pub(crate) fn readable(at: &str) -> String {
    match (at.get(..10), at.get(11..16)) {
        (Some(day), Some(time)) => format!("{day} {time} UTC"),
        _ => at.to_owned(),
    }
}

/// People named with `@` in `text`, out of everyone who can take part in a
/// discussion. The longest matching name wins, so "@Ann Lee" is not "Ann".
pub(crate) async fn mentioned(
    conn: &mut SqliteConnection,
    text: &str,
) -> Result<Vec<String>, DbError> {
    if !text.contains('@') {
        return Ok(Vec::new());
    }
    let people: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, name, display_name FROM users
         WHERE role IN (SELECT value FROM json_each(?))",
    )
    .bind(json!(Role::with(Permission::Comment)).to_string())
    .fetch_all(conn)
    .await?;
    Ok(find_mentions(text, &people))
}

fn find_mentions(text: &str, people: &[(String, String, Option<String>)]) -> Vec<String> {
    let mut names: Vec<(String, &str)> = people
        .iter()
        .flat_map(|(id, name, display)| {
            [Some(name), display.as_ref()]
                .into_iter()
                .flatten()
                .map(move |name| (name.to_lowercase(), id.as_str()))
        })
        .filter(|(name, _)| !name.trim().is_empty())
        .collect();
    names.sort_by_key(|(name, _)| std::cmp::Reverse(name.len()));
    let text = text.to_lowercase();
    let mut found: Vec<String> = Vec::new();
    let mut before = None;
    for (at, c) in text.char_indices() {
        // An "@" inside a word belongs to an address, not to a person here.
        let starts = c == '@' && !before.is_some_and(char::is_alphanumeric);
        before = Some(c);
        if !starts {
            continue;
        }
        let rest = &text[at + 1..];
        let Some((name, _)) = names.iter().find(|(name, _)| {
            rest.strip_prefix(name.as_str())
                .is_some_and(|tail| !tail.chars().next().is_some_and(char::is_alphanumeric))
        }) else {
            continue;
        };
        // Two people may share a display name. Both hear about it.
        for (_, id) in names.iter().filter(|(other, _)| other == name) {
            if !found.iter().any(|seen| seen == id) {
                found.push((*id).to_owned());
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentions_match_whole_names_only() {
        let person = |id: &str, name: &str, display: Option<&str>| {
            (id.to_owned(), name.to_owned(), display.map(str::to_owned))
        };
        let people = [
            person("1", "ann", None),
            person("2", "ann lee", Some("Dr. Lee")),
            person("3", "bo", Some("Ann")),
            person("4", "zoë", None),
        ];
        for (text, expected) in [
            ("@Ann please look", vec!["1", "3"]),
            ("cc @ann lee, thanks", vec!["2"]),
            ("ask @dr. lee.", vec!["2"]),
            ("@anna and @annlee", vec![]),
            ("write to sales@ann.example", vec![]),
            ("(@zoë) and @BO!", vec!["4", "3"]),
            ("@@bo", vec!["3"]),
            ("no one @ all", vec![]),
        ] {
            assert_eq!(find_mentions(text, &people), expected, "{text}");
        }
    }

    #[test]
    fn times_are_readable() {
        assert_eq!(readable("2030-01-02T03:04:05.000Z"), "2030-01-02 03:04 UTC");
        assert_eq!(readable("soon"), "soon");
    }
}
