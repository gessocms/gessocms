//! Per-user cap on AI prompt calls. Separate from the process-wide IP bucket.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const WINDOW: Duration = Duration::from_secs(60);
/// Room for one short question after the other, such as a text in three versions.
const MAX_CALLS: usize = 20;
const MAX_USERS: usize = 4096;

#[derive(Default)]
pub struct AiLimiter {
    inner: Mutex<HashMap<String, Vec<Instant>>>,
}

impl AiLimiter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn allow(&self, user_id: &str) -> bool {
        let mut map = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        if !map.contains_key(user_id) && map.len() >= MAX_USERS {
            if let Some(oldest) = map
                .iter()
                .min_by_key(|(_, hits)| hits.last().copied().unwrap_or(now))
                .map(|(id, _)| id.clone())
            {
                map.remove(&oldest);
            }
        }
        let hits = map.entry(user_id.to_owned()).or_default();
        hits.retain(|t| now.saturating_duration_since(*t) < WINDOW);
        if hits.len() >= MAX_CALLS {
            return false;
        }
        hits.push(now);
        true
    }
}
