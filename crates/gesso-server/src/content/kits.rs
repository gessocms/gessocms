//! Collections to start from: what people most often make, with sensible
//! fields, address, order and search settings. `kits.json` holds them.

use crate::http::wire::Res;
use gesso_core::content::{new_id, Collection, Field, FieldOptions, FieldType, Settings};
use gesso_db::{collections, DbError};
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;
use std::sync::OnceLock;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Kit {
    /// Also the slug of its collection, unless somebody names it otherwise.
    pub id: String,
    name: String,
    singular_name: String,
    description: String,
    #[serde(default)]
    pub route: Option<String>,
    title_field: String,
    #[serde(default, skip_serializing)]
    settings: Settings,
    fields: Vec<KitField>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct KitField {
    name: String,
    key: String,
    #[serde(rename = "type")]
    ty: FieldType,
    #[serde(default)]
    required: bool,
    #[serde(default)]
    help: String,
    #[serde(default)]
    options: FieldOptions,
}

pub(super) fn all() -> &'static [Kit] {
    static KITS: OnceLock<Vec<Kit>> = OnceLock::new();
    // A test reads the file, so what ships is well-formed.
    KITS.get_or_init(|| serde_json::from_str(include_str!("kits.json")).unwrap_or_default())
}

pub(super) fn find(id: &str) -> Option<&'static Kit> {
    all().iter().find(|kit| kit.id == id)
}

/// Create a collection at the address of its kit. When something else has that
/// address, it starts without one and can get another later.
pub(super) async fn create_in(
    conn: &mut SqliteConnection,
    collection: &mut Collection,
    fields: &[Field],
) -> Result<(), DbError> {
    match collections::create_with_fields_in(conn, collection, fields).await {
        Err(DbError::Address(_)) => {
            collection.route = None;
            collections::create_with_fields_in(conn, collection, fields).await
        }
        made => made,
    }
}

impl Kit {
    /// What the kit says about a collection beside its fields.
    pub fn fill(&self, collection: &mut Collection) {
        collection.title_field = Some(self.title_field.clone());
        collection.settings = self.settings.clone();
        for (own, kit) in [
            (&mut collection.singular_name, &self.singular_name),
            (&mut collection.description, &self.description),
        ] {
            if own.is_empty() {
                own.clone_from(kit);
            }
        }
    }

    /// Its fields for the collection `id`. A field that points into a
    /// collection the site does not have is left out.
    pub async fn fields_in(
        &self,
        conn: &mut SqliteConnection,
        site_id: &str,
        id: &str,
    ) -> Result<Vec<Field>, DbError> {
        let mut fields = Vec::with_capacity(self.fields.len());
        for field in &self.fields {
            if let Some(slug) = &field.options.collection {
                if collections::by_slug_in(conn, site_id, slug)
                    .await?
                    .is_none()
                {
                    continue;
                }
            }
            fields.push(Field {
                id: new_id(),
                collection_id: id.to_owned(),
                name: field.name.clone(),
                key: field.key.clone(),
                field_type: field.ty,
                required: field.required,
                position: fields.len() as i64,
                help: field.help.clone(),
                options: field.options.clone(),
            });
        }
        Ok(fields)
    }

    /// Make the collections its fields point into, unless the site has them.
    /// Returns the ids of the new ones.
    pub async fn related_in(&self, conn: &mut SqliteConnection, site_id: &str) -> Res<Vec<String>> {
        let mut made = Vec::new();
        for slug in self
            .fields
            .iter()
            .filter_map(|f| f.options.collection.as_ref())
        {
            if collections::by_slug_in(conn, site_id, slug)
                .await?
                .is_some()
            {
                continue;
            }
            let Some(kit) = find(slug) else { continue };
            let mut collection = Collection {
                id: new_id(),
                site_id: site_id.to_owned(),
                name: kit.name.clone(),
                slug: kit.id.clone(),
                route: kit.route.clone(),
                ..Collection::default()
            };
            kit.fill(&mut collection);
            let fields = kit.fields_in(conn, site_id, &collection.id).await?;
            create_in(conn, &mut collection, &fields).await?;
            made.push(collection.id);
        }
        Ok(made)
    }
}
