//! Combine edits that two people made to the same page at the same time.
//!
//! Storage keeps, for every draft revision, what that write [`Touched`]. A patch
//! made on an older revision is checked against those entries. Work on other
//! parts of the page is moved onto the current tree by [`rebase`]; work on the
//! same part is returned as [`Overlap`]s for the user to settle.
//!
//! Positions are compared by neighbour id, not by index, so a block that was
//! placed after "Pricing" stays after "Pricing" when someone adds a block above.

use crate::changes::{find, Node, Op, Patch};
use crate::content::ITEM_KIND;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Field name for "this block as a whole": where it sits, or that it exists.
pub const BLOCK: &str = "block";

/// What one write changed, by node id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Touched {
    /// `(node id, field)`. See [`field_of`] for the names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<String>,
    /// Nodes that left their place, in document order of the tree before.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left: Vec<Left>,
}

/// Where a removed or moved node used to be.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Left {
    pub id: String,
    pub parent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// True when the node was removed, false when it only moved.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
}

/// One thing both sides changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Overlap {
    pub node: String,
    pub field: String,
    /// The other person removed the node (or the place it should go), so this
    /// edit has nothing left to apply to.
    pub gone: bool,
}

impl Touched {
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty() && self.added.is_empty() && self.left.is_empty()
    }
}

/// `text`, `label`, `rich` and literal content are one thing to an author.
/// On an item they are fields like any other.
pub(crate) fn text_group(prop: &str, item: bool) -> &str {
    match prop {
        "label" | "rich" | "content" if !item => "text",
        other => other,
    }
}

/// The node and field an op writes, or `None` for ops that move blocks.
pub fn field_of(op: &Op, item: bool) -> Option<(&str, String)> {
    match op {
        Op::Set { id, prop, .. } | Op::Unset { id, prop } => {
            Some((id, text_group(prop, item).to_owned()))
        }
        Op::SetStyle { id, prop, .. } | Op::UnsetStyle { id, prop } => Some((
            id,
            format!(
                "style.{}",
                crate::css::normalize_style_key(prop).unwrap_or_else(|| prop.clone())
            ),
        )),
        Op::SetContent { id, .. } => Some((id, "text".into())),
        Op::SetBinding { id, .. } => Some((id, "binding".into())),
        Op::Insert { .. } | Op::Remove { .. } | Op::Move { .. } => None,
    }
}

struct Spot<'a> {
    node: &'a Node,
    parent: Option<&'a str>,
    after: Option<&'a str>,
}

fn index<'a>(root: &'a Node, order: &mut Vec<&'a str>, out: &mut HashMap<&'a str, Spot<'a>>) {
    fn walk<'a>(
        node: &'a Node,
        parent: Option<&'a str>,
        after: Option<&'a str>,
        order: &mut Vec<&'a str>,
        out: &mut HashMap<&'a str, Spot<'a>>,
    ) {
        order.push(&node.id);
        out.insert(
            &node.id,
            Spot {
                node,
                parent,
                after,
            },
        );
        let mut prev = None;
        for child in &node.children {
            walk(child, Some(&node.id), prev, order, out);
            prev = Some(child.id.as_str());
        }
    }
    walk(root, None, None, order, out);
}

fn changed_fields(id: &str, a: &Node, b: &Node, out: &mut BTreeSet<(String, String)>) {
    for key in a.props.keys().chain(b.props.keys()) {
        if a.props.get(key) != b.props.get(key) {
            let item = a.kind == ITEM_KIND;
            out.insert((id.to_owned(), text_group(key, item).to_owned()));
        }
    }
    for key in a.style.keys().chain(b.style.keys()) {
        if a.style.get(key) != b.style.get(key) {
            out.insert((id.to_owned(), format!("style.{key}")));
        }
    }
    if a.content != b.content {
        out.insert((id.to_owned(), "text".into()));
    }
    if a.binding != b.binding {
        out.insert((id.to_owned(), "binding".into()));
    }
}

/// Ids in `seq` that are not part of its longest increasing run, so moving only
/// them turns one child order into the other.
fn out_of_order<'a>(seq: &[(&'a str, usize)]) -> HashSet<&'a str> {
    let mut best = vec![1usize; seq.len()];
    let mut from = vec![usize::MAX; seq.len()];
    let mut end = 0;
    for i in 0..seq.len() {
        for j in 0..i {
            if seq[j].1 < seq[i].1 && best[j] + 1 > best[i] {
                best[i] = best[j] + 1;
                from[i] = j;
            }
        }
        if best[i] > best[end] {
            end = i;
        }
    }
    let mut kept = HashSet::new();
    let mut at = if seq.is_empty() { usize::MAX } else { end };
    while at != usize::MAX {
        kept.insert(seq[at].0);
        at = from[at];
    }
    seq.iter()
        .map(|(id, _)| *id)
        .filter(|id| !kept.contains(id))
        .collect()
}

/// What changed between two states of one page. Both trees need the same root.
pub fn diff(before: &Node, after: &Node) -> Touched {
    let (mut old_order, mut new_order) = (Vec::new(), Vec::new());
    let (mut old, mut new) = (HashMap::new(), HashMap::new());
    index(before, &mut old_order, &mut old);
    index(after, &mut new_order, &mut new);

    let mut shuffled = HashSet::new();
    for id in &old_order {
        let (Some(a), Some(b)) = (old.get(id), new.get(id)) else {
            continue;
        };
        if a.node
            .children
            .iter()
            .map(|c| &c.id)
            .eq(b.node.children.iter().map(|c| &c.id))
        {
            continue;
        }
        let places: HashMap<&str, usize> = b
            .node
            .children
            .iter()
            .enumerate()
            .map(|(i, c)| (c.id.as_str(), i))
            .collect();
        let seq: Vec<(&str, usize)> = a
            .node
            .children
            .iter()
            .filter_map(|c| places.get(c.id.as_str()).map(|i| (c.id.as_str(), *i)))
            .collect();
        shuffled.extend(out_of_order(&seq));
    }

    let mut fields = BTreeSet::new();
    let mut left = Vec::new();
    for id in &old_order {
        let a = &old[id];
        let moved = match new.get(id) {
            Some(b) => {
                changed_fields(id, a.node, b.node, &mut fields);
                a.parent != b.parent || shuffled.contains(id)
            }
            None => true,
        };
        if let (true, Some(parent)) = (moved, a.parent) {
            left.push(Left {
                id: (*id).to_owned(),
                parent: parent.to_owned(),
                after: a.after.map(str::to_owned),
                gone: !new.contains_key(id),
            });
        }
    }
    Touched {
        fields: fields.into_iter().collect(),
        added: new_order
            .iter()
            .filter(|id| !old.contains_key(*id))
            .map(|id| (*id).to_owned())
            .collect(),
        left,
    }
}

/// Everything a tree says, by node id and field: what it holds there, as text
/// that can be compared. `block` is where a node sits. The root has the id `""`,
/// so that a copy can be compared with what it was made from.
pub type Places = BTreeMap<(String, String), String>;

/// See [`Places`].
#[must_use]
pub fn places(root: &Node) -> Places {
    fn walk(node: &Node, id: &str, out: &mut Places) {
        let item = node.kind == ITEM_KIND;
        let mut put = |field: &str, says: Value| {
            out.insert((id.to_owned(), field.to_owned()), says.to_string());
        };
        let mut text = BTreeMap::new();
        for (key, value) in &node.props {
            match text_group(key, item) {
                "text" if !item => drop(text.insert(key.as_str(), value)),
                field => put(field, value.clone()),
            }
        }
        if node.content.is_some() || !text.is_empty() {
            put("text", json!([text, node.content]));
        }
        for (key, value) in &node.style {
            put(&format!("style.{key}"), value.clone());
        }
        if let Some(binding) = &node.binding {
            put("binding", json!(binding));
        }
        let mut after = None;
        for child in &node.children {
            let place = (child.id.clone(), BLOCK.to_owned());
            out.insert(place, json!([id, after, child.kind]).to_string());
            walk(child, &child.id, out);
            after = Some(child.id.as_str());
        }
    }
    let mut out = Places::new();
    walk(root, "", &mut out);
    out
}

/// Parent and child order only. Cheap to edit while replaying history.
#[derive(Default)]
pub(crate) struct Shape {
    kids: HashMap<String, Vec<String>>,
    parent: HashMap<String, String>,
    root: String,
}

impl Shape {
    pub(crate) fn of(root: &Node) -> Self {
        let mut shape = Self {
            root: root.id.clone(),
            ..Self::default()
        };
        shape.grow(root);
        shape
    }

    pub(crate) fn grow(&mut self, node: &Node) {
        for child in &node.children {
            self.kids
                .entry(node.id.clone())
                .or_default()
                .push(child.id.clone());
            self.parent.insert(child.id.clone(), node.id.clone());
            self.grow(child);
        }
    }

    pub(crate) fn has(&self, id: &str) -> bool {
        id == self.root || self.parent.contains_key(id)
    }

    pub(crate) fn kids(&self, id: &str) -> &[String] {
        self.kids.get(id).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn parent_of(&self, id: &str) -> Option<&str> {
        self.parent.get(id).map(String::as_str)
    }

    pub(crate) fn detach(&mut self, id: &str) {
        if let Some(parent) = self.parent.remove(id) {
            if let Some(list) = self.kids.get_mut(&parent) {
                list.retain(|c| c != id);
            }
        }
    }

    pub(crate) fn attach(&mut self, id: &str, parent: &str, at: usize) {
        let list = self.kids.entry(parent.to_owned()).or_default();
        list.insert(at.min(list.len()), id.to_owned());
        self.parent.insert(id.to_owned(), parent.to_owned());
    }

    pub(crate) fn subtree(&self, id: &str) -> Vec<String> {
        let mut out = vec![id.to_owned()];
        let mut i = 0;
        while i < out.len() {
            let kids = self.kids(&out[i]).to_vec();
            out.extend(kids);
            i += 1;
        }
        out
    }

    pub(crate) fn drop_subtree(&mut self, id: &str) {
        let all = self.subtree(id);
        self.detach(id);
        for id in all {
            self.kids.remove(&id);
            self.parent.remove(&id);
        }
    }

    /// Take one later write back out, leaving everything else where it is.
    pub(crate) fn rewind(&mut self, write: &Touched) {
        for id in &write.added {
            self.detach(id);
        }
        let back: Vec<&Left> = write
            .left
            .iter()
            .filter(|l| l.gone || self.has(&l.id))
            .collect();
        for l in &back {
            self.detach(&l.id);
        }
        for l in &back {
            if !self.has(&l.parent) {
                continue;
            }
            let at = l
                .after
                .as_ref()
                .and_then(|a| self.kids(&l.parent).iter().position(|c| c == a))
                .map_or(0, |i| i + 1);
            self.attach(&l.id, &l.parent, at);
        }
        for id in &write.added {
            self.kids.remove(id);
        }
    }

    /// The place in `self` that means the same as `at` in `seen`.
    pub(crate) fn place(&self, seen: &Self, parent: &str, at: u32) -> u32 {
        let (now, then) = (self.kids(parent), seen.kids(parent));
        let i = at as usize;
        if now == then || i > then.len() {
            return at;
        }
        if i == then.len() {
            return now.len() as u32;
        }
        let find = |id: &String| now.iter().position(|c| c == id);
        then[..i]
            .iter()
            .rev()
            .find_map(find)
            .map(|p| p + 1)
            .or_else(|| then[i..].iter().find_map(find))
            .unwrap_or(0) as u32
    }
}

/// Rewrite `ours` so it means the same on `current` as it did on the tree its
/// author was looking at. `theirs` are the writes of other people since then,
/// oldest first; the author's own earlier writes are part of what they saw and
/// must not be listed. Returns every overlap, not only the first one.
///
/// Writes listed in `accepted` are ones the author already chose to overwrite.
pub fn rebase(
    current: &Node,
    accepted: &[Touched],
    theirs: &[Touched],
    ours: &[Op],
) -> Result<Patch, Vec<Overlap>> {
    let mut now = Shape::of(current);
    let mut seen = Shape::of(current);
    for write in theirs.iter().rev().chain(accepted.iter().rev()) {
        seen.rewind(write);
    }
    let fields: HashSet<(&str, &str)> = theirs
        .iter()
        .flat_map(|t| &t.fields)
        .map(|(id, f)| (id.as_str(), f.as_str()))
        .collect();
    let moved: HashSet<&str> = theirs
        .iter()
        .flat_map(|t| &t.left)
        .filter(|l| !l.gone)
        .map(|l| l.id.as_str())
        .collect();
    let mut busy: HashSet<&str> = theirs
        .iter()
        .flat_map(|t| &t.added)
        .map(String::as_str)
        .collect();
    busy.extend(&moved);
    busy.extend(fields.iter().map(|(id, _)| *id));

    let mut out = Vec::with_capacity(ours.len());
    let mut overlaps: Vec<Overlap> = Vec::new();
    let mut clash = |node: &str, field: &str, gone: bool| {
        let o = Overlap {
            node: node.to_owned(),
            field: field.to_owned(),
            gone,
        };
        if !overlaps.contains(&o) {
            overlaps.push(o);
        }
    };
    for op in ours {
        if let Some((id, field)) = field_of(op, current.kind == ITEM_KIND) {
            if !now.has(id) && seen.has(id) {
                clash(id, &field, true);
            } else if !fields.contains(&(id, field.as_str())) {
                out.push(op.clone());
            } else if !same_value(current, op) {
                clash(id, &field, false);
            }
            continue;
        }
        match op {
            Op::Insert {
                parent,
                index,
                node,
            } => {
                if !now.has(parent) && seen.has(parent) {
                    clash(parent, BLOCK, true);
                    continue;
                }
                let at = now.place(&seen, parent, *index);
                for (shape, i) in [(&mut now, at), (&mut seen, *index)] {
                    shape.attach(&node.id, parent, i as usize);
                    shape.grow(node);
                }
                out.push(Op::Insert {
                    parent: parent.clone(),
                    index: at,
                    node: node.clone(),
                });
            }
            Op::Remove { id } => {
                if !now.has(id) && seen.has(id) {
                    // Both removed it. Nothing left to do.
                    seen.drop_subtree(id);
                    continue;
                }
                if now.subtree(id).iter().any(|n| busy.contains(n.as_str())) {
                    clash(id, BLOCK, false);
                    continue;
                }
                now.drop_subtree(id);
                seen.drop_subtree(id);
                out.push(op.clone());
            }
            Op::Move { id, parent, index } => {
                if !now.has(id) && seen.has(id) {
                    clash(id, BLOCK, true);
                    continue;
                }
                if !now.has(parent) && seen.has(parent) {
                    clash(parent, BLOCK, true);
                    continue;
                }
                let inside = now.has(id) && now.subtree(id).contains(parent);
                if moved.contains(id.as_str()) || (inside && !seen.subtree(id).contains(parent)) {
                    clash(id, BLOCK, inside);
                    continue;
                }
                now.detach(id);
                seen.detach(id);
                let at = now.place(&seen, parent, *index);
                now.attach(id, parent, at as usize);
                seen.attach(id, parent, *index as usize);
                out.push(Op::Move {
                    id: id.clone(),
                    parent: parent.clone(),
                    index: at,
                });
            }
            _ => {}
        }
    }
    if overlaps.is_empty() {
        Ok(out)
    } else {
        Err(overlaps)
    }
}

/// Both people typed the same thing.
pub(crate) fn same_value(current: &Node, op: &Op) -> bool {
    let id = match op {
        Op::Set { id, .. }
        | Op::Unset { id, .. }
        | Op::SetStyle { id, .. }
        | Op::UnsetStyle { id, .. }
        | Op::SetContent { id, .. }
        | Op::SetBinding { id, .. } => id,
        _ => return false,
    };
    let Some(node) = find(current, id) else {
        return false;
    };
    let mut next = Node {
        children: Vec::new(),
        ..node.clone()
    };
    let same = next.clone();
    crate::changes::apply_inverse_mut(&mut next, std::slice::from_ref(op)).is_ok() && next == same
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::changes::apply;
    use serde_json::json;
    use std::slice::from_ref;

    fn tree() -> Node {
        serde_json::from_value(json!({
            "id": "page", "kind": "page", "children": [
                { "id": "hero", "kind": "section", "children": [
                    { "id": "title", "kind": "heading", "props": { "text": "Hello", "level": 1 } },
                    { "id": "lead", "kind": "text", "props": { "text": "Lead" } },
                    { "id": "cta", "kind": "button", "props": { "label": "Go", "href": "#" } }
                ] },
                { "id": "about", "kind": "section", "children": [
                    { "id": "bio", "kind": "text", "props": { "text": "Bio" } }
                ] },
                { "id": "foot", "kind": "section" }
            ]
        }))
        .unwrap()
    }

    fn ops(v: serde_json::Value) -> Patch {
        serde_json::from_value(v).unwrap()
    }

    fn leaf(id: &str) -> serde_json::Value {
        json!({ "id": id, "kind": "text", "props": { "text": id }, "children": [] })
    }

    fn kids(tree: &Node, id: &str) -> Vec<String> {
        find(tree, id)
            .unwrap()
            .children
            .iter()
            .map(|c| c.id.clone())
            .collect()
    }

    /// Other people make `theirs` in turn, then `ours` (made on `tree()`) lands.
    fn merge(theirs: &[Patch], ours: Patch) -> Result<Node, Vec<Overlap>> {
        let mut cur = tree();
        let mut log = Vec::new();
        for patch in theirs {
            let next = apply(&cur, patch).unwrap();
            log.push(diff(&cur, &next));
            cur = next;
        }
        let moved = rebase(&cur, &[], &log, &ours)?;
        Ok(apply(&cur, &moved).unwrap())
    }

    #[test]
    fn diff_names_what_a_patch_touched() {
        let before = tree();
        let patch = ops(json!([
            { "op": "set", "id": "title", "prop": "text", "value": "Hi" },
            { "op": "set_style", "id": "lead", "prop": "color", "value": "#ff0000" },
            { "op": "remove", "id": "about" },
            { "op": "insert", "parent": "foot", "index": 0, "node": leaf("legal") },
            { "op": "move", "id": "cta", "parent": "hero", "index": 0 }
        ]));
        let t = diff(&before, &apply(&before, &patch).unwrap());
        assert_eq!(
            t.fields,
            [
                ("lead".to_owned(), "style.color".to_owned()),
                ("title".to_owned(), "text".to_owned())
            ]
        );
        assert_eq!(t.added, ["legal"]);
        let left: Vec<_> = t.left.iter().map(|l| (l.id.as_str(), l.gone)).collect();
        assert_eq!(left, [("cta", false), ("about", true), ("bio", true)]);
        assert!(diff(&before, &before).is_empty());
    }

    #[test]
    fn edits_to_different_fields_both_survive() {
        let out = merge(
            &[ops(
                json!([{ "op": "set", "id": "title", "prop": "text", "value": "Theirs" }]),
            )],
            ops(json!([
                { "op": "set", "id": "lead", "prop": "text", "value": "Mine" },
                { "op": "set_style", "id": "title", "prop": "color", "value": "#ff0000" }
            ])),
        )
        .unwrap();
        assert_eq!(find(&out, "title").unwrap().props["text"], "Theirs");
        assert_eq!(find(&out, "title").unwrap().style["color"], "#ff0000");
        assert_eq!(find(&out, "lead").unwrap().props["text"], "Mine");
    }

    #[test]
    fn same_field_is_an_overlap_unless_both_wrote_the_same() {
        let theirs = [ops(json!([
            { "op": "set", "id": "title", "prop": "text", "value": "Theirs" },
            { "op": "set_style", "id": "lead", "prop": "color", "value": "#ff0000" }
        ]))];
        let err = merge(
            &theirs,
            ops(json!([
                { "op": "set", "id": "title", "prop": "text", "value": "Mine" },
                { "op": "set", "id": "title", "prop": "rich", "value": true },
                { "op": "set_style", "id": "lead", "prop": "color", "value": "#0000ff" }
            ])),
        )
        .unwrap_err();
        assert_eq!(
            err,
            [
                Overlap {
                    node: "title".into(),
                    field: "text".into(),
                    gone: false
                },
                Overlap {
                    node: "lead".into(),
                    field: "style.color".into(),
                    gone: false
                }
            ]
        );
        merge(
            &theirs,
            ops(json!([{ "op": "set", "id": "title", "prop": "text", "value": "Theirs" }])),
        )
        .unwrap();
    }

    #[test]
    fn device_styles_and_bindings_are_fields_of_their_own() {
        let theirs = [ops(json!([
            { "op": "set_style", "id": "title", "prop": "font-size", "value": "40px" },
            { "op": "set_style", "id": "title", "prop": "mobile:font-size", "value": "20px" },
            { "op": "set_binding", "id": "lead", "binding": { "collection": "posts", "field": "title" } }
        ]))];
        let out = merge(
            &theirs,
            ops(json!([
                { "op": "set_style", "id": "title", "prop": "tablet:font-size", "value": "30px" },
                { "op": "set", "id": "lead", "prop": "text", "value": "Mine" }
            ])),
        )
        .unwrap();
        let title = find(&out, "title").unwrap();
        assert_eq!(title.style["font-size"], "40px");
        assert_eq!(title.style["tablet:font-size"], "30px");
        assert_eq!(title.style["mobile:font-size"], "20px");
        let lead = find(&out, "lead").unwrap();
        assert_eq!(lead.props["text"], "Mine");
        assert_eq!(lead.binding.as_ref().unwrap().collection, "posts");

        let err = merge(
            &theirs,
            ops(json!([
                { "op": "set_style", "id": "title", "prop": "mobile:font-size", "value": "18px" },
                { "op": "set_binding", "id": "lead", "binding": null }
            ])),
        )
        .unwrap_err();
        let fields: Vec<_> = err.iter().map(|o| o.field.as_str()).collect();
        assert_eq!(fields, ["style.mobile:font-size", "binding"]);
        merge(
            &theirs,
            ops(
                json!([{ "op": "set_binding", "id": "lead", "binding": { "collection": "posts", "field": "title" } }]),
            ),
        )
        .unwrap();
    }

    #[test]
    fn a_removed_block_cannot_be_edited_or_silently_removed_after_an_edit() {
        let gone = merge(
            &[ops(json!([{ "op": "remove", "id": "about" }]))],
            ops(json!([{ "op": "set", "id": "bio", "prop": "text", "value": "Mine" }])),
        )
        .unwrap_err();
        assert!(gone[0].gone);

        let edited = merge(
            &[ops(
                json!([{ "op": "set", "id": "bio", "prop": "text", "value": "Theirs" }]),
            )],
            ops(json!([{ "op": "remove", "id": "about" }])),
        )
        .unwrap_err();
        assert_eq!((edited[0].node.as_str(), edited[0].gone), ("about", false));

        let both = merge(
            &[ops(json!([{ "op": "remove", "id": "about" }]))],
            ops(json!([{ "op": "remove", "id": "about" }])),
        )
        .unwrap();
        assert_eq!(kids(&both, "page"), ["hero", "foot"]);
    }

    #[test]
    fn inserts_keep_their_neighbour() {
        // Mine goes after "about". Theirs adds one above and removes the hero.
        let theirs = [
            ops(json!([{ "op": "insert", "parent": "page", "index": 0, "node": leaf("banner") }])),
            ops(json!([{ "op": "remove", "id": "hero" }])),
        ];
        let mine =
            ops(json!([{ "op": "insert", "parent": "page", "index": 2, "node": leaf("mine") }]));
        let out = merge(&theirs, mine).unwrap();
        assert_eq!(kids(&out, "page"), ["banner", "about", "mine", "foot"]);
        // Appending stays at the end.
        let out = merge(
            &[ops(
                json!([{ "op": "insert", "parent": "page", "index": 3, "node": leaf("theirs") }]),
            )],
            ops(json!([{ "op": "insert", "parent": "page", "index": 3, "node": leaf("mine") }])),
        )
        .unwrap();
        assert_eq!(
            kids(&out, "page"),
            ["hero", "about", "foot", "theirs", "mine"]
        );
    }

    #[test]
    fn moves_follow_the_neighbour_and_a_double_move_is_an_overlap() {
        let out = merge(
            &[ops(json!([
                { "op": "insert", "parent": "hero", "index": 0, "node": leaf("kicker") }
            ]))],
            ops(json!([{ "op": "move", "id": "cta", "parent": "hero", "index": 1 }])),
        )
        .unwrap();
        assert_eq!(kids(&out, "hero"), ["kicker", "title", "cta", "lead"]);
        let err = merge(
            &[ops(
                json!([{ "op": "move", "id": "cta", "parent": "foot", "index": 0 }]),
            )],
            ops(json!([{ "op": "move", "id": "cta", "parent": "about", "index": 0 }])),
        )
        .unwrap_err();
        assert_eq!(err[0].field, BLOCK);
        // They put "about" inside "hero"; putting "hero" inside "about" cannot follow.
        let err = merge(
            &[ops(
                json!([{ "op": "move", "id": "about", "parent": "hero", "index": 0 }]),
            )],
            ops(json!([{ "op": "move", "id": "hero", "parent": "about", "index": 0 }])),
        )
        .unwrap_err();
        assert!(err[0].gone);
    }

    #[test]
    fn my_own_later_steps_build_on_my_earlier_ones() {
        let theirs = [ops(
            json!([{ "op": "insert", "parent": "page", "index": 0, "node": leaf("banner") }]),
        )];
        let out = merge(
            &theirs,
            ops(json!([
                { "op": "insert", "parent": "page", "index": 1, "node":
                    { "id": "box", "kind": "container", "children": [leaf("a")] } },
                { "op": "insert", "parent": "box", "index": 1, "node": leaf("b") },
                { "op": "remove", "id": "a" },
                { "op": "move", "id": "foot", "parent": "page", "index": 0 }
            ])),
        )
        .unwrap();
        assert_eq!(
            kids(&out, "page"),
            ["banner", "foot", "hero", "box", "about"]
        );
        assert_eq!(kids(&out, "box"), ["b"]);
    }

    #[test]
    fn accepted_writes_can_be_overwritten_but_newer_ones_cannot() {
        let start = tree();
        let first = apply(
            &start,
            &ops(json!([
                { "op": "set", "id": "title", "prop": "text", "value": "One" },
                { "op": "insert", "parent": "page", "index": 0, "node": leaf("banner") }
            ])),
        )
        .unwrap();
        let second = apply(
            &first,
            &ops(json!([{ "op": "set", "id": "lead", "prop": "text", "value": "Two" }])),
        )
        .unwrap();
        let (a, b) = (diff(&start, &first), diff(&first, &second));
        let title = ops(json!([
            { "op": "set", "id": "title", "prop": "text", "value": "Mine" },
            { "op": "insert", "parent": "page", "index": 1, "node": leaf("mine") }
        ]));
        let out = rebase(&second, from_ref(&a), from_ref(&b), &title).unwrap();
        let out = apply(&second, &out).unwrap();
        assert_eq!(find(&out, "title").unwrap().props["text"], "Mine");
        assert_eq!(
            kids(&out, "page"),
            ["banner", "hero", "mine", "about", "foot"]
        );
        let lead = ops(json!([{ "op": "set", "id": "lead", "prop": "text", "value": "Mine" }]));
        assert!(rebase(&second, from_ref(&a), from_ref(&b), &lead).is_err());
    }

    /// Small deterministic generator: every merge of non-overlapping work must
    /// apply cleanly and keep every value either side wrote.
    #[test]
    fn random_concurrent_edits_never_lose_a_value() {
        let mut seed = 7u64;
        let mut pick = |n: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        let mut merged = 0;
        for round in 0..400 {
            let start = tree();
            let mut sides = Vec::new();
            for side in ["t", "m"] {
                let mut cur = start.clone();
                let mut patch = Patch::new();
                for step in 0..1 + pick(4) {
                    let mut ids = Vec::new();
                    index(&cur, &mut ids, &mut HashMap::new());
                    let id = ids[pick(ids.len())].to_owned();
                    let parents = ["page", "hero", "about", "foot"];
                    let parent = parents[pick(4)].to_owned();
                    let index = pick(4) as u32;
                    let op = match pick(5) {
                        0 => ops(json!([{ "op": "remove", "id": id }])),
                        1 => ops(
                            json!([{ "op": "move", "id": id, "parent": parent, "index": index }]),
                        ),
                        2 => ops(json!([{ "op": "insert", "parent": parent, "index": index,
                            "node": leaf(&format!("{side}{step}")) }])),
                        _ => ops(json!([{ "op": "set", "id": id, "prop": "text",
                            "value": format!("{side}{round}-{step}") }])),
                    };
                    if let Ok(next) = apply(&cur, &op) {
                        cur = next;
                        patch.extend(op);
                    }
                }
                sides.push((patch, cur));
            }
            let (theirs, now) = &sides[0];
            let (ours, wanted) = &sides[1];
            let log = [diff(&start, now)];
            let Ok(patch) = rebase(now, &[], &log, ours) else {
                continue;
            };
            merged += 1;
            let out = apply(now, &patch)
                .unwrap_or_else(|e| panic!("round {round}: {e} for {ours:?} on {theirs:?}"));
            let mine = diff(now, &out);
            for (id, field) in &log[0].fields {
                assert!(
                    find(&out, id)
                        .is_none_or(|n| n.props.get(field)
                            == find(now, id).and_then(|m| m.props.get(field))),
                    "round {round}: lost {field} of {id}"
                );
                assert!(!mine.fields.contains(&(id.clone(), field.clone())));
            }
            for id in &log[0].added {
                assert!(find(&out, id).is_some(), "round {round}: lost {id}");
            }
            let made = diff(&start, wanted);
            for id in &made.added {
                assert!(find(&out, id).is_some(), "round {round}: lost my {id}");
            }
            for (id, _) in &made.fields {
                assert_eq!(
                    find(&out, id).map(|n| n.props.get("text")),
                    find(wanted, id).map(|n| n.props.get("text")),
                    "round {round}: lost my text of {id}"
                );
            }
        }
        assert!(merged > 100, "only {merged} rounds merged");
    }
}
