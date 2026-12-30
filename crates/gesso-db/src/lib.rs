//! Storage for GessoCMS.
//!
//! Everything is in one SQLite file. There is no second database to support.

#![forbid(unsafe_code)]

pub mod account;
pub mod addons;
pub mod addresses;
pub mod ai;
pub mod ai_team;
pub mod api_keys;
pub mod appearances;
pub mod approvals;
#[cfg(test)]
mod asked_tests;
pub mod audit;
pub mod bindings;
pub mod brand;
pub mod browsers;
pub mod change_files;
pub mod change_sets;
pub mod changes;
pub mod collections;
pub mod connections;
#[cfg(test)]
mod cost_tests;
pub mod dashboard;
pub mod days;
pub mod deploy;
pub mod drafts;
pub mod effect;
pub mod ends;
pub mod extensions;
pub mod field_indexes;
pub mod glance;
pub mod imports;
pub mod installations;
mod item_path;
pub mod items;
pub mod lifetimes;
pub mod links;
pub mod listing;
pub mod live_log;
pub mod locations;
mod meant;
pub mod media;
pub mod menus;
pub mod meta;
pub mod open;
pub mod own_roles;
#[cfg(test)]
mod own_roles_tests;
pub mod page_templates;
pub mod pages;
pub mod parts;
pub mod passwords;
pub mod pending;
pub mod promotions;
pub mod published;
pub mod redirects;
pub mod releases;
pub mod reset_mails;
pub mod revisions;
pub mod rights;
pub mod scan;
pub mod schedules;
pub mod search;
pub mod sessions;
pub mod sites;
pub mod sso;
#[cfg(test)]
mod sso_tests;
pub mod stamp;
pub mod standing;
mod stop;
pub mod support;
pub mod targets;
pub mod together;
pub mod translations;
pub mod turn;
pub mod two_factor;
pub mod usage;
pub mod users;
pub mod versions;
pub mod views;
pub mod visits;
pub mod wake;
#[cfg(test)]
mod way_back_tests;
pub mod webhooks;

pub use open::Database;
pub use rights::Right;
use sqlx::SqlitePool;
use std::time::{SystemTime, UNIX_EPOCH};
pub use turn::{take as turn, Shut, Tx};

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("database error")]
    Sqlx(#[source] sqlx::Error),
    #[error("migration error")]
    Migrate(#[from] sqlx::migrate::MigrateError),
    #[error(transparent)]
    Validation(#[from] gesso_core::content::ValidationError),
    #[error("json error")]
    Json(#[from] serde_json::Error),
    #[error("column {0} is not a json object")]
    NotAnObject(&'static str),
    /// Somebody else kept the database for too long. Nothing was changed, and
    /// the same again a moment later should work.
    #[error("the database is busy")]
    Busy,
    /// Somebody is about to put another database in place of this one, and
    /// nothing more goes into it. See [`Shut`].
    #[error("nothing may be changed while a backup is put in place")]
    Shut,
    #[error("not found")]
    NotFound,
    #[error("unique constraint violated")]
    Conflict,
    /// The address is in use. Says by what.
    #[error("{}", .0.message())]
    Address(Box<addresses::InTheWay>),
    /// One setting that cannot be stored, with a sentence for the person who
    /// sent it.
    #[error("{field}: {message}")]
    Refused {
        field: &'static str,
        message: String,
    },
    /// Other items still point at the one to delete.
    #[error("{} item(s) point at this one", .0.len())]
    Referenced(Vec<items::Referrer>),
    /// The change of a field would lose content, and nobody accepted that.
    #[error("{} value(s) would be lost", .0.lost)]
    Loss(Box<collections::Conversion>),
    #[error("approval required")]
    ApprovalRequired,
    /// Visitors do not see it, so there is nothing to go back to.
    #[error("nothing of this is on the site")]
    NotPublic,
    /// It was published only once.
    #[error("there is no earlier version")]
    NoEarlier,
    #[error("foreign key constraint violated")]
    ForeignKey,
    #[error("cannot demote or remove the last owner")]
    LastOwner,
    /// Nobody gives rights that they do not have, or takes them from somebody
    /// who has more.
    #[error("more rights than the person has who asks")]
    MoreThanOwn,
    /// It is outside the part of the site that this person works on.
    #[error("outside the part of the site this person works on")]
    Outside,
    /// See [`sso::ways_in`].
    #[error("cannot take the last owner away who can sign in without the identity provider")]
    LastWayIn,
    #[error("the values of this field cannot be converted")]
    SchemaInUse,
    #[error("the title field has to stay a required text")]
    ProtectedField,
    /// The person may write, and this changes the design.
    #[error("{}", .0.message())]
    NeedsDesign(Box<gesso_core::guard::NeedsDesign>),
    /// Head office keeps this the same everywhere. See [`brand`].
    #[error("{}", .0.message())]
    Brand(brand::Lock),
    /// See [`sessions::Asked`]. The session ended in the meantime.
    #[error("the session has ended")]
    SessionEnded,
    /// It lasts, but its role needs a second step now.
    #[error("the session needs a second step")]
    SessionWeak,
    /// The person has another role now, or something else about it changed.
    #[error("the session changed")]
    SessionChanged,
}

impl From<gesso_core::guard::NeedsDesign> for DbError {
    fn from(why: gesso_core::guard::NeedsDesign) -> Self {
        Self::NeedsDesign(Box::new(why))
    }
}

impl DbError {
    /// The disk is full, or the database reached the size it is limited to
    /// ([`open::limit`]).
    pub fn is_full(&self) -> bool {
        let Self::Sqlx(sqlx::Error::Database(e)) = self else {
            return false;
        };
        let code = e.code().and_then(|c| c.parse::<i64>().ok());
        // The second: no room for the index that readers share (`-shm`).
        code.is_some_and(|c| c & 0xff == 13 || c == 4874)
    }
}

impl From<sqlx::Error> for DbError {
    fn from(err: sqlx::Error) -> Self {
        map_db_err(err)
    }
}

pub(crate) fn map_db_err(err: sqlx::Error) -> DbError {
    if matches!(err, sqlx::Error::PoolTimedOut) {
        return DbError::Busy;
    }
    if let sqlx::Error::Database(e) = &err {
        if open::is_busy(e.code().as_deref()) {
            return DbError::Busy;
        }
        if let Some(lock) = brand::Lock::of(e.message()) {
            return DbError::Brand(lock);
        }
        if e.is_unique_violation() {
            return DbError::Conflict;
        }
        if e.is_foreign_key_violation() {
            return DbError::ForeignKey;
        }
    }
    DbError::Sqlx(err)
}

pub fn now_ms() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or_default(),
    )
    .unwrap_or(i64::MAX)
}

pub(crate) fn clamp_limit(limit: i64) -> i64 {
    const DEFAULT: i64 = 50;
    const MAX: i64 = 200;
    if limit <= 0 {
        DEFAULT
    } else {
        limit.min(MAX)
    }
}

pub(crate) fn parse_object(
    json: &str,
    column: &'static str,
) -> Result<serde_json::Map<String, serde_json::Value>, DbError> {
    match serde_json::from_str(json)? {
        serde_json::Value::Object(map) => Ok(map),
        _ => Err(DbError::NotAnObject(column)),
    }
}

/// [`parse_object`] with only the keys that `keep` wants. The values of the
/// others are skipped, not read into memory.
pub(crate) fn parse_some(
    json: &str,
    column: &'static str,
    keep: &dyn Fn(&str) -> bool,
) -> Result<serde_json::Map<String, serde_json::Value>, DbError> {
    struct Keep<'k>(&'k dyn Fn(&str) -> bool);
    impl<'de> serde::de::Visitor<'de> for Keep<'_> {
        type Value = serde_json::Map<String, serde_json::Value>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an object")
        }

        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            let mut out = serde_json::Map::new();
            while let Some(key) = map.next_key::<String>()? {
                if (self.0)(&key) {
                    out.insert(key, map.next_value()?);
                } else {
                    map.next_value::<serde::de::IgnoredAny>()?;
                }
            }
            Ok(out)
        }
    }
    let mut from = serde_json::Deserializer::from_str(json);
    let read = serde::Deserializer::deserialize_map(&mut from, Keep(keep));
    match read.and_then(|map| from.end().map(|()| map)) {
        Err(error) if error.is_data() => Err(DbError::NotAnObject(column)),
        read => Ok(read?),
    }
}

/// Bytes of content after which a page of items ends early. An item may hold
/// a megabyte, and a page has up to 200 of them.
pub(crate) const MAX_PAGE_BYTES: usize = 4 * 1024 * 1024;

/// A transaction that writes, once it is this one's turn. See [`turn`].
pub async fn begin_immediate(pool: &SqlitePool) -> Result<Tx, DbError> {
    Tx::begin(pool).await
}

/// Open the database, creating the file if it is missing, and run migrations.
///
/// `url` looks like `sqlite://gesso.db` or `sqlite::memory:`. The server goes
/// through [`open`] instead, which also takes plain paths. This is for tests and
/// tools. They make thousands of new databases, so the migrations run once and
/// each new one begins as a copy of the result.
pub async fn connect(url: &str) -> Result<SqlitePool, DbError> {
    static NEW: tokio::sync::OnceCell<Vec<u8>> = tokio::sync::OnceCell::const_new();
    let made = async || {
        let pool = open::open(&open::Database::Url("sqlite::memory:".into()), true).await?;
        open::migrate(&pool).await?;
        let bytes = pool.acquire().await?.serialize(None).await?;
        Ok::<_, DbError>(bytes.as_ref().to_vec())
    };
    let db = open::Database::Url(url.to_owned());
    let new = NEW.get_or_try_init(made).await?;
    if let Some(file) = db.file().filter(|file| !file.exists()) {
        std::fs::write(file, new).map_err(sqlx::Error::from)?;
    }
    let pool = open::open(&db, true).await?;
    if db.in_memory() {
        let copy = sqlx::sqlite::SqliteOwnedBuf::try_from(new.as_slice())?;
        pool.acquire().await?.deserialize(None, copy, false).await?;
    }
    open::migrate(&pool).await?;
    Ok(pool)
}

#[cfg(test)]
pub(crate) async fn test_pool() -> SqlitePool {
    connect("sqlite::memory:").await.expect("connect test db")
}

#[cfg(test)]
mod tests {
    use super::*;
    use gesso_core::content::new_id;

    #[tokio::test]
    async fn migrations_run_on_a_fresh_database() {
        let pool = connect("sqlite::memory:").await.unwrap();
        let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM meta")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 1);
        let (sites,): (i64,) = sqlx::query_as(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'sites'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(sites, 1);
    }

    #[tokio::test]
    async fn migrations_are_idempotent_on_restart() {
        let path = std::env::temp_dir().join(format!("gesso-mig-{}.db", new_id()));
        let url = format!("sqlite://{}", path.display());
        connect(&url).await.unwrap();
        connect(&url).await.unwrap();
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    /// A database as it was before this migration.
    async fn before(version: i64) -> SqlitePool {
        let memory = Database::Url("sqlite::memory:".into());
        let pool = open::open(&memory, true).await.unwrap();
        let mut old = sqlx::migrate!("./migrations");
        let some = old.iter().filter(|one| one.version < version);
        old.migrations = some.cloned().collect();
        old.run(&pool).await.unwrap();
        pool
    }

    #[tokio::test]
    async fn waiting_mail_finds_its_member_by_the_address() {
        let pool = before(69).await;
        sqlx::raw_sql(
            "INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', 's.test', 1);
             INSERT INTO users (id, name, role, created_at, email)
                 VALUES ('ada', 'A', 'editor', 1, 'ada@s.test');
             INSERT INTO mail_outbox (site_id, recipient, subject, body, next_attempt_at, created_at)
                 VALUES ('s', 'Ada@s.test', 'One', '', 1, 1), ('s', 'ada@s.test', 'Two', '', 1, 1),
                        ('s', 'left@s.test', 'Three', '', 1, 1);
             INSERT INTO mail_outbox (site_id, member_id, after_message, recipient, subject, body,
                                      next_attempt_at, created_at)
                 VALUES ('s', 'ada', 4, '', 'Guests', '', 1, 1);",
        )
        .execute(&pool)
        .await
        .unwrap();
        open::migrate(&pool).await.unwrap();
        let left: Vec<String> = sqlx::query_scalar("SELECT subject FROM mail_outbox ORDER BY id")
            .fetch_all(&pool)
            .await
            .unwrap();
        assert_eq!(left, ["One", "Two", "Guests"]);
        sqlx::query("DELETE FROM users")
            .execute(&pool)
            .await
            .unwrap();
        let left: i64 = sqlx::query_scalar("SELECT count(*) FROM mail_outbox")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(left, 0);
    }

    #[tokio::test]
    async fn sign_ins_with_a_provider_from_before_count_as_weak() {
        let pool = before(68).await;
        sqlx::raw_sql(
            "INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', 's.test', 1);
             INSERT INTO users (id, name, role, created_at)
                 VALUES ('only', 'O', 'editor', 1), ('key', 'K', 'editor', 1),
                        ('app', 'A', 'editor', 1), ('begun', 'B', 'editor', 1),
                        ('local', 'L', 'editor', 1);
             INSERT INTO sso_identities (issuer, subject, user_id, created_at)
                 SELECT 'https://id.test', id, id, 1 FROM users WHERE id <> 'local';
             INSERT INTO passkeys (credential_id, user_id, public_key, sign_count, created_at)
                 VALUES (x'01', 'key', x'01', 0, 1);
             INSERT INTO two_factor (user_id, nonce, ciphertext, enabled_at, created_at)
                 VALUES ('app', zeroblob(12), zeroblob(48), 1, 1),
                        ('begun', zeroblob(12), zeroblob(48), NULL, 1);
             INSERT INTO sessions (token_hash, user_id, created_at, expires_at, strong, method)
                 SELECT randomblob(32), id, 1, 2, 1, 'sso' FROM users WHERE id <> 'local';
             INSERT INTO sessions (token_hash, user_id, created_at, expires_at, strong, method)
                 VALUES (randomblob(32), 'key', 1, 2, 1, 'passkey'),
                        (randomblob(32), 'local', 1, 2, 1, 'password');
             INSERT INTO ai_connections (id, site_id, user_id, kind, name, level, strong, token_hash, created_at)
                 SELECT id, 's', id, 'key', 'K', 'look', 1, randomblob(32), 1 FROM users;
             INSERT INTO ai_codes (code_hash, site_id, user_id, name, client_id, host,
                     redirect_uri, challenge, level, strong, replaces, expires_at)
                 SELECT randomblob(32), 's', id, 'A', 'c', 'h', 'r', 'c', 'look', 1, 0, 9 FROM users;",
        )
        .execute(&pool)
        .await
        .unwrap();
        open::migrate(&pool).await.unwrap();
        for (query, wanted) in [
            (
                "SELECT user_id || ' ' || method FROM sessions WHERE strong = 1 ORDER BY user_id",
                ["key passkey", "local password"].as_slice(),
            ),
            (
                "SELECT user_id FROM ai_connections WHERE strong = 1 ORDER BY user_id",
                &["app", "key", "local"],
            ),
            (
                "SELECT user_id FROM ai_codes WHERE strong = 1 ORDER BY user_id",
                &["app", "key", "local"],
            ),
        ] {
            let found: Vec<String> = sqlx::query_scalar(query).fetch_all(&pool).await.unwrap();
            assert_eq!(found, wanted, "{query}");
        }
    }

    #[tokio::test]
    async fn the_governance_migrations_keep_what_was_there() {
        let pool = before(29).await;
        sqlx::raw_sql(
            r#"
            INSERT INTO users (id, name, role, created_at)
                VALUES ('u1', 'Ann', 'owner', 1), ('u2', 'Bo', 'editor', 1), ('u3', 'Cy', 'viewer', 1);
            INSERT INTO sessions (token_hash, user_id, created_at, expires_at, strong)
                VALUES (zeroblob(32), 'u2', 1, 2, 1);
            INSERT INTO two_factor (user_id, nonce, ciphertext, enabled_at, created_at)
                VALUES ('u2', zeroblob(12), zeroblob(48), 1, 1);
            INSERT INTO invites (token_hash, role, created_by, created_at, expires_at)
                VALUES (zeroblob(32), 'editor', 'u1', 1, 2);
            INSERT INTO sites (id, name, domain, created_at) VALUES ('s', 'S', 's.test', 1);
            INSERT INTO pages (id, site_id, slug, title, tree_json, updated_at)
                VALUES ('p', 's', 'p', 'About', '{}', 1), ('q', 's', 'q', 'Old', '{}', 1);
            INSERT INTO page_schedules (page_id, actor, publish_at, due_at, status)
                VALUES ('p', 'u2', '2030-01-01T00:00:00.000Z', 9, 'pending'),
                       ('q', 'u2', '2020-01-01T00:00:00.000Z', 1, 'stale');
            INSERT INTO page_comment_threads (id, page_id) VALUES ('t', 'p');
            INSERT INTO editorial_notifications (recipient_id, actor_id, kind, page_id, thread_id)
                VALUES ('u1', 'u2', 'comment', 'p', 't');
            INSERT INTO webhooks (id, url, nonce, ciphertext, events, enabled, created_at, updated_at)
                VALUES ('w', 'https://a.test', zeroblob(12), zeroblob(48), '["form.submitted"]', 1, 1, 1);
            INSERT INTO webhook_deliveries (id, webhook_id, event, status, attempts, created_at)
                VALUES ('d1', 'w', 'form.submitted', 'success', 1, 1),
                       ('d2', 'w', 'form.submitted', 'pending', 0, 2);
            INSERT INTO audit_log (at, event, actor, subject)
                VALUES (1, 'page.publish', 'u1', 'p'), (2, 'role_changed', 'u1', 'u2'),
                       (3, 'page.delete', 'u1', 'gone');
            "#,
        )
        .execute(&pool)
        .await
        .unwrap();

        sqlx::migrate!("./migrations").run(&pool).await.unwrap();

        let rows = |query: &'static str| {
            let pool = pool.clone();
            async move {
                sqlx::query_scalar::<_, String>(query)
                    .fetch_all(&pool)
                    .await
                    .unwrap()
            }
        };
        for (query, wanted) in [
            (
                "SELECT id || role FROM users ORDER BY id",
                &["u1owner", "u2editor", "u3viewer"][..],
            ),
            ("SELECT user_id || strong FROM sessions", &["u21"]),
            ("SELECT user_id FROM two_factor", &["u2"]),
            ("SELECT role || created_by FROM invites", &["editoru1"]),
            (
                "SELECT status || reported || bypass FROM schedules ORDER BY target_id",
                &["pending00", "stale10"],
            ),
            (
                "SELECT kind || recipient_id || thread_id FROM editorial_notifications",
                &["commentu1t"],
            ),
            ("SELECT events FROM webhooks", &[r#"["form.submitted"]"#]),
            // A delivery that was never sent has no body to send any more.
            (
                "SELECT id || status FROM webhook_deliveries ORDER BY id",
                &["d1success", "d2failed"],
            ),
            (
                "SELECT COALESCE(label, '-') FROM audit_log ORDER BY id",
                &["About", "Bo", "-"],
            ),
        ] {
            assert_eq!(rows(query).await, wanted, "{query}");
        }
        let broken = sqlx::query("PRAGMA foreign_key_check").fetch_all(&pool);
        assert!(broken.await.unwrap().is_empty());
    }

    #[test]
    fn db_error_display_hides_driver_detail() {
        let err = DbError::Sqlx(sqlx::Error::Protocol("secret/path.db".into()));
        assert_eq!(err.to_string(), "database error");
        let err = DbError::Json(serde_json::from_str::<u8>("nope").unwrap_err());
        assert_eq!(err.to_string(), "json error");
    }
}
