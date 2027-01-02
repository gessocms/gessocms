//! Change log of pages and items: patches with inverses, `source` and `status`.

use crate::revisions::{self, Author, Base, Clash};
use crate::rights::{Because, Given, Right};
use crate::sessions::Asked;
use crate::targets::Doc;
use crate::{audit, clamp_limit, now_ms, together, versions, DbError};
use gesso_core::changes::{ChangeSource, ChangeStatus, Node, Op, Patch, MAX_OPS};
use gesso_core::content::{new_id, Target, TargetKind, ValidationError};
use gesso_core::suggest::{self, Around, Suggestion};
use serde_json::{json, Value};
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::HashMap;
use std::str::FromStr;

/// Hard cap on one keyset page of history.
pub const LIST_MAX: i64 = 200;
/// Open `proposed` rows kept per page or item.
pub const MAX_PROPOSED_PER_PAGE: i64 = 200;
/// Total change rows (any status) kept per page or item.
pub const MAX_CHANGES_PER_PAGE: i64 = 400;
/// Saves of an item that always stay, however long its texts are. An undo goes
/// back from the latest one, step by step.
const MIN_SAVES: i64 = 20;
/// Older saves of an item stay while all of them together are this small. Each
/// one holds the whole text before and after it, and somebody who writes an
/// article saves hundreds of times.
const MAX_SAVES_BYTES: i64 = 256 * 1024;

#[derive(Debug, Clone)]
pub struct Change {
    pub id: String,
    pub target: Target,
    pub site_id: String,
    pub source: ChangeSource,
    pub status: ChangeStatus,
    pub patch: Patch,
    pub inverse: Patch,
    pub created_by: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub kept_seq: Option<i64>,
}

#[derive(Debug)]
pub struct ChangeSummary {
    pub id: String,
    pub target: Target,
    pub site_id: String,
    pub source: ChangeSource,
    pub status: ChangeStatus,
    pub created_by: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(sqlx::FromRow)]
struct ChangeRow {
    id: String,
    target_kind: String,
    target_id: String,
    site_id: String,
    source: String,
    status: String,
    patch_json: String,
    inverse_json: String,
    created_by: Option<String>,
    created_at: i64,
    updated_at: i64,
    kept_seq: Option<i64>,
}

struct ChangeSummaryRow {
    id: String,
    target_kind: String,
    target_id: String,
    site_id: String,
    source: String,
    status: String,
    created_by: Option<String>,
    created_at: i64,
    updated_at: i64,
}

fn map_source(s: &str) -> Result<ChangeSource, DbError> {
    ChangeSource::from_str(s)
        .map_err(|_| DbError::Validation(ValidationError::InvalidChangeSource(s.into())))
}

fn map_status(s: &str) -> Result<ChangeStatus, DbError> {
    ChangeStatus::from_str(s)
        .map_err(|_| DbError::Validation(ValidationError::InvalidChangeStatus(s.into())))
}

fn to_change(row: ChangeRow) -> Result<Change, DbError> {
    Ok(Change {
        id: row.id,
        target: Target {
            kind: row.target_kind.parse()?,
            id: row.target_id,
        },
        site_id: row.site_id,
        source: map_source(&row.source)?,
        status: map_status(&row.status)?,
        patch: serde_json::from_str(&row.patch_json)?,
        inverse: serde_json::from_str(&row.inverse_json)?,
        created_by: row.created_by,
        created_at: row.created_at,
        updated_at: row.updated_at,
        kept_seq: row.kept_seq,
    })
}

fn to_summary(row: ChangeSummaryRow) -> Result<ChangeSummary, DbError> {
    Ok(ChangeSummary {
        id: row.id,
        target: Target {
            kind: row.target_kind.parse()?,
            id: row.target_id,
        },
        site_id: row.site_id,
        source: map_source(&row.source)?,
        status: map_status(&row.status)?,
        created_by: row.created_by,
        created_at: row.created_at,
        updated_at: row.updated_at,
    })
}

fn check_patch(patch: &Patch) -> Result<(), DbError> {
    if patch.is_empty() || patch.len() > MAX_OPS {
        return Err(DbError::Validation(ValidationError::TooLong("patch")));
    }
    Ok(())
}

pub struct NewChange<'a> {
    pub site_id: &'a str,
    pub target: &'a Target,
    pub source: ChangeSource,
    pub patch: Patch,
    /// Ready-made sections in `patch` that the server built.
    pub built: &'a [Node],
    pub created_by: Option<&'a str>,
    pub ip: Option<&'a str>,
    pub keep: bool,
    /// What `created_by` may do with the design. A suggestion can hold
    /// anything: it counts what the person may do who keeps it.
    pub right: Right<'a>,
}

/// True when another `proposed` row would be rejected. Callers that pay for
/// a provider request check this first; `record` enforces the same cap.
pub async fn proposed_cap_reached(
    pool: &SqlitePool,
    site_id: &str,
    target: &Target,
) -> Result<bool, DbError> {
    let mut conn = pool.acquire().await?;
    let n = count_status(&mut conn, site_id, target, "proposed").await?;
    Ok(n >= MAX_PROPOSED_PER_PAGE)
}

/// Validate `patch` against the current draft, store it as `proposed`.
/// With `keep` it is applied right away. Editors use [`save`], which also
/// checks what other people changed in the meantime.
pub async fn record(
    pool: &SqlitePool,
    asked: Asked<'_>,
    new: NewChange<'_>,
) -> Result<Change, DbError> {
    let mut tx = asked.begin(pool).await?;
    let ip = new.ip;
    let out = if new.keep && new.source == ChangeSource::User {
        keep_new_in(&mut tx, new, &Author::default()).await?
    } else {
        let change = record_in(&mut tx, new).await?;
        let (actor, subject) = (
            change.created_by.as_deref(),
            Some(change.target.id.as_str()),
        );
        let detail = origin_in(&mut tx, &change, None).await?;
        let detail = detail.as_deref();
        audit::record(&mut *tx, "change_record", actor, subject, ip, detail).await?;
        change
    };
    tx.commit().await?;
    Ok(out)
}

/// What became of a suggestion, for the audit log.
const DISCARDED: &str = "discarded";
const TAKEN_BACK: &str = "taken back";

/// Which suggestion a change comes from, for the audit log, and what became of
/// it unless somebody kept it: `suggestion by Claude (ch_1), discarded`, or
/// `AI suggestion` for one of the AI in the editor. [`crate::dashboard`] reads it.
async fn origin_in(
    conn: &mut SqliteConnection,
    change: &Change,
    then: Option<&str>,
) -> Result<Option<String>, DbError> {
    if change.source != ChangeSource::Ai {
        return Ok(None);
    }
    let set: Option<(String, String)> = sqlx::query_as(
        "SELECT s.app, s.id FROM changes c JOIN change_sets s ON s.id = c.set_id WHERE c.id = ?",
    )
    .bind(&change.id)
    .fetch_optional(conn)
    .await?;
    let from = match set {
        Some((app, id)) => format!("suggestion by {app} ({id})"),
        None => "AI suggestion".to_owned(),
    };
    Ok(Some(match then {
        Some(then) => format!("{from}, {then}"),
        None => from,
    }))
}

async fn keep_new_in(
    conn: &mut SqliteConnection,
    new: NewChange<'_>,
    by: &Author<'_>,
) -> Result<Change, DbError> {
    let ip = new.ip;
    let by = Author {
        user: new.created_by,
        ..*by
    };
    let (built, right) = (new.built, new.right);
    let change = record_in(conn, new).await?;
    let change = transition_in(conn, change, ChangeStatus::Kept, &by, (right, built)).await?;
    audit::record_edit(conn, by.user, &change.target.id, ip).await?;
    Ok(change)
}

/// Keep or undo a change that was stored before, and record that.
async fn decide_in(
    conn: &mut SqliteConnection,
    change: Change,
    to: ChangeStatus,
    by: &Author<'_>,
    ip: Option<&str>,
    right: (Right<'_>, &[Node]),
) -> Result<Change, DbError> {
    let was = change.status;
    let change = transition_in(conn, change, to, by, right).await?;
    let event = if to == ChangeStatus::Kept {
        "change_keep"
    } else {
        "change_undo"
    };
    let then = match (was, to) {
        (ChangeStatus::Proposed, ChangeStatus::Undone) => Some(DISCARDED),
        (_, ChangeStatus::Undone) => Some(TAKEN_BACK),
        _ => None,
    };
    let kept = to == ChangeStatus::Kept && was != ChangeStatus::Undone;
    let detail = origin_in(conn, &change, then).await?;
    let detail = detail.or_else(|| kept.then(|| "suggested change".to_owned()));
    audit::record(
        &mut *conn,
        event,
        by.user,
        Some(&change.target.id),
        ip,
        detail.as_deref(),
    )
    .await?;
    Ok(change)
}

/// What a save did.
#[derive(Debug)]
pub struct Saved {
    /// `None` when nothing was left to apply: someone else had already made the
    /// same edit, or the batch was saved before and its log row has expired.
    pub change: Option<Change>,
    /// The draft revision that holds this save.
    pub revision: i64,
    /// Someone else has written since the author last loaded the page, so the
    /// stored draft holds more than the author's screen shows.
    pub behind: bool,
    /// The batch was applied by an earlier request. Nothing was written now.
    pub repeated: bool,
}

#[derive(Debug)]
pub enum SaveError {
    /// Someone else changed the same thing. Nothing was written.
    Clash(Clash),
    Db(DbError),
}

impl<E: Into<DbError>> From<E> for SaveError {
    fn from(err: E) -> Self {
        Self::Db(err.into())
    }
}

/// Apply an editor's patch in one transaction: recognise a resend by its batch,
/// move the patch from the state in `base` onto the current one, apply it.
pub async fn save(
    pool: &SqlitePool,
    asked: Asked<'_>,
    new: NewChange<'_>,
    base: Base<'_>,
) -> Result<Saved, SaveError> {
    let mut tx = asked.begin(pool).await?;
    let saved = save_in(&mut tx, new, base).await?;
    tx.commit().await?;
    Ok(saved)
}

/// [`save`] in the caller's transaction. After an error nothing was written.
pub async fn save_in(
    conn: &mut SqliteConnection,
    mut new: NewChange<'_>,
    base: Base<'_>,
) -> Result<Saved, SaveError> {
    let (site_id, target) = (new.site_id, new.target);
    if let Some(done) = repeated_in(conn, site_id, target, &base).await? {
        return Ok(done);
    }
    let doc = Doc::get_in_site(conn, site_id, target)
        .await?
        .ok_or(DbError::NotFound)?;
    check_patch(&new.patch)?;
    let sent = together::sent(&new.patch, &base, target.kind == TargetKind::Item);
    let (patch, dropped) = revisions::rebase_in(conn, &doc, &base, new.patch)
        .await?
        .map_err(SaveError::Clash)?;
    new.patch = patch;
    let behind = revisions::behind_in(conn, target, &base).await?;
    if behind && base.exact {
        return Err(SaveError::Clash(Clash::default()));
    }
    if let Some(dropped) = dropped {
        versions::not_chosen_in(conn, &doc, dropped, new.created_by).await?;
    }
    let change = if new.patch.is_empty() {
        None
    } else {
        let by = Author {
            client: base.client,
            batch: base.batch,
            ..Author::default()
        };
        Some(keep_new_in(conn, new, &by).await?)
    };
    let revision = revisions::current_in(conn, target).await?;
    if change.is_some() {
        together::note_sent_in(conn, target, revision, &sent).await?;
    }
    Ok(Saved {
        revision,
        change,
        behind,
        repeated: false,
    })
}

/// Names one change.
#[derive(Clone, Copy)]
pub struct Key<'a> {
    pub site_id: &'a str,
    pub target: &'a Target,
    pub id: &'a str,
}

/// Apply a stored suggestion. It is compared with the draft as it is now, not
/// with what the tab in `base` has loaded. `right` is that of the person who
/// keeps it, whoever suggested it.
pub async fn keep(
    pool: &SqlitePool,
    asked: Asked<'_>,
    key: Key<'_>,
    base: Base<'_>,
    actor: Option<&str>,
    ip: Option<&str>,
    right: Right<'_>,
) -> Result<Saved, SaveError> {
    let kept = ChangeStatus::Kept;
    settle(pool, asked, key, kept, base, (actor, ip), right).await
}

/// Take a proposal or a kept change back. A kept one only while no later change
/// builds on it, so its inverse still fits.
pub async fn undo(
    pool: &SqlitePool,
    asked: Asked<'_>,
    key: Key<'_>,
    base: Base<'_>,
    actor: Option<&str>,
    ip: Option<&str>,
) -> Result<Saved, SaveError> {
    let right = Right::Allowed(Because::WasHere);
    let undone = ChangeStatus::Undone;
    settle(pool, asked, key, undone, base, (actor, ip), right).await
}

/// Put what visitors see into the draft, as one kept change that can be undone.
/// `change` is `None` when the draft says that already. This replaces
/// everything, so it is refused when someone else has written after `base`.
pub async fn back_to_live(
    pool: &SqlitePool,
    asked: Asked<'_>,
    site_id: &str,
    target: &Target,
    base: Base<'_>,
    actor: Option<&str>,
    ip: Option<&str>,
) -> Result<Saved, SaveError> {
    let mut tx = asked.begin(pool).await?;
    if let Some(done) = repeated_in(&mut tx, site_id, target, &base).await? {
        return Ok(done);
    }
    let doc = Doc::get_in_site(&mut tx, site_id, target)
        .await?
        .ok_or(DbError::NotFound)?;
    let live = doc.live_in(&mut tx).await?.ok_or(DbError::NotPublic)?;
    let seen = Base {
        revision: base.accept.or(base.revision),
        ..base
    };
    if revisions::behind_in(&mut tx, target, &seen).await? {
        let head = revisions::head_in(&mut tx, target).await?;
        return Err(SaveError::Clash(Clash {
            by: head.name,
            by_user: head.user,
            ..Clash::default()
        }));
    }
    let mut change = None;
    if !crate::standing::settled_in(&mut tx, target).await? {
        versions::safety_in(&mut tx, site_id, target, actor, versions::BEFORE_LIVE).await?;
        let by = Author {
            user: actor,
            client: base.client,
            batch: base.batch,
            back: Some(&[]),
            ..Author::default()
        };
        let right = Right::Allowed(Because::WasHere);
        change = replace_in(&mut tx, site_id, &doc, &live, (&by, right), ip).await?;
        let event = "back_to_live";
        audit::record(&mut *tx, event, actor, Some(&target.id), ip, None).await?;
    }
    let revision = revisions::current_in(&mut tx, target).await?;
    tx.commit().await?;
    Ok(Saved {
        change,
        revision,
        behind: false,
        repeated: false,
    })
}

/// Give a draft everything that `to` says, as one kept change that can be
/// undone, and kept again. `None` when it said the same already, or when the
/// way back does not pass as an edit.
pub(crate) async fn replace_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    doc: &Doc,
    to: &Doc,
    (by, right): (&Author<'_>, Right<'_>),
    ip: Option<&str>,
) -> Result<Option<Change>, DbError> {
    let target = &doc.target();
    let patch = doc.patch_to(to);
    let (was, then) = (doc.beside(), to.beside());
    // Blocks from an old release may not pass as an edit of today. They go back
    // all the same.
    let Ok(inverse) = doc.clone().apply_inverse(&patch) else {
        to.update_in(conn, by, right).await?;
        supersede_kept(conn, site_id, target).await?;
        return Ok(None);
    };
    if patch.is_empty() && was == then {
        to.update_in(conn, by, right).await?;
        return Ok(None);
    }
    cap(conn, site_id, target).await?;
    let new = NewChange {
        site_id,
        target,
        source: ChangeSource::User,
        patch,
        built: &[],
        created_by: by.user,
        ip,
        keep: true,
        right,
    };
    let made = insert_change(conn, new, inverse).await?;
    let seq = next_kept_seq(conn, site_id, target).await?;
    let beside = was.zip(then).map(|(mut was, then)| {
        was["then"] = then;
        was.to_string()
    });
    sqlx::query("UPDATE changes SET status = 'kept', kept_seq = ?, beside_json = ? WHERE id = ?")
        .bind(seq)
        .bind(beside)
        .bind(&made.id)
        .execute(&mut *conn)
        .await?;
    let by = Author {
        change: Some(&made.id),
        ..*by
    };
    to.update_in(conn, &by, right).await?;
    get_in(conn, site_id, target, &made.id).await
}

async fn settle(
    pool: &SqlitePool,
    asked: Asked<'_>,
    Key {
        site_id,
        target,
        id,
    }: Key<'_>,
    to: ChangeStatus,
    base: Base<'_>,
    (actor, ip): (Option<&str>, Option<&str>),
    right: Right<'_>,
) -> Result<Saved, SaveError> {
    let mut tx = asked.begin(pool).await?;
    if let Some(done) = repeated_in(&mut tx, site_id, target, &base).await? {
        return Ok(done);
    }
    let change = get_in(&mut tx, site_id, target, id)
        .await?
        .ok_or(DbError::NotFound)?;
    let saved = settle_in(&mut tx, change, to, &base, (actor, ip), right).await?;
    tx.commit().await?;
    Ok(saved)
}

/// [`keep`] or [`undo`] in the caller's transaction. After an error nothing was
/// written.
pub(crate) async fn settle_in(
    conn: &mut SqliteConnection,
    mut change: Change,
    to: ChangeStatus,
    base: &Base<'_>,
    (actor, ip): (Option<&str>, Option<&str>),
    right: Right<'_>,
) -> Result<Saved, SaveError> {
    let target = &change.target.clone();
    let built = built_in(conn, &change).await?;
    if to == ChangeStatus::Kept && change.status == ChangeStatus::Proposed {
        change.patch = fit_in(conn, &change, base).await?;
    }
    let behind = revisions::behind_in(conn, target, base).await?;
    let by = Author {
        user: actor,
        client: base.client,
        batch: base.batch,
        ..Author::default()
    };
    let change = decide_in(conn, change, to, &by, ip, (right, &built)).await?;
    Ok(Saved {
        change: Some(change),
        revision: revisions::current_in(conn, target).await?,
        behind,
        repeated: false,
    })
}

/// Refuse a suggestion. The draft never held it, and may be in the trash.
pub(crate) async fn drop_in(
    conn: &mut SqliteConnection,
    change: Change,
    (actor, ip): (Option<&str>, Option<&str>),
) -> Result<(), DbError> {
    if change.status != ChangeStatus::Proposed {
        return Err(DbError::Conflict);
    }
    let by = Author {
        user: actor,
        ..Author::default()
    };
    let right = (Right::Allowed(Because::WasHere), &[][..]);
    decide_in(conn, change, ChangeStatus::Undone, &by, ip, right).await?;
    Ok(())
}

/// Keep what nobody touched since the suggestion was made, and say what was
/// left out. A suggestion of which nothing is left counts as undone.
pub(crate) async fn keep_rest_in(
    conn: &mut SqliteConnection,
    mut change: Change,
    (actor, ip): (Option<&str>, Option<&str>),
    right: Right<'_>,
) -> Result<(Change, Option<Clash>), DbError> {
    if change.status != ChangeStatus::Proposed {
        return Err(DbError::Conflict);
    }
    let built = built_in(conn, &change).await?;
    let made = made_on_in(conn, &change).await?;
    let (patch, clash) = {
        let (doc, revision, around) = &made;
        let suggestion = suggestion(&change, around.as_ref());
        revisions::fit_rest_in(conn, doc, suggestion, *revision, false).await?
    };
    let to = match patch.is_empty() && clash.is_some() {
        true => ChangeStatus::Undone,
        false => {
            change.patch = patch;
            ChangeStatus::Kept
        }
    };
    let by = Author {
        user: actor,
        ..Author::default()
    };
    let change = decide_in(conn, change, to, &by, ip, (right, &built)).await?;
    Ok((change, clash))
}

pub(crate) async fn repeated_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
    base: &Base<'_>,
) -> Result<Option<Saved>, DbError> {
    let Some(batch) = base.batch else {
        return Ok(None);
    };
    let Some((revision, change)) = revisions::batch_in(conn, target, batch).await? else {
        return Ok(None);
    };
    Ok(Some(Saved {
        change: match change {
            Some(id) => get_in(conn, site_id, target, &id).await?,
            None => None,
        },
        revision,
        behind: revisions::behind_in(conn, target, base).await?,
        repeated: true,
    }))
}

pub(crate) async fn record_in(
    conn: &mut SqliteConnection,
    new: NewChange<'_>,
) -> Result<Change, DbError> {
    check_patch(&new.patch)?;
    let mut doc = Doc::get_in_site(conn, new.site_id, new.target)
        .await?
        .ok_or(DbError::NotFound)?;
    cap(conn, new.site_id, new.target).await?;
    let before = (!new.keep).then(|| doc.node());
    let built = new.built;
    let inverse = try_in(conn, &mut doc, &new.patch).await?;
    let change = insert_change(conn, new, inverse).await?;
    if let Some(before) = before {
        remember_in(conn, &change, &before, built).await?;
    }
    Ok(change)
}

/// The sections in a suggestion that the server built, as it built them.
async fn built_in(conn: &mut SqliteConnection, change: &Change) -> Result<Vec<Node>, DbError> {
    let ids: Option<String> = sqlx::query_scalar("SELECT built_json FROM changes WHERE id = ?")
        .bind(&change.id)
        .fetch_one(conn)
        .await?;
    let Some(ids) = ids else {
        return Ok(Vec::new());
    };
    let ids: Vec<String> = serde_json::from_str(&ids)?;
    let sections = change.patch.iter().filter_map(|op| match op {
        Op::Insert { node, .. } if ids.contains(&node.id) => Some(node.clone()),
        _ => None,
    });
    Ok(sections.collect())
}

/// Store what a suggestion was made on, and what of it the server made.
/// [`fit_in`] compares the first with the draft, [`built_in`] reads the second.
async fn remember_in(
    conn: &mut SqliteConnection,
    change: &Change,
    before: &Node,
    built: &[Node],
) -> Result<(), DbError> {
    let around = suggest::around(before, &change.patch)
        .map_err(|err| ValidationError::InvalidPatch(err.reason()))?;
    let ids: Vec<&str> = built.iter().map(|node| node.id.as_str()).collect();
    let ids = (!ids.is_empty())
        .then(|| serde_json::to_string(&ids))
        .transpose()?;
    sqlx::query(
        "UPDATE changes SET base_revision = ?, around_json = ?, built_json = ? WHERE id = ?",
    )
    .bind(revisions::current_in(conn, &change.target).await?)
    .bind(serde_json::to_string(&around)?)
    .bind(ids)
    .bind(&change.id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Make the patch of a suggestion fit the draft as it is now. Nothing that
/// somebody wrote since it was made is replaced, unless they have seen it: see
/// [`Base::accept`].
async fn fit_in(
    conn: &mut SqliteConnection,
    change: &Change,
    base: &Base<'_>,
) -> Result<Patch, SaveError> {
    let (doc, made_on, around) = made_on_in(conn, change).await?;
    let suggestion = suggestion(change, around.as_ref());
    revisions::fit_in(conn, &doc, suggestion, made_on, base)
        .await?
        .map_err(SaveError::Clash)
}

fn suggestion<'a>(change: &'a Change, around: Option<&'a Around>) -> Suggestion<'a> {
    Suggestion {
        patch: &change.patch,
        inverse: &change.inverse,
        around,
    }
}

/// The draft as it is now, and what is known about the one that the suggestion
/// was made on.
async fn made_on_in(
    conn: &mut SqliteConnection,
    change: &Change,
) -> Result<(Doc, Option<i64>, Option<Around>), DbError> {
    let doc = Doc::get_in_site(conn, &change.site_id, &change.target)
        .await?
        .ok_or(DbError::NotFound)?;
    let (made_on, around) = around_in(conn, change).await?;
    Ok((doc, made_on, around))
}

/// The revision that a suggestion was made on, and what stood around it there.
async fn around_in(
    conn: &mut SqliteConnection,
    change: &Change,
) -> Result<(Option<i64>, Option<Around>), DbError> {
    let (made_on, around): (Option<i64>, Option<String>) =
        sqlx::query_as("SELECT base_revision, around_json FROM changes WHERE id = ?")
            .bind(&change.id)
            .fetch_one(conn)
            .await?;
    let around = around.as_deref().map(serde_json::from_str).transpose()?;
    Ok((made_on, around))
}

/// How a suggestion looks on the draft as it is now: its patch for that draft,
/// the sections in it that the server built, and what stands in the way.
pub async fn look_in(
    conn: &mut SqliteConnection,
    change: &Change,
) -> Result<(Patch, Vec<Node>, Option<Clash>), DbError> {
    let (doc, made_on, around) = made_on_in(conn, change).await?;
    look_at_in(conn, change, (&doc, made_on, around)).await
}

/// [`look_in`] for a caller that has read the draft already.
pub async fn look_on_in(
    conn: &mut SqliteConnection,
    change: &Change,
    draft: &Doc,
) -> Result<(Patch, Vec<Node>, Option<Clash>), DbError> {
    let (made_on, around) = around_in(conn, change).await?;
    look_at_in(conn, change, (draft, made_on, around)).await
}

/// [`look_in`] for `doc`, which has other suggestions in it already and is not
/// stored like that.
pub async fn look_beside_in(
    conn: &mut SqliteConnection,
    change: &Change,
    doc: &Doc,
) -> Result<(Patch, Vec<Node>, Option<Clash>), DbError> {
    let (_, around) = around_in(conn, change).await?;
    look_at_in(conn, change, (doc, None, around)).await
}

async fn look_at_in(
    conn: &mut SqliteConnection,
    change: &Change,
    (doc, made_on, around): (&Doc, Option<i64>, Option<Around>),
) -> Result<(Patch, Vec<Node>, Option<Clash>), DbError> {
    let built = built_in(conn, change).await?;
    let suggestion = suggestion(change, around.as_ref());
    let (patch, clash) = revisions::fit_rest_in(conn, doc, suggestion, made_on, false).await?;
    Ok((patch, built, clash))
}

/// What of a suggestion can be decided about by itself, see
/// [`suggest::groups`].
pub fn groups(change: &Change, draft: &Node) -> Vec<(String, String)> {
    suggest::groups(draft, suggestion(change, None))
}

/// Refuse what these names are about, and leave the rest of the suggestion
/// open. False when it has nothing of them.
pub(crate) async fn leave_out_in(
    conn: &mut SqliteConnection,
    change: Change,
    names: &[String],
    who: (Option<&str>, Option<&str>),
) -> Result<bool, DbError> {
    if change.status != ChangeStatus::Proposed {
        return Err(DbError::Conflict);
    }
    let (doc, _, around) = made_on_in(conn, &change).await?;
    let out: Vec<bool> = (groups(&change, &doc.node()).iter())
        .map(|(_, name)| names.contains(name))
        .collect();
    if !out.contains(&true) {
        return Ok(false);
    }
    let halves = match out.contains(&false) {
        true => suggest::split(suggestion(&change, around.as_ref()), &out),
        false => None,
    };
    let Some((gone, rest)) = halves else {
        // All of it, or one that is so old that it goes as a whole.
        drop_in(conn, change, who).await?;
        return Ok(true);
    };
    cap(conn, &change.site_id, &change.target).await?;
    let json = |half: &suggest::Half| -> Result<[String; 3], serde_json::Error> {
        let patch = serde_json::to_string(&half.patch)?;
        let inverse = serde_json::to_string(&half.inverse)?;
        Ok([patch, inverse, serde_json::to_string(&half.around)?])
    };
    let now = now_ms();
    let [patch, inverse, around] = json(&gone)?;
    sqlx::query(
        "INSERT INTO changes (id, target_kind, target_id, site_id, source, status, patch_json,
                inverse_json, around_json, built_json, created_by, created_at, updated_at, set_id)
         SELECT ?, target_kind, target_id, site_id, source, 'undone', ?, ?, ?, built_json,
                created_by, created_at, ?, set_id
         FROM changes WHERE id = ?",
    )
    .bind(new_id())
    .bind(patch)
    .bind(inverse)
    .bind(around)
    .bind(now)
    .bind(&change.id)
    .execute(&mut *conn)
    .await?;
    let [patch, inverse, around] = json(&rest)?;
    // Without a revision its blocks go by their neighbours: their places
    // counted what is left out now.
    sqlx::query(
        "UPDATE changes SET patch_json = ?, inverse_json = ?, around_json = ?,
                base_revision = NULL, updated_at = ? WHERE id = ?",
    )
    .bind(patch)
    .bind(inverse)
    .bind(around)
    .bind(now)
    .bind(&change.id)
    .execute(&mut *conn)
    .await?;
    Ok(true)
}

/// Delete a row whose steps another one has now.
pub(crate) async fn forget_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM changes WHERE id = ?")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Suggest again what was taken back after somebody had kept it, for the draft
/// as it is now. [`DbError::Conflict`] when it does not fit that any more.
pub(crate) async fn again_in(conn: &mut SqliteConnection, change: Change) -> Result<(), DbError> {
    let built = built_in(conn, &change).await?;
    sqlx::query("UPDATE changes SET status = 'proposed', kept_seq = NULL WHERE id = ?")
        .bind(&change.id)
        .execute(&mut *conn)
        .await?;
    let patch = change.patch.clone();
    let open = Change {
        status: ChangeStatus::Proposed,
        kept_seq: None,
        ..change
    };
    match amend_in(conn, open, patch, &built).await {
        Err(DbError::Validation(_)) => Err(DbError::Conflict),
        other => other.map(|_| ()),
    }
}

/// Say something else in a suggestion that nobody has decided about. `patch` is
/// for the draft as it is now.
pub(crate) async fn amend_in(
    conn: &mut SqliteConnection,
    change: Change,
    patch: Patch,
    built: &[Node],
) -> Result<Change, DbError> {
    if change.status != ChangeStatus::Proposed {
        return Err(DbError::Conflict);
    }
    let mut doc = Doc::get_in_site(conn, &change.site_id, &change.target)
        .await?
        .ok_or(DbError::NotFound)?;
    let before = doc.node();
    let inverse = try_in(conn, &mut doc, &patch).await?;
    let now = now_ms();
    sqlx::query("UPDATE changes SET patch_json = ?, inverse_json = ?, updated_at = ? WHERE id = ?")
        .bind(serde_json::to_string(&patch)?)
        .bind(serde_json::to_string(&inverse)?)
        .bind(now)
        .bind(&change.id)
        .execute(&mut *conn)
        .await?;
    let change = Change {
        patch,
        inverse,
        updated_at: now,
        ..change
    };
    remember_in(conn, &change, &before, built).await?;
    Ok(change)
}

/// Apply a patch to `doc`, which is not stored, and return its inverse.
/// Refuses what could not be stored.
pub(crate) async fn try_in(
    conn: &mut SqliteConnection,
    doc: &mut Doc,
    patch: &Patch,
) -> Result<Patch, DbError> {
    check_patch(patch)?;
    crate::bindings::check_names_in(conn, doc, patch).await?;
    let inverse = doc.apply(patch)?;
    doc.check_in(conn).await?;
    crate::bindings::check_patch_in(conn, doc, patch).await?;
    Ok(inverse)
}

/// The rows of one change set, the first page first. The rows of one moment
/// keep the order in which they were written: an id says nothing about that.
pub(crate) async fn of_set_in(
    conn: &mut SqliteConnection,
    set: &str,
) -> Result<Vec<Change>, DbError> {
    let rows: Vec<ChangeRow> = sqlx::query_as(
        "SELECT id, target_kind, target_id, site_id, source, status, patch_json, inverse_json,
                created_by, created_at, updated_at, kept_seq
         FROM changes WHERE set_id = ? ORDER BY created_at, rowid",
    )
    .bind(set)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(to_change).collect()
}

async fn count_status(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
    status: &str,
) -> Result<i64, DbError> {
    let row = sqlx::query!(
        r#"SELECT COUNT(*) AS "n!: i64" FROM changes WHERE target_id = ? AND site_id = ? AND status = ?"#,
        target.id,
        site_id,
        status
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(row.n)
}

async fn count_all(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
) -> Result<i64, DbError> {
    let row = sqlx::query!(
        r#"SELECT COUNT(*) AS "n!: i64" FROM changes WHERE target_id = ? AND site_id = ?"#,
        target.id,
        site_id
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(row.n)
}

async fn prune_status(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
    status: &str,
    n: i64,
) -> Result<u64, DbError> {
    if n <= 0 {
        return Ok(0);
    }
    let res = if status == "kept" {
        sqlx::query!(
            r#"
            DELETE FROM changes WHERE id IN (
                SELECT id FROM changes
                WHERE target_id = ? AND site_id = ? AND status = 'kept'
                ORDER BY kept_seq ASC, id ASC
                LIMIT ?
            )
            "#,
            target.id,
            site_id,
            n
        )
        .execute(&mut *conn)
        .await?
    } else {
        sqlx::query!(
            r#"
            DELETE FROM changes WHERE id IN (
                SELECT id FROM changes
                WHERE target_id = ? AND site_id = ? AND status = ?
                ORDER BY created_at ASC, id ASC
                LIMIT ?
            )
            "#,
            target.id,
            site_id,
            status,
            n
        )
        .execute(&mut *conn)
        .await?
    };
    Ok(res.rows_affected())
}

/// Forget the oldest saves of an item that take too much room. Not of a page:
/// whoever may not design is allowed to bring back what was on it, and these
/// rows say what that was. Suggestions stay too, they can be undone at any time.
async fn thin_out_saves(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
) -> Result<(), DbError> {
    if target.kind != TargetKind::Item {
        return Ok(());
    }
    sqlx::query(
        "DELETE FROM changes WHERE id IN (
             SELECT id FROM (
                 SELECT id, row_number() OVER latest AS nr,
                        sum(octet_length(patch_json) + octet_length(inverse_json))
                            OVER latest AS bytes
                 FROM changes
                 WHERE target_id = ? AND site_id = ? AND status = 'kept' AND source = 'user'
                   AND set_id IS NULL AND beside_json IS NULL
                 WINDOW latest AS (ORDER BY kept_seq DESC, id DESC ROWS UNBOUNDED PRECEDING))
             WHERE nr > ? AND bytes > ?)",
    )
    .bind(&target.id)
    .bind(site_id)
    .bind(MIN_SAVES)
    .bind(MAX_SAVES_BYTES)
    .execute(conn)
    .await?;
    Ok(())
}

async fn cap(conn: &mut SqliteConnection, site_id: &str, target: &Target) -> Result<(), DbError> {
    thin_out_saves(conn, site_id, target).await?;
    let proposed = count_status(conn, site_id, target, "proposed").await?;
    if proposed >= MAX_PROPOSED_PER_PAGE {
        return Err(DbError::Validation(ValidationError::TooLong("changes")));
    }
    let total = count_all(conn, site_id, target).await?;
    let overflow = total - MAX_CHANGES_PER_PAGE + 1;
    if overflow > 0 {
        let dropped = prune_status(conn, site_id, target, "undone", overflow).await?;
        let still = overflow - dropped as i64;
        if still > 0 {
            prune_status(conn, site_id, target, "kept", still).await?;
        }
    }
    let total = count_all(conn, site_id, target).await?;
    if total >= MAX_CHANGES_PER_PAGE {
        return Err(DbError::Validation(ValidationError::TooLong("changes")));
    }
    Ok(())
}

async fn insert_change(
    conn: &mut SqliteConnection,
    new: NewChange<'_>,
    inverse: Patch,
) -> Result<Change, DbError> {
    let now = now_ms();
    let change = Change {
        id: new_id(),
        target: new.target.clone(),
        site_id: new.site_id.to_owned(),
        source: new.source,
        status: ChangeStatus::Proposed,
        patch: new.patch,
        inverse,
        created_by: new.created_by.map(str::to_owned),
        created_at: now,
        updated_at: now,
        kept_seq: None,
    };
    let target_kind = change.target.kind.as_str();
    let source = change.source.as_str();
    let status = change.status.as_str();
    let patch_json = serde_json::to_string(&change.patch)?;
    let inverse_json = serde_json::to_string(&change.inverse)?;
    let created_by = change.created_by.as_deref();
    sqlx::query!(
        r#"
        INSERT INTO changes (
            id, target_kind, target_id, site_id, source, status, patch_json, inverse_json,
            created_by, created_at, updated_at
        )
        VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
        "#,
        change.id,
        target_kind,
        change.target.id,
        change.site_id,
        source,
        status,
        patch_json,
        inverse_json,
        created_by,
        change.created_at,
        change.updated_at
    )
    .execute(&mut *conn)
    .await?;
    Ok(change)
}

pub async fn get_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
    id: &str,
) -> Result<Option<Change>, DbError> {
    let row = sqlx::query_as!(
        ChangeRow,
        r#"
        SELECT id AS "id!", target_kind AS "target_kind!", target_id AS "target_id!", site_id AS "site_id!",
               source AS "source!", status AS "status!",
               patch_json AS "patch_json!", inverse_json AS "inverse_json!",
               created_by, created_at AS "created_at!", updated_at AS "updated_at!",
               kept_seq
        FROM changes
        WHERE id = ? AND target_id = ? AND site_id = ?
        "#,
        id,
        target.id,
        site_id
    )
    .fetch_optional(&mut *conn)
    .await?;
    row.map(to_change).transpose()
}

pub async fn get(
    pool: &SqlitePool,
    site_id: &str,
    target: &Target,
    id: &str,
) -> Result<Option<Change>, DbError> {
    let mut conn = pool.acquire().await?;
    get_in(&mut conn, site_id, target, id).await
}

/// Newest first. `after` is the last seen change id of this page or item.
pub async fn list(
    pool: &SqlitePool,
    site_id: &str,
    target: &Target,
    after: Option<&str>,
    limit: i64,
) -> Result<Vec<ChangeSummary>, DbError> {
    let limit = clamp_limit(limit).min(LIST_MAX);
    let rows = sqlx::query_as!(
        ChangeSummaryRow,
        r#"
        SELECT id AS "id!", target_kind AS "target_kind!", target_id AS "target_id!", site_id AS "site_id!",
               source AS "source!", status AS "status!",
               created_by, created_at AS "created_at!", updated_at AS "updated_at!"
        FROM changes
        WHERE target_id = ? AND site_id = ?
          AND (
            ? IS NULL OR (created_at, id) < (
                SELECT created_at, id FROM changes
                WHERE id = ? AND target_id = ? AND site_id = ?
            )
          )
        ORDER BY created_at DESC, id DESC
        LIMIT ?
        "#,
        target.id,
        site_id,
        after,
        after,
        target.id,
        site_id,
        limit
    )
    .fetch_all(pool)
    .await?;
    rows.into_iter().map(to_summary).collect()
}

/// `proposed → kept` (apply patch), `proposed → undone`, `kept → undone` (apply
/// inverse), without what [`keep`] and [`undo`] check.
#[cfg(test)]
pub async fn transition(
    pool: &SqlitePool,
    site_id: &str,
    target: &Target,
    id: &str,
    to: ChangeStatus,
    actor: Option<&str>,
    ip: Option<&str>,
) -> Result<Change, DbError> {
    let mut tx = crate::begin_immediate(pool).await?;
    let change = get_in(&mut tx, site_id, target, id)
        .await?
        .ok_or(DbError::NotFound)?;
    let by = Author {
        user: actor,
        ..Author::default()
    };
    let right = (Right::Allowed(Because::Setup), &[][..]);
    let out = decide_in(&mut tx, change, to, &by, ip, right).await?;
    tx.commit().await?;
    Ok(out)
}

/// Mark kept changes undone without applying their inverses: a restored version
/// took their place. Suggestions stay open, and are compared with the draft
/// when somebody keeps them.
pub(crate) async fn supersede_kept(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE changes SET status = 'undone', updated_at = ?
         WHERE target_id = ? AND site_id = ? AND status = 'kept'",
    )
    .bind(now_ms())
    .bind(&target.id)
    .bind(site_id)
    .execute(&mut *conn)
    .await?;
    Ok(())
}

async fn next_kept_seq(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
) -> Result<i64, DbError> {
    let row = sqlx::query!(
        r#"SELECT COALESCE(MAX(kept_seq), 0) AS "n!: i64" FROM changes WHERE target_id = ? AND site_id = ?"#,
        target.id,
        site_id
    )
    .fetch_one(&mut *conn)
    .await?;
    Ok(row.n + 1)
}

async fn later_kept_exists(
    conn: &mut SqliteConnection,
    site_id: &str,
    target: &Target,
    kept_seq: i64,
) -> Result<bool, DbError> {
    let row = sqlx::query!(
        r#"
        SELECT id AS "id!" FROM changes
        WHERE target_id = ? AND site_id = ? AND status = 'kept'
          AND kept_seq > ?
        LIMIT 1
        "#,
        target.id,
        site_id,
        kept_seq
    )
    .fetch_optional(&mut *conn)
    .await?;
    Ok(row.is_some())
}

async fn transition_in(
    conn: &mut SqliteConnection,
    change: Change,
    to: ChangeStatus,
    by: &Author<'_>,
    (right, built): (Right<'_>, &[Node]),
) -> Result<Change, DbError> {
    let (site_id, target, id) = (&*change.site_id, &change.target, &*change.id);
    let beside = beside_in(conn, id).await?;
    if let Some(all) = beside.as_ref().filter(|all| all.get("then").is_some()) {
        return swap_in(conn, change, to, all, by).await;
    }
    if !change.status.can_transition(to) {
        return Err(DbError::Conflict);
    }
    if to == ChangeStatus::Undone && change.status == ChangeStatus::Kept {
        let seq = change.kept_seq.ok_or(DbError::Conflict)?;
        if later_kept_exists(conn, site_id, target, seq).await? {
            return Err(DbError::Conflict);
        }
    }
    let mut inverse = change.inverse.clone();
    if matches!(
        (change.status, to),
        (ChangeStatus::Proposed, ChangeStatus::Kept) | (ChangeStatus::Kept, ChangeStatus::Undone)
    ) {
        let mut doc = Doc::get_in_site(conn, site_id, target)
            .await?
            .ok_or(DbError::NotFound)?;
        if to == ChangeStatus::Kept {
            // The site may have dropped a style since it was suggested.
            if change.source == ChangeSource::Ai {
                crate::bindings::check_names_in(conn, &doc, &change.patch).await?;
            }
            inverse = doc.apply(&change.patch)?;
        } else {
            doc.apply_inverse(&inverse)?;
            if let Some(beside) = beside {
                doc.set_beside(beside);
            }
        }
        let suggested = to == ChangeStatus::Kept && change.source == ChangeSource::Ai;
        if suggested {
            versions::before_suggestion_in(conn, site_id, target, by.user).await?;
        }
        let by = Author {
            change: Some(id),
            suggestion: suggested.then_some(id),
            also: match suggested {
                false => change
                    .created_by
                    .as_deref()
                    .filter(|_| to == ChangeStatus::Kept),
                true => None,
            },
            back: (to == ChangeStatus::Undone).then_some(&[]),
            ..*by
        };
        let given = Given {
            built,
            patch: &change.patch,
        };
        doc.update_in(conn, &by, right.given(given)).await?;
        // Keeping someone's proposal makes both of them its authors.
        if let (ChangeStatus::Kept, Some(author)) = (to, &change.created_by) {
            crate::approvals::note_editor(conn, target, author).await?;
        }
    }
    settled_in(conn, change, to, inverse).await
}

/// What a change replaced beside the blocks, and in `then` what it put there.
async fn beside_in(conn: &mut SqliteConnection, id: &str) -> Result<Option<Value>, DbError> {
    let stored: Option<String> = sqlx::query_scalar("SELECT beside_json FROM changes WHERE id = ?")
        .bind(id)
        .fetch_one(conn)
        .await?;
    Ok(stored.as_deref().map(serde_json::from_str).transpose()?)
}

/// Take back a change that replaced a whole page, or do it again. Later edits
/// are no reason to refuse, unless they are about the same places: whatever
/// was written since stays.
async fn swap_in(
    conn: &mut SqliteConnection,
    change: Change,
    to: ChangeStatus,
    was: &Value,
    by: &Author<'_>,
) -> Result<Change, DbError> {
    let then = &was["then"];
    let (patch, back, from, into) = match (change.status, to) {
        (ChangeStatus::Kept, ChangeStatus::Undone) => (&change.inverse, &change.patch, then, was),
        (ChangeStatus::Undone, ChangeStatus::Kept) => (&change.patch, &change.inverse, was, then),
        _ => return Err(DbError::Conflict),
    };
    let mut doc = Doc::get_in_site(conn, &change.site_id, &change.target)
        .await?
        .ok_or(DbError::NotFound)?;
    if !apply_around(&mut doc, patch, back) {
        return Err(DbError::Conflict);
    }
    doc.swap_beside(from, into);
    let by = Author {
        change: Some(&change.id),
        back: Some(&[]),
        ..*by
    };
    let right = Right::Allowed(Because::WasHere);
    doc.update_in(conn, &by, right).await?;
    let inverse = change.inverse.clone();
    settled_in(conn, change, to, inverse).await
}

/// Apply `patch`, which `back` undoes, to a draft that others may have written
/// in since. False when they have at the same places and it is not back already.
fn apply_around(doc: &mut Doc, patch: &Patch, back: &Patch) -> bool {
    let now = doc.node();
    doc.apply_inverse(patch).is_ok() && {
        let mut again = doc.clone();
        again.apply_inverse(back).is_ok() && {
            let (again, undone) = (again.node(), doc.node());
            again == now || {
                let (mut then, mut left) = (HashMap::new(), HashMap::new());
                places(&again, &mut then);
                places(&undone, &mut left);
                // A place that is back already is in nobody's way.
                let mut here = HashMap::new();
                places(&now, &mut here);
                here.iter()
                    .all(|(id, now)| then.get(id) == Some(now) || left.get(id) == Some(now))
            }
        }
    }
}

/// Every block by its id: what it is itself, and which blocks stand in it.
fn places<'a>(node: &'a Node, out: &mut HashMap<&'a str, (Value, Vec<&'a str>)>) {
    let own = json!([
        node.kind,
        node.props,
        node.style,
        node.content,
        node.binding
    ]);
    let inside = node.children.iter().map(|child| child.id.as_str());
    out.insert(&node.id, (own, inside.collect()));
    node.children.iter().for_each(|child| places(child, out));
}

/// Take back a suggestion that was kept. Like [`swap_in`], what was written
/// since stays, and only the same places are a reason to refuse.
pub(crate) async fn undo_kept_in(
    conn: &mut SqliteConnection,
    change: Change,
    (actor, ip): (Option<&str>, Option<&str>),
) -> Result<Saved, SaveError> {
    let (site_id, target) = (change.site_id.clone(), change.target.clone());
    let mut doc = Doc::get_in_site(conn, &site_id, &target)
        .await?
        .ok_or(DbError::NotFound)?;
    if !apply_around(&mut doc, &change.inverse, &change.patch) {
        let head = revisions::head_in(conn, &target).await?;
        return Err(SaveError::Clash(Clash {
            by: head.name,
            by_user: head.user,
            ..Clash::default()
        }));
    }
    let by = Author {
        user: actor,
        change: Some(&change.id),
        back: Some(&[]),
        ..Author::default()
    };
    let right = Right::Allowed(Because::WasHere);
    doc.update_in(conn, &by, right).await?;
    let detail = origin_in(conn, &change, Some(TAKEN_BACK)).await?;
    let inverse = change.inverse.clone();
    audit::record(
        &mut *conn,
        "change_undo",
        actor,
        Some(&target.id),
        ip,
        detail.as_deref(),
    )
    .await?;
    let change = settled_in(conn, change, ChangeStatus::Undone, inverse).await?;
    Ok(Saved {
        change: Some(change),
        revision: revisions::current_in(conn, &target).await?,
        behind: false,
        repeated: false,
    })
}

async fn settled_in(
    conn: &mut SqliteConnection,
    change: Change,
    to: ChangeStatus,
    inverse: Patch,
) -> Result<Change, DbError> {
    let (site_id, target, id) = (&*change.site_id, &change.target, &*change.id);
    let now = now_ms();
    let status = to.as_str();
    let patch_json = serde_json::to_string(&change.patch)?;
    let inverse_json = serde_json::to_string(&inverse)?;
    let kept_seq = if to == ChangeStatus::Kept {
        Some(next_kept_seq(conn, site_id, target).await?)
    } else {
        change.kept_seq
    };
    sqlx::query!(
        r#"UPDATE changes SET status = ?, patch_json = ?, inverse_json = ?, updated_at = ?, kept_seq = ? WHERE id = ? AND target_id = ? AND site_id = ?"#,
        status,
        patch_json,
        inverse_json,
        now,
        kept_seq,
        id,
        target.id,
        site_id
    )
    .execute(&mut *conn)
    .await?;
    Ok(Change {
        status: to,
        inverse,
        updated_at: now,
        kept_seq,
        ..change
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::{self, sample_tree};
    use crate::sites;
    use crate::test_pool;
    use gesso_core::changes::Op;
    use gesso_core::content::{new_id, Node, Page, Site};
    use serde_json::{json, Map};
    use std::collections::BTreeMap;

    async fn seed(pool: &SqlitePool) -> (String, Page) {
        let site = sites::create(
            pool,
            Site {
                id: new_id(),
                name: "Acme".into(),
                domain: "acme.test".into(),
                settings: Map::new(),
                created_at: 0,
            },
        )
        .await
        .unwrap();
        let page = pages::create(
            pool,
            Page {
                id: new_id(),
                site_id: site.id.clone(),
                slug: "home".into(),
                title: "Home".into(),
                tree: sample_tree(),
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        (site.id, page)
    }

    fn set_text(id: &str, text: &str) -> Patch {
        vec![Op::Set {
            id: id.into(),
            prop: "text".into(),
            value: json!(text),
        }]
    }

    #[tokio::test]
    async fn insert_under_editor_page_root_is_kept() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let mut props = BTreeMap::new();
        props.insert("text".into(), json!("Paragraph"));
        let node = gesso_core::changes::Node {
            id: new_id(),
            kind: "text".into(),
            props,
            style: BTreeMap::new(),
            content: None,
            binding: None,
            children: vec![],
        };
        let original = page.tree.clone();
        let change = record(
            &pool,
            Asked::Here,
            NewChange {
                site_id: &site_id,
                target: &Target::page(&page.id),
                source: ChangeSource::User,
                patch: vec![Op::Insert {
                    parent: page.id.clone(),
                    index: 1,
                    node,
                }],
                created_by: None,
                ip: None,
                keep: true,
                built: &[],
                right: Right::Design,
            },
        )
        .await
        .unwrap();
        let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(after.tree.kind, "page");
        assert_eq!(after.tree.id, page.id);
        assert_eq!(after.tree.children.len(), 2);
        assert_eq!(after.tree.children[1].kind, "text");
        assert_eq!(after.tree.children[1].text.as_deref(), Some("Paragraph"));
        undo(&pool, &site_id, &Target::page(&page.id), &change.id).await;
        let undone = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(undone.tree, original);
    }

    #[tokio::test]
    async fn record_keep_undo_round_trip() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let original = page.tree.children[0].text.clone();

        let change = record(
            &pool,
            Asked::Here,
            NewChange {
                site_id: &site_id,
                target: &Target::page(&page.id),
                source: ChangeSource::User,
                patch: set_text(&heading, "Hi"),
                created_by: None,
                ip: None,
                keep: false,
                built: &[],
                right: Right::Design,
            },
        )
        .await
        .unwrap();
        assert_eq!(change.status, ChangeStatus::Proposed);
        let still = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(still.tree.children[0].text, original);

        let kept = transition(
            &pool,
            &site_id,
            &Target::page(&page.id),
            &change.id,
            ChangeStatus::Kept,
            None,
            None,
        )
        .await
        .unwrap();
        assert_eq!(kept.status, ChangeStatus::Kept);
        let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(after.tree.children[0].text.as_deref(), Some("Hi"));

        transition(
            &pool,
            &site_id,
            &Target::page(&page.id),
            &change.id,
            ChangeStatus::Undone,
            None,
            None,
        )
        .await
        .unwrap();
        let undone = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(undone.tree.children[0].text, original);

        let err = transition(
            &pool,
            &site_id,
            &Target::page(&page.id),
            &change.id,
            ChangeStatus::Kept,
            None,
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DbError::Conflict));
    }

    fn leaf(kind: &str, text: &str) -> Node {
        Node {
            id: new_id(),
            kind: kind.into(),
            style: Map::new(),
            text: Some(text.into()),
            binding: None,
            children: vec![],
        }
    }

    /// Appends a section of 35 x 2 KB children (~70 KB, over the patch weight).
    async fn seed_big_section(pool: &SqlitePool) -> (String, Page, String) {
        let (site_id, mut page) = seed(pool).await;
        let mut section = leaf("section", "");
        section.text = None;
        section.children = (0..35).map(|_| leaf("text", &"x".repeat(2048))).collect();
        let id = section.id.clone();
        page.tree.children.push(section);
        let page = pages::update(pool, &page).await.unwrap();
        (site_id, page, id)
    }

    async fn undo(pool: &SqlitePool, site_id: &str, target: &Target, id: &str) {
        transition(pool, site_id, target, id, ChangeStatus::Undone, None, None)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn delete_section_over_patch_weight_keep_and_undo() {
        let pool = test_pool().await;
        let (site_id, page, section) = seed_big_section(&pool).await;
        let change = record(
            &pool,
            Asked::Here,
            NewChange {
                site_id: &site_id,
                target: &Target::page(&page.id),
                source: ChangeSource::User,
                patch: vec![Op::Remove { id: section }],
                created_by: None,
                ip: None,
                keep: true,
                built: &[],
                right: Right::Design,
            },
        )
        .await
        .unwrap();
        assert_eq!(change.status, ChangeStatus::Kept);
        let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(after.tree.children.len(), 1);
        undo(&pool, &site_id, &Target::page(&page.id), &change.id).await;
        let restored = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(restored.tree, page.tree);
    }

    #[tokio::test]
    async fn ai_proposal_deleting_big_section_keep_and_undo() {
        let pool = test_pool().await;
        let (site_id, page, section) = seed_big_section(&pool).await;
        let change = record(
            &pool,
            Asked::Here,
            NewChange {
                site_id: &site_id,
                target: &Target::page(&page.id),
                source: ChangeSource::Ai,
                patch: vec![Op::Remove { id: section }],
                created_by: None,
                ip: None,
                keep: false,
                built: &[],
                right: Right::Design,
            },
        )
        .await
        .unwrap();
        assert_eq!(change.status, ChangeStatus::Proposed);
        keep(&pool, &site_id, &Target::page(&page.id), &change.id).await;
        let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(after.tree.children.len(), 1);
        undo(&pool, &site_id, &Target::page(&page.id), &change.id).await;
        let restored = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(restored.tree, page.tree);
    }

    #[tokio::test]
    async fn long_text_node_replace_and_delete_undo() {
        let pool = test_pool().await;
        let (site_id, mut page) = seed(&pool).await;
        // Over the 32 KB patch string cap, still a valid page.
        page.tree.children[0].text = Some("x".repeat(40 * 1024));
        let page = pages::update(&pool, &page).await.unwrap();
        let heading = page.tree.children[0].id.clone();
        for patch in [
            set_text(&heading, "short"),
            vec![Op::Remove {
                id: heading.clone(),
            }],
        ] {
            let change = record(
                &pool,
                Asked::Here,
                NewChange {
                    site_id: &site_id,
                    target: &Target::page(&page.id),
                    source: ChangeSource::User,
                    patch,
                    created_by: None,
                    ip: None,
                    keep: true,
                    built: &[],
                    right: Right::Design,
                },
            )
            .await
            .unwrap();
            let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
            assert_ne!(after.tree, page.tree);
            undo(&pool, &site_id, &Target::page(&page.id), &change.id).await;
            let restored = pages::get(&pool, &page.id).await.unwrap().unwrap();
            assert_eq!(restored.tree, page.tree);
        }
    }

    #[tokio::test]
    async fn kept_change_whose_undo_fails_structure_checks_is_refused() {
        let pool = test_pool().await;
        let (site_id, mut page) = seed(&pool).await;
        // The page accepts any kind, but patches only insert token kinds, so
        // the inverse of deleting this section could never be applied.
        let mut section = leaf("section", "");
        section.text = None;
        section.children = vec![leaf("two words", "hi")];
        let id = section.id.clone();
        page.tree.children.push(section);
        let page = pages::update(&pool, &page).await.unwrap();
        let err = record(
            &pool,
            Asked::Here,
            NewChange {
                site_id: &site_id,
                target: &Target::page(&page.id),
                source: ChangeSource::User,
                patch: vec![Op::Remove { id }],
                created_by: None,
                ip: None,
                keep: true,
                built: &[],
                right: Right::Design,
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DbError::Validation(_)));
        let still = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(still.tree, page.tree);
    }

    #[tokio::test]
    async fn proposed_undo_does_not_touch_the_page() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let change = record(
            &pool,
            Asked::Here,
            NewChange {
                site_id: &site_id,
                target: &Target::page(&page.id),
                source: ChangeSource::Ai,
                patch: set_text(&heading, "Nope"),
                created_by: None,
                ip: None,
                keep: false,
                built: &[],
                right: Right::Design,
            },
        )
        .await
        .unwrap();
        transition(
            &pool,
            &site_id,
            &Target::page(&page.id),
            &change.id,
            ChangeStatus::Undone,
            None,
            None,
        )
        .await
        .unwrap();
        let still = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(still.tree, page.tree);
    }

    #[tokio::test]
    async fn list_is_newest_first_with_keyset() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let mut ids = Vec::new();
        for text in ["a", "b", "c"] {
            let c = record(
                &pool,
                Asked::Here,
                NewChange {
                    site_id: &site_id,
                    target: &Target::page(&page.id),
                    source: ChangeSource::User,
                    patch: set_text(&heading, text),
                    created_by: None,
                    ip: None,
                    keep: false,
                    built: &[],
                    right: Right::Design,
                },
            )
            .await
            .unwrap();
            ids.push(c.id);
        }
        let first = list(&pool, &site_id, &Target::page(&page.id), None, 2)
            .await
            .unwrap();
        assert_eq!(first.len(), 2);
        let rest = list(
            &pool,
            &site_id,
            &Target::page(&page.id),
            Some(&first[1].id),
            2,
        )
        .await
        .unwrap();
        assert_eq!(rest.len(), 1);
        let got: Vec<&str> = first
            .iter()
            .chain(rest.iter())
            .map(|c| c.id.as_str())
            .collect();
        let mut expected: Vec<&str> = ids.iter().map(String::as_str).collect();
        expected.sort_unstable();
        let mut sorted = got.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, expected);
        assert_ne!(got[0], got[1]);
        assert_ne!(got[1], got[2]);
        let ordered = first
            .iter()
            .chain(rest.iter())
            .map(|c| (c.created_at, c.id.as_str()))
            .collect::<Vec<_>>();
        assert!(ordered.windows(2).all(|w| w[0] >= w[1]));
    }

    #[tokio::test]
    async fn record_rejects_a_patch_that_does_not_apply() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let err = record(
            &pool,
            Asked::Here,
            NewChange {
                site_id: &site_id,
                target: &Target::page(&page.id),
                source: ChangeSource::User,
                patch: set_text("missing", "x"),
                created_by: None,
                ip: None,
                keep: false,
                built: &[],
                right: Right::Design,
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DbError::Validation(_)));
    }

    #[tokio::test]
    async fn cross_page_get_is_none() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let change = record(
            &pool,
            Asked::Here,
            NewChange {
                site_id: &site_id,
                target: &Target::page(&page.id),
                source: ChangeSource::User,
                patch: set_text(&heading, "Hi"),
                created_by: None,
                ip: None,
                keep: false,
                built: &[],
                right: Right::Design,
            },
        )
        .await
        .unwrap();
        let other = pages::create(
            &pool,
            Page {
                id: new_id(),
                site_id: site_id.clone(),
                slug: "other".into(),
                title: "Other".into(),
                tree: sample_tree(),
                seo: Map::new(),
                updated_at: 0,
            },
        )
        .await
        .unwrap();
        assert!(get(&pool, &site_id, &Target::page(&other.id), &change.id)
            .await
            .unwrap()
            .is_none());
    }

    #[tokio::test]
    async fn concurrent_keep_one_wins() {
        let path = std::env::temp_dir().join(format!("gesso-chg-{}.db", new_id()));
        let url = format!("sqlite://{}", path.display());
        let pool = crate::connect(&url).await.unwrap();
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let change = record(
            &pool,
            Asked::Here,
            NewChange {
                site_id: &site_id,
                target: &Target::page(&page.id),
                source: ChangeSource::User,
                patch: set_text(&heading, "Hi"),
                created_by: None,
                ip: None,
                keep: false,
                built: &[],
                right: Right::Design,
            },
        )
        .await
        .unwrap();
        let target = Target::page(&page.id);
        let a = transition(
            &pool,
            &site_id,
            &target,
            &change.id,
            ChangeStatus::Kept,
            None,
            None,
        );
        let b = transition(
            &pool,
            &site_id,
            &target,
            &change.id,
            ChangeStatus::Kept,
            None,
            None,
        );
        let (ra, rb) = tokio::join!(a, b);
        let wins = [&ra, &rb].iter().filter(|r| r.is_ok()).count();
        let conflicts = [&ra, &rb]
            .iter()
            .filter(|r| matches!(r, Err(DbError::Conflict)))
            .count();
        assert_eq!(wins, 1);
        assert_eq!(conflicts, 1);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    async fn rec(pool: &SqlitePool, site_id: &str, target: &Target, patch: Patch) -> Change {
        record(
            pool,
            Asked::Here,
            NewChange {
                site_id,
                target,
                source: ChangeSource::User,
                patch,
                created_by: None,
                ip: Some("10.0.0.1"),
                keep: false,
                built: &[],
                right: Right::Design,
            },
        )
        .await
        .unwrap()
    }

    async fn keep(pool: &SqlitePool, site_id: &str, target: &Target, id: &str) -> Change {
        transition(
            pool,
            site_id,
            target,
            id,
            ChangeStatus::Kept,
            Some("01MAFBXSM8Z8RPHQB0YX3WWY50"),
            Some("10.0.0.1"),
        )
        .await
        .unwrap()
    }

    #[tokio::test]
    async fn out_of_order_undo_is_conflict_and_leaves_later_edit() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let a = rec(
            &pool,
            &site_id,
            &Target::page(&page.id),
            set_text(&heading, "A"),
        )
        .await;
        keep(&pool, &site_id, &Target::page(&page.id), &a.id).await;
        let b = rec(
            &pool,
            &site_id,
            &Target::page(&page.id),
            set_text(&heading, "B"),
        )
        .await;
        keep(&pool, &site_id, &Target::page(&page.id), &b.id).await;
        let err = transition(
            &pool,
            &site_id,
            &Target::page(&page.id),
            &a.id,
            ChangeStatus::Undone,
            None,
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DbError::Conflict));
        let still = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(still.tree.children[0].text.as_deref(), Some("B"));
    }

    #[tokio::test]
    async fn forty_same_ms_keeps_undo_in_reverse() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let mut ids = Vec::new();
        for i in 0..40 {
            let c = rec(
                &pool,
                &site_id,
                &Target::page(&page.id),
                set_text(&heading, &format!("t{i}")),
            )
            .await;
            keep(&pool, &site_id, &Target::page(&page.id), &c.id).await;
            ids.push(c.id);
        }
        sqlx::query("UPDATE changes SET created_at = 1 WHERE target_id = ?")
            .bind(&page.id)
            .execute(&pool)
            .await
            .unwrap();
        for id in ids.iter().rev() {
            transition(
                &pool,
                &site_id,
                &Target::page(&page.id),
                id,
                ChangeStatus::Undone,
                None,
                None,
            )
            .await
            .unwrap();
        }
        let back = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(back.tree.children[0].text, page.tree.children[0].text);
    }

    #[tokio::test]
    async fn undo_follows_keep_order_not_record_order() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let a = rec(
            &pool,
            &site_id,
            &Target::page(&page.id),
            set_text(&heading, "A"),
        )
        .await;
        let b = rec(
            &pool,
            &site_id,
            &Target::page(&page.id),
            set_text(&heading, "B"),
        )
        .await;
        keep(&pool, &site_id, &Target::page(&page.id), &b.id).await;
        keep(&pool, &site_id, &Target::page(&page.id), &a.id).await;
        let err = transition(
            &pool,
            &site_id,
            &Target::page(&page.id),
            &b.id,
            ChangeStatus::Undone,
            None,
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(err, DbError::Conflict));
        let still = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(still.tree.children[0].text.as_deref(), Some("A"));
    }

    #[tokio::test]
    async fn record_with_keep_applies_immediately() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let change = record(
            &pool,
            Asked::Here,
            NewChange {
                site_id: &site_id,
                target: &Target::page(&page.id),
                source: ChangeSource::User,
                patch: set_text(&heading, "Hi"),
                created_by: None,
                ip: None,
                keep: true,
                built: &[],
                right: Right::Design,
            },
        )
        .await
        .unwrap();
        assert_eq!(change.status, ChangeStatus::Kept);
        assert_eq!(change.kept_seq, Some(1));
        let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(after.tree.children[0].text.as_deref(), Some("Hi"));
    }

    #[tokio::test]
    async fn href_and_level_round_trip_on_keep() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let a = rec(
            &pool,
            &site_id,
            &Target::page(&page.id),
            vec![Op::Set {
                id: heading.clone(),
                prop: "level".into(),
                value: json!(2),
            }],
        )
        .await;
        keep(&pool, &site_id, &Target::page(&page.id), &a.id).await;
        let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
        let extras = gesso_core::changes::extras_from_seo(&after.seo);
        assert_eq!(extras[&heading]["level"], json!(2));

        let btn = new_id();
        let insert = rec(
            &pool,
            &site_id,
            &Target::page(&page.id),
            vec![Op::Insert {
                parent: after.tree.id.clone(),
                index: 1,
                node: gesso_core::changes::Node {
                    id: btn.clone(),
                    kind: "button".into(),
                    props: [
                        ("label".into(), json!("Go")),
                        ("href".into(), json!("https://example.com")),
                    ]
                    .into_iter()
                    .collect(),
                    style: Default::default(),
                    content: None,
                    binding: None,
                    children: vec![],
                },
            }],
        )
        .await;
        keep(&pool, &site_id, &Target::page(&page.id), &insert.id).await;
        let after = pages::get(&pool, &page.id).await.unwrap().unwrap();
        let extras = gesso_core::changes::extras_from_seo(&after.seo);
        assert_eq!(extras[&btn]["href"], json!("https://example.com"));
    }

    #[tokio::test]
    async fn proposed_cap_rejects_and_undone_rows_are_pruned() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        for i in 0..MAX_PROPOSED_PER_PAGE {
            rec(
                &pool,
                &site_id,
                &Target::page(&page.id),
                set_text(&heading, &format!("p{i}")),
            )
            .await;
        }
        let err = record(
            &pool,
            Asked::Here,
            NewChange {
                site_id: &site_id,
                target: &Target::page(&page.id),
                source: ChangeSource::User,
                patch: set_text(&heading, "overflow"),
                created_by: None,
                ip: None,
                keep: false,
                built: &[],
                right: Right::Design,
            },
        )
        .await
        .unwrap_err();
        assert!(matches!(
            err,
            DbError::Validation(ValidationError::TooLong("changes"))
        ));

        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        for i in 0..MAX_CHANGES_PER_PAGE {
            let c = rec(
                &pool,
                &site_id,
                &Target::page(&page.id),
                set_text(&heading, &format!("u{i}")),
            )
            .await;
            keep(&pool, &site_id, &Target::page(&page.id), &c.id).await;
            transition(
                &pool,
                &site_id,
                &Target::page(&page.id),
                &c.id,
                ChangeStatus::Undone,
                None,
                None,
            )
            .await
            .unwrap();
        }
        rec(
            &pool,
            &site_id,
            &Target::page(&page.id),
            set_text(&heading, "fits"),
        )
        .await;
        let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM changes WHERE target_id = ?")
            .bind(&page.id)
            .fetch_one(&pool)
            .await
            .unwrap();
        assert!(n <= MAX_CHANGES_PER_PAGE);
    }

    #[tokio::test]
    async fn prune_keeps_latest_kept_seq_not_oldest_created() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let a = rec(
            &pool,
            &site_id,
            &Target::page(&page.id),
            set_text(&heading, "A"),
        )
        .await;
        for i in 0..(MAX_CHANGES_PER_PAGE - 1) {
            let c = rec(
                &pool,
                &site_id,
                &Target::page(&page.id),
                set_text(&heading, &format!("k{i}")),
            )
            .await;
            keep(&pool, &site_id, &Target::page(&page.id), &c.id).await;
        }
        keep(&pool, &site_id, &Target::page(&page.id), &a.id).await;
        let extra = rec(
            &pool,
            &site_id,
            &Target::page(&page.id),
            set_text(&heading, "newest"),
        )
        .await;
        keep(&pool, &site_id, &Target::page(&page.id), &extra.id).await;
        assert!(get(&pool, &site_id, &Target::page(&page.id), &a.id)
            .await
            .unwrap()
            .is_some());
        transition(
            &pool,
            &site_id,
            &Target::page(&page.id),
            &extra.id,
            ChangeStatus::Undone,
            None,
            None,
        )
        .await
        .unwrap();
        let after_newest = pages::get(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(after_newest.tree.children[0].text.as_deref(), Some("A"));
        transition(
            &pool,
            &site_id,
            &Target::page(&page.id),
            &a.id,
            ChangeStatus::Undone,
            None,
            None,
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_proposal_and_its_decision_are_recorded_with_an_address_and_no_ids() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        let target = Target::page(&page.id);
        let made = rec(&pool, &site_id, &target, set_text(&heading, "Hi")).await;
        for to in [ChangeStatus::Kept, ChangeStatus::Undone] {
            let ip = Some("10.0.0.2");
            transition(&pool, &site_id, &target, &made.id, to, None, ip)
                .await
                .unwrap();
        }
        let log = crate::audit::recent(&pool, 10).await.unwrap();
        let rows: Vec<_> = log
            .iter()
            .map(|e| (e.event.as_str(), e.ip.as_deref(), e.detail.as_deref()))
            .collect();
        assert_eq!(
            rows,
            [
                ("change_undo", Some("10.0.0.2"), None),
                ("change_keep", Some("10.0.0.2"), Some("suggested change")),
                ("change_record", Some("10.0.0.1"), None),
            ]
        );
    }

    #[tokio::test]
    async fn the_saves_of_one_sitting_are_one_audit_row() {
        let pool = test_pool().await;
        let (_, page) = seed(&pool).await;
        let heading = page.tree.children[0].id.clone();
        for text in ["H", "He", "Hel"] {
            let new = edit(&page, set_text(&heading, text));
            save(&pool, Asked::Here, new, Base::default())
                .await
                .unwrap();
        }
        let log = crate::audit::recent(&pool, 10).await.unwrap();
        assert_eq!(log.len(), 1, "{log:?}");
        assert_eq!((log[0].event.as_str(), log[0].edits), ("change_keep", 3));
        assert_eq!(log[0].detail, None);
        assert_eq!(log[0].label.as_deref(), Some(page.title.as_str()));
    }

    fn base(revision: i64, client: &str) -> Base<'_> {
        Base {
            revision: Some(revision),
            client: Some(client),
            ..Base::default()
        }
    }

    fn edit<'a>(page: &'a Page, patch: Patch) -> NewChange<'a> {
        NewChange {
            site_id: &page.site_id,
            target: Box::leak(Box::new(Target::page(&page.id))),
            source: ChangeSource::User,
            patch,
            created_by: None,
            ip: None,
            keep: true,
            built: &[],
            right: Right::Design,
        }
    }

    async fn heading(pool: &SqlitePool, page: &Page) -> String {
        let page = pages::get(pool, &page.id).await.unwrap().unwrap();
        page.tree.children[0].text.clone().unwrap()
    }

    #[tokio::test]
    async fn a_resent_batch_is_applied_once() {
        let pool = test_pool().await;
        let (_, page) = seed(&pool).await;
        let node = |id: &str| gesso_core::changes::Node {
            id: id.into(),
            kind: "text".into(),
            props: BTreeMap::new(),
            style: BTreeMap::new(),
            content: None,
            binding: None,
            children: vec![],
        };
        let id = new_id();
        let insert = vec![Op::Insert {
            parent: page.tree.id.clone(),
            index: 0,
            node: node(&id),
        }];
        let b = Base {
            batch: Some("batch-1"),
            ..base(1, "tab-a")
        };
        let first = save(&pool, Asked::Here, edit(&page, insert.clone()), b)
            .await
            .unwrap();
        assert_eq!(
            (first.revision, first.repeated, first.behind),
            (2, false, false)
        );
        // Someone removes the block; a late resend must not bring it back.
        let gone = vec![Op::Remove { id: id.clone() }];
        save(&pool, Asked::Here, edit(&page, gone), base(2, "tab-b"))
            .await
            .unwrap();
        let again = save(&pool, Asked::Here, edit(&page, insert), b)
            .await
            .unwrap();
        assert_eq!(
            (again.revision, again.repeated, again.behind),
            (2, true, true)
        );
        assert_eq!(again.change.unwrap().id, first.change.unwrap().id);
        let now = pages::draft(&pool, &page.id).await.unwrap().unwrap();
        assert_eq!(now.revision, 3);
        assert_eq!(now.page.tree.children.len(), 1);
    }

    #[tokio::test]
    async fn edits_from_two_tabs_combine_or_clash() {
        let pool = test_pool().await;
        let (_, page) = seed(&pool).await;
        let h = page.tree.children[0].id.clone();
        let style = vec![Op::SetStyle {
            id: h.clone(),
            prop: "color".into(),
            value: json!("#ff0000"),
        }];
        save(
            &pool,
            Asked::Here,
            edit(&page, set_text(&h, "Theirs")),
            base(1, "a"),
        )
        .await
        .unwrap();
        // Same starting point, other field: both stay.
        let mine = save(&pool, Asked::Here, edit(&page, style), base(1, "b"))
            .await
            .unwrap();
        assert_eq!((mine.revision, mine.behind), (3, true));
        assert_eq!(heading(&pool, &page).await, "Theirs");
        // Same field: refused, nothing written.
        let err = save(
            &pool,
            Asked::Here,
            edit(&page, set_text(&h, "Mine")),
            base(1, "b"),
        )
        .await
        .unwrap_err();
        let SaveError::Clash(clash) = err else {
            panic!("{err:?}")
        };
        assert_eq!(clash.overlaps[0].node, h);
        assert_eq!(heading(&pool, &page).await, "Theirs");
        // The author saw that and insists.
        let force = Base {
            accept: Some(3),
            ..base(1, "b")
        };
        save(&pool, Asked::Here, edit(&page, set_text(&h, "Mine")), force)
            .await
            .unwrap();
        assert_eq!(heading(&pool, &page).await, "Mine");
        // A tab's own earlier saves never count against it.
        save(
            &pool,
            Asked::Here,
            edit(&page, set_text(&h, "Mine 2")),
            base(3, "b"),
        )
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_base_the_log_does_not_cover_is_a_clash() {
        let pool = test_pool().await;
        let (_, page) = seed(&pool).await;
        let h = page.tree.children[0].id.clone();
        for i in 0..3 {
            save(
                &pool,
                Asked::Here,
                edit(&page, set_text(&h, &format!("v{i}"))),
                Base::default(),
            )
            .await
            .unwrap();
        }
        sqlx::query("DELETE FROM edits WHERE revision = 2")
            .execute(&pool)
            .await
            .unwrap();
        // 99 is what an editor sends after the server went back to a backup.
        for from in [1, 99] {
            let err = save(
                &pool,
                Asked::Here,
                edit(&page, set_text(&h, "x")),
                base(from, "b"),
            )
            .await;
            assert!(matches!(err, Err(SaveError::Clash(c)) if c.overlaps.is_empty()));
        }
        let force = Base {
            accept: Some(4),
            ..base(1, "b")
        };
        save(&pool, Asked::Here, edit(&page, set_text(&h, "x")), force)
            .await
            .unwrap();
        assert_eq!(heading(&pool, &page).await, "x");
    }

    #[tokio::test]
    async fn revision_counts_every_kind_of_draft_write_and_the_log_is_bounded() {
        let pool = test_pool().await;
        let (_, page) = seed(&pool).await;
        let rev = |pool: SqlitePool, id: String| async move {
            pages::draft(&pool, &id).await.unwrap().unwrap().revision
        };
        let by = Author::default();
        pages::rename(&pool, &page.id, Some("New"), None, &by)
            .await
            .unwrap();
        assert_eq!(rev(pool.clone(), page.id.clone()).await, 2);
        // Same name again changes nothing.
        pages::rename(&pool, &page.id, Some("New"), None, &by)
            .await
            .unwrap();
        crate::published::publish_page(&pool, &page.id)
            .await
            .unwrap();
        assert_eq!(rev(pool.clone(), page.id.clone()).await, 2);
        for i in 0..520 {
            sqlx::query("UPDATE pages SET title = ? WHERE id = ?")
                .bind(format!("t{i}"))
                .bind(&page.id)
                .execute(&pool)
                .await
                .unwrap();
        }
        assert_eq!(rev(pool.clone(), page.id.clone()).await, 522);
        let kept: i64 = sqlx::query_scalar("SELECT count(*) FROM edits")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(kept, 500);
    }

    #[tokio::test]
    async fn whoever_saw_the_difference_can_keep_a_suggestion_all_the_same() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let h = page.tree.children[0].id.clone();
        let id = suggest(&pool, &page, set_text(&h, "Idea")).await;
        save(
            &pool,
            Asked::Here,
            edit(&page, set_text(&h, "Theirs")),
            base(1, "a"),
        )
        .await
        .unwrap();
        let key = Key {
            site_id: &site_id,
            target: &Target::page(&page.id),
            id: &id,
        };
        let keep = |base| super::keep(&pool, Asked::Here, key, base, None, None, Right::Design);
        for loaded in [1, 2] {
            let refused = keep(base(loaded, "b")).await;
            assert!(matches!(refused, Err(SaveError::Clash(_))));
        }
        // What was written after that has not been seen either.
        save(
            &pool,
            Asked::Here,
            edit(&page, set_text(&h, "Newer")),
            base(2, "a"),
        )
        .await
        .unwrap();
        let accept = |revision| Base {
            accept: Some(revision),
            batch: Some("k1"),
            ..base(1, "b")
        };
        assert!(matches!(keep(accept(2)).await, Err(SaveError::Clash(_))));
        assert_eq!(heading(&pool, &page).await, "Newer");
        let first = keep(accept(3)).await.unwrap();
        assert_eq!(heading(&pool, &page).await, "Idea");
        let again = keep(accept(3)).await.unwrap();
        assert_eq!(
            (first.revision, again.revision, again.repeated),
            (4, 4, true)
        );
    }

    async fn suggest(pool: &SqlitePool, page: &Page, patch: Patch) -> String {
        let new = NewChange {
            keep: false,
            source: ChangeSource::Ai,
            ..edit(page, patch)
        };
        record(pool, Asked::Here, new).await.unwrap().id
    }

    /// Keep it in a tab that has everything on screen that is stored now.
    async fn keep_now(pool: &SqlitePool, page: &Page, id: &str) -> Result<Saved, SaveError> {
        let key = Key {
            site_id: &page.site_id,
            target: &Target::page(&page.id),
            id,
        };
        let now = pages::draft(pool, &page.id).await.unwrap().unwrap();
        super::keep(
            pool,
            Asked::Here,
            key,
            base(now.revision, "reviewer"),
            None,
            None,
            Right::Design,
        )
        .await
    }

    #[tokio::test]
    async fn a_suggestion_never_overwrites_what_was_written_after_it() {
        let pool = test_pool().await;
        let (_, page) = seed(&pool).await;
        let h = page.tree.children[0].id.clone();
        let old = heading(&pool, &page).await;
        let id = suggest(&pool, &page, set_text(&h, "Suggested")).await;
        // Longer than the log of revisions reaches back.
        for i in 0..600 {
            let patch = match i {
                20 => set_text(&h, "Typed by a person"),
                _ => vec![Op::SetStyle {
                    id: h.clone(),
                    prop: "color".into(),
                    value: json!(format!("#0000{:02x}", i % 256)),
                }],
            };
            save(&pool, Asked::Here, edit(&page, patch), Base::default())
                .await
                .unwrap();
        }
        let Err(SaveError::Clash(clash)) = keep_now(&pool, &page, &id).await else {
            panic!("the text of a person was overwritten");
        };
        assert_eq!(heading(&pool, &page).await, "Typed by a person");
        assert_eq!(clash.overlaps.len(), 1);
        let difference = &clash.differences[0];
        assert_eq!(
            [&difference.old, &difference.suggested, &difference.current],
            [
                &Some(json!(old)),
                &Some(json!("Suggested")),
                &Some(json!("Typed by a person"))
            ]
        );
        // The same number of saves, and none of them on the text.
        let id = suggest(&pool, &page, set_text(&h, "Second")).await;
        for i in 0..600 {
            let patch = vec![Op::SetStyle {
                id: h.clone(),
                prop: "color".into(),
                value: json!(format!("#00{:02x}00", i % 256)),
            }];
            save(&pool, Asked::Here, edit(&page, patch), Base::default())
                .await
                .unwrap();
        }
        keep_now(&pool, &page, &id).await.unwrap();
        assert_eq!(heading(&pool, &page).await, "Second");
    }

    #[tokio::test]
    async fn a_suggestion_outlives_a_restore() {
        let pool = test_pool().await;
        let (site_id, page) = seed(&pool).await;
        let h = page.tree.children[0].id.clone();
        let target = Target::page(&page.id);
        let old = heading(&pool, &page).await;
        let version = crate::versions::save_named(
            &pool,
            Asked::Here,
            crate::versions::NewNamed {
                site_id: &site_id,
                target: &target,
                name: "Start",
                author_id: None,
                ip: None,
            },
        )
        .await
        .unwrap();
        let fits = suggest(&pool, &page, set_text(&h, "Suggested")).await;
        save(
            &pool,
            Asked::Here,
            edit(&page, set_text(&h, "Other")),
            Base::default(),
        )
        .await
        .unwrap();
        let not = suggest(&pool, &page, set_text(&h, "Made for the other")).await;
        let base = Base::default();
        crate::versions::restore(
            &pool,
            Asked::Here,
            &site_id,
            &target,
            &version.id,
            base,
            None,
            None,
        )
        .await
        .unwrap();
        assert_eq!(heading(&pool, &page).await, old);
        assert!(matches!(
            keep_now(&pool, &page, &not).await,
            Err(SaveError::Clash(_))
        ));
        keep_now(&pool, &page, &fits).await.unwrap();
        assert_eq!(heading(&pool, &page).await, "Suggested");
    }
}
