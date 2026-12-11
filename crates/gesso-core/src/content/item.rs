use super::collection::{Field, FieldType};
use super::id::{validate_id, validate_slug};
use super::ValidationError;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// One row in a collection. `data` is validated against the collection's fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub collection_id: String,
    pub slug: String,
    pub data: Map<String, Value>,
    pub status: ItemStatus,
    pub updated_at: i64,
}

impl Item {
    pub fn validate(&self, fields: &[Field]) -> Result<(), ValidationError> {
        validate_id(&self.id)?;
        validate_id(&self.collection_id)?;
        validate_slug(&self.slug, false)?;
        validate_item_data(&self.data, fields)
    }
}

/// Draft items are editor-only; published items are public.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemStatus {
    Draft,
    Published,
}

impl ItemStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Published => "published",
        }
    }
}

impl std::str::FromStr for ItemStatus {
    type Err = ValidationError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "draft" => Ok(Self::Draft),
            "published" => Ok(Self::Published),
            _ => Err(ValidationError::InvalidItemStatus(s.into())),
        }
    }
}

/// Check that `data` keys and value types match `fields`. Unknown keys are rejected.
pub fn validate_item_data(
    data: &Map<String, Value>,
    fields: &[Field],
) -> Result<(), ValidationError> {
    for key in data.keys() {
        if !fields.iter().any(|f| f.key == *key) {
            return Err(ValidationError::ItemDataField {
                field: key.clone(),
                reason: "unknown field",
            });
        }
    }
    for field in fields {
        match data.get(&field.key) {
            None | Some(Value::Null) => {
                if field.required {
                    return Err(ValidationError::ItemDataField {
                        field: field.key.clone(),
                        reason: "required",
                    });
                }
            }
            Some(value) => type_ok(field, value)?,
        }
    }
    Ok(())
}

fn type_ok(field: &Field, value: &Value) -> Result<(), ValidationError> {
    let ok = match field.field_type {
        FieldType::Text | FieldType::RichText => value.as_str().is_some(),
        FieldType::Number => value.as_number().is_some(),
        FieldType::Bool => value.as_bool().is_some(),
        FieldType::Date => value.as_str().is_some_and(is_iso_date),
        // A media library id (the SHA-256 of the upload), not a ULID.
        FieldType::Image => value
            .as_str()
            .is_some_and(|s| super::id::validate_media_id(s).is_ok()),
        FieldType::Reference => value.as_str().is_some_and(|s| validate_id(s).is_ok()),
    };
    if ok {
        Ok(())
    } else {
        Err(ValidationError::ItemDataField {
            field: field.key.clone(),
            reason: mismatch_reason(field.field_type),
        })
    }
}

fn mismatch_reason(ty: FieldType) -> &'static str {
    match ty {
        FieldType::Text | FieldType::RichText => "expected string",
        FieldType::Number => "expected number",
        FieldType::Bool => "expected bool",
        FieldType::Date => "expected date YYYY-MM-DD",
        FieldType::Image => "expected media id",
        FieldType::Reference => "expected id",
    }
}

fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return false;
    }
    if !b.iter().enumerate().all(|(i, c)| match i {
        4 | 7 => true,
        _ => c.is_ascii_digit(),
    }) {
        return false;
    }
    let month = (b[5] - b'0') * 10 + (b[6] - b'0');
    let day = (b[8] - b'0') * 10 + (b[9] - b'0');
    (1..=12).contains(&month) && (1..=31).contains(&day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::new_id;

    fn field(key: &str, ty: FieldType, required: bool) -> Field {
        Field {
            id: new_id(),
            collection_id: new_id(),
            name: key.into(),
            key: key.into(),
            field_type: ty,
            required,
            position: 0,
        }
    }

    fn data(pairs: &[(&str, Value)]) -> Map<String, Value> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.clone()))
            .collect()
    }

    #[test]
    fn image_fields_hold_media_ids() {
        let fields = vec![field("hero", FieldType::Image, false)];
        let ok = data(&[("hero", Value::String("ab".repeat(32)))]);
        validate_item_data(&ok, &fields).unwrap();
        for bad in [
            new_id(),
            "AB".repeat(32),
            "ab".repeat(31),
            "ab".repeat(33),
            format!("{}.jpg", "ab".repeat(32)),
            format!("../{}", "ab".repeat(31)),
            "/media/x.jpg".to_owned(),
        ] {
            let d = data(&[("hero", Value::String(bad.clone()))]);
            let err = validate_item_data(&d, &fields).unwrap_err();
            assert!(
                matches!(
                    err,
                    ValidationError::ItemDataField {
                        reason: "expected media id",
                        ..
                    }
                ),
                "{bad}"
            );
        }
        // References still take a ULID.
        let fields = vec![field("author", FieldType::Reference, false)];
        let d = data(&[("author", Value::String("ab".repeat(32)))]);
        assert!(validate_item_data(&d, &fields).is_err());
        let d = data(&[("author", Value::String(new_id()))]);
        validate_item_data(&d, &fields).unwrap();
    }

    #[test]
    fn valid_item_data_passes() {
        let image = "0f".repeat(32);
        let fields = vec![
            field("title", FieldType::Text, true),
            field("body", FieldType::RichText, false),
            field("views", FieldType::Number, false),
            field("published_on", FieldType::Date, false),
            field("hero", FieldType::Image, false),
            field("featured", FieldType::Bool, false),
        ];
        let d = data(&[
            ("title", Value::String("Hi".into())),
            ("views", serde_json::json!(3)),
            ("published_on", Value::String("2026-12-10".into())),
            ("hero", Value::String(image)),
            ("featured", Value::Bool(true)),
        ]);
        validate_item_data(&d, &fields).unwrap();
    }

    #[test]
    fn missing_required_field_is_rejected() {
        let fields = vec![field("title", FieldType::Text, true)];
        let err = validate_item_data(&Map::new(), &fields).unwrap_err();
        assert!(matches!(
            err,
            ValidationError::ItemDataField {
                reason: "required",
                ..
            }
        ));
    }

    #[test]
    fn unknown_key_is_rejected() {
        let fields = vec![field("title", FieldType::Text, true)];
        let d = data(&[
            ("title", Value::String("Hi".into())),
            ("nope", Value::String("x".into())),
        ]);
        let err = validate_item_data(&d, &fields).unwrap_err();
        assert!(matches!(
            err,
            ValidationError::ItemDataField {
                reason: "unknown field",
                ..
            }
        ));
    }

    #[test]
    fn type_mismatch_is_rejected() {
        let fields = vec![field("views", FieldType::Number, true)];
        let d = data(&[("views", Value::String("lots".into()))]);
        let err = validate_item_data(&d, &fields).unwrap_err();
        assert!(matches!(
            err,
            ValidationError::ItemDataField {
                reason: "expected number",
                ..
            }
        ));
    }

    #[test]
    fn bad_date_and_ref_are_rejected() {
        let fields = vec![
            field("published_on", FieldType::Date, true),
            field("author", FieldType::Reference, true),
        ];
        let d = data(&[
            ("published_on", Value::String("10/12/2026".into())),
            ("author", Value::String("not-an-id".into())),
        ]);
        assert!(validate_item_data(&d, &fields).is_err());
    }

    #[test]
    fn optional_field_may_be_omitted() {
        let fields = vec![
            field("title", FieldType::Text, true),
            field("body", FieldType::Text, false),
        ];
        let d = data(&[("title", Value::String("Hi".into()))]);
        validate_item_data(&d, &fields).unwrap();
    }

    #[test]
    fn item_rejects_bad_slug() {
        let item = Item {
            id: new_id(),
            collection_id: new_id(),
            slug: "Bad Slug".into(),
            data: Map::new(),
            status: ItemStatus::Draft,
            updated_at: 0,
        };
        assert!(matches!(
            item.validate(&[]),
            Err(ValidationError::InvalidSlug(_))
        ));
    }
}
