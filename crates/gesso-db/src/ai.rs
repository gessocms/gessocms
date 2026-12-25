//! Encrypted AI credentials and per-user prompt history.
//!
//! The ciphertext is an opaque blob. This module never sees the API key.

use crate::sessions::Asked;
use crate::{audit, now_ms, DbError};
use gesso_core::content::new_id;
use sqlx::{SqliteConnection, SqlitePool};

/// Prompts kept for one user on one page. Older rows are deleted on insert.
pub const MAX_PROMPTS_PER_PAGE: i64 = 20;

#[derive(Debug)]
pub struct Credential {
    pub provider: String,
    pub model: String,
    pub base_url: Option<String>,
    pub nonce: Option<Vec<u8>>,
    pub ciphertext: Option<Vec<u8>>,
    pub hint: String,
}

#[derive(Debug)]
pub struct Prompt {
    pub id: String,
    pub body: String,
    pub created_at: i64,
}

pub struct NewCredential<'a> {
    pub user_id: &'a str,
    pub provider: &'a str,
    pub model: &'a str,
    pub base_url: Option<&'a str>,
    pub nonce: Option<&'a [u8]>,
    pub ciphertext: Option<&'a [u8]>,
    pub hint: &'a str,
    pub ip: Option<&'a str>,
}

pub struct NewPrompt<'a> {
    pub user_id: &'a str,
    pub site_id: &'a str,
    pub page_id: &'a str,
    pub body: &'a str,
    pub ip: Option<&'a str>,
}

/// Months of use that are kept for a person.
const MONTHS: i64 = 12;

/// Requests and tokens of one month.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Use {
    pub asked: i64,
    pub read: i64,
    pub written: i64,
}

/// Add to what a person used this month, and say what it is now.
pub async fn use_in(conn: &mut SqliteConnection, user_id: &str, add: Use) -> Result<Use, DbError> {
    let now = sqlx::query_as!(
        Use,
        r#"
        INSERT INTO ai_use (user_id, month, asked, read, written)
        VALUES (?, strftime('%Y-%m', 'now'), ?, ?, ?)
        ON CONFLICT (user_id, month) DO UPDATE SET
            asked = asked + excluded.asked,
            read = read + excluded.read,
            written = written + excluded.written
        RETURNING asked AS "asked!", read AS "read!", written AS "written!"
        "#,
        user_id,
        add.asked,
        add.read,
        add.written
    )
    .fetch_one(&mut *conn)
    .await?;
    sqlx::query!(
        r#"
        DELETE FROM ai_use WHERE user_id = ?1 AND month NOT IN (
            SELECT month FROM ai_use WHERE user_id = ?1 ORDER BY month DESC LIMIT ?2
        )
        "#,
        user_id,
        MONTHS
    )
    .execute(conn)
    .await?;
    Ok(now)
}

/// What a person used this month.
pub async fn used(pool: &SqlitePool, user_id: &str) -> Result<Use, DbError> {
    let row = sqlx::query_as!(
        Use,
        r#"
        SELECT asked AS "asked!", read AS "read!", written AS "written!"
        FROM ai_use WHERE user_id = ? AND month = strftime('%Y-%m', 'now')
        "#,
        user_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.unwrap_or_default())
}

/// Whether a person can ask the AI of the editor.
pub async fn is_set_up(pool: &SqlitePool, user_id: &str) -> Result<bool, DbError> {
    let row = sqlx::query_scalar!(
        r#"SELECT EXISTS (SELECT 1 FROM ai_credentials WHERE user_id = ?) AS "there!: bool""#,
        user_id
    );
    Ok(row.fetch_one(pool).await?)
}

pub async fn get_credential(
    pool: &SqlitePool,
    user_id: &str,
) -> Result<Option<Credential>, DbError> {
    let row = sqlx::query!(
        r#"
        SELECT provider AS "provider!", model AS "model!", base_url,
               nonce, ciphertext, hint AS "hint!"
        FROM ai_credentials WHERE user_id = ?
        "#,
        user_id
    )
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| Credential {
        provider: r.provider,
        model: r.model,
        base_url: r.base_url,
        nonce: r.nonce,
        ciphertext: r.ciphertext,
        hint: r.hint,
    }))
}

pub async fn upsert_credential(
    pool: &SqlitePool,
    asked: Asked<'_>,
    new: NewCredential<'_>,
) -> Result<(), DbError> {
    let mut tx = asked.begin(pool).await?;
    let now = now_ms();
    sqlx::query!(
        r#"
        INSERT INTO ai_credentials (
            user_id, provider, model, base_url, nonce, ciphertext, hint, created_at, updated_at
        )
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)
        ON CONFLICT(user_id) DO UPDATE SET
            provider = excluded.provider,
            model = excluded.model,
            base_url = excluded.base_url,
            nonce = excluded.nonce,
            ciphertext = excluded.ciphertext,
            hint = excluded.hint,
            updated_at = excluded.updated_at
        "#,
        new.user_id,
        new.provider,
        new.model,
        new.base_url,
        new.nonce,
        new.ciphertext,
        new.hint,
        now,
        now
    )
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut *tx,
        "ai_key_save",
        Some(new.user_id),
        Some(new.user_id),
        new.ip,
        Some(new.provider),
    )
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Returns whether a row was removed.
pub async fn delete_credential(
    pool: &SqlitePool,
    asked: Asked<'_>,
    user_id: &str,
    ip: Option<&str>,
) -> Result<bool, DbError> {
    let mut tx = asked.begin(pool).await?;
    let res = sqlx::query!("DELETE FROM ai_credentials WHERE user_id = ?", user_id)
        .execute(&mut *tx)
        .await?;
    let removed = res.rows_affected() > 0;
    if removed {
        audit::record(
            &mut *tx,
            "ai_key_delete",
            Some(user_id),
            Some(user_id),
            ip,
            None,
        )
        .await?;
    }
    tx.commit().await?;
    Ok(removed)
}

/// Note what a person asked, with the change that came of it.
pub async fn save_prompt_in(
    conn: &mut SqliteConnection,
    prompt: NewPrompt<'_>,
) -> Result<Prompt, DbError> {
    let saved = insert_prompt_in(conn, &prompt).await?;
    prune_prompts_in(conn, prompt.user_id, prompt.page_id).await?;
    audit::record(
        &mut *conn,
        "ai_prompt",
        Some(prompt.user_id),
        Some(prompt.page_id),
        prompt.ip,
        None,
    )
    .await?;
    Ok(saved)
}

pub async fn list_prompts(
    pool: &SqlitePool,
    user_id: &str,
    site_id: &str,
    page_id: &str,
) -> Result<Vec<Prompt>, DbError> {
    let limit = MAX_PROMPTS_PER_PAGE;
    let rows = sqlx::query!(
        r#"
        SELECT id AS "id!", body AS "body!", created_at AS "created_at!"
        FROM ai_prompts
        WHERE user_id = ? AND site_id = ? AND page_id = ?
        ORDER BY created_at DESC, id DESC
        LIMIT ?
        "#,
        user_id,
        site_id,
        page_id,
        limit
    )
    .fetch_all(pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| Prompt {
            id: r.id,
            body: r.body,
            created_at: r.created_at,
        })
        .collect())
}

async fn insert_prompt_in(
    conn: &mut SqliteConnection,
    new: &NewPrompt<'_>,
) -> Result<Prompt, DbError> {
    let prompt = Prompt {
        id: new_id(),
        body: new.body.to_owned(),
        created_at: now_ms(),
    };
    sqlx::query!(
        r#"
        INSERT INTO ai_prompts (id, user_id, site_id, page_id, body, created_at)
        VALUES (?, ?, ?, ?, ?, ?)
        "#,
        prompt.id,
        new.user_id,
        new.site_id,
        new.page_id,
        prompt.body,
        prompt.created_at
    )
    .execute(&mut *conn)
    .await?;
    Ok(prompt)
}

async fn prune_prompts_in(
    conn: &mut SqliteConnection,
    user_id: &str,
    page_id: &str,
) -> Result<(), DbError> {
    let keep = MAX_PROMPTS_PER_PAGE;
    sqlx::query!(
        r#"
        DELETE FROM ai_prompts WHERE id IN (
            SELECT id FROM ai_prompts
            WHERE user_id = ? AND page_id = ?
            ORDER BY created_at DESC, id DESC
            LIMIT -1 OFFSET ?
        )
        "#,
        user_id,
        page_id,
        keep
    )
    .execute(&mut *conn)
    .await?;
    Ok(())
}
