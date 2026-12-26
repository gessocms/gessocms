//! What goes online is what somebody was shown, with the names of everybody
//! whose text it is.
//!
//! Whatever shows a draft before it goes out answers with a token that says
//! what it was at that moment. Publishing and planning send the token back, for
//! the draft and for each one that goes along. When a draft has moved, nothing
//! happens, and the answer names it. Without a token a draft only goes out when
//! there is nothing to say about it: see [`Shown::clear`].
//!
//! [`Cleared`] can only be had here, so nothing goes online past this.

use super::draft::{but_me_in, others_in, Others};
use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res};
use crate::policy::Bypass;
use crate::subject::Facts;
use axum::http::StatusCode;
use gesso_core::content::{Target, TargetKind};
use gesso_db::published::Approval;
use gesso_db::{approvals, pending, releases, revisions, schedules, standing, users, DbError};
use serde::Deserialize;
use serde_json::{json, Value};
use sqlx::SqliteConnection;

/// Proof that whoever publishes this knows what goes online.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Cleared(());

impl Cleared {
    /// For what the same request has just written, or what a review has shown.
    pub(crate) const fn own() -> Self {
        Self(())
    }
}

/// A draft that should go out with another: its id, and the token it was shown
/// with. An id alone is what older clients send.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(crate) enum Along {
    Id(String),
    Shown(ShownDraft),
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ShownDraft {
    id: String,
    seen: String,
}

impl Along {
    pub(crate) fn id(&self) -> &str {
        match self {
            Self::Id(id) => id,
            Self::Shown(shown) => &shown.id,
        }
    }

    pub(crate) fn seen(&self) -> Option<&str> {
        match self {
            Self::Id(_) => None,
            Self::Shown(shown) => Some(&shown.seen),
        }
    }
}

/// Everything about a draft that a token holds, in its order.
#[derive(Debug, PartialEq, Eq)]
struct Now {
    revision: String,
    published: String,
    plan: String,
    review: String,
}

impl Now {
    async fn of(conn: &mut SqliteConnection, target: &Target) -> Result<Self, DbError> {
        let sql = match target.kind {
            TargetKind::Page => "SELECT published_at FROM pages WHERE id = ?",
            TargetKind::Item => "SELECT published_at FROM items WHERE id = ?",
        };
        let published: Option<Option<i64>> = sqlx::query_scalar(sql)
            .bind(&target.id)
            .fetch_optional(&mut *conn)
            .await?;
        let plan = schedules::plan_in(conn, target).await?;
        let review = standing::of(conn, target).await?.unwrap_or_default().review;
        Ok(Self {
            revision: revisions::current_in(conn, target).await?.to_string(),
            published: published.flatten().unwrap_or_default().to_string(),
            plan: plan.map_or_else(
                || "0".to_owned(),
                |plan| format!("{}-{}", plan.due_at, plan.revision.unwrap_or_default()),
            ),
            review: review.unwrap_or_else(|| "0".to_owned()),
        })
    }

    fn token(&self) -> String {
        let Self {
            revision,
            published,
            plan,
            review,
        } = self;
        format!("{revision}.{published}.{plan}.{review}")
    }

    /// What is different from the token, the most important first.
    fn moved(&self, token: &str) -> Option<&'static str> {
        let mut parts = token.split('.');
        let mut next = || parts.next().unwrap_or_default();
        let (revision, published, plan, review) = (next(), next(), next(), next());
        if revision != self.revision {
            Some("text")
        } else if published != self.published {
            Some("published")
        } else if plan != self.plan {
            Some("plan")
        } else if review != self.review && self.review != "approved" {
            Some("review")
        } else {
            None
        }
    }
}

/// The token of a draft. Take it before the draft is read: what changes in
/// between then counts as moved, and not as shown.
pub(crate) async fn token(conn: &mut SqliteConnection, target: &Target) -> Result<String, DbError> {
    Ok(Now::of(conn, target).await?.token())
}

/// Who wants to put a draft online, and with what they were shown.
pub(crate) struct Shown<'a> {
    pub user: &'a AuthUser,
    pub about: &'a Facts,
    pub seen: Option<&'a str>,
}

impl Shown<'_> {
    /// Whether this draft can go out: it is what the token says, it has the
    /// approval it needs or an owner lets it through, and nothing about it is
    /// left unsaid. `verb` names what they do in the audit log.
    pub(crate) async fn admit(
        &self,
        conn: &mut SqliteConnection,
        bypass: &Bypass,
        verb: &str,
    ) -> Res<(Approval, Cleared)> {
        self.not_moved(conn).await?;
        let target = &self.about.target;
        let approval = match approvals::check(conn, target).await {
            Ok(()) => Approval::Required,
            Err(DbError::ApprovalRequired) => {
                let action = target.event(verb);
                bypass.admit(conn, self.user, &target.id, &action).await?;
                Approval::Bypassed
            }
            Err(err) => return Err(err.into()),
        };
        // Whoever moves their own plan knows of it.
        let own_plan = verb == "schedule";
        Ok((approval, self.clear(conn, own_plan).await?))
    }

    /// Refuse to go on when the draft is not what the token says.
    pub(crate) async fn not_moved(&self, conn: &mut SqliteConnection) -> Res<()> {
        let Some(token) = self.seen else {
            return Ok(());
        };
        let target = &self.about.target;
        let Some(what) = Now::of(conn, target).await?.moved(token) else {
            return Ok(());
        };
        let title = &self.about.title;
        let mut by = None;
        let message = match what {
            "text" => {
                let head = revisions::head_in(conn, target).await?;
                by = head.name;
                match (&by, head.user == Some(self.user.0.user_id.clone())) {
                    (_, true) => format!("You changed “{title}” in the meantime."),
                    (Some(name), _) => format!("{name} changed “{title}” in the meantime."),
                    (None, _) => format!("“{title}” was changed in the meantime."),
                }
            }
            "published" => format!("What visitors see of “{title}” changed in the meantime."),
            "plan" => format!("The date that “{title}” is planned for changed in the meantime."),
            _ => format!("The review of “{title}” changed in the meantime."),
        };
        Err(refused(json!({
            "error": "moved",
            "id": target.id,
            "title": title,
            "what": what,
            "by": by,
            "message": format!("{message} Look at it again before it goes online."),
        })))
    }

    /// Without a token, nobody can tell whether a person was told that others
    /// wrote some of this, or that a plan ends. So it has to be a draft where
    /// there is nothing of that kind to tell.
    pub(crate) async fn clear(&self, conn: &mut SqliteConnection, own_plan: bool) -> Res<Cleared> {
        if self.seen.is_some() {
            return Ok(Cleared(()));
        }
        let me = self.user.0.user_id.as_str();
        let (target, title) = (&self.about.target, &self.about.title);
        let mut names = names_of(others_in(conn, me, target).await?);
        if names.is_empty() {
            names.extend(pending::unread_in(conn, target).await?);
        }
        let plan = schedules::plan_in(conn, target).await?;
        let plan = plan.filter(|plan| !own_plan || plan.actor.as_deref() != Some(me));
        let release = releases::belongs_in(conn, target).await?;
        let message = match (names.is_empty(), &plan) {
            (true, _) if release.is_some() => format!(
                "“{title}” belongs to the release “{}”. Look at it before it goes online without the rest.",
                release.as_ref().map_or("", |release| &release.name)
            ),
            (true, None) => return Ok(Cleared(())),
            (false, _) => format!(
                "“{title}” also holds changes by {} that nobody has published. Look at them before it goes online.",
                names.join(", ")
            ),
            (true, Some(_)) => format!(
                "“{title}” is already planned for a date. Look at the plan before you end it."
            ),
        };
        Err(refused(json!({
            "error": "look_first",
            "id": target.id,
            "title": title,
            "by": names,
            "plan": plan.map(|plan| plan.publish_at),
            "message": message,
        })))
    }

    /// Refuse a write that replaces or empties `fields` when others wrote
    /// something there that nobody has published. Whoever has a token was shown
    /// it.
    pub(crate) async fn drops(&self, conn: &mut SqliteConnection, fields: &[&str]) -> Res<()> {
        if self.seen.is_some() || fields.is_empty() {
            return Ok(());
        }
        let me = self.user.0.user_id.as_str();
        let (target, title) = (&self.about.target, &self.about.title);
        let theirs = pending::authors_of_in(conn, target, fields).await?;
        let names = names_of(but_me_in(conn, me, theirs).await?);
        if names.is_empty() {
            return Ok(());
        }
        let message = format!(
            "This drops text by {} in “{title}” that nobody has published. Look at it first, or change single fields with \"set\".",
            names.join(", ")
        );
        Err(refused(json!({
            "error": "look_first",
            "id": target.id,
            "title": title,
            "by": names,
            "plan": null,
            "message": message,
        })))
    }
}

fn names_of(others: Vec<Others>) -> Vec<String> {
    let names = others.into_iter().map(|who| who.name);
    names
        .map(|name| name.unwrap_or_else(|| "somebody else".to_owned()))
        .collect()
}

/// Refuse to take something off the site, or to put it into the trash, when
/// that ends a plan that nobody was shown. `known` is the moment they saw.
pub(crate) async fn plan_known(
    conn: &mut SqliteConnection,
    about: &Facts,
    known: Option<&str>,
) -> Res<()> {
    let target = &about.target;
    let Some(plan) = schedules::plan_in(conn, target).await? else {
        return Ok(());
    };
    if known == Some(plan.publish_at.as_str()) {
        return Ok(());
    }
    let by = match &plan.actor {
        Some(id) => users::shown_name_in(conn, id).await?,
        None => None,
    };
    let title = &about.title;
    let message = match &by {
        Some(name) => format!("{name} planned “{title}” for a date. That plan would end."),
        None => format!("“{title}” is planned for a date. That plan would end."),
    };
    Err(refused(json!({
        "error": "look_first",
        "id": target.id,
        "title": title,
        "by": by,
        "plan": plan.publish_at,
        "message": message,
    })))
}

fn refused(body: Value) -> Fail {
    Fail::Body(StatusCode::CONFLICT, Box::new(body))
}

/// What a panel says about a draft beside its text.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Planned {
    pub publish_at: String,
    /// Who planned it. Absent for an account that is gone.
    pub by: Option<String>,
    pub you: bool,
    /// What the plan puts online is what the draft says now.
    pub current: bool,
}

pub(crate) async fn planned(
    conn: &mut SqliteConnection,
    me: &str,
    target: &Target,
) -> Result<Option<Planned>, DbError> {
    let Some(plan) = schedules::plan_in(conn, target).await? else {
        return Ok(None);
    };
    let by = match &plan.actor {
        Some(id) => users::shown_name_in(conn, id).await?,
        None => None,
    };
    let now = revisions::current_in(conn, target).await?;
    Ok(Some(Planned {
        by,
        you: plan.actor.as_deref() == Some(me),
        current: plan.snapshot.is_none() || plan.revision == Some(now),
        publish_at: plan.publish_at,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_says_what_has_moved() {
        let now = |revision: &str, published: &str, plan: &str, review: &str| Now {
            revision: revision.into(),
            published: published.into(),
            plan: plan.into(),
            review: review.into(),
        };
        let seen = now("7", "100", "0", "0").token();
        assert_eq!(now("7", "100", "0", "0").moved(&seen), None);
        assert_eq!(now("8", "101", "0", "0").moved(&seen), Some("text"));
        assert_eq!(now("7", "101", "0", "0").moved(&seen), Some("published"));
        assert_eq!(now("7", "100", "5-7", "0").moved(&seen), Some("plan"));
        let refused = now("7", "100", "0", "changes_requested");
        assert_eq!(refused.moved(&seen), Some("review"));
        assert_eq!(now("7", "100", "0", "approved").moved(&seen), None);
        for odd in ["", "7", "x.y.z"] {
            assert!(refused.moved(odd).is_some(), "{odd}");
        }
    }
}
