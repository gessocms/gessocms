//! Draft revisions: which one a page or item is at, who wrote it and what it
//! touched.
//!
//! A trigger counts every draft write and leaves a row in `edits` (0033).
//! [`sign_in`] fills that row in. [`rebase_in`] uses the rows to move an edit
//! made on an older revision onto the current one.

use crate::pending::{self, Text, Who};
use crate::targets::Doc;
use crate::together::{self, Dropped, Meeting, Others, Written};
use crate::DbError;
use gesso_core::changes::Patch;
use gesso_core::content::{Target, ValidationError};
use gesso_core::merge::{self, Overlap, Touched};
use gesso_core::suggest::{self, Difference, Suggestion};
use sqlx::{SqliteConnection, SqlitePool};

/// Who is writing. `client` is one editor tab; `batch` names one save so that a
/// resend after a lost reply is recognised.
#[derive(Debug, Default, Clone, Copy)]
pub struct Author<'a> {
    pub user: Option<&'a str>,
    pub client: Option<&'a str>,
    pub batch: Option<&'a str>,
    pub change: Option<&'a str>,
    /// Name of the agent that writes by itself, for `user` or for nobody.
    pub agent: Option<&'a str>,
    /// The suggestion or change set that this write comes from.
    pub suggestion: Option<&'a str>,
    /// Another person whose text this is, as well as `user`'s.
    pub also: Option<&'a str>,
    /// This brings an earlier text back. It is for whom to name where nobody
    /// noted who wrote it.
    pub back: Option<&'a [Who]>,
}

impl<'a> Author<'a> {
    pub fn user(id: &'a str) -> Self {
        Self {
            user: Some(id),
            ..Self::default()
        }
    }
}

/// The state an edit was made on.
#[derive(Debug, Default, Clone, Copy)]
pub struct Base<'a> {
    /// Newest revision by someone else that the author had on screen.
    /// `None` skips the check, for callers that have no such state.
    pub revision: Option<i64>,
    /// The author's own tab. Its earlier writes are part of what they saw.
    pub client: Option<&'a str>,
    /// Names this one save. Sending it again returns the first result.
    pub batch: Option<&'a str>,
    /// Overlaps up to this revision were shown to the author, who chose to
    /// overwrite them.
    pub accept: Option<i64>,
    /// Overlaps up to this revision were shown to the author, who chose to
    /// leave them as the others wrote them.
    pub yields: Option<i64>,
    /// What the texts in this save said before, for [`crate::together`].
    pub was: &'a [Written],
    /// Nobody may have written since `revision`, not even what would fit.
    pub exact: bool,
}

/// The latest write to a draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    pub revision: i64,
    pub at: i64,
    pub user: Option<String>,
    pub name: Option<String>,
    pub client: Option<String>,
}

/// Why an edit could not be combined with what is stored.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Clash {
    /// Empty when the history does not reach back far enough to tell.
    pub overlaps: Vec<Overlap>,
    /// Of a suggestion: what it was made for, what it says and what is there.
    pub differences: Vec<Difference>,
    /// Of texts that both changed: only the paragraphs that two people changed.
    pub meetings: Vec<Meeting>,
    /// Display name of the person whose edit is in the way.
    pub by: Option<String>,
    pub by_user: Option<String>,
}

struct Write {
    revision: i64,
    user: Option<String>,
    name: Option<String>,
    touched: Option<Touched>,
}

pub async fn current_in(conn: &mut SqliteConnection, target: &Target) -> Result<i64, DbError> {
    Ok(head_in(conn, target).await?.revision)
}

/// The newest draft write, and what `user`, who asks, is called: an open editor
/// wants both every few seconds, so it is one question. Refuses as [`head_in`].
pub async fn head_for(
    pool: &SqlitePool,
    target: &Target,
    user: &str,
) -> Result<(Head, String), DbError> {
    let row = sqlx::query!(
        r#"
        SELECT d.revision AS "revision!: i64", d.updated_at AS "at!: i64", e.actor AS "user?",
               coalesce(u.display_name, u.name) AS "name?: String", e.client AS "client?",
               coalesce(me.display_name, me.name) AS "me!: String"
        FROM (SELECT id, revision, updated_at FROM pages WHERE id = ?1 AND deleted_at IS NULL
              UNION ALL
              SELECT id, revision, updated_at FROM items WHERE id = ?1 AND deleted_at IS NULL) d
        JOIN users me ON me.id = ?2
        LEFT JOIN edits e ON e.target_id = d.id AND e.revision = d.revision
        LEFT JOIN users u ON u.id = e.actor
        "#,
        target.id,
        user
    )
    .fetch_optional(pool)
    .await?
    .ok_or(DbError::NotFound)?;
    let head = Head {
        revision: row.revision,
        at: row.at,
        user: row.user,
        name: row.name,
        client: row.client,
    };
    Ok((head, row.me))
}

/// [`DbError::NotFound`] also for what is in the trash.
pub async fn head_in(conn: &mut SqliteConnection, target: &Target) -> Result<Head, DbError> {
    sqlx::query_as!(
        Head,
        r#"
        SELECT d.revision AS "revision!: i64", d.updated_at AS "at!: i64", e.actor AS "user?",
               coalesce(u.display_name, u.name) AS "name?: String", e.client AS "client?"
        FROM (SELECT id, revision, updated_at FROM pages WHERE id = ?1 AND deleted_at IS NULL
              UNION ALL
              SELECT id, revision, updated_at FROM items WHERE id = ?1 AND deleted_at IS NULL) d
        LEFT JOIN edits e ON e.target_id = d.id AND e.revision = d.revision
        LEFT JOIN users u ON u.id = e.actor
        "#,
        target.id
    )
    .fetch_optional(&mut *conn)
    .await?
    .ok_or(DbError::NotFound)
}

/// Record who made the write that just happened and what it touched, if it
/// changed the draft at all. `before` is the revision and content it started
/// from. Whoever wrote cannot approve this draft.
pub(crate) async fn sign_in(
    conn: &mut SqliteConnection,
    target: &Target,
    before: (i64, Text),
    after: &Text,
    by: &Author<'_>,
) -> Result<(), DbError> {
    let revision = current_in(conn, target).await?;
    if revision == before.0 {
        return Ok(());
    }
    pending::note_in(conn, target, (&before.1, after), revision, by).await?;
    if let Some(user) = by.user {
        crate::approvals::note_editor(conn, target, user).await?;
        if by.agent.is_none() && by.suggestion.is_none() {
            pending::taken_up_in(conn, target, after).await?;
        }
    }
    crate::schedules::line_up_in(conn, target).await?;
    let touched = merge::diff(&before.1.node, &after.node);
    let texts = together::replaced(&before.1.node, &touched);
    let touched = serde_json::to_string(&touched)?;
    sqlx::query!(
        r#"
        UPDATE edits SET actor = ?, client = ?, batch = ?, change_id = ?, touched = ?
        WHERE target_id = ? AND revision = ?
        "#,
        by.user,
        by.client,
        by.batch,
        by.change,
        touched,
        target.id,
        revision
    )
    .execute(&mut *conn)
    .await?;
    if let Some(texts) = texts {
        sqlx::query("UPDATE edits SET texts = ? WHERE target_id = ? AND revision = ?")
            .bind(texts)
            .bind(&target.id)
            .bind(revision)
            .execute(conn)
            .await?;
    }
    Ok(())
}

/// The revision and change a batch produced, if it was applied before.
pub(crate) async fn batch_in(
    conn: &mut SqliteConnection,
    target: &Target,
    batch: &str,
) -> Result<Option<(i64, Option<String>)>, DbError> {
    let row = sqlx::query!(
        r#"SELECT revision AS "revision!", change_id FROM edits WHERE target_id = ? AND batch = ?"#,
        target.id,
        batch
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.map(|r| (r.revision, r.change_id)))
}

/// Writes by others after `base`, oldest first. `None` when the log has a hole.
async fn others_since(
    conn: &mut SqliteConnection,
    target: &Target,
    base: i64,
    client: Option<&str>,
) -> Result<Option<Vec<Write>>, DbError> {
    let head = current_in(conn, target).await?;
    if base == head {
        return Ok(Some(Vec::new()));
    }
    let rows = sqlx::query!(
        r#"
        SELECT e.revision AS "revision!", e.actor, e.client, e.touched,
               coalesce(u.display_name, u.name) AS "name?: String"
        FROM edits e LEFT JOIN users u ON u.id = e.actor
        WHERE e.target_id = ? AND e.revision > ?
        ORDER BY e.revision ASC
        "#,
        target.id,
        base
    )
    .fetch_all(&mut *conn)
    .await?;
    // A base from the future means the database was restored from a backup.
    if base > head || rows.len() as i64 != head - base {
        return Ok(None);
    }
    rows.into_iter()
        .filter(|r| client.is_none() || r.client.as_deref() != client)
        .map(|r| {
            Ok(Write {
                revision: r.revision,
                user: r.actor,
                name: r.name,
                touched: r.touched.as_deref().map(serde_json::from_str).transpose()?,
            })
        })
        .collect::<Result<Vec<_>, DbError>>()
        .map(Some)
}

/// True when someone else wrote to the draft after `base`.
pub(crate) async fn behind_in(
    conn: &mut SqliteConnection,
    target: &Target,
    base: &Base<'_>,
) -> Result<bool, DbError> {
    let Some(revision) = base.revision else {
        return Ok(false);
    };
    Ok(others_since(conn, target, revision, base.client)
        .await?
        .is_none_or(|w| !w.is_empty()))
}

/// Move `patch` from the state in `base` onto `doc` as stored now. Also says
/// which version goes, when the author decided between two.
pub(crate) async fn rebase_in(
    conn: &mut SqliteConnection,
    doc: &Doc,
    base: &Base<'_>,
    patch: Patch,
) -> Result<Result<(Patch, Option<Dropped>), Clash>, DbError> {
    let Some(revision) = base.revision else {
        return Ok(Ok((patch, None)));
    };
    let accept = base.accept.unwrap_or(revision);
    let target = &doc.target();
    let Some(writes) = others_since(conn, target, revision, base.client).await? else {
        // The author has seen the draft as of `accept`, so only positions are
        // unknown. Without a log the patch is taken as written for that state.
        if base.accept.is_some() && nothing_after(conn, target, base, base.accept).await? {
            return Ok(Ok((patch, Some(Dropped::Theirs))));
        }
        if base.yields.is_some() && nothing_after(conn, target, base, base.yields).await? {
            return Ok(Ok((Patch::new(), Some(Dropped::Ours(patch)))));
        }
        let head = head_in(conn, target).await?;
        return Ok(Err(Clash {
            by: head.name,
            by_user: head.user,
            ..Clash::default()
        }));
    };
    if writes.is_empty() && base.was.is_empty() {
        return Ok(Ok((patch, None)));
    }
    let (mut accepted, mut theirs) = (Vec::new(), Vec::new());
    for w in &writes {
        match &w.touched {
            Some(t) if w.revision <= accept => accepted.push(t.clone()),
            Some(t) => theirs.push(t.clone()),
            None if w.revision <= accept => {}
            None if base.yields.is_some_and(|yields| w.revision <= yields) => {
                return Ok(Ok((Patch::new(), Some(Dropped::Ours(patch)))));
            }
            None => {
                return Ok(Err(Clash {
                    by: w.name.clone(),
                    by_user: w.user.clone(),
                    ..Clash::default()
                }))
            }
        }
    }
    let others = Others {
        writes: (writes.iter())
            .filter_map(|w| Some((w.revision, w.touched.as_ref()?)))
            .collect(),
    };
    let fitted = together::fit_in(conn, doc, base, &others, patch).await?;
    for write in &mut theirs {
        write.fields.retain(|field| !fitted.done.contains(field));
    }
    let moved = merge::rebase(&doc.node(), &accepted, &theirs, &fitted.patch);
    let mut overlaps = match moved {
        Ok(patch) if fitted.meetings.is_empty() => return Ok(Ok((patch, fitted.dropped))),
        Ok(_) => Vec::new(),
        Err(overlaps) => overlaps,
    };
    for overlap in together::overlaps(&fitted.meetings) {
        if !overlaps.contains(&overlap) {
            overlaps.push(overlap);
        }
    }
    let culprit = overlaps
        .first()
        .and_then(|o| {
            let last = |meets: &dyn Fn(&Write) -> bool| writes.iter().rev().find(|w| meets(w));
            last(&|w| meets(w, o)).or_else(|| last(&|w| names(w, &o.node)))
        })
        .or(writes.last());
    // Of a text that several people changed, the log does not say who wrote
    // which paragraph. Nobody is named for the words of somebody else.
    let several = fitted.meetings.iter().any(|m| {
        let mut who = (writes.iter())
            .filter(|w| {
                overlaps
                    .iter()
                    .any(|o| o.node == m.node && o.field == m.field && meets(w, o))
            })
            .map(|w| &w.user);
        who.next()
            .is_some_and(|first| who.any(|next| next != first))
    });
    let (by, by_user) = match culprit {
        Some(_) if several => (None, None),
        Some(w) => (w.name.clone(), w.user.clone()),
        None => {
            let head = head_in(conn, target).await?;
            (head.name, head.user)
        }
    };
    Ok(Err(Clash {
        by,
        by_user,
        overlaps,
        meetings: fitted.meetings,
        differences: Vec::new(),
    }))
}

/// Who changed what `patch` is about since `revision`, if anybody did. `doc` is
/// what `patch` was written for: the draft as it is now.
pub async fn changed_since_in(
    conn: &mut SqliteConnection,
    doc: &Doc,
    revision: i64,
    patch: &Patch,
) -> Result<Option<Clash>, DbError> {
    let base = Base {
        revision: Some(revision),
        ..Base::default()
    };
    Ok(rebase_in(conn, doc, &base, patch.clone()).await?.err())
}

/// Move a suggestion that was made on revision `made_on` onto `doc` as stored
/// now. Unlike [`rebase_in`] this does not need the log: see
/// [`gesso_core::suggest`].
pub(crate) async fn fit_in(
    conn: &mut SqliteConnection,
    doc: &Doc,
    suggestion: Suggestion<'_>,
    made_on: Option<i64>,
    base: &Base<'_>,
) -> Result<Result<Patch, Clash>, DbError> {
    let insist =
        base.accept.is_some() && nothing_after(conn, &doc.target(), base, base.accept).await?;
    let same_length = suggestion.patch.len() == suggestion.inverse.len();
    let (patch, clash) = match same_length {
        true => fit_rest_in(conn, doc, suggestion, made_on, insist).await?,
        // Made before its inverse was kept step by step: nothing to compare.
        false if insist => (suggestion.patch.to_vec(), None),
        false => {
            let head = head_in(conn, &doc.target()).await?;
            let clash = Clash {
                by: head.name,
                by_user: head.user,
                ..Clash::default()
            };
            (Patch::new(), Some(clash))
        }
    };
    Ok(clash.map_or(Ok(patch), Err))
}

/// [`fit_in`], with the patch for everything that nobody touched since.
pub(crate) async fn fit_rest_in(
    conn: &mut SqliteConnection,
    doc: &Doc,
    suggestion: Suggestion<'_>,
    made_on: Option<i64>,
    insist: bool,
) -> Result<(Patch, Option<Clash>), DbError> {
    let target = &doc.target();
    let writes = match made_on {
        Some(revision) => others_since(conn, target, revision, None).await?,
        None => None,
    };
    let log: Option<Vec<Touched>> = writes
        .as_ref()
        .and_then(|writes| writes.iter().map(|w| w.touched.clone()).collect());
    let (patch, differences) = suggest::fit_rest(&doc.node(), suggestion, log.as_deref(), insist)
        .map_err(|err| ValidationError::InvalidPatch(err.reason()))?;
    if differences.is_empty() {
        return Ok((patch, None));
    }
    let writes = writes.unwrap_or_default();
    let culprit = (writes.iter().rev())
        .find(|w| differences.iter().any(|d| names(w, &d.node)))
        .or(writes.last());
    let (by, by_user) = match culprit {
        Some(write) => (write.name.clone(), write.user.clone()),
        None => {
            let head = head_in(conn, target).await?;
            (head.name, head.user)
        }
    };
    let clash = Clash {
        overlaps: differences.iter().map(Difference::overlap).collect(),
        differences,
        by,
        by_user,
        ..Clash::default()
    };
    Ok((patch, Some(clash)))
}

/// Nobody else wrote after `seen`, which the author was shown.
async fn nothing_after(
    conn: &mut SqliteConnection,
    target: &Target,
    base: &Base<'_>,
    seen: Option<i64>,
) -> Result<bool, DbError> {
    let seen = Base {
        revision: seen,
        ..*base
    };
    Ok(!behind_in(conn, target, &seen).await?)
}

fn names(write: &Write, node: &str) -> bool {
    write.touched.as_ref().is_some_and(|t| {
        t.fields.iter().any(|(id, _)| id == node)
            || t.added.iter().any(|id| id == node)
            || t.left.iter().any(|l| l.id == node)
    })
}

/// Whether this write is the one that an edit meets in `overlap`.
fn meets(write: &Write, overlap: &Overlap) -> bool {
    let fields = write.touched.as_ref().map(|t| t.fields.iter());
    (fields.into_iter().flatten()).any(|(id, field)| *id == overlap.node && *field == overlap.field)
}
