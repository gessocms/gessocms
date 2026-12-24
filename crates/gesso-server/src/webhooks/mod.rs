//! SSRF-safe, HMAC-signed outbound webhooks.
//!
//! An event becomes one stored delivery per subscribed webhook, ideally in the
//! transaction that made the change ([`queue_in`]). A worker sends due
//! deliveries, one at a time per webhook, and retries for several hours. A slow
//! receiver holds up only itself, and a restart loses nothing.

pub(crate) mod address;
pub(crate) mod crypto;
pub(crate) mod deliver;
mod message;
mod routes;
pub(crate) mod ssrf;

#[cfg(test)]
mod tests;

use crate::http::AppState;
use gesso_db::webhooks::{Format, NewDelivery};
use gesso_db::DbError;
use serde_json::{json, Value};
use sqlx::SqliteConnection;

pub(crate) use deliver::{spawn_worker, Lifeline};
pub use routes::router;

/// Every event a webhook can subscribe to.
pub const EVENTS: &[&str] = &[
    "page.published",
    "page.unpublished",
    "page.trashed",
    "page.restored",
    "page.deleted",
    "item.created",
    "item.updated",
    "item.published",
    "item.unpublished",
    "item.trashed",
    "item.restored",
    "item.deleted",
    "content.updated",
    "appearance.updated",
    "form.submitted",
    "review.submitted",
    "review.approved",
    "review.changes_requested",
    "review.declined",
    "review.withdrawn",
    "comment.created",
    "comment.resolved",
    "comment.reopened",
    "schedule.created",
    "schedule.cancelled",
    "schedule.stale",
    "schedule.failed",
];

/// Largest body sent. Larger events are logged as failed.
const MAX_PAYLOAD: usize = 1024 * 1024;

/// What happened to a collection item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemAction {
    Created,
    /// Its draft changed.
    Updated,
    Published,
    Unpublished,
    Trashed,
    Restored,
    Deleted,
}

impl ItemAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Updated => "updated",
            Self::Published => "published",
            Self::Unpublished => "unpublished",
            Self::Trashed => "trashed",
            Self::Restored => "restored",
            Self::Deleted => "deleted",
        }
    }
}

/// An event that subscribed webhooks should receive.
#[derive(Debug, Clone)]
pub enum Event {
    PagePublished {
        page_id: String,
        site_id: String,
        slug: String,
        title: String,
    },
    PageUnpublished {
        page_id: String,
        site_id: String,
    },
    FormSubmitted {
        form_id: String,
        site_id: String,
        title: String,
        submission_id: i64,
        /// Answers in field order.
        data: Value,
        /// The same answers with their labels.
        fields: Value,
    },
    /// A draft or shared content changed. Items use [`Event::ItemChanged`].
    ContentUpdated {
        kind: String,
        id: String,
        collection_id: Option<String>,
        site_id: Option<String>,
    },
    ItemChanged {
        action: ItemAction,
        id: String,
        collection_id: String,
        site_id: String,
        slug: String,
        title: String,
        status: String,
        /// Names of the changed fields, plus `slug` and `status`.
        changed: Vec<String>,
    },
    /// Any other event in [`EVENTS`], with its data.
    Named {
        name: &'static str,
        data: Value,
    },
    /// Manual ping from Settings. Not a subscription filter.
    Test,
}

impl Event {
    pub fn name(&self) -> &'static str {
        match self {
            Self::PagePublished { .. } => "page.published",
            Self::PageUnpublished { .. } => "page.unpublished",
            Self::FormSubmitted { .. } => "form.submitted",
            Self::ContentUpdated { .. } => "content.updated",
            Self::ItemChanged { action, .. } => match action {
                ItemAction::Created => "item.created",
                ItemAction::Updated => "item.updated",
                ItemAction::Published => "item.published",
                ItemAction::Unpublished => "item.unpublished",
                ItemAction::Trashed => "item.trashed",
                ItemAction::Restored => "item.restored",
                ItemAction::Deleted => "item.deleted",
            },
            Self::Named { name, .. } => name,
            Self::Test => "webhook.test",
        }
    }

    /// Older names for what this event says. Items had no draft and no trash
    /// once, and `content.updated` covered them before that.
    fn older_names(&self) -> &'static [&'static str] {
        let Self::ItemChanged { action, status, .. } = self else {
            return &[];
        };
        match action {
            ItemAction::Created if status == "published" => &["item.published", "content.updated"],
            ItemAction::Published | ItemAction::Unpublished | ItemAction::Restored => {
                &["item.updated", "content.updated"]
            }
            ItemAction::Trashed => &["item.deleted", "content.updated"],
            _ => &["content.updated"],
        }
    }

    /// The name this event has for a webhook with these subscriptions. A hook
    /// gets each change once, under the closest name.
    fn name_for(&self, subscribed: &[String]) -> Option<&'static str> {
        std::iter::once(self.name())
            .chain(self.older_names().iter().copied())
            .find(|name| subscribed.iter().any(|event| event == name))
    }

    pub fn data(&self) -> Value {
        match self {
            Self::PagePublished {
                page_id,
                site_id,
                slug,
                title,
            } => json!({
                "pageId": page_id,
                "siteId": site_id,
                "slug": slug,
                "title": title,
            }),
            Self::PageUnpublished { page_id, site_id } => json!({
                "pageId": page_id,
                "siteId": site_id,
            }),
            Self::FormSubmitted {
                form_id,
                site_id,
                title,
                submission_id,
                data,
                fields,
            } => json!({
                "formId": form_id,
                "siteId": site_id,
                "title": title,
                "submissionId": submission_id,
                "data": data,
                "fields": fields,
            }),
            Self::ContentUpdated {
                kind,
                id,
                collection_id,
                site_id,
            } => json!({
                "action": "updated",
                "kind": kind,
                "id": id,
                "collectionId": collection_id,
                "siteId": site_id,
            }),
            Self::ItemChanged {
                action,
                id,
                collection_id,
                site_id,
                slug,
                title,
                status,
                changed,
            } => json!({
                "action": action.as_str(),
                "kind": "item",
                "id": id,
                "collectionId": collection_id,
                "siteId": site_id,
                "slug": slug,
                "title": title,
                "status": status,
                "changed": changed,
            }),
            Self::Named { data, .. } => data.clone(),
            Self::Test => json!({ "ok": true }),
        }
    }

    /// The body of one delivery in the shape its receiver takes.
    async fn body(
        &self,
        conn: &mut SqliteConnection,
        format: Format,
        delivery: &str,
        name: &str,
    ) -> Result<String, DbError> {
        let message = message::body(conn, format, self, name).await?;
        Ok(message.unwrap_or_else(|| self.payload(delivery, name)))
    }

    /// The body for programs. A redelivery repeats it, id included, so a
    /// receiver can ignore what it already handled.
    fn payload(&self, delivery: &str, name: &str) -> String {
        json!({
            "id": delivery,
            "event": name,
            "at": gesso_db::now_ms(),
            "data": self.data(),
        })
        .to_string()
    }
}

/// How long a publish can be taken back before anybody outside hears of it.
pub(crate) const HOLD_MS: i64 = 30_000;

/// What waits with the notices about a published version.
#[derive(Clone, Copy)]
pub(crate) struct Hold<'a> {
    pub version: &'a str,
    pub until: i64,
}

/// Queue `event` for every enabled webhook subscribed to it, in the caller's
/// transaction: either both the change and its deliveries are stored, or
/// neither. The end of the [`gesso_db::turn`] that stores them wakes the worker,
/// so nobody has to call [`wake`]. It finds rows that were written without a
/// turn when it looks at the next full minute.
pub async fn queue_in(conn: &mut SqliteConnection, event: &Event) -> Result<(), DbError> {
    queue_held_in(conn, event, None).await
}

/// [`queue_in`], but nothing leaves before `hold` ends, and until then
/// [`gesso_db::webhooks::call_off_in`] takes it back.
pub(crate) async fn queue_held_in(
    conn: &mut SqliteConnection,
    event: &Event,
    hold: Option<Hold<'_>>,
) -> Result<(), DbError> {
    for hook in gesso_db::webhooks::subscriptions(conn).await? {
        let Some(name) = event.name_for(&hook.events) else {
            continue;
        };
        let id = gesso_core::content::new_id();
        let payload = event.body(conn, hook.format, &id, name).await?;
        let hook = hook.id;
        if payload.len() > MAX_PAYLOAD {
            tracing::error!(webhook_id = %hook, event = name, "webhook payload is too large");
            continue;
        }
        gesso_db::webhooks::enqueue(
            conn,
            NewDelivery {
                id: &id,
                webhook_id: &hook,
                event: name,
                payload: &payload,
                due: hold.map_or_else(gesso_db::now_ms, |hold| hold.until),
                redelivery_of: None,
                held_for: hold.map(|hold| hold.version),
            },
        )
        .await?;
    }
    Ok(())
}

/// Have the worker look for something to send. It does so by itself when a
/// delivery is stored.
pub fn wake(state: &AppState) {
    state.webhook_wake.ring();
}

/// Queue an event for a change that is already committed. Use [`queue_in`]
/// where the change still has its transaction.
pub fn emit(state: &AppState, event: Event) {
    let state = state.clone();
    tokio::spawn(async move {
        let stored = async {
            let mut tx = gesso_db::begin_immediate(&state.pool).await?;
            queue_in(&mut tx, &event).await?;
            tx.commit().await.map_err(DbError::from)
        };
        match stored.await {
            Ok(()) => wake(&state),
            Err(error) => {
                tracing::error!(%error, event = event.name(), "webhook event was not stored");
            }
        }
    });
}
