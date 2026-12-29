//! Drafts that somebody wants to put online with one step, for a request: the
//! first pages of a site, or a page with its entry in the menu. A single draft
//! has a review of its own.

use super::{go_live, languages_too_in, menu_too_in, seen, too_many, Cleared, MAX_WITH};
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::wire::{Fail, Res, WireBody};
use crate::http::{ApiError, AppState};
use crate::reviews::{frame, AtOnce, By, Face, On};
use crate::subject::Facts;
use gesso_core::reach::Reach;
use gesso_core::roles::Permission;
use gesso_core::sections::Sample;
use gesso_db::published::Approval;
use gesso_db::targets::find_in;
use gesso_db::{own_roles, revisions, standing, DbError};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Together {
    /// The one that the menu gets comes first.
    ids: Vec<String>,
    /// As when somebody publishes them directly.
    #[serde(default)]
    menu: bool,
    #[serde(default)]
    languages: bool,
    example: Option<Vec<Sample>>,
}

impl WireBody for Together {
    const MAX_BYTES: usize = 256 * 1024;

    fn validate(&self) -> Res<()> {
        match self.ids.len() {
            0 => Err(Fail::field("ids", "Choose at least one page.")),
            1..=MAX_WITH => Ok(()),
            _ => Err(too_many()),
        }
    }
}

impl Together {
    /// The drafts, or nothing when one of them is gone.
    async fn all(&self, conn: &mut SqliteConnection, site: &str) -> Res<Option<Vec<Facts>>> {
        let mut out = Vec::with_capacity(self.ids.len());
        for id in &self.ids {
            let Some(target) = find_in(conn, id).await? else {
                return Ok(None);
            };
            match Facts::draft(conn, &target).await {
                Ok((_, about)) if about.site == site => out.push(about),
                Ok(_) | Err(DbError::NotFound) => return Ok(None),
                Err(err) => return Err(err.into()),
            }
        }
        Ok(Some(out))
    }
}

impl AtOnce for Together {
    const NEEDS: Permission = Permission::Publish;

    fn target(&self, _: &str, _: Option<&str>) -> Option<String> {
        self.ids.first().cloned()
    }

    async fn is_inside(
        &self,
        conn: &mut SqliteConnection,
        _: On<'_>,
        reach: &Reach,
    ) -> Result<bool, DbError> {
        // The menu and the header belong to the whole site.
        if self.menu || self.languages {
            return Ok(false);
        }
        let own = own_roles::within_in(conn, reach, &self.ids).await?;
        Ok(self.ids.iter().all(|id| own.contains(id)))
    }

    async fn check(&self, conn: &mut SqliteConnection, on: On<'_>, user: &AuthUser) -> Res<()> {
        let all = self.all(conn, on.site).await?;
        for about in &all.ok_or_else(ApiError::not_found)? {
            if standing::settled_in(conn, &about.target).await? {
                continue;
            }
            let shown = seen::Shown {
                user,
                about,
                seen: None,
            };
            shown.clear(conn, false).await?;
        }
        Ok(())
    }

    /// It is about the drafts as they are: an edit of one of them makes the
    /// request out of date.
    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let Some(all) = self.all(conn, on.site).await? else {
            return Ok(None);
        };
        let mut pages = Map::new();
        let mut at = Vec::with_capacity(all.len());
        for about in &all {
            let settled = standing::settled_in(conn, &about.target).await?;
            let now = standing::of(conn, &about.target).await?;
            let state = match (now.unwrap_or_default().public, settled) {
                (true, true) => "online",
                (true, false) => "changed",
                (false, _) => "draft",
            };
            crate::reviews::line(&mut pages, &about.title, json!(state));
            let revision = revisions::current_in(conn, &about.target).await?;
            at.push(json!([about.target.id, revision, about.slug]));
        }
        let mut shown = json!({ "pages": pages });
        if self.menu {
            let look = crate::appearance::load_in(conn, on.site).await?;
            shown["links"] = json!(look.menu_lines());
        }
        if self.languages {
            let linked = crate::appearance::languages::linked_in(conn, on.site).await?;
            shown["languageLinks"] = json!(linked);
        }
        let names: Vec<&str> = all.iter().map(|about| about.title.as_str()).collect();
        let title = format!("Put online: {}", names.join(", "));
        Ok(Some(Face::new(title, shown).on(json!(at))))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        state: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        if let Some(named) = &self.example {
            let ids = self.ids.iter().map(String::as_str);
            crate::start::only_what_was_named(conn, on.site, ids, named).await?;
        }
        let all = self.all(conn, on.site).await?;
        let all = all.ok_or_else(ApiError::not_found)?;
        for about in &all {
            put_online(conn, state, by.actor, about).await?;
        }
        if let Some(first) = all.first().filter(|_| self.menu) {
            menu_too_in(conn, by.actor, first).await?;
        }
        if self.languages {
            languages_too_in(conn, by.actor, on.site).await?;
        }
        Ok(())
    }

    async fn look(&self, conn: &mut SqliteConnection, on: On<'_>, _: &str) -> Res<Value> {
        let all = self.all(conn, on.site).await?.unwrap_or_default();
        let frames = all.iter().map(|about| {
            let kind = about.target.kind.as_str();
            let src = format!("/api/editor/{kind}s/{}/preview", about.target.id);
            frame(&about.title, src)
        });
        Ok(json!({ "frames": frames.collect::<Vec<_>>() }))
    }

    fn drafts<'a>(&'a self, _: On<'a>) -> Vec<&'a str> {
        self.ids.iter().map(String::as_str).collect()
    }
}

async fn put_online(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    about: &Facts,
) -> Result<(), DbError> {
    // Somebody was faster.
    if standing::settled_in(conn, &about.target).await? {
        return Ok(());
    }
    let admitted = (Approval::Bypassed, Cleared::own());
    go_live(conn, state, actor, &about.target, admitted).await?;
    gesso_db::pending::read_in(conn, &about.target).await
}
