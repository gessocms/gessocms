//! Take back everything an import made, last things first.
//!
//! Refused as long as people have worked with it, see [`blockers`]. What is
//! changed while the undo runs is kept and named in the entries.

use super::run::{announce, close};
use super::{reason, Stop};
use crate::http::AppState;
use crate::media;
use gesso_db::imports::{self, Blocker, Entry, Job, Live, Outcome, State, Step};
use gesso_db::revisions::Author;
use gesso_db::usage::{self, Target};
use gesso_db::{collections, items, pages, redirects, DbError};
use sqlx::{Sqlite, SqliteConnection, Transaction};
use std::collections::HashSet;

const BATCH: usize = 50;
/// Files looked at with one search through everything that could use them.
const FILES: usize = 100;

/// Everything that keeps an import from being taken back now.
pub(super) async fn blockers(
    conn: &mut SqliteConnection,
    job: &Job,
    entries: &[Entry],
) -> Result<Vec<Blocker>, DbError> {
    let mut out = imports::blockers_in(conn, &job.id, &job.site_id).await?;
    let done = |e: &&Entry| e.outcome == Outcome::Done && e.step != Step::Front;
    let ours: HashSet<&str> = entries
        .iter()
        .filter(done)
        .filter_map(|e| e.target_id.as_deref())
        .collect();
    for e in entries
        .iter()
        .filter(done)
        .filter(|e| e.step == Step::Collection)
    {
        let Some(id) = &e.target_id else { continue };
        let Some(collection) = collections::get_in(conn, id).await? else {
            continue;
        };
        let target = Target::Collection {
            site: &job.site_id,
            slug: &collection.slug,
        };
        for place in usage::find(conn, target).await?.places {
            let of = place.collection.as_ref().map(|c| c.id.as_str());
            // Of the import itself, or an item that counts already.
            let known = ours.contains(place.id.as_str())
                || of.is_some_and(|id| ours.contains(id))
                || out.iter().any(|b| b.id == place.id);
            if !known && !place.trashed {
                out.push(Blocker {
                    reason: "refers".into(),
                    kind: place.kind.into(),
                    title: place.title,
                    id: place.id,
                    trashed: false,
                });
            }
        }
    }
    Ok(out)
}

struct Undo<'a> {
    state: &'a AppState,
    job: &'a Job,
}

type Tx = Transaction<'static, Sqlite>;

pub(super) async fn run(state: &AppState, job: &Job) -> Result<(), Stop> {
    let entries = imports::entries(&state.pool, &job.id).await?;
    let was_live = entries.iter().any(|e| e.live == Live::Yes);
    let undo = Undo { state, job };
    let done = entries.into_iter().filter(|e| e.outcome == Outcome::Done);
    let mut done: Vec<Entry> = done.collect();
    done.reverse();
    let (files, rest): (Vec<_>, Vec<_>) = done.into_iter().partition(|e| e.step == Step::File);
    let (schema, rest): (Vec<_>, Vec<_>) = rest
        .into_iter()
        .partition(|e| matches!(e.step, Step::Collection | Step::Field));
    let (front, content): (Vec<_>, Vec<_>) = rest.into_iter().partition(|e| e.step == Step::Front);
    undo.content(content).await?;
    undo.front(front).await?;
    undo.files(files).await?;
    undo.schema(schema).await?;
    undo.finish().await?;
    if was_live {
        crate::publish::export_and_deploy(state).await;
    }
    Ok(())
}

impl Undo<'_> {
    async fn begin(&self) -> Result<Tx, Stop> {
        let mut tx = gesso_db::begin_immediate(&self.state.pool).await?;
        match imports::hold_in(&mut tx, &self.job.id, State::Undoing).await? {
            true => Ok(tx),
            false => Err(Stop::Cancelled),
        }
    }

    async fn settle(&self, tx: &mut Tx, mut e: Entry, kept: Option<String>) -> Result<(), Stop> {
        match kept {
            Some(why) => {
                e.detail = Some(why);
            }
            None => {
                e.outcome = Outcome::Undone;
                e.live = Live::No;
                e.detail = None;
            }
        }
        Ok(imports::settle_in(tx, &self.job.id, &e).await?)
    }

    /// Redirects, pages and items.
    async fn content(&self, entries: Vec<Entry>) -> Result<(), Stop> {
        for chunk in entries.chunks(BATCH) {
            let mut tx = self.begin().await?;
            for e in chunk {
                let id = e.target_id.clone().unwrap_or_default();
                let mut kept = None;
                match e.step {
                    Step::Redirect => {
                        redirects::delete_in(&mut tx, &self.job.site_id, &e.source, &id).await?;
                    }
                    Step::Link => {}
                    step => match imports::present_in(&mut tx, &id).await? {
                        None => {}
                        Some(now) if !now.trashed && Some(now.revision) != e.revision => {
                            kept = Some("It was changed since, so it stays.".to_owned());
                        }
                        Some(_) if step == Step::Item => items::delete_in(&mut tx, &id).await?,
                        Some(_) => pages::delete_in(&mut tx, &id).await?,
                    },
                }
                self.settle(&mut tx, e.clone(), kept).await?;
            }
            tx.commit().await?;
        }
        Ok(())
    }

    /// The start page the site had comes back.
    async fn front(&self, entries: Vec<Entry>) -> Result<(), Stop> {
        for e in entries {
            let mut tx = self.begin().await?;
            let by = self.job.user_id.as_deref().unwrap_or_default();
            if let Some(id) = &e.target_id {
                pages::return_home_in(&mut tx, id, &Author::user(by)).await?;
            }
            self.settle(&mut tx, e, None).await?;
            tx.commit().await?;
        }
        Ok(())
    }

    /// Files that came with the import and that nothing else shows by now.
    async fn files(&self, entries: Vec<Entry>) -> Result<(), Stop> {
        for chunk in entries.chunks(FILES) {
            let mut locks = Vec::new();
            for id in chunk.iter().filter_map(|e| e.target_id.as_deref()) {
                let lock = self
                    .state
                    .media
                    .locks
                    .lock_timeout(id, media::HASH_LOCK_WAIT)
                    .await
                    .map_err(|_| {
                        Stop::problem("A file is being worked on. Try again in a minute.")
                    })?;
                locks.push(lock);
            }
            let mut tx = self.begin().await?;
            let used = usage::media_in_use(&mut tx).await?;
            let mut gone = Vec::new();
            for e in chunk {
                let id = e.target_id.as_deref().unwrap_or_default();
                let mut kept = None;
                if used.contains(id) {
                    kept = Some("Something else uses it, so it stays.".to_owned());
                } else if let Some(row) = gesso_db::media::get_in(&mut tx, id).await? {
                    gesso_db::media::delete_in(&mut tx, id).await?;
                    gone.push(row);
                }
                self.settle(&mut tx, e.clone(), kept).await?;
            }
            tx.commit().await?;
            for row in &gone {
                media::handlers::remove_files(self.state, row).await;
            }
            drop(locks);
        }
        Ok(())
    }

    /// Fields that were added to collections of the site, then whole
    /// collections, the ones others point at last.
    async fn schema(&self, entries: Vec<Entry>) -> Result<(), Stop> {
        let mut tx = self.begin().await?;
        let new: HashSet<String> = entries
            .iter()
            .filter(|e| e.step == Step::Collection)
            .map(|e| e.collection.clone())
            .collect();
        for e in entries {
            let id = e.target_id.clone().unwrap_or_default();
            let mut kept = None;
            if e.step == Step::Collection {
                if imports::items_in(&mut tx, &id).await? > 0 {
                    kept = Some("It has entries that were changed or added, so it stays.".into());
                } else {
                    ignore_missing(collections::delete_in(&mut tx, &id).await)?;
                }
            } else if !new.contains(&e.collection) {
                match collections::delete_field_in(&mut tx, &id).await {
                    Err(DbError::ProtectedField) => {
                        kept = Some("It names the entries now, so it stays.".into());
                    }
                    Err(e @ DbError::Refused { .. }) => kept = Some(reason(e)?),
                    other => ignore_missing(other)?,
                }
            }
            self.settle(&mut tx, e, kept).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    async fn finish(self) -> Result<(), Stop> {
        let mut tx = self.begin().await?;
        let states = [State::Undoing];
        if !imports::go(&mut tx, &self.job.id, &states, State::Undone, None).await? {
            return Err(Stop::Cancelled);
        }
        announce(&mut tx, &self.job.site_id).await?;
        tx.commit().await?;
        close(self.state, &self.job.id).await;
        Ok(())
    }
}

fn ignore_missing(result: Result<(), DbError>) -> Result<(), DbError> {
    match result {
        Err(DbError::NotFound) => Ok(()),
        other => other,
    }
}
