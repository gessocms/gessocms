//! Telling people about editorial events: always in the editor, and by mail
//! when the site has a mail server and the person wants it.

use crate::http::AppState;
use crate::mail::{self, Mail};
use crate::subject::Facts;
use gesso_core::content::{Target, TargetKind};
use gesso_core::roles::Permission;
use gesso_core::zone::Zone;
use gesso_db::{own_roles, DbError};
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
    EndDone,
    EndFailed,
    EndCancelled,
    ReleaseSubmitted,
    ReleaseApproved,
    ReleaseChangesRequested,
    ReleasePublished,
    ReleaseFailed,
    ReleaseCancelled,
    Suggested,
}

impl Kind {
    const ALL: [Self; 27] = [
        Self::Comment,
        Self::Reply,
        Self::Mention,
        Self::Resolved,
        Self::Reopened,
        Self::ReviewSubmitted,
        Self::ReviewApproved,
        Self::ChangesRequested,
        Self::ReviewWithdrawn,
        Self::RequestSubmitted,
        Self::RequestApproved,
        Self::RequestDeclined,
        Self::RequestStale,
        Self::SchedulePublished,
        Self::ScheduleCancelled,
        Self::ScheduleStale,
        Self::ScheduleFailed,
        Self::EndDone,
        Self::EndFailed,
        Self::EndCancelled,
        Self::ReleaseSubmitted,
        Self::ReleaseApproved,
        Self::ReleaseChangesRequested,
        Self::ReleasePublished,
        Self::ReleaseFailed,
        Self::ReleaseCancelled,
        Self::Suggested,
    ];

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
            Self::EndDone => "end_done",
            Self::EndFailed => "end_failed",
            Self::EndCancelled => "end_cancelled",
            Self::ReleaseSubmitted => "release_submitted",
            Self::ReleaseApproved => "release_approved",
            Self::ReleaseChangesRequested => "release_changes_requested",
            Self::ReleasePublished => "release_published",
            Self::ReleaseFailed => "release_failed",
            Self::ReleaseCancelled => "release_cancelled",
            Self::Suggested => "suggested",
        }
    }

    pub(crate) fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }

    /// What somebody has to be allowed to do to hear of it. The others go to
    /// whoever is at the center of it, whatever their role.
    pub(crate) fn needs(self) -> Option<Permission> {
        match self {
            Self::Comment | Self::Reply | Self::Mention | Self::Resolved | Self::Reopened => {
                Some(Permission::Comment)
            }
            Self::ReviewSubmitted | Self::RequestSubmitted | Self::ReleaseSubmitted => {
                Some(Permission::Approve)
            }
            Self::Suggested => Some(Permission::Edit),
            _ => None,
        }
    }

    pub(crate) fn topic(self) -> Topic {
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
            | Self::RequestStale
            | Self::ReleaseSubmitted
            | Self::ReleaseApproved
            | Self::ReleaseChangesRequested
            | Self::Suggested => Topic::Reviews,
            Self::SchedulePublished
            | Self::ScheduleCancelled
            | Self::ScheduleStale
            | Self::ScheduleFailed
            | Self::EndDone
            | Self::EndFailed
            | Self::EndCancelled
            | Self::ReleasePublished
            | Self::ReleaseFailed
            | Self::ReleaseCancelled => Topic::Schedules,
        }
    }

    /// One line that says who did what. Also the mail subject.
    pub(crate) fn line(self, who: &str, title: &str) -> String {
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
            Self::EndDone => format!("\"{title}\" went offline as planned"),
            Self::EndFailed => format!("\"{title}\" did not go offline as planned"),
            Self::EndCancelled => {
                format!("{who} changed the day on which \"{title}\" goes offline")
            }
            Self::ReleaseSubmitted => {
                format!("{who} asked for a review of the release \"{title}\"")
            }
            Self::ReleaseApproved => format!("{who} approved the release \"{title}\""),
            Self::ReleaseChangesRequested => {
                format!("{who} asked for changes to the release \"{title}\"")
            }
            Self::ReleasePublished => format!("The release \"{title}\" was published as planned"),
            Self::ReleaseFailed => format!("The release \"{title}\" was not published as planned"),
            Self::ReleaseCancelled => {
                format!("{who} took back the plan of the release \"{title}\"")
            }
            Self::Suggested => format!("{who} suggested changes to \"{title}\""),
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
    Release(&'a str),
}

pub(crate) struct Notice<'a> {
    pub kind: Kind,
    pub site: &'a str,
    /// Title of the page, item or request.
    pub title: &'a str,
    pub about: About<'a>,
    /// Who caused it. That person is never told.
    pub actor: Option<&'a str>,
    /// A short fact stored with the notification: a time, or a reason.
    pub detail: &'a str,
    /// What somebody wrote. Mailed, and never stored twice.
    pub quote: &'a str,
}

pub(crate) enum To<'a> {
    /// Everyone who holds this permission, except the listed people.
    Holding(Permission, &'a [String]),
    /// Those of the listed people who do not hold it.
    Lacking(Permission, &'a [String]),
    People(&'a [String]),
}

/// Record the notification and queue its mail, in the caller's transaction.
pub(crate) async fn send(
    conn: &mut SqliteConnection,
    state: &AppState,
    notice: &Notice<'_>,
    to: To<'_>,
) -> Result<(), DbError> {
    let (permission, only, skip) = match to {
        To::Holding(permission, skip) => (Some(permission), None, skip),
        To::People(ids) | To::Lacking(_, ids) => (None, Some(ids), &[][..]),
    };
    // Nobody hears about what is outside the part of the site they work on.
    let about = || match notice.about {
        About::Draft { target, .. } => own_roles::About::Target(target),
        About::Request(id) => own_roles::About::Request(id),
        // Everything of it goes online together, wherever on the site it is.
        About::Release(_) => own_roles::About::Site,
    };
    let mut recipients = own_roles::holding_in(conn, permission, about()).await?;
    if let To::Lacking(permission, _) = to {
        let hold = own_roles::holding_in(conn, Some(permission), about()).await?;
        recipients.retain(|id| !hold.contains(id));
    }
    recipients.retain(|id| {
        only.is_none_or(|only| only.contains(id))
            && !skip.contains(id)
            && Some(id.as_str()) != notice.actor
    });
    if recipients.is_empty() {
        return Ok(());
    }
    let recipients = json!(recipients).to_string();
    let (target, thread, request, release) = match notice.about {
        About::Draft { target, thread } => (Some(target), thread, None, None),
        About::Request(id) => (None, None, Some(id), None),
        About::Release(id) => (None, None, None, Some(id)),
    };
    let entries: Vec<(String, String)> = sqlx::query_as(
        "INSERT INTO editorial_notifications
            (recipient_id, actor_id, kind, target_kind, target_id, thread_id, review_id,
             release_id, detail)
         SELECT value, ?, ?, ?, ?, ?, ?, ?, ? FROM json_each(?) RETURNING recipient_id, id",
    )
    .bind(notice.actor)
    .bind(notice.kind.as_str())
    .bind(target.map(|t| t.kind.as_str()))
    .bind(target.map(|t| &t.id))
    .bind(thread)
    .bind(request)
    .bind(release)
    .bind(notice.detail)
    .bind(&recipients)
    .fetch_all(&mut *conn)
    .await?;

    let topic = notice.kind.topic();
    let wanting = wanting_mail(conn, notice.site, topic, &recipients).await?;
    if wanting.is_empty() {
        return Ok(());
    }
    let who = match notice.actor {
        Some(actor) => name_of(conn, actor).await?,
        None => None,
    };
    let subject = notice
        .kind
        .line(who.as_deref().unwrap_or("A team member"), notice.title);
    let link = match notice.about {
        About::Draft { target, thread } => {
            let what = match thread {
                Some(thread) => format!("&comment={thread}"),
                // An item says above its fields what should change.
                None if target.kind == TargetKind::Item
                    && notice.kind == Kind::ChangesRequested =>
                {
                    String::new()
                }
                None => "&review=1".to_owned(),
            };
            format!("?{}={}{what}", target.kind.as_str(), target.id)
        }
        About::Request(id) => format!("?request={id}"),
        About::Release(id) => format!("?release={id}"),
    };
    let mut body = format!("{subject}.\n");
    if !notice.detail.is_empty() {
        body.push_str(&format!("\n{}\n", notice.detail));
    }
    if !notice.quote.trim().is_empty() {
        body.push('\n');
        for line in notice.quote.trim().lines() {
            body.push_str(&format!("> {line}\n"));
        }
    }
    let body = with_link(state, &body, &link);
    for member in &wanting {
        let entry = entries.iter().find(|(recipient, _)| recipient == member);
        let Some((_, entry)) = entry else { continue };
        let mail = Mail {
            site: notice.site,
            to: member,
            about: mail::About::Notice(entry),
            subject: &subject,
            body: &body,
        };
        mail::queue_in(conn, mail).await?;
    }
    Ok(())
}

/// Mail the owners who asked to hear about form responses. The answers stay
/// out of it: they are read in the editor.
pub(crate) async fn form_response(
    conn: &mut SqliteConnection,
    state: &AppState,
    site: &str,
    (form, title): (&str, &str),
) -> Result<(), DbError> {
    let owners = holding(conn, Permission::Messages).await?;
    let wanting = wanting_mail(conn, site, Topic::Forms, &owners).await?;
    let subject = format!("New response to \"{title}\"");
    let body = with_link(state, &format!("{subject}.\n"), "?panel=forms");
    for member in &wanting {
        let mail = Mail {
            site,
            to: member,
            about: mail::About::Form(form),
            subject: &subject,
            body: &body,
        };
        mail::queue_in(conn, mail).await?;
    }
    Ok(())
}

/// Everyone with this permission, as a JSON list of ids.
pub(crate) async fn holding(
    conn: &mut SqliteConnection,
    permission: Permission,
) -> Result<String, DbError> {
    let site = own_roles::About::Site;
    let ids = own_roles::holding_in(conn, Some(permission), site).await?;
    Ok(json!(ids).to_string())
}

/// The members, `u`, of the JSON list `?1` who want mail about `topic` from site
/// `?2`, which sends mail.
pub(crate) fn wanting(topic: Topic) -> String {
    format!(
        "users u LEFT JOIN notification_preferences p ON p.user_id = u.id
         WHERE u.id IN (SELECT value FROM json_each(?1)) AND u.email IS NOT NULL AND {} = 1
           AND EXISTS (SELECT 1 FROM sites_with_mail WHERE site_id = ?2)",
        topic.wanted()
    )
}

/// Whether this person hears by mail that somebody has sent a form.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FormMail {
    On,
    /// The site sends mail, and this person has not asked for these.
    Off,
    /// The site sends no mail at all.
    None,
}

pub(crate) async fn form_mail(
    conn: &mut SqliteConnection,
    site: &str,
    person: &str,
) -> Result<FormMail, DbError> {
    let sends: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM sites_with_mail WHERE site_id = ?)")
            .bind(site)
            .fetch_one(&mut *conn)
            .await?;
    if !sends {
        return Ok(FormMail::None);
    }
    let me = json!([person]).to_string();
    let wanted = wanting_mail(conn, site, Topic::Forms, &me).await?;
    Ok(if wanted.is_empty() {
        FormMail::Off
    } else {
        FormMail::On
    })
}

/// Where mail goes that waited for this member, or `None` when none should. It
/// is about a topic that they can switch off and may need a permission for, or
/// about their account.
pub(crate) async fn address_of(
    conn: &mut SqliteConnection,
    site: &str,
    member: &str,
    about: Option<(Topic, Option<Permission>)>,
) -> Result<Option<String>, DbError> {
    let Some((topic, needs)) = about else {
        let sql = "SELECT email FROM users WHERE id = ? AND email IS NOT NULL";
        let found = sqlx::query_scalar(sql).bind(member).fetch_optional(conn);
        return Ok(found.await?);
    };
    if let Some(needs) = needs {
        let rights = own_roles::rights_in(conn, member).await?;
        if !rights.is_some_and(|rights| rights.can(needs)) {
            return Ok(None);
        }
    }
    let sql = format!("SELECT u.email FROM {}", wanting(topic));
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(json!([member]).to_string())
        .bind(site)
        .fetch_optional(conn)
        .await?)
}

/// Those of the JSON list `people` who want mail about this now.
pub(crate) async fn wanting_mail(
    conn: &mut SqliteConnection,
    site: &str,
    topic: Topic,
    people: &str,
) -> Result<Vec<String>, DbError> {
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT u.id FROM {} ORDER BY u.id",
        wanting(topic)
    )))
    .bind(people)
    .bind(site)
    .fetch_all(conn)
    .await?)
}

/// The text of a mail, with the way to what it is about.
pub(crate) fn with_link(state: &AppState, body: &str, link: &str) -> String {
    format!(
        "{body}\nOpen it in the editor:\n{}/editor/{link}\n\n\
         You choose what is mailed to you in the editor, under Account.\n",
        state.origin
    )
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
    let zone = gesso_db::sites::zone_in(conn, &about.site).await?;
    let detail = format!(
        "It was set for {}. {why}",
        readable(&schedule.publish_at, &zone)
    );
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

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// `2030-01-02T03:04:05.000Z` as `2 Jan 2030, 3:04 Lisbon time`.
pub(crate) fn readable(at: &str, zone: &Zone) -> String {
    let said = |local: &str| {
        let month: usize = local.get(5..7)?.parse().ok()?;
        let month = MONTHS.get(month.checked_sub(1)?)?;
        let day = local.get(8..10)?.trim_start_matches('0');
        let hour: u8 = local.get(11..13)?.parse().ok()?;
        let (year, minute) = (local.get(..4)?, local.get(14..16)?);
        let place = zone.label();
        Some(format!("{day} {month} {year}, {hour}:{minute} {place}"))
    };
    let local = zone.local(at);
    let said = local.as_deref().and_then(said);
    said.unwrap_or_else(|| at.to_owned())
}

/// `2030-01-02` as `2 Jan 2030`.
pub(crate) fn readable_day(day: &str) -> String {
    let said = || {
        let month: usize = day.get(5..7)?.parse().ok()?;
        let month = MONTHS.get(month.checked_sub(1)?)?;
        let number = day.get(8..10)?.trim_start_matches('0');
        Some(format!("{number} {month} {}", day.get(..4)?))
    };
    said().unwrap_or_else(|| day.to_owned())
}

/// People named with `@` in `text`, out of everyone who can take part in a
/// discussion. The longest matching name wins, so "@Ann Lee" is not "Ann".
pub(crate) async fn mentioned(
    conn: &mut SqliteConnection,
    text: &str,
    about: &Target,
) -> Result<Vec<String>, DbError> {
    if !text.contains('@') {
        return Ok(Vec::new());
    }
    let about = own_roles::About::Target(about);
    let take_part = own_roles::holding_in(conn, Some(Permission::Comment), about).await?;
    let people: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT id, name, display_name FROM users WHERE id IN (SELECT value FROM json_each(?))",
    )
    .bind(json!(take_part).to_string())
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
        assert_eq!(
            readable("2030-01-02T03:04:05.000Z", &Zone::default()),
            "2 Jan 2030, 3:04 UTC"
        );
        let lisbon = Zone::named("Europe/Lisbon").unwrap();
        let summer = readable("2030-07-02T23:04:05.000Z", &lisbon);
        assert_eq!(summer, "3 Jul 2030, 0:04 Lisbon time");
        assert_eq!(readable("soon", &Zone::default()), "soon");
    }
}
