use super::id::{require_nonempty, validate_field_key, validate_id, validate_slug};
use super::ValidationError;
use serde::{Deserialize, Serialize};

/// A named group of items (blog posts, products, and so on).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    pub id: String,
    pub site_id: String,
    pub name: String,
    pub slug: String,
}

impl Collection {
    pub fn validate(&self) -> Result<(), ValidationError> {
        validate_id(&self.id)?;
        validate_id(&self.site_id)?;
        require_nonempty(&self.name, "name")?;
        validate_slug(&self.slug, false)?;
        Ok(())
    }
}

/// One field on a collection. Item `data` keys must match [`Field::key`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub id: String,
    pub collection_id: String,
    pub name: String,
    pub key: String,
    pub field_type: FieldType,
    pub required: bool,
    pub position: i64,
}

impl Field {
    pub fn validate(&self) -> Result<(), ValidationError> {
        validate_id(&self.id)?;
        validate_id(&self.collection_id)?;
        require_nonempty(&self.name, "name")?;
        validate_field_key(&self.key)?;
        Ok(())
    }
}

/// Supported collection field types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    Text,
    #[serde(rename = "richtext")]
    RichText,
    Number,
    Date,
    Image,
    #[serde(rename = "ref")]
    Reference,
    Bool,
}

impl FieldType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::RichText => "richtext",
            Self::Number => "number",
            Self::Date => "date",
            Self::Image => "image",
            Self::Reference => "ref",
            Self::Bool => "bool",
        }
    }
}

impl std::str::FromStr for FieldType {
    type Err = ValidationError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "text" => Ok(Self::Text),
            "richtext" => Ok(Self::RichText),
            "number" => Ok(Self::Number),
            "date" => Ok(Self::Date),
            "image" => Ok(Self::Image),
            "ref" => Ok(Self::Reference),
            "bool" => Ok(Self::Bool),
            _ => Err(ValidationError::InvalidFieldType(s.into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::new_id;

    #[test]
    fn field_type_round_trips() {
        for ty in [
            FieldType::Text,
            FieldType::RichText,
            FieldType::Number,
            FieldType::Date,
            FieldType::Image,
            FieldType::Reference,
            FieldType::Bool,
        ] {
            assert_eq!(ty.as_str().parse::<FieldType>().unwrap(), ty);
            let json = serde_json::to_string(&ty).unwrap();
            let back: FieldType = serde_json::from_str(&json).unwrap();
            assert_eq!(back, ty);
        }
    }

    #[test]
    fn collection_rejects_empty_slug() {
        let c = Collection {
            id: new_id(),
            site_id: new_id(),
            name: "Posts".into(),
            slug: String::new(),
        };
        assert!(matches!(c.validate(), Err(ValidationError::InvalidSlug(_))));
    }
}
