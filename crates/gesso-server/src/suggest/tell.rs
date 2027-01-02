//! What a change does, page by page, as long as it is there: for the app that
//! asks how it stands, and for whoever decides about it.

use super::address;
use super::change::{link, own, Who};
use super::edit::{line_of, looks, named, shown};
use super::names::Names;
use super::outline::{quoted, Outline, View};
use super::read::{fields_of, learn};
use super::refs::Refs;
use super::refusal::Problem;
use super::say::{self, files, tell as say_tell, whole};
use super::site;
use super::unsaid::{self, Unsaid};
use crate::http::AppState;
use crate::notify::readable;
use crate::publish::whole::Trade;
use gesso_core::changes::{find, ChangeStatus, Node, Op};
use gesso_core::content::{Field, Target};
use gesso_core::suggest::Difference;
use gesso_db::change_sets::{self, field_of, part, ChangeSet, Part, State};
use gesso_db::changes::{self, Change};
use gesso_db::standing::{self, Pending};
use gesso_db::targets::{info_in, Doc};
use gesso_db::{sites, DbError};
use serde_json::Value;
use sqlx::SqliteConnection;
use std::collections::BTreeSet;

/// Changes in a list.
const MAX_LIST: i64 = 30;

/// One page, entry or file of a change.
#[derive(Debug)]
pub(crate) struct Told {
    /// The page or entry, `None` for a file.
    pub target: Option<Target>,
    /// Its id: what [`super::decide::Which::Only`] takes.
    pub subject: String,
    pub address: String,
    pub title: String,
    pub status: ChangeStatus,
    /// The change made this draft.
    pub draft: bool,
    /// The page or entry is in the trash.
    pub trashed: bool,
    /// It could be stored. Others may have written so much since that both
    /// are more than a page can hold.
    pub fits: bool,
    /// Edited by a person since: of a draft, or of the same place that an edit
    /// is about.
    pub since: Option<String>,
    /// What was there and what is suggested, or was.
    pub lines: Vec<String>,
    /// Somebody took it back, and visitors still read it.
    pub still: bool,
    /// What somebody should repair before this goes online.
    pub problems: Vec<String>,
}

/// The answer to `read_change`, and what is worth knowing for a program.
pub(crate) struct Read {
    pub text: String,
    /// The one change that was asked for.
    pub set: Option<ChangeSet>,
    pub edits: usize,
    pub problems: usize,
}

/// What the steps in `ops` do, one line for each block or field.
pub(crate) fn lines(
    (before, after): (&Node, &Node),
    ops: &[Op],
    fields: &[Field],
    names: &Names,
) -> Vec<String> {
    let refs = Refs::of(after);
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    fn under(node: &Node, seen: &mut BTreeSet<String>) {
        seen.insert(node.id.clone());
        node.children.iter().for_each(|child| under(child, seen));
    }
    for op in ops {
        match op {
            Op::Insert { node, .. } => {
                if let Some(new) = find(after, &node.id) {
                    under(new, &mut seen);
                    out.push(whole::ADDED.to_owned());
                    out.extend(Outline::of_block(new, &refs, names, View::Outline));
                }
            }
            Op::Remove { id } => {
                if let Some(was) = find(before, id) {
                    out.push(whole::gone(&line_of(was, names)));
                }
            }
            Op::Move { id, .. } => {
                if let Some(now) = find(after, id) {
                    out.push(whole::moved(refs.short(id), &line_of(now, names)));
                }
            }
            Op::Set { id, prop, .. } | Op::Unset { id, prop } if *id == before.id => {
                if seen.insert(prop.clone()) {
                    let (was, now) = (
                        shown(before, fields, prop, names),
                        shown(after, fields, prop, names),
                    );
                    out.push(format!("[{}] {}", named(prop), whole::from_to(&was, &now)));
                }
            }
            Op::Set { id, .. }
            | Op::Unset { id, .. }
            | Op::SetStyle { id, .. }
            | Op::UnsetStyle { id, .. }
            | Op::SetContent { id, .. }
            | Op::SetBinding { id, .. } => {
                if !seen.insert(id.clone()) {
                    continue;
                }
                if let (Some(was), Some(now)) = (find(before, id), find(after, id)) {
                    out.push(format!("[{}] {}", refs.short(id), looks(was, now, names)));
                }
            }
        }
    }
    out
}

/// A place that somebody changed since, with what they wrote.
fn clash_line(difference: &Difference, refs: &Refs) -> String {
    let said = |value: &Option<Value>| match value {
        Some(Value::String(text)) => quoted(text),
        Some(value) => value.to_string(),
        None => say::EMPTY.to_owned(),
    };
    let place = match find_name(difference) {
        Some(field) => field,
        None => refs.short(&difference.node).to_owned(),
    };
    if difference.gone {
        return format!("[{place}] {}", say_tell::GONE);
    }
    let change = whole::from_to(&said(&difference.old), &said(&difference.suggested));
    format!(
        "[{place}] {change} {}",
        say_tell::now(&say::clip(&said(&difference.current), 200))
    )
}

/// Of an entry the name of the field, and `None` for a block of a page.
fn find_name(difference: &Difference) -> Option<String> {
    let key = difference.field.strip_prefix("props.");
    let key = key.unwrap_or(&difference.field);
    key.starts_with('$').then(|| named(key).to_owned())
}

/// Links that lead nowhere, and pictures without a description, in what a
/// change brings.
async fn problems_in(
    conn: &mut SqliteConnection,
    names: &Names,
    ops: &[Op],
    told: &mut Told,
) -> Result<(), DbError> {
    fn bare(node: &Node, count: &mut usize) {
        let has = |name: &str| node.props.get(name).is_some_and(|value| value != "");
        let decoration = node.props.get("decorative") == Some(&Value::Bool(true));
        let bound = node.binding.as_ref();
        let bound = bound.is_some_and(|shown| shown.field.is_some() || shown.prop("alt").is_some());
        if node.kind == "image" && has("src") && !has("alt") && !decoration && !bound {
            *count += 1;
        }
        node.children.iter().for_each(|child| bare(child, count));
    }
    match super::value::dead_links(conn, names, ops).await {
        Ok(dead) => told.problems.extend(dead),
        Err(Problem::Broken(error)) => return Err(error),
        Err(Problem::Refused(_)) => {}
    }
    let mut count = 0;
    for op in ops {
        if let Op::Insert { node, .. } = op {
            bare(node, &mut count);
        }
    }
    if count > 0 {
        told.problems.push(say_tell::no_alt(count));
    }
    Ok(())
}

/// `draft` with an edit, and why it is too much: the sentence for a person, and
/// whether it could be stored all the same and only not go online. Suggestions
/// that fit by themselves may not fit together.
pub(super) async fn with(
    conn: &mut SqliteConnection,
    draft: &Doc,
    patch: &[Op],
) -> Result<(Doc, Option<(String, bool)>), DbError> {
    let said = |error: DbError| match error {
        DbError::Validation(why) => match crate::http::wire::too_much(&why) {
            Some(why) => Ok(why.to_owned()),
            None => Err(DbError::Validation(why)),
        },
        DbError::Refused { message, .. } => Ok(message),
        error => Err(error),
    };
    let mut after = draft.clone();
    if let Err(error) = after.apply(patch) {
        return Ok((draft.clone(), Some((said(error)?, false))));
    }
    if let Err(error) = after.could_replace_in(conn, draft).await {
        return Ok((after, Some((said(error)?, false))));
    }
    if let Doc::Page(page) = &after {
        if let Err(error) = gesso_db::parts::check_size(conn, page).await {
            return Ok((after, Some((said(error)?, true))));
        }
    }
    Ok((after, None))
}

async fn edit_in(
    conn: &mut SqliteConnection,
    names: &mut Names,
    edit: &Change,
    trade: Trade,
    told: &mut Told,
) -> Result<(), DbError> {
    let Some(draft) = Doc::get_in_site(conn, &edit.site_id, &edit.target).await? else {
        return Ok(());
    };
    let (patch, _, clash) = changes::look_on_in(conn, edit, &draft).await?;
    match gesso_db::bindings::check_names_in(conn, &draft, &patch).await {
        Err(DbError::Refused { message, .. }) => told.problems.push(message),
        other => other?,
    }
    let (after_doc, no) = with(conn, &draft, &patch).await?;
    if let Some((why, stored)) = no {
        told.fits &= stored;
        told.problems.push(why);
    }
    let (before, after) = (draft.node(), after_doc.node());
    learn(conn, names, &draft, &before).await?;
    learn(conn, names, &draft, &after).await?;
    let fields = fields_of(names, &draft);
    told.lines
        .extend(lines((&before, &after), &patch, fields, names));
    problems_in(conn, names, &patch, told).await?;
    let left = Unsaid::of(&after_doc, Some(&draft), trade);
    told.problems.splice(..0, left.told());
    if let Some(clash) = clash {
        let refs = Refs::of(&before);
        let all = clash.differences.iter();
        told.lines.extend(all.map(|one| clash_line(one, &refs)));
        told.since = Some(clash.by.unwrap_or_else(|| whole::SOMEBODY.to_owned()));
    }
    Ok(())
}

async fn part_in(
    conn: &mut SqliteConnection,
    names: &mut Names,
    part: &Part,
    trade: Trade,
    told: &mut Told,
) -> Result<(), DbError> {
    let text = |value: &Value| value.as_str().map_or_else(|| value.to_string(), quoted);
    let line = whole::from_to(&text(&part.before), &text(&part.after));
    match part.kind.as_str() {
        part::DRAFT => {
            told.draft = true;
            if change_sets::touched_in(conn, part).await? {
                let who = match part.target() {
                    Some(target) => gesso_db::revisions::head_in(conn, &target).await?.name,
                    None => None,
                };
                told.since = Some(who.unwrap_or_else(|| whole::SOMEBODY.to_owned()));
            }
            told.lines.insert(0, say_tell::NEW_DRAFT.to_owned());
            let doc = match part.target() {
                Some(target) => Doc::get_in(conn, &target).await?,
                None => None,
            };
            if let Some(doc) = doc {
                let all = Op::Insert {
                    parent: String::new(),
                    index: 0,
                    node: doc.node(),
                };
                problems_in(conn, names, &[all], told).await?;
                let left = Unsaid::of(&doc, None, trade);
                told.problems.splice(..0, left.told());
            }
        }
        part::TRASH => {
            told.lines.push(whole::TO_TRASH.to_owned());
            if let Some(address) = match part.target() {
                Some(target) => super::read::called(conn, &target).await?,
                None => None,
            } {
                let leading = super::find::leading_to(conn, names, &address.0).await?;
                told.problems.extend(whole::leading(&leading));
            }
        }
        part::ALT => {
            let file = names.file(&part.subject);
            let now = file.map(|file| Value::from(file.alt.as_str()));
            told.lines.push(format!("[alt] {line}"));
            if now.is_some_and(|now| now != part.before && now != part.after) {
                told.since = Some(whole::SOMEBODY.to_owned());
            }
        }
        part::FILE => {
            let waits = names
                .file(&part.subject)
                .is_some_and(|file| file.waits.is_some());
            told.lines.push(match part.after["url"].as_str() {
                Some(url) if waits => files::waits(url),
                None if waits => files::expected().to_owned(),
                _ => files::ARRIVED.to_owned(),
            });
        }
        part::FIELD => {
            told.lines.push(format!("[{}] {line}", part.name));
            let open = unsaid::open_places(part.after.as_str().unwrap_or_default());
            let open = open.into_iter().map(|open| (part.name.clone(), open));
            let left = Unsaid {
                open: open.collect(),
                ..Unsaid::default()
            };
            told.problems.extend(left.told());
            let doc = match part.target() {
                Some(target) => Doc::get_in(conn, &target).await?,
                None => None,
            };
            let now = doc.map(|doc| field_of(&doc, &part.name));
            if now.is_some_and(|now| now != part.before && now != part.after) {
                let by = told.since.take();
                told.since = Some(by.unwrap_or_else(|| whole::SOMEBODY.to_owned()));
            }
        }
        part::MENU | part::DESIGN | part::REDIRECT => {
            let (line, since, problems) = site::tell_in(conn, names, part).await?;
            told.lines.push(line);
            told.problems.extend(problems);
            if since {
                told.since = Some(whole::SOMEBODY.to_owned());
            }
        }
        // Whatever a tool brings: what it was and what it should be.
        kind => {
            let name = match part.name.as_str() {
                "" => kind.to_owned(),
                name => format!("{kind} {name}"),
            };
            told.lines.push(format!("[{name}] {line}"));
        }
    }
    Ok(())
}

/// What visitors see of this page or entry, when that is not its draft.
async fn older_live_in(
    conn: &mut SqliteConnection,
    target: &Target,
) -> Result<Option<Doc>, DbError> {
    if standing::settled_in(conn, target).await? {
        return Ok(None);
    }
    match Doc::get_in(conn, target).await? {
        Some(doc) => doc.live_in(conn).await,
        None => Ok(None),
    }
}

/// Take these steps one by one, as far as they go: others may have changed what
/// they are about since. A block goes to the end where its place is gone.
pub(super) fn anyway(doc: &mut Doc, ops: &[Op]) {
    if doc.apply_inverse(ops).is_ok() {
        return;
    }
    for op in ops {
        if doc.apply_inverse(std::slice::from_ref(op)).is_ok() {
            continue;
        }
        let mut op = op.clone();
        if let Op::Insert { parent, index, .. } | Op::Move { parent, index, .. } = &mut op {
            let node = doc.node();
            let there = find(&node, parent).map_or(0, |parent| parent.children.len());
            *index = (*index).min(u32::try_from(there).unwrap_or(u32::MAX));
            // A block that moves within its box leaves its place first.
            let last = index.saturating_sub(1);
            if doc.apply_inverse(std::slice::from_ref(&op)).is_ok() {
                continue;
            }
            if let Op::Move { index, .. } = &mut op {
                *index = last;
            }
            let _ = doc.apply_inverse(&[op]);
        }
    }
}

/// An edit that somebody has decided about: what it changed, whatever became of
/// the page since.
async fn decided_edit_in(
    conn: &mut SqliteConnection,
    names: &mut Names,
    edit: &Change,
    told: &mut Told,
) -> Result<(), DbError> {
    let Some(draft) = Doc::get_in(conn, &edit.target).await? else {
        return Ok(());
    };
    // Step by step: what others took away since does not matter.
    let mut before = draft.clone();
    anyway(&mut before, &edit.inverse);
    let mut after = before.clone();
    anyway(&mut after, &edit.patch);
    let (before, after) = (before.node(), after.node());
    learn(conn, names, &draft, &before).await?;
    learn(conn, names, &draft, &after).await?;
    let fields = fields_of(names, &draft);
    told.lines
        .extend(lines((&before, &after), &edit.patch, fields, names));
    if edit.status == ChangeStatus::Undone && edit.kept_seq.is_some() {
        if let Some(live) = older_live_in(conn, &edit.target).await? {
            let live = live.node();
            told.still |= edit.patch.iter().zip(&edit.inverse).any(|(op, back)| {
                let shows = |id: &str, prop: &str, value: &Value| {
                    find(&live, id).and_then(|node| node.props.get(prop)) == Some(value)
                };
                match (op, back) {
                    (Op::Insert { node, .. }, _) => find(&live, &node.id).is_some(),
                    (Op::Remove { id }, _) => find(&live, id).is_none(),
                    (Op::Set { id, prop, value }, back) => op != back && shows(id, prop, value),
                    _ => false,
                }
            });
        }
    }
    Ok(())
}

async fn decided_part_in(
    conn: &mut SqliteConnection,
    part: &Part,
    told: &mut Told,
) -> Result<(), DbError> {
    let text = |value: &Value| value.as_str().map_or_else(|| value.to_string(), quoted);
    let line = || whole::from_to(&text(&part.before), &text(&part.after));
    told.lines.push(match part.kind.as_str() {
        part::DRAFT | part::FILE => return Ok(()),
        part::TRASH => whole::TO_TRASH.to_owned(),
        part::ALT => format!("[alt] {}", line()),
        part::MENU | part::DESIGN | part::REDIRECT => {
            site::line(&part.kind, &part.name, &part.before, &part.after)
        }
        _ => format!("[{}] {}", part.name, line()),
    });
    let undone = part.status == ChangeStatus::Undone && part.kind == part::FIELD;
    if let Some(target) = part
        .target()
        .filter(|_| undone && part.before != part.after)
    {
        let live = older_live_in(conn, &target).await?;
        told.still |= live.is_some_and(|live| field_of(&live, &part.name) == part.after);
    }
    Ok(())
}

/// Everything in a change, in the order of the first edit.
pub(crate) async fn told_in(
    conn: &mut SqliteConnection,
    names: &mut Names,
    set: &ChangeSet,
) -> Result<Vec<Told>, DbError> {
    let parts = change_sets::parts_in(conn, &set.id).await?;
    let edits = change_sets::edits_in(conn, &set.id).await?;
    told_of(conn, names, set, (&edits, &parts)).await
}

/// [`told_in`] for a caller that has read the edits and parts already.
pub(super) async fn told_of(
    conn: &mut SqliteConnection,
    names: &mut Names,
    set: &ChangeSet,
    (edits, parts): (&[Change], &[Part]),
) -> Result<Vec<Told>, DbError> {
    let mut all: Vec<Told> = Vec::new();
    let of_file = |part: &&Part| matches!(part.kind.as_str(), part::ALT | part::FILE);
    let files: Vec<&str> = (parts.iter().filter(of_file))
        .map(|part| part.subject.as_str())
        .collect();
    names.learn(conn, &files.join(" ")).await?;
    // A page may have been decided about and suggested to again.
    let mut place = |subject: &str, target: Option<Target>, status: ChangeStatus| {
        let known = |told: &Told| told.subject == subject && told.status == status;
        match all.iter().position(known) {
            Some(at) => at,
            None => {
                all.push(Told {
                    target,
                    subject: subject.to_owned(),
                    address: String::new(),
                    title: String::new(),
                    status,
                    draft: false,
                    trashed: false,
                    fits: true,
                    since: None,
                    still: false,
                    lines: Vec::new(),
                    problems: Vec::new(),
                });
                all.len() - 1
            }
        }
    };
    let of_edits: Vec<usize> = edits
        .iter()
        .map(|edit| place(&edit.target.id, Some(edit.target.clone()), edit.status))
        .collect();
    let of_parts: Vec<usize> = parts
        .iter()
        .map(|part| place(&part.subject, part.target(), part.status))
        .collect();
    let trade = unsaid::trade_in(conn, &set.site_id).await?;
    for (at, edit) in of_edits.iter().zip(edits) {
        match edit.status {
            ChangeStatus::Proposed => edit_in(conn, names, edit, trade, &mut all[*at]).await?,
            _ => decided_edit_in(conn, names, edit, &mut all[*at]).await?,
        }
    }
    for (at, part) in of_parts.iter().zip(parts) {
        match part.status {
            ChangeStatus::Proposed => part_in(conn, names, part, trade, &mut all[*at]).await?,
            _ => {
                all[*at].draft |= part.kind == part::DRAFT;
                decided_part_in(conn, part, &mut all[*at]).await?;
            }
        }
    }
    let weak = site::hard_to_read(conn, &set.site_id, parts).await?;
    for told in &mut all {
        if told.subject == set.site_id {
            told.address = say::site::SITE.to_owned();
            if told.status == ChangeStatus::Proposed {
                told.problems.extend(weak.iter().cloned());
            }
            continue;
        }
        let Some(target) = &told.target else {
            if let Some(file) = names.file(&told.subject) {
                told.address = file.address.clone();
                told.title = file.name.clone();
            }
            continue;
        };
        if let Some(info) = info_in(conn, target).await? {
            told.address = address::of_info(conn, target, &info).await?;
            told.title = info.title;
            told.trashed = info.deleted;
        }
    }
    all.retain(|told| !told.address.is_empty() || !told.lines.is_empty());
    Ok(all)
}

/// Where one part of a change is now.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    /// Nobody has decided about it.
    Waiting,
    /// In the draft.
    Kept,
    /// Nobody can keep it as long as the page is in the trash.
    Trashed,
    Online,
    /// Goes online at this moment.
    Planned(String),
    /// Kept, and somebody has to approve it.
    Approval,
    /// Taken back in the draft only.
    Still,
    Over(State),
}

async fn place_in(
    conn: &mut SqliteConnection,
    set: &ChangeSet,
    one: &Told,
) -> Result<Place, DbError> {
    match one.status {
        // Nobody can decide about it any more.
        ChangeStatus::Proposed if set.state == State::Expired => {
            return Ok(Place::Over(State::Expired))
        }
        ChangeStatus::Proposed if one.trashed => return Ok(Place::Trashed),
        ChangeStatus::Proposed => return Ok(Place::Waiting),
        ChangeStatus::Kept => {}
        _ if one.still => return Ok(Place::Still),
        _ if set.state == State::Expired => return Ok(Place::Over(State::Expired)),
        _ => return Ok(Place::Over(State::Discarded)),
    }
    let Some(target) = &one.target else {
        if one.subject != set.site_id {
            return Ok(Place::Kept);
        }
        let parts = change_sets::parts_in(conn, &set.id).await?;
        return Ok(match site::stands_in(conn, set, &parts).await? {
            Some(site::Stands::Online) => Place::Online,
            Some(site::Stands::Waiting) => Place::Approval,
            _ => Place::Kept,
        });
    };
    let standing = standing::of(conn, target).await?.unwrap_or_default();
    Ok(match (standing.pending, standing.goes_live_at) {
        (Pending::Planned, Some(at)) => Place::Planned(at),
        (Pending::None, _) if standing.public => Place::Online,
        _ => Place::Kept,
    })
}

/// The state of a change in a word. What a person kept may have gone online
/// since without the app, and what went online may be taken back.
fn stands(set: &ChangeSet, told: &[Told], places: &[Place]) -> &'static str {
    let kept = |one: &Told| one.status == ChangeStatus::Kept;
    let over = matches!(
        set.state,
        State::Kept | State::PartlyKept | State::Published
    );
    if places.contains(&Place::Still) || (over && !told.iter().any(kept)) {
        return say_tell::TAKEN_BACK;
    }
    let online = |place: &Place| *place == Place::Online;
    let mut mine = told
        .iter()
        .zip(places)
        .filter(|(one, _)| kept(one) && (one.target.is_some() || one.subject == set.site_id));
    let any = mine.clone().next().is_some();
    match set.state {
        State::Kept if any && mine.all(|(_, place)| online(place)) => {
            whole::state(State::Published)
        }
        state => whole::state(state),
    }
}

/// The answer to `read_change`: one change of this app, or the open ones.
pub(crate) async fn read(
    conn: &mut SqliteConnection,
    state: &AppState,
    site: &str,
    who: Who<'_>,
    id: Option<&str>,
) -> Result<Read, Problem> {
    let zone = sites::get_in(conn, site).await?;
    let zone = zone.ok_or(DbError::NotFound)?.time_zone();
    let until = |set: &ChangeSet| {
        let until = gesso_db::schedules::moment(set.expires_at);
        match set.state {
            State::Open => format!(", {}", say_tell::until(&readable(&until, &zone))),
            _ => String::new(),
        }
    };
    let Some(id) = id.map(str::trim).filter(|id| !id.is_empty()) else {
        let mut open =
            change_sets::list_in(conn, site, who.connection, true, None, MAX_LIST).await?;
        let mine = |set: &ChangeSet| set.user_id.as_deref() == Some(who.id());
        open.retain(|set| {
            who.connection.is_some() || (set.connection_id.is_none() && !set.by_person && mine(set))
        });
        let lines = open.iter().map(|set| {
            let state = whole::state(set.state);
            format!("{}  {}  {state}{}", set.id, quoted(&set.note), until(set))
        });
        let lines: Vec<String> = lines.collect();
        return Ok(Read {
            text: match lines.is_empty() {
                true => say_tell::NONE_OPEN.to_owned(),
                false => lines.join("\n"),
            },
            set: None,
            edits: 0,
            problems: 0,
        });
    };
    let set = own(conn, site, who, id).await?;
    let mut names = Names::load(conn, site).await?;
    let told = told_in(conn, &mut names, &set).await?;
    let mut places = Vec::with_capacity(told.len());
    for one in &told {
        places.push(place_in(conn, &set, one).await?);
    }
    let mut out = format!(
        "change {}  {}  {}{}",
        set.id,
        quoted(&set.note),
        stands(&set, &told, &places),
        until(&set)
    );
    if set.state == State::Open {
        out.push_str(&format!("\n{}", say_tell::review(&link(state, &set.id))));
    }
    for reply in change_sets::replies_in(conn, &set.id).await? {
        let name = reply.name.as_deref().unwrap_or(whole::SOMEBODY);
        out.push_str(&format!(
            "\n{}",
            say_tell::reply(name, &quoted(&reply.body))
        ));
    }
    let mut problems = 0;
    for (one, place) in told.iter().zip(places) {
        let state = match place {
            Place::Waiting => say_tell::WAITING.to_owned(),
            Place::Kept => say_tell::KEPT.to_owned(),
            Place::Trashed => say_tell::TRASHED.to_owned(),
            Place::Online => say_tell::ONLINE.to_owned(),
            Place::Planned(at) => say_tell::planned(&readable(&at, &zone)),
            Place::Approval => say_tell::APPROVAL.to_owned(),
            Place::Still => say_tell::STILL.to_owned(),
            Place::Over(state) => whole::state(state).to_owned(),
        };
        // The whole site has no title.
        let title = match one.title.as_str() {
            "" if one.target.is_none() => String::new(),
            title => format!("  {}", quoted(title)),
        };
        out.push_str(&format!("\n\n{}{title}  {state}", one.address));
        if let Some(name) = &one.since {
            out.push_str(&format!(". {}", say_tell::since(name)));
            problems += 1;
        }
        for line in &one.lines {
            out.push('\n');
            out.push_str(line);
        }
        for problem in &one.problems {
            out.push_str(&format!("\n{}", say_tell::fix(problem)));
        }
        problems += one.problems.len();
    }
    let edits = change_sets::edits_in(conn, &set.id).await?;
    let edits = edits.iter().map(|edit| edit.patch.len()).sum::<usize>();
    let parts = change_sets::parts_in(conn, &set.id).await?.len();
    Ok(Read {
        text: out,
        edits: edits + parts,
        set: Some(set),
        problems,
    })
}
