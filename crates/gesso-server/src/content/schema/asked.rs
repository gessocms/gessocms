//! Content types and fields that visitors see, when somebody else has to
//! approve a change first.

use super::{patch_field_in, patch_in, Order, PatchCollection, PatchField};
use crate::content::live::Actor;
use crate::http::wire::Res;
use crate::http::{ApiError, AppState};
use crate::reviews::{AtOnce, By, Face, On};
use gesso_core::content::{address, Collection, Field};
use gesso_core::roles::Permission;
use gesso_db::{audit, collections, pages, DbError};
use serde_json::{json, Value};
use sqlx::SqliteConnection;

async fn ours(conn: &mut SqliteConnection, on: On<'_>) -> Result<Option<Collection>, DbError> {
    let found = collections::get_in(conn, on.target).await?;
    Ok(found.filter(|found| found.site_id == on.site))
}

async fn field(
    conn: &mut SqliteConnection,
    on: On<'_>,
) -> Result<Option<(Field, Collection)>, DbError> {
    let Some(field) = collections::get_field_in(conn, on.target).await? else {
        return Ok(None);
    };
    let of = collections::get_in(conn, &field.collection_id).await?;
    let of = of.filter(|of| of.site_id == on.site);
    Ok(of.map(|of| (field, of)))
}

impl AtOnce for PatchCollection {
    const NEEDS: Permission = Permission::ManageSchema;

    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let Some(now) = ours(conn, on).await? else {
            return Ok(None);
        };
        let layout = match &now.template_page_id {
            Some(page) => pages::get_in(conn, page).await?.map(|page| page.title),
            None => None,
        };
        let shown = json!({
            "name": now.name,
            "singularName": now.singular_name,
            "description": now.description,
            "path": now.route.as_deref().map(address::url_path),
            "layout": layout,
            "titleField": now.title_field,
            "settings": now.settings,
        });
        let title = format!("Change the content type \"{}\"", now.name);
        // Two layouts can have the same name.
        let page = self.template_page_id.as_ref();
        let page = page.map(|_| json!(now.template_page_id));
        Ok(Some(Face::new(title, shown).on(json!(page))))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        let before = ours(conn, on).await?.ok_or_else(ApiError::not_found)?;
        patch_in(conn, by.actor, &before, self).await
    }
}

impl AtOnce for PatchField {
    const NEEDS: Permission = Permission::ManageSchema;

    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let Some((field, of)) = field(conn, on).await? else {
            return Ok(None);
        };
        let shown = json!({
            "name": field.name,
            "key": field.key,
            "type": field.field_type.as_str(),
            "required": field.required,
            "position": field.position,
            "help": field.help,
            "options": field.options,
        });
        let title = format!("Change the field \"{}\" of {}", field.name, of.name);
        Ok(Some(Face::new(title, shown)))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        let (before, _) = field(conn, on).await?.ok_or_else(ApiError::not_found)?;
        patch_field_in(conn, by.actor, &before, self)
            .await
            .map(drop)
    }

    /// The values that are lost with it. Whoever sent it agreed to these, and an
    /// approval is for no more than them.
    async fn look(&self, conn: &mut SqliteConnection, on: On<'_>, _: &str) -> Res<Value> {
        let (before, _) = field(conn, on).await?.ok_or_else(ApiError::not_found)?;
        let found = collections::conversion_in(conn, &self.onto(&before)?).await?;
        Ok(match found.lost {
            0 => Value::Null,
            lost => json!({ "loss": { "lost": lost, "examples": found.examples } }),
        })
    }
}

impl AtOnce for Order {
    const NEEDS: Permission = Permission::ManageSchema;

    async fn face(&self, conn: &mut SqliteConnection, on: On<'_>) -> Res<Option<Face>> {
        let Some(of) = ours(conn, on).await? else {
            return Ok(None);
        };
        let fields = collections::list_fields_on(conn, on.target).await?;
        let names: Vec<Value> = fields.iter().map(|field| json!(field.name)).collect();
        let ids: Vec<&str> = fields.iter().map(|field| field.id.as_str()).collect();
        let title = format!("Change the order of the fields of {}", of.name);
        let shown = json!({ "fields": names });
        Ok(Some(Face::new(title, shown).on(json!(ids))))
    }

    async fn make(
        self,
        conn: &mut SqliteConnection,
        _: &AppState,
        on: On<'_>,
        by: By<'_>,
    ) -> Res<()> {
        let Actor { user, ip } = by.actor;
        collections::order_fields_in(conn, on.target, &self.ids).await?;
        audit::record(conn, "field.order", Some(user), Some(on.target), ip, None).await?;
        Ok(())
    }
}
