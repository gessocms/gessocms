use super::binding::SortKey;
use super::id::{require_nonempty, validate_field_key, validate_id, validate_slug, MAX_NAME_LEN};
use super::{validate_route, Field, FieldType, ValidationError};
use serde::{Deserialize, Serialize};

/// Longest description of a collection, in bytes.
const MAX_DESCRIPTION: usize = 1000;

/// A named group of items (blog posts, products, and so on).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    pub id: String,
    pub site_id: String,
    pub name: String,
    pub slug: String,
    /// Path in front of every item: `blog` gives `/blog/my-post/`. `None`
    /// means items have no pages of their own.
    #[serde(default)]
    pub route: Option<String>,
    /// The page that lays out one item.
    #[serde(default)]
    pub template_page_id: Option<String>,
    /// Key of the field that names an item. Without one the slug names it.
    #[serde(default)]
    pub title_field: Option<String>,
    /// What one item is called: "Post" for "Posts". Empty when not set.
    #[serde(default)]
    pub singular_name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub settings: Settings,
}

/// Options of a collection, stored as one JSON object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Order of a list that sets none of its own. Empty: first published
    /// date, newest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sort: Vec<SortKey>,
    /// Publish `/{route}/feed.xml` and `feed.json`.
    pub feed: bool,
    /// The feed holds whole articles instead of their summaries.
    pub feed_full: bool,
    /// Fields that stand in for search settings an item leaves empty.
    pub seo: SeoFields,
    /// Anyone may read published items through REST and GraphQL.
    pub public_api: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            sort: Vec::new(),
            feed: false,
            feed_full: false,
            seo: SeoFields::default(),
            public_api: true,
        }
    }
}

/// Keys of the fields used for search results and social cards.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SeoFields {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

impl SeoFields {
    fn each(&mut self) -> [&mut Option<String>; 3] {
        [&mut self.title, &mut self.description, &mut self.image]
    }
}

impl Collection {
    pub fn validate(&self) -> Result<(), ValidationError> {
        validate_id(&self.id)?;
        validate_id(&self.site_id)?;
        require_nonempty(&self.name, "name")?;
        validate_slug(&self.slug, false)?;
        if let Some(route) = &self.route {
            validate_route(route)?;
        }
        if let Some(page) = &self.template_page_id {
            validate_id(page)?;
        }
        if let Some(key) = &self.title_field {
            validate_field_key(key)?;
        }
        if self.singular_name.len() > MAX_NAME_LEN {
            return Err(ValidationError::TooLong("singular_name"));
        }
        if self.description.len() > MAX_DESCRIPTION {
            return Err(ValidationError::TooLong("description"));
        }
        super::binding::check_sort(&self.settings.sort)
    }

    /// Check what the settings say against the fields there are. Returns the
    /// setting that is wrong and why.
    pub fn check_fields(&self, fields: &[Field]) -> Result<(), (&'static str, String)> {
        let find = |key: &str| fields.iter().find(|f| f.key == key);
        let missing = |key: &str| format!("There is no field \"{key}\".");
        if let Some(key) = &self.title_field {
            match find(key) {
                None => return Err(("title_field", missing(key))),
                Some(f) if !matches!(f.field_type, FieldType::Text | FieldType::LongText) => {
                    return Err(("title_field", "A title has to be a text field.".into()));
                }
                Some(_) => {}
            }
        }
        for sort in &self.settings.sort {
            if !sort.field.starts_with('$') {
                match find(&sort.field) {
                    None => return Err(("settings.sort", missing(&sort.field))),
                    Some(f) if !f.field_type.sorts() => {
                        return Err((
                            "settings.sort",
                            format!("Items cannot be sorted by \"{}\".", f.name),
                        ));
                    }
                    Some(_) => {}
                }
            }
        }
        let seo = &self.settings.seo;
        for (name, key, image) in [
            ("settings.seo.title", &seo.title, false),
            ("settings.seo.description", &seo.description, false),
            ("settings.seo.image", &seo.image, true),
        ] {
            let Some(key) = key else { continue };
            let Some(f) = find(key) else {
                return Err((name, missing(key)));
            };
            let fits = match f.field_type {
                FieldType::Image | FieldType::Gallery => image,
                FieldType::Text | FieldType::LongText | FieldType::RichText => !image,
                _ => false,
            };
            if !fits {
                return Err((name, format!("\"{}\" cannot be used here.", f.name)));
            }
        }
        Ok(())
    }

    /// Follow a renamed field, or forget a deleted one. True when a setting
    /// named it.
    pub fn field_renamed(&mut self, from: &str, to: Option<&str>) -> bool {
        let mut hit = false;
        let settings = &mut self.settings;
        for slot in settings
            .seo
            .each()
            .into_iter()
            .chain([&mut self.title_field])
        {
            if slot.as_deref() == Some(from) {
                *slot = to.map(str::to_owned);
                hit = true;
            }
        }
        let before = settings.sort.len();
        match to {
            Some(to) => {
                for key in &mut settings.sort {
                    if key.field == from {
                        key.field = to.to_owned();
                        hit = true;
                    }
                }
            }
            None => settings.sort.retain(|k| k.field != from),
        }
        hit || settings.sort.len() != before
    }

    /// What one item is called in a sentence.
    pub fn singular(&self) -> &str {
        if self.singular_name.trim().is_empty() {
            "item"
        } else {
            &self.singular_name
        }
    }

    /// Path of an item with this slug, when items have pages.
    pub fn path_of(&self, slug: &str) -> Option<String> {
        let route = self.route.as_ref()?;
        Some(crate::languages::item_path(route, slug))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{new_id, FieldOptions};

    fn posts() -> Collection {
        Collection {
            id: new_id(),
            site_id: new_id(),
            name: "Posts".into(),
            slug: "posts".into(),
            ..Collection::default()
        }
    }

    fn field(key: &str, field_type: FieldType) -> Field {
        Field {
            id: new_id(),
            collection_id: new_id(),
            name: key.into(),
            key: key.into(),
            field_type,
            required: false,
            position: 0,
            help: String::new(),
            options: FieldOptions::default(),
        }
    }

    #[test]
    fn collection_rejects_empty_slug_and_bad_routes() {
        let c = Collection {
            slug: String::new(),
            ..posts()
        };
        assert!(matches!(c.validate(), Err(ValidationError::InvalidSlug(_))));
        for (route, ok) in [
            ("blog", true),
            ("a/b", true),
            ("", false),
            ("/blog", false),
            ("a/b/c/d/e", true),
            ("a/b/c/d/e/f", false),
        ] {
            let c = Collection {
                route: Some(route.into()),
                ..posts()
            };
            assert_eq!(c.validate().is_ok(), ok, "{route}");
        }
    }

    #[test]
    fn settings_have_defaults_and_refuse_unknown_keys() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, Settings::default());
        assert!(s.public_api && !s.feed);
        assert!(serde_json::from_str::<Settings>(r#"{"feeds":true}"#).is_err());
    }

    #[test]
    fn settings_name_fields_that_exist() {
        let fields = [
            field("title", FieldType::Text),
            field("cover", FieldType::Image),
            field("steps", FieldType::Repeater),
        ];
        let mut c = posts();
        c.title_field = Some("title".into());
        c.settings.seo.image = Some("cover".into());
        c.settings.sort = vec![SortKey::asc("title"), SortKey::desc("$published_at")];
        c.check_fields(&fields).unwrap();

        let wrong = |edit: &dyn Fn(&mut Collection)| {
            let mut c = c.clone();
            edit(&mut c);
            c.check_fields(&fields).unwrap_err().0
        };
        assert_eq!(
            wrong(&|c| c.title_field = Some("cover".into())),
            "title_field"
        );
        assert_eq!(
            wrong(&|c| c.settings.seo.title = Some("cover".into())),
            "settings.seo.title"
        );
        assert_eq!(
            wrong(&|c| c.settings.sort = vec![SortKey::asc("steps")]),
            "settings.sort"
        );
        assert_eq!(
            wrong(&|c| c.settings.sort = vec![SortKey::asc("gone")]),
            "settings.sort"
        );

        assert!(c.field_renamed("title", Some("name")));
        assert_eq!(c.title_field.as_deref(), Some("name"));
        assert_eq!(c.settings.sort[0].field, "name");
        assert!(c.field_renamed("cover", None));
        assert_eq!(c.settings.seo.image, None);
        assert!(!c.field_renamed("steps", None));
    }
}
