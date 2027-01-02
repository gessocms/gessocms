//! Changes: what an app or a model suggests in one go, over several pages.
//!
//! The edits of one page or item are one row of `changes`, whatever number of
//! times it was edited: see [`crate::changes`]. A draft that the change itself
//! made is written directly, as long as no person has touched it. Everything
//! else that waits for a person is a [`Part`].
//!
//! The state follows the parts: see the triggers in 0075. A change that nobody
//! decided about for [`OPEN_DAYS`] counts as expired from that moment on;
//! [`next_expired`] finds those that still have to be cleared away.

use crate::changes::{self, Change, NewChange, SaveError};
use crate::revisions::{self, Author, Base, Clash};
use crate::rights::{Because, Given, Right};
use crate::targets::Doc;
use crate::{now_ms, pending, versions, DbError};
use gesso_core::changes::{ChangeSource, ChangeStatus, Node, Op, Patch};
use gesso_core::content::{new_id, Target};
use serde::Serialize;
use serde_json::{json, Value};
use sqlx::{SqliteConnection, SqlitePool};
use std::collections::BTreeSet;

pub const OPEN_DAYS: i64 = 30;
/// Open changes that one app may have at a time.
pub const MAX_OPEN: i64 = 20;
/// Days that a decided change stays in the list.
const KEPT_DAYS: i64 = 180;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// Answers of people to one change.
const MAX_REPLIES: i64 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Open,
    Kept,
    PartlyKept,
    Discarded,
    Published,
    Expired,
}

impl State {
    fn of(stored: &str, expires_at: i64) -> Self {
        match stored {
            "open" if expires_at <= now_ms() => Self::Expired,
            "open" => Self::Open,
            "kept" => Self::Kept,
            "partly_kept" => Self::PartlyKept,
            "discarded" => Self::Discarded,
            "published" => Self::Published,
            _ => Self::Expired,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSet {
    pub id: String,
    #[serde(skip)]
    pub site_id: String,
    /// For whom the app works, and their name today.
    pub user_id: Option<String>,
    pub user_name: Option<String>,
    /// `None` for the AI of the editor, and for people.
    pub connection_id: Option<String>,
    /// Somebody typed it. `app` is what they were called.
    pub by_person: bool,
    pub app: String,
    pub note: String,
    pub state: State,
    pub created_at: i64,
    pub updated_at: i64,
    pub expires_at: i64,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: String,
    site_id: String,
    user_id: Option<String>,
    user_name: Option<String>,
    connection_id: Option<String>,
    by_person: bool,
    app: String,
    note: String,
    state: String,
    created_at: i64,
    updated_at: i64,
    expires_at: i64,
}

impl From<Row> for ChangeSet {
    fn from(row: Row) -> Self {
        Self {
            state: State::of(&row.state, row.expires_at),
            id: row.id,
            site_id: row.site_id,
            user_id: row.user_id,
            user_name: row.user_name,
            connection_id: row.connection_id,
            by_person: row.by_person,
            app: row.app,
            note: row.note,
            created_at: row.created_at,
            updated_at: row.updated_at,
            expires_at: row.expires_at,
        }
    }
}

macro_rules! select {
    () => {
        "SELECT s.id, s.site_id, s.user_id, coalesce(u.display_name, u.name) AS user_name,
        s.connection_id, s.by_person, s.app, s.note, s.state, s.created_at, s.updated_at, s.expires_at
    FROM change_sets s LEFT JOIN users u ON u.id = s.user_id "
    };
}

pub struct NewSet<'a> {
    pub site_id: &'a str,
    pub user_id: &'a str,
    pub connection_id: Option<&'a str>,
    pub by_person: bool,
    pub app: &'a str,
    pub note: &'a str,
}

/// Start a change. The caller puts something into it in the same transaction,
/// and has looked at [`open_count_in`].
pub async fn create_in(
    conn: &mut SqliteConnection,
    new: &NewSet<'_>,
) -> Result<ChangeSet, DbError> {
    let id = format!("ch_{}", new_id()[18..].to_ascii_lowercase());
    let now = now_ms();
    sqlx::query(
        "INSERT INTO change_sets
            (id, site_id, user_id, connection_id, by_person, app, note, created_at, updated_at,
             expires_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(new.site_id)
    .bind(new.user_id)
    .bind(new.connection_id)
    .bind(new.by_person)
    .bind(new.app)
    .bind(new.note)
    .bind(now)
    .bind(now)
    .bind(now + OPEN_DAYS * DAY_MS)
    .execute(&mut *conn)
    .await?;
    get_in(conn, new.site_id, &id)
        .await?
        .ok_or(DbError::NotFound)
}

pub async fn get_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    id: &str,
) -> Result<Option<ChangeSet>, DbError> {
    let row: Option<Row> = sqlx::query_as(concat!(select!(), "WHERE s.id = ? AND s.site_id = ?"))
        .bind(id)
        .bind(site_id)
        .fetch_optional(conn)
        .await?;
    Ok(row.map(Into::into))
}

/// Say something else about an open change. An empty note stays as it is.
pub async fn note_in(conn: &mut SqliteConnection, id: &str, note: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE change_sets SET note = ?1 WHERE id = ?2 AND ?1 != ''")
        .bind(note)
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

/// Changes of a site, the latest first. With `connection` only those of one
/// app, with `open` only those that wait for a person. `after` is the last one
/// seen.
pub async fn list_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    connection: Option<&str>,
    open: bool,
    after: Option<&str>,
    limit: i64,
) -> Result<Vec<ChangeSet>, DbError> {
    let rows: Vec<Row> = sqlx::query_as(concat!(
        select!(),
        "WHERE s.site_id = ?1
            AND (?2 IS NULL OR s.connection_id = ?2)
            AND (?3 = 0 OR (s.state = 'open' AND s.expires_at > ?4))
            AND (?5 IS NULL OR (s.created_at, s.id) <
                (SELECT a.created_at, a.id FROM change_sets a WHERE a.id = ?5))
         ORDER BY s.created_at DESC, s.id DESC LIMIT ?6"
    ))
    .bind(site_id)
    .bind(connection)
    .bind(open)
    .bind(now_ms())
    .bind(after)
    .bind(limit.clamp(1, 100))
    .fetch_all(conn)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

/// How many changes of this app wait for a person.
pub async fn open_count_in(conn: &mut SqliteConnection, connection: &str) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM change_sets
         WHERE connection_id = ? AND state = 'open' AND expires_at > ?",
    )
    .bind(connection)
    .bind(now_ms())
    .fetch_one(conn)
    .await?)
}

/// How many suggestions of this person wait.
pub async fn open_of_in(conn: &mut SqliteConnection, user: &str) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM change_sets
         WHERE user_id = ? AND by_person = 1 AND state = 'open' AND expires_at > ?",
    )
    .bind(user)
    .bind(now_ms())
    .fetch_one(conn)
    .await?)
}

/// How many changes with this name wait for a person on a site.
pub async fn waiting_of_in(
    conn: &mut SqliteConnection,
    site: &str,
    app: &str,
) -> Result<i64, DbError> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM change_sets
         WHERE site_id = ? AND app = ? AND connection_id IS NULL AND state = 'open'
           AND expires_at > ?",
    )
    .bind(site)
    .bind(app)
    .bind(now_ms())
    .fetch_one(conn)
    .await?)
}

/// How many blocks and fields these edits of a page or an entry are about. A
/// block that comes with others inside is one.
pub fn places(edit: &Change) -> usize {
    let mut new: BTreeSet<&str> = BTreeSet::new();
    let mut out: BTreeSet<(&str, &str)> = BTreeSet::new();
    for op in &edit.patch {
        let (id, prop) = match op {
            Op::Insert { node, parent, .. } => {
                let inside = new.contains(parent.as_str());
                new.insert(&node.id);
                if inside {
                    continue;
                }
                (&node.id, "")
            }
            // Fields of the whole page or entry are read one by one.
            Op::Set { id, prop, .. } | Op::Unset { id, prop } if *id == edit.target.id => {
                (id, prop.as_str())
            }
            Op::Set { id, .. }
            | Op::Unset { id, .. }
            | Op::SetStyle { id, .. }
            | Op::UnsetStyle { id, .. }
            | Op::SetContent { id, .. }
            | Op::SetBinding { id, .. }
            | Op::Remove { id }
            | Op::Move { id, .. } => (id, ""),
        };
        if !new.contains(id.as_str()) || matches!(op, Op::Insert { .. }) {
            out.insert((id, prop));
        }
    }
    out.len()
}

/// How many changes wait for a decision in this change: blocks, fields, files
/// and values of the site. A new page is one.
pub async fn size_in(conn: &mut SqliteConnection, set: &str) -> Result<i64, DbError> {
    let edits = edits_in(conn, set).await?;
    let edits = edits
        .iter()
        .filter(|edit| edit.status == ChangeStatus::Proposed);
    let parts = parts_in(conn, set).await?;
    let parts = parts
        .iter()
        .filter(|part| part.status == ChangeStatus::Proposed);
    let all = edits.map(places).sum::<usize>() + parts.count();
    Ok(i64::try_from(all).unwrap_or(i64::MAX))
}

/// Something of a change that is not an edit of blocks or fields.
#[derive(Debug, Clone)]
pub struct Part {
    pub id: String,
    pub set_id: String,
    /// See [`part`].
    pub kind: String,
    /// `page`, `item`, `media` or `site`, and its id.
    pub subject_kind: String,
    pub subject: String,
    /// Which value of it.
    pub name: String,
    pub before: Value,
    pub after: Value,
    /// Of a draft: what the app wrote last.
    pub revision: Option<i64>,
    pub status: ChangeStatus,
}

/// Kinds of [`Part`] that this module or the service of suggestions knows.
pub mod part {
    /// A page or an item that the change made.
    pub const DRAFT: &str = "draft";
    /// A value of a page beside its blocks: `title`, `slug`, `description` or
    /// `search_title`.
    pub const FIELD: &str = "field";
    /// Moving a page or an item to the trash.
    pub const TRASH: &str = "trash";
    /// The description of a picture in the media library.
    pub const ALT: &str = "alt";
    /// A file that comes with the change: see [`crate::change_files`].
    pub const FILE: &str = "file";
    /// The whole menu of the site.
    pub const MENU: &str = "menu";
    /// A value of the look, by its name.
    pub const DESIGN: &str = "design";
    /// An address that leads to a page or an item, by the address.
    pub const REDIRECT: &str = "redirect";
}

impl Part {
    /// The page or the item it is about.
    pub fn target(&self) -> Option<Target> {
        let kind = self.subject_kind.parse().ok()?;
        Some(Target {
            kind,
            id: self.subject.clone(),
        })
    }
}

#[derive(sqlx::FromRow)]
struct PartRow {
    id: String,
    set_id: String,
    kind: String,
    subject_kind: String,
    subject: String,
    name: String,
    before_json: String,
    after_json: String,
    revision: Option<i64>,
    status: String,
}

fn to_part(row: PartRow) -> Result<Part, DbError> {
    Ok(Part {
        id: row.id,
        set_id: row.set_id,
        kind: row.kind,
        subject_kind: row.subject_kind,
        subject: row.subject,
        name: row.name,
        before: serde_json::from_str(&row.before_json)?,
        after: serde_json::from_str(&row.after_json)?,
        revision: row.revision,
        status: match row.status.as_str() {
            "kept" => ChangeStatus::Kept,
            "undone" => ChangeStatus::Undone,
            _ => ChangeStatus::Proposed,
        },
    })
}

pub struct NewPart<'a> {
    pub kind: &'a str,
    /// What it is about: `page`, `item`, `media` or `site`, and its id.
    pub subject: (&'a str, &'a str),
    pub name: &'a str,
    pub before: &'a Value,
    pub after: &'a Value,
    pub revision: Option<i64>,
}

/// Put a part into an open change, or say something else in it. What it was
/// made for stays what it was the first time.
pub async fn put_part_in(
    conn: &mut SqliteConnection,
    set: &str,
    new: &NewPart<'_>,
) -> Result<(), DbError> {
    let now = now_ms();
    let done = sqlx::query(
        "INSERT INTO change_parts (id, set_id, kind, subject_kind, subject, name, before_json,
                                   after_json, revision, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)
         ON CONFLICT (set_id, kind, subject, name) DO UPDATE
         SET after_json = excluded.after_json, revision = excluded.revision,
             updated_at = excluded.updated_at
         WHERE status = 'proposed'",
    )
    .bind(new_id())
    .bind(set)
    .bind(new.kind)
    .bind(new.subject.0)
    .bind(new.subject.1)
    .bind(new.name)
    .bind(new.before.to_string())
    .bind(new.after.to_string())
    .bind(new.revision)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    // Somebody has decided about it already.
    if done.rows_affected() == 0 {
        return Err(DbError::Conflict);
    }
    touch_in(conn, set).await
}

/// Take a part back that nobody has decided about, as if it was never there.
pub async fn drop_part_in(conn: &mut SqliteConnection, id: &str) -> Result<(), DbError> {
    sqlx::query("DELETE FROM change_parts WHERE id = ? AND status = 'proposed'")
        .bind(id)
        .execute(conn)
        .await?;
    Ok(())
}

async fn touch_in(conn: &mut SqliteConnection, set: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE change_sets SET updated_at = ? WHERE id = ?")
        .bind(now_ms())
        .bind(set)
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn parts_in(conn: &mut SqliteConnection, set: &str) -> Result<Vec<Part>, DbError> {
    let rows: Vec<PartRow> = sqlx::query_as(
        "SELECT id, set_id, kind, subject_kind, subject, name, before_json, after_json, revision,
                status
         FROM change_parts WHERE set_id = ? ORDER BY created_at, rowid",
    )
    .bind(set)
    .fetch_all(conn)
    .await?;
    rows.into_iter().map(to_part).collect()
}

/// The edits of a change, one row for a page or item and each time that
/// somebody decided about it.
pub async fn edits_in(conn: &mut SqliteConnection, set: &str) -> Result<Vec<Change>, DbError> {
    changes::of_set_in(conn, set).await
}

/// Note what was decided about a part. The caller has done it.
pub async fn decided_in(
    conn: &mut SqliteConnection,
    part: &str,
    status: ChangeStatus,
) -> Result<(), DbError> {
    sqlx::query("UPDATE change_parts SET status = ?, updated_at = ? WHERE id = ?")
        .bind(status.as_str())
        .bind(now_ms())
        .bind(part)
        .execute(conn)
        .await?;
    Ok(())
}

/// A page or an item as a change has it.
#[derive(Debug, Clone)]
pub struct Desk {
    /// As it is stored.
    pub draft: Doc,
    /// With what the change says, for the next edits.
    pub doc: Doc,
    pub revision: i64,
    how: How,
}

#[derive(Debug, Clone)]
enum How {
    /// The change made this draft and no person has touched it: edits go
    /// straight into it.
    Own,
    /// Edits are a suggestion. What it says so far, for the draft as it is now.
    Suggested {
        /// More than one after somebody left something out and brought it back.
        before: Vec<Change>,
        patch: Patch,
        built: Vec<Node>,
    },
}

impl Desk {
    pub fn is_own(&self) -> bool {
        matches!(self.how, How::Own)
    }
}

/// The draft that `set` made, while nobody has decided about it.
async fn own_in(
    conn: &mut SqliteConnection,
    set: &str,
    target: &Target,
) -> Result<Option<(String, i64)>, DbError> {
    Ok(sqlx::query_as(
        "SELECT id, coalesce(revision, 0) FROM change_parts
         WHERE set_id = ? AND kind = 'draft' AND subject = ? AND status = 'proposed'",
    )
    .bind(set)
    .bind(&target.id)
    .fetch_optional(conn)
    .await?)
}

/// Whether a person has written to this draft since the app did, or has put it
/// online.
pub async fn touched_in(conn: &mut SqliteConnection, part: &Part) -> Result<bool, DbError> {
    let Some(target) = part.target() else {
        return Ok(true);
    };
    let Some(info) = crate::targets::info_in(conn, &target).await? else {
        return Ok(true);
    };
    let settled = info.revision != part.revision.unwrap_or_default() || info.published;
    // Whoever opened it and published it, or kept it elsewhere, has read it.
    Ok(settled || pending::unread_in(conn, &target).await?.is_none())
}

/// Take a page or an item up for editing. `None` when it is not there.
/// The clash says that somebody changed what this change suggested earlier.
pub async fn open_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    set: Option<&str>,
    target: &Target,
) -> Result<Option<Result<Desk, Clash>>, DbError> {
    let Some(draft) = Doc::get_in_site(conn, site_id, target).await? else {
        return Ok(None);
    };
    let revision = revisions::current_in(conn, target).await?;
    let mut how = How::Suggested {
        before: Vec::new(),
        patch: Patch::new(),
        built: Vec::new(),
    };
    let mut doc = draft.clone();
    if let Some(set) = set {
        if let Some((_, own)) = own_in(conn, set, target).await? {
            let unread = pending::unread_in(conn, target).await?.is_some();
            let live = crate::targets::info_in(conn, target).await?;
            if own == revision && unread && live.is_some_and(|info| !info.published) {
                how = How::Own;
            }
        }
        if let How::Suggested {
            before,
            patch,
            built,
        } = &mut how
        {
            let rows = edits_in(conn, set).await?;
            before.extend(rows.into_iter().filter(|change| {
                change.status == ChangeStatus::Proposed && change.target.id == target.id
            }));
            for (at, row) in before.iter().enumerate() {
                let (steps, sections, clash) = match at {
                    0 => changes::look_in(conn, row).await?,
                    _ => changes::look_beside_in(conn, row, &doc).await?,
                };
                if let Some(clash) = clash {
                    return Ok(Some(Err(clash)));
                }
                if !steps.is_empty() {
                    doc.apply(&steps)?;
                }
                patch.extend(steps);
                built.extend(sections);
            }
        }
    }
    Ok(Some(Ok(Desk {
        draft,
        doc,
        revision,
        how,
    })))
}

/// Who suggests, and what they may do with the design.
#[derive(Debug, Clone, Copy)]
pub struct Hand<'a> {
    pub user: &'a str,
    pub app: &'a str,
    pub ip: Option<&'a str>,
    pub right: Right<'a>,
}

/// Put `patch`, which was made for [`Desk::doc`], into the change. `built` are
/// the ready-made sections in it that the server built.
pub async fn store_in(
    conn: &mut SqliteConnection,
    set: &str,
    desk: Desk,
    patch: Patch,
    built: Vec<Node>,
    by: Hand<'_>,
) -> Result<Doc, DbError> {
    let target = desk.draft.target();
    match desk.how {
        How::Own => {
            let mut doc = desk.doc;
            changes::try_in(conn, &mut doc, &patch).await?;
            write_own_in(conn, set, &doc, (&patch, &built), by).await
        }
        How::Suggested {
            before,
            patch: mut whole,
            built: mut all,
        } => {
            append(&mut whole, patch);
            all.extend(built);
            if let Doc::Page(page) = &desk.draft {
                let mut after = desk.draft.clone();
                after.apply(&whole)?;
                let Doc::Page(after) = after else {
                    return Err(DbError::NotFound);
                };
                let given = Given {
                    built: &all,
                    patch: &whole,
                };
                by.right.given(given).check_in(conn, page, &after).await?;
                // Whoever suggests it can still say it right.
                crate::addons::check_in(conn, &after, Some(page)).await?;
            }
            let mut before = before.into_iter();
            match before.next() {
                Some(row) => {
                    // The first one says all of it now.
                    for row in before {
                        changes::forget_in(conn, &row.id).await?;
                    }
                    changes::amend_in(conn, row, whole, &all).await?;
                }
                None => {
                    let new = NewChange {
                        site_id: desk.draft.site_id(),
                        target: &target,
                        source: ChangeSource::Ai,
                        patch: whole,
                        built: &all,
                        created_by: Some(by.user),
                        ip: by.ip,
                        keep: false,
                        right: by.right,
                    };
                    let row = changes::record_in(conn, new).await?;
                    sqlx::query("UPDATE changes SET set_id = ? WHERE id = ?")
                        .bind(set)
                        .bind(&row.id)
                        .execute(&mut *conn)
                        .await?;
                }
            }
            touch_in(conn, set).await?;
            let mut doc = desk.doc;
            // For the answer: what the change says now.
            doc = match open_in(conn, desk.draft.site_id(), Some(set), &target).await? {
                Some(Ok(desk)) => desk.doc,
                _ => doc,
            };
            Ok(doc)
        }
    }
}

/// Write a draft that the change made itself, with everything `doc` says.
pub async fn write_own_in(
    conn: &mut SqliteConnection,
    set: &str,
    doc: &Doc,
    (patch, built): (&[Op], &[Node]),
    by: Hand<'_>,
) -> Result<Doc, DbError> {
    let target = doc.target();
    let author = Author {
        user: Some(by.user),
        agent: Some(by.app),
        suggestion: Some(set),
        ..Author::default()
    };
    let saved = doc
        .update_in(conn, &author, by.right.given(Given { built, patch }))
        .await?;
    own_written_in(conn, set, &target).await?;
    Ok(saved)
}

/// Note a draft that the change just made.
pub async fn made_in(
    conn: &mut SqliteConnection,
    set: &str,
    target: &Target,
    (user, app): (&str, &str),
) -> Result<(), DbError> {
    let revision = revisions::current_in(conn, target).await?;
    pending::made_for_in(conn, target, (user, app, set)).await?;
    pending::mark_unread_in(conn, target, app, set).await?;
    let new = NewPart {
        kind: part::DRAFT,
        subject: (target.kind.as_str(), &target.id),
        name: "",
        before: &Value::Null,
        after: &Value::Null,
        revision: Some(revision),
    };
    put_part_in(conn, set, &new).await
}

async fn own_written_in(
    conn: &mut SqliteConnection,
    set: &str,
    target: &Target,
) -> Result<(), DbError> {
    let revision = revisions::current_in(conn, target).await?;
    sqlx::query(
        "UPDATE change_parts SET revision = ?, updated_at = ?
         WHERE set_id = ? AND kind = 'draft' AND subject = ? AND status = 'proposed'",
    )
    .bind(revision)
    .bind(now_ms())
    .bind(set)
    .bind(&target.id)
    .execute(&mut *conn)
    .await?;
    touch_in(conn, set).await
}

/// Add steps to a patch. A value that is written again takes the place of what
/// was written before, so that improving a text ten times stays one step.
fn append(whole: &mut Patch, more: Patch) {
    for op in more {
        let slot = |op: &Op| match op {
            Op::Set { id, prop, .. } | Op::Unset { id, prop } => {
                Some((id.clone(), prop.clone(), false))
            }
            Op::SetStyle { id, prop, .. } | Op::UnsetStyle { id, prop } => {
                Some((id.clone(), prop.clone(), true))
            }
            _ => None,
        };
        if let Some(own) = slot(&op) {
            whole.retain(|before| slot(before).as_ref() != Some(&own));
        }
        whole.push(op);
    }
}

/// What to do with what somebody changed since a suggestion was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Overlaps {
    /// Write nothing and say what it is.
    Ask,
    /// Leave theirs as it is, and keep the rest.
    Leave,
    /// Put the suggestion in its place. The person saw the draft as of this
    /// revision.
    Replace(i64),
}

/// Keep the edits of one page or item. `Ok(Some(clash))` says what was left
/// out.
pub async fn keep_edits_in(
    conn: &mut SqliteConnection,
    change: Change,
    overlaps: Overlaps,
    (user, ip): (&str, Option<&str>),
    right: Right<'_>,
) -> Result<Option<Clash>, SaveError> {
    let base = Base {
        accept: match overlaps {
            Overlaps::Replace(revision) => Some(revision),
            _ => None,
        },
        ..Base::default()
    };
    let who = (Some(user), ip);
    if overlaps == Overlaps::Leave {
        let (_, clash) = changes::keep_rest_in(conn, change, who, right).await?;
        return Ok(clash);
    }
    changes::settle_in(conn, change, ChangeStatus::Kept, &base, who, right).await?;
    Ok(None)
}

/// Whether somebody with this right may keep these edits. Nothing is written.
pub async fn may_keep_in(
    conn: &mut SqliteConnection,
    change: &Change,
    right: Right<'_>,
) -> Result<bool, DbError> {
    if !matches!(right, Right::Content(_)) {
        return Ok(true);
    }
    let Some(Doc::Page(before)) = Doc::get_in_site(conn, &change.site_id, &change.target).await?
    else {
        return Ok(true);
    };
    let (patch, built, _) = changes::look_in(conn, change).await?;
    let mut after = Doc::Page(before.clone());
    after.apply(&patch)?;
    let Doc::Page(after) = after else {
        return Ok(true);
    };
    let given = Given {
        built: &built,
        patch: &patch,
    };
    match right.given(given).check_in(conn, &before, &after).await {
        Ok(()) => Ok(true),
        Err(DbError::NeedsDesign(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Take back the edits of one page or item, kept or not. What nobody kept is
/// not in the draft, so it does not matter whether that is still there.
pub async fn undo_edits_in(
    conn: &mut SqliteConnection,
    change: Change,
    (user, ip): (Option<&str>, Option<&str>),
) -> Result<(), SaveError> {
    if change.status == ChangeStatus::Kept {
        changes::undo_kept_in(conn, change, (user, ip)).await?;
        return Ok(());
    }
    Ok(changes::drop_in(conn, change, (user, ip)).await?)
}

/// Refuse a part of the edits of one page or item: what has one of these names,
/// see [`changes::groups`]. False when there is nothing of them.
pub async fn leave_out_in(
    conn: &mut SqliteConnection,
    change: Change,
    names: &[String],
    who: (Option<&str>, Option<&str>),
) -> Result<bool, DbError> {
    changes::leave_out_in(conn, change, names, who).await
}

/// The value of a page that a part of kind [`part::FIELD`] is about.
pub fn field_of(doc: &Doc, name: &str) -> Value {
    let Doc::Page(page) = doc else {
        return Value::Null;
    };
    match name {
        "title" => json!(page.title),
        "slug" => json!(page.slug),
        name => {
            let stored = page.seo.get(seo_key(name)).and_then(Value::as_str);
            json!(stored.unwrap_or_default())
        }
    }
}

fn seo_key(name: &str) -> &str {
    match name {
        "search_title" => "title",
        name => name,
    }
}

/// Write such a value into `doc`, which is not stored yet.
pub fn set_field(doc: &mut Doc, name: &str, value: &str) {
    let Doc::Page(page) = doc else { return };
    match name {
        "title" => value.clone_into(&mut page.title),
        "slug" => value.clone_into(&mut page.slug),
        name if value.is_empty() => {
            page.seo.remove(seo_key(name));
        }
        name => {
            page.seo.insert(seo_key(name).to_owned(), json!(value));
            page.seo.insert("metadata_enabled".into(), json!(true));
        }
    }
}

/// Keep suggested values of one page that stand beside its blocks. Returns
/// those that somebody changed since: with [`Overlaps::Ask`] nothing is written
/// then, and with [`Overlaps::Leave`] the others are.
pub async fn keep_fields_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    parts: &[Part],
    overlaps: Overlaps,
    user: &str,
) -> Result<Vec<Part>, DbError> {
    let Some(target) = parts.first().and_then(Part::target) else {
        return Ok(Vec::new());
    };
    let mut doc = Doc::get_in_site(conn, site_id, &target)
        .await?
        .ok_or(DbError::NotFound)?;
    let replace = match overlaps {
        Overlaps::Replace(seen) => revisions::current_in(conn, &target).await? <= seen,
        _ => false,
    };
    let differs = |part: &&Part| {
        let now = field_of(&doc, &part.name);
        now != part.before && now != part.after
    };
    let theirs: Vec<Part> = match replace {
        true => Vec::new(),
        false => parts.iter().filter(differs).cloned().collect(),
    };
    if !theirs.is_empty() && overlaps != Overlaps::Leave {
        return Ok(theirs);
    }
    versions::before_suggestion_in(conn, site_id, &target, Some(user)).await?;
    for part in parts {
        let left = theirs.iter().any(|other| other.id == part.id);
        if !left {
            set_field(
                &mut doc,
                &part.name,
                part.after.as_str().unwrap_or_default(),
            );
        }
        let status = if left {
            ChangeStatus::Undone
        } else {
            ChangeStatus::Kept
        };
        decided_in(conn, &part.id, status).await?;
    }
    let by = Author {
        user: Some(user),
        suggestion: parts.first().map(|part| part.set_id.as_str()),
        ..Author::default()
    };
    doc.update_in(conn, &by, Right::Allowed(Because::NoLook))
        .await?;
    Ok(theirs)
}

/// Put back what [`keep_fields_in`] wrote. Returns the values that somebody
/// changed since: nothing is written then.
pub async fn undo_fields_in(
    conn: &mut SqliteConnection,
    site_id: &str,
    parts: &[Part],
    user: &str,
) -> Result<Vec<Part>, DbError> {
    let Some(target) = parts.first().and_then(Part::target) else {
        return Ok(Vec::new());
    };
    let mut doc = Doc::get_in_site(conn, site_id, &target)
        .await?
        .ok_or(DbError::NotFound)?;
    let differs = |part: &&Part| {
        let now = field_of(&doc, &part.name);
        now != part.before && now != part.after
    };
    let theirs: Vec<Part> = parts.iter().filter(differs).cloned().collect();
    if !theirs.is_empty() {
        return Ok(theirs);
    }
    versions::before_suggestion_in(conn, site_id, &target, Some(user)).await?;
    for part in parts {
        let before = part.before.as_str().unwrap_or_default();
        set_field(&mut doc, &part.name, before);
        decided_in(conn, &part.id, ChangeStatus::Undone).await?;
    }
    let by = Author::user(user);
    doc.update_in(conn, &by, Right::Allowed(Because::WasHere))
        .await?;
    Ok(theirs)
}

/// Whose text in this draft visitors do not see and `set` did not bring. While
/// there is any, the app may not publish it.
pub async fn others_in(
    conn: &mut SqliteConnection,
    set: &str,
    target: &Target,
) -> Result<Vec<pending::Who>, DbError> {
    let mut waiting = pending::authors_in(conn, target).await?;
    waiting.retain(|who| who.change_id != set);
    // Only those that wait here: the change can have hundreds of edits elsewhere.
    let mut others = Vec::with_capacity(waiting.len());
    for who in waiting {
        let own =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM changes WHERE id = ? AND set_id = ?)");
        let own: bool = own
            .bind(&who.change_id)
            .bind(set)
            .fetch_one(&mut *conn)
            .await?;
        if !own {
            others.push(who);
        }
    }
    Ok(others)
}

/// Open edits and parts again that somebody discarded or took back. There is a
/// day at least to decide.
pub async fn reopen_in(
    conn: &mut SqliteConnection,
    set: &str,
    (edits, parts): (Vec<Change>, &[Part]),
) -> Result<(), DbError> {
    let now = now_ms();
    // The triggers say how it stands from here on.
    sqlx::query(
        "UPDATE change_sets SET expires_at = max(expires_at, ?),
                state = CASE state WHEN 'published' THEN 'kept' ELSE state END
         WHERE id = ?",
    )
    .bind(now + DAY_MS)
    .bind(set)
    .execute(&mut *conn)
    .await?;
    for edit in edits {
        if edit.kept_seq.is_some() {
            changes::again_in(conn, edit).await?;
            continue;
        }
        sqlx::query(
            "UPDATE changes SET status = 'proposed', updated_at = ?
             WHERE id = ? AND set_id = ? AND status = 'undone' AND kept_seq IS NULL",
        )
        .bind(now)
        .bind(&edit.id)
        .bind(set)
        .execute(&mut *conn)
        .await?;
    }
    for part in parts {
        decided_in(conn, &part.id, ChangeStatus::Proposed).await?;
    }
    Ok(())
}

/// Everything in the change is online.
pub async fn published_in(conn: &mut SqliteConnection, set: &str) -> Result<(), DbError> {
    sqlx::query("UPDATE change_sets SET state = 'published', updated_at = ? WHERE id = ?")
        .bind(now_ms())
        .bind(set)
        .execute(conn)
        .await?;
    Ok(())
}

/// Whether there are changes at all, and whether one of them is due to be
/// closed or forgotten.
pub async fn due(pool: &SqlitePool) -> Result<(bool, bool), DbError> {
    let now = now_ms();
    Ok(sqlx::query_as(
        "SELECT EXISTS (SELECT 1 FROM change_sets),
                EXISTS (SELECT 1 FROM change_sets
                    WHERE (state = 'open' AND expires_at <= ?1)
                       OR (state != 'open' AND created_at < ?2 AND updated_at < ?2))",
    )
    .bind(now)
    .bind(now - KEPT_DAYS * DAY_MS)
    .fetch_one(pool)
    .await?)
}

/// The next open change whose time is over, behind `after` in this order.
pub async fn next_expired(
    pool: &SqlitePool,
    after: Option<&Expired>,
) -> Result<Option<Expired>, DbError> {
    let (at, id) = after.map_or((i64::MIN, ""), |last| (last.expires_at, &*last.id));
    Ok(sqlx::query_as(
        "SELECT site_id, id, expires_at FROM change_sets
         WHERE state = 'open' AND expires_at <= ? AND (expires_at, id) > (?, ?)
         ORDER BY expires_at, id LIMIT 1",
    )
    .bind(now_ms())
    .bind(at)
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

/// An open change whose time is over.
#[derive(Debug, sqlx::FromRow)]
pub struct Expired {
    pub site_id: String,
    pub id: String,
    pub expires_at: i64,
}

/// Close a change whose time is over. The caller has cleared its drafts away.
pub async fn close_expired_in(conn: &mut SqliteConnection, set: &str) -> Result<(), DbError> {
    let now = now_ms();
    for sql in [
        "UPDATE changes SET status = 'undone', updated_at = ?
         WHERE set_id = ? AND status = 'proposed'",
        "UPDATE change_parts SET status = 'undone', updated_at = ?
         WHERE set_id = ? AND status = 'proposed'",
    ] {
        sqlx::query(sql)
            .bind(now)
            .bind(set)
            .execute(&mut *conn)
            .await?;
    }
    sqlx::query("UPDATE change_sets SET state = 'expired', updated_at = ? WHERE id = ?")
        .bind(now)
        .bind(set)
        .execute(conn)
        .await?;
    Ok(())
}

/// Forget changes that were decided about long ago. What was kept is in the
/// history of the page.
pub async fn prune_in(conn: &mut SqliteConnection, limit: i64) -> Result<u64, DbError> {
    let done = sqlx::query(
        "DELETE FROM change_sets WHERE id IN (
             SELECT id FROM change_sets
             WHERE state != 'open' AND created_at < ?1 AND updated_at < ?1
             ORDER BY created_at LIMIT ?2)",
    )
    .bind(now_ms() - KEPT_DAYS * DAY_MS)
    .bind(limit)
    .execute(conn)
    .await?;
    Ok(done.rows_affected())
}

/// What a person answered to a change.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Reply {
    pub id: String,
    pub user_id: Option<String>,
    pub name: Option<String>,
    pub body: String,
    pub created_at: i64,
}

/// Answer a change. False when there are too many answers already.
pub async fn reply_in(
    conn: &mut SqliteConnection,
    set: &str,
    user: &str,
    body: &str,
) -> Result<bool, DbError> {
    let done = sqlx::query(
        "INSERT INTO change_replies (id, set_id, user_id, body, created_at)
         SELECT ?1, ?2, ?3, ?4, ?5
         WHERE (SELECT count(*) FROM change_replies WHERE set_id = ?2) < ?6",
    )
    .bind(new_id())
    .bind(set)
    .bind(user)
    .bind(body)
    .bind(now_ms())
    .bind(MAX_REPLIES)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() > 0)
}

pub async fn replies_in(conn: &mut SqliteConnection, set: &str) -> Result<Vec<Reply>, DbError> {
    Ok(sqlx::query_as(
        "SELECT r.id, r.user_id, coalesce(u.display_name, u.name) AS name, r.body, r.created_at
         FROM change_replies r LEFT JOIN users u ON u.id = r.user_id
         WHERE r.set_id = ? ORDER BY r.created_at, r.id",
    )
    .bind(set)
    .fetch_all(conn)
    .await?)
}

#[cfg(test)]
mod tests;
