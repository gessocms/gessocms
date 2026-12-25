//! Put a suggestion onto a draft that went on without it.
//!
//! A suggestion can wait for weeks, much longer than the log of draft revisions
//! reaches back. So a value is not judged by who wrote it since, but by what is
//! there: it is replaced only while it is still the one that the suggestion was
//! made for. Places in the page are worked out with the log as long as there is
//! one, and from the neighbour after that.

use crate::changes::{
    apply_mut, find, invert_op, node_text, stored_op, ChangeError, Node, Op, Patch,
};
use crate::content::ITEM_KIND;
use crate::merge::{field_of, same_value, text_group, Overlap, Shape, Touched, BLOCK};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

/// What was around a suggestion when it was made, as far as its inverse does
/// not hold it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Around {
    /// The neighbours of each block that it inserts or moves, by the place of
    /// the step in the patch.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    places: BTreeMap<usize, Place>,
    /// Texts that belong to one it writes, but have a name of their own:
    /// `(block, name, value)`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    texts: Vec<(String, String, Value)>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Place {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    after: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    before: Option<String>,
    /// What comes before it when neither is there, because they are of a part
    /// of the suggestion that is decided by itself. Empty for the start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    beyond: Option<String>,
}

/// One thing that is no longer what the suggestion was made for.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Difference {
    /// The block, or the item.
    pub node: String,
    /// A field, or [`BLOCK`]. See [`field_of`].
    pub field: String,
    /// The block, or the place it should go to, is not there any more.
    pub gone: bool,
    /// The value it was made for. For a block, its words.
    pub old: Option<Value>,
    pub suggested: Option<Value>,
    pub current: Option<Value>,
}

impl Difference {
    pub fn overlap(&self) -> Overlap {
        Overlap {
            node: self.node.clone(),
            field: self.field.clone(),
            gone: self.gone,
        }
    }
}

/// A stored suggestion.
#[derive(Debug, Clone, Copy)]
pub struct Suggestion<'a> {
    pub patch: &'a [Op],
    pub inverse: &'a [Op],
    /// `None` for one that was made before this was kept.
    pub around: Option<&'a Around>,
}

/// What of a suggestion belongs together and can be decided about by itself:
/// for each step what it is about, and the name of what it is decided with. Both
/// are a block, or a dot and the name of a value of the whole page or item.
/// `tree` is the draft.
///
/// What stands in a new block goes with it, and so does what leaves one that is
/// removed. The cells of a table go together, or its columns would not fit.
pub fn groups(
    tree: &Node,
    Suggestion { patch, inverse, .. }: Suggestion<'_>,
) -> Vec<(String, String)> {
    /// Each name, and one that it belongs to.
    #[derive(Default)]
    struct Joined(HashMap<String, String>);
    impl Joined {
        fn top<'a>(&'a self, mut name: &'a str) -> &'a str {
            while let Some(next) = self.0.get(name) {
                name = next;
            }
            name
        }
        fn join(&mut self, to: &str, name: &str) {
            let (to, name) = (self.top(to).to_owned(), self.top(name).to_owned());
            if to != name {
                self.0.insert(name, to);
            }
        }
    }
    fn rows<'a>(node: &'a Node, out: &mut HashMap<&'a str, &'a str>) {
        for child in &node.children {
            if node.kind == "table" {
                out.insert(&child.id, &node.id);
            }
            rows(child, out);
        }
    }
    let mut table_of = HashMap::new();
    rows(tree, &mut table_of);
    let mut joined = Joined::default();
    let mut names = Vec::with_capacity(patch.len());
    // Where a step takes a block from and puts it.
    let mut ways = Vec::new();
    // Blocks that come or go with another one.
    let mut whole = HashSet::new();
    for (at, op) in patch.iter().enumerate() {
        let back = inverse.len().checked_sub(at + 1).map(|at| &inverse[at]);
        let name = match op {
            Op::Insert { node, .. } => &node.id,
            Op::Set { id, prop, .. } | Op::Unset { id, prop } if *id == tree.id => {
                names.push(format!(".{prop}"));
                continue;
            }
            Op::Remove { id }
            | Op::Move { id, .. }
            | Op::Set { id, .. }
            | Op::Unset { id, .. }
            | Op::SetStyle { id, .. }
            | Op::UnsetStyle { id, .. }
            | Op::SetContent { id, .. }
            | Op::SetBinding { id, .. } => id,
        };
        names.push(name.clone());
        let old = match (op, back) {
            (Op::Insert { node, .. }, _) | (Op::Remove { .. }, Some(Op::Insert { node, .. })) => {
                Some(node)
            }
            _ => None,
        };
        if let Some(old) = old {
            let mut inside = HashSet::new();
            collect(old, &mut inside);
            inside.iter().for_each(|id| joined.join(name, id));
            whole.extend(inside);
        }
        if let Op::Remove { id } = op {
            whole.insert(id.clone());
        }
        for step in [Some(op), back].into_iter().flatten() {
            if let Op::Insert { parent, .. } | Op::Move { parent, .. } = step {
                ways.push((name.clone(), parent.clone()));
            }
        }
    }
    for (name, parent) in &ways {
        if whole.contains(parent) {
            joined.join(parent, name);
        } else if let Some(table) = table_of.get(parent.as_str()) {
            joined.join(table, name);
        }
    }
    let with = |name: String| {
        let top = joined.top(&name).to_owned();
        (name, top)
    };
    names.into_iter().map(with).collect()
}

/// One of the two halves of [`split`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Half {
    pub patch: Patch,
    pub inverse: Patch,
    pub around: Around,
}

/// The steps for which `out` says true, and the others. Each half can be kept
/// without the other one, and goes by the neighbours of its blocks: their
/// places counted the blocks of both. `None` for a suggestion of which nobody
/// knows what it was made on.
pub fn split(
    Suggestion {
        patch,
        inverse,
        around,
    }: Suggestion<'_>,
    out: &[bool],
) -> Option<(Half, Half)> {
    if inverse.len() != patch.len() || out.len() != patch.len() {
        return None;
    }
    let around = around.cloned().unwrap_or_default();
    let mut halves = [Half::default(), Half::default()];
    // Where the blocks of each half are put.
    let mut put: [HashMap<&str, usize>; 2] = Default::default();
    for (at, (op, back)) in patch.iter().zip(inverse.iter().rev()).enumerate() {
        let side = usize::from(!out[at]);
        let half = &mut halves[side];
        if let Some(place) = around.places.get(&at) {
            let mut place = place.clone();
            let theirs = &put[1 - side];
            let step = |id: &Option<String>| id.as_deref().and_then(|id| theirs.get(id));
            if step(&place.after).or(step(&place.before)).is_some() {
                let mut beyond = place.beyond.take().or(place.after.clone());
                while let Some(other) = step(&beyond) {
                    let next = around.places.get(other);
                    beyond = next.and_then(|place| place.after.clone());
                }
                place.beyond = Some(beyond.unwrap_or_default());
            }
            half.around.places.insert(half.patch.len(), place);
        }
        match op {
            Op::Insert { node, .. } => drop(put[side].insert(&node.id, at)),
            Op::Move { id, .. } => drop(put[side].insert(id, at)),
            _ => {}
        }
        if let Some((id, _)) = field_of(op, false) {
            let texts = around.texts.iter().filter(|(block, _, _)| block == id);
            for text in texts {
                if !half.around.texts.contains(text) {
                    half.around.texts.push(text.clone());
                }
            }
        }
        half.patch.push(op.clone());
        half.inverse.push(back.clone());
    }
    let [mut left_out, mut rest] = halves;
    left_out.inverse.reverse();
    rest.inverse.reverse();
    Some((left_out, rest))
}

/// What to remember about the state a patch was made on.
pub fn around(tree: &Node, patch: &[Op]) -> Result<Around, ChangeError> {
    let item = tree.kind == ITEM_KIND;
    let mut now = tree.clone();
    let mut out = Around::default();
    let mut noted = HashSet::new();
    let mut new = HashSet::new();
    for (at, op) in patch.iter().map(stored_op).enumerate() {
        if let Some((id, field)) = field_of(&op, item).filter(|(id, _)| !new.contains(*id)) {
            if field == "text" && !item && noted.insert(id.to_owned()) {
                let node = find(&now, id).ok_or(ChangeError::NodeNotFound)?;
                let texts = texts(node).map(|(k, v)| (id.to_owned(), k.clone(), v.clone()));
                out.texts.extend(texts);
            }
        }
        if let Op::Insert { node, .. } = &op {
            new.insert(node.id.clone());
        }
        apply_mut(&mut now, std::slice::from_ref(&op))?;
        if let Op::Insert { parent, index, .. } | Op::Move { parent, index, .. } = &op {
            let kids = find(&now, parent).map_or(&[][..], |p| &p.children);
            let at_index = *index as usize;
            let id = |i: Option<usize>| i.and_then(|i| kids.get(i)).map(|kid| kid.id.clone());
            let place = Place {
                after: id(at_index.checked_sub(1)),
                before: id(at_index.checked_add(1)),
                beyond: None,
            };
            out.places.insert(at, place);
        }
    }
    // What the patch itself writes is in its inverse.
    let own: HashSet<(String, String)> = patch
        .iter()
        .map(stored_op)
        .filter_map(|op| match op {
            Op::Set { id, prop, .. } | Op::Unset { id, prop } => Some((id, prop)),
            _ => None,
        })
        .collect();
    out.texts
        .retain(|(id, key, _)| !own.contains(&(id.clone(), key.clone())));
    Ok(out)
}

fn texts(node: &Node) -> impl Iterator<Item = (&String, &Value)> {
    node.props
        .iter()
        .filter(|(key, _)| text_group(key, false) == "text")
}

/// The words of a block, for somebody who has to compare two of them.
fn words(node: &Node) -> Value {
    fn walk(node: &Node, out: &mut Vec<String>) {
        out.extend(node_text(node).filter(|text| !text.trim().is_empty()));
        for child in &node.children {
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    walk(node, &mut out);
    Value::String(out.join("\n"))
}

/// The value that an op leaves behind.
fn value_of(op: &Op) -> Option<Value> {
    match op {
        Op::Set { value, .. } | Op::SetStyle { value, .. } => Some(value.clone()),
        Op::SetContent { content, .. } => content.clone().map(Value::String),
        Op::SetBinding { binding, .. } => serde_json::to_value(binding).ok(),
        Op::Insert { node, .. } => Some(words(node)),
        _ => None,
    }
}

/// The one value an op writes: its block, and which of its values. Taken from
/// the inverse, which names it as it is stored.
fn slot(op: &Op) -> Option<(String, String)> {
    Some(match op {
        Op::Set { id, prop, .. } | Op::Unset { id, prop } => (id.clone(), format!("prop {prop}")),
        Op::SetStyle { id, prop, .. } | Op::UnsetStyle { id, prop } => {
            (id.clone(), format!("style {prop}"))
        }
        Op::SetContent { id, .. } => (id.clone(), "content".into()),
        Op::SetBinding { id, .. } => (id.clone(), "binding".into()),
        Op::Insert { .. } | Op::Remove { .. } | Op::Move { .. } => return None,
    })
}

struct Desk<'a> {
    /// The draft with the steps taken so far.
    now: Node,
    shape: Shape,
    /// The order of the blocks as the suggestion saw it, while the log knows it.
    then: Option<Shape>,
    /// Blocks that somebody moved since then.
    moved: HashSet<&'a str>,
    out: Patch,
    differences: Vec<Difference>,
}

/// Rewrite a suggestion so that it does on `current` what it was made to do, or
/// say what stands in the way.
///
/// `log` holds every write since then, oldest first, or `None` when nobody
/// knows them all. With `insist` somebody has seen the differences and wants
/// the suggestion all the same: it replaces what is there, and parts whose
/// place is gone are left out.
pub fn fit(
    current: &Node,
    suggestion: Suggestion<'_>,
    log: Option<&[Touched]>,
    insist: bool,
) -> Result<Result<Patch, Vec<Difference>>, ChangeError> {
    if suggestion.inverse.len() != suggestion.patch.len() {
        let patch = suggestion.patch.iter().map(stored_op).collect();
        return Ok(if insist { Ok(patch) } else { Err(Vec::new()) });
    }
    let (patch, differences) = fit_rest(current, suggestion, log, insist)?;
    Ok(match differences.is_empty() {
        true => Ok(patch),
        false => Err(differences),
    })
}

/// [`fit`], but what somebody changed since then stays theirs and the rest of
/// the suggestion still fits: the patch for that, and what it leaves out.
pub fn fit_rest(
    current: &Node,
    suggestion: Suggestion<'_>,
    log: Option<&[Touched]>,
    insist: bool,
) -> Result<(Patch, Vec<Difference>), ChangeError> {
    let Suggestion {
        patch,
        inverse,
        around,
    } = suggestion;
    let item = current.kind == ITEM_KIND;
    let patch: Patch = patch.iter().map(stored_op).collect();
    if inverse.len() != patch.len() {
        return Err(ChangeError::NodeNotFound);
    }
    let steps = || patch.iter().zip(inverse.iter().rev());
    // A field that is written twice counts with its last value.
    let last: HashMap<_, _> = steps()
        .filter_map(|(op, back)| Some((slot(back)?, op)))
        .collect();
    let own: HashSet<(String, String)> = inverse
        .iter()
        .filter_map(|back| match back {
            Op::Set { id, prop, .. } | Op::Unset { id, prop } => Some((id.clone(), prop.clone())),
            _ => None,
        })
        .collect();
    let mut desk = Desk {
        now: current.clone(),
        shape: Shape::of(current),
        then: log.map(|log| {
            let mut then = Shape::of(current);
            log.iter().rev().for_each(|write| then.rewind(write));
            then
        }),
        moved: log
            .into_iter()
            .flatten()
            .flat_map(|t| &t.left)
            .filter(|l| !l.gone)
            .map(|l| l.id.as_str())
            .collect(),
        out: Vec::with_capacity(patch.len()),
        differences: Vec::new(),
    };
    // Blocks that this patch brings, and those that found no place.
    let (mut new, mut lost) = (HashSet::new(), HashSet::new());
    // Whether to write a value that was looked at before.
    let mut writes: HashMap<(String, String), bool> = HashMap::new();

    for (at, (op, back)) in steps().enumerate() {
        if let (Some(slot), Some((id, field))) = (slot(back), field_of(op, item)) {
            if lost.contains(id) {
                continue;
            }
            let write = if new.contains(id) {
                true
            } else if let Some(write) = writes.get(&slot) {
                *write
            } else {
                let write = desk.value((op, back), &field, last[&slot], (around, &own), insist)?;
                writes.insert(slot, write);
                write
            };
            if write {
                desk.take(op.clone())?;
            }
            continue;
        }
        let place = around.and_then(|around| around.places.get(&at));
        match op {
            Op::Insert {
                parent,
                index,
                node,
            } => {
                if lost.contains(parent) || !desk.insert((parent, *index), node, place, insist)? {
                    collect(node, &mut lost);
                } else {
                    collect(node, &mut new);
                }
            }
            Op::Remove { id } if !lost.contains(id) => desk.remove(id, back, insist)?,
            Op::Move { id, parent, index } if !lost.contains(id) && !lost.contains(parent) => {
                desk.move_to(id, (parent, *index), back, place, insist)?;
            }
            _ => {}
        }
    }
    Ok((desk.out, desk.differences))
}

fn collect(node: &Node, out: &mut HashSet<String>) {
    out.insert(node.id.clone());
    for child in &node.children {
        collect(child, out);
    }
}

impl Desk<'_> {
    fn differs(
        &mut self,
        node: &str,
        field: &str,
        gone: bool,
        [old, suggested, current]: [Option<Value>; 3],
    ) {
        self.differences.push(Difference {
            node: node.to_owned(),
            field: field.to_owned(),
            gone,
            old,
            suggested,
            current,
        });
    }

    fn take(&mut self, op: Op) -> Result<(), ChangeError> {
        apply_mut(&mut self.now, std::slice::from_ref(&op))?;
        self.out.push(op);
        Ok(())
    }

    /// Whether the suggestion may write this value.
    fn value(
        &mut self,
        (op, back): (&Op, &Op),
        field: &str,
        last: &Op,
        (around, own): (Option<&Around>, &HashSet<(String, String)>),
        insist: bool,
    ) -> Result<bool, ChangeError> {
        let item = self.now.kind == ITEM_KIND;
        let Some((id, _)) = field_of(op, item) else {
            return Ok(false);
        };
        let Some(node) = find(&self.now, id) else {
            if !insist {
                self.differs(id, field, true, [value_of(back), value_of(last), None]);
            }
            return Ok(false);
        };
        let here = invert_op(&self.now, op)?;
        if here != *back {
            if same_value(&self.now, last) {
                return Ok(false);
            }
            if !insist {
                let values = [value_of(back), value_of(last), value_of(&here)];
                self.differs(id, field, false, values);
            }
            return Ok(insist);
        }
        // Somebody may have written the text of the block under its other name.
        if let (Some(around), "text", false, false) = (around, field, item, insist) {
            let others = |key: &str| !own.contains(&(id.to_owned(), key.to_owned()));
            let then: BTreeMap<&str, &Value> = around
                .texts
                .iter()
                .filter(|(block, key, _)| block == id && others(key))
                .map(|(_, key, value)| (key.as_str(), value))
                .collect();
            let now: BTreeMap<&str, &Value> = texts(node)
                .filter(|(key, _)| others(key))
                .map(|(key, value)| (key.as_str(), value))
                .collect();
            if then != now {
                let was = |texts: &BTreeMap<&str, &Value>, but: &BTreeMap<&str, &Value>| {
                    let mut texts = texts.iter().filter(|(key, v)| but.get(*key) != Some(v));
                    texts.next().map(|(_, value)| (*value).clone())
                };
                let values = [was(&then, &now), value_of(last), was(&now, &then)];
                self.differs(id, field, false, values);
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Where a block belongs among the children of `parent` now. `None` when
    /// what it stood next to is gone.
    fn place(&self, parent: &str, index: u32, place: Option<&Place>) -> Option<u32> {
        let kids = self.shape.kids(parent);
        if let Some(then) = &self.then {
            return Some(self.shape.place(then, parent, index).min(kids.len() as u32));
        }
        let Some(place) = place else {
            return Some(index.min(kids.len() as u32));
        };
        let find = |id: &Option<String>| {
            let id = id.as_ref()?;
            kids.iter().position(|kid| kid == id)
        };
        let at = match (find(&place.after), find(&place.before)) {
            (Some(at), _) => at + 1,
            (None, Some(at)) => at,
            (None, None) if place.beyond.as_deref() == Some("") => 0,
            (None, None) if place.beyond.is_some() => find(&place.beyond)? + 1,
            (None, None) if place.after.is_none() && place.before.is_none() => kids.len(),
            (None, None) => return None,
        };
        Some(at as u32)
    }

    fn attach(&mut self, node: &Node, parent: &str, at: u32, then_at: u32) {
        let shapes = [(Some(&mut self.shape), at), (self.then.as_mut(), then_at)];
        for (shape, at) in shapes {
            let Some(shape) = shape else { continue };
            shape.attach(&node.id, parent, at as usize);
            shape.grow(node);
        }
    }

    /// Whether the block is on the page after this step.
    fn insert(
        &mut self,
        (parent, index): (&str, u32),
        node: &Node,
        place: Option<&Place>,
        insist: bool,
    ) -> Result<bool, ChangeError> {
        if let Some(there) = find(&self.now, &node.id) {
            if there != node && !insist {
                let current = Some(words(there));
                self.differs(&node.id, BLOCK, false, [None, Some(words(node)), current]);
            }
            // It came back by another way, and what it is now stays.
            return Ok(false);
        }
        let at = match self.shape.has(parent) {
            true => self.place(parent, index, place),
            false => None,
        };
        let Some(at) = at else {
            if !insist {
                self.differs(parent, BLOCK, true, [None, Some(words(node)), None]);
            }
            return Ok(false);
        };
        self.take(Op::Insert {
            parent: parent.to_owned(),
            index: at,
            node: node.clone(),
        })?;
        self.attach(node, parent, at, index);
        Ok(true)
    }

    fn remove(&mut self, id: &str, back: &Op, insist: bool) -> Result<(), ChangeError> {
        // Somebody else removed it too.
        if let Some(node) = find(&self.now, id) {
            let Op::Insert { node: old, .. } = back else {
                return Ok(());
            };
            if node != old && !insist {
                let current = Some(words(node));
                self.differs(id, BLOCK, false, [Some(words(old)), None, current]);
                return Ok(());
            }
            self.take(Op::Remove { id: id.to_owned() })?;
        }
        self.shape.drop_subtree(id);
        if let Some(then) = &mut self.then {
            then.drop_subtree(id);
        }
        Ok(())
    }

    fn move_to(
        &mut self,
        id: &str,
        (parent, index): (&str, u32),
        back: &Op,
        place: Option<&Place>,
        insist: bool,
    ) -> Result<(), ChangeError> {
        let found = find(&self.now, id).map(words);
        let inside = self.shape.subtree(id).iter().any(|kid| kid == parent);
        if found.is_none() || inside || !self.shape.has(parent) {
            if !insist {
                let gone = if found.is_none() { id } else { parent };
                self.differs(gone, BLOCK, true, [found.clone(), found, None]);
            }
            return Ok(());
        }
        let from = self.shape.parent_of(id).map(str::to_owned);
        let as_seen = matches!(back, Op::Move { parent, .. } if from.as_ref() == Some(parent))
            && !self.moved.contains(id);
        let was_at =
            (self.shape.kids(from.as_deref().unwrap_or_default()).iter()).position(|kid| kid == id);
        self.shape.detach(id);
        if let Some(then) = &mut self.then {
            then.detach(id);
        }
        let at = self.place(parent, index, place);
        let stays = from.as_deref() == Some(parent) && at.map(|at| at as usize) == was_at;
        if !stays && !insist && (!as_seen || at.is_none()) {
            self.differs(id, BLOCK, at.is_none(), [found.clone(), found, None]);
        }
        // Where it does not go, it stays, so that later steps find it.
        let (to, at) = match at {
            Some(at) if as_seen || insist => {
                if !stays {
                    self.out.push(Op::Move {
                        id: id.to_owned(),
                        parent: parent.to_owned(),
                        index: at,
                    });
                }
                (parent, at)
            }
            _ => (
                from.as_deref().unwrap_or_default(),
                was_at.unwrap_or_default() as u32,
            ),
        };
        apply_mut(
            &mut self.now,
            &[Op::Move {
                id: id.to_owned(),
                parent: to.to_owned(),
                index: at,
            }],
        )?;
        self.shape.attach(id, to, at as usize);
        if let Some(then) = &mut self.then {
            then.attach(id, parent, index as usize);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::{apply, invert};
    use crate::merge::diff;
    use serde_json::json;

    fn tree() -> Node {
        serde_json::from_value(json!({
            "id": "page", "kind": "page", "children": [
                { "id": "hero", "kind": "section", "children": [
                    { "id": "title", "kind": "heading", "props": { "text": "Hello", "level": 1 } },
                    { "id": "lead", "kind": "text", "props": { "text": "Lead" } },
                    { "id": "cta", "kind": "button", "props": { "label": "Go", "href": "/a" } }
                ] },
                { "id": "about", "kind": "section", "children": [
                    { "id": "bio", "kind": "text", "props": { "text": "Bio" } }
                ] },
                { "id": "foot", "kind": "section" }
            ]
        }))
        .unwrap()
    }

    fn ops(v: Value) -> Patch {
        serde_json::from_value(v).unwrap()
    }

    fn kids(tree: &Node, id: &str) -> Vec<String> {
        let kids = &find(tree, id).unwrap().children;
        kids.iter().map(|kid| kid.id.clone()).collect()
    }

    fn text(tree: &Node, id: &str) -> Value {
        find(tree, id).unwrap().props["text"].clone()
    }

    fn leaf(id: &str) -> Value {
        json!({ "id": id, "kind": "text", "props": { "text": id }, "children": [] })
    }

    /// `ours` was suggested on [`tree`]. Then others wrote `theirs`, and now it
    /// is kept. The answer has to be the same with the log and without it.
    fn keep(theirs: &[Value], ours: Value, insist: bool) -> Result<Node, Vec<Difference>> {
        let ours = ops(ours);
        let (inverse, around) = (
            invert(&tree(), &ours).unwrap(),
            around(&tree(), &ours).unwrap(),
        );
        let (mut now, mut log) = (tree(), Vec::new());
        for patch in theirs {
            let next = apply(&now, &ops(patch.clone())).unwrap();
            log.push(diff(&now, &next));
            now = next;
        }
        let suggestion = Suggestion {
            patch: &ours,
            inverse: &inverse,
            around: Some(&around),
        };
        let mut done = [Some(&*log), None].map(|log| {
            let fitted = fit(&now, suggestion, log, insist).unwrap();
            fitted.map(|patch| apply(&now, &patch).unwrap())
        });
        assert_eq!(done[0], done[1], "with the log and without");
        std::mem::replace(&mut done[0], Err(Vec::new()))
    }

    fn set(id: &str, prop: &str, value: impl Into<Value>) -> Value {
        json!([{ "op": "set", "id": id, "prop": prop, "value": value.into() }])
    }

    /// The names of what can be decided about by itself in a suggestion.
    fn named(tree: &Node, ours: &Patch) -> Vec<String> {
        let inverse = invert(tree, ours).unwrap();
        let suggestion = Suggestion {
            patch: ours,
            inverse: &inverse,
            around: None,
        };
        let all = groups(tree, suggestion).into_iter();
        all.map(|(_, name)| name).collect()
    }

    #[test]
    fn what_belongs_together_is_decided_together() {
        let ours = ops(json!([
            { "op": "set", "id": "title", "prop": "text", "value": "Hi" },
            { "op": "set_style", "id": "title", "prop": "color", "value": "#ff0000" },
            { "op": "set", "id": "lead", "prop": "text", "value": "More" },
            { "op": "insert", "parent": "about", "index": 0, "node": { "id": "box", "kind": "container", "children": [leaf("in")] } },
            { "op": "set", "id": "in", "prop": "text", "value": "Inside" },
            { "op": "move", "id": "cta", "parent": "box", "index": 0 },
            { "op": "move", "id": "bio", "parent": "foot", "index": 0 },
            { "op": "remove", "id": "about" },
        ]));
        let names = named(&tree(), &ours);
        assert_eq!(names[..3], ["title", "title", "lead"]);
        // The new box is in what is removed later, and so was the text.
        assert!(names[3..].iter().all(|name| *name == names[3]), "{names:?}");
        assert!(!names[..3].contains(&names[3]));
        // Every field of an entry is one by itself.
        let item: Node = serde_json::from_value(json!({ "id": "i", "kind": "item" })).unwrap();
        let ours = [set("i", "body", "x"), set("i", "$slug", "y")];
        let ours: Patch = ours.into_iter().flat_map(ops).collect();
        assert_eq!(named(&item, &ours), [".body", ".$slug"]);
    }

    #[test]
    fn the_cells_of_a_table_go_together_and_its_rows_do_not() {
        let row = |id: &str| json!({ "id": id, "kind": "container", "children": [leaf(&format!("{id}1")), leaf(&format!("{id}2"))] });
        let tree: Node = serde_json::from_value(json!({
            "id": "page", "kind": "page", "children": [
                { "id": "t", "kind": "table", "children": [row("a"), row("b")] }
            ]
        }))
        .unwrap();
        let ours = ops(json!([
            { "op": "remove", "id": "a2" },
            { "op": "remove", "id": "b2" },
            { "op": "set", "id": "a1", "prop": "text", "value": "New" },
            { "op": "insert", "parent": "t", "index": 2, "node": row("c") },
            { "op": "move", "id": "b", "parent": "t", "index": 0 },
        ]));
        assert_eq!(named(&tree, &ours), ["t", "t", "a1", "c", "b"]);
    }

    #[test]
    fn each_half_of_a_suggestion_can_be_kept_without_the_other() {
        let new = |at: usize, id: &str| json!({ "op": "insert", "parent": "about", "index": at, "node": leaf(id) });
        let ours = ops(json!([
            new(1, "one"), new(2, "two"), new(3, "three"), new(0, "zero"), new(0, "first"),
            { "op": "set", "id": "bio", "prop": "text", "value": "Better" },
            { "op": "move", "id": "cta", "parent": "about", "index": 4 },
        ]));
        let inverse = invert(&tree(), &ours).unwrap();
        let around = around(&tree(), &ours).unwrap();
        let whole = Suggestion {
            patch: &ours,
            inverse: &inverse,
            around: Some(&around),
        };
        assert_eq!(
            kids(&apply(&tree(), &ours).unwrap(), "about"),
            ["first", "zero", "bio", "one", "cta", "two", "three"]
        );
        let keep = |tree: &Node, half: &Half| {
            let half = Suggestion {
                patch: &half.patch,
                inverse: &half.inverse,
                around: Some(&half.around),
            };
            let (patch, not) = fit_rest(tree, half, None, false).unwrap();
            assert_eq!(not, [], "nobody else wrote anything");
            apply(tree, &patch).unwrap()
        };
        let order = ["first", "zero", "bio", "one", "cta", "two", "three"];
        for bits in 0..128_u32 {
            let out: Vec<bool> = (0..7).map(|at| bits >> at & 1 == 1).collect();
            let (left, rest) = split(whole, &out).unwrap();
            let ids = ["one", "two", "three", "zero", "first", "", "cta"];
            let without = |half: bool| -> Vec<&str> {
                let gone = |id: &&str| {
                    ids.iter()
                        .position(|one| one == id)
                        .is_some_and(|at| out[at] != half)
                };
                order.iter().copied().filter(|id| !gone(id)).collect()
            };
            let kept = keep(&tree(), &rest);
            assert_eq!(kids(&kept, "about"), without(false), "{out:?}");
            assert_eq!(
                kids(&keep(&tree(), &left), "about"),
                without(true),
                "{out:?}"
            );
            // And what was left out can still come after the rest.
            let both = keep(&kept, &left);
            let mut all = kids(&both, "about");
            assert_eq!(text(&both, "bio"), json!("Better"));
            all.sort();
            let mut want = order.map(str::to_owned).to_vec();
            want.sort();
            assert_eq!(all, want, "{out:?}");
        }
    }

    #[test]
    fn a_value_is_replaced_only_while_it_is_the_one_that_was_seen() {
        let ours = || set("lead", "text", "Better");
        assert_eq!(
            text(&keep(&[], ours(), false).unwrap(), "lead"),
            json!("Better")
        );
        // Others are free to change everything else.
        let elsewhere = [set("title", "text", "Hi"), set("lead", "look", "small")];
        let kept = keep(&elsewhere, ours(), false).unwrap();
        assert_eq!(
            (text(&kept, "title"), text(&kept, "lead")),
            (json!("Hi"), json!("Better"))
        );
        // Written and put back: nothing of anybody is lost.
        let back = [set("lead", "text", "X"), set("lead", "text", "Lead")];
        assert!(keep(&back, ours(), false).is_ok());
        // Somebody had the same idea.
        let same = keep(&[ours()], ours(), false).unwrap();
        assert_eq!(text(&same, "lead"), json!("Better"));

        let theirs = [set("lead", "text", "Typed by a person")];
        let differences = keep(&theirs, ours(), false).unwrap_err();
        assert_eq!(
            differences,
            [Difference {
                node: "lead".into(),
                field: "text".into(),
                gone: false,
                old: Some(json!("Lead")),
                suggested: Some(json!("Better")),
                current: Some(json!("Typed by a person")),
            }]
        );
        let kept = keep(&theirs, ours(), true).unwrap();
        assert_eq!(text(&kept, "lead"), json!("Better"));
    }

    #[test]
    fn the_same_text_under_another_name_is_not_hidden() {
        let theirs = [json!([
            { "op": "set", "id": "lead", "prop": "rich", "value": true }
        ])];
        let differences = keep(&theirs, set("lead", "text", "Better"), false).unwrap_err();
        assert_eq!(differences[0].field, "text");
        // A button has one text under two names.
        let theirs = [set("cta", "text", "Buy")];
        let differences = keep(&theirs, set("cta", "label", "Order"), false).unwrap_err();
        assert_eq!(differences[0].current, Some(json!("Buy")));
    }

    #[test]
    fn a_field_written_twice_counts_with_its_last_value() {
        let ours = json!([
            { "op": "set", "id": "lead", "prop": "text", "value": "One" },
            { "op": "set", "id": "lead", "prop": "text", "value": "Two" },
        ]);
        let kept = keep(&[set("lead", "text", "Two")], ours.clone(), false).unwrap();
        assert_eq!(text(&kept, "lead"), json!("Two"));
        let differences = keep(&[set("lead", "text", "One")], ours, false).unwrap_err();
        assert_eq!(differences.len(), 1);
        assert_eq!(differences[0].suggested, Some(json!("Two")));
    }

    #[test]
    fn a_block_goes_only_with_what_was_seen_in_it() {
        let ours = || json!([{ "op": "remove", "id": "about" }]);
        assert_eq!(
            kids(&keep(&[], ours(), false).unwrap(), "page"),
            ["hero", "foot"]
        );
        let theirs = [set("bio", "text", "Written since")];
        let differences = keep(&theirs, ours(), false).unwrap_err();
        assert_eq!(
            (&differences[0].old, &differences[0].current),
            (&Some(json!("Bio")), &Some(json!("Written since")))
        );
        assert!(keep(&[ours()], ours(), false).is_ok());
    }

    #[test]
    fn a_block_that_is_gone_is_named_and_left_out_on_demand() {
        let theirs = [json!([{ "op": "remove", "id": "lead" }])];
        let ours = json!([
            { "op": "set", "id": "lead", "prop": "text", "value": "Better" },
            { "op": "set", "id": "title", "prop": "text", "value": "Hi" },
        ]);
        let differences = keep(&theirs, ours.clone(), false).unwrap_err();
        assert_eq!((differences.len(), differences[0].gone), (1, true));
        let kept = keep(&theirs, ours, true).unwrap();
        assert_eq!(text(&kept, "title"), json!("Hi"));

        // A new block whose section is gone, with an edit of that block.
        let theirs = [json!([{ "op": "remove", "id": "about" }])];
        let ours = json!([
            { "op": "insert", "parent": "about", "index": 1, "node": leaf("n") },
            { "op": "set", "id": "n", "prop": "text", "value": "x" },
        ]);
        let differences = keep(&theirs, ours.clone(), false).unwrap_err();
        assert_eq!((&*differences[0].node, differences.len()), ("about", 1));
        assert!(keep(&theirs, ours, true).is_ok());
    }

    #[test]
    fn new_and_moved_blocks_stay_with_their_neighbour() {
        let above = [json!([
            { "op": "insert", "parent": "hero", "index": 0, "node": leaf("a") },
            { "op": "insert", "parent": "hero", "index": 1, "node": leaf("b") },
        ])];
        let ours = json!([{ "op": "insert", "parent": "hero", "index": 2, "node": leaf("n") }]);
        let kept = keep(&above, ours, false).unwrap();
        assert_eq!(kids(&kept, "hero"), ["a", "b", "title", "lead", "n", "cta"]);

        let ours = json!([{ "op": "move", "id": "bio", "parent": "hero", "index": 1 }]);
        let kept = keep(&above, ours.clone(), false).unwrap();
        assert_eq!(
            kids(&kept, "hero"),
            ["a", "b", "title", "bio", "lead", "cta"]
        );
        // Somebody put it elsewhere.
        let theirs = [json!([{ "op": "move", "id": "bio", "parent": "foot", "index": 0 }])];
        let differences = keep(&theirs, ours.clone(), false).unwrap_err();
        assert_eq!(
            (&*differences[0].node, &*differences[0].field),
            ("bio", BLOCK)
        );
        assert_eq!(
            keep(std::slice::from_ref(&ours), ours.clone(), false).unwrap(),
            { apply(&tree(), &ops(ours)).unwrap() }
        );
    }

    #[test]
    fn without_the_log_a_place_whose_neighbours_are_gone_is_named() {
        let ours =
            ops(json!([{ "op": "insert", "parent": "about", "index": 1, "node": leaf("n") }]));
        let inverse = invert(&tree(), &ours).unwrap();
        let seen = around(&tree(), &ours).unwrap();
        let theirs = ops(json!([
            { "op": "remove", "id": "bio" },
            { "op": "insert", "parent": "about", "index": 0, "node": leaf("other") },
        ]));
        let now = apply(&tree(), &theirs).unwrap();
        let suggestion = Suggestion {
            patch: &ours,
            inverse: &inverse,
            around: Some(&seen),
        };
        let differences = fit(&now, suggestion, None, false).unwrap().unwrap_err();
        assert!(differences[0].gone);
        // One from before the neighbour was kept goes to the place it names.
        let old = Suggestion {
            around: None,
            ..suggestion
        };
        let patch = fit(&now, old, None, false).unwrap().unwrap();
        assert_eq!(kids(&apply(&now, &patch).unwrap(), "about"), ["other", "n"]);
    }

    #[test]
    fn random_edits_of_others_are_never_lost() {
        let mut seed = 7u64;
        let mut roll = move |n: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) % n
        };
        let blocks = ["hero", "title", "lead", "cta", "about", "bio", "foot"];
        let sections = ["page", "hero", "about", "foot"];
        let mut clashes = 0;
        for round in 0..3000 {
            let mut edits = |who: &str, n: u64| {
                let (mut tree, mut out) = (tree(), Vec::new());
                for i in 0..n {
                    let id = blocks[roll(7) as usize];
                    let parent = sections[roll(4) as usize];
                    let at = roll(3) as u32;
                    let op = match roll(5) {
                        0 | 1 => {
                            json!({ "op": "set", "id": id, "prop": "text", "value": format!("{who}{i}") })
                        }
                        2 => json!({ "op": "remove", "id": id }),
                        3 => json!({ "op": "move", "id": id, "parent": parent, "index": at }),
                        _ => {
                            json!({ "op": "insert", "parent": parent, "index": at, "node": leaf(&format!("{who}n{i}")) })
                        }
                    };
                    let op = ops(json!([op]));
                    if let Ok(next) = apply(&tree, &op) {
                        tree = next;
                        out.extend(op);
                    }
                }
                (tree, out)
            };
            let (now, theirs) = edits("t", 1 + round % 4);
            let (_, ours) = edits("o", 1 + round % 3);
            if ours.is_empty() {
                continue;
            }
            let base = tree();
            let (inverse, seen) = (invert(&base, &ours).unwrap(), around(&base, &ours).unwrap());
            let suggestion = Suggestion {
                patch: &ours,
                inverse: &inverse,
                around: Some(&seen),
            };
            let log = [diff(&base, &now)];
            for log in [Some(&log[..]), None] {
                let after = match fit(&now, suggestion, log, false).unwrap() {
                    Ok(patch) => apply(&now, &patch).unwrap(),
                    Err(differences) => {
                        assert!(!differences.is_empty());
                        clashes += 1;
                        // Whoever insists gets something that fits as well.
                        let patch = fit(&now, suggestion, log, true).unwrap().unwrap();
                        apply(&now, &patch).unwrap();
                        continue;
                    }
                };
                let wrote = |id: &str| {
                    let old = find(&base, id).and_then(|n| n.props.get("text"));
                    let new = find(&now, id).and_then(|n| n.props.get("text"));
                    (old != new).then_some(new).flatten()
                };
                let ids = theirs.iter().filter_map(|op| match op {
                    Op::Set { id, .. } => Some(id.as_str()),
                    Op::Insert { node, .. } => Some(node.id.as_str()),
                    _ => None,
                });
                for id in ids {
                    if let Some(text) = wrote(id) {
                        let kept = find(&after, id).and_then(|n| n.props.get("text"));
                        assert_eq!(kept, Some(text), "round {round}: {theirs:?} {ours:?}");
                    }
                }
            }
        }
        assert!(clashes > 100, "{clashes}");
    }
}
