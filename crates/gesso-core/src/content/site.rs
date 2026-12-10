use super::id::{require_nonempty, validate_domain, validate_id};
use super::ValidationError;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A site Gesso CMS manages. `settings` is a JSON object of site-level options.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Site {
    pub id: String,
    pub name: String,
    pub domain: String,
    #[serde(default)]
    pub settings: Map<String, Value>,
    pub created_at: i64,
}

impl Site {
    pub fn validate(&self) -> Result<(), ValidationError> {
        validate_id(&self.id)?;
        require_nonempty(&self.name, "name")?;
        validate_domain(&self.domain)?;
        Ok(())
    }
}
