//! Fields of a collection: their types and options.

use super::id::{require_nonempty, validate_field_key, validate_id, validate_slug, MAX_NAME_LEN};
use super::value;
use super::ValidationError;
use serde::{Deserialize, Serialize};
use serde_json::{Number, Value};

/// Most fields inside a repeater.
pub const MAX_SUB_FIELDS: usize = 32;
/// Most choices of a select.
const MAX_CHOICES: usize = 200;
const MAX_CHOICE_LEN: usize = 200;
const MAX_HELP_LEN: usize = 500;
const MAX_PATTERN_LEN: usize = 500;

/// One field on a collection. Item `data` keys must match [`Field::key`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Field {
    pub id: String,
    pub collection_id: String,
    pub name: String,
    pub key: String,
    pub field_type: FieldType,
    pub required: bool,
    pub position: i64,
    /// Shown under the input.
    #[serde(default)]
    pub help: String,
    #[serde(default)]
    pub options: FieldOptions,
}

/// Settings of a field. Which ones apply depends on its type; the others are
/// refused, so an option never looks set without doing anything.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FieldOptions {
    /// Value of a new item. `"$now"` in a date field is the day it is made.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<Value>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub placeholder: String,
    /// Characters of a text, value of a number, count of anything repeated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<Number>,
    /// The whole text has to match this regular expression.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern: Option<String>,
    /// No two items may have the same value.
    #[serde(skip_serializing_if = "is_false")]
    pub unique: bool,
    /// Reserved for translated sites.
    #[serde(skip_serializing_if = "is_false")]
    pub localizable: bool,
    /// Choices of a select.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Choice>,
    /// A select takes several choices.
    #[serde(skip_serializing_if = "is_false")]
    pub multiple: bool,
    /// Slug of the collection a reference points into.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collection: Option<String>,
    /// Fields of every row of a repeater.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<SubField>,
}

fn is_false(b: &bool) -> bool {
    !b
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    pub value: String,
    /// Shown instead of the value. Empty shows the value.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
}

/// A field inside a repeater. It cannot be a repeater itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubField {
    pub key: String,
    pub name: String,
    #[serde(rename = "type")]
    pub field_type: FieldType,
    #[serde(default, skip_serializing_if = "is_false")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub help: String,
    #[serde(default)]
    pub options: FieldOptions,
}

/// Supported collection field types.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    #[default]
    Text,
    LongText,
    RichText,
    Number,
    Date,
    DateTime,
    Bool,
    Select,
    Image,
    Gallery,
    File,
    Url,
    Email,
    Color,
    #[serde(rename = "ref")]
    Reference,
    MultiRef,
    Repeater,
    Json,
}

impl FieldType {
    pub const ALL: [Self; 18] = [
        Self::Text,
        Self::LongText,
        Self::RichText,
        Self::Number,
        Self::Date,
        Self::DateTime,
        Self::Bool,
        Self::Select,
        Self::Image,
        Self::Gallery,
        Self::File,
        Self::Url,
        Self::Email,
        Self::Color,
        Self::Reference,
        Self::MultiRef,
        Self::Repeater,
        Self::Json,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::LongText => "longtext",
            Self::RichText => "richtext",
            Self::Number => "number",
            Self::Date => "date",
            Self::DateTime => "datetime",
            Self::Bool => "bool",
            Self::Select => "select",
            Self::Image => "image",
            Self::Gallery => "gallery",
            Self::File => "file",
            Self::Url => "url",
            Self::Email => "email",
            Self::Color => "color",
            Self::Reference => "ref",
            Self::MultiRef => "multiref",
            Self::Repeater => "repeater",
            Self::Json => "json",
        }
    }

    /// Points at items of another collection.
    pub fn refers(self) -> bool {
        matches!(self, Self::Reference | Self::MultiRef)
    }

    /// Holds plain characters a person types.
    pub fn is_text(self) -> bool {
        matches!(
            self,
            Self::Text | Self::LongText | Self::Url | Self::Email | Self::Color
        )
    }

    /// Items can be put in order by this field.
    pub fn sorts(self) -> bool {
        !matches!(
            self,
            Self::RichText
                | Self::Image
                | Self::Gallery
                | Self::File
                | Self::MultiRef
                | Self::Repeater
                | Self::Json
        )
    }

    /// A list can compare this field.
    pub fn filters(self) -> bool {
        !matches!(self, Self::Repeater | Self::Json)
    }

    /// A node can show this field.
    pub fn binds(self) -> bool {
        !matches!(self, Self::Repeater | Self::Json)
    }

    fn takes(self, option: &str) -> bool {
        use FieldType as T;
        match option {
            "default" => !matches!(self, T::Repeater),
            "placeholder" => self.is_text() || matches!(self, T::RichText | T::Number | T::Select),
            "min" | "max" => matches!(
                self,
                T::Text
                    | T::LongText
                    | T::RichText
                    | T::Number
                    | T::Select
                    | T::Gallery
                    | T::MultiRef
                    | T::Repeater
            ),
            "pattern" => matches!(self, T::Text | T::LongText | T::Url | T::Email),
            "unique" => {
                self.is_text() || matches!(self, T::Number | T::Date | T::DateTime | T::Reference)
            }
            "options" | "multiple" => self == T::Select,
            "collection" => self.refers(),
            "fields" => self == T::Repeater,
            _ => true,
        }
    }
}

impl std::str::FromStr for FieldType {
    type Err = ValidationError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|t| t.as_str() == s)
            .ok_or_else(|| ValidationError::InvalidFieldType(s.into()))
    }
}

fn wrong(option: &'static str, reason: &'static str) -> ValidationError {
    ValidationError::FieldOption { option, reason }
}

impl Field {
    pub fn validate(&self) -> Result<(), ValidationError> {
        validate_id(&self.id)?;
        validate_id(&self.collection_id)?;
        self.spec().validate(true)
    }

    /// The part a field of a collection and one inside a repeater share.
    pub(super) fn spec(&self) -> Spec<'_> {
        Spec {
            key: &self.key,
            name: &self.name,
            field_type: self.field_type,
            required: self.required,
            help: &self.help,
            options: &self.options,
        }
    }

    /// The collection a reference has to point into.
    pub fn refers_to(&self) -> Option<&str> {
        self.options
            .collection
            .as_deref()
            .filter(|_| self.field_type.refers())
    }
}

impl SubField {
    pub(super) fn spec(&self) -> Spec<'_> {
        Spec {
            key: &self.key,
            name: &self.name,
            field_type: self.field_type,
            required: self.required,
            help: &self.help,
            options: &self.options,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Spec<'a> {
    pub key: &'a str,
    pub name: &'a str,
    pub field_type: FieldType,
    pub required: bool,
    help: &'a str,
    pub options: &'a FieldOptions,
}

impl Spec<'_> {
    fn validate(&self, top: bool) -> Result<(), ValidationError> {
        require_nonempty(self.name, "name")?;
        validate_field_key(self.key)?;
        if self.help.len() > MAX_HELP_LEN {
            return Err(ValidationError::TooLong("help"));
        }
        let (ty, o) = (self.field_type, self.options);
        for (option, set) in [
            ("default", o.default.is_some()),
            ("placeholder", !o.placeholder.is_empty()),
            ("min", o.min.is_some()),
            ("max", o.max.is_some()),
            ("pattern", o.pattern.is_some()),
            ("unique", o.unique),
            ("options", !o.options.is_empty()),
            ("multiple", o.multiple),
            ("collection", o.collection.is_some()),
            ("fields", !o.fields.is_empty()),
        ] {
            if set && !ty.takes(option) {
                return Err(wrong(option, "does not apply to this type of field"));
            }
        }
        if o.placeholder.len() > MAX_NAME_LEN {
            return Err(wrong("placeholder", "too long"));
        }
        let count = |n: &Option<Number>| n.as_ref().and_then(Number::as_f64);
        let (min, max) = (count(&o.min), count(&o.max));
        if ty != FieldType::Number
            && [min, max]
                .into_iter()
                .flatten()
                .any(|n| n < 0.0 || n.fract() != 0.0)
        {
            return Err(wrong("min", "has to be a whole number"));
        }
        if min.zip(max).is_some_and(|(min, max)| min > max) {
            return Err(wrong("max", "has to be at least the minimum"));
        }
        if let Some(pattern) = &o.pattern {
            if pattern.is_empty() || pattern.len() > MAX_PATTERN_LEN {
                return Err(wrong("pattern", "has to be 1 to 500 characters"));
            }
            value::pattern(pattern).ok_or(wrong("pattern", "is not a valid expression"))?;
        }
        if ty == FieldType::Select {
            if o.options.is_empty() {
                return Err(wrong("options", "add at least one choice"));
            }
            if o.options.len() > MAX_CHOICES {
                return Err(wrong("options", "too many choices"));
            }
            for (i, c) in o.options.iter().enumerate() {
                if c.value.trim().is_empty()
                    || c.value.len() > MAX_CHOICE_LEN
                    || c.label.len() > MAX_CHOICE_LEN
                {
                    return Err(wrong(
                        "options",
                        "every choice needs a value, up to 200 characters",
                    ));
                }
                if o.options[..i].iter().any(|other| other.value == c.value) {
                    return Err(wrong("options", "two choices have the same value"));
                }
            }
        }
        if let Some(slug) = &o.collection {
            validate_slug(slug, false).map_err(|_| wrong("collection", "is not a collection"))?;
        }
        if ty == FieldType::Repeater {
            self.validate_rows(top)?;
        }
        if let Some(default) = &o.default {
            let now = matches!(ty, FieldType::Date | FieldType::DateTime)
                && default.as_str() == Some(value::NOW);
            if !now && !value::default_fits(self, default) {
                return Err(wrong("default", "is not a value this field can hold"));
            }
        }
        Ok(())
    }

    fn validate_rows(&self, top: bool) -> Result<(), ValidationError> {
        let fields = &self.options.fields;
        if !top {
            return Err(wrong("fields", "a repeater cannot hold another repeater"));
        }
        if fields.is_empty() {
            return Err(wrong("fields", "add at least one field"));
        }
        if fields.len() > MAX_SUB_FIELDS {
            return Err(wrong("fields", "too many fields"));
        }
        for (i, f) in fields.iter().enumerate() {
            f.spec().validate(false)?;
            if f.options.unique {
                return Err(wrong("unique", "does not apply inside a repeater"));
            }
            if f.field_type.refers() && f.options.collection.is_none() {
                return Err(wrong("collection", "choose where the reference points"));
            }
            if fields[..i].iter().any(|other| other.key == f.key) {
                return Err(wrong("fields", "two fields have the same key"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::new_id;
    use serde_json::json;

    fn field(ty: FieldType, options: Value) -> Field {
        Field {
            id: new_id(),
            collection_id: new_id(),
            name: "Field".into(),
            key: "field".into(),
            field_type: ty,
            required: false,
            position: 0,
            help: String::new(),
            options: serde_json::from_value(options).unwrap(),
        }
    }

    #[test]
    fn field_type_round_trips() {
        for ty in FieldType::ALL {
            assert_eq!(ty.as_str().parse::<FieldType>().unwrap(), ty);
            assert_eq!(serde_json::to_value(ty).unwrap(), ty.as_str());
            assert_eq!(
                serde_json::from_value::<FieldType>(json!(ty.as_str())).unwrap(),
                ty
            );
        }
        assert!("shortcode".parse::<FieldType>().is_err());
    }

    #[test]
    fn options_are_checked_for_the_type() {
        use FieldType as T;
        for (ty, options) in [
            (
                T::Text,
                json!({ "min": 1, "max": 80, "pattern": "[a-z]+", "unique": true }),
            ),
            (T::Number, json!({ "min": -1.5, "max": 2.5, "default": 1 })),
            (T::Date, json!({ "default": "$now" })),
            (T::DateTime, json!({ "default": "2026-01-02T03:04:05Z" })),
            (
                T::Select,
                json!({ "options": [{ "value": "a", "label": "A" }], "default": "a" }),
            ),
            (
                T::Select,
                json!({ "options": [{ "value": "a" }], "multiple": true, "default": ["a"] }),
            ),
            (T::Reference, json!({ "collection": "authors" })),
            (
                T::Repeater,
                json!({ "max": 5, "fields": [{ "key": "q", "name": "Q", "type": "text" }] }),
            ),
        ] {
            field(ty, options.clone())
                .validate()
                .unwrap_or_else(|e| panic!("{options}: {e}"));
        }
        for (ty, options, option) in [
            (T::Bool, json!({ "min": 1 }), "min"),
            (T::Text, json!({ "min": 1.5 }), "min"),
            (T::Text, json!({ "min": 5, "max": 1 }), "max"),
            (T::Text, json!({ "pattern": "(" }), "pattern"),
            (T::Text, json!({ "default": 3 }), "default"),
            (T::RichText, json!({ "unique": true }), "unique"),
            (T::Select, json!({}), "options"),
            (
                T::Select,
                json!({ "options": [{ "value": "a" }, { "value": "a" }] }),
                "options",
            ),
            (
                T::Select,
                json!({ "options": [{ "value": "a" }], "default": "b" }),
                "default",
            ),
            (T::Text, json!({ "collection": "posts" }), "collection"),
            (T::Repeater, json!({}), "fields"),
            (
                T::Repeater,
                json!({ "fields": [{ "key": "r", "name": "R", "type": "repeater",
                    "options": { "fields": [{ "key": "q", "name": "Q", "type": "text" }] } }] }),
                "fields",
            ),
            (
                T::Repeater,
                json!({ "fields": [{ "key": "a", "name": "A", "type": "text" },
                                   { "key": "a", "name": "B", "type": "text" }] }),
                "fields",
            ),
        ] {
            match field(ty, options.clone()).validate() {
                Err(ValidationError::FieldOption { option: got, .. }) => {
                    assert_eq!(got, option, "{options}");
                }
                other => panic!("{options}: {other:?}"),
            }
        }
        assert!(serde_json::from_value::<FieldOptions>(json!({ "colour": 1 })).is_err());
    }
}
