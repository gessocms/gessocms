//! How a location takes over what head office shares.
//!
//! It asks, fetches what it does not have, and stores all of it in one
//! transaction, so visitors never see half of a change. Something that cannot
//! be stored stays as it was, and head office hears why. What the location wrote
//! itself is never touched, and a list that is in place can be exchanged for the
//! one before it.

use super::thing::{self, Says as Translation, What, Written, FORMAT};
use super::{call, open, sign, silent, unseal, List, Listed, Trouble};
use crate::http::AppState;
use crate::{appearance, media, publish};
use gesso_core::content::{Collection, Field, Target};
use gesso_core::languages::{Languages, MAIN_KEY, MORE_KEY};
use gesso_db::brand::home::{self, Home, Kept};
use gesso_db::brand::office::{body_in, tidy_objects_in, write_down_in, Report};
use gesso_db::brand::Sharing;
use gesso_db::{audit, collections, items, pages, redirects, sites, DbError};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;

/// The largest list, and the most that one answer with objects holds.
pub(super) const MAX_ANSWER: usize = 8 * 1024 * 1024;
/// How often to try again by itself. After that somebody has to open the
/// editor, head office has to say something, or the server has to start.
const TRIES: i64 = 12;

/// One at a time: two could fetch the same, and the later one would find its
/// list to be old.
static ONE: Mutex<()> = Mutex::const_new(());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum By {
    /// Head office has something new, or the server started.
    News,
    /// Somebody here wants it now.
    Click,
}

#[derive(Deserialize)]
struct Answer {
    list: String,
    signature: String,
}

/// Ask head office and take over what is new, or keep it for a click.
pub(super) async fn run(state: &AppState, site: &str, by: By) -> Result<(), Trouble> {
    let _one = ONE.lock().await;
    let Some(home) = look_in(state, site).await? else {
        return Ok(());
    };
    let done = run_for(state, &home, by).await;
    if let Err(trouble) = &done {
        let text = trouble.text();
        tracing::warn!(site, why = %text, "nothing was taken over from head office");
        let again = home.tries < TRIES && !matches!(trouble, Trouble::Refused(401 | 403, _));
        let mut tx = crate::host::switch::turn(state).await?;
        home::unreached_in(&mut tx, site, &text, again).await?;
        tx.commit().await.map_err(DbError::from)?;
        // Head office hears why, unless it is the one that does not answer.
        if matches!(trouble, Trouble::Said(_) | Trouble::Db(_)) {
            let secret = state.secret.as_ref();
            let token = zeroize::Zeroizing::new(unseal(secret, site, &home.sealed_token)?);
            tell(state, &home, &token, None).await?;
        }
    }
    done
}

/// The home of a site, after looking for things that somebody changed here.
async fn look_in(state: &AppState, site: &str) -> Result<Option<Home>, Trouble> {
    let mut tx = crate::host::switch::turn(state).await?;
    let Some(home) = home::get_in(&mut tx, site).await? else {
        return Ok(None);
    };
    let old = in_place(&home);
    note_own_in(&mut tx, site, old.map_or(1, |old| old.news.max(1))).await?;
    tx.commit().await.map_err(DbError::from)?;
    Ok(Some(home))
}

pub(super) fn in_place(home: &Home) -> Option<List> {
    serde_json::from_str(home.list_json.as_deref()?).ok()
}

async fn run_for(state: &AppState, home: &Home, by: By) -> Result<(), Trouble> {
    let began = gesso_db::now_ms();
    let site = home.site_id.as_str();
    let secret = state.secret.as_ref();
    let token = zeroize::Zeroizing::new(unseal(secret, site, &home.sealed_token)?);
    let old = in_place(home);
    let ask = sign::secret().ok_or_else(|| Trouble::Said("No random numbers.".into()))?;
    let body = {
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        json!({
            "ask": ask,
            "address": state.origin,
            "version": env!("CARGO_PKG_VERSION"),
            "zone": sites::zone_in(&mut conn, site).await?.name(),
            "seen": home.seq,
            "hasNews": old.as_ref().map_or(0, |old| old.news),
            "report": report_in(&mut conn, home, None).await?,
        })
    };
    let answer = call(state, &home.address, "ask", Some(&token), &body, MAX_ANSWER).await?;
    let list = read(home, &ask, &answer)?;
    fetch(state, home, &token, &list).await?;

    let same = old.as_ref().is_some_and(|old| old.is_like(&list));
    let waiting: Option<List> = home
        .waiting_json
        .as_deref()
        .and_then(|text| serde_json::from_str(text).ok());
    // Somebody went back to what was before. Only something newer ends that.
    let refused = waiting.is_some_and(|waiting| waiting.is_like(&list));
    let take = by == By::Click || (!refused && (list.own_updates || old.is_none()));
    let text = serde_json::to_string(&list).map_err(DbError::from)?;
    let agreed = {
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        !agreed_in(&mut conn, site, &list).await?.is_empty()
    };
    if (same && !agreed && by == By::News) || !take {
        let mut tx = crate::host::switch::turn(state).await?;
        if !home::read_in(&mut tx, site, list.seq, &list.name, began).await? {
            return Err(stale());
        }
        // The rest of it, such as answers to requests, is no change.
        let lists = match same {
            true => [Some(&*text), None, home.before_json.as_deref()],
            false => [
                home.list_json.as_deref(),
                Some(&*text),
                home.before_json.as_deref(),
            ],
        };
        home::lists_in(&mut tx, site, lists).await?;
        tx.commit().await.map_err(DbError::from)?;
        return tell(state, home, &token, None).await;
    }
    let before = match same {
        true => home.before_json.clone(),
        false => home.list_json.clone(),
    };
    let lists = [Some(&*text), None, before.as_deref()];
    let live = put_in_place(state, home, &list, lists, Some(began)).await?;
    tell(state, home, &token, Some((live, live - began))).await
}

fn stale() -> Trouble {
    Trouble::Said("Head office sent something older than what is here. Nothing was changed.".into())
}

impl List {
    /// Whether both put the same in place.
    fn is_like(&self, other: &Self) -> bool {
        self.things == other.things
            && self.values == other.values
            && self.languages == other.languages
            && self.main_language == other.main_language
    }
}

/// Only a list that head office signed for this website, as an answer to this
/// question, counts.
fn read(home: &Home, ask: &str, answer: &[u8]) -> Result<List, Trouble> {
    let strange = || {
        Trouble::Said(
            "The answer did not come from the head office of this website. Nothing was changed."
                .into(),
        )
    };
    let answer: Answer = serde_json::from_slice(answer).map_err(|_| strange())?;
    let text = &answer.list;
    if !sign::is_signed(&home.public_key, sign::Says::List, text, &answer.signature) {
        return Err(strange());
    }
    let raw: Value = serde_json::from_str(text).map_err(|_| strange())?;
    if raw["gesso"].as_u64().is_none_or(|n| n > u64::from(FORMAT)) {
        return Err(newer());
    }
    let list: List = serde_json::from_value(raw).map_err(|_| newer())?;
    if list.brand != home.brand_id || list.location != home.location_id || list.ask != ask {
        return Err(strange());
    }
    if list.seq <= home.seq {
        return Err(stale());
    }
    Ok(list)
}

#[cfg(test)]
pub(super) fn read_for_test(home: &Home, ask: &str, answer: &[u8]) -> Result<List, Trouble> {
    read(home, ask, answer)
}

fn newer() -> Trouble {
    Trouble::Said("Head office uses a newer version of Gesso. Update this website first.".into())
}

// ---- Fetching ------------------------------------------------------------

/// Get the texts and files that this server does not have yet.
async fn fetch(state: &AppState, home: &Home, token: &str, list: &List) -> Result<(), Trouble> {
    #[derive(Deserialize)]
    struct Objects {
        objects: BTreeMap<String, String>,
    }
    let hashes: BTreeSet<&str> = list.things.iter().map(|one| one.hash.as_str()).collect();
    let mut wanted: Vec<String> = sqlx::query_scalar(
        "SELECT value FROM json_each(?) WHERE value NOT IN (SELECT hash FROM brand_objects)",
    )
    .bind(serde_json::to_string(&hashes).map_err(DbError::from)?)
    .fetch_all(&state.pool)
    .await
    .map_err(DbError::from)?;
    let mut fresh = wanted.clone();
    while !wanted.is_empty() {
        let part = &wanted[..wanted.len().min(200)];
        let body = json!({ "hashes": part });
        // Written as text within text, it can be twice as long.
        let max = 2 * (MAX_ANSWER + thing::MAX_THING);
        let answer = call(state, &home.address, "objects", Some(token), &body, max).await?;
        let got: Objects = serde_json::from_slice(&answer)
            .map_err(|_| Trouble::Said("The answer of head office cannot be read.".into()))?;
        let before = wanted.len();
        let mut tx = crate::host::switch::turn(state).await?;
        for (hash, body) in &got.objects {
            if gesso_db::brand::office::hash(body) != *hash {
                return Err(Trouble::Said(
                    "Something was changed on the way from head office. Nothing was taken over."
                        .into(),
                ));
            }
            write_down_in(&mut tx, body).await?;
        }
        tx.commit().await.map_err(DbError::from)?;
        wanted.retain(|hash| !got.objects.contains_key(hash));
        if wanted.len() == before {
            return Err(Trouble::Said(
                "Head office changed something at the same moment.".into(),
            ));
        }
    }
    // A run that was cut off has the texts, but maybe not their files.
    if home.tries > 0 || home.list_json.is_none() {
        fresh = hashes.into_iter().map(str::to_owned).collect();
    }
    let mut files: BTreeMap<String, (thing::File, String)> = BTreeMap::new();
    for hash in fresh {
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        let body = body_in(&mut conn, &hash).await?.unwrap_or_default();
        // What this version cannot read is reported when it is stored.
        let Ok(written) = serde_json::from_str::<Written>(&body) else {
            continue;
        };
        for file in written.files {
            if gesso_db::media::get_in(&mut conn, &file.id)
                .await?
                .is_none()
            {
                files.insert(file.id.clone(), (file, hash.clone()));
            }
        }
    }
    for (file, of) in files.into_values() {
        fetch_file(state, home, token, &file, &of).await?;
    }
    Ok(())
}

/// The bytes go to a file as they arrive, and through the same checks as an
/// upload.
async fn fetch_file(
    state: &AppState,
    home: &Home,
    token: &str,
    file: &thing::File,
    of: &str,
) -> Result<(), Trouble> {
    let broken = |e: std::io::Error| {
        tracing::error!(error = %e, "file from head office");
        Trouble::Said("A file of head office could not be stored.".into())
    };
    let body = json!({ "id": file.id, "of": of });
    let answer = open(state, &home.address, "file", Some(token), &body).await?;
    let mut answer = answer.up_to(state.media.limits.largest());
    if answer.status != 200 {
        return Err(Trouble::Said(format!(
            "Head office does not have the file \"{}\" any more.",
            file.name
        )));
    }
    let (sum, signature) = {
        let head = |name: &str| answer.header(name).unwrap_or_default().to_owned();
        (head(SUM), head(SIGNATURE))
    };
    let text = format!("{}\n{sum}", file.id);
    if !sign::is_signed(&home.public_key, sign::Says::File, &text, &signature) {
        return Err(Trouble::Said(
            "A file did not come from head office.".into(),
        ));
    }
    let (spool, mut to) = media::create_spool(&state.media.spool_dir)
        .await
        .map_err(broken)?;
    while let Some(piece) = answer
        .next()
        .await
        .map_err(|why| silent(&home.address, &why))?
    {
        to.write_all(&piece).await.map_err(broken)?;
    }
    to.flush().await.map_err(broken)?;
    drop(to);
    let ids = (file.id.as_str(), sum.as_str());
    let done = media::ingest_known(state, spool.path(), ids, (&file.name, &file.alt)).await;
    let done = done.map_err(|why| {
        let why = crate::http::ApiError::from(why);
        Trouble::Said(format!(
            "The file \"{}\" cannot be used here. {}",
            file.name,
            why.message()
        ))
    })?;
    let stored = async {
        if let Some(row) = done.new_row() {
            let mut tx = crate::host::switch::turn(state).await?;
            gesso_db::media::insert_in(&mut tx, &row).await?;
            tx.commit().await.map_err(DbError::from)?;
        }
        Ok::<_, DbError>(())
    }
    .await;
    media::end_ingested(state, vec![done], stored.is_ok()).await;
    Ok(stored?)
}

pub(super) const SUM: &str = "gesso-sum";
pub(super) const SIGNATURE: &str = "gesso-signature";

// ---- Putting it in place -------------------------------------------------

/// Everything of a list, in one transaction. Returns when visitors saw it.
async fn put_in_place(
    state: &AppState,
    home: &Home,
    list: &List,
    lists: [Option<&str>; 3],
    began: Option<i64>,
) -> Result<i64, Trouble> {
    let site = home.site_id.as_str();
    let font = {
        let look = list.things.iter().find(|one| one.kind == "look");
        let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
        let shared = match look {
            Some(look) => look_of(body_in(&mut conn, &look.hash).await?),
            None => None,
        };
        drop(conn);
        match shared {
            Some(shared) => appearance::fetch_font(state, &shared).await,
            None => None,
        }
    };
    let mut tx = crate::host::switch::turn(state).await?;
    home::applying_in(&mut tx, site, true).await?;
    let mut work = Work {
        site,
        had: in_place(home).map_or(1, |old| old.news.max(1)),
        list,
        font,
        kept: home::kept_in(&mut tx, site)
            .await?
            .into_iter()
            .map(|kept| (kept.id.clone(), kept))
            .collect(),
        done: 0,
        gone: Vec::new(),
    };
    work.all_in(&mut tx).await?;
    work.agreed_in(&mut tx).await?;
    home::applying_in(&mut tx, site, false).await?;
    if let Some(began) = began {
        if !home::read_in(&mut tx, site, list.seq, &list.name, began).await? {
            return Err(stale());
        }
    }
    home::lists_in(&mut tx, site, lists).await?;
    tidy_objects_in(&mut tx).await?;
    if work.done > 0 {
        let detail = format!("{}: {}", list.name, work.done);
        let event = "brand.taken_over";
        audit::record(&mut *tx, event, None, Some(site), None, Some(&detail)).await?;
    }
    let owed = publish::owe_if(state, work.done > 0);
    tx.commit().await.map_err(DbError::from)?;
    owed.pay().await;
    Ok(gesso_db::now_ms())
}

fn look_of(body: Option<String>) -> Option<Map<String, Value>> {
    match serde_json::from_str::<Written>(&body?).ok()?.what {
        What::Look { document } => Some(document),
        _ => None,
    }
}

/// What to say about something that this website has and head office sends.
const CHANGED_SINCE: &str = "This website changed it after head office stopped sharing it. Use the version of head office, or keep yours.";
const FROM_BEFORE: &str = "This website has another version of it from before. Use the version of head office, or keep yours.";

/// Whether single parts of the look are free, and not all of it.
fn is_partly(kept: &Kept) -> bool {
    kept.kind == "look" && kept.sharing == Sharing::Fixed
}

/// See [`Work::stands_in`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stands {
    /// Nothing, or what head office had put there.
    Ours,
    /// Nobody knows where it is from, and it says the same.
    Adopted,
    /// Head office had put it there, and somebody here changed it since.
    Theirs,
    /// Nobody knows where it is from.
    Unknown,
}

struct Work<'a> {
    site: &'a str,
    /// Number of the news that were in place before.
    had: i64,
    list: &'a List,
    font: Option<Value>,
    kept: BTreeMap<String, Kept>,
    /// Things that changed here.
    done: usize,
    /// Addresses that are empty now, and the content type they were of.
    gone: Vec<(String, Option<String>)>,
}

impl Work<'_> {
    async fn all_in(&mut self, conn: &mut SqliteConnection) -> Result<(), Trouble> {
        self.languages_in(conn).await?;
        let wanted: BTreeSet<&str> = self.list.things.iter().map(|one| one.id.as_str()).collect();
        let mut leaving: Vec<Kept> = self
            .kept
            .values()
            .filter(|kept| !kept.off && !wanted.contains(&*kept.id))
            .cloned()
            .collect();
        // Entries and pages make room for new ones. What carries others goes
        // when those are gone.
        leaving.sort_by_key(|kept| std::cmp::Reverse(thing::order(&kept.kind)));
        let (pages, rest): (Vec<Kept>, Vec<Kept>) = leaving
            .into_iter()
            .partition(|kept| matches!(&*kept.kind, "entry" | "page"));
        for kept in pages {
            self.leave_in(conn, kept).await?;
        }
        let mut todo: Vec<&Listed> = self.list.things.iter().collect();
        todo.sort_by_key(|one| thing::order(&one.kind));
        // Things can need one another in any order: what cannot be stored yet
        // is tried again after the others.
        let mut entries = false;
        for last in [false, false, true] {
            let mut failed = Vec::new();
            for one in todo {
                sqlx::query("SAVEPOINT thing")
                    .execute(&mut *conn)
                    .await
                    .map_err(DbError::from)?;
                let done = self.one_in(conn, one).await;
                let end = match &done {
                    Ok(_) => "RELEASE thing",
                    Err(_) => "ROLLBACK TO thing; RELEASE thing",
                };
                sqlx::raw_sql(end)
                    .execute(&mut *conn)
                    .await
                    .map_err(DbError::from)?;
                match done {
                    Ok(Some(kept)) => {
                        entries |= kept.kind == "entry";
                        home::keep_in(conn, self.site, &kept).await?;
                        self.kept.insert(kept.id.clone(), kept);
                    }
                    Ok(None) => {}
                    Err(Trouble::Db(
                        error @ (DbError::Sqlx(_) | DbError::Busy | DbError::Shut),
                    )) => {
                        return Err(error.into());
                    }
                    Err(trouble) if last => self.failed_in(conn, one, &trouble).await?,
                    Err(_) => failed.push(one),
                }
            }
            todo = failed;
        }
        if entries {
            home::put_in_order_in(conn, self.site).await?;
        }
        for kept in rest {
            self.leave_in(conn, kept).await?;
        }
        for (path, of) in std::mem::take(&mut self.gone) {
            self.lead_on_in(conn, &path, of.as_deref()).await?;
        }
        Ok(())
    }

    async fn agreed_in(&mut self, conn: &mut SqliteConnection) -> Result<(), DbError> {
        for id in agreed_in(conn, self.site, self.list).await? {
            thing::put_online(conn, &Target::page(&id)).await?;
            self.done += 1;
        }
        Ok(())
    }

    /// What is there stays, and head office and the location see why.
    async fn failed_in(
        &mut self,
        conn: &mut SqliteConnection,
        one: &Listed,
        trouble: &Trouble,
    ) -> Result<(), Trouble> {
        let mut kept = self.kept.remove(&one.id).unwrap_or_else(|| Kept {
            id: one.id.clone(),
            kind: one.kind.clone(),
            off: true,
            ..Kept::default()
        });
        kept.trouble = Some(trouble.text());
        // It counts as not done, so the next list tries again.
        home::keep_in(conn, self.site, &kept).await?;
        self.kept.insert(kept.id.clone(), kept);
        Ok(())
    }

    /// One thing. `None` when it is as it should be.
    ///
    /// What somebody here wrote stays theirs when head office allows less than
    /// before, until a change says that it replaces that.
    async fn one_in(
        &mut self,
        conn: &mut SqliteConnection,
        one: &Listed,
    ) -> Result<Option<Kept>, Trouble> {
        let site = self.site;
        let was = self.kept.get(&one.id).cloned();
        let yields = was.as_ref().is_some_and(|kept| kept.yields);
        // A row without a hash only says that it could not be stored.
        let known = was.filter(|kept| !kept.hash.is_empty());
        let there = known.clone().filter(|kept| !kept.off);
        let mut kept = Kept {
            id: one.id.clone(),
            kind: one.kind.clone(),
            hash: one.hash.clone(),
            sharing: one.sharing,
            adds: one.rules.adds,
            asks: one.rules.approve && one.sharing != Sharing::Fixed,
            blocks: one
                .rules
                .blocks
                .clone()
                .filter(|_| one.sharing == Sharing::Own),
            ..Kept::default()
        };
        let held = match &there {
            Some(there) if !yields => self.held_in(conn, one, there).await?,
            _ => Vec::new(),
        };
        if let Some(there) = &there {
            let own = self.own_of_in(conn, there).await?;
            let theirs = !yields && own > 0 && one.replaces.max(one.narrows) <= own;
            if theirs && one.sharing == Sharing::Fixed {
                kept.sharing = there.sharing;
                kept.asks = there.asks;
                kept.blocks.clone_from(&there.blocks);
            }
            let filled = there.filled.lines().filter_map(|line| line.split_once('='));
            let filled = filled.map(|(key, _)| (key, self.list.values.get(key)));
            let filled = filled
                .map(|(key, value)| said(key, value))
                .collect::<Vec<_>>();
            let ruled = (there.sharing, there.adds, there.asks, &there.blocks)
                == (kept.sharing, kept.adds, kept.asks, &kept.blocks)
                && (one.kind != "entry" && one.kind != "look"
                    || there.fixed == self.fixed_in(conn, one, &held).await?);
            let counts = one.kind == "entry" || is_partly(there);
            let settled = one.replaces.max(one.narrows) <= there.own || (there.own == 0 && !counts);
            if ruled
                && settled
                && there.trouble.is_none()
                && there.hash == one.hash
                && filled.join("\n") == there.filled
            {
                return Ok(None);
            }
            if one.kind != "entry" && !yields && (one.sharing == Sharing::Own || theirs) {
                // What is written here stays. Only what is allowed changes.
                kept.hash.clone_from(&there.hash);
                kept.filled.clone_from(&there.filled);
                kept.print.clone_from(&there.print);
                kept.own = if one.sharing == Sharing::Own { 0 } else { own };
                return Ok(Some(kept));
            }
        }
        let mut written = self.written_in(conn, one).await?;
        self.done += 1;
        let fields = match &written.what {
            What::Entry { of, .. } => collections::list_fields_on(conn, of).await?,
            _ => Vec::new(),
        };
        let names = thing::own_names_in(conn, site, &written).await?;
        let mut values = self.list.values.clone();
        values.retain(|key, _| !names.contains(key));
        let filled = thing::fill(&mut written, &values, &fields);
        if !filled.missing.is_empty() {
            let keys: Vec<String> = filled
                .missing
                .iter()
                .map(|key| format!("{{{key}}}"))
                .collect();
            return Err(Trouble::Said(format!(
                "A value of this location is missing: {}.",
                keys.join(", ")
            )));
        }
        kept.filled = filled.by;
        kept.fixed = self.fixed_in(conn, one, &held).await?;
        if let What::Look { document } = &written.what {
            let before = known.as_ref();
            let theirs: Vec<String> = before
                .and_then(|kept| serde_json::from_str(kept.kept_json.as_deref()?).ok())
                .unwrap_or_default();
            let was = before.map_or(0, |kept| kept.own);
            let mut free = one.rules.fields.clone();
            free.extend(held);
            if (one.replaces > was && before.is_some()) || yields {
                free.clear();
            }
            let rules = (&*free, &*theirs);
            let hrefs =
                appearance::take_over_in(conn, site, document, rules, self.font.as_ref()).await?;
            kept.kept_json = serde_json::to_string(&hrefs).ok();
            if one.sharing == Sharing::Fixed {
                kept.own = one.replaces.max(one.narrows).max(was);
            } else {
                kept.print = print_in(conn, site, &one.kind, &one.id).await?;
            }
            return Ok(Some(kept));
        }
        let known = match self.stands_in(conn, one, known.as_ref(), &written).await? {
            _ if yields => true,
            Stands::Ours => known.is_some(),
            Stands::Adopted => true,
            // It is on again, and what was written meanwhile stays.
            Stands::Theirs if !matches!(&*one.kind, "type" | "entry") => {
                kept.sharing = match one.sharing {
                    Sharing::Fixed => Sharing::Free,
                    other => other,
                };
                kept.own = match one.sharing {
                    Sharing::Own => 0,
                    _ => self.had,
                };
                return Ok(Some(kept));
            }
            Stands::Theirs => return Err(Trouble::Said(CHANGED_SINCE.into())),
            Stands::Unknown => return Err(Trouble::Said(FROM_BEFORE.into())),
        };
        let before = self.kept.get(&one.id).filter(|kept| !kept.hash.is_empty());
        if let What::Entry { data, .. } = &mut written.what {
            let was = before.map_or(0, |kept| kept.own);
            let same = before.filter(|_| !yields && (one.replaces <= was || one.replaces == 0));
            kept.own = one.replaces.max(one.narrows).max(was);
            let mut own = match same {
                Some(kept) => own_values_in(conn, kept).await?,
                None => Map::new(),
            };
            if there.is_some() {
                own.retain(|key, _| one.rules.fields.contains(key) || held.contains(key));
            }
            let free = one.rules.fields.iter().chain(&held);
            let theirs: Map<String, Value> = free
                .map(|key| (key.clone(), data.get(key).cloned().unwrap_or(Value::Null)))
                .collect();
            for (key, value) in &own {
                if theirs.contains_key(key) {
                    data.insert(key.clone(), value.clone());
                }
            }
            kept.kept_json = serde_json::to_string(&json!({ "theirs": theirs, "own": own })).ok();
        }
        let lang = written
            .says
            .as_ref()
            .map(|says: &Translation| says.lang.clone());
        let target = thing::store_in(conn, site, written, known)
            .await
            .map_err(|why| match (why, lang) {
                (Trouble::Db(DbError::ForeignKey | DbError::NotFound), Some(lang)) => {
                    Trouble::Said(format!(
                        "The original of this translation ({lang}) is not here."
                    ))
                }
                (why, _) => why,
            })?;
        if let Some(target) = &target {
            thing::put_online(conn, target).await?;
        }
        if one.sharing != Sharing::Fixed {
            kept.print = print_in(conn, site, &one.kind, &one.id).await?;
        }
        Ok(Some(kept))
    }

    async fn written_in(
        &self,
        conn: &mut SqliteConnection,
        one: &Listed,
    ) -> Result<Written, Trouble> {
        let body = body_in(conn, &one.hash).await?;
        let body = body.ok_or_else(|| Trouble::Said("It did not arrive.".into()))?;
        let raw: Value = serde_json::from_str(&body).map_err(|_| newer())?;
        if raw["gesso"].as_u64().is_none_or(|n| n > u64::from(FORMAT)) {
            return Err(newer());
        }
        let written: Written = serde_json::from_value(raw).map_err(|_| newer())?;
        if written.id != one.id || written.what.kind() != one.kind {
            return Err(Trouble::Said("It is not what the list says.".into()));
        }
        Ok(written)
    }

    /// Fields of an entry, or parts of the look, that stay as head office has
    /// them.
    async fn fixed_in(
        &self,
        conn: &mut SqliteConnection,
        one: &Listed,
        held: &[String],
    ) -> Result<Vec<String>, Trouble> {
        let all: Vec<String> = match one.kind.as_str() {
            "look" => appearance::SHARED
                .iter()
                .map(|key| (*key).to_owned())
                .collect(),
            "entry" => {
                let written = self.written_in(conn, one).await?;
                let What::Entry { of, .. } = written.what else {
                    return Ok(Vec::new());
                };
                let fields: Vec<Field> = collections::list_fields_on(conn, &of).await?;
                fields.into_iter().map(|field| field.key).collect()
            }
            _ => Vec::new(),
        };
        let free = &one.rules.fields;
        let fixed = |key: &String| !free.contains(key) && !held.contains(key);
        Ok(all.into_iter().filter(fixed).collect())
    }

    /// Fields of an entry, or parts of the look, that were free and in which
    /// something of this website stands that no change has replaced yet.
    async fn held_in(
        &self,
        conn: &mut SqliteConnection,
        one: &Listed,
        there: &Kept,
    ) -> Result<Vec<String>, Trouble> {
        if one.replaces.max(one.narrows) > there.own {
            return Ok(Vec::new());
        }
        let own: Vec<String> = match one.kind.as_str() {
            "entry" => {
                let own = own_values_in(conn, there).await?;
                own.into_iter().map(|(key, _)| key).collect()
            }
            "look" if is_partly(there) => own_parts_in(conn, self.site, there).await?,
            _ => Vec::new(),
        };
        let free = &one.rules.fields;
        Ok(own.into_iter().filter(|key| !free.contains(key)).collect())
    }

    /// The number of the news with which this website had a version of its own.
    /// 0 when it has none.
    async fn own_of_in(&self, conn: &mut SqliteConnection, there: &Kept) -> Result<i64, DbError> {
        if there.kind == "entry" || is_partly(there) {
            return Ok(0);
        }
        let place = there.own == 0 && there.sharing == Sharing::Own;
        if place && print_in(conn, self.site, &there.kind, &there.id).await? != there.print {
            return Ok(self.had);
        }
        Ok(there.own)
    }

    /// What is here in the place of something that this website does not have
    /// from head office at the moment.
    async fn stands_in(
        &self,
        conn: &mut SqliteConnection,
        one: &Listed,
        known: Option<&Kept>,
        written: &Written,
    ) -> Result<Stands, DbError> {
        if known.is_some_and(|known| !known.off) {
            return Ok(Stands::Ours);
        }
        let now = thing::any_in(conn, self.site, &one.kind, &one.id).await?;
        let Some(known) = known else {
            return Ok(match now {
                Some(now) if print_of(now.clone())? == print_of(written.clone())? => {
                    Stands::Adopted
                }
                Some(_) => Stands::Unknown,
                None if thing::is_trashed_in(conn, self.site, &one.id).await? => Stands::Unknown,
                None => Stands::Ours,
            });
        };
        let Some(now) = now.filter(|_| one.replaces.max(one.narrows) <= self.had) else {
            return Ok(Stands::Ours);
        };
        Ok(match known.own > 0 || print_of(now)? != known.print {
            true => Stands::Theirs,
            false => Stands::Ours,
        })
    }

    /// Something that this location does not have any more. What it wrote
    /// itself, and what something of it still shows, stays and is its own.
    async fn leave_in(
        &mut self,
        conn: &mut SqliteConnection,
        mut kept: Kept,
    ) -> Result<(), Trouble> {
        self.done += 1;
        let id = kept.id.clone();
        let own = kept.sharing != Sharing::Fixed
            && kept.kind != "entry"
            && (kept.own > 0 || print_in(conn, self.site, &kept.kind, &id).await? != kept.print);
        kept.own = match (own, kept.own) {
            (true, 0) => self.had,
            (true, had) => had,
            (false, _) => 0,
        };
        kept.print = print_in(conn, self.site, &kept.kind, &id).await?;
        match kept.kind.as_str() {
            _ if own => {}
            "entry" => {
                if let Some(item) = items::get_in(conn, &id).await? {
                    let of = collections::get_in(conn, &item.collection_id).await?;
                    let own = own_values_in(conn, &kept).await?;
                    kept.kept_json = serde_json::to_string(&json!({ "own": own })).ok();
                    items::trash_in(conn, &id).await?;
                    let path = of.as_ref().and_then(|of| of.path_of(&item.slug));
                    self.gone
                        .extend(path.map(|path| (path, of.map(|of| of.id))));
                }
            }
            "page" => {
                if let Some(page) = pages::get_in(conn, &id).await? {
                    pages::trash_in(conn, &id).await?;
                    self.gone.push((page.slug, None));
                }
            }
            "part" | "layout" => {
                // One that something of the location still shows stays, and
                // belongs to the location from now on.
                match pages::trash_in(conn, &id).await {
                    Ok(_) | Err(DbError::NotFound) => {}
                    Err(error @ (DbError::Sqlx(_) | DbError::Busy | DbError::Shut)) => {
                        return Err(error.into())
                    }
                    Err(_) => tracing::info!(id, "a shared part is in use and stays"),
                }
            }
            "type" => {
                let left: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM items i WHERE i.collection_id = ? AND i.deleted_at IS NULL",
                )
                .bind(&id)
                .fetch_one(&mut *conn)
                .await
                .map_err(DbError::from)?;
                let slug: Option<String> =
                    sqlx::query_scalar("SELECT slug FROM collections WHERE id = ?")
                        .bind(&id)
                        .fetch_optional(&mut *conn)
                        .await
                        .map_err(DbError::from)?;
                if let (0, Some(slug)) = (left, slug) {
                    let used = gesso_db::usage::Target::Collection {
                        site: self.site,
                        slug: &slug,
                    };
                    if gesso_db::usage::find(conn, used).await?.is_empty() {
                        collections::delete_in(conn, &id).await?;
                    }
                }
            }
            // Messages of a form belong to the location.
            _ => {}
        }
        kept.off = true;
        // One that is switched off can be asked for. It is no thing of the
        // location, like one that head office does not share any more.
        kept.released = !self.list.offered.iter().any(|one| one.id == id);
        kept.yields = false;
        kept.trouble = None;
        home::keep_in(conn, self.site, &kept).await?;
        self.kept.insert(id, kept);
        Ok(())
    }

    /// Whoever still has the address of something that is gone sees where the
    /// others of its kind are, or the front page.
    async fn lead_on_in(
        &self,
        conn: &mut SqliteConnection,
        path: &str,
        of: Option<&str>,
    ) -> Result<(), DbError> {
        let of: Option<Collection> = match of {
            Some(of) => collections::get_in(conn, of).await?,
            None => None,
        };
        let live: Vec<(String, String, String)> = sqlx::query_as(
            "SELECT id, published_slug, iif(instr(published_tree_json, ?2), 'y', 'n') FROM pages
             WHERE site_id = ?1 AND page_kind = 'page' AND published_at IS NOT NULL
               AND deleted_at IS NULL ORDER BY length(published_slug), id",
        )
        .bind(self.site)
        .bind(
            of.as_ref()
                .map_or("\u{1}".into(), |of| format!("\"{}\"", of.slug)),
        )
        .fetch_all(&mut *conn)
        .await?;
        if live.iter().any(|(_, slug, _)| slug == path) {
            return Ok(());
        }
        let route = of.as_ref().and_then(|of| of.route.as_deref());
        let list = live
            .iter()
            .find(|(_, slug, _)| Some(slug.as_str()) == route);
        let list = list.or_else(|| live.iter().find(|(.., shows)| shows == "y"));
        let to = list.or_else(|| live.iter().find(|(_, slug, _)| slug.is_empty()));
        if let Some((id, ..)) = to {
            redirects::add_in(conn, self.site, path, &Target::page(id)).await?;
        }
        Ok(())
    }

    /// The languages of the brand are those of its locations. More of them can
    /// be added, and the main one only while there is nothing written yet.
    async fn languages_in(&mut self, conn: &mut SqliteConnection) -> Result<(), Trouble> {
        let site = sites::get_in(conn, self.site).await?;
        let mut site = site.ok_or(DbError::NotFound)?;
        let have = Languages::of(&site.settings);
        let mut next = site.settings.clone();
        let list = self.list;
        if have.main() != list.main_language {
            let own: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pages WHERE site_id = ? AND page_kind = 'page'
                 AND deleted_at IS NULL AND id NOT IN (SELECT id FROM brand_kept)",
            )
            .bind(self.site)
            .fetch_one(&mut *conn)
            .await
            .map_err(DbError::from)?;
            if own > 0 && !have.all().any(|lang| lang == list.main_language) {
                return Err(Trouble::Said(format!(
                    "The pages of head office are in another language ({}). Set it under Settings, Languages first.",
                    list.main_language
                )));
            }
            if own == 0 {
                next.insert(MAIN_KEY.into(), json!(list.main_language));
            }
        }
        let main = Languages::of(&next).main().to_owned();
        let mut more: Vec<&str> = have.more().iter().map(String::as_str).collect();
        let theirs = list.languages.iter().map(String::as_str);
        more.extend(theirs.filter(|lang| !have.more().iter().any(|have| have == lang)));
        more.retain(|lang| *lang != main);
        if !more.is_empty() || have.several() {
            next.insert(MORE_KEY.into(), json!(more));
        }
        if next != site.settings {
            site.settings = next;
            sqlx::query("UPDATE sites SET settings_json = ? WHERE id = ?")
                .bind(serde_json::to_string(&site.settings).map_err(DbError::from)?)
                .bind(self.site)
                .execute(&mut *conn)
                .await
                .map_err(DbError::from)?;
            self.done += 1;
        }
        Ok(())
    }
}

/// Drafts of this location that head office read and agreed to, and that are not
/// online yet.
async fn agreed_in(
    conn: &mut SqliteConnection,
    site: &str,
    list: &List,
) -> Result<Vec<String>, DbError> {
    let mut all = Vec::new();
    for kept in home::kept_in(conn, site).await? {
        let agreed = list.approved.get(&kept.id);
        let Some(agreed) = agreed.filter(|_| kept.asks && !kept.off) else {
            continue;
        };
        let draft = thing::page_in(conn, site, &kept.id).await?;
        let live = thing::live_in(conn, site, &kept.id).await?;
        let hash = |written: Option<Written>| {
            let text = written.map(|written| serde_json::to_string(&written));
            text.transpose()
                .map(|text| text.map(|text| gesso_db::brand::office::hash(&text)))
        };
        let draft = hash(draft)?;
        if draft.as_ref() == Some(agreed) && hash(live)? != draft {
            all.push(kept.id);
        }
    }
    Ok(all)
}

fn said(key: &str, value: Option<&String>) -> String {
    format!("{key}={}", value.map_or("", |value| value))
}

/// The values of free fields that are other than those of head office.
async fn own_values_in(
    conn: &mut SqliteConnection,
    kept: &Kept,
) -> Result<Map<String, Value>, Trouble> {
    let all: Value =
        serde_json::from_str(kept.kept_json.as_deref().unwrap_or("{}")).map_err(DbError::from)?;
    let item = match kept.off {
        true => None,
        false => items::get_in(conn, &kept.id).await?,
    };
    let (Some(item), Some(theirs)) = (item, all["theirs"].as_object()) else {
        return Ok(all["own"].as_object().cloned().unwrap_or_default());
    };
    let now = theirs.iter().map(|(key, was)| {
        let now = item.data.get(key).cloned().unwrap_or(Value::Null);
        (key.clone(), was, now)
    });
    Ok(now
        .filter(|(_, was, now)| *was != now)
        .map(|(key, _, now)| (key, now))
        .collect())
}

/// Parts of the look that are not as head office has them.
async fn own_parts_in(
    conn: &mut SqliteConnection,
    site: &str,
    kept: &Kept,
) -> Result<Vec<String>, DbError> {
    let body = body_in(conn, &kept.hash).await?.unwrap_or_default();
    let Ok(mut written) = serde_json::from_str::<Written>(&body) else {
        return Ok(Vec::new());
    };
    let filled = kept.filled.lines().filter_map(|line| line.split_once('='));
    let filled = filled.map(|(key, value)| (key.to_owned(), value.to_owned()));
    thing::fill(&mut written, &filled.collect(), &[]);
    let What::Look { document } = &written.what else {
        return Ok(Vec::new());
    };
    let own = appearance::own_parts_in(conn, site, document).await?;
    Ok(own
        .into_iter()
        .filter(|key| !kept.fixed.contains(key))
        .collect())
}

/// How a thing is stored here, to see whether somebody changed it since.
async fn print_in(
    conn: &mut SqliteConnection,
    site: &str,
    kind: &str,
    id: &str,
) -> Result<String, DbError> {
    match thing::any_in(conn, site, kind, id).await? {
        Some(written) => print_of(written),
        None => Ok(String::new()),
    }
}

fn print_of(mut written: Written) -> Result<String, DbError> {
    written.files.clear();
    let text = serde_json::to_string(&written)?;
    Ok(gesso_db::brand::office::hash(&text))
}

/// Find the free things that somebody here changed. They are kept from now on.
async fn note_own_in(conn: &mut SqliteConnection, site: &str, news: i64) -> Result<(), DbError> {
    for mut kept in home::kept_in(conn, site).await? {
        let free = kept.sharing == Sharing::Free && !kept.off && kept.kind != "entry";
        let free = free && !kept.yields;
        if free && kept.own == 0 && print_in(conn, site, &kept.kind, &kept.id).await? != kept.print
        {
            kept.own = news;
            home::keep_in(conn, site, &kept).await?;
        }
    }
    Ok(())
}

// ---- Telling head office -------------------------------------------------

async fn report_in(
    conn: &mut SqliteConnection,
    home: &Home,
    live: Option<(i64, i64)>,
) -> Result<Report, Trouble> {
    let mut report = Report {
        waits: home.waiting_json.is_some(),
        live_at: live.map(|(at, _)| at),
        took_ms: live.map(|(_, took)| took),
        ..Report::default()
    };
    for kept in home::kept_in(conn, &home.site_id).await? {
        let own = match kept.kind.as_str() {
            _ if kept.off => false,
            "entry" => !own_values_in(conn, &kept).await?.is_empty(),
            "look" if is_partly(&kept) => {
                !own_parts_in(conn, &home.site_id, &kept).await?.is_empty()
            }
            _ => kept.own > 0,
        };
        if own {
            report.own.push(kept.id.clone());
        }
        if let Some(why) = kept.trouble {
            report.troubles.push((kept.id, why));
        }
    }
    Ok(report)
}

/// What this location put into the places that are its own: each place, its
/// title and how it is written down.
pub(super) async fn additions_in(
    conn: &mut SqliteConnection,
    site: &str,
) -> Result<BTreeMap<String, (String, String)>, DbError> {
    let mut all = BTreeMap::new();
    for kept in home::kept_in(conn, site).await? {
        if kept.sharing != Sharing::Own || kept.off {
            continue;
        }
        let Some(written) = thing::live_in(conn, site, &kept.id).await? else {
            continue;
        };
        let body = serde_json::to_string(&written)?;
        let title = written.title.clone();
        // What head office put there to begin with is nothing of this location.
        if print_of(written)? != kept.print {
            all.insert(kept.id, (title, body));
        }
    }
    Ok(all)
}

/// Say what is in place. If that does not arrive, the next question says it.
async fn tell(
    state: &AppState,
    home: &Home,
    token: &str,
    live: Option<(i64, i64)>,
) -> Result<(), Trouble> {
    let mut conn = state.pool.acquire().await.map_err(DbError::from)?;
    let Some(home) = home::get_in(&mut conn, &home.site_id).await? else {
        return Ok(());
    };
    let list = in_place(&home);
    let mut report = report_in(&mut conn, &home, live).await?;
    // Of no thing: nothing at all could be taken over.
    let whole = home.trouble.clone().map(|why| (String::new(), why));
    report.troubles.extend(whole);
    let additions = additions_in(&mut conn, &home.site_id).await?;
    drop(conn);
    let list = list.as_ref();
    let hashes: HashMap<&str, String> = additions
        .iter()
        .map(|(id, (_, body))| (id.as_str(), gesso_db::brand::office::hash(body)))
        .collect();
    let had = list.map(|list| &list.added);
    let news = had.is_none_or(|had| {
        had.len() != hashes.len() || had.iter().any(|(id, hash)| hashes.get(&**id) != Some(hash))
    });
    let additions: Vec<_> = additions
        .iter()
        .map(|(id, (title, body))| json!([id, title, body]))
        .collect();
    let body = json!({
        "hasNews": list.map_or(0, |list| list.news),
        "report": report,
        "additions": news.then_some(additions),
    });
    let told = call(state, &home.address, "tell", Some(token), &body, 4096).await;
    if let Err(why) = told {
        tracing::info!(why = %why.text(), "head office did not hear what is in place");
    }
    Ok(())
}

// ---- Back, and out -------------------------------------------------------

/// Put the list before this one in place again. The one that was there waits
/// for a click.
pub(super) async fn back(state: &AppState, site: &str) -> Result<(), Trouble> {
    let _one = ONE.lock().await;
    let home = look_in(state, site).await?.ok_or(DbError::NotFound)?;
    let before = home.before_json.as_deref();
    let list: List = before
        .and_then(|text| serde_json::from_str(text).ok())
        .ok_or_else(|| Trouble::Said("There is nothing to go back to.".into()))?;
    let lists = [before, home.list_json.as_deref(), None];
    put_in_place(state, &home, &list, lists, None).await?;
    let secret = state.secret.as_ref();
    let token = zeroize::Zeroizing::new(unseal(secret, site, &home.sealed_token)?);
    tell(state, &home, &token, None).await
}

/// Use the version of head office again for one thing.
pub(super) async fn theirs_in(
    conn: &mut SqliteConnection,
    site: &str,
    id: &str,
) -> Result<(), DbError> {
    let all = home::kept_in(conn, site).await?;
    let mut kept = all
        .into_iter()
        .find(|kept| kept.id == id)
        .ok_or(DbError::NotFound)?;
    kept.own = 0;
    kept.yields = true;
    kept.kept_json = kept.kept_json.filter(|_| kept.kind == "look");
    // Not what the list says, so it is stored anew.
    kept.trouble = Some("It is being exchanged.".into());
    home::keep_in(conn, site, &kept).await
}
