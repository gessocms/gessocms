//! Take back everything an import made, last things first.
//!
//! Refused as long as people have worked with it, see [`blockers`]. What they
//! do while the undo runs is kept and named in the entries, and so is what they
//! worked on and moved to the trash.

use super::run::{announce, close, store_look, FEED, TRASHED};
use super::{reason, rights, Stop};
use crate::appearance::{self, Appearance, Worn};
use crate::content::live::Actor;
use crate::http::AppState;
use crate::locations;
use crate::media;
use crate::publish::{self, Owed};
use gesso_db::imports::{self, Blocker, Entry, Job, Live, Outcome, State, Step};
use gesso_db::revisions::Author;
use gesso_db::usage::{self, Target};
use gesso_db::{addresses, collections, items, pages, redirects, DbError};
use sqlx::SqliteConnection;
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
    out.extend(imports::said_in(conn, &job.id, &job.site_id).await?);
    // What an old address leads to, or made room, can be a page of the site.
    let done = |e: &&Entry| {
        e.outcome == Outcome::Done
            && !matches!(
                e.step,
                Step::Front | Step::Aside | Step::Redirect | Step::Look
            )
    };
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
    /// One rebuild for all of it, also when it ends before its end.
    owed: Owed,
}

type Tx = gesso_db::Tx;

pub(super) async fn run(state: &AppState, job: &Job) -> Result<(), Stop> {
    let entries = imports::entries(&state.pool, &job.id).await?;
    let owed = publish::owe_if(state, false);
    let undo = Undo { state, job, owed };
    let is_schema = |e: &&Entry| e.step == Step::Collection;
    let memo = (entries.iter().filter(is_schema)).find_map(|e| e.memo.clone());
    let done = entries.into_iter().filter(|e| e.outcome == Outcome::Done);
    let mut done: Vec<Entry> = done.collect();
    done.reverse();
    let (files, rest): (Vec<_>, Vec<_>) = done.into_iter().partition(|e| e.step == Step::File);
    let (schema, rest): (Vec<_>, Vec<_>) = rest
        .into_iter()
        .partition(|e| matches!(e.step, Step::Collection | Step::Field));
    let (frame, content): (Vec<_>, Vec<_>) = rest
        .into_iter()
        .partition(|e| matches!(e.step, Step::Front | Step::Look));
    undo.content(content).await?;
    undo.frame(frame).await?;
    undo.files(files).await?;
    undo.schema(schema, memo.as_deref()).await?;
    undo.finish().await?;
    undo.owed.pay().await;
    Ok(())
}

impl Undo<'_> {
    /// A transaction for the next piece of work, as long as whoever takes the
    /// import back may do that. A site that begins to ask for approval stops
    /// the job itself, see `policy`.
    async fn begin(&self) -> Result<Tx, Stop> {
        let mut tx = super::begin(self.state, &self.job.id, State::Undoing).await?;
        if !rights(&mut tx, self.job).await?.delete {
            return Err(Stop::problem(
                "The person who takes this import back may no longer delete content.",
            ));
        }
        Ok(tx)
    }

    async fn pass(&self, tx: Tx) -> Result<Tx, Stop> {
        if !tx.is_long() {
            return Ok(tx);
        }
        tx.commit().await?;
        self.begin().await
    }

    async fn settle(&self, tx: &mut Tx, mut e: Entry, kept: Option<String>) -> Result<(), Stop> {
        if matches!(
            e.step,
            Step::Redirect | Step::Front | Step::Look | Step::Collection | Step::Field
        ) {
            self.owed.note();
        }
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
                tx = self.pass(tx).await?;
                let id = e.target_id.clone().unwrap_or_default();
                let mut kept = None;
                match e.step {
                    Step::Redirect if e.title.ends_with(FEED) => {
                        let site = &self.job.site_id;
                        redirects::delete_feed_in(&mut tx, site, &e.source, &self.job.id).await?;
                    }
                    Step::Redirect => {
                        redirects::delete_in(&mut tx, &self.job.site_id, &e.source, &id).await?;
                    }
                    Step::Link => {}
                    Step::Form => {
                        let by = Actor {
                            user: self.job.user_id.as_deref().unwrap_or_default(),
                            ip: None,
                        };
                        let then = e.memo.as_deref().unwrap_or_default();
                        let site = &self.job.site_id;
                        kept = crate::forms::withdraw(&mut tx, by, site, &id, then).await?;
                    }
                    Step::Aside => {
                        let by = Author::user(self.job.user_id.as_deref().unwrap_or_default());
                        let now = e.memo.as_deref().unwrap_or_default();
                        let back = (now, e.source.as_str());
                        let site = &self.job.site_id;
                        if !imports::move_back_in(&mut tx, site, &id, back, &by).await? {
                            kept = Some("It keeps the address it has now.".to_owned());
                        }
                    }
                    step => match imports::present_in(&mut tx, &id).await? {
                        None => {}
                        Some(now) => {
                            let touched = imports::touched_in(&mut tx, &id).await?;
                            let why = if Some(now.revision) != e.revision {
                                Some("It was changed since")
                            } else if touched.discussed {
                                Some("It has comments or a review")
                            } else if touched.published {
                                Some("Somebody published it since")
                            } else {
                                None
                            };
                            kept = why.map(|why| match now.trashed {
                                true => format!("{why}, so it stays in the trash."),
                                false => format!("{why}, so it stays."),
                            });
                            if kept.is_none() {
                                if now.live {
                                    self.owed.note();
                                }
                                match step {
                                    Step::Item => items::delete_in(&mut tx, &id).await?,
                                    _ => pages::delete_in(&mut tx, &id).await?,
                                }
                            }
                        }
                    },
                }
                self.settle(&mut tx, e.clone(), kept).await?;
            }
            tx.commit().await?;
        }
        Ok(())
    }

    /// The menu, header and footer the site had. When somebody has changed them
    /// since, only the links that lead nowhere now are taken out.
    async fn look(&self, tx: &mut Tx, e: &Entry) -> Result<Option<String>, Stop> {
        let site = &self.job.site_id;
        let Some(memo) = &e.memo else { return Ok(None) };
        if e.source == imports::THEME {
            return self.colours(tx, memo).await;
        }
        let was: Appearance = serde_json::from_str(memo).map_err(DbError::from)?;
        let mut now = appearance::load_in(tx, site).await?;
        let actor = Actor {
            user: self.job.user_id.as_deref().unwrap_or_default(),
            ip: None,
        };
        if e.revision == Some(now.revision().into()) {
            let was = now.back_to(tx, site, was).await?;
            store_look(tx, actor, site, was).await?;
            return Ok(None);
        }
        let mut gone = HashSet::new();
        for link in now.links() {
            let slug = appearance::page_slug(&link.href).filter(|slug| !slug.is_empty());
            if let Some(slug) = slug {
                if addresses::in_the_way(tx, site, slug, None).await?.is_none() {
                    gone.insert(slug.to_owned());
                }
            }
        }
        if now.drop_links(&was, |slug| gone.contains(slug)) {
            store_look(tx, actor, site, now).await?;
        }
        Ok(Some("It was changed since, so it stays.".to_owned()))
    }

    /// The colours, font and names the site had.
    async fn colours(&self, tx: &mut Tx, memo: &str) -> Result<Option<String>, Stop> {
        let site = &self.job.site_id;
        let (was, then): (Worn, Worn) = serde_json::from_str(memo).map_err(DbError::from)?;
        let mut now = appearance::load_in(tx, site).await?;
        if !now.take_off(was, &then) {
            return Ok(Some("It was changed since, so it stays.".to_owned()));
        }
        if !now.lets_go(tx, site).await? {
            return Ok(Some(
                "Pages that stay use these colors, so they stay.".to_owned(),
            ));
        }
        let actor = Actor {
            user: self.job.user_id.as_deref().unwrap_or_default(),
            ip: None,
        };
        store_look(tx, actor, site, now).await?;
        Ok(None)
    }

    /// The start page the site had comes back, and what was around its pages.
    async fn frame(&self, entries: Vec<Entry>) -> Result<(), Stop> {
        for e in entries {
            let mut tx = self.begin().await?;
            if e.step == Step::Look {
                let kept = self.look(&mut tx, &e).await?;
                self.settle(&mut tx, e, kept).await?;
                tx.commit().await?;
                continue;
            }
            let by = self.job.user_id.as_deref().unwrap_or_default();
            if let Some(id) = &e.target_id {
                if e.memo.as_deref() == Some(TRASHED) {
                    match pages::restore_in(&mut tx, id).await {
                        Ok(_) | Err(DbError::NotFound) => {}
                        Err(e) => return Err(e.into()),
                    }
                }
                pages::return_home_in(&mut tx, id, &Author::user(by)).await?;
            }
            self.settle(&mut tx, e, None).await?;
            tx.commit().await?;
        }
        Ok(())
    }

    /// Files that came with the import and that nothing else shows by now.
    async fn files(&self, entries: Vec<Entry>) -> Result<(), Stop> {
        let ids: Vec<&str> = (entries.iter())
            .filter_map(|e| e.target_id.as_deref())
            .collect();
        // Every document is read, once and while others can save.
        let look = usage::last_look(&self.state.pool, &ids).await?;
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
            let ids: Vec<&str> = chunk
                .iter()
                .filter_map(|e| e.target_id.as_deref())
                .collect();
            let used = look.used(&mut tx, &ids).await?;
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
            for row in &gone {
                media::going(self.state, &row.id).await;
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
    async fn schema(&self, entries: Vec<Entry>, memo: Option<&str>) -> Result<(), Stop> {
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
                    kept = Some("It has items that were changed or added, so it stays.".into());
                } else {
                    ignore_missing(collections::delete_in(&mut tx, &id).await)?;
                }
            } else if !new.contains(&e.collection) {
                match collections::delete_field_in(&mut tx, &id).await {
                    Err(DbError::ProtectedField) => {
                        kept = Some("It names the items now, so it stays.".into());
                    }
                    Err(e @ DbError::Refused { .. }) => kept = Some(reason(e)?),
                    other => ignore_missing(other)?,
                }
            }
            self.settle(&mut tx, e, kept).await?;
        }
        if let Some(made) = memo.and_then(|memo| serde_json::from_str(memo).ok()) {
            locations::move_out(&mut tx, &self.job.site_id, &made).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    async fn finish(&self) -> Result<(), Stop> {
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
