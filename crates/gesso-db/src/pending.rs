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
use gesso_core::content::{self, Item, Page, Target};
use gesso_core::merge::{self, Places, BLOCK};
use gesso_core::{blocks, sections};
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
        fn speak(node: &Node, out: &mut Places) {
            for child in &node.children {
                if let Some(words) = words_of(child) {
                    out.insert((child.id.clone(), WORDS.to_owned()), words);
                }
                speak(child, out);
            }
        }
        let mut all = merge::places(&self.node);
        speak(&self.node, &mut all);
        all.extend(self.beside.clone());
        all
    }
}

/// All words, links and pictures of a block, or `None` when somebody has yet to
/// write or choose some.
fn words_of(node: &Node) -> Option<String> {
    let own = |value: &&serde_json::Value| match value {
        serde_json::Value::String(words) => !words.is_empty() && !sections::is_example(words),
        serde_json::Value::Object(words) => !words.is_empty(),
        _ => false,
    };
    let words = node.props.iter().filter(|(name, _)| is_words(name));
    let words: Vec<_> = words.collect();
    let content = node.content.as_deref().filter(|words| !words.is_empty());
    let any = content.is_some() || words.iter().any(|(_, value)| own(value));
    any.then(|| serde_json::json!([node.kind, words, content]).to_string())
}

/// Whether a field of a block holds what people write, and not design.
fn is_words(field: &str) -> bool {
    matches!(field, "text" | "rich")
        || blocks::stored_prop("", field).is_some_and(|prop| prop.content)
}

type Place = (String, String);

/// Who made the draft. It counts until visitors see something of it.
const MADE: &str = "$made";
/// Whose text it is where nobody is noted for the place itself.
const REST: &str = "$rest";
/// Everything a block says, in one: a copy of it is found by this, however short
/// its words are.
const WORDS: &str = "$words";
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

/// One save of a person, now.
fn once(user: &str) -> Who {
    Who {
        user_id: user.to_owned(),
        edits: 1,
        at: now_ms(),
        ..Who::default()
    }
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
    let mut all = vec![once(user)];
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
    made_in(conn, target, user.map(once).into_iter().collect()).await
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
           AND revision < coalesce((SELECT min(revision) FROM text_authors
                                    WHERE target_id = ?1 AND revision > 0), revision + 1)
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
    let mut live: Option<Places> = None;
    let mut taken = None;
    let mut back = Vec::new();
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
        let theirs = match (returns, by.back) {
            (Some((known, _)), _) => Some(known),
            (None, Some(back)) => Some(back.iter().cloned().map(from_version).collect()),
            (None, None) => None,
        };
        if let Some(theirs) = theirs {
            // Going back to what visitors see writes nothing of one's own.
            if !theirs.is_empty()
                && live_places_in(conn, target, &mut live).await?.get(place) == says
            {
                hands.clear();
            }
            join(&mut hands, theirs);
        } else {
            if says.is_some_and(|says| says.len() > SHORT) {
                join(&mut hands, written_in(conn, text).await?);
            }
            let mut theirs =
                match noted_in(conn, target, (node, field), mark(old.get(place))).await? {
                    Some((hands, _)) => hands,
                    None => first.clone(),
                };
            theirs.retain(|hand| !own.iter().any(|own| own.who.is(&hand.who)));
            if !theirs.is_empty() {
                let seen = live_places_in(conn, target, &mut live).await?;
                if seen.get(place) == old.get(place) {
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
                if taken.is_none() {
                    taken = Some(taken_out_in(conn, target, (&old, &new)).await?);
                }
                let taken = taken.as_ref().expect("just looked up");
                copied_in(conn, target, (node, &new), &own, revision, taken).await?;
            }
        }
        put_in(conn, target, (node, field), text, &hands, revision).await?;
        if field == BLOCK && says.is_some() && !old.contains_key(place) {
            back.push(node);
        }
    }
    if !back.is_empty() {
        // A block that comes back brings its words along.
        let live = live_places_in(conn, target, &mut live).await?;
        let words = back.into_iter().flat_map(|node| of_node(&new, node));
        unseen_in(conn, target, words, live).await?;
    }
    if revision % 100 == 0 {
        forget_in(conn, target, &new, revision).await?;
    }
    Ok(())
}

/// What one block says, place by place.
fn of_node<'a>(all: &'a Places, node: &'a str) -> impl Iterator<Item = (&'a Place, &'a String)> {
    all.range((node.to_owned(), String::new())..)
        .take_while(move |(place, _)| place.0 == node)
}

/// Visitors do not see these texts any more, as far as `live` does not have
/// them: whose they are matters again, also for a copy.
async fn unseen_in(
    conn: &mut SqliteConnection,
    target: &Target,
    texts: impl Iterator<Item = (&Place, &String)>,
    live: &Places,
) -> Result<(), DbError> {
    for (place, says) in texts.filter(|(place, says)| live.get(*place) != Some(says)) {
        sqlx::query(
            "UPDATE text_authors SET seen = 0
             WHERE target_id = ? AND node = ? AND field = ? AND text = ?",
        )
        .bind(&target.id)
        .bind(&place.0)
        .bind(&place.1)
        .bind(mark(Some(says)))
        .execute(&mut *conn)
        .await?;
    }
    Ok(())
}

/// Nothing of this is on the site any more.
pub(crate) async fn unpublished_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<(), DbError> {
    let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
    let draft = Text::of(&doc).places();
    unseen_in(conn, target, draft.iter(), &Places::new()).await
}

/// What visitors see, read once and only when it is asked for.
async fn live_places_in<'a>(
    conn: &mut SqliteConnection,
    target: &Target,
    read: &'a mut Option<Places>,
) -> Result<&'a Places, DbError> {
    if read.is_none() {
        let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
        let live = doc.live_in(conn).await?;
        *read = Some(live.map_or_else(Places::new, |doc| Text::of(&doc).places()));
    }
    Ok(read.get_or_insert_default())
}

/// A name from the list of a version. It has no revision of its own.
fn from_version(who: Who) -> Hand {
    Hand::new(who, 0)
}

/// Who wrote `text` in any draft, as far as nobody has published it there.
async fn written_in(conn: &mut SqliteConnection, text: i64) -> Result<Vec<Hand>, DbError> {
    let rows: Vec<String> =
        sqlx::query_scalar("SELECT who_json FROM text_authors WHERE text = ? AND seen = 0")
            .bind(text)
            .fetch_all(conn)
            .await?;
    let mut hands = Vec::new();
    for row in rows {
        join(&mut hands, serde_json::from_str(&row)?);
    }
    hands.retain(|hand| !hand.past);
    Ok(hands)
}

/// What a page said differently in shared parts that are gone from it: each
/// word with its authors. The blocks that take the place of a part say it now.
async fn taken_out_in(
    conn: &mut SqliteConnection,
    target: &Target,
    (old, new): (&Places, &Places),
) -> Result<HashMap<String, Vec<Hand>>, DbError> {
    let mut taken = HashMap::new();
    for (place, says) in old {
        let block = (place.0.clone(), BLOCK.to_owned());
        if place.1 != "own" || new.contains_key(&block) {
            continue;
        }
        let Some((hands, false)) =
            noted_in(conn, target, (&place.0, &place.1), mark(Some(says))).await?
        else {
            continue;
        };
        let own: HashMap<String, HashMap<String, String>> =
            serde_json::from_str(says).unwrap_or_default();
        for words in own.into_values().flat_map(HashMap::into_values) {
            join(taken.entry(words).or_default(), hands.clone());
        }
    }
    Ok(taken)
}

/// Note who wrote what a new block says. It may be the copy of one that
/// somebody else wrote and nobody has published, here or in another draft: that
/// text is still theirs.
async fn copied_in(
    conn: &mut SqliteConnection,
    target: &Target,
    (node, new): (&str, &Places),
    own: &[Hand],
    revision: i64,
    taken: &HashMap<String, Vec<Hand>>,
) -> Result<(), DbError> {
    let of_block = |field: &str| new.get(&(node.to_owned(), field.to_owned()));
    let whole = match of_block(WORDS) {
        Some(words) => written_in(conn, mark(Some(words))).await?,
        None => Vec::new(),
    };
    for ((_, field), says) in of_node(new, node) {
        let words = field == WORDS || is_words(field);
        if field == BLOCK || !(words || says.len() > SHORT) {
            continue;
        }
        let mut hands = own.to_vec();
        if words {
            join(&mut hands, whole.clone());
            for (word, by) in taken {
                if holds(says, word) {
                    join(&mut hands, by.clone());
                }
            }
        }
        if says.len() > SHORT {
            join(&mut hands, written_in(conn, mark(Some(says))).await?);
        }
        if words || hands.len() > own.len() {
            put_in(
                conn,
                target,
                (node, field),
                mark(Some(says)),
                &hands,
                revision,
            )
            .await?;
        }
    }
    Ok(())
}

/// Whether `word` is one of the strings in the JSON of a place.
fn holds(says: &str, word: &str) -> bool {
    fn within(value: &serde_json::Value, word: &str) -> bool {
        match value {
            serde_json::Value::String(own) => own == word,
            serde_json::Value::Array(all) => all.iter().any(|value| within(value, word)),
            serde_json::Value::Object(all) => all.values().any(|value| within(value, word)),
            _ => false,
        }
    }
    serde_json::from_str(says).is_ok_and(|value| within(&value, word))
}

/// Which block became which, in a copy with ids of its own.
#[must_use]
pub fn ids_of_copy(from: &content::Node, to: &content::Node) -> HashMap<String, String> {
    fn walk(from: &content::Node, to: &content::Node, ids: &mut HashMap<String, String>) {
        for (from, to) in from.children.iter().zip(&to.children) {
            ids.insert(from.id.clone(), to.id.clone());
            walk(from, to, ids);
        }
    }
    let mut ids = HashMap::new();
    walk(from, to, &mut ids);
    ids
}

/// The page, template or part of a site whose draft has this block.
pub async fn page_with_in(
    conn: &mut SqliteConnection,
    site: &str,
    block: &str,
) -> Result<Option<Target>, DbError> {
    let id: Option<String> = sqlx::query_scalar(
        "SELECT id FROM pages WHERE site_id = ? AND deleted_at IS NULL AND instr(tree_json, ?) > 0",
    )
    .bind(site)
    .bind(format!("\"id\":{}", serde_json::to_string(block)?))
    .fetch_optional(conn)
    .await?;
    Ok(id.map(|id| Target::page(&id)))
}

/// Note whose text a new draft holds that `user` made out of blocks of `source`.
/// `ids` leads from their ids there to those here, and from `""` to `""` when
/// it is a copy of all of it.
pub async fn made_from_in(
    conn: &mut SqliteConnection,
    target: &Target,
    user: &str,
    source: Option<&Target>,
    ids: &HashMap<String, String>,
) -> Result<(), DbError> {
    made_by_in(conn, target, Some(user)).await?;
    let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
    let draft = Text::of(&doc).places();
    let own = [Hand::new(once(user), 0)];
    let nodes: BTreeSet<&str> = draft.keys().map(|(node, _)| node.as_str()).collect();
    for node in nodes.into_iter().filter(|node| !node.is_empty()) {
        copied_in(conn, target, (node, &draft), &own, 0, &HashMap::new()).await?;
    }
    let Some(source) = source else { return Ok(()) };
    let Some(from) = Doc::get_in(conn, source).await? else {
        return Ok(());
    };
    let says = Text::of(&from).places();
    let waiting = waiting_in(conn, source, &from, None).await?;
    let mut theirs: HashMap<Place, Vec<Hand>> = HashMap::new();
    for (place, hands) in waiting.places {
        join(theirs.entry(place).or_default(), hands);
    }
    for (old, new) in ids {
        // Whoever changed anything of a block has a hand in the whole of it.
        let mut block = own.to_vec();
        let place = |field: &str| (old.clone(), field.to_owned());
        for ((_, field), says_now) in of_node(&draft, new) {
            let at = place(field);
            let hands = match says.get(&at) {
                Some(there) if there == says_now || field == BLOCK => theirs.get(&at).cloned(),
                // Whoever made this saw an earlier text of the block.
                _ => noted_in(conn, source, (old, field), mark(Some(says_now)))
                    .await?
                    .filter(|(_, seen)| !seen)
                    .map(|(hands, _)| hands),
            };
            let Some(theirs) = hands else { continue };
            join(&mut block, theirs.clone());
            if field != BLOCK {
                let text = mark(Some(says_now));
                let known = noted_in(conn, target, (new, field), text).await?;
                let mut hands = known.map_or_else(|| own.to_vec(), |(hands, _)| hands);
                join(&mut hands, theirs);
                put_in(conn, target, (new, field), text, &hands, 0).await?;
            }
        }
        let at = (new.clone(), BLOCK.to_owned());
        if let Some(says) = draft.get(&at) {
            put_in(conn, target, (new, BLOCK), mark(Some(says)), &block, 0).await?;
        }
    }
    Ok(())
}

/// Note whose text a new item holds that `user` made: long texts may be copies
/// of what somebody else wrote and nobody has published.
pub async fn made_of_words_in(
    conn: &mut SqliteConnection,
    target: &Target,
    user: &str,
) -> Result<(), DbError> {
    words_in(conn, target, once(user)).await
}

async fn words_in(conn: &mut SqliteConnection, target: &Target, who: Who) -> Result<(), DbError> {
    let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
    let own = [Hand::new(who, 0)];
    for ((node, field), says) in Text::of(&doc).places() {
        if says.len() > SHORT {
            let text = mark(Some(&says));
            let mut hands = own.to_vec();
            join(&mut hands, written_in(conn, text).await?);
            put_in(conn, target, (&node, &field), text, &hands, 0).await?;
        }
    }
    Ok(())
}

/// Note that `agent` made this new draft for `user`, with `change`. Long texts
/// in it that somebody else wrote stay theirs.
pub async fn made_for_in(
    conn: &mut SqliteConnection,
    target: &Target,
    (user, agent, change): (&str, &str, &str),
) -> Result<(), DbError> {
    let who = Who {
        agent: agent.to_owned(),
        change_id: change.to_owned(),
        ..once(user)
    };
    // Written as if the person had made it.
    sqlx::query("DELETE FROM text_authors WHERE target_id = ?")
        .bind(&target.id)
        .execute(&mut *conn)
        .await?;
    made_in(conn, target, vec![who.clone()]).await?;
    words_in(conn, target, who).await
}

/// Whose long texts `doc` repeats, of those that nobody has published.
async fn quoted_in(conn: &mut SqliteConnection, doc: &Doc) -> Result<Vec<Who>, DbError> {
    let mut hands = Vec::new();
    for says in Text::of(doc).places().values() {
        if says.len() > SHORT {
            hands.extend(written_in(conn, mark(Some(says))).await?);
        }
    }
    Ok(together(hands))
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
    Ok(waiting_in(conn, target, &doc, None).await?.authors())
}

/// [`authors_in`] for some fields of an item, as far as visitors do not see what
/// the draft says there.
pub async fn authors_of_in(
    conn: &mut SqliteConnection,
    target: &Target,
    fields: &[&str],
) -> Result<Vec<Who>, DbError> {
    let Some(doc) = Doc::get_in(conn, target).await? else {
        return Ok(Vec::new());
    };
    let places = waiting_in(conn, target, &doc, None).await?.places;
    let of_these = places
        .into_iter()
        .filter(|(place, _)| place.0.is_empty() && fields.contains(&place.1.as_str()));
    Ok(together(of_these.flat_map(|(_, hands)| hands).collect()))
}

/// [`authors_in`] for `after`, what the draft would say after an edit that
/// nobody has made yet. What only that edit says has no author here.
pub async fn authors_after_in(
    conn: &mut SqliteConnection,
    target: &Target,
    after: &Doc,
) -> Result<Vec<Who>, DbError> {
    match Doc::get_in(conn, target).await? {
        Some(draft) => {
            let draft = Text::of(&draft).places();
            Ok(waiting_in(conn, target, after, Some(&draft))
                .await?
                .authors())
        }
        // It would make a new one.
        None => quoted_in(conn, after).await,
    }
}

/// Whose text waits, place by place.
struct Waiting {
    places: Vec<(Place, Vec<Hand>)>,
    /// Whoever made a draft that was never published.
    made: Vec<Hand>,
}

impl Waiting {
    fn authors(self) -> Vec<Who> {
        let places = self.places.into_iter().flat_map(|(_, hands)| hands);
        together(places.chain(self.made).collect())
    }
}

/// Whose text `doc` holds that visitors do not see: the draft of `target`, or
/// what this `draft` may become.
async fn waiting_in(
    conn: &mut SqliteConnection,
    target: &Target,
    doc: &Doc,
    draft: Option<&Places>,
) -> Result<Waiting, DbError> {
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
    let now = Text::of(doc).places();
    let online = live.as_ref().map(|live| Text::of(live).places());
    let nothing = Places::new();
    let seen = online.as_ref().unwrap_or(&nothing);

    let mut places: Vec<(Place, Vec<Hand>)> = Vec::new();
    let mut unknown: Vec<Place> = Vec::new();
    let exact = |place: &Place, says: Option<&String>| {
        let texts = noted.get(&(place.0.as_str(), place.1.as_str()))?;
        texts.get(&mark(says)).map(|(who, _)| *who)
    };
    let mut fresh = HashSet::new();
    for (place, says) in differences(seen, &now).filter(|(place, _)| place.1 != WORDS) {
        if place.1 == BLOCK && says.is_some() && !seen.contains_key(place) {
            fresh.insert(place.0.as_str());
        }
        let found = exact(place, says);
        if found.is_none() && draft.is_some_and(|draft| draft.get(place) != says) {
            continue;
        }
        // Without an exact entry the program itself changed this last: a block
        // sits elsewhere since something beside it moved, say.
        let found = found.or_else(|| {
            let texts = noted.get(&(place.0.as_str(), place.1.as_str()))?;
            let latest = texts.values().max_by_key(|(_, revision)| *revision);
            latest.map(|(who, _)| *who)
        });
        match found {
            Some(who) => places.push((place.clone(), serde_json::from_str(who)?)),
            None => unknown.push(place.clone()),
        }
    }
    // Inside a new block only what somebody wrote there is noted.
    for (place, says) in now
        .iter()
        .filter(|(place, _)| fresh.contains(place.0.as_str()))
        .filter(|(place, _)| place.1 != BLOCK && place.1 != WORDS)
    {
        if let Some(who) = exact(place, Some(says)) {
            places.push((place.clone(), serde_json::from_str(who)?));
        }
    }
    let made = noted.get(&("", MADE)).and_then(|texts| texts.get(&0));
    let made: Option<Vec<Hand>> = match (&online, made) {
        (None, Some((who, _))) => Some(serde_json::from_str(who)?),
        _ => None,
    };
    if !unknown.is_empty() {
        let mut hands = made.clone().unwrap_or_default();
        if made.is_none() || noted.contains_key(&("", REST)) {
            join(&mut hands, rest_in(conn, target).await?);
        }
        places.extend(unknown.into_iter().map(|place| (place, hands.clone())));
    }
    let since: Option<i64> = sqlx::query_scalar(
        "SELECT published_at FROM pages WHERE id = ?1
         UNION ALL SELECT published_at FROM items WHERE id = ?1",
    )
    .bind(&target.id)
    .fetch_optional(conn)
    .await?
    .flatten();
    let counts = |hand: &Hand| !hand.past || since.is_none_or(|since| hand.who.at > since);
    for (_, hands) in &mut places {
        hands.retain(counts);
    }
    let mut made = made.unwrap_or_default();
    made.retain(counts);
    Ok(Waiting { places, made })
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
/// The words of a block that was taken out before stay unseen, because somebody
/// may have cut them to put them elsewhere.
pub(crate) async fn settle_in(conn: &mut SqliteConnection, target: &Target) -> Result<(), DbError> {
    let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
    let draft = Text::of(&doc).places();
    let words = draft.iter().filter(|(place, _)| place.1 == WORDS);
    let words: Vec<_> = words
        .map(|(place, says)| (&place.0, mark(Some(says))))
        .collect();
    sqlx::query(
        "UPDATE text_authors SET seen = 1
         WHERE target_id = ?1 AND seen = 0 AND field = '$words' AND EXISTS
             (SELECT 1 FROM json_each(?2) AS now WHERE now.value ->> 0 = node AND now.value ->> 1 = text)",
    )
    .bind(&target.id)
    .bind(serde_json::to_string(&words)?)
    .execute(&mut *conn)
    .await?;
    for sql in [
        "UPDATE text_authors SET seen = 1
         WHERE target_id = ? AND seen = 0 AND field NOT IN ('$made', '$words')",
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
    put_in(conn, target, ("", REST), 0, &hands, 0).await?;
    // Nobody sees these any more, so a copy of them is named again.
    let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
    let Some(live) = doc.live_in(conn).await? else {
        return Ok(());
    };
    let (live, draft) = (Text::of(&live).places(), Text::of(&doc).places());
    unseen_in(conn, target, draft.iter(), &live).await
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
/// that change, or opens the draft and publishes it. See also [`taken_up_in`].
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

/// A person writes in this draft. One that the AI of the editor made for
/// somebody is read then. What an app suggests is decided in its review, and a
/// draft that names a file of another site stays closed until somebody decides
/// about it: opening it would tell that site.
pub(crate) async fn taken_up_in(
    conn: &mut SqliteConnection,
    target: &Target,
    draft: &Text,
) -> Result<(), DbError> {
    let asked: Option<i64> = sqlx::query_scalar(
        "SELECT 1 FROM unread_drafts JOIN change_sets s ON s.id = unread_from
         WHERE target_id = ? AND s.connection_id IS NULL",
    )
    .bind(&target.id)
    .fetch_optional(&mut *conn)
    .await?;
    if asked.is_none() {
        return Ok(());
    }
    let mut draft = serde_json::to_string(&draft.node)?;
    // A link asks nobody before somebody follows it.
    for link in [r#""href":"http"#, r#"href=\"http"#] {
        for safe in ["s://", "://"] {
            draft = draft.replace(&format!("{link}{safe}"), "");
        }
    }
    if draft.contains("//") {
        return Ok(());
    }
    read_in(conn, target).await
}

/// A person had this draft open and published it.
pub async fn read_in(conn: &mut SqliteConnection, target: &Target) -> Result<(), DbError> {
    sqlx::query("DELETE FROM unread_drafts WHERE target_id = ?")
        .bind(&target.id)
        .execute(conn)
        .await?;
    Ok(())
}
