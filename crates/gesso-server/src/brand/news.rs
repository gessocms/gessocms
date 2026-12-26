//! "Something is new": the only thing that head office says without being
//! asked. It holds no content and no address, so the worst that a false one
//! could do is one question too many.

use super::sign::{self, Says};
use super::{call, unseal, Trouble};
use crate::http::AppState;
use gesso_db::brand::office::{Location, Office};
use serde::{Deserialize, Serialize};
use serde_json::json;

/// How far the clocks of two servers can be apart.
const DRIFT_MS: i64 = 10 * 60 * 1000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct News {
    pub brand: String,
    pub location: String,
    pub at: i64,
    pub signature: String,
}

impl News {
    fn text(&self) -> String {
        format!("{}\n{}\n{}", self.brand, self.location, self.at)
    }

    pub fn is_true(&self, key: &str) -> bool {
        (gesso_db::now_ms() - self.at).abs() < DRIFT_MS
            && sign::is_signed(key, Says::News, &self.text(), &self.signature)
    }
}

pub(super) fn write(state: &AppState, office: &Office, location: &str) -> Result<News, Trouble> {
    let secret = unseal(state.secret.as_ref(), &office.brand_id, &office.sealed_key)?;
    let mut news = News {
        brand: office.brand_id.clone(),
        location: location.to_owned(),
        at: gesso_db::now_ms(),
        signature: String::new(),
    };
    news.signature = sign::sign(&secret, Says::News, &news.text())
        .ok_or_else(|| Trouble::Said("The news could not be signed.".into()))?;
    Ok(news)
}

pub(super) async fn tell(
    state: &AppState,
    office: &Office,
    location: &Location,
) -> Result<(), Trouble> {
    let news = write(state, office, &location.id)?;
    let address = location.address.as_deref().unwrap_or_default();
    call(state, address, "news", None, &json!(news), 4096)
        .await
        .map(drop)
}
