//! Writes to collection items and schema that also record who did it and tell
//! the webhooks, all in the caller's transaction. The editor routes and an
//! approved review request share them.

use crate::auth::AuthUser;
use crate::http::wire::{Fail, Res};
use crate::http::{ApiError, AppState};
use crate::policy::Bypass;
use crate::publish::{Cleared, Shown as Told};
use crate::webhooks::{queue_in, Event, ItemAction};
use gesso_core::changes::{ChangeSource, Patch};
use gesso_core::content::{Collection, Field, Item, ItemStatus, OnSite, Shape, Target};
use gesso_db::changes::{self, NewChange, SaveError, Saved};
use gesso_db::published::Approval;
use gesso_db::revisions::Base;
use gesso_db::rights::{Because, Right};
use gesso_db::versions::Went;
use gesso_db::{approvals, audit, collections, items, pending, targets, usage, DbError};
use serde_json::{json, Value};
use sqlx::SqliteConnection;

/// Who writes, and from where.
#[derive(Clone, Copy)]
pub(crate) struct Actor<'a> {
    pub user: &'a str,
    pub ip: Option<&'a str>,
}

impl<'a> Actor<'a> {
    pub fn of(user: &'a AuthUser, ip: &'a str) -> Self {
        Self {
            user: &user.0.user_id,
            ip: Some(ip),
        }
    }
}

/// Names of the fields that differ, plus `slug`, `status` and `seo`.
pub(crate) fn changed(before: Option<&Item>, after: &Item) -> Vec<String> {
    let Some(before) = before else {
        return after.data.keys().cloned().collect();
    };
    let mut names: Vec<String> = after
        .data
        .iter()
        .filter(|(key, value)| before.data.get(*key) != Some(value))
        .map(|(key, _)| key.clone())
        .chain(
            before
                .data
                .keys()
                .filter(|key| !after.data.contains_key(*key))
                .cloned(),
        )
        .collect();
    if before.slug != after.slug {
        names.push("slug".into());
    }
    if before.status != after.status {
        names.push("status".into());
    }
    if before.seo != after.seo {
        names.push("seo".into());
    }
    names.sort();
    names
}

/// What differs for visitors between the live version in `before` and the one
/// in `after`.
pub(crate) fn changed_live(before: &Item, after: &Item) -> Vec<String> {
    let old = before.live.as_ref().map(|live| Item {
        slug: live.slug.clone(),
        data: live.data.clone(),
        seo: live.seo.clone(),
        ..before.clone()
    });
    changed(old.as_ref(), after)
}

/// `title` is what the item is called, which its slug does not say.
pub(crate) fn event(
    action: ItemAction,
    item: &Item,
    title: &str,
    site_id: &str,
    changed: Vec<String>,
) -> Event {
    Event::ItemChanged {
        action,
        id: item.id.clone(),
        collection_id: item.collection_id.clone(),
        site_id: site_id.to_owned(),
        slug: item.slug.clone(),
        title: title.to_owned(),
        status: item.status.as_str().into(),
        changed,
    }
}

pub(crate) async fn site_of(
    conn: &mut SqliteConnection,
    collection: &str,
) -> Result<String, DbError> {
    collections::get_in(conn, collection)
        .await?
        .map(|c| c.site_id)
        .ok_or(DbError::NotFound)
}

async fn collection_of(conn: &mut SqliteConnection, item: &Item) -> Result<Collection, DbError> {
    let collection = collections::get_in(conn, &item.collection_id).await?;
    collection.ok_or(DbError::NotFound)
}

/// The caller has checked that this person may publish an item that comes
/// published.
pub(crate) async fn create_item(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    mut item: Item,
) -> Result<Item, DbError> {
    item.created_by.get_or_insert_with(|| actor.user.to_owned());
    // Published on a day that is still to come: it is planned for that day.
    let later = item
        .planned_date()
        .filter(|_| item.status == ItemStatus::Published);
    if later.is_some() {
        item.status = ItemStatus::Draft;
    }
    let item = items::create_in(conn, item).await?;
    if item.status != ItemStatus::Published {
        let writer = item.created_by.as_deref().unwrap_or(actor.user);
        pending::made_of_words_in(conn, &Target::item(&item.id), writer).await?;
    }
    audit::record(
        &mut *conn,
        "item.create",
        Some(actor.user),
        Some(&item.id),
        actor.ip,
        Some(item.status.as_str()),
    )
    .await?;
    let collection = collection_of(conn, &item).await?;
    let site_id = &collection.site_id;
    if item.status == ItemStatus::Published {
        let target = Target::item(&item.id);
        let went = Went {
            by: Some(actor.user),
            now: true,
            ..Went::default()
        };
        gesso_db::versions::keep_live_in(conn, site_id, &target, went).await?;
    }
    let (title, changed) = (item.title(&collection), changed(None, &item));
    let event = event(ItemAction::Created, &item, &title, site_id, changed);
    queue_in(conn, &event).await?;
    if let Some(day) = later {
        let target = Target::item(&item.id);
        let approval = match approvals::check(conn, &target).await {
            Ok(()) => Approval::Required,
            Err(DbError::ApprovalRequired) => Approval::Bypassed,
            Err(err) => return Err(err),
        };
        let admitted = (approval, Cleared::own());
        crate::publish::plan_in(conn, state, actor, &target, admitted, day).await?;
    }
    Ok(item)
}

/// Bring the draft of an item to `next` and record it like any other change,
/// so it can be compared, merged and undone.
pub(crate) async fn save_item(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    before: &Item,
    patch: Patch,
    base: Base<'_>,
) -> Result<(Item, Saved), SaveError> {
    let (after, saved, names) = store(conn, actor, before, patch, base).await?;
    if !names.is_empty() {
        let collection = collection_of(conn, &after).await?;
        let title = after.title(&collection);
        let event = event(
            ItemAction::Updated,
            &after,
            &title,
            &collection.site_id,
            names,
        );
        queue_in(conn, &event).await?;
    }
    Ok((after, saved))
}

/// [`save_item`] without the event. Returns the names of what changed.
async fn store(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    before: &Item,
    patch: Patch,
    base: Base<'_>,
) -> Result<(Item, Saved, Vec<String>), SaveError> {
    let site_id = site_of(conn, &before.collection_id).await?;
    let new = NewChange {
        site_id: &site_id,
        target: &Target::item(&before.id),
        source: ChangeSource::User,
        patch,
        built: &[],
        created_by: Some(actor.user),
        ip: actor.ip,
        keep: true,
        right: Right::Allowed(Because::NoLook),
    };
    let saved = changes::save_in(conn, new, base).await?;
    let after = items::get_in(conn, &before.id)
        .await?
        .ok_or(DbError::NotFound)?;
    let names = changed(Some(before), &after);
    Ok((after, saved, names))
}

/// Write a whole item as API clients and review requests send it: the draft,
/// signed by `writer`, and by `status` whether it is live. An item that is live
/// shows the new content at once. The caller has checked that this is allowed.
/// `told` is who sends it; nobody for a request that was reviewed.
pub(crate) async fn put_item(
    conn: &mut SqliteConnection,
    state: &AppState,
    actor: Actor<'_>,
    writer: &str,
    next: &Item,
    approval: Approval,
    told: Option<&Told<'_>>,
) -> Res<Item> {
    let before = items::get_in(conn, &next.id)
        .await?
        .ok_or(DbError::NotFound)?;
    let patch = before.patch_to(next);
    // One event says it all: a save that goes live, or down, is not told twice.
    let quiet = next.status == ItemStatus::Published || before.status == ItemStatus::Published;
    if !patch.is_empty() {
        let writer = Actor {
            user: writer,
            ..actor
        };
        let saved = if quiet {
            store(conn, writer, &before, patch, Base::default())
                .await
                .map(drop)
        } else {
            save_item(conn, writer, &before, patch, Base::default())
                .await
                .map(drop)
        };
        match saved {
            Ok(()) => {}
            Err(SaveError::Db(err)) => return Err(err.into()),
            // Without a base there is nothing to compare with.
            Err(SaveError::Clash(_)) => return Err(DbError::Conflict.into()),
        }
    }
    let target = Target::item(&next.id);
    match (next.status, before.status) {
        (ItemStatus::Published, _) => {
            let cleared = match told {
                Some(told) => told.clear(conn, false).await?,
                None => Cleared::own(),
            };
            crate::publish::go_live(conn, state, actor, &target, (approval, cleared)).await?;
        }
        (ItemStatus::Draft, ItemStatus::Published) => {
            crate::publish::take_down(conn, state, actor, &target).await?;
        }
        _ => {}
    }
    let after = items::get_in(conn, &next.id).await?;
    Ok(after.ok_or(DbError::NotFound)?)
}

/// Refuse to delete a collection that something still lists.
pub(crate) async fn check_unused(conn: &mut SqliteConnection, collection: &Collection) -> Res<()> {
    let target = usage::Target::Collection {
        site: &collection.site_id,
        slug: &collection.slug,
    };
    let used = usage::find(conn, target).await?;
    if used.is_empty() {
        return Ok(());
    }
    let places = used.summary();
    let message = format!("This content type is still used in {places}. Remove it there first.");
    Err(Fail::in_use(message, &used))
}

/// Whether the collection holds anything visitors can see.
pub(crate) async fn has_live_items(
    conn: &mut SqliteConnection,
    collection: &str,
) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM items
                        WHERE collection_id = ? AND published_at IS NOT NULL)",
    )
    .bind(collection)
    .fetch_one(conn)
    .await?)
}

/// What visitors have of a collection. Taken before a change to the
/// collection or its fields, it says afterwards what the change means to them.
#[derive(Default)]
pub(crate) struct Shown {
    on_site: OnSite,
    face: Option<String>,
}

impl Shown {
    pub(crate) async fn of(conn: &mut SqliteConnection, id: &str) -> Result<Self, DbError> {
        let Some(collection) = collections::get_in(conn, id).await? else {
            return Ok(Self::default());
        };
        let template = match &collection.template_page_id {
            Some(page) => targets::info_in(conn, &Target::page(page)).await?,
            None => None,
        };
        let designed = collection.route.is_none() || template.is_some_and(|page| page.published);
        let on_site = match (has_live_items(conn, id).await?, designed) {
            (false, _) => OnSite::NoItems,
            (true, true) => OnSite::Items,
            (true, false) => OnSite::BuiltIn,
        };
        let fields = collections::list_fields_on(conn, id).await?;
        let face = Shape { collection, fields }.face(on_site);
        Ok(Self { on_site, face })
    }

    /// Whether the site has to be published because of what the transaction
    /// did. What is live only changes with approval, if the site asks for it;
    /// a collection without live items can be set up without, because the
    /// publisher leaves its feed out until it has one.
    pub(crate) async fn changed(
        self,
        conn: &mut SqliteConnection,
        by: (&AuthUser, &Bypass),
        about: &Collection,
        action: &str,
    ) -> Res<bool> {
        let changed = self.differs(conn, about).await?;
        if changed {
            let mut noted = false;
            self.admit(conn, by, about, action, &mut noted).await?;
        }
        Ok(changed)
    }

    /// Whether visitors have something else of the collection now.
    pub(crate) async fn differs(
        &self,
        conn: &mut SqliteConnection,
        about: &Collection,
    ) -> Result<bool, DbError> {
        Ok(Self::of(conn, &about.id).await?.face != self.face)
    }

    /// Whether they may get it. See [`Bypass::live_piece`] for `noted`.
    pub(crate) async fn admit(
        &self,
        conn: &mut SqliteConnection,
        (user, bypass): (&AuthUser, &Bypass),
        about: &Collection,
        action: &str,
        noted: &mut bool,
    ) -> Result<(), ApiError> {
        if self.on_site == OnSite::NoItems {
            return Ok(());
        }
        let (site, id) = (&about.site_id, &about.id);
        bypass.live_piece(conn, user, site, id, action, noted).await
    }
}

pub(crate) async fn delete_collection(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    id: &str,
) -> Result<(), DbError> {
    let items: i64 = sqlx::query_scalar("SELECT count(*) FROM items WHERE collection_id = ?")
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    audit::record(
        &mut *conn,
        "collection.delete",
        Some(actor.user),
        Some(id),
        actor.ip,
        Some(&format!("{items} items")),
    )
    .await?;
    collections::delete_in(conn, id).await
}

pub(crate) async fn delete_field(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    id: &str,
) -> Result<(), DbError> {
    end_field(conn, actor, id, None).await
}

/// Delete a field with the values that are left. `begun` is the row of the log
/// from [`field_part`], if values were taken out before.
pub(crate) async fn end_field(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    id: &str,
    begun: Option<i64>,
) -> Result<(), DbError> {
    let field = collections::get_field_in(conn, id)
        .await?
        .ok_or(DbError::NotFound)?;
    collections::delete_field_in(conn, id).await?;
    let event = "field.delete";
    note_field(conn, actor, &field, begun, event, &field.key).await?;
    Ok(())
}

/// Say in the log that a field is being deleted, and that `items` have no value
/// for it any more.
pub(crate) async fn field_part(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    field: &Field,
    begun: Option<i64>,
    items: usize,
) -> Result<i64, DbError> {
    let detail = format!("{}, {}", field.key, audit::counted(items, "item"));
    note_field(conn, actor, field, begun, "field.deleting", &detail).await
}

async fn note_field(
    conn: &mut SqliteConnection,
    actor: Actor<'_>,
    field: &Field,
    row: Option<i64>,
    event: &str,
    detail: &str,
) -> Result<i64, DbError> {
    let (user, about) = (Some(actor.user), Some(field.collection_id.as_str()));
    audit::record_piece(conn, row, event, user, about, actor.ip, detail).await
}

/// The parts of an item that a review compares.
pub(crate) fn snapshot(item: &Item) -> Value {
    let mut out = json!({
        "collectionId": item.collection_id,
        "slug": item.slug,
        "status": item.status.as_str(),
        "data": item.data,
    });
    // Left out when empty: requests made before items had them stay valid.
    if !item.seo.is_empty() {
        out["seo"] = json!(item.seo);
    }
    out
}

/// [`snapshot`] of what visitors see, or of the draft when it is not live.
pub(crate) fn live_snapshot(item: &Item) -> Value {
    let mut item = item.clone();
    if let Some(live) = item.live.take() {
        (item.slug, item.data, item.seo) = (live.slug, live.data, live.seo);
    }
    snapshot(&item)
}
