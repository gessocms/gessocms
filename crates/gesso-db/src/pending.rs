//! Whose text a draft holds that visitors do not see yet, and which drafts came
//! from an agent and were not read by a person.
//!
//! The authors belong to the text, not to the writes. `text_authors` keeps for
//! every place of a draft who wrote what it said there. Whatever brings a text
//! back, an undo, a restored version or the old one on the site, brings its
//! authors back with it, and a text that is gone takes them along.
//!
//! `draft_editors` cannot answer this: an approval empties it.

use crate::revisions::Author;
use crate::targets::Doc;
use crate::{now_ms, standing, DbError};
use gesso_core::changes::{editor_page_tree, extras_into_seo, Node, NodeExtras};
use gesso_core::content::{Item, Page, Target};
use gesso_core::merge::{self, Places, BLOCK};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;
use std::collections::{BTreeSet, HashMap, HashSet};

/// Changes of one person or agent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Who {
    /// Empty for an agent on its own.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub user_id: String,
    /// Name of the agent. Empty when a person wrote or kept the change.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub agent: String,
    /// The suggestion or change set, if it was one.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub change_id: String,
    /// Saves that something is left of.
    pub edits: i64,
    pub at: i64,
}

impl Who {
    fn is(&self, other: &Self) -> bool {
        (&self.user_id, &self.agent, &self.change_id)
            == (&other.user_id, &other.agent, &other.change_id)
    }
}

pub(crate) fn parse(stored: Option<&str>) -> Result<Vec<Who>, DbError> {
    Ok(stored
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default())
}

/// Add `more` to a list. Says whether that changed it.
pub(crate) fn add(all: &mut Vec<Who>, more: Vec<Who>) -> bool {
    let changed = !more.is_empty();
    for who in more {
        match all.iter_mut().find(|known| known.is(&who)) {
            Some(known) => {
                known.edits += who.edits;
                known.at = known.at.max(who.at);
            }
            None => all.push(who),
        }
    }
    changed
}

/// One author of one text, and the revision that person wrote it in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Hand {
    #[serde(flatten)]
    who: Who,
    #[serde(default)]
    revision: i64,
    /// This person wrote what was here before, and visitors saw it. That counts
    /// again when an older version is back on the site.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    past: bool,
}

impl Hand {
    fn new(who: Who, revision: i64) -> Self {
        Self {
            who,
            revision,
            past: false,
        }
    }
}

/// Earlier authors kept with one text.
const MAX_PAST: usize = 20;

fn join(all: &mut Vec<Hand>, more: Vec<Hand>) {
    for hand in more {
        match all.iter_mut().find(|known| known.who.is(&hand.who)) {
            Some(known) if (known.past, hand.revision) > (hand.past, known.revision) => {
                *known = hand;
            }
            Some(_) => {}
            None => all.push(hand),
        }
    }
}

/// What a draft or a version says, place by place.
pub(crate) struct Text {
    pub node: Node,
    /// Name, address and settings of a page, which are not in its tree.
    beside: Places,
}

impl Text {
    pub fn of_page(page: &Page) -> Self {
        let mut beside = Places::new();
        let mut put = |field: String, says: String| {
            beside.insert((String::new(), field), says);
        };
        put("$title".into(), page.title.clone());
        put("$slug".into(), page.slug.clone());
        let mut seo = page.seo.clone();
        extras_into_seo(&mut seo, &NodeExtras::new());
        for (key, value) in seo {
            put(format!("$seo.{key}"), value.to_string());
        }
        Self {
            node: editor_page_tree(&page.id, &page.tree, &page.seo),
            beside,
        }
    }

    pub fn of_item(item: &Item) -> Self {
        Self {
            node: item.node(),
            beside: Places::new(),
        }
    }

    fn of(doc: &Doc) -> Self {
        match doc {
            Doc::Page(page) => Self::of_page(page),
            Doc::Item { item, .. } => Self::of_item(item),
        }
    }

    fn places(&self) -> Places {
        let mut all = merge::places(&self.node);
        all.extend(self.beside.clone());
        all
    }
}

type Place = (String, String);

/// Who made the draft. It counts until visitors see something of it.
const MADE: &str = "$made";
/// Whose text it is where nobody is noted for the place itself.
const REST: &str = "$rest";
/// Texts this short, like a colour, are chosen again without anybody bringing
/// them back or copying them.
const SHORT: usize = 40;
/// Texts older than this many saves are forgotten, unless the draft has them.
const REMEMBERED: i64 = 1000;

/// What the log calls a text. `None` is a place that is gone or empty.
fn mark(says: Option<&String>) -> i64 {
    let Some(says) = says else { return 0 };
    let hash = Sha256::digest(says.as_bytes());
    match i64::from_be_bytes(std::array::from_fn(|n| hash[n])) {
        0 => 1,
        text => text,
    }
}

/// Where two texts differ, seen from `now`: the place, and what it says now.
/// Of a block that is new or gone only the block itself.
fn differences<'a>(
    before: &'a Places,
    now: &'a Places,
) -> impl Iterator<Item = (&'a Place, Option<&'a String>)> {
    let has = |all: &Places, node: &str| {
        node.is_empty() || all.contains_key(&(node.to_owned(), BLOCK.to_owned()))
    };
    let changed = now.iter().filter(move |(place, says)| {
        before.get(*place) != Some(says) && (place.1 == BLOCK || has(before, &place.0))
    });
    let gone = before.iter().filter(move |(place, says)| {
        if now.contains_key(*place) {
            return false;
        }
        match place.1 == BLOCK {
            true => serde_json::from_str::<(String, Option<String>, String)>(says)
                .is_ok_and(|(parent, ..)| has(now, &parent)),
            false => has(now, &place.0),
        }
    });
    let changed = changed.map(|(place, says)| (place, Some(says)));
    changed.chain(gone.map(|(place, _)| (place, None)))
}

async fn noted_in(
    conn: &mut SqliteConnection,
    target: &Target,
    (node, field): (&str, &str),
    text: i64,
) -> Result<Option<(Vec<Hand>, bool)>, DbError> {
    let row: Option<(String, bool)> = sqlx::query_as(
        "SELECT who_json, seen FROM text_authors
         WHERE target_id = ? AND node = ? AND field = ? AND text = ?",
    )
    .bind(&target.id)
    .bind(node)
    .bind(field)
    .bind(text)
    .fetch_optional(conn)
    .await?;
    row.map(|(who, seen)| Ok((serde_json::from_str(&who)?, seen)))
        .transpose()
}

async fn put_in(
    conn: &mut SqliteConnection,
    target: &Target,
    (node, field): (&str, &str),
    text: i64,
    hands: &[Hand],
    revision: i64,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO text_authors (target_id, node, field, text, who_json, revision)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT DO UPDATE SET who_json = excluded.who_json, revision = excluded.revision,
             seen = 0",
    )
    .bind(&target.id)
    .bind(node)
    .bind(field)
    .bind(text)
    .bind(serde_json::to_string(hands)?)
    .bind(revision)
    .execute(conn)
    .await?;
    Ok(())
}

/// Note who made a new draft. Nobody for content that comes with the program.
pub(crate) async fn made_in(
    conn: &mut SqliteConnection,
    target: &Target,
    who: Vec<Who>,
) -> Result<(), DbError> {
    let hands: Vec<_> = who.into_iter().map(|who| Hand::new(who, 0)).collect();
    put_in(conn, target, ("", MADE), 0, &hands, 0).await
}

/// Note that `user` made a draft as the copy of one that holds text of `others`.
pub async fn made_with_in(
    conn: &mut SqliteConnection,
    target: &Target,
    user: &str,
    others: Vec<Who>,
) -> Result<(), DbError> {
    let own = Who {
        user_id: user.to_owned(),
        edits: 1,
        at: now_ms(),
        ..Who::default()
    };
    let mut all = vec![own];
    all.extend(
        others
            .into_iter()
            .filter(|who| who.user_id != user || !who.agent.is_empty()),
    );
    made_in(conn, target, all).await
}

/// [`made_in`] for one person.
pub async fn made_by_in(
    conn: &mut SqliteConnection,
    target: &Target,
    user: Option<&str>,
) -> Result<(), DbError> {
    let who = user.map(|user| Who {
        user_id: user.to_owned(),
        edits: 1,
        at: now_ms(),
        ..Who::default()
    });
    made_in(conn, target, who.into_iter().collect()).await
}

/// Whose text it is where the log says nothing: who wrote before the log began,
/// or who is named for the rest of a text that came back.
async fn rest_in(conn: &mut SqliteConnection, target: &Target) -> Result<Vec<Hand>, DbError> {
    if let Some((hands, _)) = noted_in(conn, target, ("", REST), 0).await? {
        return Ok(hands);
    }
    let rows: Vec<(String, i64, i64, i64)> = sqlx::query_as(
        // The log does not say who made an item. A draft of today does.
        "SELECT created_by, 1, created_at, 0 FROM items
         WHERE id = ?1 AND created_by IS NOT NULL AND published_at IS NULL
           AND NOT EXISTS (SELECT 1 FROM text_authors WHERE target_id = ?1 AND field = '$made')
         UNION ALL
         SELECT actor, count(*), max(at), max(revision) FROM edits
         WHERE target_id = ?1 AND actor IS NOT NULL
           AND at > coalesce((SELECT published_at FROM pages WHERE id = ?1),
                             (SELECT published_at FROM items WHERE id = ?1), 0)
           AND revision < coalesce((SELECT min(revision) FROM text_authors WHERE target_id = ?1),
                                   revision + 1)
         GROUP BY actor",
    )
    .bind(&target.id)
    .fetch_all(conn)
    .await?;
    let hands = rows.into_iter().map(|(user_id, edits, at, revision)| {
        let who = Who {
            user_id,
            edits,
            at,
            ..Who::default()
        };
        Hand::new(who, revision)
    });
    Ok(hands.collect())
}

/// Whose text `text` is when nobody is noted for it yet: that of whoever made
/// the draft. It is noted from now on. Nothing for a text that is known.
async fn first_in(
    conn: &mut SqliteConnection,
    target: &Target,
    (node, field): (&str, &str),
    text: i64,
) -> Result<Vec<Hand>, DbError> {
    if noted_in(conn, target, (node, field), text).await?.is_some() {
        return Ok(Vec::new());
    }
    let mut hands = rest_in(conn, target).await?;
    if let Some((made, _)) = noted_in(conn, target, ("", MADE), 0).await? {
        join(&mut hands, made);
    }
    if !hands.is_empty() {
        sqlx::query(
            "INSERT INTO text_authors (target_id, node, field, text, who_json, revision, seen)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, coalesce(
                 (SELECT published_at IS NOT NULL FROM pages WHERE id = ?1),
                 (SELECT published_at IS NOT NULL FROM items WHERE id = ?1), 0))",
        )
        .bind(&target.id)
        .bind(node)
        .bind(field)
        .bind(text)
        .bind(serde_json::to_string(&hands)?)
        .execute(conn)
        .await?;
    }
    Ok(hands)
}

/// Note whose text the draft holds after a write that made `revision`.
pub(crate) async fn note_in(
    conn: &mut SqliteConnection,
    target: &Target,
    (before, after): (&Text, &Text),
    revision: i64,
    by: &Author<'_>,
) -> Result<(), DbError> {
    let (old, new) = (before.places(), after.places());
    let at = now_ms();
    let mut own = Vec::new();
    if by.user.is_some() || by.agent.is_some() {
        let who = Who {
            user_id: by.user.unwrap_or_default().to_owned(),
            agent: by.agent.unwrap_or_default().to_owned(),
            change_id: by.suggestion.unwrap_or_default().to_owned(),
            edits: 1,
            at,
        };
        own.push(Hand::new(who, revision));
    }
    if let Some(also) = by.also.filter(|also| Some(*also) != by.user) {
        let who = Who {
            user_id: also.to_owned(),
            edits: 1,
            at,
            ..Who::default()
        };
        own.push(Hand::new(who, revision));
    }
    // Loaded only when somebody else wrote what was here.
    let mut live: Option<Option<Places>> = None;
    for (place, says) in differences(&old, &new) {
        let (node, field) = (place.0.as_str(), place.1.as_str());
        let text = mark(says);
        let mut hands = own.clone();
        let known = noted_in(conn, target, (node, field), text).await?;
        // What the draft said from the start is noted when it goes, so that it
        // is known when it comes back.
        let first = match old.get(place) {
            Some(was) => first_in(conn, target, (node, field), mark(Some(was))).await?,
            None => Vec::new(),
        };
        let returns = known.filter(|(_, seen)| {
            by.back.is_some() || !seen || says.is_some_and(|says| says.len() > SHORT)
        });
        if let Some((known, _)) = returns {
            join(&mut hands, known);
        } else if let Some(back) = by.back {
            join(&mut hands, back.iter().cloned().map(from_version).collect());
        } else {
            let mut theirs =
                match noted_in(conn, target, (node, field), mark(old.get(place))).await? {
                    Some((hands, _)) => hands,
                    None => first.clone(),
                };
            theirs.retain(|hand| !own.iter().any(|own| own.who.is(&hand.who)));
            if !theirs.is_empty() {
                if live.is_none() {
                    let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
                    let seen = doc.live_in(conn).await?;
                    live = Some(seen.map(|doc| Text::of(&doc).places()));
                }
                let seen = live.as_ref().and_then(Option::as_ref);
                if seen.and_then(|seen| seen.get(place)) == old.get(place) {
                    theirs.iter_mut().for_each(|hand| hand.past = true);
                }
                join(&mut hands, theirs);
                let past = hands.iter().filter(|hand| hand.past).count();
                if let Some(over) = past.checked_sub(MAX_PAST + 1) {
                    let mut old: Vec<i64> = (hands.iter().filter(|hand| hand.past))
                        .map(|hand| hand.who.at)
                        .collect();
                    old.sort_unstable();
                    hands.retain(|hand| !hand.past || hand.who.at > old[over]);
                }
            }
            if field == BLOCK && says.is_some() && !old.contains_key(place) {
                copied_in(conn, target, (node, &new), &own, revision).await?;
            }
        }
        put_in(conn, target, (node, field), text, &hands, revision).await?;
    }
    if revision % 100 == 0 {
        forget_in(conn, target, &new, revision).await?;
    }
    Ok(())
}

/// A name from the list of a version. It has no revision of its own.
fn from_version(who: Who) -> Hand {
    Hand::new(who, 0)
}

/// A new block may be the copy of one that somebody else wrote and nobody has
/// published, here or in another draft: that text is still theirs.
async fn copied_in(
    conn: &mut SqliteConnection,
    target: &Target,
    (node, new): (&str, &Places),
    own: &[Hand],
    revision: i64,
) -> Result<(), DbError> {
    let from = (node.to_owned(), String::new());
    let fields = new.range(from..).take_while(|(place, _)| place.0 == node);
    let long = fields.filter(|(place, says)| place.1 != BLOCK && says.len() > SHORT);
    for ((_, field), says) in long {
        let text = mark(Some(says));
        let rows: Vec<String> =
            sqlx::query_scalar("SELECT who_json FROM text_authors WHERE text = ? AND seen = 0")
                .bind(text)
                .fetch_all(&mut *conn)
                .await?;
        let mut hands = own.to_vec();
        for row in rows {
            join(&mut hands, serde_json::from_str(&row)?);
        }
        if hands.len() > own.len() {
            put_in(conn, target, (node, field), text, &hands, revision).await?;
        }
    }
    Ok(())
}

/// Note whose text a new draft was made from, after `user` made it out of
/// something that was there.
pub async fn made_from_in(
    conn: &mut SqliteConnection,
    target: &Target,
    user: &str,
) -> Result<(), DbError> {
    made_by_in(conn, target, Some(user)).await?;
    let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
    let draft = Text::of(&doc).places();
    let who = Who {
        user_id: user.to_owned(),
        edits: 1,
        at: now_ms(),
        ..Who::default()
    };
    let own = [Hand::new(who, 0)];
    let nodes: BTreeSet<&str> = draft.keys().map(|(node, _)| node.as_str()).collect();
    for node in nodes {
        copied_in(conn, target, (node, &draft), &own, 0).await?;
    }
    Ok(())
}

/// The key of a field is another one now. What it says is not.
pub(crate) async fn field_renamed_in(
    conn: &mut SqliteConnection,
    collection_id: &str,
    from: &str,
    to: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "UPDATE OR REPLACE text_authors SET field = ?1 WHERE node = '' AND field = ?2
         AND target_id IN (SELECT id FROM items WHERE collection_id = ?3)",
    )
    .bind(to)
    .bind(from)
    .bind(collection_id)
    .execute(conn)
    .await?;
    Ok(())
}

/// Items whose drafts hold text that visitors have not seen, of those in `ids`.
pub(crate) async fn open_in(
    conn: &mut SqliteConnection,
    ids: &[&str],
) -> Result<HashSet<String>, DbError> {
    let found: Vec<String> = sqlx::query_scalar(
        "SELECT value FROM json_each(?) WHERE EXISTS
             (SELECT 1 FROM text_authors WHERE target_id = value AND seen = 0 AND field <> '$made')",
    )
    .bind(serde_json::to_string(ids)?)
    .fetch_all(conn)
    .await?;
    Ok(found.into_iter().collect())
}

async fn forget_in(
    conn: &mut SqliteConnection,
    target: &Target,
    draft: &Places,
    revision: i64,
) -> Result<(), DbError> {
    let old: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT node, field, text FROM text_authors
         WHERE target_id = ? AND revision < ? AND field NOT IN ('$made', '$rest')",
    )
    .bind(&target.id)
    .bind(revision - REMEMBERED)
    .fetch_all(&mut *conn)
    .await?;
    for (node, field, text) in old {
        let place = (node, field);
        if mark(draft.get(&place)) == text {
            continue;
        }
        sqlx::query(
            "DELETE FROM text_authors WHERE target_id = ? AND node = ? AND field = ? AND text = ?",
        )
        .bind(&target.id)
        .bind(&place.0)
        .bind(&place.1)
        .bind(text)
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Everybody whose text this draft holds and visitors do not see, the latest
/// first.
pub async fn authors_in(conn: &mut SqliteConnection, target: &Target) -> Result<Vec<Who>, DbError> {
    if standing::settled_in(conn, target).await? {
        return Ok(Vec::new());
    }
    let Some(doc) = Doc::get_in(conn, target).await? else {
        return Ok(Vec::new());
    };
    let rows: Vec<(String, String, i64, String, i64)> = sqlx::query_as(
        "SELECT node, field, text, who_json, revision FROM text_authors WHERE target_id = ?",
    )
    .bind(&target.id)
    .fetch_all(&mut *conn)
    .await?;
    // By place: authors and revision of every text it had.
    type Texts<'a> = HashMap<i64, (&'a str, i64)>;
    let mut noted: HashMap<(&str, &str), Texts<'_>> = HashMap::new();
    for (node, field, text, who, revision) in &rows {
        let texts = noted.entry((node, field)).or_default();
        texts.insert(*text, (who, *revision));
    }
    let live = doc.live_in(conn).await?;
    let draft = Text::of(&doc).places();
    let online = live.as_ref().map(|live| Text::of(live).places());
    let nothing = Places::new();
    let seen = online.as_ref().unwrap_or(&nothing);

    let mut hands: Vec<Hand> = Vec::new();
    let mut unknown = false;
    let exact = |place: &Place, says: Option<&String>| {
        let texts = noted.get(&(place.0.as_str(), place.1.as_str()))?;
        texts.get(&mark(says)).map(|(who, _)| *who)
    };
    let mut fresh = HashSet::new();
    for (place, says) in differences(seen, &draft) {
        if place.1 == BLOCK && says.is_some() && !seen.contains_key(place) {
            fresh.insert(place.0.as_str());
        }
        // Without an exact entry the program itself changed this last: a block
        // sits elsewhere since something beside it moved, say.
        let found = exact(place, says).or_else(|| {
            let texts = noted.get(&(place.0.as_str(), place.1.as_str()))?;
            let latest = texts.values().max_by_key(|(_, revision)| *revision);
            latest.map(|(who, _)| *who)
        });
        match found {
            Some(who) => hands.extend(serde_json::from_str::<Vec<Hand>>(who)?),
            None => unknown = true,
        }
    }
    // Inside a new block only what somebody else wrote there is noted.
    for (place, says) in draft
        .iter()
        .filter(|(place, _)| fresh.contains(place.0.as_str()))
    {
        if let Some(who) = exact(place, Some(says)) {
            hands.extend(serde_json::from_str::<Vec<Hand>>(who)?);
        }
    }
    let made = noted.get(&("", MADE)).and_then(|texts| texts.get(&0));
    if let (None, Some((who, _))) = (&online, made) {
        hands.extend(serde_json::from_str::<Vec<Hand>>(who)?);
        unknown &= noted.contains_key(&("", REST));
    }
    if unknown {
        hands.extend(rest_in(conn, target).await?);
    }
    let since: Option<i64> = sqlx::query_scalar(
        "SELECT published_at FROM pages WHERE id = ?1
         UNION ALL SELECT published_at FROM items WHERE id = ?1",
    )
    .bind(&target.id)
    .fetch_optional(conn)
    .await?
    .flatten();
    hands.retain(|hand| !hand.past || since.is_none_or(|since| hand.who.at > since));
    Ok(together(hands))
}

/// One line for each author, with how many saves something is left of.
fn together(hands: Vec<Hand>) -> Vec<Who> {
    let mut all: Vec<(Who, HashSet<i64>)> = Vec::new();
    for Hand { who, revision, .. } in hands {
        let known = all.iter_mut().find(|(known, _)| known.is(&who));
        let (sum, saves) = match known {
            Some(known) => known,
            None => {
                let fresh = Who {
                    edits: 0,
                    ..who.clone()
                };
                all.push((fresh, HashSet::new()));
                all.last_mut().expect("just added")
            }
        };
        if saves.insert(revision) {
            sum.edits += who.edits;
        }
        sum.at = sum.at.max(who.at);
    }
    let mut all: Vec<_> = all.into_iter().map(|(who, _)| who).collect();
    all.sort_by(|a, b| {
        let key = |who: &Who| {
            (
                who.user_id.clone(),
                who.agent.clone(),
                who.change_id.clone(),
            )
        };
        b.at.cmp(&a.at).then_with(|| key(a).cmp(&key(b)))
    });
    all
}

/// Visitors see the draft. What it says is still known, should it come back.
pub(crate) async fn settle_in(conn: &mut SqliteConnection, target: &Target) -> Result<(), DbError> {
    for sql in [
        "UPDATE text_authors SET seen = 1 WHERE target_id = ? AND seen = 0 AND field <> '$made'",
        "DELETE FROM text_authors WHERE target_id = ? AND field = '$rest'",
    ] {
        sqlx::query(sql)
            .bind(&target.id)
            .execute(&mut *conn)
            .await?;
    }
    Ok(())
}

/// The version that `authors` went online with leaves the site, and the draft
/// still says the same: it is theirs again where nobody is noted.
pub(crate) async fn reopen_in(
    conn: &mut SqliteConnection,
    target: &Target,
    authors: Vec<Who>,
) -> Result<(), DbError> {
    let mut hands: Vec<_> = authors.into_iter().map(from_version).collect();
    if let Some((rest, _)) = noted_in(conn, target, ("", REST), 0).await? {
        join(&mut hands, rest);
    }
    put_in(conn, target, ("", REST), 0, &hands, 0).await
}

/// A person kept what an agent wrote into the draft as `change`: from now on
/// it is theirs, and the draft was read.
pub async fn kept_in(
    conn: &mut SqliteConnection,
    target: &Target,
    change: &str,
    user: &str,
) -> Result<(), DbError> {
    let rows: Vec<(String, String, i64, String)> = sqlx::query_as(
        "SELECT node, field, text, who_json FROM text_authors
         WHERE target_id = ? AND instr(who_json, ?) > 0",
    )
    .bind(&target.id)
    .bind(change)
    .fetch_all(&mut *conn)
    .await?;
    for (node, field, text, stored) in rows {
        let mut hands: Vec<Hand> = serde_json::from_str(&stored)?;
        for hand in &mut hands {
            if hand.who.change_id == change && !hand.who.agent.is_empty() {
                user.clone_into(&mut hand.who.user_id);
                hand.who.agent.clear();
            }
        }
        sqlx::query(
            "UPDATE text_authors SET who_json = ?
             WHERE target_id = ? AND node = ? AND field = ? AND text = ?",
        )
        .bind(serde_json::to_string(&hands)?)
        .bind(&target.id)
        .bind(node)
        .bind(field)
        .bind(text)
        .execute(&mut *conn)
        .await?;
    }
    sqlx::query("DELETE FROM unread_drafts WHERE target_id = ? AND unread_from = ?")
        .bind(&target.id)
        .bind(change)
        .execute(conn)
        .await?;
    Ok(())
}

/// An agent made this draft with `change`. It says so until somebody keeps
/// that change, or opens the draft and publishes it.
pub async fn mark_unread_in(
    conn: &mut SqliteConnection,
    target: &Target,
    agent: &str,
    change: &str,
) -> Result<(), DbError> {
    sqlx::query(
        "INSERT INTO unread_drafts (target_kind, target_id, agent, unread_from, at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT (target_id) DO UPDATE
         SET agent = excluded.agent, unread_from = excluded.unread_from, at = excluded.at",
    )
    .bind(target.kind.as_str())
    .bind(&target.id)
    .bind(agent)
    .bind(change)
    .bind(now_ms())
    .execute(conn)
    .await?;
    Ok(())
}

/// Name of the agent whose draft nobody has read yet.
pub async fn unread_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<String>, DbError> {
    Ok(
        sqlx::query_scalar("SELECT agent FROM unread_drafts WHERE target_id = ?")
            .bind(&target.id)
            .fetch_optional(conn)
            .await?,
    )
}

/// A person had this draft open and published it.
pub async fn read_in(conn: &mut SqliteConnection, target: &Target) -> Result<(), DbError> {
    sqlx::query("DELETE FROM unread_drafts WHERE target_id = ?")
        .bind(&target.id)
        .execute(conn)
        .await?;
    Ok(())
}
