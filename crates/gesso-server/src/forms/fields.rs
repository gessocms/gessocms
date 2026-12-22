//! Form field kinds, limits, and submission validation.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use url::Url;

pub const MAX_FIELDS: usize = 30;
pub const MAX_SELECT_OPTIONS: usize = 30;

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Text,
    Email,
    Textarea,
    Select,
    Checkbox,
    Tel,
    Url,
    Number,
}

impl Kind {
    pub fn limit(self) -> usize {
        match self {
            Self::Text => 500,
            Self::Email => 254,
            Self::Textarea => 1000,
            Self::Select => 80,
            Self::Checkbox => 8,
            Self::Tel => 32,
            Self::Url => 2048,
            Self::Number => 40,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub label: String,
    pub kind: Kind,
    pub required: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
}

impl Field {
    /// The part that is wrong (`label` or `options`) and why.
    pub fn validate_definition(&self) -> Result<(), (&'static str, &'static str)> {
        let label = self.label.trim();
        if label.is_empty() || label.chars().count() > 80 {
            return Err(("label", "Each field needs a label of up to 80 characters."));
        }
        if self.kind == Kind::Select {
            if !(1..=MAX_SELECT_OPTIONS).contains(&self.options.len()) {
                return Err(("options", "Select fields need between 1 and 30 options."));
            }
            let mut seen = BTreeMap::new();
            for option in &self.options {
                let option = option.trim();
                if option.is_empty() || option.chars().count() > 80 {
                    return Err((
                        "options",
                        "Each select option needs a label of up to 80 characters.",
                    ));
                }
                if seen.insert(option, ()).is_some() {
                    return Err(("options", "Select options must be unique."));
                }
            }
        } else if !self.options.is_empty() {
            return Err(("options", "Only select fields can have options."));
        }
        Ok(())
    }
}

pub fn valid_email(value: &str) -> bool {
    value.split_once('@').is_some_and(|(local, domain)| {
        !local.is_empty()
            && !domain.is_empty()
            && !domain.contains('@')
            && !value.chars().any(|c| c.is_whitespace() || c.is_control())
    })
}

pub fn valid_url(value: &str) -> bool {
    Url::parse(value).is_ok_and(|url| {
        matches!(url.scheme(), "http" | "https")
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
    })
}

pub fn valid_tel(value: &str) -> bool {
    let chars: Vec<char> = value.chars().collect();
    if chars.is_empty() {
        return true;
    }
    let digits = chars.iter().filter(|c| c.is_ascii_digit()).count();
    digits >= 3
        && chars
            .iter()
            .all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | ' ' | '(' | ')' | '.' | '/'))
}

pub fn valid_number(value: &str) -> bool {
    value.parse::<f64>().is_ok_and(|n| n.is_finite())
}

pub fn validate_answers(
    fields: &[Field],
    values: &BTreeMap<String, String>,
) -> Result<Vec<String>, String> {
    let mut answers = Vec::with_capacity(fields.len());
    let mut matched = 0;
    for (index, field) in fields.iter().enumerate() {
        let value = values.get(&format!("field{index}"));
        matched += usize::from(value.is_some());
        let value = value.map_or("", |value| value.trim());
        if value.chars().count() > field.kind.limit() {
            return Err(format!("{} is too long.", field.label));
        }
        if field.required && value.is_empty() {
            return Err(format!("{} is required.", field.label));
        }
        if value.is_empty() {
            answers.push(String::new());
            continue;
        }
        match field.kind {
            Kind::Email if !valid_email(value) => {
                return Err(format!("Enter a valid email address for {}.", field.label));
            }
            Kind::Url if !valid_url(value) => {
                return Err(format!("Enter a valid URL for {}.", field.label));
            }
            Kind::Tel if !valid_tel(value) => {
                return Err(format!("Enter a valid phone number for {}.", field.label));
            }
            Kind::Number if !valid_number(value) => {
                return Err(format!("Enter a valid number for {}.", field.label));
            }
            Kind::Select => {
                let allowed = field.options.iter().any(|option| option.trim() == value);
                if !allowed {
                    return Err(format!("Choose a listed option for {}.", field.label));
                }
            }
            Kind::Checkbox => {
                let checked = matches!(
                    value.to_ascii_lowercase().as_str(),
                    "yes" | "on" | "true" | "1"
                );
                if field.required && !checked {
                    return Err(format!("{} is required.", field.label));
                }
                answers.push(if checked { "yes".into() } else { String::new() });
                continue;
            }
            _ => {}
        }
        answers.push(value.to_owned());
    }
    if matched != values.len() {
        return Err("The submission included an unknown field.".into());
    }
    Ok(answers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_required_email_and_rejects_unknown_fields() {
        let fields = [Field {
            label: "Email".into(),
            kind: Kind::Email,
            required: true,
            options: vec![],
        }];
        let mut values = BTreeMap::new();
        assert!(validate_answers(&fields, &values).is_err());
        values.insert("field0".into(), "not an address".into());
        assert!(validate_answers(&fields, &values).is_err());
        values.insert("field0".into(), " person@example.org ".into());
        assert_eq!(
            validate_answers(&fields, &values).unwrap(),
            ["person@example.org"]
        );
        values.insert("extra".into(), "unexpected".into());
        assert!(validate_answers(&fields, &values).is_err());
    }

    #[test]
    fn validates_new_field_kinds() {
        let fields = [
            Field {
                label: "Choice".into(),
                kind: Kind::Select,
                required: true,
                options: vec!["Red".into(), "Blue".into()],
            },
            Field {
                label: "Agree".into(),
                kind: Kind::Checkbox,
                required: true,
                options: vec![],
            },
            Field {
                label: "Site".into(),
                kind: Kind::Url,
                required: true,
                options: vec![],
            },
            Field {
                label: "Qty".into(),
                kind: Kind::Number,
                required: true,
                options: vec![],
            },
            Field {
                label: "Phone".into(),
                kind: Kind::Tel,
                required: false,
                options: vec![],
            },
        ];
        let mut values = BTreeMap::new();
        values.insert("field0".into(), "Green".into());
        values.insert("field1".into(), "yes".into());
        values.insert("field2".into(), "https://example.com".into());
        values.insert("field3".into(), "3".into());
        assert!(validate_answers(&fields, &values).is_err());
        values.insert("field0".into(), "Blue".into());
        assert_eq!(
            validate_answers(&fields, &values).unwrap(),
            ["Blue", "yes", "https://example.com", "3", ""]
        );
        values.insert("field4".into(), "nope".into());
        assert!(validate_answers(&fields, &values).is_err());
        values.insert("field4".into(), "+1 (555) 010-1234".into());
        values.insert("field2".into(), "javascript:alert(1)".into());
        assert!(validate_answers(&fields, &values).is_err());
    }

    #[test]
    fn select_definitions_need_unique_options() {
        let mut field = Field {
            label: "Color".into(),
            kind: Kind::Select,
            required: true,
            options: vec!["Red".into()],
        };
        assert!(field.validate_definition().is_ok());
        field.options.push("Red".into());
        assert!(field.validate_definition().is_err());
        field.options = vec![];
        assert!(field.validate_definition().is_err());
        field.kind = Kind::Text;
        field.options = vec!["x".into()];
        assert!(field.validate_definition().is_err());
    }
}
