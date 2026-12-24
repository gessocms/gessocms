//! Put files that came later into what was made without them.

use super::*;
use crate::import::jobs::write::{Lost, Tree};
use crate::templates;

impl Run<'_> {
    /// Files that failed at first and are here now. What somebody has changed in
    /// the meantime stays as it is.
    pub(super) async fn fill(&mut self) -> Result<(), Stop> {
        let asked = |e: &&Entry| e.step == Step::File && e.memo.as_deref() == Some(imports::LATE);
        if !self.entries.iter().any(|e| asked(&e)) {
            return Ok(());
        }
        let is_here = |e: &&Entry| matches!(e.outcome, Outcome::Done | Outcome::Reused);
        let late: HashSet<&str> = self
            .entries
            .iter()
            .filter(|e| asked(e) && is_here(e))
            .map(|e| e.source.as_str())
            .collect();
        if !late.is_empty() {
            let mut before = self.files.clone();
            before.retain(|key, _| !late.contains(key.as_str()));
            self.fill_items(&before).await?;
            self.fill_pages(&before).await?;
        }
        let mut tx = self.begin().await?;
        for at in 0..self.entries.len() {
            if asked(&&self.entries[at]) {
                tx = self.pass(tx).await?;
                self.entries[at].memo = None;
                self.settle(&mut tx, at).await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }

    fn made(&self, step: Step) -> Vec<usize> {
        let done = |e: &Entry| e.step == step && e.outcome == Outcome::Done;
        let all = self.entries.iter().enumerate();
        all.filter(|(_, e)| done(e)).map(|(at, _)| at).collect()
    }

    async fn fill_items(&mut self, before: &HashMap<String, File>) -> Result<(), Stop> {
        let bundle = Arc::clone(&self.bundle);
        let index = index(&bundle);
        for chunk in self.made(Step::Item).chunks(BATCH) {
            let mut waiting = Vec::new();
            for &at in chunk {
                let e = &self.entries[at];
                let source = index.get(&(e.collection.as_str(), e.source.as_str()));
                let Some(source) = source else { continue };
                let new = self.draft(e, source, &self.files);
                let old = self.draft(e, source, before);
                if let Some((new, old)) = new.zip(old) {
                    if (&new.data, &new.seo) != (&old.data, &old.seo) {
                        waiting.push((at, new, old));
                    }
                }
            }
            if waiting.is_empty() {
                continue;
            }
            let mut tx = self.begin().await?;
            for (at, new, old) in waiting {
                tx = self.pass(tx).await?;
                let id = self.entries[at].target_id.clone().unwrap_or_default();
                if approvals::is_open(&mut tx, &Target::item(&id)).await? {
                    leave(&mut self.entries[at], IN_REVIEW);
                    self.settle(&mut tx, at).await?;
                    continue;
                }
                let Some(mut item) = items::get_in(&mut tx, &id).await? else {
                    continue;
                };
                let live = item.live.clone();
                let was_same = live
                    .as_ref()
                    .filter(|l| (&l.data, &l.seo) == (&item.data, &item.seo));
                let was_same = was_same.map(|l| l.published_at);
                let is_ours = self.entries[at].revision == Some(item.revision);
                let data = merge(&mut item.data, &new.data, &old.data);
                let seo = merge(&mut item.seo, &new.seo, &old.seo);
                let mut part = tx.begin().await?;
                let by = Author::user(&self.user);
                let stored = items::complete_in(&mut part, &item, &by).await;
                let stored = match (stored, was_same) {
                    (Ok(item), Some(day)) if self.may_publish() => {
                        published::publish_item_since(&mut part, &id, day, day)
                            .await
                            .map(|()| item)
                    }
                    (stored, _) => stored,
                };
                let e = &mut self.entries[at];
                match stored {
                    Ok(item) => {
                        part.commit().await?;
                        if is_ours {
                            e.revision = Some(item.revision);
                        }
                        retell(e, &old.lost, &new.lost, data && seo);
                    }
                    Err(err) => {
                        part.rollback().await?;
                        add_detail(e, &reason(err)?);
                    }
                }
                self.settle(&mut tx, at).await?;
            }
            tx.commit().await?;
        }
        Ok(())
    }

    async fn fill_pages(&mut self, before: &HashMap<String, File>) -> Result<(), Stop> {
        let bundle = Arc::clone(&self.bundle);
        for at in self.made(Step::Page) {
            let e = &self.entries[at];
            let Some(source) = bundle.pages.iter().find(|p| p.path == e.source) else {
                continue;
            };
            let old = self.tree(source, before);
            let new = self.tree(source, &self.files);
            if new.lost.files() == old.lost.files() {
                continue;
            }
            let mut tx = self.begin().await?;
            let e = &self.entries[at];
            let id = e.target_id.clone().unwrap_or_default();
            if approvals::is_open(&mut tx, &Target::page(&id)).await? {
                leave(&mut self.entries[at], IN_REVIEW);
                self.settle(&mut tx, at).await?;
                tx.commit().await?;
                continue;
            }
            let now = imports::present_in(&mut tx, &id).await?;
            let is_ours = now.is_some_and(|now| Some(now.revision) == e.revision);
            let is_public = now.is_some_and(|now| now.live);
            let Some(mut page) = pages::get_in(&mut tx, &id).await? else {
                continue;
            };
            let mut stored = Ok(());
            if is_ours {
                let Tree { tree, seo, .. } = &new;
                (page.tree, page.seo) = (tree.clone(), seo.clone());
                if page.tree.kind == "page" {
                    page.tree.id.clone_from(&page.id);
                }
                templates::as_stored(&mut page.tree);
                let is_live = is_public && self.may_publish();
                stored = self.replace_page(&mut tx, &page, is_live).await;
            }
            let revision = imports::present_in(&mut tx, &id).await?.map(|p| p.revision);
            let e = &mut self.entries[at];
            match stored {
                Ok(()) => {
                    if is_ours {
                        e.revision = revision;
                    }
                    retell(e, &old.lost, &new.lost, is_ours);
                }
                Err(err) => add_detail(e, &reason(err)?),
            }
            self.settle(&mut tx, at).await?;
            tx.commit().await?;
        }
        Ok(())
    }

    async fn replace_page(&self, tx: &mut Tx, page: &Page, live: bool) -> Result<(), DbError> {
        let mut part = tx.begin().await?;
        let (by, right) = (Author::user(&self.user), self.rights.pages);
        pages::complete_in(&mut part, page, &by, right).await?;
        if live {
            published::publish_page_in(&mut part, &page.id, Approval::Required).await?;
        }
        part.commit().await?;
        Ok(())
    }

    fn may_publish(&self) -> bool {
        self.rights.publish && !self.rights.approval
    }
}

/// Take values that are new, where the old ones are still in place. False when
/// one of them is not.
fn merge(
    own: &mut serde_json::Map<String, serde_json::Value>,
    new: &serde_json::Map<String, serde_json::Value>,
    old: &serde_json::Map<String, serde_json::Value>,
) -> bool {
    let mut is_whole = true;
    for (key, value) in new
        .iter()
        .filter(|(key, value)| old.get(*key) != Some(value))
    {
        if own.get(key) == old.get(key) {
            own.insert(key.clone(), value.clone());
        } else {
            is_whole &= own.get(key) == Some(value);
        }
    }
    is_whole
}

const IN_REVIEW: &str = "because it is with somebody for review.";

/// Say why late files are not in something.
fn leave(e: &mut Entry, why: &str) {
    let text =
        format!("The missing files are in the library now. They were not put in here, {why}");
    if !e.detail.as_deref().is_some_and(|d| d.contains(&text)) {
        add_detail(e, &text);
    }
}

/// Say what is missing now instead of what was missing before.
fn retell(e: &mut Entry, old: &Lost, new: &Lost, is_whole: bool) {
    if !is_whole {
        leave(e, "because somebody has changed this since.");
        return;
    }
    let (old, new) = (old.sentence(None), new.sentence(None).unwrap_or_default());
    if let (Some(detail), Some(old)) = (&e.detail, old) {
        let detail = detail.replace(&old, &new);
        e.detail = Some(detail.trim().to_owned()).filter(|d| !d.is_empty());
    }
}
