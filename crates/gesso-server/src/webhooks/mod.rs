//! SSRF-safe, HMAC-signed outbound webhooks.

pub(crate) mod crypto;
mod deliver;
mod routes;
pub(crate) mod ssrf;

#[cfg(test)]
mod tests;

use crate::http::AppState;
use serde_json::{json, Value};
use tokio::sync::mpsc;

/// Events waiting to dispatch. Further `emit` calls are dropped.
pub(crate) const QUEUE_CAP: usize = 32;

pub const EVENTS: &[&str] = &[
    "page.published",
    "page.unpublished",
    "form.submitted",
    "content.updated",
];

pub use routes::router;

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
        data: Value,
    },
    ContentUpdated {
        kind: String,
        id: String,
        collection_id: Option<String>,
        site_id: Option<String>,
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
            Self::Test => "webhook.test",
        }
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
            Self::FormSubmitted { form_id, data } => json!({
                "formId": form_id,
                "data": data,
            }),
            Self::ContentUpdated {
                kind,
                id,
                collection_id,
                site_id,
            } => json!({
                "kind": kind,
                "id": id,
                "collectionId": collection_id,
                "siteId": site_id,
            }),
            Self::Test => json!({ "ok": true }),
        }
    }
}

/// Fire-and-forget delivery to every enabled webhook subscribed to `event`.
pub fn emit(state: &AppState, event: Event) {
    if !try_enqueue(&state.webhook_tx, event) {
        tracing::warn!("webhook queue is full; dropping event");
    }
}

pub(crate) fn try_enqueue(tx: &mpsc::Sender<Event>, event: Event) -> bool {
    tx.try_send(event).is_ok()
}

/// Drain `rx` sequentially. `state` must not hold the live sender, or the
/// worker would keep the channel open after callers drop.
pub(crate) fn spawn_worker(mut state: AppState, mut rx: mpsc::Receiver<Event>) {
    let (orphan_tx, orphan_rx) = mpsc::channel(1);
    drop(orphan_rx);
    state.webhook_tx = orphan_tx;
    tokio::spawn(async move {
        while let Some(event) = rx.recv().await {
            if let Err(err) = deliver::dispatch(&state, event).await {
                tracing::warn!(error = %err, "webhook dispatch failed");
            }
        }
    });
}
