//! The page or item a request is about.
//!
//! Reviews, schedules, comments, history and presence have one handler each.
//! It is mounted below `/pages/{…}` and `/items/{…}`, and [`Subject`] tells it
//! which of the two it got.

use crate::http::{ApiError, AppState};
use axum::extract::{FromRequestParts, MatchedPath, RawPathParams};
use axum::http::request::Parts;
use gesso_core::content::{is_part_slug, validate_id, Target, TargetKind};
use gesso_db::targets::{info_in, Doc, Info};
use gesso_db::DbError;
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::SqliteConnection;

/// The page or item in the path of the request.
#[derive(Debug, Clone)]
pub(crate) struct Subject(pub Target);

/// Kind and parameter name in a route like `/items/{id}/schedule`.
fn part_of(route: &str) -> Option<(TargetKind, &str)> {
    let mut parts = route.split('/');
    while let Some(part) = parts.next() {
        let kind = match part {
            "pages" => TargetKind::Page,
            "items" => TargetKind::Item,
            _ => continue,
        };
        let name = parts.next()?.strip_prefix('{')?.strip_suffix('}')?;
        return Some((kind, name));
    }
    None
}

impl FromRequestParts<AppState> for Subject {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, ApiError> {
        let route = MatchedPath::from_request_parts(parts, state)
            .await
            .map_err(|_| ApiError::not_found())?;
        let values = RawPathParams::from_request_parts(parts, state)
            .await
            .map_err(|_| ApiError::not_found())?;
        let (kind, name) = part_of(route.as_str()).ok_or_else(ApiError::not_found)?;
        let (_, id) = values
            .iter()
            .find(|(key, _)| *key == name)
            .ok_or_else(ApiError::not_found)?;
        validate_id(id).map_err(|_| ApiError::not_found())?;
        Ok(Self(Target {
            kind,
            id: id.to_owned(),
        }))
    }
}

/// How messages, webhooks and audit entries name a page or an item.
#[derive(Debug, Clone)]
pub(crate) struct Facts {
    pub target: Target,
    pub site: String,
    pub collection: Option<String>,
    pub slug: String,
    pub title: String,
}

impl Facts {
    /// Also finds what is in the trash.
    pub(crate) async fn of(conn: &mut SqliteConnection, target: &Target) -> Result<Self, DbError> {
        let info = info_in(conn, target).await?.ok_or(DbError::NotFound)?;
        Ok(Self::from_info(target.clone(), info))
    }

    pub(crate) fn from_info(target: Target, info: Info) -> Self {
        Self {
            target,
            site: info.site_id,
            collection: info.collection_id,
            slug: info.slug,
            title: info.title,
        }
    }

    /// The draft with its facts. Not for what is in the trash.
    pub(crate) async fn draft(
        conn: &mut SqliteConnection,
        target: &Target,
    ) -> Result<(Doc, Self), DbError> {
        let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
        let facts = Self::of(conn, target).await?;
        Ok((doc, facts))
    }

    pub(crate) fn is_part(&self) -> bool {
        is_part_slug(&self.slug)
    }

    /// What people call it.
    pub(crate) fn noun(&self) -> &'static str {
        match self.is_part() {
            true => "shared part",
            false => self.target.kind.as_str(),
        }
    }

    /// Start of the data of a webhook event.
    pub(crate) fn data(&self) -> Value {
        let (id, target) = (&self.target.id, self.target.kind);
        let mut data = json!({
            "type": target.as_str(), "siteId": self.site,
            "slug": self.slug, "title": self.title,
        });
        if self.is_part() {
            data["type"] = json!("part");
            data["slug"] = Value::Null;
        }
        match target {
            TargetKind::Page => data["pageId"] = json!(id),
            TargetKind::Item => {
                data["itemId"] = json!(id);
                data["collectionId"] = json!(self.collection);
            }
        }
        data
    }

    /// [`Facts::data`] with the keys of `more`.
    pub(crate) fn data_with(&self, more: Value) -> Value {
        let mut data = self.data();
        if let (Some(data), Value::Object(more)) = (data.as_object_mut(), more) {
            data.extend(more);
        }
        data
    }
}

/// `page_id` or `item_id`, for bodies that are flattened with it.
#[derive(Serialize)]
pub(crate) struct Named {
    #[serde(skip_serializing_if = "Option::is_none")]
    page_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    item_id: Option<String>,
}

impl From<&Target> for Named {
    fn from(target: &Target) -> Self {
        let id = Some(target.id.clone());
        match target.kind {
            TargetKind::Page => Self {
                page_id: id,
                item_id: None,
            },
            TargetKind::Item => Self {
                page_id: None,
                item_id: id,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_route_names_its_kind_and_parameter() {
        for (route, expected) in [
            ("/api/editor/pages/{id}/schedule", Some(("page", "id"))),
            (
                "/api/editor/items/{item}/comments/{thread}",
                Some(("item", "item")),
            ),
            (
                "/api/editor/sites/{site_id}/items/{target}/versions/{version_id}",
                Some(("item", "target")),
            ),
            ("/api/editor/collections/{id}/items", None),
            ("/api/editor/people", None),
        ] {
            let found = part_of(route).map(|(kind, name)| (kind.as_str(), name));
            assert_eq!(found, expected, "{route}");
        }
    }
}
