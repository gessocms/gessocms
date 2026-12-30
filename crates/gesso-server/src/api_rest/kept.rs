//! Answers of the public API that are still right.
//!
//! Websites ask the same few questions again and again, and content changes
//! seldom. So the work is done once for each change: an answer is kept with the
//! [`Stamp`] from before it was worked out, and is given again only while
//! nothing that answers can say was changed since. Nobody gets anything older
//! than what the database says when they ask. Page views, drafts and all else
//! that is stored beside that do not matter.
//!
//! Something else was changed that is public: the answer is worked out again.
//! When it says the same, its compressed form is used again.
//!
//! There is a limit to what is kept, and all of it goes when nobody has asked
//! for a while.

use crate::http::encoding::{self, Coding};
use axum::body::{Body, Bytes};
use axum::http::header::{self, HeaderMap, HeaderValue};
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use gesso_core::content::{Shape, Site};
use gesso_db::stamp::{Stamp, Stamps};
use gesso_db::DbError;
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

/// How long all of it stays after the last question.
pub const REST: Duration = Duration::from_secs(5 * 60);
/// Most that an answer takes beside its text: a place in a table that can be
/// half empty, its tag, and what `Bytes` counts its copies with.
const BESIDE: usize = 400;
/// Sites whose collections are remembered.
const MAX_SITES: usize = 64;

/// The body of an answer in the form that a client takes.
#[derive(Debug, Clone)]
pub(crate) struct Answer {
    /// Of the text, not of this form of it.
    pub tag: HeaderValue,
    pub coding: Option<Coding>,
    pub body: Bytes,
}

impl Answer {
    /// `304` when the client has it, without the body for `HEAD`.
    pub fn reply(self, method: &Method, headers: &HeaderMap) -> Response {
        let tag = self.tag.to_str().unwrap_or_default();
        let has_it = encoding::none_match(headers, tag);
        let sent = match self.coding {
            // Same data in other bytes, so the tag is a weak one.
            Some(_) => HeaderValue::from_str(&format!("W/{tag}")).unwrap_or(self.tag),
            None => self.tag,
        };
        let mut res = if has_it {
            StatusCode::NOT_MODIFIED.into_response()
        } else {
            let length = HeaderValue::from(self.body.len());
            let mut res = Response::new(match *method == Method::HEAD {
                true => Body::empty(),
                false => Body::from(self.body),
            });
            let h = res.headers_mut();
            h.insert(header::CONTENT_LENGTH, length);
            h.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            );
            if let Some(coding) = self.coding {
                h.insert(
                    header::CONTENT_ENCODING,
                    HeaderValue::from_static(coding.token()),
                );
                // `compress_public_api` says it for everything else.
                h.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
            }
            res
        };
        let h = res.headers_mut();
        h.insert(header::ETAG, sent);
        h.insert(header::CACHE_CONTROL, super::CACHE);
        res
    }
}

/// What was asked, with everything of the request that the answer depends on.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Question(Box<str>);

impl Question {
    /// `path` with its query, from the site that is called `host`.
    pub fn new(host: &str, path: &str, coding: Option<Coding>) -> Self {
        let coding = coding.map_or("", Coding::token);
        Self(format!("{coding} {host} {path}").into())
    }
}

#[derive(Clone)]
pub struct Kept(Arc<Inner>);

struct Inner {
    /// Most bytes in all. Nothing is kept with 0.
    most: usize,
    /// See [`REST`].
    rest: Duration,
    stamps: Stamps,
    held: Mutex<Held>,
}

/// Two halves: what is asked for goes to the new one, and when that is full,
/// the old one is thrown away and takes its place.
#[derive(Default)]
struct Held {
    new: Half,
    old: Half,
    known: Option<Known>,
    /// When somebody last asked. `None` while nobody waits to clear up.
    asked: Option<Instant>,
}

#[derive(Default)]
struct Half {
    answers: HashMap<Question, (Stamp, Answer)>,
    bytes: usize,
}

/// What nearly every question reads first.
struct Known {
    stamp: Stamp,
    sites: Option<Arc<[Site]>>,
    collections: HashMap<String, Arc<[Shape]>>,
}

/// Memory for so many bytes. Systems give it out in certain sizes only, and on
/// macOS the next one is up to half as large again. Others round less.
fn taken(bytes: usize) -> usize {
    let whole = bytes.next_power_of_two();
    let less = whole / 4 * 3;
    if bytes <= less {
        less
    } else {
        whole
    }
}

fn weight(question: &Question, answer: &Answer) -> usize {
    taken(question.0.len()) + taken(answer.body.len()) + BESIDE
}

impl Held {
    /// `question` is in neither half.
    fn put(&mut self, question: Question, stamp: Stamp, answer: Answer, most: usize) {
        let bytes = weight(&question, &answer);
        // One answer does not push out all others.
        if bytes > most / 4 {
            return;
        }
        if self.new.bytes + bytes > most / 2 {
            self.old = std::mem::take(&mut self.new);
        }
        self.new.bytes += bytes;
        self.new.answers.insert(question, (stamp, answer));
    }

    fn take(&mut self, question: &Question) -> Option<(Stamp, Answer)> {
        [&mut self.new, &mut self.old].into_iter().find_map(|half| {
            let (question, found) = half.answers.remove_entry(question)?;
            half.bytes -= weight(&question, &found.1);
            Some(found)
        })
    }

    fn known(&mut self, stamp: Stamp) -> &mut Known {
        if self.known.as_ref().is_some_and(|k| k.stamp != stamp) {
            self.known = None;
        }
        self.known.get_or_insert_with(|| Known {
            stamp,
            sites: None,
            collections: HashMap::new(),
        })
    }
}

impl Kept {
    pub fn new(most: usize, rest: Duration) -> Self {
        Self(Arc::new(Inner {
            most,
            rest,
            stamps: Stamps::default(),
            held: Mutex::default(),
        }))
    }

    /// The stamp to ask and to keep with. `None` when nothing is kept.
    pub async fn now(&self, pool: &SqlitePool) -> Option<Stamp> {
        if self.0.most == 0 {
            return None;
        }
        let stamp = self.0.stamps.now(pool).await;
        let stamp = stamp.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "public API: cannot tell whether something changed");
            None
        })?;
        let first = self.held().asked.replace(Instant::now()).is_none();
        if first {
            tokio::spawn(rest(Arc::downgrade(&self.0), self.0.rest));
        }
        Some(stamp)
    }

    /// The answer, if nothing public was changed since it was worked out.
    pub fn fresh(&self, question: &Question, now: Stamp) -> Option<Answer> {
        let mut held = self.held();
        if let Some((stamp, answer)) = held.new.answers.get(question) {
            return (*stamp == now).then(|| answer.clone());
        }
        let (stamp, _) = held.old.answers.get(question)?;
        if *stamp != now {
            return None;
        }
        let (_, answer) = held.take(question)?;
        held.put(question.clone(), now, answer.clone(), self.0.most);
        Some(answer)
    }

    /// An answer with this tag from any time before.
    pub fn same(&self, question: &Question, tag: &HeaderValue) -> Option<Answer> {
        let held = self.held();
        let found = [&held.new, &held.old].map(|half| half.answers.get(question));
        let (_, answer) = found.into_iter().flatten().next()?;
        (answer.tag == *tag).then(|| answer.clone())
    }

    /// Keep an answer that was worked out after `before`.
    pub fn keep(&self, question: Question, before: Stamp, answer: Answer) {
        let mut held = self.held();
        held.take(&question);
        held.put(question, before, answer, self.0.most);
    }

    /// All sites as they were at `now` or later.
    pub async fn sites(
        &self,
        pool: &SqlitePool,
        now: Option<Stamp>,
    ) -> Result<Arc<[Site]>, DbError> {
        if let Some(found) = now.and_then(|now| self.held().known(now).sites.clone()) {
            return Ok(found);
        }
        let sites: Arc<[Site]> = gesso_db::sites::list(pool).await?.into();
        if let Some(now) = now {
            self.held().known(now).sites = Some(sites.clone());
        }
        Ok(sites)
    }

    /// The public collections of a site as they were at `now` or later.
    pub async fn collections(
        &self,
        pool: &SqlitePool,
        now: Option<Stamp>,
        site: &str,
    ) -> Result<Arc<[Shape]>, DbError> {
        let known = now.and_then(|now| self.held().known(now).collections.get(site).cloned());
        if let Some(found) = known {
            return Ok(found);
        }
        let shapes = gesso_db::published::public_schema(pool, site).await?;
        let shapes: Arc<[Shape]> = shapes.into();
        if let Some(now) = now {
            let mut held = self.held();
            let known = &mut held.known(now).collections;
            if known.len() < MAX_SITES {
                known.insert(site.to_owned(), shapes.clone());
            }
        }
        Ok(shapes)
    }

    pub async fn close(&self) {
        self.0.stamps.rest().await;
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.0.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        let held = self.held();
        held.new.bytes + held.old.bytes
    }
}

/// Throw everything away once nobody has asked for so `long`. Runs only while
/// there is something.
async fn rest(kept: Weak<Inner>, long: Duration) {
    let mut wait = long;
    loop {
        tokio::time::sleep(wait).await;
        let Some(kept) = kept.upgrade() else { return };
        {
            let mut held = kept.held.lock().unwrap_or_else(PoisonError::into_inner);
            let since = held.asked.map_or(long, |asked| asked.elapsed());
            wait = long.saturating_sub(since);
            if wait.is_zero() {
                *held = Held::default();
            }
        }
        if wait.is_zero() {
            return kept.stamps.rest().await;
        }
    }
}
