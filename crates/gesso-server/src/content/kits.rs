//! Collections to start from: what people most often make, with sensible
//! fields, address, order and search settings. `kits.json` holds them, and
//! `kits-words.json` their names in the other languages of the editor.

use crate::http::wire::Res;
use gesso_core::content::{new_id, Collection, Field, FieldOptions, FieldType, Settings};
use gesso_db::{collections, DbError};
use serde::{Deserialize, Serialize};
use sqlx::SqliteConnection;
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Kit {
    /// Also the slug of its collection, unless somebody names it otherwise.
    pub id: String,
    /// The extension it belongs to. It is not offered without one.
    #[serde(default, skip_serializing)]
    with: Option<String>,
    name: String,
    singular_name: String,
    description: String,
    #[serde(default)]
    pub route: Option<String>,
    title_field: String,
    #[serde(default, skip_serializing)]
    settings: Settings,
    fields: Vec<KitField>,
    #[serde(skip)]
    language: Language,
}

#[derive(Clone, Serialize, Deserialize)]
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

// A test reads both files, so what ships is well-formed.
static KITS: LazyLock<Vec<Kit>> =
    LazyLock::new(|| serde_json::from_str(include_str!("kits.json")).unwrap_or_default());
static WORDS: LazyLock<HashMap<String, HashMap<String, String>>> =
    LazyLock::new(|| serde_json::from_str(include_str!("kits-words.json")).unwrap_or_default());

/// The language that names are made in: that of the editor of whoever asks.
#[derive(Clone, Copy, Default)]
pub(crate) struct Language(Option<&'static HashMap<String, String>>);

impl Language {
    /// English for a tag that nobody has translated to.
    pub fn of(tag: Option<&str>) -> Self {
        Self(tag.and_then(|tag| WORDS.get(tag)))
    }

    pub fn say<'a>(&self, english: &'a str) -> &'a str
    where
        'static: 'a,
    {
        let own = self.0.and_then(|words| words.get(english));
        own.map_or(english, String::as_str)
    }

    fn put(self, text: &mut String) {
        *text = self.say(text).to_owned();
    }

    fn put_all(self, options: &mut FieldOptions) {
        self.put(&mut options.placeholder);
        for option in &mut options.options {
            self.put(&mut option.label);
        }
        for field in &mut options.fields {
            self.put(&mut field.name);
            self.put(&mut field.help);
            self.put_all(&mut field.options);
        }
    }
}

pub(super) fn all(language: Language) -> Vec<Kit> {
    let shown = KITS.iter().filter(|kit| kit.with.is_none());
    shown.map(|kit| kit.within(language)).collect()
}

pub(crate) fn find(id: &str, language: Language) -> Option<Kit> {
    let kit = KITS.iter().find(|kit| kit.id == id)?;
    Some(kit.within(language))
}

/// Create a collection at the address of its kit. When something else has that
/// address, it starts without one and can get another later.
pub(crate) async fn create_in(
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
    fn within(&self, language: Language) -> Self {
        let mut kit = Self {
            language,
            ..self.clone()
        };
        for text in [&mut kit.name, &mut kit.singular_name, &mut kit.description] {
            language.put(text);
        }
        for field in &mut kit.fields {
            language.put(&mut field.name);
            language.put(&mut field.help);
            language.put_all(&mut field.options);
        }
        kit
    }

    /// What the kit says about a collection beside its fields.
    pub fn fill(&self, collection: &mut Collection) {
        collection.title_field = Some(self.title_field.clone());
        collection.settings = self.settings.clone();
        // Its description is for whoever chooses a kit. Readers of a feed see
        // the one of the collection.
        if collection.singular_name.is_empty() {
            collection.singular_name.clone_from(&self.singular_name);
        }
    }

    /// The content type it makes, without its fields.
    pub fn collection(&self, site_id: &str) -> Collection {
        let mut collection = Collection {
            id: new_id(),
            site_id: site_id.to_owned(),
            name: self.name.clone(),
            slug: self.id.clone(),
            route: self.route.clone(),
            ..Collection::default()
        };
        self.fill(&mut collection);
        collection
    }

    /// All of its fields for the collection `id`.
    pub fn fields(&self, id: &str) -> Vec<Field> {
        let all = self.fields.iter().enumerate();
        all.map(|(position, field)| Field {
            id: new_id(),
            collection_id: id.to_owned(),
            name: field.name.clone(),
            key: field.key.clone(),
            field_type: field.ty,
            required: field.required,
            position: position as i64,
            help: field.help.clone(),
            options: field.options.clone(),
        })
        .collect()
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
        for field in self.fields(id) {
            if let Some(slug) = &field.options.collection {
                if collections::by_slug_in(conn, site_id, slug)
                    .await?
                    .is_none()
                {
                    continue;
                }
            }
            let position = fields.len() as i64;
            fields.push(Field { position, ..field });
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
            let Some(kit) = find(slug, self.language) else {
                continue;
            };
            let mut collection = kit.collection(site_id);
            let fields = kit.fields_in(conn, site_id, &collection.id).await?;
            create_in(conn, &mut collection, &fields).await?;
            made.push(collection.id);
        }
        Ok(made)
    }
}
