//! Whose changes a draft holds, and what keeps it from going out at once.

use super::Facts;
use crate::auth::AuthUser;
use crate::http::wire::Res;
use crate::http::AppState;
use crate::publish::seen::{self, Planned};
use gesso_core::content::{is_address, Target, TargetKind};
use gesso_db::releases::{self, Belongs};
use gesso_db::standing::{self, Standing};
use gesso_db::targets::Doc;
use gesso_db::{approvals, pending, translations, DbError};
use serde::Serialize;
use sqlx::SqliteConnection;

/// Changes of others that go online with this draft.
#[derive(PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Others {
    /// Name of the person or the agent. Absent for an account that is gone.
    pub(crate) name: Option<String>,
    /// An agent wrote this, and nobody has kept it.
    agent: bool,
    edits: i64,
    pub(crate) at: i64,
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
    /// The release that it waits in. Publishing now takes it out of the rest.
    pub release: Option<Belongs>,
    /// It has to be reviewed before it can go out.
    pub review: bool,
    /// Whether the menu leads to this page, or to the list of these items.
    /// Absent for what cannot be put there with this publish.
    pub menu: Option<bool>,
    /// `false` when nothing leads to the other languages yet, and this is the
    /// first translation that visitors get. Absent otherwise.
    pub languages: Option<bool>,
    /// The page that lists the items, with the first of them that goes online.
    pub list: Option<ListPage>,
    /// Where visitors see this shared part. Absent for everything else.
    pub shown_on: Option<ShownOn>,
    /// The name of the items whose pages this layout is for.
    pub lays: Option<String>,
    /// It is public, needs no review, is in no release, is not planned for a date, and holds only
    /// what this person wrote or kept. A shared part has to stand where visitors
    /// see it. Whether it can go out at once is then up to the findings.
    pub plain: bool,
}

/// The page at the address below which the items of a collection are.
#[derive(Debug, Serialize, sqlx::FromRow)]
pub(crate) struct ListPage {
    pub id: String,
    /// What visitors read, as long as they can open it: a new title in the
    /// draft goes online with that page and not with the menu.
    pub title: String,
    #[serde(skip)]
    pub slug: String,
    /// Visitors can open it.
    pub online: bool,
}

/// The page that lists an item, in the language of that item. `first`: only
/// while no other item of the collection is public in this language.
pub(crate) async fn list_page(
    conn: &mut SqliteConnection,
    item: &str,
    first: bool,
) -> Result<Option<ListPage>, DbError> {
    Ok(sqlx::query_as(
        "SELECT p.id, iif(p.published_at IS NULL, p.title, coalesce(p.published_title, p.title)) AS title,
          p.slug, p.published_at IS NOT NULL AS online
         FROM items i JOIN collections c ON c.id = i.collection_id
         JOIN pages p ON p.site_id = c.site_id AND p.page_kind = 'page'
           AND p.slug = substr(i.slug, 1, instr(i.slug, '/')) || c.route
         WHERE i.id = ?1 AND p.deleted_at IS NULL AND c.route <> ''
           AND NOT (?2 AND EXISTS (SELECT 1 FROM items o WHERE o.collection_id = c.id
                                   AND o.id <> i.id AND o.published_at IS NOT NULL
                                   AND substr(o.slug, 1, instr(o.slug, '/'))
                                       = substr(i.slug, 1, instr(i.slug, '/'))
                                   AND o.deleted_at IS NULL))",
    )
    .bind(item)
    .bind(first)
    .fetch_optional(conn)
    .await?)
}

/// Whether a page or an item is in another language than the main one.
pub(crate) async fn is_translated(
    conn: &mut SqliteConnection,
    about: &Facts,
) -> Result<bool, DbError> {
    let all = translations::languages_in(conn, &about.site).await?;
    let lang = match about.target.kind {
        TargetKind::Page => all.at(&about.slug),
        TargetKind::Item => all.of_item(&about.slug),
    };
    Ok(all.folder(lang).is_some())
}

/// Whether the header should lead to the other languages from now on: `false`
/// when it does not, and nothing but the drafts in `ids` was ever translated for
/// visitors. Absent when there is nothing to decide.
pub(crate) async fn links_to_languages(
    conn: &mut SqliteConnection,
    site: &str,
    ids: &[String],
) -> Res<Option<bool>> {
    if approvals::required(conn, site).await?
        || translations::is_any_public_but(conn, site, ids).await?
    {
        return Ok(None);
    }
    let linked = crate::appearance::languages::linked_in(conn, site).await?;
    Ok(linked.filter(|linked| !linked))
}

/// `after`: what the draft would say, before anybody has made it say so.
pub(super) async fn of(
    state: &AppState,
    user: &AuthUser,
    facts: &Facts,
    after: Option<&Doc>,
) -> Res<Waiting> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let target = &facts.target;
    let standing = standing::of(&mut conn, target).await?.unwrap_or_default();
    let me = user.0.user_id.as_str();
    let (review, others) = match after {
        // Another text ends the approval that this one has.
        Some(after) => {
            let all = pending::authors_after_in(&mut conn, target, after).await?;
            let bound = approvals::binds(&mut conn, target, &facts.site).await?;
            (bound, but_me_in(&mut conn, me, all).await?)
        }
        None => {
            let review = match approvals::check(&mut conn, target).await {
                Ok(()) => false,
                Err(DbError::ApprovalRequired) => true,
                Err(err) => return Err(err.into()),
            };
            (review, others_in(&mut conn, me, target).await?)
        }
    };
    let plan = seen::planned(&mut conn, me, target).await?;
    let release = releases::belongs_in(&mut conn, target).await?;
    // The name of the site leads to the front page, and a menu that has to be
    // reviewed does not change along.
    let is_page = target.kind == TargetKind::Page && is_address(&facts.slug);
    let list = match target.kind {
        TargetKind::Item if !standing.public => list_page(&mut conn, &target.id, true).await?,
        _ => None,
    };
    let slug = match &list {
        Some(list) => Some(&list.slug),
        None => Some(&facts.slug).filter(|slug| is_page && !slug.is_empty()),
    };
    let translated = is_translated(&mut conn, facts).await?;
    // The menu of another language is the one of the main language, translated.
    let slug = slug.filter(|_| !translated);
    let languages = match translated && !standing.public {
        true => {
            links_to_languages(&mut conn, &facts.site, std::slice::from_ref(&target.id)).await?
        }
        false => None,
    };
    let menu = match slug {
        Some(slug) if !approvals::required(&mut conn, &facts.site).await? => {
            crate::appearance::in_menu(&mut conn, &facts.site, slug).await?
        }
        _ => None,
    };
    let mut unseen = false;
    let shown_on = match facts.is_part() {
        true => {
            let used = gesso_db::parts::reach(&mut conn, &facts.site, &target.id).await?;
            let live = || used.places.iter().filter(|place| place.live);
            // A saved template shows it to nobody.
            let drafts = used.places.iter().any(|p| p.kind != "page_template");
            unseen = live().next().is_none() && drafts;
            Some(ShownOn {
                pages: live().filter(|place| place.kind == "page").count(),
                everywhere: live().any(|place| matches!(place.kind, "header" | "footer")),
            })
        }
        false => None,
    };
    let lays = sqlx::query_scalar(
        "SELECT c.name FROM pages p JOIN collections c ON c.id = p.collection_id
         WHERE p.id = ?1 AND p.page_kind = 'item_template'",
    )
    .bind(&target.id)
    .fetch_optional(&mut *conn)
    .await
    .map_err(DbError::from)?;
    let nobody = others.is_empty() && standing.unread_by.is_none();
    let plain =
        standing.public && !review && nobody && plan.is_none() && release.is_none() && !unseen;
    Ok(Waiting {
        standing,
        others,
        plan,
        release,
        review,
        menu,
        languages,
        list,
        shown_on,
        lays,
        plain,
    })
}

/// What other people have to do with a draft that somebody may take along.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Held {
    /// Changes of others that go online with it.
    pub waiting: Vec<Others>,
    /// It has to be reviewed before it can go out.
    pub review: bool,
    /// The agent that made it, while nobody has read it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unread_by: Option<String>,
}

impl Held {
    /// Somebody has to choose it then: it is never chosen beforehand.
    pub(crate) fn is_held(&self) -> bool {
        self.unread_by.is_some() || self.review || !self.waiting.is_empty()
    }
}

pub(crate) async fn held(
    conn: &mut SqliteConnection,
    me: &str,
    target: &Target,
) -> Result<Held, DbError> {
    Ok(Held {
        waiting: others_in(conn, me, target).await?,
        review: match approvals::check(conn, target).await {
            Ok(()) => false,
            Err(DbError::ApprovalRequired) => true,
            Err(err) => return Err(err),
        },
        unread_by: pending::unread_in(conn, target).await?,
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
