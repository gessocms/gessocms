//! What a change does to the whole site: the menu, the look, and addresses
//! that lead on. There is no draft of these, so they reach visitors when a
//! person keeps them, like a change on the screens "Menu" and "Design".

use super::address::{self, Thing};
use super::change::{take, Done, Who};
use super::names::Names;
use super::outline::quoted;
use super::refusal::{Code, Problem, Refusal};
use super::say::{list, site as say, whole};
use super::value::{self, refuse};
use crate::appearance::{self, Appearance, MenuEntry, Wrong, MAX_LINKS, MENU};
use crate::auth::AuthUser;
use crate::content::live::Actor;
use crate::http::wire::{Fail, Res};
use crate::http::{ApiError, AppState};
use crate::policy::Bypass;
use gesso_core::changes::{ChangeStatus, Op};
use gesso_core::content::address::Source;
use gesso_core::content::Target;
use gesso_core::roles::Permission;
use gesso_db::change_sets::{self, part, ChangeSet, NewPart, Part};
use gesso_db::{addresses, approvals, audit, redirects, DbError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;

/// Redirects in one call.
const MAX_REDIRECTS: usize = 50;

/// One entry of the menu, as an app writes it and as a change stores it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub label: String,
    pub to: String,
    pub under: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Lead {
    pub from: String,
    pub to: String,
}

/// Arguments of `edit_site`.
pub(crate) struct Ask<'a> {
    pub menu: Option<&'a [Entry]>,
    pub design: Option<&'a Map<String, Value>>,
    pub redirects: Option<&'a [Lead]>,
    pub note: &'a str,
    pub change: Option<&'a str>,
}

/// A menu as a change stores it.
fn menu_value(links: &[MenuEntry]) -> Value {
    let mut above = "";
    let mut all = Vec::with_capacity(links.len());
    for link in links {
        let mut entry = json!({ "label": link.label, "to": link.href });
        match link.depth {
            0 => above = &link.label,
            _ => entry["under"] = json!(above),
        }
        all.push(entry);
    }
    Value::Array(all)
}

/// The entries in the order of a menu: each one after what it stands under.
fn menu_of(entries: Vec<Entry>) -> Result<Vec<MenuEntry>, Refusal> {
    let mut tops: Vec<Vec<MenuEntry>> = Vec::new();
    for entry in entries {
        let under = entry.under.as_deref().map(str::trim);
        let link = |depth| MenuEntry {
            label: entry.label.trim().to_owned(),
            href: entry.to.clone(),
            depth,
        };
        let Some(under) = under.filter(|under| !under.is_empty()) else {
            tops.push(vec![link(0)]);
            continue;
        };
        // The latest with that name: two may be called the same.
        let above = tops.iter_mut().rev().find(|top| top[0].label == under);
        let Some(above) = above else {
            return Err(refuse(Code::ValueRefused, say::nothing_above(under)).next(say::ABOVE));
        };
        above.push(link(1));
    }
    Ok(tops.into_iter().flatten().collect())
}

/// `"Home" /, "Shop" /shop, "Shoes" /shoes (under "Shop")`.
fn menu_text(menu: &Value) -> String {
    let entries = menu.as_array().map(Vec::as_slice).unwrap_or_default();
    let entries = entries.iter().map(|entry| {
        let text = |key: &str| entry[key].as_str().unwrap_or_default();
        let under = match entry["under"].as_str() {
            Some(under) => say::under(&quoted(under)),
            None => String::new(),
        };
        format!("{} {}{under}", quoted(text("label")), text("to"))
    });
    let all: Vec<String> = entries.collect();
    match all.is_empty() {
        true => say::NO_ENTRIES.to_owned(),
        false => all.join(", "),
    }
}

/// One line for each step: what it was and what it should be.
pub(super) fn line(kind: &str, name: &str, before: &Value, after: &Value) -> String {
    match kind {
        part::MENU => format!(
            "[menu] {}",
            whole::instead(&menu_text(before), &menu_text(after))
        ),
        part::REDIRECT => say::leads(
            after["from"].as_str().unwrap_or_default(),
            after["to"].as_str().unwrap_or_default(),
            before["to"].as_str(),
        ),
        _ => {
            let text = |value: &Value| value.as_str().map_or(say::UNSET.to_owned(), quoted);
            format!("[{name}] {}", whole::from_to(&text(before), &text(after)))
        }
    }
}

fn is_mine(part: &Part) -> bool {
    matches!(
        part.kind.as_str(),
        part::MENU | part::DESIGN | part::REDIRECT
    )
}

fn value_of(look: &Appearance, name: &str) -> Option<Value> {
    let settings = look.settings();
    let found = settings.into_iter().find(|one| one.name == name)?;
    Some(found.value.map_or(Value::Null, Value::String))
}

fn no_name(look: &Appearance, name: &str) -> Refusal {
    let settings = look.settings();
    let all: Vec<&str> = settings.iter().map(|one| one.name.as_str()).collect();
    let close = address::closest(name, all.iter().copied(), 5);
    let refusal = refuse(Code::UnknownField, say::no_name(name)).next(say::NAMES);
    match close.is_empty() {
        true => refusal,
        false => refusal.allowed(say::close(&list(&close))),
    }
}

/// Suggest another menu, other values of the look, or redirects.
pub(crate) async fn edit(
    conn: &mut SqliteConnection,
    site: &str,
    who: Who<'_>,
    ask: Ask<'_>,
) -> Result<Done, Problem> {
    let design = ask.design.filter(|design| !design.is_empty());
    let leads = ask.redirects.filter(|leads| !leads.is_empty());
    if ask.menu.is_none() && design.is_none() && leads.is_none() {
        return Err(refuse(Code::ValueRefused, say::NOTHING)
            .allowed(say::ALLOWED)
            .into());
    }
    if design.is_some() && !who.user.can(Permission::ManageAppearance) {
        return Err(refuse(Code::NeedsDesign, say::NO_DESIGN)
            .next(say::ASK_SOMEBODY)
            .into());
    }
    for (asked, needed, what) in [
        (ask.menu.is_some(), MENU, say::NO_MENU_RIGHT),
        (leads.is_some(), Permission::Publish, say::NO_REDIRECT_RIGHT),
    ] {
        if asked && !who.user.can(needed) {
            let refusal = refuse(Code::NeedsPerson, what);
            return Err(refusal.next(say::ASK_SOMEBODY).into());
        }
    }
    let set = take(conn, site, who, ask.change, Some(ask.note)).await?;
    let names = Names::load(conn, site).await?;
    let mut names = names.of(who.connection, Some(&set.id));
    let look = appearance::load_in(conn, site).await?;
    let mut lines = Vec::new();
    let mut notes = Vec::new();
    let mut count = 0;
    let mut parts: Vec<(&str, String, Value, Value)> = Vec::new();
    if let Some(entries) = ask.menu {
        let links = menu(conn, &mut names, entries).await?;
        let mut tried = appearance::load_in(conn, site).await?;
        tried.set_menu(links.clone()).map_err(|(at, why)| {
            let place = at.and_then(|at| links.get(at));
            let place = place.map_or(String::new(), |link| say::entry(&link.label));
            refuse(Code::ValueRefused, format!("{place}{why}"))
        })?;
        let ops: Vec<Op> = links.iter().map(|link| to_check(&link.href)).collect();
        notes.extend(value::dead_links(conn, &names, &ops).await?);
        let before = menu_value(look.links());
        parts.push((part::MENU, String::new(), before, menu_value(&links)));
    }
    if let Some(values) = design {
        let mut tried = appearance::load_in(conn, site).await?;
        // With what this change said before: the values have to fit together.
        for earlier in change_sets::parts_in(conn, &set.id).await? {
            if earlier.kind == part::DESIGN && !values.contains_key(&earlier.name) {
                let _ = tried.set_named(&earlier.name, earlier.after.as_str());
            }
        }
        for (name, value) in values {
            let before = value_of(&look, name).ok_or_else(|| no_name(&look, name))?;
            let mut text = match value {
                Value::Null => None,
                Value::String(text) => Some(text.trim().to_owned()),
                Value::Number(number) => Some(number.to_string()),
                _ => {
                    let what = say::not_text(name);
                    return Err(refuse(Code::ValueRefused, what).allowed(say::VALUE).into());
                }
            };
            if name == appearance::BUTTON_TO {
                if let Some(to) = text.as_deref().filter(|to| !to.is_empty()) {
                    text = Some(value::link(conn, &mut names, to).await?);
                }
            }
            let set = tried.set_named(name, text.as_deref());
            set.map_err(|wrong| match wrong {
                Wrong::Name => no_name(&look, name),
                Wrong::Value(why) => refuse(Code::ValueRefused, format!("{name}: {why}")),
            })?;
            let after = text.map_or(Value::Null, Value::String);
            parts.push((part::DESIGN, name.clone(), before, after));
        }
        if let Err(Wrong::Value(why)) = tried.settled() {
            return Err(refuse(Code::ValueRefused, why).into());
        }
        notes.extend(tried.hard_to_read());
    }
    if let Some(leads) = leads {
        if leads.len() > MAX_REDIRECTS {
            return Err(refuse(Code::ValueRefused, say::many_redirects(MAX_REDIRECTS)).into());
        }
        let earlier = change_sets::parts_in(conn, &set.id).await?;
        let going = going(&earlier);
        for lead in leads {
            let found = redirect(conn, &mut names, site, lead, &going).await;
            let (name, before, after, live) =
                found.map_err(|why| why.before(&say::redirect(&lead.from)))?;
            if !live {
                notes.push(say::not_online(
                    after["to"].as_str().unwrap_or_default(),
                    &name,
                ));
            }
            parts.push((part::REDIRECT, name, before, after));
        }
    }
    for (kind, name, before, after) in &parts {
        count += 1;
        lines.push(line(kind, name, before, after));
        let new = NewPart {
            kind,
            subject: ("site", site),
            name,
            before,
            after,
            revision: None,
        };
        let put = change_sets::put_part_in(conn, &set.id, &new).await;
        put.map_err(|error| super::change::decided(error, say::SITE))?;
    }
    Ok(Done {
        set,
        docs: Vec::new(),
        files: Vec::new(),
        site: lines,
        notes,
        edits: count,
    })
}

fn to_check(href: &str) -> Op {
    Op::Set {
        id: String::new(),
        prop: "href".to_owned(),
        value: href.into(),
    }
}

async fn menu(
    conn: &mut SqliteConnection,
    names: &mut Names,
    entries: &[Entry],
) -> Result<Vec<MenuEntry>, Problem> {
    if entries.len() > MAX_LINKS {
        return Err(refuse(Code::ValueRefused, say::many_entries(MAX_LINKS)).into());
    }
    let mut all = Vec::with_capacity(entries.len());
    for entry in entries {
        let to = value::link(conn, names, &entry.to).await;
        let to = to.map_err(|why| why.before(&say::entry(&entry.label)))?;
        all.push(Entry {
            to,
            ..entry.clone()
        });
    }
    Ok(menu_of(all)?)
}

/// Ids of the pages and entries that a change moves to the trash.
fn going(parts: &[Part]) -> Vec<&str> {
    let going = parts.iter().filter(|one| {
        let counts = matches!(one.status, ChangeStatus::Proposed | ChangeStatus::Kept);
        one.kind == part::TRASH && counts
    });
    going.map(|one| one.subject.as_str()).collect()
}

/// What keeps an address from leading to `target`, or else where it leads now
/// because something was there before.
async fn way_in(
    conn: &mut SqliteConnection,
    site: &str,
    source: &Source,
    target: &Target,
    going: &[&str],
) -> Result<Result<Option<Target>, addresses::InTheWay>, DbError> {
    let way = addresses::source_in_the_way_past(conn, site, source, target, going).await?;
    let Some(way) = way else {
        return Ok(Ok(None));
    };
    let led = match way.kind {
        "redirect" => addresses::led_from(conn, site, source, going).await?,
        _ => None,
    };
    let led = led.filter(|led| Some(&led.id) == way.id.as_ref());
    Ok(led.map(Some).ok_or(way))
}

/// Where a redirect leads, as a change stores it.
async fn lead_value(
    conn: &mut SqliteConnection,
    name: &str,
    target: &Target,
) -> Result<Option<Value>, DbError> {
    let path = address::link_to(conn, target).await?;
    Ok(path.map(|path| {
        json!({ "from": format!("/{name}"), "to": path, "kind": target.kind.as_str(), "id": target.id })
    }))
}

/// Where a change says that an address leads.
fn target_of(lead: &Value) -> Option<Target> {
    let text = |key: &str| lead[key].as_str();
    Some(Target {
        kind: text("kind")?.parse().ok()?,
        id: text("id")?.to_owned(),
    })
}

/// The address that leads on, where it led before, where it should lead, and
/// whether visitors can see that.
async fn redirect(
    conn: &mut SqliteConnection,
    names: &mut Names,
    site: &str,
    lead: &Lead,
    going: &[&str],
) -> Result<(String, Value, Value, bool), Problem> {
    let source = Source::parse(&lead.from)
        .map_err(|why| refuse(Code::ValueRefused, say::bad_source(why)).allowed(say::SOURCE))?;
    let to = address::parse(&lead.to);
    let target = match address::find(conn, names, to.thing).await? {
        Thing::Doc(target) if to.part.is_none() => target,
        _ => return Err(refuse(Code::ValueRefused, say::LEADS_TO).into()),
    };
    let name = source.text();
    let Some(after) = lead_value(conn, &name, &target).await? else {
        return Err(refuse(Code::ValueRefused, say::LEADS_TO).into());
    };
    let before = match way_in(conn, site, &source, &target, going).await? {
        Ok(Some(led)) => lead_value(conn, &name, &led).await?.unwrap_or_default(),
        Ok(None) => Value::Null,
        Err(found) => {
            let next = match found.kind {
                "page" | "item" if found.id.as_ref() == Some(&target.id) => say::LEADS_TO_ITSELF,
                "page" | "item" => say::TRASH_FIRST,
                "redirect" => say::LISTED,
                _ => say::FREE,
            };
            return Err(refuse(Code::ValueRefused, found.message())
                .next(next)
                .into());
        }
    };
    let live = gesso_db::targets::info_in(conn, &target).await?;
    let live = live.is_some_and(|info| info.published);
    Ok((name, before, after, live))
}

/// Carry out what a person keeps. True when visitors see it. What somebody
/// else changed since stays as they left it.
///
/// A site that asks for an approval gets a request for one, which holds the
/// new menu and look, unless the person goes past it.
pub(super) async fn keep_in(
    conn: &mut SqliteConnection,
    state: &AppState,
    (user, ip): (&AuthUser, Option<&str>),
    bypass: &Bypass,
    set: &ChangeSet,
    parts: &[Part],
) -> Res<bool> {
    let mine = || parts.iter().filter(|one| is_mine(one));
    if mine().next().is_none() {
        return Ok(false);
    }
    let site = set.site_id.as_str();
    let actor = Actor {
        user: &user.0.user_id,
        ip,
    };
    let was = appearance::load_in(conn, site).await?;
    let mut look = was.clone();
    let mut changed = false;
    for one in in_turn(mine()) {
        let needed = match one.kind.as_str() {
            part::MENU => MENU,
            _ => Permission::ManageAppearance,
        };
        user.require(needed)?;
        let done = step(&mut look, &was, one);
        changed |= done;
        let status = match done {
            true => ChangeStatus::Kept,
            false => ChangeStatus::Undone,
        };
        change_sets::decided_in(conn, &one.id, status).await?;
    }
    let mut visible = changed;
    if changed {
        if let Err(Wrong::Value(why)) = look.settled() {
            return Err(Fail::field("design", why));
        }
        let review = approvals::required(conn, site).await?;
        if review && !bypass.is_given() {
            // A second request of the same person takes the place of the first.
            if crate::reviews::asks_for_look_in(conn, site, actor.user).await? {
                return Err(ApiError::conflict(say::ASKED_ALREADY).into());
            }
            let message = say::asked_by(&set.app, &set.note);
            crate::reviews::ask_for_look(conn, state, actor, site, &look, &message).await?;
            visible = false;
        } else {
            if review {
                bypass.admit(conn, user, site, "appearance.update").await?;
            }
            appearance::write_in(conn, actor, site, look).await?;
        }
    }
    let all = change_sets::parts_in(conn, &set.id).await?;
    let waits: Vec<&str> = going(&all);
    for one in mine().filter(|one| one.kind == part::REDIRECT) {
        // The page that is there still goes to the trash with this change.
        if waits_for(conn, site, one, &waits).await?.is_some() {
            continue;
        }
        bypass
            .live(conn, user, site, site, "redirect.create")
            .await?;
        let done = lead_on(conn, site, one).await?;
        if done {
            let detail = line(&one.kind, &one.name, &one.before, &one.after);
            let me = Some(actor.user);
            let action = "redirect.create";
            audit::record(&mut *conn, action, me, Some(site), ip, Some(&detail)).await?;
        }
        visible |= done;
        let status = match done {
            true => ChangeStatus::Kept,
            false => ChangeStatus::Undone,
        };
        change_sets::decided_in(conn, &one.id, status).await?;
    }
    Ok(visible)
}

/// The menu and the values of the look, those first that others follow: a color
/// that nobody chose is worked out from the ones of the theme, and in dark mode
/// from the light one.
fn in_turn<'a>(parts: impl Iterator<Item = &'a Part>) -> Vec<&'a Part> {
    let mut all: Vec<&Part> = parts.filter(|one| one.kind != part::REDIRECT).collect();
    all.sort_by_key(|one| {
        (
            !appearance::is_followed(&one.name),
            one.name.starts_with("dark."),
        )
    });
    all
}

/// One step on the look, when the site is still what the suggestion was made
/// for. That is asked of the look as it `was` before the first step: each step
/// can change what the next value is, and that is nobody else's doing.
fn step(look: &mut Appearance, was: &Appearance, one: &Part) -> bool {
    let known = now(was, one).is_some_and(|now| now == one.before || now == one.after);
    if !known || now(look, one).as_ref() == Some(&one.after) {
        return known;
    }
    if one.kind == part::DESIGN {
        return look.set_named(&one.name, one.after.as_str()).is_ok();
    }
    let entries = serde_json::from_value::<Vec<Entry>>(one.after.clone());
    let links = entries.ok().and_then(|entries| menu_of(entries).ok());
    links.is_some_and(|links| look.set_menu(links).is_ok())
}

/// What the site has now in the place that a part is about.
pub(super) fn now(look: &Appearance, one: &Part) -> Option<Value> {
    match one.kind.as_str() {
        part::MENU => Some(menu_value(look.links())),
        part::REDIRECT => None,
        _ => value_of(look, &one.name),
    }
}

/// The title of the page or entry at the address of a redirect that has to be
/// in the trash first.
async fn waits_for(
    conn: &mut SqliteConnection,
    site: &str,
    one: &Part,
    going: &[&str],
) -> Result<Option<String>, DbError> {
    let source = Source::parse(one.after["from"].as_str().unwrap_or_default());
    let (Ok(source), Some(target)) = (source, target_of(&one.after)) else {
        return Ok(None);
    };
    let free = way_in(conn, site, &source, &target, going).await?.is_ok();
    Ok(match way_in(conn, site, &source, &target, &[]).await? {
        Err(way) if free => Some(way.title),
        _ => None,
    })
}

async fn lead_on(conn: &mut SqliteConnection, site: &str, one: &Part) -> Result<bool, DbError> {
    let source = Source::parse(one.after["from"].as_str().unwrap_or_default());
    let (Ok(source), Some(target)) = (source, target_of(&one.after)) else {
        return Ok(false);
    };
    let there = address::link_to(conn, &target).await?.is_some();
    let there = there
        && gesso_db::targets::info_in(conn, &target)
            .await?
            .is_some_and(|info| !info.deleted);
    // Only where it led when this was suggested.
    let free = match way_in(conn, site, &source, &target, &[]).await? {
        Ok(led) => led.is_none_or(|led| target_of(&one.before) == Some(led)),
        Err(_) => false,
    };
    if !there || !free {
        return Ok(false);
    }
    // It leads there already, so there is nothing that somebody could take back.
    let known = redirects::to_in(conn, site, &target.id).await?;
    if known.contains(&one.name) {
        return Ok(false);
    }
    redirects::add_in(conn, site, &one.name, &target).await?;
    Ok(true)
}

/// The line of a part of these kinds, and whether somebody changed the same
/// place since.
pub(super) async fn tell_in(
    conn: &mut SqliteConnection,
    names: &Names,
    one: &Part,
) -> Result<(String, bool, Vec<String>), DbError> {
    let said = line(&one.kind, &one.name, &one.before, &one.after);
    let mut problems = Vec::new();
    let since = match one.kind.as_str() {
        part::REDIRECT => {
            let source = Source::parse(one.after["from"].as_str().unwrap_or_default());
            let all = change_sets::parts_in(conn, &one.set_id).await?;
            let going = going(&all);
            if let Some(title) = waits_for(conn, &names.site, one, &going).await? {
                problems.push(say::trash_first(&one.name, &title));
            }
            match (source, target_of(&one.after)) {
                (Ok(source), Some(target)) => {
                    match way_in(conn, &names.site, &source, &target, &going).await? {
                        Ok(led) => led.is_some_and(|led| target_of(&one.before) != Some(led)),
                        Err(_) => true,
                    }
                }
                _ => true,
            }
        }
        _ => {
            let look = appearance::load_in(conn, &names.site).await?;
            let now = now(&look, one);
            now.as_ref() != Some(&one.before) && now.as_ref() != Some(&one.after)
        }
    };
    if one.kind == part::MENU {
        let entries = one.after.as_array().map(Vec::as_slice).unwrap_or_default();
        let to = entries.iter().filter_map(|entry| entry["to"].as_str());
        let ops: Vec<Op> = to.map(to_check).collect();
        match value::dead_links(conn, names, &ops).await {
            Ok(dead) => problems = dead,
            Err(Problem::Broken(error)) => return Err(error),
            Err(Problem::Refused(_)) => {}
        }
    }
    Ok((said, since, problems))
}

/// What is hard to read once every open value of the look is kept.
pub(super) async fn hard_to_read(
    conn: &mut SqliteConnection,
    site: &str,
    parts: &[Part],
) -> Result<Vec<String>, DbError> {
    let open = |one: &&Part| one.kind == part::DESIGN && one.status == ChangeStatus::Proposed;
    let mut open = parts.iter().filter(open).peekable();
    if open.peek().is_none() {
        return Ok(Vec::new());
    }
    let was = appearance::load_in(conn, site).await?;
    let mut look = was.clone();
    for one in in_turn(open) {
        step(&mut look, &was, one);
    }
    Ok(look.hard_to_read())
}

/// Where the menu, the look and the redirects stand that a person kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Stands {
    /// Visitors see all of it.
    Online,
    /// It is in a request that somebody has to approve.
    Waiting,
    /// Somebody declined it, or has changed the same since.
    Changed,
}

fn kept(parts: &[Part]) -> impl Iterator<Item = &Part> {
    let mine = parts.iter().filter(|one| is_mine(one));
    mine.filter(|one| one.status == ChangeStatus::Kept)
}

/// `None` when nothing for the whole site was kept.
pub(super) async fn stands_in(
    conn: &mut SqliteConnection,
    set: &ChangeSet,
    parts: &[Part],
) -> Result<Option<Stands>, DbError> {
    let site = set.site_id.as_str();
    if kept(parts).next().is_none() {
        return Ok(None);
    }
    for one in kept(parts).filter(|one| one.kind == part::REDIRECT) {
        let to = one.after["id"].as_str().unwrap_or_default();
        if !redirects::to_in(conn, site, to).await?.contains(&one.name) {
            return Ok(Some(Stands::Changed));
        }
    }
    let look = appearance::load_in(conn, site).await?;
    if says(&look, parts) {
        return Ok(Some(Stands::Online));
    }
    let waiting = request_in(conn, set, parts).await?;
    Ok(Some(match waiting {
        Some(_) => Stands::Waiting,
        None => Stands::Changed,
    }))
}

/// Whether this is the menu and the look that a person kept.
fn says(look: &Appearance, parts: &[Part]) -> bool {
    let mut looks = kept(parts).filter(|one| one.kind != part::REDIRECT);
    looks.all(|one| now(look, one).as_ref() == Some(&one.after))
}

/// The request for an approval that keeping this change has made.
async fn request_in(
    conn: &mut SqliteConnection,
    set: &ChangeSet,
    parts: &[Part],
) -> Result<Option<String>, DbError> {
    let message = say::asked_by(&set.app, &set.note);
    let same = |look: &Appearance| says(look, parts);
    crate::reviews::look_waiting_in(conn, &set.site_id, &message, same).await
}

/// Put back what a person kept of these kinds. True when visitors see it.
/// `Err` names what somebody has changed since. The caller rolls back then.
pub(super) async fn undo_in(
    conn: &mut SqliteConnection,
    (user, ip): (&AuthUser, Option<&str>),
    bypass: &Bypass,
    set: &ChangeSet,
    parts: &[Part],
) -> Res<Result<bool, String>> {
    if kept(parts).next().is_none() {
        return Ok(Ok(false));
    }
    let site = set.site_id.as_str();
    let actor = Actor {
        user: &user.0.user_id,
        ip,
    };
    // Nobody approves it any more once it is taken back.
    if let Some(request) = request_in(conn, set, parts).await? {
        crate::reviews::withdraw_look_in(conn, actor, &request, say::TAKEN_BACK).await?;
    }
    let was = appearance::load_in(conn, site).await?;
    let mut look = was.clone();
    let mut changed = false;
    for one in in_turn(kept(parts)) {
        let needed = match one.kind.as_str() {
            part::MENU => MENU,
            _ => Permission::ManageAppearance,
        };
        user.require(needed)?;
        match now(&was, one) {
            // Nobody has approved it, or it is back already.
            Some(now) if now == one.before => {}
            Some(now) if now == one.after && put_back(&mut look, &was, one) => changed = true,
            _ => {
                let title = title_of(&look, one).unwrap_or_else(|| say::MENU.to_owned());
                return Ok(Err(say::changed_since(&title)));
            }
        }
    }
    let mut visible = false;
    if changed {
        if let Err(Wrong::Value(why)) = look.settled() {
            return Err(Fail::field("design", why));
        }
        let action = "appearance.update";
        bypass.live(conn, user, site, site, action).await?;
        appearance::write_in(conn, actor, site, look).await?;
        visible = true;
    }
    for one in kept(parts).filter(|one| one.kind == part::REDIRECT) {
        let action = "redirect.delete";
        bypass.live(conn, user, site, site, action).await?;
        let to = one.after["id"].as_str().unwrap_or_default();
        if redirects::delete_in(conn, site, &one.name, to).await? {
            if let Some(led) = target_of(&one.before) {
                redirects::add_in(conn, site, &one.name, &led).await?;
            }
            let detail = line(&one.kind, &one.name, &one.before, &one.after);
            let me = Some(actor.user);
            audit::record(&mut *conn, action, me, Some(site), ip, Some(&detail)).await?;
            visible = true;
        }
    }
    for one in kept(parts) {
        change_sets::decided_in(conn, &one.id, ChangeStatus::Undone).await?;
    }
    Ok(Ok(visible))
}

fn put_back(look: &mut Appearance, was: &Appearance, one: &Part) -> bool {
    if one.kind == part::DESIGN {
        // A value that came with the theme goes on following it. Tried on a copy:
        // the button of the header would go, with what else it says.
        let mut without = look.clone();
        if without.set_named(&one.name, None).is_ok()
            && now(&without, one).as_ref() == Some(&one.before)
        {
            *look = without;
            return true;
        }
        return look.set_named(&one.name, one.before.as_str()).is_ok();
    }
    let back = Part {
        before: one.after.clone(),
        after: one.before.clone(),
        ..one.clone()
    };
    step(look, was, &back)
}

/// What a value of the look is called on the screen "Design".
pub(super) fn title_of(look: &Appearance, one: &Part) -> Option<String> {
    let mut settings = look.settings().into_iter();
    let found = settings.find(|setting| one.kind == part::DESIGN && setting.name == one.name);
    found.map(|setting| setting.title)
}

/// The permission that somebody lacks who wants to keep this, or `approval`
/// when only an owner can go ahead.
pub(super) fn lacks(user: &AuthUser, review: bool, one: &Part) -> Option<&'static str> {
    let goes_past = user.can(Permission::BypassApproval);
    match one.kind.as_str() {
        part::DESIGN if !user.can(Permission::ManageAppearance) => Some("design"),
        part::MENU if !user.can(MENU) => Some("publish"),
        part::REDIRECT if !user.can(Permission::Publish) => Some("publish"),
        part::REDIRECT if review && !goes_past => Some("approval"),
        _ => None,
    }
}
