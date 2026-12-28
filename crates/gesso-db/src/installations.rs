//! Other installations that this team looks after: how they are reached, who
//! may see them, and who may sign in there from here.

use crate::{audit, now_ms, DbError};
use gesso_core::content::new_id;
use sqlx::SqliteConnection;

/// More than an agency has, and few enough to be read at once.
pub const MAX: i64 = 200;
/// How long the way back to the other installation may take.
const CODE_MS: i64 = 60_000;
/// Codes on their way at the same time.
const MAX_CODES: i64 = 1000;
pub const KEY: &str = "main";

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Installation {
    pub id: String,
    pub name: String,
    pub url: String,
    pub nonce: Option<Vec<u8>>,
    pub ciphertext: Option<Vec<u8>>,
    /// Whether people can sign in there from here.
    pub sign_in: bool,
}

macro_rules! installations {
    ($rest:literal) => {
        concat!(
            "SELECT i.id, i.name, i.url, i.nonce, i.ciphertext,
                    i.client_hash IS NOT NULL AS sign_in FROM installations i ",
            $rest
        )
    };
}

/// All of them, or with `person` those that they may see.
pub async fn list_in(
    conn: &mut SqliteConnection,
    person: Option<&str>,
) -> Result<Vec<Installation>, DbError> {
    Ok(sqlx::query_as(installations!(
        "WHERE ?1 IS NULL OR EXISTS (SELECT 1 FROM installation_people p
                                     WHERE p.installation_id = i.id AND p.user_id = ?1)
         ORDER BY i.name COLLATE NOCASE, i.id"
    ))
    .bind(person)
    .fetch_all(conn)
    .await?)
}

pub async fn get_in(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<Option<Installation>, DbError> {
    let one = sqlx::query_as(installations!("WHERE i.id = ?"));
    Ok(one.bind(id).fetch_optional(conn).await?)
}

/// Whether this person has any to look at. Asked with the menu, so it reads
/// one row at most.
pub async fn any_for(
    db: impl sqlx::SqliteExecutor<'_>,
    person: &str,
    all: bool,
) -> Result<bool, DbError> {
    let sql = match all {
        true => "SELECT EXISTS (SELECT 1 FROM installations) AND ? <> ''",
        false => "SELECT EXISTS (SELECT 1 FROM installation_people WHERE user_id = ?)",
    };
    Ok(sqlx::query_scalar(sql).bind(person).fetch_one(db).await?)
}

/// Who may see each, by its id.
pub async fn people_in(conn: &mut SqliteConnection) -> Result<Vec<(String, String)>, DbError> {
    let all = "SELECT installation_id, user_id FROM installation_people ORDER BY 1, 2";
    Ok(sqlx::query_as(all).fetch_all(conn).await?)
}

/// Everybody of the team, by name. Nobody who only visits to help.
pub async fn team_in(conn: &mut SqliteConnection) -> Result<Vec<(String, String)>, DbError> {
    let team = "SELECT id, coalesce(display_name, name) AS called FROM users
                WHERE visits_until IS NULL ORDER BY called COLLATE NOCASE, id LIMIT 500";
    Ok(sqlx::query_as(team).fetch_all(conn).await?)
}

pub async fn may_see(conn: &mut SqliteConnection, id: &str, person: &str) -> Result<bool, DbError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM installation_people
                              WHERE installation_id = ? AND user_id = ?)";
    let found = sqlx::query_scalar(sql).bind(id).bind(person);
    Ok(found.fetch_one(conn).await?)
}

/// Who does it, and from which address.
pub type Who<'a> = (&'a str, &'a str);

async fn note(
    conn: &mut SqliteConnection,
    event: &str,
    (actor, ip): Who<'_>,
    id: &str,
    detail: &str,
) -> Result<(), DbError> {
    let detail = (!detail.is_empty()).then_some(detail);
    audit::record(conn, event, Some(actor), Some(id), Some(ip), detail).await
}

/// Add one, and let whoever adds it see it. [`DbError::Conflict`] when it is
/// there already or there are [`MAX`].
pub async fn add_in(
    conn: &mut SqliteConnection,
    (name, url): (&str, &str),
    who: Who<'_>,
) -> Result<String, DbError> {
    let id = new_id();
    let made = sqlx::query(
        "INSERT INTO installations (id, name, url, created_at) SELECT ?1, ?2, ?3, ?4
         WHERE (SELECT count(*) FROM installations) < ?5
         ON CONFLICT DO NOTHING",
    )
    .bind(&id)
    .bind(name)
    .bind(url)
    .bind(now_ms())
    .bind(MAX)
    .execute(&mut *conn)
    .await?;
    if made.rows_affected() == 0 {
        return Err(DbError::Conflict);
    }
    set_people_in(conn, &id, &[who.0.to_owned()]).await?;
    note(
        conn,
        "installation.add",
        who,
        &id,
        &format!("{name}, {url}"),
    )
    .await?;
    Ok(id)
}

/// Keep the sealed key that reads how it is, or forget it.
pub async fn set_key_in(
    conn: &mut SqliteConnection,
    id: &str,
    sealed: Option<(&[u8], &[u8])>,
) -> Result<(), DbError> {
    sqlx::query("UPDATE installations SET nonce = ?, ciphertext = ? WHERE id = ?")
        .bind(sealed.map(|(nonce, _)| nonce))
        .bind(sealed.map(|(_, text)| text))
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Exactly these people see it from now on. Somebody who is on the way there
/// at this moment does not arrive.
pub async fn set_people_in(
    conn: &mut SqliteConnection,
    id: &str,
    people: &[String],
) -> Result<(), DbError> {
    let people = serde_json::to_string(people)?;
    for sql in [
        "DELETE FROM installation_people WHERE installation_id = ?1
         AND user_id NOT IN (SELECT value FROM json_each(?2))",
        "INSERT INTO installation_people (installation_id, user_id)
         SELECT ?1, u.id FROM users u JOIN json_each(?2) v ON v.value = u.id WHERE true
         ON CONFLICT DO NOTHING",
        "DELETE FROM installation_codes WHERE installation_id = ?1
         AND user_id NOT IN (SELECT value FROM json_each(?2))",
    ] {
        let query = sqlx::query(sql).bind(id).bind(&people);
        query.execute(&mut *conn).await?;
    }
    Ok(())
}

pub async fn changed_in(
    conn: &mut SqliteConnection,
    id: &str,
    name: &str,
    who: Who<'_>,
    detail: &str,
) -> Result<(), DbError> {
    sqlx::query("UPDATE installations SET name = ? WHERE id = ?")
        .bind(name)
        .bind(id)
        .execute(&mut *conn)
        .await?;
    note(conn, "installation.change", who, id, detail).await
}

pub async fn remove_in(
    conn: &mut SqliteConnection,
    one: &Installation,
    who: Who<'_>,
) -> Result<(), DbError> {
    sqlx::query("DELETE FROM installations WHERE id = ?")
        .bind(&one.id)
        .execute(&mut *conn)
        .await?;
    forget_key_in(conn).await?;
    note(conn, "installation.remove", who, &one.id, &one.name).await
}

/// Let people sign in there from here, or end that. Codes that were given out
/// under what was before end with it.
pub async fn set_sign_in(
    conn: &mut SqliteConnection,
    one: &Installation,
    client_hash: Option<&[u8]>,
    who: Who<'_>,
) -> Result<(), DbError> {
    sqlx::query("UPDATE installations SET client_hash = ? WHERE id = ?")
        .bind(client_hash)
        .bind(&one.id)
        .execute(&mut *conn)
        .await?;
    sqlx::query("DELETE FROM installation_codes WHERE installation_id = ?")
        .bind(&one.id)
        .execute(&mut *conn)
        .await?;
    forget_key_in(conn).await?;
    let event = match client_hash {
        Some(_) => "installation.sign_in_on",
        None => "installation.sign_in_off",
    };
    note(conn, event, who, &one.id, &one.name).await
}

// ---- What answers are signed with -----------------------------------------

pub struct SigningKey {
    pub public: String,
    pub nonce: Vec<u8>,
    pub ciphertext: Vec<u8>,
}

pub async fn key_in(conn: &mut SqliteConnection) -> Result<Option<SigningKey>, DbError> {
    let row: Option<(String, Vec<u8>, Vec<u8>)> =
        sqlx::query_as("SELECT public, nonce, ciphertext FROM installation_key WHERE id = ?")
            .bind(KEY)
            .fetch_optional(conn)
            .await?;
    Ok(row.map(|(public, nonce, ciphertext)| SigningKey {
        public,
        nonce,
        ciphertext,
    }))
}

pub async fn store_key_in(conn: &mut SqliteConnection, key: &SigningKey) -> Result<(), DbError> {
    sqlx::query("INSERT INTO installation_key (id, public, nonce, ciphertext) VALUES (?, ?, ?, ?)")
        .bind(KEY)
        .bind(&key.public)
        .bind(&key.nonce)
        .bind(&key.ciphertext)
        .execute(conn)
        .await?;
    Ok(())
}

/// Without anybody who would believe it, there is no key either.
async fn forget_key_in(conn: &mut SqliteConnection) -> Result<(), DbError> {
    sqlx::query(
        "DELETE FROM installation_key
         WHERE NOT EXISTS (SELECT 1 FROM installations WHERE client_hash IS NOT NULL)",
    )
    .execute(conn)
    .await?;
    Ok(())
}

// ---- One sign-in ------------------------------------------------------------

/// When this session began.
pub async fn session_began(
    conn: &mut SqliteConnection,
    token_hash: &[u8],
) -> Result<Option<i64>, DbError> {
    let began = sqlx::query_scalar("SELECT created_at FROM sessions WHERE token_hash = ?");
    Ok(began.bind(token_hash).fetch_optional(conn).await?)
}

pub struct NewCode<'a> {
    pub code_hash: &'a [u8],
    pub installation: &'a str,
    pub person: &'a str,
    pub challenge: &'a str,
    pub question: &'a str,
    pub strong: bool,
}

/// Keep a code until it is picked up. [`DbError::Busy`] with too many waiting.
pub async fn add_code_in(conn: &mut SqliteConnection, new: &NewCode<'_>) -> Result<(), DbError> {
    let now = now_ms();
    sqlx::query("DELETE FROM installation_codes WHERE expires_at <= ?")
        .bind(now)
        .execute(&mut *conn)
        .await?;
    let made = sqlx::query(
        "INSERT INTO installation_codes
             (code_hash, installation_id, user_id, challenge, question, strong, expires_at)
         SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7
         WHERE (SELECT count(*) FROM installation_codes) < ?8",
    )
    .bind(new.code_hash)
    .bind(new.installation)
    .bind(new.person)
    .bind(new.challenge)
    .bind(new.question)
    .bind(new.strong)
    .bind(now + CODE_MS)
    .bind(MAX_CODES)
    .execute(conn)
    .await?;
    match made.rows_affected() {
        0 => Err(DbError::Busy),
        _ => Ok(()),
    }
}

/// The person that a code stands for.
#[derive(Debug, sqlx::FromRow)]
pub struct Arrival {
    pub user_id: String,
    pub name: String,
    pub email: Option<String>,
    pub question: String,
    pub strong: bool,
}

/// Which installation this is, by the secret it shows.
pub async fn by_secret_in(
    conn: &mut SqliteConnection,
    id: &str,
    client_hash: &[u8],
) -> Result<Option<Installation>, DbError> {
    let one = sqlx::query_as(installations!("WHERE i.id = ? AND i.client_hash = ?"));
    let one = one.bind(id).bind(client_hash);
    Ok(one.fetch_optional(conn).await?)
}

/// Give out what a code stands for, once. It is gone after this question, also
/// when the question was wrong. Whoever may not sign in there any more is
/// nobody.
pub async fn pick_up_in(
    conn: &mut SqliteConnection,
    one: &Installation,
    (code_hash, challenge): (&[u8], &str),
    ip: &str,
) -> Result<Option<Arrival>, DbError> {
    let row: Option<(String, String, String, bool, i64)> = sqlx::query_as(
        "DELETE FROM installation_codes WHERE code_hash = ? AND installation_id = ?
         RETURNING user_id, challenge, question, strong, expires_at",
    )
    .bind(code_hash)
    .bind(&one.id)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((user, asked, question, strong, expires_at)) = row else {
        return Ok(None);
    };
    if asked != challenge || expires_at <= now_ms() || !may_see(conn, &one.id, &user).await? {
        return Ok(None);
    }
    let found: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT coalesce(display_name, name), email FROM users
         WHERE id = ? AND visits_until IS NULL",
    )
    .bind(&user)
    .fetch_optional(&mut *conn)
    .await?;
    let Some((name, email)) = found else {
        return Ok(None);
    };
    note(conn, "installation.open", (&user, ip), &one.id, &one.name).await?;
    Ok(Some(Arrival {
        user_id: user,
        name,
        email,
        question,
        strong,
    }))
}

// ---- What this installation says about itself -------------------------------

/// When something went online last, and how many drafts wait for a review.
pub async fn standing_in(conn: &mut SqliteConnection) -> Result<(Option<i64>, i64), DbError> {
    Ok(sqlx::query_as(
        "SELECT nullif(max(
                    coalesce((SELECT max(published_at) FROM items WHERE deleted_at IS NULL), 0),
                    coalesce((SELECT max(published_at) FROM pages WHERE deleted_at IS NULL), 0)), 0),
                (SELECT count(*) FROM approvals WHERE status = 'in_review')
                    + (SELECT count(*) FROM releases WHERE review = 'in_review')",
    )
    .fetch_one(conn)
    .await?)
}
