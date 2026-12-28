//! Several people on one page or item: who has it open, whether the draft moved on, and
//! the 409 an editor gets when its edit no longer fits.
//!
//! Presence is a hint, so it lives in memory and starts empty after a restart.
//! What protects the draft is the revision check in `gesso_db::changes::save`.

use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res};
use crate::http::{ApiError, AppState};
use crate::subject::Subject;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use gesso_core::content::Target;
use gesso_core::paragraphs::Was;
use gesso_core::reach::Reach;
use gesso_db::changes::SaveError;
pub(crate) use gesso_db::revisions::Head;
use gesso_db::revisions::{self, Clash};
use gesso_db::together::Written;
use gesso_db::{own_roles, DbError};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Browsers let a background tab call home about once a minute.
const GONE_AFTER: Duration = Duration::from_secs(75);
/// Tabs remembered per page or item. More than this only shortens the list of names.
const MAX_TABS: usize = 64;
const MAX_PAGES: usize = 4096;

pub(crate) struct Tab {
    user: String,
    name: String,
    at: Instant,
    /// Where the cursor is, as the editor names it: a block, or a field of an
    /// item with the paragraph. `None` leaves what was said before.
    place: Option<String>,
}

impl Tab {
    pub(crate) fn new(user: &gesso_db::sessions::SessionUser, name: &str) -> Self {
        Self {
            user: user.user_id.clone(),
            name: name.to_owned(),
            at: Instant::now(),
            place: None,
        }
    }
}

/// page or item id -> tab id -> who.
#[derive(Clone, Default)]
pub(crate) struct Presence(Arc<Mutex<HashMap<String, HashMap<String, Tab>>>>);

#[derive(Debug, Serialize, PartialEq, Eq)]
pub(crate) struct Person {
    name: String,
    /// The same account in another tab or on another device.
    you: bool,
    /// Where this person writes right now. See [`Tab`].
    #[serde(skip_serializing_if = "String::is_empty")]
    place: String,
}

impl Presence {
    /// Note that `tab` is on `page` (or left it) and list everyone else there.
    pub(crate) fn visit(&self, page: &str, tab: &str, me: Option<Tab>, user: &str) -> Vec<Person> {
        let now = Instant::now();
        let mut pages = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if pages.len() >= MAX_PAGES && !pages.contains_key(page) {
            pages.retain(|_, tabs| tabs.values().any(|t| now - t.at < GONE_AFTER));
            if pages.len() >= MAX_PAGES {
                return Vec::new();
            }
        }
        let tabs = pages.entry(page.to_owned()).or_default();
        tabs.retain(|_, t| now.saturating_duration_since(t.at) < GONE_AFTER);
        match me {
            Some(mut me) if tabs.len() < MAX_TABS || tabs.contains_key(tab) => {
                if me.place.is_none() {
                    me.place = tabs.remove(tab).and_then(|old| old.place);
                }
                tabs.insert(tab.to_owned(), me);
            }
            Some(_) => {}
            None => {
                tabs.remove(tab);
            }
        }
        // One entry per person, however many tabs they have. The one they
        // write in says where.
        let mut people: Vec<(&str, Person)> = Vec::new();
        let mut others: Vec<(&String, &Tab)> = tabs.iter().filter(|(id, _)| *id != tab).collect();
        others.sort_by_key(|(id, _)| *id);
        for (_, t) in others {
            let place = t.place.clone().unwrap_or_default();
            match people.iter_mut().find(|(user, _)| *user == t.user) {
                Some((_, known)) if known.place.is_empty() => known.place = place,
                Some(_) => {}
                None => people.push((
                    &t.user,
                    Person {
                        name: t.name.clone(),
                        you: t.user == user,
                        place,
                    },
                )),
            }
        }
        let mut people: Vec<Person> = people.into_iter().map(|(_, p)| p).collect();
        people.sort_by(|a, b| a.name.cmp(&b.name));
        if tabs.is_empty() {
            pages.remove(page);
        }
        people
    }
}

pub(super) fn router() -> Router<AppState> {
    Router::new()
        .route("/pages/{id}/presence", get(presence))
        .route("/items/{id}/presence", get(presence))
}

/// A short id an editor made up: a tab or one save.
pub(crate) fn valid_token(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Visit {
    client: String,
    #[serde(default)]
    leaving: bool,
    /// Where the cursor is. Empty when it is nowhere.
    place: Option<String>,
}

/// The id of a block, or the key of a field with the number of a paragraph.
fn valid_place(place: &str) -> bool {
    place.len() <= 128
        && (place.bytes()).all(|b| b.is_ascii_alphanumeric() || b"-_$./".contains(&b))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Live {
    revision: i64,
    /// Signed-in user, so a tab can tell whose unsent edits it may resend.
    user: String,
    /// Who made the latest draft write, when known.
    edited_by: Option<Person>,
    edited_at: i64,
    /// Everyone else who has this open.
    people: Vec<Person>,
}

impl Live {
    pub(crate) fn new(head: Head, user: &str, people: Vec<Person>) -> Self {
        Self {
            revision: head.revision,
            edited_by: head.user.map(|by| Person {
                you: by == user,
                name: head.name.unwrap_or_else(|| "Former member".into()),
                place: String::new(),
            }),
            user: user.to_owned(),
            edited_at: head.at,
            people,
        }
    }
}

async fn presence(
    State(state): State<AppState>,
    Extension(AuthUser(user)): Extension<AuthUser>,
    Subject(target): Subject,
    Query(visit): Query<Visit>,
) -> Res<Json<Live>> {
    if !valid_token(&visit.client) {
        return Err(ApiError::bad_request("invalid client").into());
    }
    if visit.place.as_deref().is_some_and(|p| !valid_place(p)) {
        return Err(ApiError::bad_request("invalid place").into());
    }
    let (head, name) = revisions::head_for(&state.pool, &target, &user.user_id).await?;
    let me = (!visit.leaving).then(|| Tab {
        place: visit.place,
        ..Tab::new(&user, &name)
    });
    let presence = &state.stream.presence;
    let people = presence.visit(&target.id, &visit.client, me, &user.user_id);
    state.stream.moved();
    Ok(Json(Live::new(head, &user.user_id, people)))
}

/// What a request says about the texts it changes, with the block and the field
/// that each name stands for.
pub(crate) fn written(
    was: &BTreeMap<String, Was>,
    at: impl Fn(&str) -> (String, String),
) -> Vec<Written> {
    let one = |(key, was): (&String, &Was)| {
        let (node, field) = at(key);
        Written {
            node,
            field,
            was: was.clone(),
        }
    };
    was.iter().map(one).collect()
}

/// Turn a refused write into the response the editor resolves: who wrote, what
/// overlaps, and the page or item as it is now.
pub(crate) async fn save_fail(
    pool: &sqlx::SqlitePool,
    target: &Target,
    user_id: &str,
    err: SaveError,
) -> Fail {
    match err {
        SaveError::Db(err) => err.into(),
        SaveError::Clash(clash) => stale(pool, target, user_id, clash).await,
    }
}

async fn reach_of(pool: &sqlx::SqlitePool, user_id: &str) -> Result<Reach, DbError> {
    let mut conn = pool.acquire().await?;
    let rights = own_roles::rights_in(&mut conn, user_id).await?;
    Ok(rights.map_or_else(|| Reach::only(Vec::new()), |rights| rights.reach()))
}

async fn stale(pool: &sqlx::SqlitePool, target: &Target, user_id: &str, clash: Clash) -> Fail {
    let reach = match reach_of(pool, user_id).await {
        Ok(reach) => reach,
        Err(err) => return err.into(),
    };
    let now = match super::draft_body(pool, target, &reach).await {
        Ok(now) => now,
        Err(err) => return err,
    };
    let what = target.kind.as_str();
    let you = clash.by_user.as_deref() == Some(user_id);
    let who = match &clash.by {
        _ if you => format!("You changed this {what} in another tab."),
        Some(name) => format!("{name} changed this {what}."),
        None => format!("Someone else changed this {what}."),
    };
    let who = if clash.differences.is_empty() {
        who
    } else {
        let by = match &clash.by {
            _ if you => "You",
            Some(name) => name,
            None => "Somebody",
        };
        format!("{by} changed this after it was suggested. Compare both before you keep it.")
    };
    let mut body = json!({
        "error": "conflict",
        "message": who,
        "by": clash.by.map(|name| Person { name, you, place: String::new() }),
        "revision": now["revision"],
        "overlaps": clash.overlaps,
    });
    if !clash.differences.is_empty() {
        body["differences"] = json!(clash.differences);
    }
    if !clash.meetings.is_empty() {
        body["meetings"] = json!(clash.meetings);
    }
    body[what] = now;
    Fail::Body(StatusCode::CONFLICT, Box::new(body))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(user: &str) -> Option<Tab> {
        Some(Tab {
            user: user.into(),
            name: user.to_uppercase(),
            at: Instant::now(),
            place: None,
        })
    }

    #[test]
    fn presence_says_where_somebody_writes_until_they_go_elsewhere() {
        let p = Presence::default();
        let at = |place: &str| {
            Some(Tab {
                place: Some(place.into()),
                ..tab("bo").unwrap()
            })
        };
        let place = || p.visit("page", "t1", tab("ana"), "ana")[0].place.clone();
        p.visit("page", "t2", at("body/3"), "bo");
        assert_eq!(place(), "body/3");
        // A tab that only says it is still there, and another one of Bo.
        p.visit("page", "t2", tab("bo"), "bo");
        p.visit("page", "t0", tab("bo"), "bo");
        assert_eq!(place(), "body/3");
        p.visit("page", "t2", at(""), "bo");
        assert_eq!(place(), "");
    }

    #[test]
    fn presence_lists_each_other_person_once_and_forgets_who_left() {
        let p = Presence::default();
        assert!(p.visit("page", "t1", tab("ana"), "ana").is_empty());
        p.visit("page", "t2", tab("ana"), "ana");
        p.visit("page", "t3", tab("bo"), "bo");
        p.visit("page", "t4", tab("bo"), "bo");
        p.visit("other", "t5", tab("cy"), "cy");
        let seen = p.visit("page", "t1", tab("ana"), "ana");
        let seen: Vec<_> = seen.iter().map(|s| (s.name.as_str(), s.you)).collect();
        assert_eq!(seen, [("ANA", true), ("BO", false)]);
        p.visit("page", "t3", None, "bo");
        p.visit("page", "t4", None, "bo");
        assert_eq!(p.visit("page", "t1", tab("ana"), "ana").len(), 1);
    }

    #[test]
    fn presence_drops_silent_tabs() {
        let p = Presence::default();
        let Some(old) = Instant::now().checked_sub(GONE_AFTER * 2) else {
            return;
        };
        p.visit(
            "page",
            "t1",
            Some(Tab {
                at: old,
                ..tab("ana").unwrap()
            }),
            "ana",
        );
        assert!(p.visit("page", "t2", tab("bo"), "bo").is_empty());
    }
}
