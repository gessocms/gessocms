//! Asks for an index of a field that public lists are filtered by again and
//! again. See `gesso_db::field_indexes`.

use crate::host::switch::Switch;
use gesso_core::content::Field;
use gesso_db::field_indexes::build;
use gesso_db::published::ItemQuery;
use gesso_db::DbError;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

/// Questions to the database before a field is worth an index.
const OFTEN: u32 = 10;
/// Fields that are counted at a time. More than a site filters by.
const COUNTED: usize = 256;

/// How often each field was asked for, by id and key, because an index knows
/// the key too.
#[derive(Clone)]
pub(crate) struct Used {
    counts: Arc<Mutex<HashMap<(String, String), u32>>>,
    switch: Arc<Switch>,
}

impl Used {
    pub(crate) fn new(switch: Arc<Switch>) -> Self {
        Self {
            counts: Arc::default(),
            switch,
        }
    }

    /// Count this question. With the tenth about one field its index is made,
    /// while everything else goes on. The answer says whether it began.
    ///
    /// Nothing is counted while the site is closed to changes, so nothing has
    /// to wait for the day it opens again.
    pub(crate) fn note(&self, pool: &SqlitePool, query: &ItemQuery<'_>) -> bool {
        let Some(field) = query.helped_by() else {
            return false;
        };
        if self.switch.now().read_only() {
            return false;
        }
        let count = {
            let mut counts = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
            if counts.len() >= COUNTED {
                counts.clear();
            }
            let count = counts
                .entry((field.id.clone(), field.key.clone()))
                .or_default();
            *count = count.saturating_add(1);
            *count
        };
        // Again after ten times as many, since the collection may have grown.
        let ask = count >= OFTEN
            && count
                .checked_ilog10()
                .is_some_and(|n| 10u32.pow(n) == count);
        if ask {
            tokio::spawn(make(self.switch.clone(), pool.clone(), field.clone()));
        }
        ask
    }
}

async fn make(switch: Arc<Switch>, pool: SqlitePool, field: Field) {
    let made = async {
        let tx = gesso_db::begin_immediate(&pool).await?;
        // Closed while this waited for its turn.
        match switch.now().read_only() {
            true => Ok::<_, DbError>(false),
            false => build(tx, &field).await,
        }
    };
    match made.await {
        Ok(true) => tracing::info!(field = %field.key, "this field has an index for lists now"),
        Ok(false) => {}
        // Lists work without it.
        Err(error) => tracing::warn!(%error, field = %field.key, "could not index a field"),
    }
}

#[cfg(test)]
mod tests {
    use crate::testkit::App;
    use serde_json::json;
    use std::time::Duration;

    /// The indexes of fields there are.
    async fn count(app: &App) -> i64 {
        sqlx::query_scalar("SELECT count(*) FROM sqlite_master WHERE name LIKE 'live_by_%'")
            .fetch_one(&app.pool)
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn the_tenth_question_about_a_long_collection_makes_an_index() {
        let app = App::new().await;
        let owner = app.person("olga", "owner").await;
        let body = json!({ "name": "Things" });
        let made = owner.post("/sites/s/collections", body).await.expect(201);
        let id = made.json()["id"].as_str().unwrap().to_owned();
        for (name, kind) in [("Price", "number"), ("Weight", "number")] {
            let field = json!({ "name": name, "type": kind });
            let path = format!("/collections/{id}/fields");
            owner.post(&path, field).await.expect(201);
        }
        sqlx::query(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
             INSERT INTO items (id, collection_id, slug, data_json, created_at, updated_at,
                 published_slug, published_data_json, published_seo_json, published_at, first_published_at)
             SELECT printf('%026d', i), ?1, 's' || i, d, 1, 1, 's' || i, d, '{}', i, i
             FROM (SELECT i, json_object('title', 't', 'price', i, 'weight', i) AS d FROM n)",
        )
        .bind(&id)
        .execute(&app.pool)
        .await
        .unwrap();
        let ask = async |what: &str| {
            let path = format!("/api/v1/collections/things/items?{what}");
            owner.get(&path).await.expect(200).json()["page"]["total"].clone()
        };
        for _ in 0..12 {
            // Neither of these is helped by one.
            ask("sort=price").await;
            ask("filter%5Bweight%5D%5Bne%5D=3").await;
        }
        for n in 0..9 {
            assert_eq!(
                ask(&format!("filter%5Bprice%5D={n}")).await,
                i64::from(n > 0)
            );
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(count(&app).await, 0);
        // A site that is closed to changes gets none, however often it is asked.
        let switch = |on: bool| json!({ "readOnly": on, "offline": false });
        owner.put("/switch", switch(true)).await.expect(200);
        for n in 10..30 {
            ask(&format!("filter%5Bprice%5D={n}")).await;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(count(&app).await, 0);
        owner.put("/switch", switch(false)).await.expect(200);
        ask("filter%5Bprice%5D=5").await;
        for _ in 0..200 {
            if count(&app).await == 1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(count(&app).await, 1);
        assert_eq!(ask("filter%5Bprice%5D%5Blte%5D=5").await, 5);
    }
}
