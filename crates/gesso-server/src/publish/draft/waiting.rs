//! Whose changes a draft holds, and what keeps it from going out at once.

use super::Facts;
use crate::auth::AuthUser;
use crate::http::wire::Res;
use crate::http::AppState;
use crate::publish::seen::{self, Planned};
use gesso_core::content::{is_address, Target, TargetKind};
use gesso_db::standing::{self, Standing};
use gesso_db::{approvals, pending, DbError};
use serde::Serialize;
use sqlx::SqliteConnection;

/// Changes of others that go online with this draft.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Others {
    /// Name of the person or the agent. Absent for an account that is gone.
    pub(crate) name: Option<String>,
    /// An agent wrote this, and nobody has kept it.
    agent: bool,
    edits: i64,
    at: i64,
    #[serde(skip_serializing_if = "String::is_empty")]
    change_id: String,
}

#[derive(Serialize)]
pub(super) struct ShownOn {
    /// Pages of the site, and layouts of the pages of items.
    pages: usize,
    /// It stands above or below every page.
    everywhere: bool,
}

#[derive(Default)]
pub(super) struct Waiting {
    pub standing: Standing,
    pub others: Vec<Others>,
    /// The date it goes live by itself. Publishing now ends that.
    pub plan: Option<Planned>,
    /// It has to be reviewed before it can go out.
    pub review: bool,
    /// Whether the menu leads to this page. Absent for what cannot be put
    /// there with this publish.
    pub menu: Option<bool>,
    /// Where visitors see this shared part. Absent for everything else.
    pub shown_on: Option<ShownOn>,
    /// It is public, needs no review, is not planned for a date, and holds only
    /// what this person wrote or kept. Whether it can go out at once is then up to the findings.
    pub plain: bool,
}

pub(super) async fn of(state: &AppState, user: &AuthUser, facts: &Facts) -> Res<Waiting> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let target = &facts.target;
    let standing = standing::of(&mut conn, target).await?.unwrap_or_default();
    let review = match approvals::check(&mut conn, target).await {
        Ok(()) => false,
        Err(DbError::ApprovalRequired) => true,
        Err(err) => return Err(err.into()),
    };
    let me = user.0.user_id.as_str();
    let others = others_in(&mut conn, me, target).await?;
    let plan = seen::planned(&mut conn, me, target).await?;
    // The name of the site leads to the front page, and a menu that has to be
    // reviewed does not change along.
    let is_page = target.kind == TargetKind::Page && is_address(&facts.slug);
    let menu = match is_page && !facts.slug.is_empty() {
        true if !approvals::required(&mut conn, &facts.site).await? => {
            crate::appearance::in_menu(&mut conn, &facts.site, &facts.slug).await?
        }
        _ => None,
    };
    let shown_on = match facts.is_part() {
        true => {
            let used = gesso_db::parts::uses(&mut conn, &facts.site, &target.id).await?;
            let live = || used.places.iter().filter(|place| place.live);
            Some(ShownOn {
                pages: live().filter(|place| place.kind == "page").count(),
                everywhere: live().any(|place| matches!(place.kind, "header" | "footer")),
            })
        }
        false => None,
    };
    let nobody = others.is_empty() && standing.unread_by.is_none();
    let plain = standing.public && !review && nobody && plan.is_none();
    Ok(Waiting {
        standing,
        others,
        plan,
        review,
        menu,
        shown_on,
        plain,
    })
}

/// Everybody else whose text goes online with this draft.
pub(crate) async fn others_in(
    conn: &mut SqliteConnection,
    me: &str,
    target: &Target,
) -> Result<Vec<Others>, DbError> {
    let all = pending::authors_in(conn, target).await?;
    but_me_in(conn, me, all).await
}

/// These authors by name, without this person.
pub(crate) async fn but_me_in(
    conn: &mut SqliteConnection,
    me: &str,
    all: Vec<pending::Who>,
) -> Result<Vec<Others>, DbError> {
    let mut others: Vec<Others> = Vec::new();
    for who in all {
        if who.agent.is_empty() && who.user_id == me {
            continue;
        }
        let agent = !who.agent.is_empty();
        let name = match agent {
            true => Some(who.agent),
            false => gesso_db::users::shown_name_in(conn, &who.user_id).await?,
        };
        // Several suggestions that one person kept are one line.
        let same = |o: &&mut Others| !agent && !o.agent && o.name == name;
        if let Some(known) = others.iter_mut().find(same) {
            known.edits += who.edits;
            known.at = known.at.max(who.at);
            continue;
        }
        others.push(Others {
            name,
            agent,
            edits: who.edits,
            at: who.at,
            change_id: if agent { who.change_id } else { String::new() },
        });
    }
    Ok(others)
}
