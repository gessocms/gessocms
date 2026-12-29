//! What somebody may change on a page without the permission for its design.
//!
//! [`needs_design`] compares the page as it is stored with the page as it would
//! be, never the request, so it does not matter how a change got here. It lets
//! through:
//!
//! 1. other words, links and pictures: the properties that `blocks.json` marks
//!    as content, and the words that a list has for when it is empty;
//! 2. a copy of a block that stands beside it, with other words;
//! 3. a new plain block with the look every new one has, and a ready-made
//!    section that the server built;
//! 4. another order in the same place;
//! 5. taking away a plain block without styles, a block that one like it still
//!    stands beside, or a whole section;
//! 6. a block that comes back to its place with a look it had there before.
//!
//! These rules can be followed one after another in one save, such as adding a
//! copy and taking a line out of it. [`needs_design_in_steps`] looks at each.

use crate::blocks::{self, Block};
use crate::changes::{self, Node, Op};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::hash::{BuildHasher, Hash, Hasher, RandomState};

/// Blocks times steps that [`needs_design_in_steps`] looks at. A save has a few
/// steps; one that is above this is judged by its result alone.
const MAX_LOOKED_AT: usize = 200_000;
/// Longest piece of the words that a message shows.
const MAX_WORDS: usize = 40;

/// Why a change needs the permission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// The block looks different, or shows something else.
    Look,
    Added,
    Removed,
    /// A row of a table got more or fewer cells than the others have.
    Cells,
    /// A page that comes with blocks of its own.
    Page,
}

/// A change that only somebody with the permission can make, and the block that
/// shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeedsDesign {
    pub what: What,
    pub block: String,
    pub kind: String,
    /// The first words in the block, to find it by.
    pub words: String,
}

impl NeedsDesign {
    fn new(what: What, node: &Node) -> Self {
        Self {
            what,
            block: node.id.clone(),
            kind: node.kind.clone(),
            words: words_of(node),
        }
    }

    /// A page that somebody sends with its blocks.
    #[must_use]
    pub fn page(id: &str, title: &str) -> Self {
        Self {
            what: What::Page,
            block: id.to_owned(),
            kind: "page".into(),
            words: clip(title),
        }
    }

    /// The block as people know it: its words, or else what kind it is.
    #[must_use]
    pub fn name(&self) -> String {
        let kind = match blocks::block(&self.kind) {
            Some(block) => &block.name,
            None if self.kind == "page" => "Page",
            None => "Box",
        };
        match self.words.is_empty() {
            true => kind.to_owned(),
            false => format!("{kind} “{}”", self.words),
        }
    }

    /// One sentence for whoever made the change.
    #[must_use]
    pub fn message(&self) -> String {
        let name = self.name();
        let what = match self.what {
            What::Look => format!("change how this looks: {name}"),
            What::Added => format!("add this here: {name}"),
            What::Removed => format!("take this away: {name}"),
            What::Cells => format!("make the rows of a table uneven: {name}"),
            What::Page => format!("add a page with a layout of its own: {name}"),
        };
        format!("Only people who may change the design can {what}.")
    }
}

/// The first words in a block, without their formatting.
fn words_of(node: &Node) -> String {
    let own = changes::node_text(node).unwrap_or_default();
    let mut plain = String::new();
    let mut tag = false;
    for c in own.chars() {
        match c {
            '<' => tag = true,
            '>' if tag => {
                tag = false;
                plain.push(' ');
            }
            _ if !tag => plain.push(c),
            _ => {}
        }
        if plain.len() > 4 * MAX_WORDS {
            break;
        }
    }
    let own = clip(&plain);
    if !own.is_empty() {
        return own;
    }
    let inside = node.children.iter().map(words_of);
    inside
        .into_iter()
        .find(|w| !w.is_empty())
        .unwrap_or_default()
}

fn clip(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match words.char_indices().nth(MAX_WORDS) {
        Some((end, _)) => format!("{}…", words[..end].trim_end()),
        None => words,
    }
}

/// One block with what the rules compare.
struct Seen<'a> {
    node: &'a Node,
    /// Everything about the block itself but its content.
    look: u64,
    /// The same for a block and its copies: the look, and which looks stand in
    /// it. Not how many, and not the plain blocks that anybody may add.
    shape: u64,
    /// Rule 3: a plain block as every new one is, with nothing but such blocks
    /// in it.
    fresh: bool,
    /// Rule 5: may be taken away on its own account.
    loose: bool,
    children: Vec<Seen<'a>>,
}

/// A look that a block had, with what stood in it.
#[derive(PartialEq, Eq)]
struct Face {
    look: u64,
    children: Vec<Child>,
}

#[derive(PartialEq, Eq)]
struct Child {
    id: String,
    shape: u64,
    loose: bool,
}

/// Blocks as they were on a page, by their place. Holds no words.
#[derive(Default)]
pub struct Past {
    /// Has a key of its own in every process, so nobody can work out two looks
    /// that count as one.
    hash: RandomState,
    /// By the block around it and its own id. Without the first for a section
    /// that the server built, which goes wherever somebody puts it.
    faces: HashMap<(Option<String>, String), Vec<Face>>,
    anchors: HashSet<String>,
}

impl Past {
    /// Sections that the server built for this change.
    #[must_use]
    pub fn built<'a>(sections: impl IntoIterator<Item = &'a Node>) -> Self {
        let mut past = Self::default();
        for section in sections {
            past.learn(None, section, None);
        }
        past
    }

    /// Remember a block that stood in `parent`, and all in it. With `only`,
    /// just the blocks with these ids. False when nothing of it was new.
    pub fn learn(
        &mut self,
        parent: Option<&str>,
        node: &Node,
        only: Option<&HashSet<String>>,
    ) -> bool {
        if only.is_some_and(|only| !mentions(node, only)) {
            return false;
        }
        let seen = self.see(node);
        self.remember(parent, &seen, only)
    }

    fn remember(
        &mut self,
        parent: Option<&str>,
        seen: &Seen,
        only: Option<&HashSet<String>>,
    ) -> bool {
        let id = &seen.node.id;
        let mut new = false;
        if only.is_none_or(|only| only.contains(id)) {
            let face = Face::of(seen);
            let place = (parent.map(str::to_owned), id.clone());
            let faces = self.faces.entry(place).or_default();
            if !faces.contains(&face) {
                faces.push(face);
                new = true;
            }
            if let Some(anchor) = anchor(seen.node) {
                self.anchors.insert(anchor.to_owned());
            }
        }
        for child in &seen.children {
            new |= self.remember(Some(id), child, only);
        }
        new
    }

    fn see<'a>(&self, node: &'a Node) -> Seen<'a> {
        let children: Vec<Seen> = node.children.iter().map(|child| self.see(child)).collect();
        let (own, design) = split(node);
        let mut look = self.hash.build_hasher();
        node.kind.hash(&mut look);
        own.hash(&mut look);
        design.hash(&mut look);
        node.style.hash(&mut look);
        let binding = node.binding.clone().map(|mut binding| {
            // What a list says while it is empty is words. That it says
            // something is not.
            if let Some(text) = binding.list.as_mut().and_then(|list| list.empty.as_mut()) {
                text.clear();
            }
            serde_json::to_string(&binding)
        });
        binding.map(Result::unwrap_or_default).hash(&mut look);
        let mut shape = look.clone();
        // The name of a place stands once on a page, so a copy goes without.
        anchor(node).hash(&mut look);
        let inside: BTreeSet<u64> = (children.iter())
            .filter(|child| !child.fresh)
            .map(|child| child.shape)
            .collect();
        inside.hash(&mut shape);
        let plain = blocks::block(&node.kind)
            .filter(|block| block.plain && node.binding.is_none())
            .filter(|block| block.holds || children.is_empty());
        let fresh = children.iter().all(|child| child.fresh)
            && plain.is_some_and(|block| own.is_empty() && is_fresh(block, node, &design));
        let bare = plain.is_some() && node.style.is_empty();
        Seen {
            node,
            look: look.finish(),
            shape: shape.finish(),
            fresh,
            loose: fresh
                || node.kind == "section"
                || (bare && children.iter().all(|child| child.loose)),
            children,
        }
    }
}

impl Face {
    fn of(seen: &Seen) -> Self {
        let children = seen.children.iter().map(|child| Child {
            id: child.node.id.clone(),
            shape: child.shape,
            loose: child.loose,
        });
        Self {
            look: seen.look,
            children: children.collect(),
        }
    }
}

fn anchor(node: &Node) -> Option<&str> {
    node.props.get("anchor").and_then(Value::as_str)
}

/// The properties of a block that are not content, without its anchor, and the
/// names of content that this kind of block has no place for. Imports left
/// words on boxes: they can be written again, but not be put on another box.
fn split(node: &Node) -> (Vec<&str>, Vec<(&str, &Value)>) {
    let (mut own, mut design) = (Vec::new(), Vec::new());
    for (name, value) in &node.props {
        let known = blocks::prop(&node.kind, name);
        let content = known.or_else(|| blocks::stored_prop(&node.kind, name));
        match content.is_some_and(|prop| prop.content) {
            true if known.is_none() => own.push(name.as_str()),
            true => {}
            false if name == "anchor" => {}
            false => design.push((name.as_str(), value)),
        }
    }
    if node.content.is_some() && blocks::prop(&node.kind, blocks::text_prop(&node.kind)).is_none() {
        own.push("content");
    }
    (own, design)
}

/// Whether a plain block looks like every new one of its kind.
fn is_fresh(block: &Block, node: &Node, design: &[(&str, &Value)]) -> bool {
    let start = &block.start;
    let props = design
        .iter()
        .all(|(name, value)| start.props.get(*name) == Some(value));
    let mut style = node
        .style
        .iter()
        .filter(|(key, _)| *key != "margin")
        .peekable();
    let bare = style.peek().is_none();
    let same = style.clone().count() == start.style.len()
        && style.all(|(key, value)| {
            let fresh = start.style.get(key);
            fresh == Some(value)
                || key == "font-size" && fresh.and_then(in_pixels).as_ref() == Some(value)
        });
    let margin = node.style.get("margin");
    props && (bare || same) && anchor(node).is_none() && margin.is_none_or(is_gap)
}

/// The same size as blocks had it before sizes followed the text size of the visitor.
fn in_pixels(size: &Value) -> Option<Value> {
    let rem: f64 = size.as_str()?.strip_suffix("rem")?.parse().ok()?;
    Some(format!("{}px", rem * 16.0).into())
}

/// The space that the editor leaves between a new block and those beside it:
/// see `spaced` in `editor/src/layers/blocks.ts`.
fn is_gap(margin: &Value) -> bool {
    let sides: Vec<&str> = margin.as_str().unwrap_or_default().split(' ').collect();
    // 16px is from before the spaces of the theme.
    let gap = |side: &&str| matches!(*side, "0" | "12px" | "16px" | "var(--site-space-m)");
    matches!(sides.len(), 1 | 4) && sides.iter().all(gap)
}

fn mentions(node: &Node, ids: &HashSet<String>) -> bool {
    ids.contains(&node.id) || node.children.iter().any(|child| mentions(child, ids))
}

/// The table in `after` whose rows had equally many cells and have not any
/// more: what was under one heading would stand under another one.
#[must_use]
pub fn uneven<'a>(before: &Node, after: &'a Node) -> Option<&'a Node> {
    let here = after.kind == "table"
        && !is_even(after)
        && changes::find(before, &after.id).is_some_and(is_even);
    match here {
        true => Some(after),
        false => after.children.iter().find_map(|node| uneven(before, node)),
    }
}

/// Whether every row of a table has the same number of cells.
#[must_use]
pub fn is_even(table: &Node) -> bool {
    let mut cells = table.children.iter().map(|row| row.children.len());
    let first = cells.next();
    cells.all(|count| Some(count) == first)
}

struct Check<'a> {
    /// The page as it is stored.
    before: &'a Past,
    known: &'a Past,
    /// Blocks that nothing explains so far.
    open: HashSet<String>,
}

impl Check<'_> {
    /// The looks this block had here, today's first.
    fn faces(&self, parent: Option<&str>, id: &str) -> Vec<&Face> {
        let here = (parent.map(str::to_owned), id.to_owned());
        let anywhere = (None, id.to_owned());
        let found = [
            self.before.faces.get(&here),
            self.known.faces.get(&here),
            self.known.faces.get(&anywhere).filter(|_| parent.is_some()),
        ];
        found.into_iter().flatten().flatten().collect()
    }

    /// Whether this block had this look here before, and everything in it is
    /// explained.
    fn block(&mut self, parent: Option<&str>, seen: &Seen) -> Result<(), NeedsDesign> {
        let id = &seen.node.id;
        // What is in it does not depend on which of its looks this is.
        let inside: Vec<Result<(), NeedsDesign>> = (seen.children.iter())
            .map(|child| self.block(Some(id), child))
            .collect();
        let mut wrong = None;
        for face in self.faces(parent, id) {
            match self.fits(face, seen, &inside) {
                Ok(()) => return Ok(()),
                Err(why) => wrong = wrong.or(Some(why)),
            }
        }
        self.open.insert(id.clone());
        Err(wrong.unwrap_or_else(|| NeedsDesign::new(What::Added, seen.node)))
    }

    fn fits(
        &self,
        face: &Face,
        seen: &Seen,
        inside: &[Result<(), NeedsDesign>],
    ) -> Result<(), NeedsDesign> {
        if face.look != seen.look {
            return Err(NeedsDesign::new(What::Look, seen.node));
        }
        let stood: HashSet<u64> = face.children.iter().map(|child| child.shape).collect();
        let had: HashSet<&str> = face
            .children
            .iter()
            .map(|child| child.id.as_str())
            .collect();
        let mut stays: HashSet<&str> = HashSet::new();
        for (child, was_here) in seen.children.iter().zip(inside) {
            let id = child.node.id.as_str();
            let Err(why) = was_here else {
                stays.insert(id);
                continue;
            };
            if child.fresh || (stood.contains(&child.shape) && self.knows_anchors(child.node)) {
                continue;
            }
            return Err(match had.contains(id) {
                true => why.clone(),
                false => NeedsDesign::new(What::Added, child.node),
            });
        }
        let now: HashSet<u64> = seen.children.iter().map(|child| child.shape).collect();
        let gone = face.children.iter().find(|child| {
            !stays.contains(child.id.as_str()) && !child.loose && !now.contains(&child.shape)
        });
        match gone {
            // Its words are not kept, so the message names the block around it.
            Some(gone) => Err(NeedsDesign {
                block: gone.id.clone(),
                ..NeedsDesign::new(What::Removed, seen.node)
            }),
            None => Ok(()),
        }
    }

    /// A copy may keep the name of its place, and cannot bring another.
    fn knows_anchors(&self, node: &Node) -> bool {
        let here = anchor(node).is_none_or(|name| {
            self.before.anchors.contains(name) || self.known.anchors.contains(name)
        });
        here && node.children.iter().all(|child| self.knows_anchors(child))
    }
}

/// Whether going from `before` to `after` needs the permission to change the
/// design. `known` holds sections that the server built, and blocks as they
/// were on this page at another time.
#[must_use]
pub fn needs_design(before: &Node, after: &Node, known: &Past) -> Option<NeedsDesign> {
    look(before, after, known).map(|(why, _)| why)
}

/// Blocks that a kept change took away, each with the block around it, as they
/// were before the change. `inverse` can put a block back as it was in the
/// middle of the change, a state nobody ever saw or was asked about, so the
/// rest of it counts too.
#[must_use]
pub fn taken_away(inverse: &[Op]) -> Vec<(String, Node)> {
    let mut found: Vec<(String, Node)> = Vec::new();
    for op in inverse {
        let into = match op {
            Op::Insert { parent, .. } | Op::Move { parent, .. } => parent,
            Op::Remove { id }
            | Op::Set { id, .. }
            | Op::Unset { id, .. }
            | Op::SetStyle { id, .. }
            | Op::UnsetStyle { id, .. }
            | Op::SetContent { id, .. }
            | Op::SetBinding { id, .. } => id,
        };
        let holds = |id: &str, found: &[(String, Node)]| {
            found
                .iter()
                .position(|(_, node)| changes::find(node, id).is_some())
        };
        // What is moved, when this knows it.
        let mut op = op.clone();
        if let Op::Move { id, parent, index } = &op {
            let moved = holds(id, &found).and_then(|at| {
                if found[at].1.id == *id {
                    return Some(found.swap_remove(at).1);
                }
                let node = changes::find(&found[at].1, id).cloned();
                let gone = Op::Remove { id: id.clone() };
                changes::apply_inverse_mut(&mut found[at].1, &[gone]).ok()?;
                node
            });
            let Some(node) = moved else {
                // Something came into it that this has never seen.
                if let Some(at) = holds(into, &found) {
                    found.swap_remove(at);
                }
                continue;
            };
            let (parent, index) = (parent.clone(), *index);
            op = Op::Insert {
                parent,
                index,
                node,
            };
        }
        match (holds(into, &found), &op) {
            (None, Op::Insert { parent, node, .. }) => found.push((parent.clone(), node.clone())),
            (None, _) => {}
            (Some(at), Op::Remove { id }) if found[at].1.id == *id => {
                found.swap_remove(at);
            }
            (Some(at), _) => {
                if changes::apply_inverse_mut(&mut found[at].1, &[op]).is_err() {
                    found.swap_remove(at);
                }
            }
        }
    }
    found
}

/// Ids of the blocks in `after` that [`needs_design`] cannot explain: those to
/// look for in the past of the page.
#[must_use]
pub fn unexplained(before: &Node, after: &Node, known: &Past) -> HashSet<String> {
    look(before, after, known).map_or_else(HashSet::new, |(_, open)| open)
}

fn look(before: &Node, after: &Node, known: &Past) -> Option<(NeedsDesign, HashSet<String>)> {
    // The two have to be read with one key.
    let mut stored = Past {
        hash: known.hash.clone(),
        ..Past::default()
    };
    stored.learn(None, before, None);
    let mut check = Check {
        before: &stored,
        known,
        open: HashSet::new(),
    };
    let seen = stored.see(after);
    let why = check.block(None, &seen).err()?;
    Some((named(why, before), check.open))
}

/// Say which block was taken away, now that the page is at hand.
fn named(why: NeedsDesign, before: &Node) -> NeedsDesign {
    match changes::find(before, &why.block) {
        Some(node) if why.what == What::Removed => NeedsDesign::new(What::Removed, node),
        _ => why,
    }
}

/// [`needs_design`] for a change of which the steps are known: each one alone
/// may be allowed although all of them together are not. The answer is `None`
/// only when the steps lead from `before` to `after`.
#[must_use]
pub fn needs_design_in_steps(
    before: &Node,
    after: &Node,
    steps: &[Op],
    known: &Past,
) -> Option<NeedsDesign> {
    if let Some(table) = uneven(before, after) {
        return Some(NeedsDesign::new(What::Cells, table));
    }
    let whole = needs_design(before, after, known)?;
    if steps.len() < 2 || steps.len() * changes::count_nodes(before) > MAX_LOOKED_AT {
        return Some(whole);
    }
    let mut at = before.clone();
    for step in steps {
        let mut next = at.clone();
        if changes::apply_inverse_mut(&mut next, std::slice::from_ref(step)).is_err()
            || needs_design(&at, &next, known).is_some()
        {
            return Some(whole);
        }
        at = next;
    }
    // Storing a page spells some of it in another way.
    let (tree, seo) = changes::to_stored(&at);
    let at = changes::editor_page_tree(&at.id, &tree, &seo);
    (at != *after).then_some(whole)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn node(value: Value) -> Node {
        serde_json::from_value(value).unwrap()
    }

    fn card(id: &str, name: &str) -> Value {
        json!({"id": id, "kind": "container", "style": {"padding": "16px"}, "children": [
            {"id": format!("{id}-h"), "kind": "heading", "style": {"color": "#ff0000"},
             "props": {"text": name, "level": 3}},
            {"id": format!("{id}-t"), "kind": "text", "props": {"text": "Twice a week."}},
        ]})
    }

    fn page() -> Node {
        node(
            json!({"id": "p", "kind": "page", "style": {"color": "#000000"}, "children": [
                {"id": "s1", "kind": "section", "style": {"padding": "64px"}, "props": {"anchor": "top"},
                 "children": [
                    {"id": "title", "kind": "heading", "style": {"font-size": "56px"},
                     "props": {"text": "Welcome <b>to</b> us", "level": 1}},
                    {"id": "lead", "kind": "text", "props": {"text": "Fresh bread.", "look": "lead"}},
                    {"id": "cards", "kind": "container", "style": {"display": "flex"},
                     "props": {"repeats": "class"}, "children": [card("a", "Yoga"), card("b", "Pilates")]},
                ]},
                {"id": "s2", "kind": "section", "children": [
                    {"id": "photo", "kind": "image", "props": {"src": "/media/a.png", "alt": "Us"}},
                    {"id": "posts", "kind": "collection-list", "binding": {"collection": "posts"},
                     "children": []},
                ]},
            ]}),
        )
    }

    fn then(before: &Node, ops: Value) -> (Node, Vec<Op>) {
        let ops: Vec<Op> = serde_json::from_value(ops).unwrap();
        (changes::apply(before, &ops).unwrap(), ops)
    }

    #[track_caller]
    fn allowed(ops: Value) {
        let (after, steps) = then(&page(), ops);
        let why = needs_design_in_steps(&page(), &after, &steps, &Past::default());
        assert_eq!(why, None);
    }

    #[track_caller]
    fn refused(ops: Value, what: What, message: &str) {
        let (after, steps) = then(&page(), ops);
        let why = needs_design_in_steps(&page(), &after, &steps, &Past::default());
        let why = why.expect("needs the permission");
        assert_eq!((why.what, why.name().as_str()), (what, message));
    }

    #[test]
    fn what_an_empty_list_says_is_words() {
        let bind = |list: Value| {
            json!({"op": "set_binding", "id": "posts",
                   "binding": {"collection": "posts", "list": list}})
        };
        let says = |text: &str| bind(json!({"empty": text}));
        let (with, _) = then(&page(), json!([says("Nothing yet.")]));
        let look = |op: Value| {
            let (after, steps) = then(&with, json!([op]));
            needs_design_in_steps(&with, &after, &steps, &Past::default())
        };
        assert_eq!(look(says("Come back soon.")), None);
        for op in [
            bind(json!({})),
            bind(json!({"empty": "Nothing yet.", "limit": 3})),
        ] {
            assert_eq!(look(op).map(|why| why.what), Some(What::Look));
        }
        refused(json!([says("Nothing yet.")]), What::Look, "List of posts");
    }

    #[test]
    fn words_links_and_pictures_are_content() {
        allowed(json!([
            {"op": "set", "id": "title", "prop": "text", "value": "Hello"},
            {"op": "set", "id": "lead", "prop": "text", "value": "<b>Hi</b>"},
            {"op": "set", "id": "lead", "prop": "rich", "value": true},
            {"op": "set", "id": "photo", "prop": "src", "value": "/media/b.png"},
            {"op": "unset", "id": "photo", "prop": "alt"},
        ]));
        for op in [
            json!({"op": "set", "id": "title", "prop": "level", "value": 2}),
            json!({"op": "set", "id": "title", "prop": "look", "value": "title"}),
            json!({"op": "set_style", "id": "title", "prop": "color", "value": "#ff0000"}),
            json!({"op": "unset_style", "id": "title", "prop": "font-size"}),
            json!({"op": "set_binding", "id": "title",
                   "binding": {"collection": "posts", "field": "title"}}),
        ] {
            refused(json!([op]), What::Look, "Heading “Welcome to us”");
        }
        let anchor = json!([{"op": "set", "id": "s1", "prop": "anchor", "value": "x"}]);
        refused(anchor, What::Look, "Section “Welcome to us”");
        let page = json!([{"op": "set_style", "id": "p", "prop": "color", "value": "#ff0000"}]);
        refused(page, What::Look, "Page “Welcome to us”");
        let list = json!([{"op": "set_binding", "id": "posts", "binding": null}]);
        refused(list, What::Look, "List of posts");
        // A box has no words of its own, and nobody gives it some.
        let words = json!([{"op": "set_content", "id": "cards", "content": "x"}]);
        refused(words, What::Look, "Box “x”");
    }

    #[test]
    fn a_copy_stands_beside_what_it_copies() {
        let copy = |parent: &str, node: Value| json!([{"op": "insert", "parent": parent, "index": 1, "node": node}]);
        allowed(copy("cards", card("c", "Boxing")));
        // A line less or two more change nothing, one with a style does.
        let mut other = card("c", "Boxing");
        other["children"][1]["id"] = json!("other");
        let line = json!({"id": "c-u", "kind": "text", "props": {"text": "Bring a towel."}});
        other["children"].as_array_mut().unwrap().push(line);
        allowed(copy("cards", other.clone()));
        other["children"][2]["style"] = json!({"color": "#ff0000"});
        refused(copy("cards", other), What::Added, "Box “Boxing”");
        let mut other = card("c", "Boxing");
        other["style"]["padding"] = json!("8px");
        refused(copy("cards", other), What::Added, "Box “Boxing”");
        refused(copy("s1", card("c", "Boxing")), What::Added, "Box “Boxing”");
        // The name of a place comes along or not, but no other one does.
        let section = |anchor: Value| {
            let mut copy = serde_json::to_value(&page().children[0])
                .unwrap()
                .to_string();
            for id in ["s1", "title", "lead", "cards", "a", "b"] {
                copy = copy.replace(&format!("\"id\":\"{id}"), &format!("\"id\":\"new-{id}"));
            }
            let mut copy: Value = serde_json::from_str(&copy).unwrap();
            copy["props"] = anchor;
            copy
        };
        allowed(copy("p", section(json!({}))));
        allowed(copy("p", section(json!({"anchor": "top"}))));
        let other = section(json!({"anchor": "else"}));
        refused(copy("p", other), What::Added, "Section “Welcome to us”");
    }

    /// What the editor makes as one more of a block, and what it takes for a
    /// copy of its neighbour, is one here too.
    #[test]
    fn one_more_of_the_editor_is_a_copy() {
        let cases: Value = serde_json::from_str(include_str!("repeat.cases.json")).unwrap();
        let list = |name: &str| cases[name].as_array().unwrap().clone();
        let beside = |a: &Value, b: Node| {
            let page = node(json!({"id": "p", "kind": "page", "children": [
                {"id": "box", "kind": "container", "children": [a]}]}));
            let mut after = page.clone();
            after.children[0].children.push(b);
            needs_design(&page, &after, &Past::default())
        };
        for case in list("copies") {
            let copy = crate::repeat::copy(&node(case["from"].clone()), &mut std::iter::empty());
            assert_eq!(beside(&case["from"], copy), None);
        }
        for case in list("likes").iter().filter(|case| case["like"] == true) {
            for (here, other) in [("a", "b"), ("b", "a")] {
                let other =
                    crate::repeat::copy(&node(case[other].clone()), &mut std::iter::empty());
                assert_eq!(beside(&case[here], other), None, "{}", case["why"]);
            }
        }
    }

    #[test]
    fn a_plain_block_comes_as_every_new_one_is() {
        let add = |node: Value| json!([{"op": "insert", "parent": "s2", "index": 0, "node": node}]);
        let question = |mut answer: Value| {
            answer["id"] = json!("answer");
            json!({"id": "n", "kind": "accordion", "props": {"text": "When?"}, "children": [answer]})
        };
        let button = blocks::block("button").unwrap();
        let start = json!({"id": "n", "kind": "button", "props": button.start.props,
                           "style": button.start.style});
        for node in [
            json!({"id": "n", "kind": "text", "props": {"text": "New"}}),
            json!({"id": "n", "kind": "heading", "props": {"text": "New", "level": 2}}),
            json!({"id": "n", "kind": "image", "props": {"src": "/media/x.png"},
                   "style": {"margin": "16px 0 0 0"}}),
            json!({"id": "n", "kind": "text", "props": {"text": "", "optional": true, "rich": true},
                   "style": {"margin": "var(--site-space-m) 0 0 0"}}),
            json!({"id": "n", "kind": "heading", "props": {"text": "New", "level": 2},
                   "style": {"margin": "0"}}),
            start.clone(),
            question(json!({"kind": "text", "props": {"text": "Now"}})),
        ] {
            allowed(add(node));
        }
        let styled =
            json!({"kind": "text", "props": {"text": "Now"}, "style": {"color": "#ff0000"}});
        refused(add(question(styled)), What::Added, "Fold-out text “When?”");
        let column = question(json!({"kind": "container"}));
        refused(add(column), What::Added, "Fold-out text “When?”");
        let mut red = start;
        red["style"]["background-color"] = json!("#ff0000");
        refused(add(red), What::Added, "Button “Button”");
        for (node, name) in [
            (
                json!({"kind": "text", "props": {"text": "New"}, "style": {"color": "#ff0000"}}),
                "Text “New”",
            ),
            (
                json!({"kind": "text", "style": {"margin": "400px 0 0 0"}}),
                "Text",
            ),
            (json!({"kind": "text", "props": {"look": "title"}}), "Text"),
            (
                json!({"kind": "heading", "props": {"text": "New", "level": 1}}),
                "Heading “New”",
            ),
            (
                json!({"kind": "text", "binding": {"collection": "posts", "field": "x"}}),
                "Text",
            ),
            (json!({"kind": "section"}), "Section"),
            (json!({"kind": "container"}), "Box"),
            (
                json!({"kind": "link", "props": {"text": "Go"}}),
                "Link “Go”",
            ),
            (
                json!({"kind": "part", "props": {"part": "01HSTVD10AAAAAAAAAAAAAAAT1"}}),
                "Shared part",
            ),
        ] {
            let mut node = node;
            node["id"] = json!("n");
            refused(add(node), What::Added, name);
        }
    }

    #[test]
    fn a_section_of_ours_is_known() {
        fn heading(node: &mut Node) -> Option<&mut Node> {
            match node.kind == "heading" {
                true => Some(node),
                false => node.children.iter_mut().find_map(heading),
            }
        }
        for (name, section) in crate::sections::all() {
            let built = section
                .build(&Default::default(), std::iter::empty())
                .unwrap();
            let ops = json!([{"op": "insert", "parent": "p", "index": 1, "node": built}]);
            let (after, _) = then(&page(), ops);
            let known = Past::built([&built]);
            assert_eq!(needs_design(&page(), &after, &known), None, "{name}");
            assert!(needs_design(&page(), &after, &Past::default()).is_some());
            // Its words may be others by the time it is saved, and its look not.
            let mut said = after.clone();
            let Some(title) = heading(&mut said.children[1]) else {
                continue;
            };
            title.props.insert("text".into(), json!("Hi"));
            assert_eq!(needs_design(&page(), &said, &known), None, "{name}");
            let mut red = after;
            let title = heading(&mut red.children[1]).unwrap();
            title.style.insert("color".into(), json!("#ff0000"));
            assert!(needs_design(&page(), &red, &known).is_some(), "{name}");
        }
    }

    #[test]
    fn the_order_changes_in_one_place_only() {
        allowed(json!([{"op": "move", "id": "b", "parent": "cards", "index": 0}]));
        allowed(json!([{"op": "move", "id": "s2", "parent": "p", "index": 0}]));
        let out = json!([{"op": "move", "id": "a", "parent": "s2", "index": 0}]);
        refused(out, What::Added, "Box “Yoga”");
        // A plain one could be taken away and added there as well.
        allowed(json!([{"op": "move", "id": "photo", "parent": "s1", "index": 0}]));
    }

    #[test]
    fn what_is_taken_away_can_be_made_again_or_is_whole() {
        let gone = |ids: &[&str]| {
            let ops = ids.iter().map(|id| json!({"op": "remove", "id": id}));
            Value::Array(ops.collect())
        };
        for ids in [&["s1"][..], &["photo"], &["lead"], &["a"], &["b"]] {
            allowed(gone(ids));
        }
        refused(gone(&["a", "b"]), What::Removed, "Box “Yoga”");
        refused(gone(&["title"]), What::Removed, "Heading “Welcome to us”");
        refused(gone(&["cards"]), What::Removed, "Box “Yoga”");
        refused(gone(&["posts"]), What::Removed, "List of posts");
    }

    /// The editor shows its button by the same rule.
    #[test]
    fn the_editor_knows_what_can_be_taken_away() {
        let cases: Value = serde_json::from_str(include_str!("removal.cases.json")).unwrap();
        let page = node(cases["page"].clone());
        for (list, may) in [("may", true), ("not", false)] {
            for id in cases[list].as_array().unwrap() {
                let (after, _) = then(&page, json!([{"op": "remove", "id": id}]));
                let is_free = needs_design(&page, &after, &Past::default()).is_none();
                assert_eq!(is_free, may, "{id}");
            }
        }
    }

    #[test]
    fn the_rows_of_a_table_stay_equally_long() {
        let row = |id: &str, texts: [&str; 2]| {
            let cell = |n: usize| json!({"id": format!("{id}{n}"), "kind": "text", "props": {"text": texts[n]}});
            json!({"id": id, "kind": "container", "children": [cell(0), cell(1)]})
        };
        let before = node(json!({"id": "p", "kind": "page", "children": [
            {"id": "t", "kind": "table", "props": {"repeats": "line"}, "children": [
                row("a", ["Wine", "Glass"]), row("b", ["Riesling", "6.50"]), row("c", ["Douro red", "7.00"]),
            ]},
        ]}));
        let judge = |ops: Value| {
            let (after, steps) = then(&before, ops);
            let why = needs_design_in_steps(&before, &after, &steps, &Past::default());
            why.map(|why| (why.what, why.name()))
        };
        let new = |parent: &str, id: &str| json!({"op": "insert", "parent": parent, "index": 2, "node": {"id": id, "kind": "text", "props": {"text": "9.00"}}});
        for ops in [
            json!([{"op": "remove", "id": "b0"}]),
            json!([new("b", "n")]),
            json!([{"op": "move", "id": "b0", "parent": "c", "index": 0}]),
        ] {
            assert_eq!(judge(ops), Some((What::Cells, "Table “Wine”".into())));
        }
        for ops in [
            json!([{"op": "set", "id": "b0", "prop": "text", "value": ""}]),
            json!([{"op": "remove", "id": "b"}]),
            json!([new("a", "x"), new("b", "y"), new("c", "z")]),
            json!([{"op": "remove", "id": "a1"}, {"op": "remove", "id": "b1"}, {"op": "remove", "id": "c1"}]),
        ] {
            assert_eq!(judge(ops), None);
        }
        // One that was uneven before can still be written in.
        let (odd, _) = then(&before, json!([{"op": "remove", "id": "b0"}]));
        let (after, _) = then(&odd, json!([{"op": "remove", "id": "c0"}]));
        assert_eq!(uneven(&odd, &after), None);
    }

    #[test]
    fn several_steps_in_one_save_are_judged_one_by_one() {
        // A copy, and then its first line is taken out: the copy alone has a
        // line with a style of its own, and nothing like it stays.
        let mut copy = card("c", "Boxing");
        copy["children"][1]["props"]["look"] = json!("lead");
        let mut base = page();
        for card in &mut base.children[0].children[2].children {
            card.children[1].props.insert("look".into(), json!("lead"));
        }
        let ops = json!([
            {"op": "insert", "parent": "cards", "index": 2, "node": copy},
            {"op": "remove", "id": "c-t"},
        ]);
        let (after, steps) = then(&base, ops);
        let known = Past::default();
        assert!(needs_design(&base, &after, &known).is_some());
        assert_eq!(needs_design_in_steps(&base, &after, &steps, &known), None);
        // The steps count only when they lead to what is stored.
        assert!(needs_design_in_steps(&base, &after, &steps[..1], &known).is_some());
        // There and back is nothing, although each half needs the permission.
        allowed(json!([
            {"op": "set_style", "id": "title", "prop": "color", "value": "#ff0000"},
            {"op": "unset_style", "id": "title", "prop": "color"},
        ]));
    }

    #[test]
    fn a_block_comes_back_as_it_was() {
        let (without, _) = then(&page(), json!([{"op": "remove", "id": "title"}]));
        let title = page().children[0].children[0].clone();
        let mut known = Past::default();
        assert!(needs_design(&without, &page(), &known).is_some());
        let open = unexplained(&without, &page(), &known);
        assert!(open.contains("title") && !open.contains("lead"), "{open:?}");
        assert!(known.learn(Some("s1"), &title, Some(&open)));
        assert!(!known.learn(Some("s1"), &title, Some(&open)), "only once");
        assert_eq!(needs_design(&without, &page(), &known), None);
        // With other words, but not with another look and not elsewhere.
        let put = |parent: &str, change: &dyn Fn(&mut Node)| {
            let mut node = title.clone();
            change(&mut node);
            let op = json!([{"op": "insert", "parent": parent, "index": 0, "node": node}]);
            needs_design(&without, &then(&without, op).0, &known)
        };
        assert_eq!(
            put("s1", &|n| drop(n.props.insert("text".into(), json!("x")))),
            None
        );
        assert!(put("s1", &|n| n.style.clear()).is_some());
        assert!(put("s2", &|_| {}).is_some());
        // A whole section comes back with everything in it.
        let (without, _) = then(&page(), json!([{"op": "remove", "id": "s1"}]));
        let mut known = Past::default();
        known.learn(None, &page(), Some(&unexplained(&without, &page(), &known)));
        assert_eq!(needs_design(&without, &page(), &known), None);
        let mut other = page();
        other.children[0].children[2].children[0].children.clear();
        let why = needs_design(&without, &other, &known).unwrap();
        assert_eq!(why.what, What::Added);
    }

    /// Nobody can put a look into the history that was never on the page.
    #[test]
    fn a_change_leaves_what_was_there_before_it() {
        let gone = |ops: Value| {
            let ops: Vec<Op> = serde_json::from_value(ops).unwrap();
            taken_away(&changes::invert(&page(), &ops).unwrap())
        };
        let section = page().children[0].clone();
        let red = json!({"op": "set_style", "id": "s1", "prop": "color", "value": "#ff0000"});
        let red_title =
            json!({"op": "set_style", "id": "title", "prop": "color", "value": "#ff0000"});
        let away = json!({"op": "remove", "id": "s1"});
        let as_it_was = vec![("p".to_owned(), section.clone())];
        assert_eq!(gone(json!([away])), as_it_was);
        assert_eq!(gone(json!([red, red_title, away])), as_it_was);
        let out = json!({"op": "move", "id": "a", "parent": "s2", "index": 0});
        let more = json!({"op": "insert", "parent": "s1", "index": 0,
                          "node": {"id": "n", "kind": "text"}});
        assert_eq!(
            gone(json!([{"op": "remove", "id": "lead"}, more, away])),
            as_it_was
        );
        // One that came in from elsewhere is not known here, so nothing is told.
        assert_eq!(gone(json!([out, away])), []);
        let within = json!({"op": "move", "id": "a", "parent": "s1", "index": 0});
        assert_eq!(gone(json!([within, away])), as_it_was);
        assert_eq!(gone(json!([more, {"op": "remove", "id": "n"}])), []);
        assert_eq!(gone(json!([red])), []);
        // Moved, then taken away: it stood where it was moved from.
        let moved = gone(json!([out, {"op": "remove", "id": "a"}]));
        assert_eq!(moved.len(), 1);
        assert_eq!(
            (moved[0].0.as_str(), moved[0].1.id.as_str()),
            ("cards", "a")
        );
    }

    #[test]
    fn words_that_an_import_left_on_a_box_can_be_written_again() {
        let mut before = page();
        let words = |node: &mut Node, text: &str| {
            node.children[0].children[2]
                .props
                .insert("text".into(), json!(text))
        };
        words(&mut before, "Our classes");
        let mut after = before.clone();
        words(&mut after, "All classes");
        assert_eq!(needs_design(&before, &after, &Past::default()), None);
        assert!(needs_design(&page(), &after, &Past::default()).is_some());
    }

    #[test]
    fn a_message_says_which_block_in_plain_words() {
        let mut long = node(json!({"id": "x", "kind": "text"}));
        long.props.insert(
            "text".into(),
            json!(format!("<p>{}</p>", "word ".repeat(30))),
        );
        let why = NeedsDesign::new(What::Look, &long);
        assert_eq!(
            why.message(),
            "Only people who may change the design can change how this looks: \
             Text “word word word word word word word word…”."
        );
        let page = NeedsDesign::page("p", "Prices").message();
        assert!(page.ends_with("can add a page with a layout of its own: Page “Prices”."));
    }
}
