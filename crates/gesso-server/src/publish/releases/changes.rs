//! What a release holds beside drafts: another look or menu, a redirect, and
//! something that leaves the site. None of these has a draft, so the release
//! keeps what was put in and carries it out when it goes online.

use crate::appearance::{self, Appearance};
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::content::parts::check_unused;
use crate::http::wire::{Fail, Res};
use crate::http::{ApiError, AppState};
use crate::subject::Facts;
use gesso_core::content::address::Source;
use gesso_core::content::{Target, TargetKind};
use gesso_core::roles::{Access, Permission};
use gesso_db::releases::{Entry, New};
use gesso_db::{addresses, audit, published, redirects, standing, targets, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;

pub(super) const LOOK: &str = "appearance.update";
pub(super) const REDIRECT: &str = "redirect.create";
pub(super) const UNPUBLISH: &str = "unpublish";

/// What somebody puts in.
#[derive(Deserialize)]
#[serde(tag = "kind", deny_unknown_fields)]
pub(super) enum Change {
    /// The whole document of the look, with what should be another.
    #[serde(rename = "appearance.update")]
    Look { document: Box<Appearance> },
    /// An old address, and the page or item it should lead to.
    #[serde(rename = "redirect.create")]
    Redirect { from: String, to: String },
    /// A page or an item that visitors should not see any more.
    #[serde(rename = "unpublish")]
    Unpublish { id: String },
}

/// The look before and after, as its document.
#[derive(Serialize, Deserialize)]
struct Look {
    before: Map<String, Value>,
    after: Map<String, Value>,
}

#[derive(Serialize, Deserialize)]
struct Lead {
    from: String,
    to: Target,
}

fn map_of(look: &Appearance) -> Map<String, Value> {
    json!(look).as_object().cloned().unwrap_or_default()
}

/// The parts of the look that `after` has another value for. Code from other
/// services is none of them: only an owner changes it, and at once.
fn moved(before: &Map<String, Value>, after: &Map<String, Value>) -> Vec<String> {
    let mut names: Vec<String> = before
        .keys()
        .chain(after.keys())
        .filter(|key| !matches!(key.as_str(), "revision" | "code"))
        .filter(|key| before.get(*key) != after.get(*key))
        .cloned()
        .collect();
    names.sort();
    names.dedup();
    names
}

fn put(into: &mut Map<String, Value>, from: &Map<String, Value>, key: &str) {
    match from.get(key) {
        Some(value) => drop(into.insert(key.to_owned(), value.clone())),
        None => drop(into.remove(key)),
    }
}

fn read(document: Map<String, Value>) -> Result<Appearance, DbError> {
    Ok(serde_json::from_value(Value::Object(document))?)
}

/// The look as it is now, with the parts that this change is about. `None` when
/// somebody else changed one of these since.
fn rebased(now: &Appearance, change: &Look) -> Result<Option<Appearance>, DbError> {
    let current = map_of(now);
    let mut next = current.clone();
    for key in moved(&change.before, &change.after) {
        if current.get(&key) == change.after.get(&key) {
            continue;
        }
        if current.get(&key) != change.before.get(&key) {
            return Ok(None);
        }
        put(&mut next, &change.after, &key);
    }
    Ok(Some(read(next)?))
}

/// Something that has to be fetched before the transaction begins.
pub(super) async fn prepare(
    state: &AppState,
    user: &AuthUser,
    site: &str,
    change: &mut Change,
) -> Res<()> {
    if let Change::Look { document } = change {
        appearance::prepare(state, user, site, document).await?;
    }
    Ok(())
}

/// Put a change into a release, once it was seen to work.
pub(super) async fn add_in(
    conn: &mut SqliteConnection,
    user: &AuthUser,
    (site, release): (&str, &str),
    held: &[Entry],
    change: Change,
) -> Res<()> {
    let (kind, target_id, title, payload) = match change {
        Change::Look { document } => {
            let now = appearance::load_in(conn, site).await?;
            let mut look = Look {
                before: map_of(&now),
                after: map_of(&document),
            };
            if moved(&look.before, &look.after).is_empty() {
                return Err(
                    ApiError::unprocessable("This change does not change anything.").into(),
                );
            }
            // One release has one look. What was put in before stays, where
            // this one says nothing about it.
            if let Some(old) = held.iter().find(|entry| entry.kind == LOOK) {
                let old: Look = old.change()?;
                let mine = moved(&look.before, &look.after);
                for key in moved(&old.before, &old.after) {
                    if !mine.contains(&key) {
                        put(&mut look.after, &old.after, &key);
                    }
                }
            }
            let menu = moved(&look.before, &look.after)
                .iter()
                .all(|key| key == "links");
            let title = if menu {
                "The menu"
            } else {
                "The look of the site"
            };
            (LOOK, site.to_owned(), title.to_owned(), json!(look))
        }
        Change::Redirect { from, to } => {
            let source = Source::parse(&from).map_err(|why| Fail::field("from", why))?;
            let gone = || Fail::field("to", "Choose a page or an item of this site.");
            let to = targets::find_in(conn, &to).await?.ok_or_else(gone)?;
            let info = targets::info_in(conn, &to).await?.ok_or_else(gone)?;
            if info.site_id != site || info.deleted {
                return Err(gone());
            }
            let from = source.text();
            let title = format!("/{from} → {}", info.title);
            // The address names the entry: it leads to one place only.
            (REDIRECT, from.clone(), title, json!(Lead { from, to }))
        }
        Change::Unpublish { id } => {
            let gone = || Fail::field("id", "Visitors do not see this.");
            let target = targets::find_in(conn, &id).await?.ok_or_else(gone)?;
            let info = targets::info_in(conn, &target).await?.ok_or_else(gone)?;
            if info.site_id != site || info.deleted || !info.published {
                return Err(gone());
            }
            if held
                .iter()
                .any(|entry| entry.draft().as_ref() == Some(&target))
            {
                let message = "The release publishes this already. Take it out first.";
                return Err(Fail::field("id", message));
            }
            (UNPUBLISH, id, info.title, json!(target))
        }
    };
    let entry = Entry {
        id: String::new(),
        release_id: release.to_owned(),
        kind: kind.to_owned(),
        target_id,
        title,
        payload: Some(payload.to_string()),
        base: None,
        added_by: Some(user.0.user_id.clone()),
        added_at: 0,
        version: None,
        was_public: false,
        undo: None,
    };
    user.require(permission(&entry))?;
    gesso_db::releases::add_in(
        conn,
        release,
        New {
            kind,
            target_id: &entry.target_id,
            title: &entry.title,
            payload: Some(&payload),
            base: None,
            by: &user.0.user_id,
        },
    )
    .await?;
    Ok(())
}

/// What somebody needs to put this online.
pub(super) fn permission(entry: &Entry) -> Permission {
    if entry.kind != LOOK {
        return Permission::Publish;
    }
    let menu = |look: Look| {
        moved(&look.before, &look.after)
            .iter()
            .all(|key| key == "links")
    };
    match entry.change::<Look>().map(menu) {
        Ok(true) => appearance::MENU,
        _ => Permission::ManageAppearance,
    }
}

pub(super) fn allowed(entry: &Entry, access: Access) -> bool {
    access.can(Permission::Publish) && access.can(permission(entry))
}

/// What of the look is another, for the screen.
pub(super) fn details(entry: &Entry) -> Result<Value, DbError> {
    Ok(match entry.kind.as_str() {
        LOOK => {
            let look: Look = entry.change()?;
            let parts = moved(&look.before, &look.after);
            let of = |side: &Map<String, Value>| {
                let mut only = Map::new();
                parts.iter().for_each(|key| put(&mut only, side, key));
                only
            };
            json!({ "parts": parts, "before": of(&look.before), "after": of(&look.after) })
        }
        REDIRECT => {
            let lead: Lead = entry.change()?;
            json!({ "from": format!("/{}", lead.from), "to": lead.to.id })
        }
        _ => Value::Null,
    })
}

/// Carry it out. Returns what the way back needs.
pub(super) async fn apply_in(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    site: &str,
    entry: &Entry,
) -> Res<(Option<String>, Value)> {
    match entry.kind.as_str() {
        LOOK => {
            let look: Look = entry.change()?;
            let now = appearance::load_in(conn, site).await?;
            let Some(next) = rebased(&now, &look)? else {
                return Err(ApiError::conflict(
                    "Somebody changed the look of the site since this was put into the release. Take it out and put it in again.",
                )
                .into());
            };
            let before = map_of(&now);
            let done = appearance::write_in(conn, actor, site, next).await?;
            let after = map_of(&done);
            Ok((None, json!(Look { before, after })))
        }
        REDIRECT => {
            let lead: Lead = entry.change()?;
            let source = Source::parse(&lead.from).map_err(|why| Fail::field("from", why))?;
            let way = addresses::source_in_the_way_past(conn, site, &source, &lead.to, &[]).await?;
            let led = match &way {
                Some(way) if way.kind == "redirect" => {
                    addresses::led_from(conn, site, &source, &[]).await?
                }
                Some(way) => return Err(Fail::field("from", way.message())),
                None => None,
            };
            redirects::add_in(conn, site, &lead.from, &lead.to).await?;
            let (me, detail) = (Some(actor.user), entry.title.as_str());
            audit::record(&mut *conn, REDIRECT, me, Some(site), actor.ip, Some(detail)).await?;
            Ok((None, json!(led)))
        }
        _ => {
            let target: Target = entry.change()?;
            check_unused(conn, &target).await?;
            let now = standing::of(conn, &target).await?.unwrap_or_default();
            if !now.public {
                return Err(ApiError::conflict("Visitors do not see this any more.").into());
            }
            let version = published::live_version_in(conn, &target).await?;
            super::super::take_down(conn, state, actor, &target).await?;
            Ok((version, Value::Null))
        }
    }
}

/// Take it back, when nobody has changed the same since.
pub(super) async fn undo_in(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    site: &str,
    entry: &Entry,
) -> Res<()> {
    match entry.kind.as_str() {
        LOOK => {
            let did: Look = entry.before()?;
            let now = appearance::load_in(conn, site).await?;
            let back = Look {
                before: did.after,
                after: did.before.clone(),
            };
            let Some(next) = rebased(&now, &back)? else {
                return Err(ApiError::conflict(
                    "Somebody changed the look of the site since. Change it back there.",
                )
                .into());
            };
            let next = now.back_to(conn, site, next).await?;
            appearance::write_in(conn, actor, site, next).await?;
        }
        REDIRECT => {
            let lead: Lead = entry.change()?;
            let led: Option<Target> = entry.before()?;
            if redirects::delete_in(conn, site, &lead.from, &lead.to.id).await? {
                if let Some(led) = led {
                    redirects::add_in(conn, site, &lead.from, &led).await?;
                }
                let (me, detail) = (Some(actor.user), entry.title.as_str());
                let event = "redirect.delete";
                audit::record(&mut *conn, event, me, Some(site), actor.ip, Some(detail)).await?;
            }
        }
        _ => {
            let target: Target = entry.change()?;
            let now = standing::of(conn, &target).await?.unwrap_or_default();
            // Somebody published it again already.
            if let (false, Some(version)) = (now.public, &entry.version) {
                published::show_again_in(conn, &target, version, Some(actor.user)).await?;
                let event = target.event("put_back");
                let me = Some(actor.user);
                audit::record(&mut *conn, &event, me, Some(&target.id), actor.ip, None).await?;
                let about = Facts::of(conn, &target).await?;
                let before = match target.kind {
                    TargetKind::Item => gesso_db::items::get_in(conn, &target.id).await?,
                    TargetKind::Page => None,
                };
                let event = super::super::live_event(conn, &about, before.as_ref()).await?;
                crate::webhooks::queue_in(conn, &event).await?;
            }
        }
    }
    Ok(())
}
