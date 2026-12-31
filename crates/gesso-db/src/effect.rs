//! What a change does to the database, to tell later whether it still does the
//! same.
//!
//! The change is made on trial in a savepoint that is taken back. Triggers that
//! only this connection has, and that go with the savepoint, write down every
//! value that differs. Nobody has to say which tables a change is about, so one
//! that reaches further than anybody thought is noticed too.

use crate::DbError;
use futures_util::TryStreamExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::{AssertSqlSafe, Row, SqliteConnection};
use std::collections::BTreeMap;
use std::fmt::Write;

/// Tables that only say who did what and when, or that repeat others. They say
/// something else each time.
const BESIDE: &[&str] = &[
    "_sqlx_migrations",
    "api_calls",
    "api_changes",
    "appearance_versions",
    "approvals",
    "approved_drafts",
    "asked_reviewers",
    "audit_log",
    "draft_editors",
    "draft_items",
    "editorial_notifications",
    "edits",
    "fact_fills",
    "file_unread",
    "file_uses",
    "live_items",
    "live_links",
    "live_log",
    "looked_drafts",
    "mail_outbox",
    "meta",
    "review_history",
    "review_requests",
    "sessions",
    "text_authors",
    "unread_drafts",
    "versions",
    "webhook_deliveries",
];

/// A trial that is written down.
pub struct Trial {
    since: i64,
}

/// Write down what changes from now on. Call it in a savepoint, and take that
/// back.
pub async fn begin_in(conn: &mut SqliteConnection) -> Result<Trial, DbError> {
    let columns: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT m.name, c.name, c.type, c.pk
         FROM main.sqlite_schema m, pragma_table_info(m.name) c
         WHERE m.type = 'table' AND m.rootpage > 0 AND m.name NOT LIKE 'sqlite~_%' ESCAPE '~'
         ORDER BY m.name, c.cid",
    )
    .fetch_all(&mut *conn)
    .await?;
    let mut tables: BTreeMap<&str, Vec<&(String, String, String, i64)>> = BTreeMap::new();
    for column in &columns {
        if !BESIDE.contains(&column.0.as_str()) {
            tables.entry(&column.0).or_default().push(column);
        }
    }
    let mut sql = String::from(
        "CREATE TEMP TABLE effect_values (about TEXT, step TEXT, id TEXT, part TEXT, was, now);",
    );
    for (table, columns) in tables {
        let keys: Vec<_> = columns.iter().filter(|column| column.3 > 0).collect();
        let numbered = keys.len() == 1 && keys[0].2.eq_ignore_ascii_case("integer");
        for (step, from) in [("INSERT", "NEW"), ("UPDATE", "OLD"), ("DELETE", "OLD")] {
            let of = |column: &str| format!("{from}.{}", quoted(column));
            // The number that a new row gets says nothing.
            let id: Vec<String> = match numbered && step == "INSERT" {
                true => Vec::new(),
                false => keys.iter().map(|column| of(&column.1)).collect(),
            };
            let _ = write!(
                sql,
                "CREATE TEMP TRIGGER {} AFTER {step} ON main.{} BEGIN ",
                quoted(&format!("effect_{table}_{step}")),
                quoted(table),
            );
            for column in columns.iter().map(|column| column.1.as_str()) {
                let counts = matches!(column, "revision");
                // The key of a new row is its name here already.
                let is_key = keys.iter().any(|key| key.1 == column);
                if counts || (is_key && step == "INSERT") {
                    continue;
                }
                let name = quoted(column);
                let (was, now) = match step {
                    "INSERT" => ("NULL".to_owned(), format!("NEW.{name}")),
                    "UPDATE" => (format!("OLD.{name}"), format!("NEW.{name}")),
                    _ => (format!("OLD.{name}"), "NULL".to_owned()),
                };
                let _ = write!(
                    sql,
                    "INSERT INTO effect_values SELECT '{table}', '{step}', json_array({}), '{column}', \
                     {was}, {now} WHERE {was} IS NOT {now}; ",
                    id.join(", "),
                );
            }
            sql.push_str("SELECT 1; END;");
        }
    }
    sqlx::raw_sql(AssertSqlSafe(sql)).execute(conn).await?;
    Ok(Trial {
        since: crate::now_ms(),
    })
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

impl Trial {
    /// Names everything that differs since the trial began. It is the same for
    /// the same change at another time, by somebody else than `who`.
    pub async fn digest_in(
        &self,
        conn: &mut SqliteConnection,
        who: &str,
    ) -> Result<String, DbError> {
        let mut all: Vec<[u8; 32]> = Vec::new();
        self.each_in(conn, who, |mut line| {
            // A row that is there by now gets the same value.
            line[0][1] = Value::Null;
            all.push(Sha256::digest(line.to_string()).into());
        })
        .await?;
        // In which order it was written does not count.
        all.sort_unstable();
        Ok(crate::approvals::digest(&json!(all)))
    }

    /// Each of them: the table, whether the row is new, gone or another, which
    /// row and which column, where in it, and what it was and is. For tests.
    pub async fn lines_in(
        &self,
        conn: &mut SqliteConnection,
        who: &str,
    ) -> Result<Vec<Value>, DbError> {
        let mut out = Vec::new();
        self.each_in(conn, who, |line| out.push(line)).await?;
        Ok(out)
    }

    async fn each_in(
        &self,
        conn: &mut SqliteConnection,
        who: &str,
        mut each: impl FnMut(Value),
    ) -> Result<(), DbError> {
        let time = "SELECT strftime('%Y-%m-%dT%H:%M:%S', ? / 1000, 'unixepoch')";
        let now = crate::now_ms();
        let mut bounds = Vec::with_capacity(2);
        for at in [self.since, now] {
            let said: String = sqlx::query_scalar(time)
                .bind(at)
                .fetch_one(&mut *conn)
                .await?;
            bounds.push(said);
        }
        let plain = Plain {
            who,
            ms: (self.since, now),
            said: (&bounds[0], &bounds[1]),
        };
        const TEXT: &str = "SELECT about, step, id, part,
                CASE typeof(was) WHEN 'blob' THEN hex(was) ELSE CAST(was AS TEXT) END AS was,
                CASE typeof(now) WHEN 'blob' THEN hex(now) ELSE CAST(now AS TEXT) END AS now
             FROM temp.effect_values ORDER BY rowid";
        let mut rows = sqlx::query(TEXT).fetch(conn);
        while let Some(row) = rows.try_next().await? {
            let text = |name: &str| row.try_get::<Option<String>, _>(name);
            let read = |name: &str| -> Result<Value, DbError> {
                Ok(text(name)?.map_or(Value::Null, |text| plain.text(&text)))
            };
            let about = json!([text("about")?, text("step")?, read("id")?, text("part")?]);
            each_part("", &read("was")?, &read("now")?, &mut |at, was, now| {
                // Who wrote there last, and when, says nothing about it.
                let is_mark = *now == json!(NOW) || *now == json!(WHO);
                let was = if is_mark { &Value::Null } else { was };
                each(json!([about, at, was, now]));
            });
        }
        Ok(())
    }
}

/// Every value in a document that differs. The rest of it is no part of the
/// change.
fn each_part(at: &str, was: &Value, now: &Value, each: &mut impl FnMut(&str, &Value, &Value)) {
    let none = &Value::Null;
    match (was, now) {
        _ if was == now => {}
        (Value::Object(old), Value::Object(new)) => {
            for (key, was) in old {
                each_part(
                    &format!("{at}/{key}"),
                    was,
                    new.get(key).unwrap_or(none),
                    each,
                );
            }
            for (key, now) in new.iter().filter(|(key, _)| !old.contains_key(*key)) {
                each_part(&format!("{at}/{key}"), none, now, each);
            }
        }
        (Value::Array(old), Value::Array(new)) if old.len() == new.len() => {
            for (n, (was, now)) in old.iter().zip(new).enumerate() {
                each_part(&format!("{at}/{n}"), was, now, each);
            }
        }
        _ => each(at, was, now),
    }
}

const NOW: &str = "@now";
const WHO: &str = "@who";

/// Values without what is new each time: the time, ids that were made in the
/// trial, and who made it.
struct Plain<'a> {
    who: &'a str,
    ms: (i64, i64),
    said: (&'a str, &'a str),
}

impl Plain<'_> {
    fn text(&self, text: &str) -> Value {
        if text.starts_with(['{', '[']) {
            if let Ok(value) = serde_json::from_str(text) {
                return self.value(value);
            }
        }
        if let Some(word) = self.word(text) {
            return json!(word);
        }
        let is_now = text.parse().is_ok_and(|number| self.is_now(number));
        json!(if is_now { NOW } else { text })
    }

    fn value(&self, value: Value) -> Value {
        match value {
            Value::String(text) => match self.word(&text) {
                Some(word) => json!(word),
                None => Value::String(text),
            },
            Value::Number(number) if number.as_i64().is_some_and(|n| self.is_now(n)) => json!(NOW),
            Value::Array(all) => all.into_iter().map(|one| self.value(one)).collect(),
            Value::Object(all) => {
                let plain = |(key, value): (String, Value)| {
                    let key = self.word(&key).map_or(key, str::to_owned);
                    (key, self.value(value))
                };
                Value::Object(all.into_iter().map(plain).collect())
            }
            other => other,
        }
    }

    fn is_now(&self, number: i64) -> bool {
        let (since, until) = self.ms;
        (since..=until).contains(&number) || (since / 1000..=until / 1000).contains(&number)
    }

    /// What stands for a text that is another one each time.
    fn word(&self, text: &str) -> Option<&'static str> {
        if text == self.who {
            return Some(WHO);
        }
        let made = gesso_core::content::made_at(text);
        if made.is_some_and(|at| (self.ms.0..=self.ms.1).contains(&at)) {
            return Some("@new");
        }
        let said = text.get(..19).map(|text| text.replace(' ', "T"))?;
        (self.said.0 <= said.as_str() && said.as_str() <= self.said.1).then_some(NOW)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gesso_core::content::new_id;
    use sqlx::Connection;

    async fn lines(
        conn: &mut SqliteConnection,
        who: &str,
        change: impl Fn(&str) -> Vec<String>,
    ) -> Vec<Value> {
        let mut trial = conn.begin().await.unwrap();
        let seen = begin_in(&mut trial).await.unwrap();
        for sql in change(who) {
            let sql = AssertSqlSafe(sql);
            sqlx::raw_sql(sql).execute(&mut *trial).await.unwrap();
        }
        let out = seen.lines_in(&mut trial, who).await.unwrap();
        trial.rollback().await.unwrap();
        out
    }

    #[tokio::test]
    async fn it_names_each_value_that_differs_and_nothing_that_is_new_each_time() {
        let pool = crate::connect("sqlite::memory:").await.unwrap();
        let mut conn = pool.acquire().await.unwrap();
        let sql = |sql: &str| AssertSqlSafe(sql.to_owned());
        for made in [
            "INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', 's.test', 0)",
            "INSERT INTO forms (id, site_id, title, fields, settings, created_at)
             VALUES ('f', 's', 'Ask', '[]', '{\"a\":1,\"b\":[1,2]}', 1)",
        ] {
            sqlx::raw_sql(sql(made)).execute(&mut *conn).await.unwrap();
        }
        let change = |who: &str| {
            let now = crate::now_ms();
            vec![
                "UPDATE forms SET title = 'Write', settings = json_set(settings, '$.b[1]', 3)
                 WHERE id = 'f'"
                    .to_owned(),
                format!(
                    "INSERT INTO forms (id, site_id, title, fields, created_at)
                     VALUES ('{}', 's', '{who}', '[]', {now})",
                    new_id()
                ),
            ]
        };
        let once = lines(&mut conn, "olga", change).await;
        let of = |part: &str| {
            let is = |line: &&Value| line[0][1] == "UPDATE" && line[0][3] == part;
            once.iter().filter(is).cloned().collect::<Vec<_>>()
        };
        assert_eq!(of("title").len(), 1);
        assert_eq!(of("settings")[0][1], "/b/1");
        // Somebody else, later, and with something beside it that changed.
        let beside = "UPDATE forms SET settings = '{\"a\":2,\"b\":[1,2]}'";
        sqlx::raw_sql(sql(beside))
            .execute(&mut *conn)
            .await
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        assert_eq!(lines(&mut conn, "eddie", change).await, once);
        // What goes with it is a part of it, and nothing of a trial stays.
        let gone = lines(&mut conn, "olga", |_| vec!["DELETE FROM sites".to_owned()]).await;
        assert!(gone.iter().any(|line| line[0][0] == "forms"));
        let left =
            "SELECT (SELECT count(*) FROM temp.sqlite_schema) + (SELECT count(*) FROM forms)";
        let left: i64 = sqlx::query_scalar(left)
            .fetch_one(&mut *conn)
            .await
            .unwrap();
        assert_eq!(left, 1);
    }
}
