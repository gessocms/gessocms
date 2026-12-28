//! Suggesting: edits to what is there, and new drafts. All of a call is
//! written, or nothing.
//!
//! The caller owns the transaction, and rolls it back when this returns an
//! error.

use super::address;
use super::edit::{self, since, Plan, Planner, Work};
use super::names::Names;
use super::refusal::{Code, Problem, Refusal};
use super::say::{self, value as value_text, whole};
use super::value::{self, refuse, Slot};
use crate::auth::AuthUser;
use crate::content::languages;
use crate::content::live::{self, Actor};
use crate::http::AppState;
use gesso_core::changes::{ChangeError, MAX_OPS};
use gesso_core::content::address::slug_or;
use gesso_core::content::{new_id, Item, Target, ValidationError, MAX_TREE_NODES};
use gesso_core::roles::Permission;
use gesso_db::change_sets::{
    self, part, set_field, ChangeSet, Hand, NewPart, NewSet, State, MAX_OPEN,
};
use gesso_db::rights::{Because, Right};
use gesso_db::targets::Doc;
use gesso_db::{addresses, approvals, audit, items, revisions, sites, DbError};
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;

/// Characters of the sentence that says what a change is for.
pub(crate) const MAX_NOTE: usize = 500;

/// Who suggests: an app or the AI of the editor, for a person. What the person
/// may do is asked here at every call.
#[derive(Clone, Copy)]
pub(crate) struct Who<'a> {
    pub user: &'a AuthUser,
    /// Name of the app, as people read it.
    pub app: &'a str,
    /// Its connection. `None` for the AI of the editor.
    pub connection: Option<&'a str>,
    /// The person typed it, and nothing else had a hand in it.
    pub person: bool,
    pub ip: Option<&'a str>,
}

impl<'a> Who<'a> {
    pub(crate) fn id(&self) -> &'a str {
        &self.user.0.user_id
    }
    pub(crate) fn design(&self) -> bool {
        self.user.can(Permission::Design)
    }
    pub(crate) fn actor(&self) -> Actor<'a> {
        Actor {
            user: self.id(),
            ip: self.ip,
        }
    }
    fn hand(&self) -> Hand<'a> {
        Hand {
            user: self.id(),
            app: self.app,
            ip: self.ip,
            right: self.user.design(),
        }
    }
}

/// Arguments of `edit_content`.
pub(crate) struct Edits<'a> {
    pub edits: &'a [Value],
    /// Revision that was read, by address.
    pub rev: Option<&'a Map<String, Value>>,
    pub note: &'a str,
    pub change: Option<&'a str>,
    /// Most edits in one call.
    pub most: i64,
}

/// Arguments of `create_content`.
#[derive(Clone, Copy)]
pub(crate) struct New<'a> {
    /// `page`, or the slug of a collection.
    pub kind: &'a str,
    pub title: &'a str,
    pub slug: Option<&'a str>,
    pub description: Option<&'a str>,
    /// Of an entry.
    pub fields: Option<&'a Map<String, Value>>,
    /// Of a page.
    pub blocks: Option<&'a [Value]>,
    pub note: Option<&'a str>,
    pub change: Option<&'a str>,
    /// Address of what it says the same as, in another language.
    pub translation_of: Option<&'a str>,
    /// The language it is in, on a site with several.
    pub language: Option<&'a str>,
}

/// What a call did.
#[derive(Debug)]
pub(crate) struct Done {
    pub set: ChangeSet,
    /// Pages and entries, with their revision for the next call.
    pub docs: Vec<DoneDoc>,
    /// Files with new alt text, one line for each.
    pub files: Vec<String>,
    /// Menu, look and redirects, one line for each.
    pub site: Vec<String>,
    /// What somebody should look at. Not a reason to refuse.
    pub notes: Vec<String>,
    /// How many edits are in it.
    pub edits: usize,
}

#[derive(Debug)]
pub(crate) struct DoneDoc {
    pub address: String,
    pub target: Target,
    pub revision: i64,
    /// A draft that this change made and that no person has touched: the edits
    /// are in it already.
    pub own: bool,
    pub lines: Vec<String>,
}

impl Done {
    /// The answer for an app. `link` is where a person decides about it.
    pub(crate) fn text(&self, link: &str) -> String {
        let mut out = say::whole::suggested(&self.set.id, &self.set.note, link);
        for doc in &self.docs {
            let state = if doc.own {
                whole::OWN_DRAFT
            } else {
                whole::ONLY_SUGGESTED
            };
            out.push_str(&format!(
                "\n\n{}  rev {}  {state}",
                doc.address, doc.revision
            ));
            for line in &doc.lines {
                out.push('\n');
                out.push_str(line);
            }
        }
        if !self.site.is_empty() {
            out.push_str(&format!("\n\n{}  {}", say::site::SITE, say::site::ON_KEEP));
        }
        for line in &self.site {
            out.push('\n');
            out.push_str(line);
        }
        if !(self.files.is_empty() && self.notes.is_empty()) {
            out.push('\n');
        }
        for line in self.files.iter().chain(&self.notes) {
            out.push('\n');
            out.push_str(line);
        }
        out
    }
}

/// Where a person looks at a change and decides.
pub(crate) fn link(state: &AppState, set: &str) -> String {
    format!("{}/editor/?change={set}", state.origin)
}

/// The change with this id, when it belongs to whoever asks.
pub(crate) async fn own(
    conn: &mut SqliteConnection,
    site: &str,
    who: Who<'_>,
    id: &str,
) -> Result<ChangeSet, Problem> {
    let set = change_sets::get_in(conn, site, id.trim()).await?;
    let set = set.filter(|set| {
        set.connection_id.as_deref() == who.connection
            && set.by_person == who.person
            && (who.connection.is_some() || set.user_id.as_deref() == Some(who.id()))
    });
    let missing = || refuse(Code::RefNotFound, whole::no_change(id)).next(whole::NEW_CHANGE);
    Ok(set.ok_or_else(missing)?)
}

/// The change that a call adds to: the one it names, or a new one.
pub(crate) async fn take(
    conn: &mut SqliteConnection,
    site: &str,
    who: Who<'_>,
    change: Option<&str>,
    note: Option<&str>,
) -> Result<ChangeSet, Problem> {
    let needed = match who.person {
        true => Permission::Comment,
        false => Permission::Edit,
    };
    if !who.user.can(needed) {
        let refusal = refuse(Code::NeedsPerson, whole::MAY_NOT_EDIT);
        return Err(refusal.next(whole::ASK_OWNER).into());
    }
    let note = note.map(str::trim).filter(|note| !note.is_empty());
    let long = |note: &str| note.chars().count() > MAX_NOTE || note.contains('\0');
    if note.is_some_and(long) {
        let what = whole::empty_note(MAX_NOTE);
        return Err(refuse(Code::ValueRefused, what)
            .allowed(whole::NO_NOTE)
            .into());
    }
    if let Some(id) = change {
        let mut set = own(conn, site, who, id).await?;
        if set.state != State::Open {
            let what = whole::closed(&set.id, whole::state(set.state));
            return Err(refuse(Code::ValueRefused, what)
                .next(whole::NEW_CHANGE)
                .into());
        }
        if let Some(note) = note {
            change_sets::note_in(conn, &set.id, note).await?;
            note.clone_into(&mut set.note);
        }
        return Ok(set);
    }
    let Some(note) = note else {
        return Err(refuse(Code::ValueRefused, whole::NO_NOTE).into());
    };
    if let Some(connection) = who.connection {
        if change_sets::open_count_in(conn, connection).await? >= MAX_OPEN {
            let what = whole::many_open(MAX_OPEN);
            return Err(refuse(Code::SlowDown, what).next(whole::OPEN_NEXT).into());
        }
    }
    let new = NewSet {
        site_id: site,
        user_id: who.id(),
        connection_id: who.connection,
        by_person: who.person,
        app: who.app,
        note,
    };
    Ok(change_sets::create_in(conn, &new).await?)
}

/// Suggest edits.
pub(crate) async fn edit(
    conn: &mut SqliteConnection,
    site: &str,
    who: Who<'_>,
    ask: Edits<'_>,
) -> Result<Done, Problem> {
    let count = ask.edits.len();
    if count == 0 || i64::try_from(count).unwrap_or(i64::MAX) > ask.most {
        let what = whole::many_edits(count, ask.most);
        return Err(refuse(Code::ValueRefused, what)
            .next(whole::MANY_EDITS)
            .into());
    }
    let set = take(conn, site, who, ask.change, Some(ask.note)).await?;
    let mut names = Names::load(conn, site)
        .await?
        .of(who.connection, Some(&set.id));
    let mut planner = Planner::new(&mut names, Some(&set.id), who.design());
    planner.rev = ask.rev;
    planner.all(conn, ask.edits).await?;
    let mut plan = planner.plan;
    if let Some(address) = plan.works.iter().find_map(Work::uneven) {
        let what = say::edit::uneven(&address);
        return Err(refuse(Code::ValueRefused, what)
            .next(say::edit::EVEN)
            .into());
    }
    // Nobody could decide about a new suggestion that says what is there.
    if ask.change.is_none() && plan.alts.is_empty() && !plan.works.iter().any(Work::changes) {
        return Err(refuse(Code::ValueRefused, say::edit::SAME).into());
    }
    for work in plan.works.iter().filter(|work| work.trash.is_some()) {
        let leading = super::find::leading_to(conn, &mut names, &work.address).await?;
        let note = whole::leading(&leading);
        let note = note.map(|note| format!("{}: {note}", work.address));
        plan.notes.extend(note);
    }
    if let Some(read) = ask.rev {
        for (address, revision) in read {
            let work = plan.works.iter().find(|work| work.address == *address);
            if let (Some(work), Some(revision)) = (work, revision.as_i64()) {
                work.check_since(conn, revision).await?;
            }
        }
    }
    store(conn, &names, who, set, plan, count).await
}

/// Write everything in `plan` into the change.
async fn store(
    conn: &mut SqliteConnection,
    names: &Names,
    who: Who<'_>,
    set: ChangeSet,
    plan: Plan,
    count: usize,
) -> Result<Done, Problem> {
    let mut done = Done {
        docs: Vec::new(),
        files: Vec::new(),
        site: Vec::new(),
        notes: plan.notes,
        edits: count,
        set,
    };
    done.notes.sort();
    done.notes.dedup();
    for work in plan.works {
        done.docs
            .push(put(conn, names, who, &done.set.id, work, count).await?);
    }
    for alt in plan.alts {
        let new = NewPart {
            kind: part::ALT,
            subject: ("media", &alt.media),
            name: "",
            before: &json!(alt.before),
            after: &json!(alt.after),
            revision: None,
        };
        let put = change_sets::put_part_in(conn, &done.set.id, &new).await;
        put.map_err(|error| decided(error, &alt.address))?;
        let quoted = super::outline::quoted;
        let line = whole::from_to(&quoted(&alt.before), &quoted(&alt.after));
        done.files.push(format!("[{}#alt] {line}", alt.address));
    }
    Ok(done)
}

/// A part that somebody has decided about does not change any more.
pub(super) fn decided(error: DbError, address: &str) -> Problem {
    match error {
        DbError::Conflict => refuse(Code::ChangedSince, whole::decided(address))
            .next(whole::NEW_CHANGE)
            .into(),
        error => error.into(),
    }
}

async fn put(
    conn: &mut SqliteConnection,
    names: &Names,
    who: Who<'_>,
    set: &str,
    mut work: Work,
    count: usize,
) -> Result<DoneDoc, Problem> {
    let address = work.address.clone();
    let target = work.target.clone();
    let own = work.is_own();
    let kind = target.kind.as_str();
    if work.ops.len() > MAX_OPS {
        let what = whole::steps(&address);
        return Err(refuse(Code::ValueRefused, what).next(whole::LONG).into());
    }
    let mut doc = work.desk.doc.clone();
    let stood = doc.clone();
    if own && !work.beside.is_empty() {
        // Title and address of a draft that is the app's own, with its blocks.
        for (name, (_, value, _)) in &work.beside {
            set_field(&mut doc, name, value);
        }
        doc = change_sets::write_own_in(conn, set, &doc, (&[], &[]), who.hand())
            .await
            .map_err(|error| refused(error, &work, count))?;
        work.desk.doc = doc.clone();
    } else {
        for (name, (before, value, _)) in &work.beside {
            let new = NewPart {
                kind: part::FIELD,
                subject: (kind, &target.id),
                name,
                before,
                after: &json!(value),
                revision: Some(work.desk.revision),
            };
            let put = change_sets::put_part_in(conn, set, &new).await;
            put.map_err(|error| decided(error, &address))?;
        }
    }
    if work.has_edits() {
        let (desk, ops, built) = (work.desk.clone(), work.ops.clone(), work.built.clone());
        let stored = change_sets::store_in(conn, set, desk, ops, built, who.hand()).await;
        doc = stored.map_err(|error| refused(error, &work, count))?;
        if let (Doc::Page(page), true) = (&doc, work.grows()) {
            // It could be kept, and never be published.
            let fits = gesso_db::parts::check_size(conn, page).await;
            fits.map_err(|error| refused(error, &work, count))?;
        }
    }
    if own {
        languages::heard_in(conn, &stood, &target, None).await?;
    }
    if work.trash.is_some() {
        let new = NewPart {
            kind: part::TRASH,
            subject: (kind, &target.id),
            name: "",
            before: &Value::Null,
            after: &Value::Null,
            revision: Some(work.desk.revision),
        };
        let put = change_sets::put_part_in(conn, set, &new).await;
        put.map_err(|error| decided(error, &address))?;
    }
    Ok(DoneDoc {
        lines: work.told(&doc, names),
        revision: revisions::current_in(conn, &target).await?,
        // It may have a new one.
        address: match own {
            true => address::of(conn, &doc).await?,
            false => address,
        },
        target,
        own,
    })
}

/// Why steps cannot be stored. Of a size it says how much fits.
pub(super) fn steps_refused(why: &str) -> Refusal {
    let is = |error: ChangeError| error.reason() == why;
    if is(ChangeError::PatchTooLarge) {
        return refuse(Code::ValueRefused, whole::MUCH).next(whole::MUCH_NEXT);
    }
    if is(ChangeError::StringTooLong) || is(ChangeError::ValueTooLarge) {
        return refuse(Code::ValueRefused, whole::LONG_TEXT).next(whole::LONG_TEXT_NEXT);
    }
    if is(ChangeError::TooManyOps) {
        return refuse(Code::ValueRefused, whole::MANY_STEPS).next(whole::MUCH_ELSEWHERE);
    }
    if is(ChangeError::TreeTooLarge) {
        return full();
    }
    if is(ChangeError::TreeTooDeep) {
        return deep();
    }
    if is(ChangeError::TooManyChildren) {
        return refuse(Code::ValueRefused, whole::FULL_BOX).next(whole::FULL_BOX_NEXT);
    }
    refuse(Code::ValueRefused, why)
}

/// The page is at its end, and another change does not make more room on it.
fn full() -> Refusal {
    refuse(Code::ValueRefused, whole::full(MAX_TREE_NODES)).next(whole::FULL_NEXT)
}

fn deep() -> Refusal {
    refuse(Code::ValueRefused, whole::DEEP).next(whole::DEEP_NEXT)
}

/// What the database refuses, in the words of the edit that asked for it.
fn refused(error: DbError, work: &Work, count: usize) -> Problem {
    let at = |of: Option<usize>, refusal: Refusal| {
        let place = of.map(|at| say::edit::which(at, count)).unwrap_or_default();
        Problem::from(refusal.before(&place))
    };
    match error {
        DbError::NeedsDesign(why) => at(
            work.edit_of(&why.block),
            refuse(Code::NeedsDesign, why.message()).next(value_text::DESIGN_NEXT),
        ),
        DbError::Validation(ValidationError::Item(problems)) => {
            let Some(first) = problems.first() else {
                return DbError::Conflict.into();
            };
            let key = first.field.split(['[', '.']).next().unwrap_or_default();
            let mut refusal = value::problem(first);
            if problems.len() > 1 {
                let rest = problems[1..].iter().take(5);
                let rest: Vec<String> = rest
                    .map(|problem| format!("{}: {}", problem.field, problem.message))
                    .collect();
                refusal = refusal.allowed(whole::also(&rest.join(" ")));
            }
            at(work.edit_of(key), refusal)
        }
        DbError::Validation(ValidationError::InvalidPatch(why)) => {
            let refusal = steps_refused(why);
            // A suggestion for a page is kept as one piece, however many calls
            // it took.
            let much = [ChangeError::PatchTooLarge, ChangeError::TooManyOps];
            let much = much.iter().any(|error| error.reason() == why);
            let refusal = match much && !work.is_own() {
                true => refusal.next(whole::MUCH_ELSEWHERE),
                false => refusal,
            };
            at(None, refusal)
        }
        DbError::Validation(ValidationError::TreeTooLarge) => at(None, full()),
        DbError::Validation(ValidationError::TreeTooDeep) => at(None, deep()),
        DbError::Validation(why) => at(None, refuse(Code::ValueRefused, why.to_string())),
        DbError::Refused { field, message } => {
            let refusal = refuse(Code::ValueRefused, message);
            at(
                None,
                match field {
                    "look" | "classes" | "style" => refusal.next(whole::NAMES),
                    _ => refusal,
                },
            )
        }
        DbError::Address(way) => at(
            None,
            refuse(Code::ValueRefused, way.message()).next(whole::FREE_SLUG),
        ),
        DbError::Conflict => since(&work.address, None).into(),
        error => error.into(),
    }
}

/// Make a new draft.
pub(crate) async fn create(
    conn: &mut SqliteConnection,
    state: &AppState,
    site: &str,
    who: Who<'_>,
    new: New<'_>,
) -> Result<Done, Problem> {
    let title = edit::whole_value("title", &json!(new.title))?;
    let description = match new.description {
        Some(said) => edit::whole_value("description", &json!(said))?,
        None => String::new(),
    };
    if let Some(of) = new.translation_of {
        let said = (new, title.as_str(), description);
        return super::translate::create(conn, state, site, who, of, said).await;
    }
    let mut names = Names::load(conn, site).await?;
    let kinds: Vec<&str> = (names.schema.collections.iter())
        .map(|shape| shape.collection.slug.as_str())
        .collect();
    let kind = new.kind.trim().trim_matches('/');
    let is_page = kind == "page";
    if !is_page && !kinds.contains(&kind) {
        let what = whole::no_kind(kind);
        return Err(refuse(Code::UnknownKind, what)
            .allowed(whole::kinds(&kinds))
            .into());
    }
    if (is_page && new.fields.is_some()) || (!is_page && new.blocks.is_some()) {
        return Err(refuse(Code::UnknownField, whole::FIELDS_OF_PAGE).into());
    }
    let note = new.note.filter(|note| !note.trim().is_empty());
    let default = whole::new_note(kind, &title);
    // A change that has a sentence keeps it.
    let note = note.or(new.change.is_none().then_some(default.as_str()));
    let set = take(conn, site, who, new.change, note).await?;
    names = names.of(who.connection, Some(&set.id));
    let slug = new.slug.map(|slug| slug.trim().trim_matches('/'));
    let slug = slug.filter(|slug| !slug.is_empty());
    let folder = match new.language {
        Some(_) => {
            let all = gesso_db::translations::languages_in(conn, site).await?;
            let lang = super::translate::language(&all, new.language)?;
            all.folder(lang)
        }
        None => None,
    };
    let within = |slug: &str| match &folder {
        Some(folder) => format!("{folder}/{slug}"),
        None => slug.to_owned(),
    };
    let slug = slug.map(within);
    let slug = slug.as_deref();
    let mut notes = Vec::new();
    let target = if is_page {
        let base = within(&slug_or(&title, "page"));
        let slug = match slug {
            Some(slug) => {
                edit::check_slug(conn, site, slug, None).await?;
                slug.to_owned()
            }
            None => addresses::free_path_in(conn, site, &base).await?,
        };
        let blocks = new.blocks.unwrap_or_default();
        let target = page(conn, site, who, (&title, slug, &description), blocks).await?;
        change_sets::made_in(conn, &set.id, &target, (who.id(), who.app)).await?;
        if !blocks.is_empty() {
            let mut planner = Planner::new(&mut names, Some(&set.id), who.design());
            planner.fill(conn, &target, blocks).await?;
            let mut plan = planner.plan;
            notes = std::mem::take(&mut plan.notes);
            for work in plan.works {
                put(conn, &names, who, &set.id, work, 1).await?;
            }
        }
        target
    } else {
        let fields = new.fields.cloned().unwrap_or_default();
        let base = within(&slug_or(&title, "entry"));
        let about = (kind, title.as_str(), slug.ok_or(base.as_str()), description);
        let target = entry(conn, state, &mut names, who, about, &fields).await?;
        change_sets::made_in(conn, &set.id, &target, (who.id(), who.app)).await?;
        target
    };
    let mut done = translated(conn, &mut names, set, &target).await?;
    done.notes = notes;
    Ok(done)
}

/// The answer about a draft that was just made.
pub(super) async fn translated(
    conn: &mut SqliteConnection,
    names: &mut Names,
    set: ChangeSet,
    target: &Target,
) -> Result<Done, Problem> {
    let doc = Doc::get_in(conn, target).await?.ok_or(DbError::NotFound)?;
    let address = address::of(conn, &doc).await?;
    let read = super::read::Read {
        at: &address,
        view: super::outline::View::Outline,
        live: false,
    };
    // What is stored now, as every other answer.
    let text = super::read::read(conn, names, read).await?;
    Ok(Done {
        docs: vec![DoneDoc {
            revision: revisions::current_in(conn, target).await?,
            address,
            target: target.clone(),
            own: true,
            lines: text.lines().skip(1).map(str::to_owned).collect(),
        }],
        files: Vec::new(),
        site: Vec::new(),
        notes: Vec::new(),
        edits: 1,
        set,
    })
}

/// A page around one section with the look of every new page. With blocks it
/// starts empty.
async fn page(
    conn: &mut SqliteConnection,
    site: &str,
    who: Who<'_>,
    (title, slug, description): (&str, String, &str),
    blocks: &[Value],
) -> Result<Target, Problem> {
    let broken = |_| DbError::NotFound;
    let name = sites::get_in(conn, site).await?.map(|site| site.name);
    // It says nothing but the name of the site, in any language.
    let instance = crate::templates::instantiate("blank", site, &name.unwrap_or_default(), None);
    let mut instance = instance.map_err(broken)?;
    let mut page = instance.pages.pop().ok_or(DbError::NotFound)?;
    let is_section =
        |block: &Value| block.get("section").is_some() || block["kind"].as_str() == Some("section");
    if blocks.is_empty() {
        for heading in &mut page.tree.children {
            heading.text = Some(title.to_owned());
        }
    } else {
        page.tree.children.clear();
        if blocks.first().is_some_and(is_section) {
            page.tree.kind = "page".into();
            page.tree.style.clear();
        } else if blocks.iter().any(is_section) {
            // Words first, and sections after them.
            let mut first = page.tree.clone();
            first.id = new_id();
            page.tree.kind = "page".into();
            page.tree.style.clear();
            page.tree.children = vec![first];
        }
    }
    if !crate::appearance::has_font_in(conn, site).await? {
        let font = "system-ui, sans-serif";
        page.tree.style.insert("font-family".into(), font.into());
    }
    page.id = new_id();
    page.site_id = site.to_owned();
    page.slug = slug;
    title.clone_into(&mut page.title);
    page.updated_at = 0;
    if !description.is_empty() {
        page.seo.insert("description".into(), json!(description));
        page.seo.insert("metadata_enabled".into(), json!(true));
    }
    let made = Right::Allowed(Because::ServerMade);
    let page = gesso_db::pages::create_in(conn, page, made).await?;
    let target = Target::page(&page.id);
    approvals::note_editor(conn, &target, who.id()).await?;
    let by = whole::by(who.app);
    let user = Some(who.id());
    audit::record(
        &mut *conn,
        "page.create",
        user,
        Some(&page.id),
        who.ip,
        Some(&by),
    )
    .await?;
    Ok(target)
}

async fn entry(
    conn: &mut SqliteConnection,
    state: &AppState,
    names: &mut Names,
    who: Who<'_>,
    (kind, title, slug, description): (&str, &str, Result<&str, &str>, String),
    given: &Map<String, Value>,
) -> Result<Target, Problem> {
    let mut shapes = names.schema.collections.iter();
    let shape = shapes.find(|shape| shape.collection.slug == kind);
    let shape = shape.ok_or(DbError::NotFound)?.clone();
    let mut data = Map::new();
    for (name, value) in given {
        let title = shape.collection.title_field.as_deref();
        let key = if name == "title" {
            title.unwrap_or(name)
        } else {
            name
        };
        let Some(field) = shape.field(key) else {
            let keys: Vec<&str> = shape.fields.iter().map(|f| f.key.as_str()).collect();
            return Err(refuse(Code::UnknownField, whole::no_field(kind, name))
                .allowed(whole::fields(&keys))
                .into());
        };
        if value.is_null() {
            continue;
        }
        let slot = Slot {
            key: &field.key,
            kind: field.field_type,
            options: &field.options,
        };
        let value = value::field(conn, names, slot, value, &Value::Null).await?;
        data.insert(field.key.clone(), value);
    }
    if let Some(key) = &shape.collection.title_field {
        data.entry(key.clone()).or_insert_with(|| json!(title));
    }
    let zone = sites::zone_in(conn, &names.site).await?;
    let now = gesso_db::now_ms();
    gesso_core::content::value::defaults(&shape.fields, &mut data, now, &zone);
    let slug = match slug {
        Ok(slug) => slug.to_owned(),
        // Nobody chose one.
        Err(base) => items::free_slug_in(conn, &shape.collection, base).await?,
    };
    let mut item = Item {
        id: new_id(),
        collection_id: shape.collection.id.clone(),
        slug,
        data,
        ..Item::default()
    };
    if !description.is_empty() {
        item.seo.insert("description".into(), json!(description));
    }
    let made = live::create_item(conn, state, who.actor(), item).await;
    let made = made.map_err(|error| match error {
        DbError::Validation(ValidationError::Item(problems)) if !problems.is_empty() => {
            value::problem(&problems[0]).into()
        }
        DbError::Validation(why) => refuse(Code::ValueRefused, why.to_string()).into(),
        DbError::Address(way) => refuse(Code::ValueRefused, way.message())
            .next(whole::FREE_SLUG)
            .into(),
        error => Problem::from(error),
    })?;
    let target = Target::item(&made.id);
    approvals::note_editor(conn, &target, who.id()).await?;
    Ok(target)
}
