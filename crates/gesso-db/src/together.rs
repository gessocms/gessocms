//! Two people in one text: which changes go together without a question, and
//! what is kept of the version that was not chosen.
//!
//! An editor that saves a text also says what it said before
//! ([`Written`]). When somebody else changed the same text meanwhile, both are
//! put together paragraph by paragraph ([`gesso_core::paragraphs`]).
//!
//! The text before has to be one that was really stored, or sent and stored
//! ([`stood_in`]). Otherwise a paragraph that never arrived would look like one
//! that the other person took out. Then a person is asked, as for any field.

use crate::revisions::Base;
use crate::targets::Doc;
use crate::{collections, DbError};
use gesso_core::changes::{find, Node, Op, Patch};
use gesso_core::content::{FieldType, Target, ITEM_KIND};
use gesso_core::merge::{field_of, same_value, Overlap, Touched};
use gesso_core::paragraphs::{self, Both, Prefer, Was};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, HashMap, HashSet};

/// The text that somebody started from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The block, or the item itself.
    pub node: String,
    /// `text` of a block, or the key of a field.
    pub field: String,
    pub was: Was,
}

/// Paragraphs of one text that two people changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Meeting {
    pub node: String,
    pub field: String,
    pub places: Vec<Both>,
}

/// The version that a person decided against. It goes into the history.
#[derive(Debug, Clone, PartialEq)]
pub enum Dropped {
    /// The draft as it is now.
    Theirs,
    /// The draft with these edits.
    Ours(Patch),
}

/// An edit on its way onto the current draft.
#[derive(Debug, Default)]
pub(crate) struct Fitted {
    pub patch: Patch,
    /// These are settled, and must not be compared as whole fields.
    pub done: HashSet<(String, String)>,
    pub meetings: Vec<Meeting>,
    pub dropped: Option<Dropped>,
}

/// What others wrote since, as far as it matters here.
pub(crate) struct Others<'a> {
    pub writes: Vec<(i64, &'a Touched)>,
}

impl Others<'_> {
    /// The newest write that touched this field.
    fn last(&self, id: &str, field: &str) -> Option<i64> {
        let touches = |t: &Touched| t.fields.iter().any(|(n, f)| n == id && f == field);
        (self.writes.iter().filter(|(_, t)| touches(t)))
            .map(|(revision, _)| *revision)
            .max()
    }
}

fn digest(text: &str) -> String {
    let sum = Sha256::digest(text.as_bytes());
    sum[..12].iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The text in a field. `None` when something else is there.
fn text_in<'a>(root: &'a Node, id: &str, field: &str) -> Option<&'a str> {
    let node = find(root, id)?;
    match node.props.get(field) {
        None | Some(Value::Null) => Some(""),
        Some(value) => value.as_str(),
    }
}

/// Digests of the texts that a write replaced, for [`stood_in`].
pub(crate) fn replaced(before: &Node, touched: &Touched) -> Option<String> {
    let texts: BTreeMap<String, [String; 1]> = (touched.fields.iter())
        .filter(|(_, field)| !field.starts_with(['$', '.']) && !field.contains('.'))
        .filter_map(|(id, field)| {
            let text = text_in(before, id, field)?;
            Some((format!("{id} {field}"), [digest(text)]))
        })
        .collect();
    (!texts.is_empty()).then(|| serde_json::to_string(&texts).unwrap_or_default())
}

/// Note the texts of a write as they were sent: what is stored can hold the
/// words of somebody else as well.
pub(crate) async fn note_sent_in(
    conn: &mut SqliteConnection,
    target: &Target,
    revision: i64,
    sent: &[(String, String)],
) -> Result<(), DbError> {
    if sent.is_empty() {
        return Ok(());
    }
    let stored: Option<Option<String>> =
        sqlx::query_scalar("SELECT texts FROM edits WHERE target_id = ? AND revision = ?")
            .bind(&target.id)
            .bind(revision)
            .fetch_optional(&mut *conn)
            .await?;
    let mut texts: BTreeMap<String, Vec<String>> = match stored.flatten() {
        Some(texts) => serde_json::from_str(&texts)?,
        None => BTreeMap::new(),
    };
    for (at, text) in sent {
        texts.entry(at.clone()).or_default().push(digest(text));
    }
    sqlx::query("UPDATE edits SET texts = ? WHERE target_id = ? AND revision = ?")
        .bind(serde_json::to_string(&texts)?)
        .bind(&target.id)
        .bind(revision)
        .execute(conn)
        .await?;
    Ok(())
}

/// The texts of `patch` that say what they were before, as they were sent.
pub(crate) fn sent(patch: &[Op], base: &Base<'_>, item: bool) -> Vec<(String, String)> {
    (patch.iter())
        .filter_map(|op| {
            let (id, field) = field_of(op, item)?;
            (base.was.iter()).find(|w| w.node == id && w.field == field)?;
            Some((format!("{id} {field}"), text_of(op)?.to_owned()))
        })
        .collect()
}

fn text_of(op: &Op) -> Option<&str> {
    match op {
        Op::Set { value, .. } => value.as_str(),
        Op::Unset { .. } => Some(""),
        _ => None,
    }
}

/// Whether one of these texts was in this field once, as far as the log goes.
async fn stood_in(
    conn: &mut SqliteConnection,
    target: &Target,
    at: &str,
    texts: [&str; 2],
) -> Result<bool, DbError> {
    let digests = texts.map(digest);
    let found: Vec<String> = sqlx::query_scalar(
        "SELECT j.value FROM edits e, json_each(e.texts) j
         WHERE e.target_id = ? AND e.texts IS NOT NULL AND j.key = ?",
    )
    .bind(&target.id)
    .bind(at)
    .fetch_all(conn)
    .await?;
    Ok(found
        .iter()
        .any(|row| digests.iter().any(|digest| row.contains(digest.as_str()))))
}

/// The fields of a document that hold several paragraphs, and whether these
/// are rich text or lines.
async fn long_texts(
    conn: &mut SqliteConnection,
    doc: &Doc,
) -> Result<HashMap<String, bool>, DbError> {
    let Doc::Item { item, .. } = doc else {
        return Ok(HashMap::new());
    };
    let fields = collections::list_fields_on(conn, &item.collection_id).await?;
    Ok(fields
        .into_iter()
        .filter_map(|f| match f.field_type {
            FieldType::RichText => Some((f.key, true)),
            FieldType::LongText => Some((f.key, false)),
            _ => None,
        })
        .collect())
}

fn is_rich(root: &Node, id: &str) -> bool {
    find(root, id).is_some_and(|n| n.props.get("rich") == Some(&Value::Bool(true)))
}

/// Put the edits in `patch` together with what others wrote in the same texts,
/// and leave out what the person gave up in favour of theirs (`base.yields`).
pub(crate) async fn fit_in(
    conn: &mut SqliteConnection,
    doc: &Doc,
    base: &Base<'_>,
    others: &Others<'_>,
    patch: Patch,
) -> Result<Fitted, DbError> {
    let mut out = Fitted::default();
    let root = doc.node();
    let item = root.kind == ITEM_KIND;
    // Taking a block away compares everything in it.
    let removes = patch.iter().any(|op| matches!(op, Op::Remove { .. }));
    // Almost always nobody else wrote, and then this is all there is to do.
    let as_is = |op: &Op| {
        let Some((id, field)) = field_of(op, item) else {
            return true;
        };
        let was = (base.was.iter()).find(|w| w.node == id && w.field == field);
        let before = |w: &Written| w.was.before(text_of(op)?);
        was.is_none_or(|w| before(w).is_some_and(|b| Some(&*b) == text_in(&root, id, &field)))
    };
    let long = match removes || patch.iter().all(as_is) {
        true => HashMap::new(),
        false => long_texts(conn, doc).await?,
    };
    let target = doc.target();
    let accepted = |last: i64| base.accept.is_some_and(|accept| last <= accept);
    let given_up = |last: i64| base.yields.is_some_and(|yields| last <= yields);
    let mut ours = Patch::new();
    for op in patch {
        let Some((id, field)) = field_of(&op, item).map(|(id, f)| (id.to_owned(), f)) else {
            if base.accept.is_some() && matches!(op, Op::Remove { .. }) {
                out.dropped = Some(Dropped::Theirs);
            }
            out.patch.push(op);
            continue;
        };
        let last = others.last(&id, &field);
        let was = (base.was.iter()).find(|w| w.node == id && w.field == field);
        let rich = match item {
            true => long.get(&field).copied(),
            false => (!removes && field == "text" && is_rich(&root, &id)).then_some(true),
        };
        let now = text_in(&root, &id, &field);
        if was.is_some() && !removes && as_is(&op) {
            out.done.insert((id, field));
            out.patch.push(op);
            continue;
        }
        if let (Some(was), Some(rich), Some(now), Some(said)) = (was, rich, now, text_of(&op)) {
            let at = format!("{id} {field}");
            let clean = |text: &str| match rich {
                true => gesso_render::sanitize_rich_text(text),
                false => text.to_owned(),
            };
            let before = was.was.before(said);
            let cleaned = before.as_deref().map(clean);
            // They had on screen what is stored, so there is nothing to compare.
            if cleaned.as_ref() == Some(&clean(now)) {
                out.done.insert((id, field));
                out.patch.push(op);
                continue;
            }
            let moved = match (&before, cleaned) {
                (Some(before), Some(cleaned)) => {
                    let known = stood_in(conn, &target, &at, [before, &cleaned]).await?;
                    known.then_some(cleaned)
                }
                _ => None,
            };
            if let Some(before) = moved {
                // Without a write in the log, the answer is about the draft as it is.
                let theirs = match last {
                    Some(last) => !accepted(last) && given_up(last),
                    None => base.accept.is_none() && base.yields.is_some(),
                };
                let prefer = match theirs {
                    true => Prefer::Theirs,
                    false => Prefer::Ours,
                };
                let made = paragraphs::merge(&before, &clean(now), &clean(said), rich, prefer);
                let decided = match (prefer, last) {
                    (Prefer::Theirs, _) => true,
                    (_, Some(last)) => accepted(last),
                    (_, None) => base.accept.is_some(),
                };
                if made.both.is_empty() || decided {
                    if !made.both.is_empty() {
                        match prefer {
                            Prefer::Ours => out.dropped = Some(Dropped::Theirs),
                            Prefer::Theirs => ours.push(with(&op, {
                                paragraphs::merge(
                                    &before,
                                    &clean(now),
                                    &clean(said),
                                    rich,
                                    Prefer::Ours,
                                )
                                .text
                            })),
                        }
                    }
                    out.done.insert((id, field));
                    if made.text != now {
                        out.patch.push(with(&op, made.text));
                    }
                    continue;
                }
                out.meetings.push(Meeting {
                    node: id,
                    field,
                    places: made.both,
                });
                out.patch.push(op);
                continue;
            }
        }
        match last {
            Some(last) if accepted(last) && !same_value(&root, &op) => {
                out.dropped = Some(Dropped::Theirs);
            }
            Some(last) if given_up(last) => {
                if !same_value(&root, &op) {
                    ours.push(op);
                }
                out.done.insert((id, field));
                continue;
            }
            _ => {}
        }
        out.patch.push(op);
    }
    // One question at a time: whoever kept theirs has nothing of theirs to lose.
    if !ours.is_empty() {
        out.dropped = Some(Dropped::Ours(ours));
    }
    Ok(out)
}

fn with(op: &Op, text: String) -> Op {
    let (Op::Set { id, prop, .. } | Op::Unset { id, prop }) = op else {
        return op.clone();
    };
    Op::Set {
        id: id.clone(),
        prop: prop.clone(),
        value: Value::String(text),
    }
}

/// Meetings that a refused write still has, as overlaps.
pub(crate) fn overlaps(meetings: &[Meeting]) -> impl Iterator<Item = Overlap> + '_ {
    meetings.iter().map(|m| Overlap {
        node: m.node.clone(),
        field: m.field.clone(),
        gone: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{save, NewChange, SaveError, Saved};
    use crate::items::tests::{field, posts, Posts};
    use crate::revisions::Clash;
    use crate::rights::{Because, Right};
    use crate::sessions::Asked;
    use crate::versions;
    use gesso_core::changes::ChangeSource;
    use gesso_core::content::{Item, ItemStatus};
    use serde_json::json;

    async fn site() -> Posts {
        posts(vec![
            field("title", FieldType::Text, json!({})),
            field("body", FieldType::RichText, json!({})),
            field("notes", FieldType::LongText, json!({})),
        ])
        .await
    }

    /// The smallest description of what `now` replaced, as the editor makes it.
    fn was(before: &str, now: &str) -> Was {
        let (a, b): (Vec<u16>, Vec<u16>) = (
            before.encode_utf16().collect(),
            now.encode_utf16().collect(),
        );
        let most = a.len().min(b.len());
        let start = a.iter().zip(&b).take_while(|(a, b)| a == b).count();
        let ends = a.iter().rev().zip(b.iter().rev());
        let end = (ends.take(most - start))
            .take_while(|(a, b)| a == b)
            .count();
        Was {
            start,
            end,
            text: String::from_utf16(&a[start..a.len() - end]).unwrap(),
        }
    }

    /// One open editor: what it shows, and what it knows of the server.
    struct Tab<'a> {
        posts: &'a Posts,
        item: String,
        name: &'static str,
        base: i64,
        shown: String,
        /// The text that the next save says it was before.
        stood: String,
    }

    impl Tab<'_> {
        async fn send(&self, more: Base<'_>) -> Result<Saved, SaveError> {
            let written = [Written {
                node: self.item.clone(),
                field: "body".into(),
                was: was(&self.stood, &self.shown),
            }];
            let new = NewChange {
                site_id: &self.posts.collection.site_id,
                target: &Target::item(&self.item),
                source: ChangeSource::User,
                patch: vec![Op::Set {
                    id: self.item.clone(),
                    prop: "body".into(),
                    value: json!(self.shown),
                }],
                built: &[],
                created_by: None,
                ip: None,
                keep: true,
                right: Right::Allowed(Because::NoLook),
            };
            let base = Base {
                revision: Some(self.base),
                client: Some(self.name),
                was: &written,
                ..more
            };
            save(&self.posts.pool, Asked::Here, new, base).await
        }

        async fn save(&mut self) -> Saved {
            let saved = self.send(Base::default()).await.unwrap();
            self.stood = self.shown.clone();
            if !saved.behind {
                self.base = saved.revision;
            }
            saved
        }

        async fn clash(&self) -> Clash {
            match self.send(Base::default()).await {
                Err(SaveError::Clash(clash)) => clash,
                other => panic!("{other:?}"),
            }
        }

        async fn load(&mut self) {
            let item = self.posts.body(&self.item).await;
            (self.base, self.shown) = (item.revision, item.data["body"].as_str().unwrap().into());
            self.stood = self.shown.clone();
        }
    }

    impl Posts {
        async fn body(&self, id: &str) -> Item {
            crate::items::get(&self.pool, id).await.unwrap().unwrap()
        }

        fn open<'a>(&'a self, item: &Item, name: &'static str) -> Tab<'a> {
            let text = item.data["body"].as_str().unwrap().to_owned();
            Tab {
                posts: self,
                item: item.id.clone(),
                name,
                base: item.revision,
                stood: text.clone(),
                shown: text,
            }
        }

        async fn write(&self, body: &str) -> Item {
            let data = json!({ "title": "A", "body": body, "notes": "one\ntwo" });
            self.try_add("a", ItemStatus::Draft, data).await.unwrap()
        }

        async fn kept(&self, item: &Item) -> Vec<Value> {
            let rows: Vec<String> = sqlx::query_scalar(
                "SELECT snapshot_json FROM versions WHERE target_id = ? AND name = ?
                 ORDER BY created_at, id",
            )
            .bind(&item.id)
            .bind(versions::NOT_CHOSEN)
            .fetch_all(&self.pool)
            .await
            .unwrap();
            let body =
                |row: &String| serde_json::from_str::<Value>(row).unwrap()["data"]["body"].clone();
            rows.iter().map(body).collect()
        }
    }

    const BODY: &str = "<p>One</p><p>Two</p><p>Three</p>";

    #[tokio::test]
    async fn two_people_write_in_different_paragraphs() {
        let posts = site().await;
        let item = posts.write(BODY).await;
        let (mut ana, mut bo) = (posts.open(&item, "ana"), posts.open(&item, "bo"));
        ana.shown = BODY.replace("One", "One by Ana");
        ana.save().await;
        bo.shown = BODY.replace("Three", "Three by Bo");
        let saved = bo.save().await;
        // Bo's screen does not show Ana's words yet, and the next save of Bo
        // still knows that they are not Bo's to take away.
        assert!(saved.behind);
        bo.shown = BODY.replace("Three", "Three by Bo, and more");
        bo.save().await;
        assert_eq!(
            posts.body(&item.id).await.data["body"],
            "<p>One by Ana</p><p>Two</p><p>Three by Bo, and more</p>"
        );
        assert!(posts.kept(&item).await.is_empty());
    }

    #[tokio::test]
    async fn the_same_paragraph_asks_and_the_other_version_stays_in_the_history() {
        let posts = site().await;
        for keep_mine in [true, false] {
            let item = posts.try_add(
                if keep_mine { "x" } else { "y" },
                ItemStatus::Draft,
                json!({ "title": "A", "body": BODY }),
            );
            let item = item.await.unwrap();
            let (mut ana, mut bo) = (posts.open(&item, "ana"), posts.open(&item, "bo"));
            ana.shown = BODY.replace("One", "Ana").replace("Three", "Third");
            let ana_at = ana.save().await.revision;
            bo.shown = BODY.replace("One", "Bo");
            let clash = bo.clash().await;
            assert_eq!(clash.overlaps.len(), 1);
            assert_eq!(
                clash.meetings[0].places,
                [Both {
                    ours: "<p>Bo</p>".into(),
                    theirs: "<p>Ana</p>".into()
                }]
            );
            assert!(posts.kept(&item).await.is_empty());
            let answer = match keep_mine {
                true => Base {
                    accept: Some(ana_at),
                    ..Base::default()
                },
                false => Base {
                    yields: Some(ana_at),
                    ..Base::default()
                },
            };
            bo.send(answer).await.unwrap();
            let (mine, theirs) = (
                json!("<p>Bo</p><p>Two</p><p>Third</p>"),
                json!("<p>Ana</p><p>Two</p><p>Third</p>"),
            );
            let now = posts.body(&item.id).await.data["body"].clone();
            let (chosen, other) = match keep_mine {
                true => (mine, theirs),
                false => (theirs, mine),
            };
            assert_eq!(now, chosen);
            assert_eq!(posts.kept(&item).await, [other]);
        }
    }

    /// An edit that never arrived may not look like something taken out.
    #[tokio::test]
    async fn a_text_that_was_never_stored_is_not_compared_with() {
        let posts = site().await;
        let item = posts.write(BODY).await;
        let (mut ana, mut bo) = (posts.open(&item, "ana"), posts.open(&item, "bo"));
        ana.shown = BODY.replace("One", "Ana");
        ana.save().await;
        bo.stood = format!("{BODY}<p>Never sent</p>");
        bo.shown = format!("{BODY}<p>Never sent</p><p>More</p>");
        assert!(bo.clash().await.meetings.is_empty());
    }

    /// The screen got the words of the other person, and the answer of the
    /// server says so, but an edit was already on its way.
    #[tokio::test]
    async fn an_edit_made_on_an_older_text_takes_nothing_away() {
        let posts = site().await;
        let item = posts.write(BODY).await;
        let (mut ana, mut bo) = (posts.open(&item, "ana"), posts.open(&item, "bo"));
        ana.shown = BODY.replace("One", "Ana");
        bo.base = ana.save().await.revision;
        bo.shown = BODY.replace("Two", "Bo");
        bo.save().await;
        let now = posts.body(&item.id).await.data["body"].clone();
        assert_eq!(now, "<p>Ana</p><p>Bo</p><p>Three</p>");
    }

    #[tokio::test]
    async fn a_plain_field_that_was_given_up_stays_in_the_history() {
        let posts = site().await;
        let item = posts.write(BODY).await;
        let set = |title: &str| NewChange {
            site_id: &posts.collection.site_id,
            target: Box::leak(Box::new(Target::item(&item.id))),
            source: ChangeSource::User,
            patch: vec![Op::Set {
                id: item.id.clone(),
                prop: "title".into(),
                value: json!(title),
            }],
            built: &[],
            created_by: None,
            ip: None,
            keep: true,
            right: Right::Allowed(Because::NoLook),
        };
        let base = Base {
            revision: Some(item.revision),
            client: Some("ana"),
            ..Base::default()
        };
        let ana = save(&posts.pool, Asked::Here, set("Ana"), base)
            .await
            .unwrap();
        let bo = Base {
            client: Some("bo"),
            ..base
        };
        let err = save(&posts.pool, Asked::Here, set("Bo"), bo).await;
        assert!(matches!(err, Err(SaveError::Clash(_))));
        let bo = Base {
            yields: Some(ana.revision),
            ..bo
        };
        let saved = save(&posts.pool, Asked::Here, set("Bo"), bo).await.unwrap();
        assert!(saved.change.is_none() && saved.behind);
        assert_eq!(posts.body(&item.id).await.data["title"], "Ana");
        let kept: String = sqlx::query_scalar("SELECT snapshot_json FROM versions WHERE name = ?")
            .bind(versions::NOT_CHOSEN)
            .fetch_one(&posts.pool)
            .await
            .unwrap();
        assert!(kept.contains(r#""title":"Bo""#), "{kept}");
    }

    /// Three editors write at random moments, each in paragraphs of their own,
    /// and load what the others wrote now and then. Every word arrives.
    #[tokio::test]
    async fn no_word_goes_missing_however_the_saves_fall() {
        let posts = site().await;
        let start: String = (0..9).map(|n| format!("<p>{n}</p>")).collect();
        let mut seed = 7u32;
        let mut roll = |below: usize| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as usize % below
        };
        for round in 0..12 {
            let data = json!({ "title": "A", "body": start });
            let slug = format!("r{round}");
            let item = posts.try_add(&slug, ItemStatus::Draft, data);
            let item = item.await.unwrap();
            let mut tabs = ["ana", "bo", "cy"].map(|name| posts.open(&item, name));
            let mut words: Vec<String> = Vec::new();
            for step in 0..40 {
                let who = roll(3);
                let tab = &mut tabs[who];
                match roll(4) {
                    0 | 1 => {
                        let word = format!("w{step}x");
                        // Their own: 0, 3, 6 and so on. Sometimes a new one after it.
                        let at = format!("<p>{}", who + 3 * roll(3));
                        let after = tab.shown.find(&at).unwrap();
                        let end = after + tab.shown[after..].find("</p>").unwrap();
                        match roll(3) {
                            0 => {
                                let new = format!("</p><p>new {word}");
                                tab.shown.insert_str(end, &new);
                            }
                            _ => tab.shown.insert_str(end, &format!(" {word}")),
                        }
                        words.push(word);
                    }
                    2 => drop(tab.save().await),
                    _ => {
                        // A screen loads what is new only when all of its own is saved.
                        tab.save().await;
                        tab.load().await;
                    }
                }
            }
            for tab in &mut tabs {
                tab.save().await;
            }
            let body = posts.body(&item.id).await.data["body"].to_string();
            for word in &words {
                assert_eq!(body.matches(word).count(), 1, "{word} in {body}");
            }
            for n in 0..9 {
                assert!(body.contains(&format!("<p>{n}")), "{n} in {body}");
            }
        }
    }
}
