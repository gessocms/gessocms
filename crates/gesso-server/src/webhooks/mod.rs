//! SSRF-safe, HMAC-signed outbound webhooks.

mod crypto;
mod deliver;
mod routes;
mod ssrf;

#[cfg(test)]
mod tests;

use crate::http::AppState;
use serde_json::{json, Value};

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
}

impl Event {
    pub fn name(&self) -> &'static str {
        match self {
            Self::PagePublished { .. } => "page.published",
            Self::PageUnpublished { .. } => "page.unpublished",
            Self::FormSubmitted { .. } => "form.submitted",
            Self::ContentUpdated { .. } => "content.updated",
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
        }
    }
}

/// Fire-and-forget delivery to every enabled webhook subscribed to `event`.
pub fn emit(state: &AppState, event: Event) {
    let state = state.clone();
    tokio::spawn(async move {
        if let Err(err) = deliver::dispatch(&state, event).await {
            tracing::warn!(error = %err, "webhook dispatch failed");
        }
    });
}
