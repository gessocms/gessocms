//! Which documents name a file, without reading all of them.
//!
//! `file_uses` has the documents that name each file. A trigger on every table
//! of [`documents`] notes in `file_unread` that a document changed, and
//! [`next_unread`] reads it later. Until then whoever asks reads it as well. So
//! the table only says where to look: what is found there is what the documents
//! say at that moment.
//!
//! That is enough to show something. Before a file is deleted there is
//! [`last_look`], which reads everything there is.

use super::{documents, find_among, media_ids, walk, Target, Usage, Which, AMONG};
use crate::{DbError, Tx};
use futures_util::TryStreamExt;
use serde_json::Value;
use sqlx::{AssertSqlSafe, SqliteConnection, SqlitePool};
use std::collections::{BTreeSet, HashMap, HashSet};

/// Documents that are read and stored at a time.
const PIECE: i64 = 200;

/// Where a file is used, to show it and to decide what a change of it is about.
pub async fn shown(conn: &mut SqliteConnection, id: &str) -> Result<Usage, DbError> {
    let docs = naming(conn, &[id], 0).await?;
    find_among(conn, Target::Media(id), Some(&docs)).await
}

/// The documents that name one of these files by the table, and those that
/// nobody has read since they got a number after `seq`.
async fn naming(
    conn: &mut SqliteConnection,
    media: &[&str],
    seq: i64,
) -> Result<BTreeSet<String>, DbError> {
    // One question, so that a document that is read meanwhile is in one of them.
    let docs: Vec<String> = sqlx::query_scalar(
        "SELECT doc FROM file_uses WHERE media_id IN (SELECT value FROM json_each(?1))
         UNION SELECT doc FROM file_unread WHERE seq > ?2",
    )
    .bind(serde_json::to_string(media)?)
    .bind(seq)
    .fetch_all(conn)
    .await?;
    Ok(docs.into_iter().collect())
}

/// The media ids that anything uses, saved versions and captions included. To
/// show them, like [`shown`].
pub async fn all_shown(conn: &mut SqliteConnection) -> Result<HashSet<String>, DbError> {
    let mut ids = HashSet::new();
    let mut unread = BTreeSet::new();
    let mut rows = sqlx::query_as::<_, (Option<String>, Option<String>)>(
        "SELECT DISTINCT media_id, NULL FROM file_uses
           WHERE doc NOT IN (SELECT doc FROM file_unread)
         UNION ALL SELECT media_id, NULL FROM media_captions
         UNION ALL SELECT NULL, doc FROM file_unread",
    )
    .fetch(&mut *conn);
    while let Some((id, doc)) = rows.try_next().await? {
        ids.extend(id);
        unread.extend(doc);
    }
    drop(rows);
    named_by(conn, Some(&unread), None, "true", |_, id| {
        ids.insert(id.to_owned());
        true
    })
    .await?;
    Ok(ids)
}

/// Whether visitors get pages that name one of these files. Reads only what is
/// live.
pub async fn is_live(conn: &mut SqliteConnection, media: &[&str]) -> Result<bool, DbError> {
    let docs = naming(conn, media, 0).await?;
    let mut found = false;
    named_by(conn, Some(&docs), Some(media), "d.live", |_, _| {
        found = true;
        false
    })
    .await?;
    Ok(found)
}

/// Pass every file that a text names to `visit`, with the document, until that
/// returns false. Only these files, if there is a list. The texts are megabytes
/// on a large site, so none of them is kept.
async fn named_by(
    conn: &mut SqliteConnection,
    docs: Option<&BTreeSet<String>>,
    media: Option<&[&str]>,
    only: &'static str,
    mut visit: impl FnMut(&str, &str) -> bool,
) -> Result<(), DbError> {
    if docs.is_some_and(BTreeSet::is_empty) || media.is_some_and(<[_]>::is_empty) {
        return Ok(());
    }
    let among = if docs.is_some() { AMONG } else { "true" };
    // SQLite passes over the others faster when there is only one to look for.
    let one = media.filter(|media| media.len() == 1).map(|media| media[0]);
    let media: Option<HashSet<&str>> = media.map(|media| media.iter().copied().collect());
    let wanted = |id: &str| media.as_ref().is_none_or(|media| media.contains(id));
    let documents = documents(Which::All);
    let mut texts = sqlx::query_as::<_, (String, String)>(AssertSqlSafe(format!(
        "SELECT d.own, d.body FROM ({documents}) d
         WHERE d.body IS NOT NULL AND {only} AND (?1 IS NULL OR instr(d.body, ?1) > 0) AND {among}"
    )))
    .bind(one)
    // The site, where one is asked for.
    .bind(None::<&str>)
    .bind(docs.map(serde_json::to_string).transpose()?)
    .fetch(conn);
    while let Some((doc, body)) = texts.try_next().await? {
        if !may_name(&body, &wanted) {
            continue;
        }
        let mut on = true;
        named(&body, &mut |id| {
            on = on && (!wanted(id) || visit(&doc, id));
        });
        if !on {
            break;
        }
    }
    Ok(())
}

/// The files that a stored text names.
fn named(body: &str, visit: &mut dyn FnMut(&str)) {
    match serde_json::from_str::<Value>(body) {
        Ok(body) => {
            walk(&body, &mut |_, text| {
                media_ids(text, &mut |id| visit(id));
                false
            });
        }
        // Nobody can take it apart, so every id in it counts. Before a deletion
        // the error comes up, as it does when all documents are read.
        Err(_) => ids_in(body).for_each(visit),
    }
}

/// All that is written like an id: 64 digits, and none before or after them.
fn ids_in(body: &str) -> impl Iterator<Item = &str> {
    body.split(|c: char| !c.is_ascii_hexdigit())
        .filter(|digits| digits.len() == 64)
}

/// Whether it is worth taking a text apart: it has 64 digits in a row that are
/// one of the `wanted`, or letters that are written as numbers.
fn may_name(body: &str, wanted: &dyn Fn(&str) -> bool) -> bool {
    let bytes = body.as_bytes();
    let is_digit = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_hexdigit);
    let mut from = 0;
    while from + 64 <= bytes.len() {
        // From the end, so that most of the text is never looked at.
        if let Some(at) = (from..from + 64).rev().find(|at| !is_digit(*at)) {
            from = at + 1;
            continue;
        }
        let end = (from + 64..).find(|at| !is_digit(*at)).unwrap_or(from + 64);
        if end == from + 64 && wanted(&body[from..end]) {
            return true;
        }
        from = end + 1;
    }
    body.contains("\\u")
}

/// What some documents name, to be stored.
pub struct Read {
    /// The numbers they had before they were read.
    seqs: Vec<i64>,
    names: BTreeSet<(i64, String)>,
}

/// Read some of the documents that changed, those that wait longest first.
/// `None` when no more than `few` wait: as many are read on the way by whoever
/// asks.
pub async fn next_unread(pool: &SqlitePool, few: i64) -> Result<Option<Read>, DbError> {
    let mut conn = pool.acquire().await?;
    let waiting: i64 =
        sqlx::query_scalar("SELECT count(*) FROM (SELECT 1 FROM file_unread LIMIT ?)")
            .bind(few + 1)
            .fetch_one(&mut *conn)
            .await?;
    if waiting <= few {
        return Ok(None);
    }
    let rows: Vec<(i64, String)> =
        sqlx::query_as("SELECT seq, doc FROM file_unread ORDER BY seq LIMIT ?")
            .bind(PIECE)
            .fetch_all(&mut *conn)
            .await?;
    let docs = rows.iter().map(|(_, doc)| doc.clone()).collect();
    let of: HashMap<&str, i64> = rows.iter().map(|(seq, doc)| (&**doc, *seq)).collect();
    let mut names = BTreeSet::new();
    named_by(&mut conn, Some(&docs), None, "true", |doc, id| {
        names.extend(of.get(doc).map(|seq| (*seq, id.to_owned())));
        true
    })
    .await?;
    let seqs = rows.iter().map(|(seq, _)| *seq).collect();
    Ok(Some(Read { seqs, names }))
}

impl Read {
    /// A document that changed since has another number, and waits for the next
    /// time.
    pub async fn store(self, mut tx: Tx) -> Result<(), DbError> {
        let seqs = serde_json::to_string(&self.seqs)?;
        for sql in [
            "DELETE FROM file_uses WHERE doc IN
               (SELECT doc FROM file_unread WHERE seq IN (SELECT value FROM json_each(?1)))",
            "INSERT INTO file_uses (media_id, doc)
             SELECT n.value ->> 1, u.doc FROM json_each(?2) n
             CROSS JOIN file_unread u ON u.seq = n.value ->> 0",
            "DELETE FROM file_unread WHERE seq IN (SELECT value FROM json_each(?1))",
        ] {
            sqlx::query(sql)
                .bind(&seqs)
                .bind(serde_json::to_string(&self.names)?)
                .execute(&mut *tx)
                .await?;
        }
        Ok(tx.commit().await?)
    }
}

/// Everything there is was read for these files, before the turn in which they
/// are deleted: others can save meanwhile.
///
/// In that turn only the documents that named one of them are read again, and
/// those that changed since. Nothing is missed: all documents were read as they
/// were at one moment. Whatever was stored after it got a higher number with the
/// same transaction. It is still waiting to be read, or it was read and is in
/// the table.
pub struct LastLook {
    docs: HashMap<String, BTreeSet<String>>,
    seq: i64,
}

pub async fn last_look(pool: &SqlitePool, media: &[&str]) -> Result<LastLook, DbError> {
    let mut docs: HashMap<String, BTreeSet<String>> = HashMap::new();
    // One moment for the number and all documents.
    let mut tx = pool.begin().await?;
    let seq: Option<i64> =
        sqlx::query_scalar("SELECT seq FROM sqlite_sequence WHERE name = 'file_unread'")
            .fetch_optional(&mut *tx)
            .await?;
    named_by(&mut tx, None, Some(media), "true", |doc, id| {
        let of = docs.entry(id.to_owned()).or_default();
        of.insert(doc.to_owned());
        true
    })
    .await?;
    tx.rollback().await?;
    Ok(LastLook {
        docs,
        seq: seq.unwrap_or(0),
    })
}

impl LastLook {
    async fn naming(
        &self,
        conn: &mut SqliteConnection,
        media: &[&str],
    ) -> Result<BTreeSet<String>, DbError> {
        let mut docs = naming(conn, media, self.seq).await?;
        for id in media {
            docs.extend(self.docs.get(*id).into_iter().flatten().cloned());
        }
        Ok(docs)
    }

    /// Where the file is used now. Ask in the turn that deletes it.
    pub async fn find(&self, conn: &mut SqliteConnection, id: &str) -> Result<Usage, DbError> {
        let docs = self.naming(conn, &[id]).await?;
        find_among(conn, Target::Media(id), Some(&docs)).await
    }

    /// Those of these files that something uses now, saved versions and captions
    /// included.
    pub async fn used(
        &self,
        conn: &mut SqliteConnection,
        media: &[&str],
    ) -> Result<HashSet<String>, DbError> {
        let docs = self.naming(conn, media).await?;
        let captions: Vec<String> = sqlx::query_scalar(
            "SELECT media_id FROM media_captions
             WHERE media_id IN (SELECT value FROM json_each(?))",
        )
        .bind(serde_json::to_string(media)?)
        .fetch_all(&mut *conn)
        .await?;
        let mut used: HashSet<String> = captions.into_iter().collect();
        named_by(conn, Some(&docs), Some(media), "true", |_, id| {
            used.insert(id.to_owned());
            true
        })
        .await?;
        Ok(used)
    }
}

#[cfg(test)]
mod tests;
