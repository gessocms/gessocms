//! Indexes for fields that public lists are filtered by.
//!
//! Most fields never need one, and each makes every save a little slower. So
//! none is there from the start: the server asks for one after a field of a
//! long collection was filtered by a few times, see [`build`]. It covers the
//! live items of that one collection.
//!
//! An index answers a question only when both say the value in the same words,
//! which [`value`] has for the two.

use crate::{DbError, Tx};
use gesso_core::content::{validate_field_key, validate_id, Field, FieldType, FilterOp};
use sqlx::{AssertSqlSafe, SqliteConnection};

/// A collection with fewer live items is read as fast without one.
pub const LONG: i64 = 1000;
/// Most indexes of one collection.
pub const MOST: usize = 8;

const NAME: &str = "live_by_";

/// The value of `field` in the row `l` of `live_items`, or in the row an index
/// is about. The key is written into it, because an index has no parameters.
pub(crate) fn value(field: &Field, row: &str) -> Result<String, DbError> {
    validate_field_key(&field.key)?;
    Ok(format!(
        "json_extract({row}short_json, '$.\"{}\"')",
        field.key
    ))
}

/// Whether the short values of an item are enough to compare `field` with this
/// text or number. A long text is not among them.
pub(crate) fn fits(field: &Field, op: FilterOp, text: Option<&str>) -> bool {
    use FieldType::*;
    let order = matches!(
        op,
        FilterOp::Lt | FilterOp::Lte | FilterOp::Gt | FilterOp::Gte
    );
    match field.field_type {
        Number | Bool | Date => op == FilterOp::Eq || order,
        // A day stands for all of it, which these two know by themselves.
        DateTime => match text.map(str::len) {
            Some(10) => matches!(op, FilterOp::Lt | FilterOp::Gte),
            _ => op == FilterOp::Eq || order,
        },
        Select if field.options.multiple => false,
        // `{}` stands for a text that was too long, and is never equal to a
        // short one.
        Select | Reference | Text | LongText | Url | Email | Color => {
            op == FilterOp::Eq && text.is_some_and(|text| text != "{}" && text.len() <= 400)
        }
        _ => false,
    }
}

fn name(field: &Field) -> Result<String, DbError> {
    validate_id(&field.id)?;
    validate_field_key(&field.key)?;
    Ok(format!("{NAME}{}_{}", field.id, field.key))
}

async fn names(conn: &mut SqliteConnection) -> Result<Vec<String>, DbError> {
    let sql = "SELECT name FROM sqlite_master WHERE type = 'index' AND substr(name, 1, ?2) = ?1";
    let found = sqlx::query_scalar(sql).bind(NAME).bind(NAME.len() as i64);
    Ok(found.fetch_all(conn).await?)
}

/// Make the index of `field`, unless its collection is short or has enough.
/// Says whether there is one now. Saves wait meanwhile: about a tenth of a
/// second for 100,000 items. The caller brings the turn at the database, since
/// it knows whether anything may be written now.
pub async fn build(mut tx: Tx, field: &Field) -> Result<bool, DbError> {
    let long: bool = sqlx::query_scalar(
        "SELECT count(*) = ?2 FROM (SELECT 1 FROM live_items WHERE collection_id = ?1 LIMIT ?2)",
    )
    .bind(&field.collection_id)
    .bind(LONG)
    .fetch_one(&mut *tx)
    .await?;
    // It may have been renamed or deleted since the question.
    let there: bool =
        sqlx::query_scalar("SELECT count(*) = 1 FROM fields WHERE id = ? AND key = ? AND type = ?")
            .bind(&field.id)
            .bind(&field.key)
            .bind(field.field_type.as_str())
            .fetch_one(&mut *tx)
            .await?;
    if !long || !there {
        return Ok(false);
    }
    tidy_in(&mut tx).await?;
    let own = name(field)?;
    let all = names(&mut tx).await?;
    if all.contains(&own) {
        return Ok(true);
    }
    let same: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM json_each(?1) n JOIN fields f ON n.value = ?2 || f.id || '_' || f.key
         WHERE f.collection_id = ?3",
    )
    .bind(serde_json::to_string(&all)?)
    .bind(NAME)
    .bind(&field.collection_id)
    .fetch_one(&mut *tx)
    .await?;
    if same >= MOST as i64 {
        return Ok(false);
    }
    validate_id(&field.collection_id)?;
    let sql = format!(
        "CREATE INDEX {own} ON live_items (collection_id, {}) WHERE collection_id = '{}'",
        value(field, "")?,
        field.collection_id
    );
    sqlx::query(AssertSqlSafe(sql)).execute(&mut *tx).await?;
    // SQLite takes the primary key of a table it knows nothing about. A look
    // at a few hundred rows is enough for it to see which is better.
    for look in ["PRAGMA analysis_limit = 400", "ANALYZE live_items"] {
        sqlx::query(look).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(true)
}

/// Take away the indexes of fields that are gone or have another key.
pub(crate) async fn tidy_in(conn: &mut SqliteConnection) -> Result<(), DbError> {
    let all = names(conn).await?;
    if all.is_empty() {
        return Ok(());
    }
    let left: Vec<String> = sqlx::query_scalar(
        "SELECT n.value FROM json_each(?1) n
         WHERE NOT EXISTS (SELECT 1 FROM fields f WHERE n.value = ?2 || f.id || '_' || f.key)",
    )
    .bind(serde_json::to_string(&all)?)
    .bind(NAME)
    .fetch_all(&mut *conn)
    .await?;
    for name in left {
        // A name this module gave: an id and a key.
        let sql = format!("DROP INDEX \"{}\"", name.replace('"', ""));
        sqlx::query(AssertSqlSafe(sql)).execute(&mut *conn).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::published::{list_items, plan_of, FilterValue, ItemFilter, ItemKey, ItemQuery};
    use crate::{begin_immediate, collections, sites, test_pool};
    use gesso_core::content::{new_id, Collection, Settings, Site};
    use sqlx::SqlitePool;

    async fn make(pool: &SqlitePool, field: &Field) -> Result<bool, DbError> {
        build(begin_immediate(pool).await?, field).await
    }

    async fn long(pool: &SqlitePool, count: i64) -> (Collection, Vec<Field>) {
        let site = Site {
            id: new_id(),
            name: "S".into(),
            domain: "s.test".into(),
            created_at: 1,
            settings: Default::default(),
        };
        let site = sites::create(pool, site).await.unwrap();
        let of = Collection {
            id: new_id(),
            site_id: site.id,
            name: "Things".into(),
            slug: "things".into(),
            singular_name: String::new(),
            description: String::new(),
            route: None,
            title_field: None,
            template_page_id: None,
            settings: Settings::default(),
        };
        let of = collections::create(pool, of).await.unwrap();
        let mut fields = Vec::new();
        for (key, field_type) in [
            ("price", FieldType::Number),
            ("sku", FieldType::Text),
            ("at", FieldType::DateTime),
        ] {
            let field = Field {
                id: new_id(),
                collection_id: of.id.clone(),
                key: key.into(),
                name: key.into(),
                field_type,
                required: false,
                position: 0,
                help: String::new(),
                options: Default::default(),
            };
            fields.push(collections::create_field(pool, field).await.unwrap());
        }
        // Every tenth has a text that is too long for the short values.
        sqlx::query(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < ?2)
             INSERT INTO items (id, collection_id, slug, data_json, created_at, updated_at,
                 published_slug, published_data_json, published_seo_json, published_at, first_published_at)
             SELECT printf('%026d', i), ?1, 's' || i, d, 1, 1, 's' || i, d, '{}', i, i FROM (
                 SELECT i, json_object('price', i % 100,
                     'sku', iif(i % 10 = 0, 'A' || hex(zeroblob(300)), 'sku-' || (i % 500)),
                     'at', printf('2025-%02d-%02dT10:00:00Z', 1 + i % 12, 1 + i % 28)) AS d FROM n)",
        )
        .bind(&of.id)
        .bind(count)
        .execute(pool)
        .await
        .unwrap();
        (of, fields)
    }

    fn asking<'a>(field: &'a Field, op: FilterOp, value: FilterValue) -> ItemQuery<'a> {
        ItemQuery {
            filters: vec![ItemFilter {
                key: ItemKey::Field(field),
                op,
                value: Some(value),
                through: None,
            }],
            limit: 5,
            ..ItemQuery::default()
        }
    }

    async fn total(
        pool: &SqlitePool,
        of: &Collection,
        field: &Field,
        op: FilterOp,
        value: FilterValue,
    ) -> i64 {
        let query = asking(field, op, value);
        list_items(pool, &of.id, &query)
            .await
            .unwrap()
            .total
            .unwrap()
    }

    #[tokio::test]
    async fn answers_are_the_same_with_and_without_an_index() {
        let pool = test_pool().await;
        let (of, fields) = long(&pool, 2000).await;
        let text = |s: &str| FilterValue::Text(s.to_owned());
        // The longest that can be asked for.
        let long = format!("A{}", "0".repeat(255));
        let asks = [
            (0, FilterValue::Number(7.0)),
            (0, FilterValue::Number(1e9)),
            (1, text("sku-3")),
            (1, text("{}")),
            (1, text(&long)),
            (2, text("2025-06-10")),
            (2, text("2025-06-10T10:00:00Z")),
        ];
        let ops = [
            FilterOp::Eq,
            FilterOp::Ne,
            FilterOp::Lt,
            FilterOp::Lte,
            FilterOp::Gt,
            FilterOp::Gte,
        ];
        let mut before = Vec::new();
        for (field, value) in &asks {
            for op in ops {
                before.push(total(&pool, &of, &fields[*field], op, value.clone()).await);
            }
        }
        assert_eq!(before[0], 20);
        for field in &fields {
            assert!(make(&pool, field).await.unwrap());
            assert!(make(&pool, field).await.unwrap(), "twice is once");
        }
        let mut after = Vec::new();
        for (field, value) in &asks {
            for op in ops {
                after.push(total(&pool, &of, &fields[*field], op, value.clone()).await);
            }
        }
        assert_eq!(before, after);
    }

    #[tokio::test]
    async fn a_question_uses_the_index_of_its_field() {
        let pool = test_pool().await;
        let (of, fields) = long(&pool, LONG).await;
        assert!(make(&pool, &fields[0]).await.unwrap());
        for op in [FilterOp::Eq, FilterOp::Gt] {
            let query = asking(&fields[0], op, FilterValue::Number(7.0));
            let plan = plan_of(&pool, &of.id, &query).await.unwrap();
            assert!(plan.contains(NAME), "{plan}");
        }
        let query = asking(&fields[0], FilterOp::Ne, FilterValue::Number(7.0));
        let plan = plan_of(&pool, &of.id, &query).await.unwrap();
        assert!(!plan.contains(NAME), "{plan}");
    }

    #[tokio::test]
    async fn a_short_collection_gets_none_and_a_field_takes_its_own_along() {
        let pool = test_pool().await;
        let (of, fields) = long(&pool, LONG - 1).await;
        assert!(!make(&pool, &fields[0]).await.unwrap());
        let more = "UPDATE items SET collection_id = collection_id";
        sqlx::query(more).execute(&pool).await.unwrap();
        let one = "INSERT INTO live_items SELECT collection_id, 'x', 'x', 1, 1, 0, NULL, '{}' FROM live_items LIMIT 1";
        sqlx::query(one).execute(&pool).await.unwrap();
        for field in &fields {
            assert!(make(&pool, field).await.unwrap());
        }
        let mut conn = pool.acquire().await.unwrap();
        assert_eq!(names(&mut conn).await.unwrap().len(), 3);
        drop(conn);
        collections::delete_field(&pool, &fields[0].id)
            .await
            .unwrap();
        let mut conn = pool.acquire().await.unwrap();
        assert_eq!(names(&mut conn).await.unwrap().len(), 2);
        let renamed = Field {
            key: "number".into(),
            ..fields[1].clone()
        };
        collections::update_field_in(&mut conn, &renamed, false)
            .await
            .unwrap();
        assert_eq!(names(&mut conn).await.unwrap().len(), 1);
        drop(conn);
        collections::delete(&pool, &of.id).await.unwrap();
        let mut conn = pool.acquire().await.unwrap();
        assert_eq!(names(&mut conn).await.unwrap().len(), 0);
    }
}
