use super::id::{require_nonempty, validate_domain, validate_id};
use super::ValidationError;
use crate::zone::Zone;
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

/// Key in `settings` of the time zone somebody chose.
pub const ZONE_KEY: &str = "time_zone";

/// Key in `settings` of the starter that the site was made from. Sites from
/// before this was kept have none.
pub const STARTER_KEY: &str = "starter";

impl Site {
    /// The starter that somebody chose for this site.
    pub fn starter(&self) -> Option<&str> {
        self.settings.get(STARTER_KEY)?.as_str()
    }

    /// Name of the chosen time zone, or `None` while nobody has chosen.
    pub fn chosen_zone(&self) -> Option<&str> {
        self.settings.get(ZONE_KEY)?.as_str()
    }

    /// The zone that visitors read days and times in. UTC until somebody
    /// chooses one.
    pub fn time_zone(&self) -> Zone {
        Zone::of(self.chosen_zone())
    }

    pub fn validate(&self) -> Result<(), ValidationError> {
        validate_id(&self.id)?;
        require_nonempty(&self.name, "name")?;
        validate_domain(&self.domain)?;
        Ok(())
    }
}
