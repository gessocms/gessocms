//! Single blocks as they were in an earlier version, with everything else left
//! as it is now.
//!
//! Each block that was chosen gets back what it says, how it looks and where it
//! stood. One that was gone comes back with what was inside it, and one that
//! is new since goes. Its children are chosen by themselves, so that putting a
//! section back does not take away what somebody wrote in it since. Whoever
//! chooses every block that differs gets the earlier version.

use crate::changes::Node;
use std::collections::{HashMap, HashSet};

/// Where a block stands: in which one, and as which of those that both states
/// have there.
type Place<'a> = (&'a str, usize);

struct State<'a> {
    nodes: HashMap<&'a str, &'a Node>,
    parents: HashMap<&'a str, &'a str>,
    /// Ids from top to bottom.
    order: Vec<&'a str>,
}

impl<'a> State<'a> {
    fn of(root: &'a Node) -> Self {
        fn walk<'a>(node: &'a Node, state: &mut State<'a>) {
            state.nodes.insert(&node.id, node);
            state.order.push(&node.id);
            for child in &node.children {
                state.parents.insert(&child.id, &node.id);
                walk(child, state);
            }
        }
        let mut state = Self {
            nodes: HashMap::new(),
            parents: HashMap::new(),
            order: Vec::new(),
        };
        walk(root, &mut state);
        state
    }

    /// Of the blocks that have the same parent in `other`, where each stands.
    fn places(&self, other: &Self) -> HashMap<&'a str, Place<'a>> {
        let mut places = HashMap::new();
        for (parent, node) in &self.nodes {
            let same = |id: &&'a str| other.parents.get(id) == self.parents.get(id);
            let both = node.children.iter().map(|c| c.id.as_str()).filter(same);
            places.extend(both.enumerate().map(|(n, id)| (id, (*parent, n))));
        }
        places
    }
}

/// `now` with the blocks `ids` as they were in `then`. Ids that neither has are
/// left out. The root stays what it is, and only gets its own fields back.
#[must_use]
pub fn put_back(now: &Node, then: &Node, ids: &HashSet<&str>) -> Node {
    let (is, was) = (State::of(now), State::of(then));
    let (here, there) = (is.places(&was), was.places(&is));
    let mut out = now.clone();
    for id in was.order.iter().copied().filter(|id| ids.contains(id)) {
        let old = was.nodes[id];
        if is.nodes.contains_key(id) || find(&out, id) {
            if let Some(node) = find_mut(&mut out, id) {
                let children = std::mem::take(&mut node.children);
                *node = alone(old);
                node.children = children;
            }
            let moved = is.nodes.contains_key(id)
                && (is.parents.get(id) != was.parents.get(id) || here.get(id) != there.get(id));
            if id != now.id && moved {
                if let Some(node) = take(&mut out, id) {
                    place(&mut out, &was, node);
                }
            }
        } else {
            let mut node = alone(old);
            node.children = gone(old, &is, &out);
            place(&mut out, &was, node);
        }
    }
    for id in is.order.iter().rev().copied() {
        if id != now.id && ids.contains(id) && !was.nodes.contains_key(id) {
            leave(&mut out, id, &was);
        }
    }
    out
}

/// A block without the ones inside it.
fn alone(node: &Node) -> Node {
    Node {
        children: Vec::new(),
        id: node.id.clone(),
        kind: node.kind.clone(),
        props: node.props.clone(),
        style: node.style.clone(),
        content: node.content.clone(),
        binding: node.binding.clone(),
    }
}

/// What was inside `old` and is nowhere now.
fn gone(old: &Node, is: &State<'_>, out: &Node) -> Vec<Node> {
    let lost = |child: &&Node| !is.nodes.contains_key(child.id.as_str()) && !find(out, &child.id);
    let back = old.children.iter().filter(lost).map(|child| {
        let mut node = alone(child);
        node.children = gone(child, is, out);
        node
    });
    back.collect()
}

/// Put `node` where it stood: in the block it was in, or the nearest one around
/// that is still there, behind the neighbour it had.
fn place(out: &mut Node, was: &State<'_>, node: Node) {
    let mut child = node.id.clone();
    while let Some(parent) = was.parents.get(child.as_str()) {
        let siblings = was.nodes[parent].children.iter();
        let before: HashSet<&str> = siblings
            .map(|sibling| sibling.id.as_str())
            .take_while(|id| *id != child)
            .collect();
        if let Some(parent) = find_mut(out, parent) {
            let last = parent
                .children
                .iter()
                .rposition(|c| before.contains(c.id.as_str()));
            parent.children.insert(last.map_or(0, |at| at + 1), node);
            return;
        }
        child = (*parent).to_owned();
    }
    out.children.push(node);
}

/// Take a new block away. What it holds and was there before stays in its place.
fn leave(out: &mut Node, id: &str, was: &State<'_>) {
    fn old<'a>(node: Node, was: &State<'a>, keep: &mut Vec<Node>) {
        for child in node.children {
            match was.nodes.contains_key(child.id.as_str()) {
                true => keep.push(child),
                false => old(child, was, keep),
            }
        }
    }
    if let Some(at) = out.children.iter().position(|child| child.id == id) {
        let mut keep = Vec::new();
        old(out.children.remove(at), was, &mut keep);
        out.children.splice(at..at, keep);
        return;
    }
    for child in &mut out.children {
        leave(child, id, was);
    }
}

fn find(node: &Node, id: &str) -> bool {
    crate::changes::find(node, id).is_some()
}

fn find_mut<'a>(node: &'a mut Node, id: &str) -> Option<&'a mut Node> {
    if node.id == id {
        return Some(node);
    }
    node.children
        .iter_mut()
        .find_map(|child| find_mut(child, id))
}

fn take(node: &mut Node, id: &str) -> Option<Node> {
    if let Some(at) = node.children.iter().position(|child| child.id == id) {
        return Some(node.children.remove(at));
    }
    node.children.iter_mut().find_map(|child| take(child, id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// `a(b c(d))`: letters are blocks, and a digit behind one is what it says.
    fn tree(text: &str) -> Node {
        let mut stack = vec![Vec::<Node>::new()];
        for c in text.chars() {
            match c {
                '(' => stack.push(Vec::new()),
                ')' => {
                    let children = stack.pop().unwrap();
                    stack.last_mut().unwrap().last_mut().unwrap().children = children;
                }
                ' ' => {}
                '0'..='9' => {
                    let node = stack.last_mut().unwrap().last_mut().unwrap();
                    node.props.insert("text".into(), json!(c.to_string()));
                }
                id => stack.last_mut().unwrap().push(Node {
                    id: id.into(),
                    kind: "container".into(),
                    props: Default::default(),
                    style: Default::default(),
                    content: None,
                    binding: None,
                    children: vec![],
                }),
            }
        }
        stack.pop().unwrap().remove(0)
    }

    fn text(node: &Node) -> String {
        let says = node.props.get("text").and_then(|v| v.as_str());
        let inside: Vec<String> = node.children.iter().map(text).collect();
        let inside = match inside.is_empty() {
            true => String::new(),
            false => format!("({})", inside.join(" ")),
        };
        format!("{}{}{inside}", node.id, says.unwrap_or_default())
    }

    #[test]
    fn each_block_goes_back_by_itself() {
        for (now, then, ids, want) in [
            // Words, without what was written inside it since.
            ("r(a2(b2) c)", "r(a1(b1) c)", "a", "r(a1(b2) c)"),
            ("r(a2(b2) c)", "r(a1(b1) c)", "b", "r(a2(b1) c)"),
            // Gone, with what was in it, behind the neighbour it had.
            ("r(a x c)", "r(a b1(d1 e) c)", "b", "r(a b1(d1 e) x c)"),
            ("r(x c)", "r(b c)", "b", "r(b x c)"),
            // Something of it moved out and stays where it is.
            ("r(a d2)", "r(a b(d1 e))", "b", "r(a b(e) d2)"),
            // The one it was in is gone as well.
            ("r(a c)", "r(a b(d e) c)", "e", "r(a e c)"),
            // New since.
            ("r(a x(y) c)", "r(a c)", "x", "r(a c)"),
            ("r(a x(y c z) d)", "r(a c d)", "x", "r(a c d)"),
            // Moved.
            ("r(c a b)", "r(a b c)", "c", "r(a b c)"),
            ("r(a(c) b)", "r(a b(c))", "c", "r(a b(c))"),
            ("r(b(a))", "r(a(b))", "b", "r(b(a))"),
            ("r(b(a))", "r(a(b))", "a", "r(a b)"),
            // An edit alone moves nothing.
            ("r(a x b2)", "r(a b1)", "b", "r(a x b1)"),
            // The root, and ids of nobody.
            ("r2(a2)", "r1(b)", "r?", "r1(a2)"),
        ] {
            let chosen: Vec<String> = ids.chars().map(String::from).collect();
            let chosen = chosen.iter().map(String::as_str).collect();
            let made = put_back(&tree(now), &tree(then), &chosen);
            assert_eq!(text(&made), want, "{now} -> {then}: {ids}");
        }
    }

    #[test]
    fn choosing_everything_is_the_earlier_version() {
        let mut dice = 11_u64;
        let mut roll = move |n: usize| {
            dice = dice
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (dice >> 33) as usize % n
        };
        let mut random = |salt: usize| {
            let mut root = tree("r");
            let mut inside = vec!["r".to_owned()];
            for id in "abcdefghij".chars() {
                if roll(4) == 0 {
                    continue;
                }
                let mut node = tree(&format!("{id}{}", (roll(2) + salt) % 3));
                node.id = id.into();
                let parent = inside[roll(inside.len())].clone();
                let parent = find_mut(&mut root, &parent).unwrap();
                let at = roll(parent.children.len() + 1);
                parent.children.insert(at, node);
                inside.push(id.into());
            }
            root
        };
        for round in 0..4_000 {
            let (now, then) = (random(round), random(round + 1));
            let all: Vec<String> = "rabcdefghij".chars().map(String::from).collect();
            let all: HashSet<&str> = all.iter().map(String::as_str).collect();
            let made = put_back(&now, &then, &all);
            assert_eq!(text(&made), text(&then), "from {}", text(&now));

            // Whatever is chosen, nothing is there twice, and only what is new
            // since and inside a new block that was chosen goes with it.
            let some: HashSet<&str> = all.iter().copied().filter(|id| id < &"e").collect();
            let made = put_back(&now, &then, &some);
            let state = State::of(&made);
            assert_eq!(state.nodes.len(), state.order.len());
            for (id, node) in State::of(&now).nodes {
                if State::of(&then).nodes.contains_key(id) {
                    let kept = state.nodes.get(id);
                    let kept = kept.unwrap_or_else(|| {
                        panic!("{id} went: {} {} {}", text(&now), text(&then), text(&made))
                    });
                    assert!(some.contains(id) || kept.props == node.props);
                }
            }
        }
    }
}
