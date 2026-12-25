//! Edits at addresses, turned into the steps that store them.
//!
//! Each edit is checked against the page as the ones before it left it, and the
//! first one that does not work ends the call: nothing has been written then.

use super::address::{self, Thing};
use super::build::{self, spaced};
use super::names::Names;
use super::outline::{
    block_id, describe, field_value, has_unseen, is_rich, quoted, words, Outline, View,
};
use super::read;
use super::refs::{Found, Refs};
use super::refusal::{Code, Problem, Refusal};
use super::say::{self, edit as text, value as value_text, whole};
use super::value::{self, refuse, Around, Slot};
use crate::publish::check_page_path;
use gesso_core::blocks;
use gesso_core::changes::{apply_mut, find, Node, Op};
use gesso_core::content::{Field, FieldType, Target};
use gesso_core::{guard, repeat};
use gesso_db::change_sets::{self, field_of, Desk};
use gesso_db::targets::Doc;
use gesso_db::{addresses, bindings, revisions, DbError};
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Longest description that search results show in full.
pub(crate) const MAX_DESCRIPTION: usize = 160;
pub(crate) const MAX_TITLE: usize = 120;

const KEYS: [&str; 10] = [
    "at", "do", "name", "value", "find", "with", "place", "blocks", "from", "texts",
];

/// What a whole page has beside its blocks.
pub(crate) const BESIDE: [&str; 4] = ["title", "slug", "description", "search_title"];

/// Where a text stands in another one: from which byte to which.
type Spans = Vec<(usize, usize)>;

/// What the answer says about an edit.
enum Told {
    /// A block that is there still, and its line before.
    Block {
        id: String,
        was: String,
    },
    /// A field, or a value beside the blocks: what was there and what is.
    Value {
        name: String,
        was: String,
    },
    New {
        id: String,
    },
    Gone {
        was: String,
    },
    Moved {
        id: String,
    },
    Trash,
}

/// A page or an entry that is being edited.
pub(crate) struct Work {
    pub address: String,
    pub target: Target,
    pub desk: Desk,
    /// With the edits so far.
    node: Node,
    refs: Refs,
    around: Around,
    fields: Vec<Field>,
    title_field: Option<String>,
    pub ops: Vec<Op>,
    /// Which edit each step belongs to.
    of: Vec<usize>,
    pub built: Vec<Node>,
    /// Title, slug, description and search title of a page: what it is now,
    /// what it should be, and the edit that says so.
    pub beside: BTreeMap<&'static str, (Value, String, usize)>,
    pub trash: Option<usize>,
    told: Vec<Told>,
    removed: BTreeSet<String>,
}

/// New alt text of a file.
pub(crate) struct Alt {
    pub media: String,
    pub address: String,
    pub before: String,
    pub after: String,
}

#[derive(Default)]
pub(crate) struct Plan {
    pub works: Vec<Work>,
    pub alts: Vec<Alt>,
    /// What does not stop the change, and somebody should know.
    pub notes: Vec<String>,
}

pub(crate) struct Planner<'a> {
    pub names: &'a mut Names,
    /// The change that the edits go into, if there is one already.
    pub set: Option<&'a str>,
    /// The person may change the design.
    pub design: bool,
    /// Revisions that the app read, by address.
    pub rev: Option<&'a Map<String, Value>>,
    pub plan: Plan,
    /// Which [`Work`] an address led to.
    seen: HashMap<String, usize>,
}

enum Place {
    Work(usize),
    File(String),
}

fn text_of<'a>(edit: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    edit.get(key).and_then(Value::as_str)
}

impl<'a> Planner<'a> {
    pub(crate) fn new(names: &'a mut Names, set: Option<&'a str>, design: bool) -> Self {
        Self {
            names,
            set,
            design,
            rev: None,
            plan: Plan::default(),
            seen: HashMap::new(),
        }
    }

    /// Take in all of `edits`, in order.
    pub(crate) async fn all(
        &mut self,
        conn: &mut SqliteConnection,
        edits: &[Value],
    ) -> Result<(), Problem> {
        for (at, edit) in edits.iter().enumerate() {
            let done = self.one(conn, at + 1, edit).await;
            done.map_err(|problem| problem.before(&text::which(at + 1, edits.len())))?;
        }
        Ok(())
    }

    async fn one(
        &mut self,
        conn: &mut SqliteConnection,
        number: usize,
        edit: &Value,
    ) -> Result<(), Problem> {
        let shape = |what: &str| refuse(Code::ValueRefused, what).next(text::KNOWN);
        let edit = edit.as_object().ok_or_else(|| shape(text::NO_ADDRESS))?;
        if let Some(other) = edit.keys().find(|key| !KEYS.contains(&key.as_str())) {
            let refusal = refuse(Code::UnknownField, text::unknown(other));
            return Err(refusal.allowed(text::KNOWN).into());
        }
        let at =
            text_of(edit, "at").ok_or_else(|| shape(text::NO_ADDRESS).allowed(text::ADDRESS))?;
        let parsed = address::parse(at);
        if parsed.thing.is_empty() {
            return Err(shape(text::NO_ADDRESS).allowed(text::ADDRESS).into());
        }
        let part = parsed.part;
        let doing = text_of(edit, "do").unwrap_or_default();
        let place = self.place(conn, parsed.thing).await?;
        let index = match place {
            Place::File(id) => return self.file(edit, doing, part, &id),
            Place::Work(index) => index,
        };
        if self.plan.works[index].trash.is_some() {
            return Err(refuse(Code::ValueRefused, text::TRASHED).into());
        }
        let is_item = matches!(self.plan.works[index].desk.draft, Doc::Item { .. });
        match doing {
            "set" => {
                let value = edit.get("value");
                let value = value.ok_or_else(|| shape(text::NO_VALUE))?;
                let name = text_of(edit, "name");
                match (is_item, part) {
                    (true, part) => {
                        let name = part.or(name);
                        let name = name.ok_or_else(|| shape(text::ITEM_FIELD))?;
                        self.field(conn, index, number, name, value).await
                    }
                    (false, None) => self.beside(conn, index, number, name, value).await,
                    // The answers name them like that.
                    (false, Some(part)) if BESIDE.contains(&part) => {
                        self.beside(conn, index, number, Some(part), value).await
                    }
                    (false, Some(part)) => {
                        let id = self.plan.works[index].block(part)?;
                        self.set(conn, index, number, &id, name, value).await
                    }
                }
            }
            "replace_text" => {
                let find = text_of(edit, "find").filter(|find| !find.is_empty());
                let (Some(find), Some(with)) = (find, text_of(edit, "with")) else {
                    return Err(shape(text::NO_FIND).into());
                };
                let name = text_of(edit, "name");
                let part = if is_item { part.or(name) } else { part };
                self.replace(conn, index, number, part, (find, with)).await
            }
            "trash" => {
                if part.is_some() {
                    return Err(refuse(Code::ValueRefused, text::TRASH_WHOLE).into());
                }
                let work = &mut self.plan.works[index];
                work.trash = Some(number);
                work.told.push(Told::Trash);
                Ok(())
            }
            "remove" if part.is_some_and(|part| self.plan.works[index].kept(part).is_some()) => {
                let work = &mut self.plan.works[index];
                let (op, was) = part.and_then(|part| work.kept(part)).ok_or_else(no_block)?;
                work.put(number, vec![op])?;
                work.told.push(Told::Gone { was });
                Ok(())
            }
            "repeat" | "insert" | "move" | "remove" if is_item => {
                Err(refuse(Code::ValueRefused, text::ITEM_ONLY).into())
            }
            "repeat" => self.repeat(conn, index, number, part, edit).await,
            "insert" => self.insert(conn, index, number, part, edit).await,
            "move" => self.shift(index, number, part, edit),
            "remove" => {
                let Some(part) = part else {
                    return Err(refuse(Code::ValueRefused, text::REMOVE_WHOLE).into());
                };
                let work = &mut self.plan.works[index];
                let id = work.block(part)?;
                let was = work.line(&id, self.names);
                let mut gone = BTreeSet::new();
                ids(find(&work.node, &id), &mut gone);
                work.put(number, vec![Op::Remove { id }])?;
                work.removed.extend(gone);
                work.told.push(Told::Gone { was });
                Ok(())
            }
            other => {
                let what = match other {
                    "" => text::not_do("(nothing)"),
                    other => text::not_do(other),
                };
                Err(refuse(Code::ValueRefused, what).allowed(text::DOS).into())
            }
        }
    }

    async fn place(&mut self, conn: &mut SqliteConnection, thing: &str) -> Result<Place, Problem> {
        if let Some(index) = self.seen.get(thing) {
            return Ok(Place::Work(*index));
        }
        let target = match address::find(conn, self.names, thing).await? {
            Thing::File(id) => return Ok(Place::File(id)),
            Thing::Doc(target) => target,
        };
        let known = self
            .plan
            .works
            .iter()
            .position(|w| w.target.id == target.id);
        let index = match known {
            Some(index) => index,
            None => {
                let work = self.open(conn, &target).await?;
                self.plan.works.push(work);
                self.plan.works.len() - 1
            }
        };
        self.seen.insert(thing.to_owned(), index);
        Ok(Place::Work(index))
    }

    pub(crate) async fn open(
        &mut self,
        conn: &mut SqliteConnection,
        target: &Target,
    ) -> Result<Work, Problem> {
        let site = self.names.site.clone();
        let desk = change_sets::open_in(conn, &site, self.set, target).await?;
        let desk = match desk.ok_or(DbError::NotFound)? {
            Ok(desk) => desk,
            Err(clash) => {
                let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
                let address = address::of(conn, &doc).await?;
                return Err(since(&address, clash.by.as_deref()).into());
            }
        };
        let node = desk.doc.node();
        read::learn(conn, self.names, &desk.doc, &node).await?;
        let mut around = Around {
            design: self.design,
            template: None,
        };
        let mut title_field = None;
        match &desk.doc {
            Doc::Page(page) => around.template = bindings::template_of(conn, &page.id).await?,
            Doc::Item { item, .. } => {
                let mut shapes = self.names.schema.collections.iter();
                let shape = shapes.find(|shape| shape.collection.id == item.collection_id);
                title_field = shape.and_then(|shape| shape.collection.title_field.clone());
            }
        }
        Ok(Work {
            address: address::of(conn, &desk.doc).await?,
            target: target.clone(),
            refs: Refs::of(&node),
            fields: read::fields_of(self.names, &desk.doc).to_vec(),
            desk,
            node,
            around,
            title_field,
            ops: Vec::new(),
            of: Vec::new(),
            built: Vec::new(),
            beside: BTreeMap::new(),
            trash: None,
            told: Vec::new(),
            removed: BTreeSet::new(),
        })
    }

    fn file(
        &mut self,
        edit: &Map<String, Value>,
        doing: &str,
        part: Option<&str>,
        id: &str,
    ) -> Result<(), Problem> {
        let name = part.or(text_of(edit, "name")).unwrap_or("alt");
        let file = self.names.file(id).filter(|file| file.kind == "image");
        let (Some(file), "set", "alt") = (file, doing, name) else {
            return Err(refuse(Code::UnknownField, text::FILE_ONLY).into());
        };
        if file.waits.is_some() {
            let what = text::file_waits(&file.address);
            return Err(refuse(Code::ValueRefused, what)
                .next(text::FILE_WAITS_NEXT)
                .into());
        }
        let value = edit.get("value").unwrap_or(&Value::Null);
        let said = value::line("alt", value)?;
        let said = crate::media::clean_alt(&said)
            .map_err(|_| refuse(Code::ValueRefused, crate::media::ALT_TOO_LONG))?;
        self.plan.alts.retain(|alt| alt.media != id);
        self.plan.alts.push(Alt {
            media: id.to_owned(),
            address: file.address.clone(),
            before: file.alt.clone(),
            after: said,
        });
        Ok(())
    }

    async fn set(
        &mut self,
        conn: &mut SqliteConnection,
        index: usize,
        number: usize,
        id: &str,
        name: Option<&str>,
        value: &Value,
    ) -> Result<(), Problem> {
        let work = &mut self.plan.works[index];
        let node = find(&work.node, id).ok_or(DbError::NotFound)?;
        let was = line_of(node, self.names);
        let ops = value::set(conn, self.names, &work.around, node, name, value).await?;
        self.plan
            .notes
            .extend(value::dead_links(conn, self.names, &ops).await?);
        work.put(number, ops)?;
        work.tell_block(id, was);
        Ok(())
    }

    /// Title, address and search text of a whole page.
    async fn beside(
        &mut self,
        conn: &mut SqliteConnection,
        index: usize,
        number: usize,
        name: Option<&str>,
        value: &Value,
    ) -> Result<(), Problem> {
        let name = name.unwrap_or_default();
        let Some(name) = BESIDE.into_iter().find(|known| *known == name) else {
            let what = match name {
                "" => text::NO_BLOCK.to_owned(),
                name => value_text::no_name("page", name),
            };
            return Err(refuse(Code::UnknownField, what)
                .allowed(whole::FIELDS)
                .into());
        };
        let site = self.names.site.clone();
        let work = &mut self.plan.works[index];
        let Doc::Page(page) = &work.desk.doc else {
            return Err(DbError::NotFound.into());
        };
        if name != "title" && !page.has_address() {
            return Err(refuse(Code::UnknownField, whole::NO_ADDRESS).into());
        }
        let said = whole_value(name, value)?;
        if name == "slug" && said != page.slug {
            check_slug(conn, &site, &said, Some(&work.target)).await?;
        }
        let was = field_of(&work.desk.draft, name);
        work.tell_value(name, quoted(was.as_str().unwrap_or_default()));
        work.beside.insert(name, (was, said, number));
        Ok(())
    }

    async fn field(
        &mut self,
        conn: &mut SqliteConnection,
        index: usize,
        number: usize,
        name: &str,
        value: &Value,
    ) -> Result<(), Problem> {
        let work = &mut self.plan.works[index];
        let id = work.node.id.clone();
        let key = work.key(name)?;
        let was = work.shown(&key, self.names);
        let old = work.node.props.get(&key).cloned().unwrap_or(Value::Null);
        let is_title = work.title_field.as_deref() == Some(&*key);
        let nothing = value.as_str().is_some_and(|text| text.trim().is_empty());
        if is_title && (nothing || value.is_null()) {
            let what = value_text::wrong(name, &value.to_string());
            return Err(refuse(Code::ValueRefused, what)
                .allowed(whole::TITLE)
                .into());
        }
        let op = if value.is_null() && !key.starts_with("$slug") {
            Op::Unset { id, prop: key }
        } else {
            let value = match work.fields.iter().find(|field| field.key == key) {
                Some(field) => {
                    let slot = Slot {
                        key: &field.key,
                        kind: field.field_type,
                        options: &field.options,
                    };
                    value::field(conn, self.names, slot, value, &old).await?
                }
                None => json!(whole_value(named(&key), value)?),
            };
            Op::Set {
                id,
                prop: key,
                value,
            }
        };
        let ops = vec![op];
        let dead = value::dead_links(conn, self.names, &ops).await?;
        work.put(number, ops)?;
        work.tell_value(name, was);
        self.plan.notes.extend(dead);
        Ok(())
    }

    async fn replace(
        &mut self,
        conn: &mut SqliteConnection,
        index: usize,
        number: usize,
        part: Option<&str>,
        (find_text, with): (&str, &str),
    ) -> Result<(), Problem> {
        let work = &self.plan.works[index];
        // Name of the place, and the text there.
        let mut places: Vec<(String, String)> = Vec::new();
        if work.fields.is_empty() {
            let from = match part {
                Some(part) => work.block(part)?,
                None => work.node.id.clone(),
            };
            texts_in(find(&work.node, &from), self.names, &mut places);
        } else {
            let only = part.map(|part| work.key(part)).transpose()?;
            for field in &work.fields {
                if only.as_ref().is_some_and(|only| *only != field.key) {
                    continue;
                }
                let value = work.node.props.get(&field.key).unwrap_or(&Value::Null);
                let text = value::field_text(field.field_type, value, self.names);
                places.extend(text.map(|text| (field.key.clone(), text)));
            }
        }
        let found: Vec<(&(String, String), Spans)> = places
            .iter()
            .map(|place| (place, written(&place.1, occurrences(&place.1, find_text))))
            .filter(|(_, at)| !at.is_empty())
            .collect();
        let count: usize = found.iter().map(|(_, at)| at.len()).sum();
        let name = |id: &str| match work.fields.is_empty() {
            true => work.refs.short(id).to_owned(),
            false => id.to_owned(),
        };
        if count > 1 {
            let refs: Vec<String> = found.iter().map(|((id, _), _)| name(id)).collect();
            let refs: Vec<&str> = refs.iter().map(String::as_str).take(10).collect();
            return Err(
                refuse(Code::TextNotFound, text::twice(find_text, count, &refs))
                    .next(text::FIND_TWICE)
                    .into(),
            );
        }
        let Some(((id, old), at)) = found.first() else {
            // It may have been there when the app read it.
            let rev = self.rev.and_then(|rev| rev.get(&work.address));
            if let Some(revision) = rev.and_then(Value::as_i64) {
                let ops = places.iter().map(|(id, _)| work.touching(id)).collect();
                work.check_ops_since(conn, revision, &ops).await?;
            }
            let mut refusal = refuse(Code::TextNotFound, text::no_text(find_text));
            if let Some(close) = closest_text(&places, find_text) {
                refusal = refusal.allowed(text::closest_text(&close));
            }
            return Err(refusal.next(text::FIND_READ).into());
        };
        let (from, to) = at[0];
        let new = format!("{}{with}{}", &old[..from], &old[to..]);
        let id = id.clone();
        let of = |work: &Work| match work.fields.is_empty() {
            true => find(&work.node, &id).map(|node| node.props.clone()),
            false => Some(work.node.props.clone()),
        };
        let was = of(work);
        match work.fields.is_empty() {
            true => self.set(conn, index, number, &id, None, &json!(new)).await,
            false => self.field(conn, index, number, &id, &json!(new)).await,
        }?;
        if of(&self.plan.works[index]) == was {
            return Err(refuse(Code::ValueRefused, text::SAME).into());
        }
        Ok(())
    }

    async fn repeat(
        &mut self,
        conn: &mut SqliteConnection,
        index: usize,
        number: usize,
        part: Option<&str>,
        edit: &Map<String, Value>,
    ) -> Result<(), Problem> {
        let part = part.ok_or_else(no_block)?;
        let work = &self.plan.works[index];
        let id = work.block(part)?;
        let from = find(&work.node, &id).ok_or(DbError::NotFound)?;
        let mut copy = repeat::copy(from, &mut std::iter::empty());
        let given = match edit.get("texts") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(texts)) => texts.clone(),
            Some(one) => vec![one.clone()],
        };
        let mut slots = Vec::new();
        slots_of(&copy, from, self.names, &mut slots);
        if given.len() > slots.len() {
            let room: Vec<&str> = slots.iter().map(|(_, says)| says.as_str()).collect();
            let what = text::texts(slots.len(), &room.join(", "));
            return Err(refuse(Code::ValueRefused, what).into());
        }
        let mut ops = Vec::new();
        for ((slot, _), said) in slots.iter().zip(&given) {
            let node = find(&copy, slot).ok_or(DbError::NotFound)?;
            ops.extend(value::set(conn, self.names, &work.around, node, None, said).await?);
        }
        fill(&mut copy, &ops)?;
        let (parent, at) = work.beside_of(&id, edit, "after")?;
        let id = copy.id.clone();
        let op = Op::Insert {
            parent,
            index: at,
            node: copy,
        };
        let work = &mut self.plan.works[index];
        work.put(number, vec![op])?;
        work.refs = Refs::of(&work.node);
        work.told.push(Told::New { id });
        Ok(())
    }

    async fn insert(
        &mut self,
        conn: &mut SqliteConnection,
        index: usize,
        number: usize,
        part: Option<&str>,
        edit: &Map<String, Value>,
    ) -> Result<(), Problem> {
        let list = match edit.get("blocks") {
            Some(Value::Array(list)) if !list.is_empty() => list.as_slice(),
            Some(one @ Value::Object(_)) => std::slice::from_ref(one),
            _ => return Err(refuse(Code::ValueRefused, text::NO_BLOCKS).into()),
        };
        let work = &self.plan.works[index];
        let around = work.around.clone();
        let goes = match part {
            Some(part) => {
                let at = work.block(part)?;
                let parent = match place_of(edit, "after")? {
                    "inside" => Some(at),
                    _ => parent_of(&work.node, &at).map(|parent| parent.id.clone()),
                };
                parent.map_or(build::Place::Free, |id| {
                    build::Place::within(&work.node, &id)
                })
            }
            None => build::Place::Free,
        };
        let built = build::all(conn, self.names, &around, list, goes).await?;
        self.put_blocks(conn, index, number, part, edit, built)
            .await
    }

    /// Put blocks that are ready into the page, in order.
    async fn put_blocks(
        &mut self,
        conn: &mut SqliteConnection,
        index: usize,
        number: usize,
        part: Option<&str>,
        edit: &Map<String, Value>,
        built: Vec<build::Built>,
    ) -> Result<(), Problem> {
        let work = &mut self.plan.works[index];
        let anchor = part.map(|part| work.block(part)).transpose()?;
        // Each goes after the one before it.
        let mut last: Option<String> = None;
        for one in built {
            let (parent, at) = match (&last, &anchor) {
                (Some(last), _) => work.place_for(&one.node, Some(last), "after")?,
                (None, None) => match place_of(edit, "inside")? {
                    "inside" => work.place_for(&one.node, None, "inside")?,
                    _ => return Err(refuse(Code::ValueRefused, text::PLACE_PAGE).into()),
                },
                (None, Some(id)) => {
                    work.place_for(&one.node, Some(id), place_of(edit, "after")?)?
                }
            };
            self.plan.notes.extend(one.examples);
            let mut node = one.node;
            if one.section {
                work.built.push(node.clone());
            } else {
                let parent = find(&work.node, &parent).ok_or(DbError::NotFound)?;
                if let Some(like) = plain_beside(parent, at as usize, &node) {
                    let like = format!("{}#{}", work.address, work.refs.short(&like.id));
                    self.plan.notes.push(text::plain_beside(&like));
                }
                use build::Place;
                if !matches!(
                    Place::within(&work.node, &parent.id),
                    Place::Table | Place::Row
                ) {
                    node = spaced(parent, at as usize, node);
                }
            }
            let id = node.id.clone();
            let op = Op::Insert {
                parent,
                index: at,
                node,
            };
            let ops = vec![op];
            self.plan
                .notes
                .extend(value::dead_links(conn, self.names, &ops).await?);
            work.put(number, ops)?;
            work.told.push(Told::New { id: id.clone() });
            last = Some(id);
        }
        work.refs = Refs::of(&work.node);
        Ok(())
    }

    /// Put `list` at the end of a page that is new.
    pub(crate) async fn fill(
        &mut self,
        conn: &mut SqliteConnection,
        target: &Target,
        list: &[Value],
    ) -> Result<(), Problem> {
        let work = self.open(conn, target).await?;
        let around = work.around.clone();
        self.plan.works.push(work);
        let index = self.plan.works.len() - 1;
        let built = build::all(conn, self.names, &around, list, build::Place::Free).await?;
        self.put_blocks(conn, index, 1, None, &Map::new(), built)
            .await
    }

    fn shift(
        &mut self,
        index: usize,
        number: usize,
        part: Option<&str>,
        edit: &Map<String, Value>,
    ) -> Result<(), Problem> {
        let raw = text_of(edit, "from");
        let raw = raw.ok_or_else(|| refuse(Code::ValueRefused, text::NO_FROM))?;
        let from = address::parse(raw);
        let from = match (from.thing, from.part) {
            ("", Some(part)) | (part, None) => part,
            (thing, Some(part)) if self.seen.get(thing) == Some(&index) => part,
            _ => return Err(refuse(Code::ValueRefused, text::FROM_ELSEWHERE).into()),
        };
        let work = &mut self.plan.works[index];
        let id = work.block(from)?;
        let to = part.map(|part| work.block(part)).transpose()?;
        let moving = find(&work.node, &id).ok_or(DbError::NotFound)?.clone();
        let place = match to {
            Some(_) => place_of(edit, "after")?,
            None => place_of(edit, "inside")?,
        };
        if to.is_none() && place != "inside" {
            return Err(refuse(Code::ValueRefused, text::PLACE_PAGE).into());
        }
        if to.as_deref().is_some_and(|to| find(&moving, to).is_some()) {
            return Err(refuse(Code::ValueRefused, text::INTO_ITSELF).into());
        }
        // Counted without the block, as it is stored.
        let mut without = work.node.clone();
        fill(&mut without, &[Op::Remove { id: id.clone() }])?;
        let (parent, at) = place_in(&without, &moving, to.as_deref(), place)?;
        let op = Op::Move {
            id: id.clone(),
            parent,
            index: at,
        };
        work.put(number, vec![op])?;
        work.told.push(Told::Moved { id });
        Ok(())
    }
}

fn parent_of<'n>(page: &'n Node, id: &str) -> Option<&'n Node> {
    match page.children.iter().any(|child| child.id == id) {
        true => Some(page),
        false => page.children.iter().find_map(|child| parent_of(child, id)),
    }
}

/// The block beside the place of a new one that is of the same kind and has a
/// look of its own, which the new one lacks: one more card of a row, say.
fn plain_beside<'n>(parent: &'n Node, at: usize, new: &Node) -> Option<&'n Node> {
    fn styled(node: &Node) -> usize {
        node.style.len() + node.children.iter().map(styled).sum::<usize>()
    }
    let before = at.checked_sub(1).and_then(|at| parent.children.get(at));
    let beside = before.into_iter().chain(parent.children.get(at));
    let same = |one: &&Node| one.kind == new.kind && !one.children.is_empty();
    // A row and not a page, whose parts are all different.
    let mut beside = beside.filter(same).filter(|_| parent.kind != "page");
    beside.find(|one| styled(one) > styled(new) + 1)
}

/// Somebody else was faster.
pub(crate) fn since(address: &str, by: Option<&str>) -> Refusal {
    let by = by.unwrap_or("Somebody");
    refuse(Code::ChangedSince, whole::changed(address, by)).next(whole::READ_AGAIN)
}

fn no_block() -> Refusal {
    refuse(Code::ValueRefused, text::NO_BLOCK).next(text::NO_BLOCK_NEXT)
}

fn place_of<'e>(edit: &'e Map<String, Value>, default: &'e str) -> Result<&'e str, Refusal> {
    match edit.get("place") {
        None | Some(Value::Null) => Ok(default),
        Some(Value::String(place)) if ["before", "after", "inside"].contains(&place.as_str()) => {
            Ok(place)
        }
        Some(_) => Err(refuse(Code::ValueRefused, text::PLACES)),
    }
}

/// `$slug` as an app calls it.
pub(crate) fn named(key: &str) -> &str {
    match key {
        "$slug" => "slug",
        "$seo.title" => "search_title",
        key => key.strip_prefix("$seo.").unwrap_or(key),
    }
}

/// Title, slug, description or search title.
pub(crate) fn whole_value(name: &str, value: &Value) -> Result<String, Refusal> {
    let refused = |allowed: &str| {
        let shown = say::clip(&value.to_string(), 200);
        refuse(Code::ValueRefused, value_text::wrong(name, &shown)).allowed(allowed)
    };
    let said = match (value, name) {
        (Value::Null, "description" | "search_title") => String::new(),
        (Value::String(text), _) => text.trim().to_owned(),
        _ => return Err(refused(value_text::TEXT)),
    };
    if has_unseen(&said) {
        return Err(refused(value_text::ONE_LINE));
    }
    match name {
        "title" if said.is_empty() || said.len() > MAX_TITLE => Err(refused(whole::TITLE)),
        "description" if said.chars().count() > MAX_DESCRIPTION => Err(refused(whole::DESCRIPTION)),
        "search_title" if said.len() > MAX_TITLE => Err(refused(whole::TITLE)),
        "slug" => Ok(said.trim_matches('/').to_owned()),
        _ => Ok(said),
    }
}

/// Whether a page can have this address.
pub(crate) async fn check_slug(
    conn: &mut SqliteConnection,
    site: &str,
    slug: &str,
    but: Option<&Target>,
) -> Result<(), Problem> {
    if check_page_path(slug).is_err() {
        let what = value_text::wrong("slug", &quoted(slug));
        return Err(refuse(Code::ValueRefused, what)
            .allowed(whole::SLUG)
            .next(whole::FREE_SLUG)
            .into());
    }
    if let Some(found) = addresses::in_the_way(conn, site, slug, but).await? {
        return Err(refuse(Code::ValueRefused, found.message())
            .next(whole::FREE_SLUG)
            .into());
    }
    Ok(())
}

/// What an edit made of a block: its line before and now, and its styles where
/// those are others.
pub(crate) fn looks(was: &Node, now: &Node, names: &Names) -> String {
    let (before, after) = (line_of(was, names), line_of(now, names));
    with_styles(&before, &after, was, now)
}

fn with_styles(before: &str, after: &str, was: &Node, now: &Node) -> String {
    let keys: BTreeSet<&String> = was.style.keys().chain(now.style.keys()).collect();
    let shown = |node: &Node, key: &str| match node.style.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(value) => value.to_string(),
        None => say::EMPTY.to_owned(),
    };
    let mut styles = Vec::new();
    let line = match before == after {
        true => after.to_owned(),
        false => say::whole::from_to(before, after),
    };
    if before == after {
        styles = props(was, now);
    }
    for key in keys {
        let (was, now) = (shown(was, key), shown(now, key));
        if was != now {
            styles.push(format!("style.{key}: {}", say::whole::from_to(&was, &now)));
        }
    }
    match styles.is_empty() {
        true if before == after => say::whole::from_to(before, after),
        true => line,
        false => format!("{line}  {}", styles.join("; ")),
    }
}

/// Properties with another value that the line of a block does not show.
fn props(was: &Node, now: &Node) -> Vec<String> {
    let keys: BTreeSet<&String> = was.props.keys().chain(now.props.keys()).collect();
    let shown = |node: &Node, key: &str| match node.props.get(key) {
        Some(value) => value.to_string(),
        None => say::EMPTY.to_owned(),
    };
    let all = keys
        .into_iter()
        .map(|key| (key, shown(was, key), shown(now, key)));
    let other = all.filter(|(_, was, now)| was != now);
    other
        .map(|(key, was, now)| format!("{key}: {}", say::whole::from_to(&was, &now)))
        .collect()
}

/// A field on one line, whole.
pub(crate) fn shown(node: &Node, fields: &[Field], key: &str, names: &Names) -> String {
    let value = node.props.get(key).unwrap_or(&Value::Null);
    let field = fields.iter().find(|field| field.key == key);
    let kind = field.map_or(FieldType::Text, |field| field.field_type);
    if value.is_null() {
        return say::EMPTY.to_owned();
    }
    match value::field_text(kind, value, names) {
        Some(text) => quoted(&text),
        None => field_value(kind, value, names),
    }
}

/// A block on one line, with all of its words.
pub(crate) fn line_of(node: &Node, names: &Names) -> String {
    let (line, body) = describe(node, names);
    match body.is_empty() {
        true => line,
        false => format!("{line} | {}", body.join("\\n")),
    }
}

fn ids(node: Option<&Node>, out: &mut BTreeSet<String>) {
    let Some(node) = node else { return };
    out.insert(node.id.clone());
    node.children.iter().for_each(|child| ids(Some(child), out));
}

fn fill(node: &mut Node, ops: &[Op]) -> Result<(), Refusal> {
    let done = apply_mut(node, ops).map(drop);
    done.map_err(|error| super::change::steps_refused(error.reason()))
}

/// Every block with words of its own, with them.
fn texts_in(node: Option<&Node>, names: &Names, out: &mut Vec<(String, String)>) {
    let Some(node) = node else { return };
    let own = blocks::block(&node.kind).is_some_and(|block| block.text.is_some());
    if own && node.binding.as_ref().is_none_or(|b| b.field.is_none()) {
        let said = words(node, names);
        if !said.is_empty() {
            out.push((node.id.clone(), said));
        }
    }
    let children = node.children.iter();
    children.for_each(|child| texts_in(Some(child), names, out));
}

/// Blocks of a copy that take words, in reading order, with what the original
/// says there.
fn slots_of(copy: &Node, from: &Node, names: &Names, out: &mut Vec<(String, String)>) {
    let own = blocks::block(&copy.kind).is_some_and(|block| block.text.is_some());
    let bound = copy.binding.as_ref();
    let bound = bound.is_some_and(|b| b.field.is_some() || b.prop("label").is_some());
    let silent = copy.kind == "icon" && words(from, names).is_empty();
    if own && !bound && !silent {
        let was = say::clip(&words(from, names), 40);
        out.push((copy.id.clone(), quoted(&was)));
    }
    for (copy, from) in copy.children.iter().zip(&from.children) {
        slots_of(copy, from, names, out);
    }
}

/// Quotes and spaces that look the same to a reader, as one.
fn folded(c: char) -> char {
    match c {
        '\u{2018}' | '\u{2019}' | '\u{201a}' => '\'',
        '\u{201c}' | '\u{201d}' | '\u{201e}' => '"',
        '\u{a0}' | '\u{202f}' | '\u{85}' | '\u{2028}' | '\u{2029}' => ' ',
        '\u{2010}' | '\u{2011}' => '-',
        c => c,
    }
}

/// Where `find` is in `text`, exactly, or else with other quotes and spaces.
fn occurrences(text: &str, find: &str) -> Spans {
    let exact: Vec<_> = text
        .match_indices(find)
        .map(|(at, found)| (at, at + found.len()))
        .collect();
    if !exact.is_empty() {
        return exact;
    }
    let want: Vec<char> = find.chars().map(folded).collect();
    let have: Vec<(usize, char)> = text.char_indices().collect();
    if want.is_empty() || have.len() < want.len() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut at = 0;
    while at + want.len() <= have.len() {
        let same = |n: usize| folded(have[at + n].1) == want[n];
        if (0..want.len()).all(same) {
            let end = have
                .get(at + want.len())
                .map_or(text.len(), |(end, _)| *end);
            out.push((have[at].0, end));
            at += want.len();
        } else {
            at += 1;
        }
    }
    out
}

/// The places that are words of the text, and not inside of a line such as
/// `{{keep k3f9: table 3x4}}`, which only stands for something.
fn written(text: &str, mut spans: Spans) -> Spans {
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let sign = line.trim().trim_start_matches(['>', ' ']);
        if sign.starts_with("{{keep ") && sign.ends_with("}}") {
            let from = start + line.find("{{keep ").unwrap_or_default();
            let to = start + line.trim_end().len();
            let cuts = |&(a, b): &(usize, usize)| a < to && b > from && !(a <= from && b >= to);
            spans.retain(|span| !cuts(span));
        }
        start += line.len();
    }
    spans
}

/// The line that has most words in common with `find`.
fn closest_text(places: &[(String, String)], find: &str) -> Option<String> {
    let words = |text: &str| -> BTreeSet<String> {
        let words = text.split(|c: char| !c.is_alphanumeric());
        words
            .filter(|word| !word.is_empty())
            .map(str::to_lowercase)
            .collect()
    };
    let want = words(find);
    let lines = places.iter().flat_map(|(_, text)| text.lines());
    let lines = lines.filter(|line| !line.contains("{{keep "));
    let scored = lines.map(|line| {
        let have = words(line);
        let both = have.intersection(&want).count();
        (both * 100 / have.union(&want).count().max(1), both, line)
    });
    let best = scored.max_by_key(|(score, both, _)| (*score, *both));
    best.filter(|(_, both, _)| *both * 2 >= want.len().max(1))
        .map(|(_, _, line)| line.to_owned())
}

/// Where `node` goes: the box and the place in it.
fn place_in(
    page: &Node,
    node: &Node,
    at: Option<&str>,
    place: &str,
) -> Result<(String, u32), Problem> {
    let index = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    let whole = matches!(node.kind.as_str(), "section" | "part");
    let sections = page.kind == "page";
    let Some(at) = at else {
        // Beside sections a single block would stand at the edge of the window.
        let last = page.children.iter().rev().find(|c| c.kind == "section");
        return Ok(match last {
            Some(section) if sections && !whole => {
                let column = match &section.children[..] {
                    [only] if only.kind == "container" => only,
                    _ => section,
                };
                (column.id.clone(), index(column.children.len()))
            }
            _ => (page.id.clone(), index(page.children.len())),
        });
    };
    if place == "inside" {
        let box_ = find(page, at).ok_or(DbError::NotFound)?;
        if !blocks::block(&box_.kind).is_some_and(|block| block.holds) {
            let what = text::cannot_hold(&box_.kind);
            return Err(refuse(Code::ValueRefused, what)
                .allowed(text::PLACES)
                .into());
        }
        if !whole {
            return Ok((box_.id.clone(), index(box_.children.len())));
        }
    }
    let mut parent = page;
    loop {
        let found = parent.children.iter().enumerate();
        let mut found = found.filter(|(_, child)| find(child, at).is_some());
        let (n, child) = found.next().ok_or(DbError::NotFound)?;
        // A section is a part of the page, and not of the one it was put next
        // to a block of.
        if child.id == at || (whole && sections) {
            let after = usize::from(place != "before");
            return Ok((parent.id.clone(), index(n + after)));
        }
        parent = child;
    }
}

impl Work {
    pub(crate) fn is_own(&self) -> bool {
        self.desk.is_own()
    }

    /// The edit that a step belongs to which touches this block, or this field.
    pub(crate) fn edit_of(&self, block: &str) -> Option<usize> {
        let mut steps = self.ops.iter().zip(&self.of).rev();
        let found = steps.find(|(op, _)| match op {
            Op::Insert { node, .. } => find(node, block).is_some(),
            Op::Set { id, prop, .. } | Op::Unset { id, prop } => id == block || prop == block,
            Op::Remove { id }
            | Op::Move { id, .. }
            | Op::SetStyle { id, .. }
            | Op::UnsetStyle { id, .. }
            | Op::SetContent { id, .. }
            | Op::SetBinding { id, .. } => id == block,
        });
        found.map(|(_, number)| *number)
    }

    fn block(&self, part: &str) -> Result<String, Refusal> {
        let gone = |id: &String| id.to_lowercase().ends_with(&part.to_lowercase());
        if part.len() >= super::names::SHORT && self.removed.iter().any(gone) {
            return Err(refuse(Code::RefNotFound, text::removed(part)));
        }
        block_id(&self.address, &self.refs, part)
    }

    /// The step that takes a `{{keep …}}` line out of the formatted text it is
    /// in, and the line.
    fn kept(&self, part: &str) -> Option<(Op, String)> {
        fn seek<'n>(node: &'n Node, part: &str) -> Option<(&'n Node, String, String)> {
            let own = blocks::block(&node.kind).and_then(|block| block.text.as_deref());
            let html = own
                .filter(|_| is_rich(node))
                .and_then(|name| node.props.get(name));
            let found = html.and_then(Value::as_str);
            let found = found.and_then(|html| gesso_render::without_kept(html, part));
            match found {
                Some((html, was)) => Some((node, html, was)),
                None => node.children.iter().find_map(|child| seek(child, part)),
            }
        }
        if self.refs.find(part) != Found::None {
            return None;
        }
        let part = part.to_lowercase();
        let set = |id: &str, prop: &str, html: String| Op::Set {
            id: id.to_owned(),
            prop: prop.to_owned(),
            value: html.into(),
        };
        let mut rich = (self.fields.iter()).filter(|one| one.field_type == FieldType::RichText);
        if !self.fields.is_empty() {
            return rich.find_map(|field| {
                let html = self.node.props.get(&field.key)?.as_str()?;
                let (html, was) = gesso_render::without_kept(html, &part)?;
                Some((set(&self.node.id, &field.key, html), was))
            });
        }
        let (node, html, was) = seek(&self.node, &part)?;
        let name = blocks::block(&node.kind)?.text.as_deref()?;
        Some((set(&node.id, name, html), was))
    }

    /// The key of a field, which an app may call title, slug or description.
    fn key(&self, name: &str) -> Result<String, Refusal> {
        if self.fields.iter().any(|field| field.key == name) {
            return Ok(name.to_owned());
        }
        Ok(match (name, &self.title_field) {
            ("title", Some(field)) => field.clone(),
            ("slug", _) => "$slug".into(),
            ("description", _) => "$seo.description".into(),
            ("search_title", _) => "$seo.title".into(),
            _ => {
                let keys: Vec<&str> = self.fields.iter().map(|f| f.key.as_str()).collect();
                let kind = self.address.split('/').next().unwrap_or_default();
                return Err(refuse(Code::UnknownField, whole::no_field(kind, name))
                    .allowed(whole::fields(&keys)));
            }
        })
    }

    /// A field on one line.
    fn shown(&self, key: &str, names: &Names) -> String {
        shown(&self.node, &self.fields, key, names)
    }

    fn line(&self, id: &str, names: &Names) -> String {
        find(&self.node, id).map_or_else(String::new, |node| line_of(node, names))
    }

    fn put(&mut self, number: usize, ops: Vec<Op>) -> Result<(), Refusal> {
        fill(&mut self.node, &ops)?;
        self.of.extend(ops.iter().map(|_| number));
        self.ops.extend(ops);
        Ok(())
    }

    fn tell_block(&mut self, id: &str, was: String) {
        let known = self.told.iter().any(|told| match told {
            Told::Block { id: other, .. } | Told::New { id: other } => other == id,
            _ => false,
        });
        if !known {
            let id = id.to_owned();
            self.told.push(Told::Block { id, was });
        }
    }

    fn tell_value(&mut self, name: &str, was: String) {
        let known = |told: &Told| matches!(told, Told::Value { name: other, .. } if other == name);
        if !self.told.iter().any(known) {
            let name = name.to_owned();
            self.told.push(Told::Value { name, was });
        }
    }

    fn beside_of(
        &self,
        id: &str,
        edit: &Map<String, Value>,
        default: &str,
    ) -> Result<(String, u32), Problem> {
        match place_of(edit, default)? {
            "inside" => Err(refuse(Code::ValueRefused, text::PLACES_BESIDE).into()),
            place => {
                let node = find(&self.node, id).ok_or(DbError::NotFound)?;
                place_in(&self.node, node, Some(id), place)
            }
        }
    }

    fn place_for(
        &self,
        node: &Node,
        at: Option<&str>,
        place: &str,
    ) -> Result<(String, u32), Problem> {
        place_in(&self.node, node, at, place)
    }

    /// Whether somebody changed what the edits are about since `revision`.
    pub(crate) async fn check_since(
        &self,
        conn: &mut SqliteConnection,
        revision: i64,
    ) -> Result<(), Problem> {
        self.check_ops_since(conn, revision, &self.ops).await
    }

    /// A step that is about the words of a block, or about a field.
    fn touching(&self, id: &str) -> Op {
        let (id, prop) = match self.fields.is_empty() {
            true => {
                let kind = find(&self.node, id).map(|node| node.kind.as_str());
                let block = kind.and_then(blocks::block);
                (
                    id,
                    block
                        .and_then(|block| block.text.as_deref())
                        .unwrap_or("text"),
                )
            }
            false => (self.node.id.as_str(), id),
        };
        Op::Set {
            id: id.to_owned(),
            prop: prop.to_owned(),
            value: Value::Null,
        }
    }

    async fn check_ops_since(
        &self,
        conn: &mut SqliteConnection,
        revision: i64,
        ops: &Vec<Op>,
    ) -> Result<(), Problem> {
        // Only the app itself writes a draft of its own.
        if self.is_own() || revision == self.desk.revision {
            return Ok(());
        }
        let clash = revisions::changed_since_in(conn, &self.desk.doc, revision, ops).await?;
        match clash {
            Some(clash) => Err(since(&self.address, clash.by.as_deref()).into()),
            None => Ok(()),
        }
    }

    /// What was done, one line for each block or value. `doc` is what is stored
    /// now.
    pub(crate) fn told(&self, doc: &Doc, names: &Names) -> Vec<String> {
        let node = doc.node();
        let refs = Refs::of(&node);
        let before = self.desk.draft.node();
        let mut out = Vec::new();
        for told in &self.told {
            match told {
                Told::Block { id, was } => {
                    let Some(now) = find(&node, id) else { continue };
                    let short = refs.short(id);
                    let line = line_of(now, names);
                    let line = match find(&before, id) {
                        Some(before) => with_styles(was, &line, before, now),
                        None => say::whole::from_to(was, &line),
                    };
                    out.push(format!("[{short}] {line}"));
                }
                Told::Value { name, was } => {
                    let now = match self.beside.get(name.as_str()) {
                        Some((_, now, _)) => quoted(now),
                        None => match self.key(name) {
                            Ok(key) => self.shown(&key, names),
                            Err(_) => continue,
                        },
                    };
                    out.push(format!("[{name}] {}", say::whole::from_to(was, &now)));
                }
                Told::New { id } => {
                    if let Some(new) = find(&node, id) {
                        out.push(say::whole::ADDED.to_owned());
                        out.extend(Outline::of_block(new, &refs, names, View::Outline));
                    }
                }
                Told::Gone { was } => out.push(say::whole::gone(was)),
                Told::Moved { id } => {
                    let line = self.line(id, names);
                    out.push(say::whole::moved(refs.short(id), &line));
                }
                Told::Trash => out.push(say::whole::TO_TRASH.to_owned()),
            }
        }
        out
    }

    /// Whether there are more blocks than before, or a shared part shows more.
    pub(crate) fn grows(&self) -> bool {
        !self.built.is_empty()
            || self.ops.iter().any(|op| match op {
                Op::Insert { .. } => true,
                Op::Set { prop, .. } => matches!(prop.as_str(), "part" | "own" | "variant"),
                _ => false,
            })
    }

    /// Whether it says anything that was not there before.
    pub(crate) fn changes(&self) -> bool {
        !self.beside.is_empty() || self.trash.is_some() || self.node != self.desk.doc.node()
    }

    /// Where a table is that these edits would pull apart.
    pub(crate) fn uneven(&self) -> Option<String> {
        let before = self.desk.doc.node();
        let table = guard::uneven(&before, &self.node)?;
        Some(format!("{}#{}", self.address, self.refs.short(&table.id)))
    }

    pub(crate) fn has_edits(&self) -> bool {
        !self.ops.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_found_with_other_quotes_and_spaces() {
        let text = "It’s “new” — and it’s here";
        assert_eq!(occurrences(text, "\"new\"").len(), 1);
        assert_eq!(occurrences(text, "It's").len(), 1);
        assert_eq!(occurrences(text, "it’s").len(), 1);
        assert!(occurrences(text, "old").is_empty());
        let (from, to) = occurrences(text, "\"new\"")[0];
        assert_eq!(&text[from..to], "“new”");
    }

    #[test]
    fn the_closest_text_is_offered() {
        let places = [
            (
                "a".to_owned(),
                "Pay for the team, not for every feature.".to_owned(),
            ),
            ("b".to_owned(), "Something else".to_owned()),
        ];
        let close = closest_text(&places, "Pay for a team and not for every feature");
        assert_eq!(
            close.as_deref(),
            Some("Pay for the team, not for every feature.")
        );
        assert_eq!(closest_text(&places, "Nothing like it at all here"), None);
    }
}
