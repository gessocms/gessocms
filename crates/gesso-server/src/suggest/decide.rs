//! What happens to a change: a person keeps or discards it, page by page; the
//! app takes it back; its time is over; or it is published once it was kept.
//!
//! All of these work in the caller's transaction. After it is committed the
//! caller runs what [`After`] holds.

use super::change::Who;
use super::files;
use super::read::called;
use super::refusal::{Code, Problem};
use super::say::whole;
use super::site::{self, Stands};
use super::unsaid::{self, Unsaid};
use super::value::refuse;
use crate::auth::AuthUser;
use crate::content::languages;
use crate::content::live::{self, Actor};
use crate::host::switch;
use crate::http::wire::Res;
use crate::http::AppState;
use crate::policy::Bypass;
use crate::publish::{Cleared, Owed};
use crate::subject::Facts;
use crate::webhooks::{queue_in, Event, ItemAction};
use gesso_core::changes::ChangeStatus;
use gesso_core::content::Target;
use gesso_core::roles::Permission;
use gesso_db::change_sets::{self, part, ChangeSet, Expired, Overlaps, Part, State};
use gesso_db::changes::{self, Change, SaveError};
use gesso_db::published::Approval;
use gesso_db::revisions::Clash;
use gesso_db::targets::{info_in, Doc};
use gesso_db::{approvals, audit, pending, standing, usage, DbError};
use sqlx::SqliteConnection;
use std::collections::{BTreeMap, BTreeSet};

/// What a person decides about: everything that is open, or only these pages,
/// entries and files, by their ids.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Which<'a> {
    All,
    Only(&'a [String]),
}

impl Which<'_> {
    pub(super) fn has(self, id: &str) -> bool {
        match self {
            Self::All => true,
            Self::Only(ids) => ids.iter().any(|other| other == id),
        }
    }
}

/// Something that a person changed since it was suggested.
#[derive(Debug)]
pub(crate) struct Theirs {
    pub target: Target,
    /// In the blocks of a page, or the fields of an entry.
    pub clash: Option<Clash>,
    /// Title, address or description of a page.
    pub fields: Vec<Part>,
}

#[derive(Debug)]
pub(crate) enum Kept {
    /// Done. What people had changed since is as they left it.
    Done(Vec<Theirs>),
    /// Nothing was written: somebody has to say what to do with these.
    Ask(Vec<Theirs>),
    /// Nothing was written: all of it is about something in the trash, such as
    /// the page or entry with this title.
    Trashed(String),
}

/// To run once the transaction is committed.
#[must_use]
pub(crate) struct After {
    owed: Owed,
}

impl After {
    fn none(state: &AppState) -> Self {
        Self {
            owed: crate::publish::owe_if(state, false),
        }
    }
    pub(crate) async fn run(self, state: &AppState) {
        crate::webhooks::wake(state);
        self.owed.pay().await;
    }
}

fn open(part: &Part) -> bool {
    part.status == ChangeStatus::Proposed
}

/// Leave out what is about something in the trash: nothing can be kept there,
/// and it goes on waiting in case somebody puts it back. Says what it was.
/// Drafts of the change itself stay in, see [`keep`].
async fn without_trash_in(
    conn: &mut SqliteConnection,
    edits: &mut Vec<Change>,
    parts: &mut Vec<Part>,
) -> Result<BTreeMap<String, String>, DbError> {
    let of = |part: &Part| part.target().filter(|_| part.kind == part::FIELD);
    let mut all: Vec<Target> = edits.iter().map(|edit| edit.target.clone()).collect();
    all.extend(parts.iter().filter_map(of));
    let mut gone = BTreeMap::new();
    for target in all {
        let info = info_in(conn, &target).await?;
        if info.as_ref().is_none_or(|info| info.deleted) {
            gone.insert(target.id, info.map(|info| info.title).unwrap_or_default());
        }
    }
    edits.retain(|edit| !gone.contains_key(&edit.target.id));
    parts.retain(|part| part.kind != part::FIELD || !gone.contains_key(&part.subject));
    Ok(gone)
}

/// The open edits and parts of a change that `which` is about.
async fn waiting_in(
    conn: &mut SqliteConnection,
    set: &ChangeSet,
    which: Which<'_>,
) -> Result<(Vec<Change>, Vec<Part>), DbError> {
    let mut edits = change_sets::edits_in(conn, &set.id).await?;
    edits.retain(|edit| edit.status == ChangeStatus::Proposed && which.has(&edit.target.id));
    let mut parts = change_sets::parts_in(conn, &set.id).await?;
    parts.retain(|part| open(part) && which.has(&part.subject));
    Ok((edits, parts))
}

/// Fields of one page each.
fn fields(parts: &[Part]) -> BTreeMap<String, Vec<Part>> {
    let mut out: BTreeMap<String, Vec<Part>> = BTreeMap::new();
    for one in parts.iter().filter(|one| one.kind == part::FIELD) {
        out.entry(one.subject.clone())
            .or_default()
            .push(one.clone());
    }
    out
}

/// What people changed since a change was suggested, page by page.
pub(crate) async fn theirs_in(
    conn: &mut SqliteConnection,
    set: &ChangeSet,
    which: Which<'_>,
) -> Result<Vec<Theirs>, DbError> {
    let (mut edits, mut parts) = waiting_in(conn, set, which).await?;
    without_trash_in(conn, &mut edits, &mut parts).await?;
    let mut out: Vec<Theirs> = Vec::new();
    for edit in &edits {
        if let (_, _, Some(clash)) = changes::look_in(conn, edit).await? {
            out.push(Theirs {
                target: edit.target.clone(),
                clash: Some(clash),
                fields: Vec::new(),
            });
        }
    }
    for parts in fields(&parts).into_values() {
        let Some(target) = parts[0].target() else {
            continue;
        };
        let Some(doc) = Doc::get_in(conn, &target).await? else {
            continue;
        };
        let mut changed = parts;
        changed.retain(|part| {
            let now = change_sets::field_of(&doc, &part.name);
            now != part.before && now != part.after
        });
        if changed.is_empty() {
            continue;
        }
        match out.iter_mut().find(|theirs| theirs.target == target) {
            Some(theirs) => theirs.fields = changed,
            None => out.push(Theirs {
                target,
                clash: None,
                fields: changed,
            }),
        }
    }
    Ok(out)
}

/// Keep a change, or some of its pages. `overlaps` says what to do with what
/// people changed since, by the id of the page or entry. Without a word about
/// one of them nothing is written, and [`Kept::Ask`] names them all.
///
/// The design is asked for by the person who keeps it. Files from other sites
/// have to be here: [`files::load`] comes before the transaction.
pub(crate) async fn keep(
    conn: &mut SqliteConnection,
    state: &AppState,
    (user, ip): (&AuthUser, Option<&str>),
    bypass: &Bypass,
    set: &ChangeSet,
    which: Which<'_>,
    overlaps: &BTreeMap<String, Overlaps>,
) -> Res<(Kept, After)> {
    user.require(Permission::Edit)?;
    let say = |id: &str| overlaps.get(id).copied().unwrap_or(Overlaps::Ask);
    let theirs = theirs_in(conn, set, which).await?;
    if theirs
        .iter()
        .any(|one| say(&one.target.id) == Overlaps::Ask)
    {
        return Ok((Kept::Ask(theirs), After::none(state)));
    }
    let me = user.0.user_id.as_str();
    files::keep_in(conn, set, which).await?;
    files::settle_in(conn, set, Some(me)).await?;
    let (mut edits, mut parts) = waiting_in(conn, set, which).await?;
    let gone = without_trash_in(conn, &mut edits, &mut parts).await?;
    if let (Some((_, title)), true, true) =
        (gone.first_key_value(), edits.is_empty(), parts.is_empty())
    {
        return Ok((Kept::Trashed(title.clone()), After::none(state)));
    }
    let actor = Actor { user: me, ip };
    let mut visible = false;
    // Drafts of the change are read now. Whoever else wrote in them stays named.
    for draft in parts.iter().filter(|one| one.kind == part::DRAFT) {
        let there = match draft.target() {
            Some(target) => info_in(conn, &target).await?.filter(|info| !info.deleted),
            None => None,
        };
        let status = match (draft.target(), there) {
            (Some(target), Some(_)) => {
                pending::kept_in(conn, &target, &set.id, me).await?;
                ChangeStatus::Kept
            }
            _ => ChangeStatus::Undone,
        };
        change_sets::decided_in(conn, &draft.id, status).await?;
    }
    for edit in edits {
        let target = edit.target.clone();
        let Some(before) = Doc::get_in(conn, &target).await? else {
            continue;
        };
        let how = say(&target.id);
        // Nobody was asked about a page that nobody had changed.
        let how = if how == Overlaps::Ask {
            Overlaps::Leave
        } else {
            how
        };
        let kept = change_sets::keep_edits_in(conn, edit, how, (me, ip), user.design()).await;
        match kept {
            Ok(_) => {}
            // Somebody was faster than the look above can tell.
            Err(SaveError::Clash(_)) => return Err(DbError::Conflict.into()),
            Err(SaveError::Db(error)) => return Err(error.into()),
        }
        languages::heard_in(conn, &before, &target, Some(set.created_at)).await?;
        tell_in(conn, &before, &target).await?;
    }
    for parts in fields(&parts).into_values() {
        let Some(target) = parts[0].target() else {
            continue;
        };
        let Some(before) = Doc::get_in_site(conn, &set.site_id, &target).await? else {
            continue;
        };
        let how = match say(&target.id) {
            Overlaps::Ask => Overlaps::Leave,
            how => how,
        };
        change_sets::keep_fields_in(conn, &set.site_id, &parts, how, me).await?;
        if let Some(info) = info_in(conn, &target).await? {
            visible |= crate::appearance::waits_in(conn, &set.site_id, &info.slug).await?;
        }
        languages::heard_in(conn, &before, &target, Some(set.created_at)).await?;
        tell_in(conn, &before, &target).await?;
    }
    for alt in parts.iter().filter(|one| one.kind == part::ALT) {
        visible |= keep_alt_in(conn, (user, ip), bypass, alt).await?;
    }
    for trash in parts.iter().filter(|one| one.kind == part::TRASH) {
        user.require(Permission::Delete)?;
        let there = match trash.target() {
            Some(target) => {
                let info = info_in(conn, &target).await?;
                info.filter(|info| !info.deleted).map(|info| (target, info))
            }
            None => None,
        };
        if let Some((target, info)) = there {
            crate::content::parts::check_unused(conn, &target).await?;
            if approvals::guards_live(conn, &target).await? {
                let action = target.event("trash");
                bypass.admit(conn, user, &target.id, &action).await?;
            }
            crate::content::trash::move_to_trash(conn, state, actor, &target, false).await?;
            visible |= info.published;
        }
        change_sets::decided_in(conn, &trash.id, ChangeStatus::Kept).await?;
    }
    // After the trash: an address that was used can lead on then.
    visible |= site::keep_in(conn, state, (user, ip), bypass, set, &parts).await?;
    let detail = whole::by(&set.app);
    audit::record(
        &mut *conn,
        "change.keep",
        Some(me),
        Some(&set.id),
        ip,
        Some(&detail),
    )
    .await?;
    let owed = crate::publish::owe_if(state, visible);
    Ok((Kept::Done(theirs), After { owed }))
}

/// Give a file the alt text that was suggested. True when visitors see it.
async fn keep_alt_in(
    conn: &mut SqliteConnection,
    (user, ip): (&AuthUser, Option<&str>),
    bypass: &Bypass,
    alt: &Part,
) -> Res<bool> {
    let id = &alt.subject;
    let file = gesso_db::media::get_in(conn, id).await?;
    let said = alt.after.as_str().unwrap_or_default();
    // What somebody wrote in the meantime is newer.
    let file = file.filter(|file| Some(file.alt.as_str()) == alt.before.as_str());
    let Some(file) = file else {
        change_sets::decided_in(conn, &alt.id, ChangeStatus::Undone).await?;
        return Ok(false);
    };
    let used = usage::shown(conn, id).await?;
    let sites = used.live_sites();
    for site in &sites {
        bypass.live(conn, user, site, id, "media.update").await?;
    }
    gesso_db::media::set_alt_in(conn, id, said).await?;
    let detail = audit::changes(&[("alt text", &file.alt, said)]);
    let me = Some(user.0.user_id.as_str());
    audit::record(&mut *conn, "media.update", me, Some(id), ip, Some(&detail)).await?;
    change_sets::decided_in(conn, &alt.id, ChangeStatus::Kept).await?;
    Ok(!sites.is_empty())
}

/// Tell the webhooks that a draft changed.
async fn tell_in(
    conn: &mut SqliteConnection,
    before: &Doc,
    target: &Target,
) -> Result<(), DbError> {
    let event = match before {
        Doc::Page(page) => Event::ContentUpdated {
            kind: "page".into(),
            id: page.id.clone(),
            collection_id: None,
            site_id: Some(page.site_id.clone()),
        },
        Doc::Item { site_id, item } => {
            let Some(after) = gesso_db::items::get_in(conn, &target.id).await? else {
                return Ok(());
            };
            let changed = live::changed(Some(item), &after);
            if changed.is_empty() {
                return Ok(());
            }
            let about = Facts::of(conn, target).await?;
            live::event(ItemAction::Updated, &after, &about.title, site_id, changed)
        }
    };
    queue_in(conn, &event).await
}

/// What became of the drafts of a change that was taken back.
#[derive(Debug, Default)]
pub(crate) struct Back {
    /// How many went to the trash.
    pub trashed: usize,
    /// Address of each that stays, and who has written in it last.
    pub stay: Vec<(String, Option<String>)>,
}

/// Take back what is open in a change: a person discards it, the app withdraws
/// it, or its time is over. Drafts that it made go to the trash, unless a
/// person has written in them: those stay, as ordinary drafts. What was kept
/// before stays kept.
///
/// Says what became of the drafts.
pub(crate) async fn take_back(
    conn: &mut SqliteConnection,
    state: &AppState,
    (user, ip): (Option<&str>, Option<&str>),
    set: &ChangeSet,
    which: Which<'_>,
) -> Result<Back, DbError> {
    let (edits, parts) = waiting_in(conn, set, which).await?;
    let mut back = Back::default();
    // Edits to a draft go first: they say nothing once it is gone.
    for edit in edits {
        match change_sets::undo_edits_in(conn, edit, (user, ip)).await {
            Ok(_) => {}
            Err(SaveError::Clash(_)) => return Err(DbError::Conflict),
            Err(SaveError::Db(error)) => return Err(error),
        }
    }
    for one in parts {
        if let (part::DRAFT, Some(target)) = (one.kind.as_str(), one.target()) {
            let there = info_in(conn, &target)
                .await?
                .is_some_and(|info| !info.deleted);
            if there && change_sets::touched_in(conn, &one).await? {
                pending::read_in(conn, &target).await?;
                let by = gesso_db::revisions::head_in(conn, &target).await?.name;
                if let Some((address, _)) = called(conn, &target).await? {
                    back.stay.push((address, by));
                }
            } else if there {
                // Nobody is named for a change whose person is gone.
                let who = user.or(set.user_id.as_deref()).unwrap_or_default();
                let actor = Actor { user: who, ip };
                crate::content::trash::move_to_trash(conn, state, actor, &target, true).await?;
                back.trashed += 1;
            }
        }
        change_sets::decided_in(conn, &one.id, ChangeStatus::Undone).await?;
    }
    // Drafts that stay do not wait for a file any more.
    files::settle_in(conn, set, user).await?;
    Ok(back)
}

/// What stops somebody from taking back what was kept.
#[derive(Debug)]
pub(crate) enum InTheWay {
    Doc(Theirs),
    /// Of the menu or the look, in words.
    Site(String),
    /// All of it is about something in the trash, such as the page or entry
    /// with this title.
    Trashed(String),
}

/// Whether [`undo`] would change anything. Drafts and files that came with a
/// change stay where they are.
pub(crate) fn can_undo(edits: &[Change], parts: &[Part]) -> bool {
    let kept = |status: ChangeStatus| status == ChangeStatus::Kept;
    let stays = |one: &Part| matches!(one.kind.as_str(), part::DRAFT | part::FILE);
    edits.iter().any(|edit| kept(edit.status))
        || parts.iter().any(|one| kept(one.status) && !stays(one))
}

/// Whether [`discarded_in`] would find anything.
pub(crate) fn can_reopen(set: &ChangeSet, edits: &[Change], parts: &[Part]) -> bool {
    let undone = |status: ChangeStatus| status == ChangeStatus::Undone;
    set.state != State::Expired
        && !parts.iter().any(|one| one.kind == part::FILE)
        && (edits.iter().any(|edit| undone(edit.status))
            || parts.iter().any(|one| undone(one.status)))
}

/// What of a change somebody discarded, or took back after keeping it, and can
/// bring back. Not of a change that brought files: those are gone.
pub(crate) async fn discarded_in(
    conn: &mut SqliteConnection,
    set: &ChangeSet,
    which: Which<'_>,
) -> Result<(Vec<Change>, Vec<Part>), DbError> {
    if set.state == State::Expired {
        return Ok((Vec::new(), Vec::new()));
    }
    let undone = |status: ChangeStatus| status == ChangeStatus::Undone;
    let mut parts = change_sets::parts_in(conn, &set.id).await?;
    if parts.iter().any(|one| one.kind == part::FILE) {
        return Ok((Vec::new(), Vec::new()));
    }
    parts.retain(|one| undone(one.status) && which.has(&one.subject));
    let mut edits = change_sets::edits_in(conn, &set.id).await?;
    edits.retain(|edit| undone(edit.status) && which.has(&edit.target.id));
    Ok((edits, parts))
}

/// Suggest again what [`discarded_in`] found. Its drafts come out of the trash.
/// `Err` is the title of a page or entry that somebody changed at the same
/// place since: the caller rolls back then.
pub(crate) async fn bring_back(
    conn: &mut SqliteConnection,
    (user, ip): (&AuthUser, Option<&str>),
    set: &ChangeSet,
    which: Which<'_>,
) -> Res<Result<(), String>> {
    user.require(Permission::Edit)?;
    let me = user.0.user_id.as_str();
    let (edits, mut parts) = discarded_in(conn, set, which).await?;
    let mut gone = BTreeSet::new();
    for one in parts.iter().filter(|one| one.kind == part::DRAFT) {
        let Some(target) = one.target() else {
            continue;
        };
        match info_in(conn, &target).await? {
            Some(info) if info.deleted => {
                crate::content::trash::take_out(conn, Actor { user: me, ip }, &target).await?;
            }
            Some(_) => {}
            // Deleted for good since.
            None => drop(gone.insert(one.subject.clone())),
        }
    }
    parts.retain(|one| !gone.contains(&one.subject));
    if edits.is_empty() && parts.is_empty() {
        return Err(DbError::NotFound.into());
    }
    // One after the other, to be able to say which page it was.
    for edit in edits {
        let target = edit.target.clone();
        match change_sets::reopen_in(conn, &set.id, (vec![edit], &[])).await {
            Err(DbError::Conflict | DbError::NotFound) => {
                let info = info_in(conn, &target).await?;
                return Ok(Err(info.map(|info| info.title).unwrap_or_default()));
            }
            done => done?,
        }
    }
    change_sets::reopen_in(conn, &set.id, (Vec::new(), &parts)).await?;
    let detail = whole::by(&set.app);
    let id = Some(set.id.as_str());
    audit::record(&mut *conn, "change.reopen", Some(me), id, ip, Some(&detail)).await?;
    Ok(Ok(()))
}

/// What a value beside the blocks is called when it is left out.
pub(crate) fn place_of(part: &Part) -> String {
    format!("{}:{}", part.kind, part.name)
}

/// Leave out some of what a change does to one page or entry, and keep the
/// rest open: `names` are those of [`changes::groups`] and [`place_of`]. False
/// when one of them is not there any more. The caller rolls back then.
pub(crate) async fn leave_out(
    conn: &mut SqliteConnection,
    (user, ip): (&str, Option<&str>),
    set: &ChangeSet,
    of: &str,
    names: &[String],
) -> Result<bool, DbError> {
    let ids = [of.to_owned()];
    let (edits, parts) = waiting_in(conn, set, Which::Only(&ids)).await?;
    let mut left: BTreeSet<&str> = names.iter().map(String::as_str).collect();
    for edit in edits {
        let Some(doc) = Doc::get_in(conn, &edit.target).await? else {
            continue;
        };
        let here = changes::groups(&edit, &doc.node());
        let mine: Vec<String> = (names
            .iter()
            .filter(|name| here.iter().any(|(_, of)| of == *name)))
        .cloned()
        .collect();
        if !mine.is_empty() {
            change_sets::leave_out_in(conn, edit, &mine, (Some(user), ip)).await?;
            left.retain(|name| !mine.iter().any(|one| one == name));
        }
    }
    for one in parts {
        // The draft itself, and a file, are the whole thing.
        let whole = matches!(one.kind.as_str(), part::DRAFT | part::FILE);
        if !whole && left.remove(place_of(&one).as_str()) {
            change_sets::decided_in(conn, &one.id, ChangeStatus::Undone).await?;
        }
    }
    Ok(left.is_empty())
}

/// Undo what a person kept of a change, or of some of its pages: every value goes back to what it was,
/// where nobody wrote something else since. Drafts and files that came with it
/// stay, like any others, and pages that are online stay online.
///
/// `Err` names what somebody changed at the same place. The caller rolls back
/// then.
pub(crate) async fn undo(
    conn: &mut SqliteConnection,
    state: &AppState,
    (user, ip): (&AuthUser, Option<&str>),
    bypass: &Bypass,
    set: &ChangeSet,
    which: Which<'_>,
) -> Res<Result<After, InTheWay>> {
    user.require(Permission::Edit)?;
    let me = user.0.user_id.as_str();
    let actor = Actor { user: me, ip };
    let mut visible = false;
    let kept = |status: ChangeStatus| status == ChangeStatus::Kept;
    let mut edits = change_sets::edits_in(conn, &set.id).await?;
    edits.retain(|edit| kept(edit.status) && which.has(&edit.target.id));
    let mut parts = change_sets::parts_in(conn, &set.id).await?;
    parts.retain(|part| kept(part.status) && which.has(&part.subject));
    if !can_undo(&edits, &parts) {
        return Err(DbError::NotFound.into());
    }
    for trash in parts.iter().filter(|one| one.kind == part::TRASH) {
        user.require(Permission::Delete)?;
        if let Some(target) = trash.target() {
            let info = info_in(conn, &target).await?;
            if info.is_some_and(|info| info.deleted) {
                crate::content::trash::take_out(conn, actor, &target).await?;
            }
        }
        change_sets::decided_in(conn, &trash.id, ChangeStatus::Undone).await?;
    }
    // Nothing can be written in the trash. It stays kept there.
    let gone = without_trash_in(conn, &mut edits, &mut parts).await?;
    if let (Some((_, title)), false) = (gone.first_key_value(), can_undo(&edits, &parts)) {
        return Ok(Err(InTheWay::Trashed(title.clone())));
    }
    // The last one first: it was put onto the others.
    edits.reverse();
    for edit in edits {
        let target = edit.target.clone();
        let Some(before) = Doc::get_in_site(conn, &set.site_id, &target).await? else {
            continue;
        };
        match change_sets::undo_edits_in(conn, edit, (Some(me), ip)).await {
            Ok(_) => tell_in(conn, &before, &target).await?,
            Err(SaveError::Clash(clash)) => {
                return Ok(Err(InTheWay::Doc(Theirs {
                    target,
                    clash: Some(clash),
                    fields: Vec::new(),
                })))
            }
            Err(SaveError::Db(error)) => return Err(error.into()),
        }
    }
    for parts in fields(&parts).into_values() {
        let Some(target) = parts[0].target() else {
            continue;
        };
        let Some(before) = Doc::get_in_site(conn, &set.site_id, &target).await? else {
            continue;
        };
        let theirs = change_sets::undo_fields_in(conn, &set.site_id, &parts, me).await?;
        if !theirs.is_empty() {
            return Ok(Err(InTheWay::Doc(Theirs {
                target,
                clash: None,
                fields: theirs,
            })));
        }
        if let Some(info) = info_in(conn, &target).await? {
            visible |= crate::appearance::waits_in(conn, &set.site_id, &info.slug).await?;
        }
        languages::heard_in(conn, &before, &target, Some(set.created_at)).await?;
        tell_in(conn, &before, &target).await?;
    }
    for alt in parts.iter().filter(|one| one.kind == part::ALT) {
        let back = Part {
            before: alt.after.clone(),
            after: alt.before.clone(),
            ..alt.clone()
        };
        visible |= keep_alt_in(conn, (user, ip), bypass, &back).await?;
        change_sets::decided_in(conn, &alt.id, ChangeStatus::Undone).await?;
    }
    match site::undo_in(conn, (user, ip), bypass, set, &parts).await? {
        Ok(seen) => visible |= seen,
        Err(why) => return Ok(Err(InTheWay::Site(why))),
    }
    let detail = whole::by(&set.app);
    let id = Some(set.id.as_str());
    audit::record(&mut *conn, "change.undo", Some(me), id, ip, Some(&detail)).await?;
    let owed = crate::publish::owe_if(state, visible);
    Ok(Ok(After { owed }))
}

/// Close changes that nobody decided about in time. The drafts nobody touched
/// go to the trash. False when none is left that could expire, so that whoever
/// calls this can sleep until there is one.
///
/// Each change is closed by itself: one that cannot be, whatever the reason,
/// waits for the next run and keeps no other one open. While nothing may be
/// changed on the site, all of this waits.
pub(crate) async fn expire(state: &AppState) -> Result<bool, DbError> {
    // Most of the time there is nothing to write.
    if change_sets::due(&state.pool).await?.1 {
        close_due(state).await?;
    }
    // Also what came with those that were just closed.
    files::clear(state).await?;
    Ok(change_sets::due(&state.pool).await?.0)
}

async fn close_due(state: &AppState) -> Result<(), DbError> {
    const AT_ONCE: i64 = 20;
    let mut closed = false;
    let mut last = None;
    while let Some(next) = change_sets::next_expired(&state.pool, last.as_ref()).await? {
        match close(state, &next).await {
            Ok(()) => closed = true,
            Err(error) => {
                tracing::error!(%error, change = %next.id, "closing a change that nobody decided about failed");
            }
        }
        last = Some(next);
    }
    if closed {
        crate::webhooks::wake(state);
    }
    loop {
        let mut tx = switch::turn(state).await?;
        let gone = change_sets::prune_in(&mut tx, AT_ONCE).await?;
        tx.commit().await?;
        if gone == 0 {
            return Ok(());
        }
    }
}

/// Close one change whose time is over, in a transaction of its own.
async fn close(state: &AppState, due: &Expired) -> Result<(), DbError> {
    let mut tx = switch::turn(state).await?;
    let set = change_sets::get_in(&mut tx, &due.site_id, &due.id).await?;
    // Decided about, or open for longer, since it was found.
    let Some(set) = set.filter(|set| set.state == State::Expired) else {
        return Ok(());
    };
    take_back(&mut tx, state, (None, None), &set, Which::All).await?;
    change_sets::close_expired_in(&mut tx, &set.id).await?;
    let (id, detail) = (Some(set.id.as_str()), whole::by(&set.app));
    audit::record(&mut *tx, "change.expire", None, id, None, Some(&detail)).await?;
    tx.commit().await?;
    Ok(())
}

/// What went online, or when it will.
#[derive(Debug)]
pub(crate) struct Published {
    /// Address and title.
    pub docs: Vec<(String, String)>,
    /// The same pages and entries, in this order.
    pub targets: Vec<Target>,
    /// Milliseconds, when it was planned.
    pub due: Option<i64>,
}

/// Put online what a person kept of a change, now or at `due`. Never text that
/// did not come with it, never past a review that the site asks for, and never
/// something that visitors do not see yet: whoever keeps that is told that they
/// decide about its first day online.
pub(crate) async fn publish(
    conn: &mut SqliteConnection,
    state: &AppState,
    who: Who<'_>,
    set: &ChangeSet,
    due: Option<i64>,
) -> Result<(Published, After), Problem> {
    let person = |what: String| refuse(Code::NeedsPerson, what);
    if !who.user.can(Permission::Publish) {
        return Err(person(whole::MAY_NOT_PUBLISH.to_owned())
            .next(whole::REVIEW_NEXT)
            .into());
    }
    match set.state {
        State::Kept | State::PartlyKept => {}
        State::Open => {
            return Err(person(whole::not_kept(&set.id)).next(whole::REVIEW).into());
        }
        state => {
            let what = whole::closed_for_good(&set.id, whole::state(state));
            return Err(refuse(Code::ValueRefused, what).next(whole::STANDS).into());
        }
    }
    let kept = |status: ChangeStatus| status == ChangeStatus::Kept;
    let mut targets: Vec<Target> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut drafts: Vec<Target> = Vec::new();
    let mut edits = change_sets::edits_in(conn, &set.id).await?;
    edits.retain(|edit| kept(edit.status));
    for edit in &edits {
        if seen.insert(edit.target.id.clone()) {
            targets.push(edit.target.clone());
        }
    }
    for one in change_sets::parts_in(conn, &set.id).await? {
        if one.kind == part::DRAFT {
            drafts.extend(one.target());
        }
        let counts = kept(one.status) && matches!(one.kind.as_str(), part::DRAFT | part::FIELD);
        let target = one.target().filter(|_| counts);
        targets.extend(target.filter(|target| seen.insert(target.id.clone())));
    }
    let mut docs = Vec::new();
    let mut going = Vec::new();
    for target in targets {
        // It may be in the trash by now, or online already.
        let Some(called) = called(conn, &target).await? else {
            continue;
        };
        if standing::settled_in(conn, &target).await? {
            continue;
        }
        let others = change_sets::others_in(conn, &set.id, &target).await?;
        if !others.is_empty() {
            let edits = others.iter().map(|who| who.edits.max(1)).sum();
            let mut named = Vec::new();
            for other in &others {
                let name = match other.agent.as_str() {
                    "" => crate::notify::name_of(conn, &other.user_id).await?,
                    agent => Some(agent.to_owned()),
                };
                let name = name.unwrap_or_else(|| whole::SOMEBODY.to_owned());
                if !named.contains(&name) {
                    named.push(name);
                }
            }
            let named: Vec<&str> = named.iter().map(String::as_str).collect();
            let what = whole::holds(&called.0, edits, &super::say::list(&named));
            return Err(person(what).next(whole::HOLDS_NEXT).into());
        }
        match approvals::check(conn, &target).await {
            Ok(()) => {}
            Err(DbError::ApprovalRequired) => {
                let what = whole::needs_review(&called.0);
                return Err(person(what).next(whole::REVIEW_NEXT).into());
            }
            Err(error) => return Err(error.into()),
        }
        docs.push(called);
        going.push(target);
    }
    let trade = unsaid::trade_in(conn, &set.site_id).await?;
    for (target, (address, _)) in going.iter().zip(&docs) {
        let Some(doc) = Doc::get_in(conn, target).await? else {
            continue;
        };
        // Visitors have read what is online already.
        let live = doc.live_in(conn).await?;
        let mut left = Unsaid::of(&doc, live.as_ref(), trade);
        // Of a page that was there before the app came, its person knows the
        // words of the example. A fact that is made up is still one.
        let mine = edits.iter().filter(|edit| edit.target == *target);
        let mut before = doc.clone();
        let known = !drafts.contains(target)
            && (mine.rev()).all(|edit| before.apply(&edit.inverse).is_ok());
        if known {
            left.only_facts_or(&Unsaid::of(&doc, Some(&before), trade));
        }
        if let Some(what) = left.told().first() {
            let why = person(format!("{address}: {what}"));
            return Err(why.next(whole::UNSAID_NEXT).into());
        }
    }
    for (target, (address, _)) in going.iter().zip(&docs) {
        let standing = standing::of(conn, target).await?;
        if !standing.is_some_and(|standing| standing.public) {
            let why = person(whole::first_day(address));
            return Err(why.next(whole::FIRST_DAY_NEXT).into());
        }
    }
    if going.is_empty() {
        let parts = change_sets::parts_in(conn, &set.id).await?;
        let what = match site::stands_in(conn, set, &parts).await? {
            Some(Stands::Online) => whole::ONLINE_SINCE,
            Some(Stands::Changed) => whole::CHANGED_SINCE,
            Some(Stands::Waiting) => {
                let why = person(whole::WAITS_FOR_APPROVAL.to_owned());
                return Err(why.next(whole::APPROVAL_NEXT).into());
            }
            None => whole::NOTHING_KEPT,
        };
        return Err(refuse(Code::ValueRefused, what).next(whole::STANDS).into());
    }
    for target in &going {
        let admitted = (Approval::Required, Cleared::own());
        let actor = who.actor();
        let done = match due {
            Some(due) => {
                let doc = Doc::get_in(conn, target).await?;
                // An entry does not go online before the day it names.
                let named = match &doc {
                    Some(Doc::Item { item, .. }) => item.planned_date(),
                    _ => None,
                };
                let due = named.map_or(due, |named| named.max(due));
                crate::publish::plan_in(conn, state, actor, target, admitted, due).await
            }
            None => crate::publish::go_live(conn, state, actor, target, admitted).await,
        };
        done.map_err(|error| match error {
            DbError::Address(way) => refuse(Code::ValueRefused, way.message()).into(),
            DbError::Validation(why) => refuse(Code::ValueRefused, why.to_string()).into(),
            error => Problem::from(error),
        })?;
    }
    if due.is_none() {
        change_sets::published_in(conn, &set.id).await?;
    }
    let detail = whole::by(who.app);
    let user = Some(who.id());
    audit::record(
        &mut *conn,
        "change.publish",
        user,
        Some(&set.id),
        who.ip,
        Some(&detail),
    )
    .await?;
    let after = After {
        owed: crate::publish::owe_if(state, due.is_none()),
    };
    let published = Published {
        docs,
        targets: going,
        due,
    };
    Ok((published, after))
}
