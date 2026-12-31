//! A location: whom it belongs to, and what came from there.

use super::Sharing;
use crate::{now_ms, DbError};
use gesso_core::content::Item;
use sqlx::SqliteConnection;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Home {
    pub site_id: String,
    pub brand_id: String,
    pub name: String,
    pub location_id: String,
    pub address: String,
    pub public_key: String,
    pub sealed_token: String,
    pub joined_by: Option<String>,
    pub joined_at: i64,
    pub seq: i64,
    /// The list that is in place, the one that waits for a click, and the one
    /// that was in place before.
    pub list_json: Option<String>,
    pub waiting_json: Option<String>,
    pub before_json: Option<String>,
    pub contact_at: Option<i64>,
    pub trouble: Option<String>,
    pub ask_at: Option<i64>,
    pub tries: i64,
}

const HOME: &str = "SELECT site_id, brand_id, name, location_id, address, public_key, sealed_token,
    joined_by, joined_at, seq, list_json, waiting_json, before_json, contact_at, trouble, ask_at,
    tries FROM brand_homes";

pub async fn get_in(conn: &mut SqliteConnection, site: &str) -> Result<Option<Home>, DbError> {
    let sql = format!("{HOME} WHERE site_id = ?");
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(site)
        .fetch_optional(conn)
        .await?)
}

/// The site that belongs to this brand, on a server that has it.
pub async fn of_brand_in(
    conn: &mut SqliteConnection,
    brand: &str,
    location: &str,
) -> Result<Option<Home>, DbError> {
    let sql = format!("{HOME} WHERE brand_id = ? AND location_id = ?");
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(brand)
        .bind(location)
        .fetch_optional(conn)
        .await?)
}

/// Belong to a head office from now on. A new invitation of the same brand
/// keeps what is there.
pub async fn join_in(conn: &mut SqliteConnection, home: &Home) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO brand_homes (site_id, brand_id, name, location_id, address, public_key,
                                  sealed_token, joined_by, joined_at, ask_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (site_id) DO UPDATE SET name = excluded.name,
             location_id = excluded.location_id, address = excluded.address,
             public_key = excluded.public_key, sealed_token = excluded.sealed_token,
             seq = 0, trouble = NULL, ask_at = excluded.ask_at, tries = 0",
    )
    .bind(&home.site_id)
    .bind(&home.brand_id)
    .bind(&home.name)
    .bind(&home.location_id)
    .bind(&home.address)
    .bind(&home.public_key)
    .bind(&home.sealed_token)
    .bind(&home.joined_by)
    .bind(home.joined_at)
    .bind(home.ask_at)
    .execute(conn)
    .await?;
    Ok(())
}

/// Leave. The site keeps everything, and nothing of it is locked any more.
pub async fn leave_in(conn: &mut SqliteConnection, site: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM brand_homes WHERE site_id = ?")
        .bind(site)
        .execute(&mut *conn)
        .await?;
    super::office::tidy_objects_in(conn).await
}

pub async fn sealed_in(conn: &mut SqliteConnection) -> Result<Vec<(String, String)>, DbError> {
    Ok(
        sqlx::query_as("SELECT site_id, sealed_token FROM brand_homes")
            .fetch_all(conn)
            .await?,
    )
}

pub async fn reseal_in(
    conn: &mut SqliteConnection,
    site: &str,
    sealed: &str,
) -> Result<(), DbError> {
    sqlx::query("UPDATE brand_homes SET sealed_token = ? WHERE site_id = ?")
        .bind(sealed)
        .bind(site)
        .execute(conn)
        .await?;
    Ok(())
}

/// Ask head office at this moment, or not before somebody has a reason to.
pub async fn ask_at_in(
    conn: &mut SqliteConnection,
    site: &str,
    at: Option<i64>,
) -> Result<(), DbError> {
    sqlx::query("UPDATE brand_homes SET ask_at = ? WHERE site_id = ?")
        .bind(at)
        .bind(site)
        .execute(conn)
        .await?;
    Ok(())
}

/// Whether nothing was heard for an hour, and nothing is planned for soon.
pub async fn is_old_in(conn: &mut SqliteConnection, site: &str) -> Result<bool, DbError> {
    const HOUR: i64 = 3_600_000;
    let now = crate::now_ms();
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM brand_homes WHERE site_id = ?1 AND sealed_token <> ''
                          AND max(coalesce(contact_at, 0), joined_at) < ?2 - ?3
                          AND (ask_at IS NULL OR ask_at > ?2 + 60000))",
    )
    .bind(site)
    .bind(now)
    .bind(HOUR)
    .fetch_one(conn)
    .await?)
}

pub async fn all_ask_in(conn: &mut SqliteConnection) -> Result<(), DbError> {
    sqlx::query("UPDATE brand_homes SET ask_at = ? WHERE sealed_token <> ''")
        .bind(now_ms())
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn due_in(
    conn: &mut SqliteConnection,
    now: i64,
) -> Result<(Vec<Home>, Option<i64>), DbError> {
    let sql = format!("{HOME} WHERE ask_at <= ? AND {}", on!());
    let due = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(now)
        .fetch_all(&mut *conn)
        .await?;
    let next = sqlx::query_scalar(concat!("SELECT min(ask_at) FROM brand_homes WHERE ", on!()))
        .fetch_one(conn)
        .await?;
    Ok((due, next))
}

/// Head office did not answer. Ask again later, less and less often.
pub async fn unreached_in(
    conn: &mut SqliteConnection,
    site: &str,
    trouble: &str,
    again: bool,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE brand_homes SET trouble = ?1, tries = tries + 1,
             ask_at = iif(?2, ?3 + 1000 * min(3600, 10 << min(tries, 9)), NULL)
         WHERE site_id = ?4",
    )
    .bind(trouble)
    .bind(again)
    .bind(now_ms())
    .bind(site)
    .execute(conn)
    .await?;
    Ok(())
}

/// A list was read, and its number counts from now on. False for one that is
/// not newer than the last. News that came since it `began` still count.
pub async fn read_in(
    conn: &mut SqliteConnection,
    site: &str,
    seq: i64,
    name: &str,
    began: i64,
) -> Result<bool, DbError> {
    let done = sqlx::query(
        "UPDATE brand_homes SET seq = ?1, name = ?2, contact_at = ?3, trouble = NULL, tries = 0,
             ask_at = iif(ask_at > ?5, ask_at, NULL) WHERE site_id = ?4 AND seq < ?1",
    )
    .bind(seq)
    .bind(name)
    .bind(now_ms())
    .bind(site)
    .bind(began)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Which of the three lists stand where. See [`Home`].
pub async fn lists_in(
    conn: &mut SqliteConnection,
    site: &str,
    [list, waiting, before]: [Option<&str>; 3],
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE brand_homes SET list_json = ?, waiting_json = ?, before_json = ? WHERE site_id = ?",
    )
    .bind(list)
    .bind(waiting)
    .bind(before)
    .bind(site)
    .execute(conn)
    .await?;
    Ok(())
}

/// Let head office through the locks until the end of this transaction, or not
/// any more. It has to end with `false`.
pub async fn applying_in(conn: &mut SqliteConnection, site: &str, on: bool) -> Result<(), DbError> {
    sqlx::query("UPDATE brand_homes SET applying = ? WHERE site_id = ?")
        .bind(on)
        .bind(site)
        .execute(conn)
        .await?;
    Ok(())
}

/// Something that came from head office.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kept {
    pub id: String,
    pub kind: String,
    pub hash: String,
    pub filled: String,
    pub print: String,
    pub sharing: Sharing,
    pub fixed: Vec<String>,
    pub adds: bool,
    pub asks: bool,
    pub blocks: Option<Vec<String>>,
    pub own: i64,
    pub kept_json: Option<String>,
    pub off: bool,
    /// Head office does not share it with this website any more, so whatever is
    /// left of it here belongs to the website.
    pub released: bool,
    /// Somebody here chose the version of head office instead of the own one.
    pub yields: bool,
    pub trouble: Option<String>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: String,
    kind: String,
    hash: String,
    filled: String,
    print: String,
    sharing: String,
    fixed: String,
    adds: bool,
    asks: bool,
    blocks: Option<String>,
    own: i64,
    kept_json: Option<String>,
    off: bool,
    released: bool,
    yields: bool,
    trouble: Option<String>,
}

pub async fn kept_in(conn: &mut SqliteConnection, site: &str) -> Result<Vec<Kept>, DbError> {
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT id, kind, hash, filled, print, sharing, fixed, adds, asks, blocks, own, kept_json, off,
                released, yields, trouble FROM brand_kept WHERE site_id = ? ORDER BY id",
    )
    .bind(site)
    .fetch_all(conn)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(Kept {
                id: row.id,
                kind: row.kind,
                hash: row.hash,
                filled: row.filled,
                print: row.print,
                sharing: Sharing::read(&row.sharing),
                fixed: serde_json::from_str(&row.fixed)?,
                adds: row.adds,
                asks: row.asks,
                blocks: row
                    .blocks
                    .as_deref()
                    .map(serde_json::from_str)
                    .transpose()?,
                own: row.own,
                kept_json: row.kept_json,
                off: row.off,
                released: row.released,
                yields: row.yields,
                trouble: row.trouble,
            })
        })
        .collect()
}

/// Whether nobody here can change this.
pub async fn is_fixed_in(conn: &mut SqliteConnection, id: &str) -> Result<bool, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM brand_kept WHERE id = ? AND off = 0 AND sharing = 'fixed')",
    )
    .bind(id)
    .fetch_one(conn)
    .await?)
}

/// Refuse to plan something for a thing that nobody here can change.
pub async fn check_free_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    match is_fixed_in(conn, id).await? {
        true => Err(DbError::Brand(super::Lock::Fixed)),
        false => Ok(()),
    }
}

/// Content types that get their entries from head office only.
pub async fn closed_in(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<std::collections::HashSet<String>, DbError> {
    let ids: Vec<String> = sqlx::query_scalar(
        "SELECT k.id FROM brand_kept k JOIN collections c ON c.id = k.id
         WHERE k.site_id = ? AND k.off = 0 AND k.adds = 0",
    )
    .bind(site)
    .fetch_all(conn)
    .await?;
    Ok(ids.into_iter().collect())
}

/// The entries that head office keeps as they are, with the fields of them that
/// nobody here can change. Nothing on a website without a head office.
pub async fn fixed_entries_in(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<HashMap<String, Vec<String>>, DbError> {
    let rows: Vec<(String, String)> = sqlx::query_as(
        "SELECT k.id, k.fixed FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
         WHERE k.site_id = ? AND k.kind = 'entry' AND k.off = 0 AND k.sharing = 'fixed'
           AND h.applying = 0",
    )
    .bind(site)
    .fetch_all(conn)
    .await?;
    rows.into_iter()
        .map(|(id, fixed)| Ok((id, serde_json::from_str(&fixed)?)))
        .collect()
}

/// Refuse another order of the entries that head office keeps as they are.
/// Those of this website can stand anywhere among them. `had` and `next` are
/// the rows of the content type `of` in their order, before and after.
///
/// Triggers hold the rest of an entry. They see one row at a time, and an order
/// is about all of them.
pub(crate) async fn check_order_in(
    conn: &mut SqliteConnection,
    of: &str,
    had: impl Iterator<Item = i64>,
    next: &[i64],
) -> Result<(), DbError> {
    let fixed: HashSet<i64> = sqlx::query_scalar(
        "SELECT i.rowid FROM collections c
         JOIN brand_homes h ON h.site_id = c.site_id AND h.applying = 0
         CROSS JOIN brand_kept k ON k.site_id = h.site_id AND k.kind = 'entry'
         CROSS JOIN items i ON i.id = k.id AND i.collection_id = c.id
         WHERE c.id = ? AND k.off = 0 AND k.sharing = 'fixed'",
    )
    .bind(of)
    .fetch_all(conn)
    .await?
    .into_iter()
    .collect();
    let next = next.iter().copied().filter(|row| fixed.contains(row));
    match had.filter(|row| fixed.contains(row)).eq(next) {
        true => Ok(()),
        false => Err(DbError::Brand(super::Lock::Fixed)),
    }
}

/// Put the entries of head office in its order again. A location that puts one of
/// its own between two of them may give the second another number, and what
/// head office sends later has the numbers that it knows. The places that its
/// entries have here are dealt out anew, so those of the location stay.
pub async fn put_in_order_in(conn: &mut SqliteConnection, site: &str) -> Result<(), DbError> {
    let rows: Vec<(String, i64, i64)> = sqlx::query_as(
        "SELECT i.collection_id, i.rowid, i.position FROM brand_kept k
         JOIN brand_objects o ON o.hash = k.hash JOIN items i ON i.id = k.id
         WHERE k.site_id = ? AND k.kind = 'entry' AND k.off = 0
         ORDER BY i.collection_id, o.body ->> '$.what.position', i.slug",
    )
    .bind(site)
    .fetch_all(&mut *conn)
    .await?;
    let mut new: Vec<(i64, i64)> = Vec::new();
    for entries in rows.chunk_by(|one, other| one.0 == other.0) {
        if entries.windows(2).all(|two| two[0].2 < two[1].2) {
            continue;
        }
        let mut places: Vec<i64> = entries.iter().map(|(.., at)| *at).collect();
        places.sort_unstable();
        let mut last = i64::MIN;
        for ((_, row, had), at) in entries.iter().zip(places) {
            last = at.max(last.saturating_add(1));
            if last != *had {
                new.push((*row, last));
            }
        }
    }
    if new.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "UPDATE items SET position = v.value ->> 1 FROM json_each(?) v
         WHERE items.rowid = v.value ->> 0",
    )
    .bind(serde_json::to_string(&new)?)
    .execute(conn)
    .await?;
    Ok(())
}

/// Refuse to show visitors something else than the entry says that head office
/// keeps as it is, such as an older version. `next` would be online instead of
/// the draft `item`, which triggers hold.
pub(crate) async fn check_shown_in(
    conn: &mut SqliteConnection,
    item: &Item,
    next: &Item,
) -> Result<(), DbError> {
    let fixed: Option<String> = sqlx::query_scalar(
        "SELECT k.fixed FROM brand_kept k JOIN brand_homes h ON h.site_id = k.site_id
         WHERE k.id = ? AND k.off = 0 AND k.sharing = 'fixed' AND h.applying = 0",
    )
    .bind(&item.id)
    .fetch_optional(conn)
    .await?;
    let Some(fixed) = fixed else {
        return Ok(());
    };
    let fixed: Vec<String> = serde_json::from_str(&fixed)?;
    // No value and an empty one are the same, as in the triggers.
    let value = |of: &Item, key: &str| of.data.get(key).filter(|value| !value.is_null()).cloned();
    let same = (&item.slug, &item.seo) == (&next.slug, &next.seo)
        && fixed.iter().all(|key| value(item, key) == value(next, key));
    match same {
        true => Ok(()),
        false => Err(DbError::Brand(super::Lock::Fixed)),
    }
}

/// The fields of an entry that nobody here can change. `None` for one that did
/// not come from head office.
pub async fn fixed_fields_in(
    conn: &mut SqliteConnection,
    id: &str,
) -> Result<Option<Vec<String>>, DbError> {
    let fixed: Option<String> =
        sqlx::query_scalar("SELECT fixed FROM brand_kept WHERE id = ? AND off = 0")
            .bind(id)
            .fetch_optional(conn)
            .await?;
    Ok(fixed.map(|keys| serde_json::from_str(&keys)).transpose()?)
}

pub async fn keep_in(conn: &mut SqliteConnection, site: &str, kept: &Kept) -> Result<(), DbError> {
    let blocks = kept.blocks.as_ref().map(serde_json::to_string);
    sqlx::query(
        "INSERT INTO brand_kept (id, site_id, kind, hash, filled, print, sharing, fixed, adds,
                                 asks, blocks, own, kept_json, off, released, yields, trouble)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (id) DO UPDATE SET hash = excluded.hash, filled = excluded.filled,
             print = excluded.print, sharing = excluded.sharing, fixed = excluded.fixed,
             adds = excluded.adds, asks = excluded.asks, blocks = excluded.blocks, own = excluded.own,
             kept_json = excluded.kept_json, off = excluded.off, released = excluded.released,
             yields = excluded.yields, trouble = excluded.trouble",
    )
    .bind(&kept.id)
    .bind(site)
    .bind(&kept.kind)
    .bind(&kept.hash)
    .bind(&kept.filled)
    .bind(&kept.print)
    .bind(kept.sharing.as_str())
    .bind(serde_json::to_string(&kept.fixed)?)
    .bind(kept.adds)
    .bind(kept.asks)
    .bind(blocks.transpose()?)
    .bind(kept.own)
    .bind(&kept.kept_json)
    .bind(kept.off)
    .bind(kept.released)
    .bind(kept.yields)
    .bind(&kept.trouble)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn drop_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM brand_kept WHERE id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}
