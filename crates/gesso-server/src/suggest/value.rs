//! The one validator: what may stand in a block or a field, for every app and
//! for the AI of the editor. It turns what was sent into the steps that store
//! it, or says what is wrong with it and what would be right.
//!
//! Which properties and styles there are comes from `blocks.json` and
//! `styles.json`, and what a field takes from its collection.

use super::addon;
use super::address::{self, Thing};
use super::names::{self, Names};
use super::outline::{form_of, has_unseen, is_rich, markdown, quoted};
use super::own;
use super::refusal::{Code, Problem, Refusal};
use super::say::{value as say, whole};
use gesso_core::blocks::{self, Prop, PropType};
use gesso_core::changes::{looks_like_href, node_text, Node, Op, MAX_STRING_LEN};
use gesso_core::content::value::{Problem as FieldProblem, MAX_TEXT};
use gesso_core::content::{Binding, FieldOptions, FieldType};
use gesso_core::css::{self, normalize_style_key, sanitize_style, style_prop, style_props, Key};
use gesso_core::icons;
use gesso_db::DbError;
use gesso_render::{from_markdown, Form, MarkdownError, Picture};
use serde_json::{json, Map, Value};
use sqlx::SqliteConnection;

/// Around the value: what the person may do, and where the block is.
#[derive(Debug, Clone, Default)]
pub(crate) struct Around {
    /// The person may change the design.
    pub design: bool,
    /// The collection whose design this page is.
    pub template: Option<String>,
}

pub(crate) fn refuse(code: Code, what: impl Into<String>) -> Refusal {
    Refusal::new(code, what)
}

pub(super) fn wrong(name: &str, value: &Value, allowed: impl Into<String>) -> Refusal {
    let shown = match value {
        Value::String(text) => format!("\"{text}\""),
        value => value.to_string(),
    };
    refuse(Code::ValueRefused, say::wrong(name, &shown)).allowed(allowed)
}

pub(super) fn string<'a>(name: &str, value: &'a Value) -> Result<&'a str, Refusal> {
    let text = value.as_str();
    let text = text.ok_or_else(|| wrong(name, value, say::TEXT))?;
    let bad = |c: char| c == '\0' || ('\u{e000}'..='\u{e002}').contains(&c);
    match text.contains(bad) {
        true => Err(refuse(Code::ValueRefused, say::NO_CHARACTER)),
        false => Ok(text),
    }
}

/// Refuse a text that no block can hold, before anybody reads it.
pub(crate) fn fits_block(text: &str) -> Result<(), Refusal> {
    match text.len() > MAX_STRING_LEN {
        true => Err(refuse(Code::ValueRefused, whole::LONG_TEXT).next(whole::LONG_TEXT_NEXT)),
        false => Ok(()),
    }
}

/// The same for a field of an entry, which holds more.
pub(crate) fn fits_field(text: &str) -> Result<(), Refusal> {
    match text.len() > MAX_TEXT {
        true => Err(refuse(Code::ValueRefused, whole::LONG_FIELD)),
        false => Ok(()),
    }
}

/// Ask `fits` about every text in `value`.
pub(crate) fn each_text(
    value: &Value,
    fits: fn(&str) -> Result<(), Refusal>,
) -> Result<(), Refusal> {
    match value {
        Value::String(text) => fits(text),
        Value::Array(all) => all.iter().try_for_each(|one| each_text(one, fits)),
        Value::Object(all) => all.values().try_for_each(|one| each_text(one, fits)),
        _ => Ok(()),
    }
}

/// A short text on one line. Nothing stands for an empty one.
pub(crate) fn line(name: &str, value: &Value) -> Result<String, Refusal> {
    if value.is_null() {
        return Ok(String::new());
    }
    let said = string(name, value)?.trim();
    match said.contains(char::is_control) {
        true => Err(wrong(name, value, say::ONE_LINE)),
        false => Ok(said.to_owned()),
    }
}

/// `value`, or what it stands for when it was sent as text.
fn loosely(value: &Value) -> Value {
    let read = value
        .as_str()
        .and_then(|text| serde_json::from_str(text.trim()).ok());
    read.filter(|read: &Value| read.is_number() || read.is_boolean())
        .unwrap_or_else(|| value.clone())
}

/// The property that is meant when an edit names none.
pub(crate) fn main_prop(kind: &str) -> Option<&'static str> {
    match kind {
        "image" | "logo" | "video" | "audio" => Some("src"),
        "embed" => Some("href"),
        "icon" => Some("icon"),
        "form" => Some("form"),
        "part" => Some("part"),
        kind => blocks::block(kind)?.text.as_deref(),
    }
}

/// Whether an app may set this property.
fn settable(kind: &str, name: &str) -> Option<&'static Prop> {
    let prop = blocks::prop(kind, name)?;
    // The name of a place on the page is part of its links.
    (prop.agent || prop.kind == PropType::Anchor).then_some(prop)
}

pub(crate) fn names_of(kind: &str) -> Vec<&'static str> {
    let block = blocks::block(kind);
    let props = block.into_iter().flat_map(blocks::props);
    props
        .map(|(name, _)| name.as_str())
        .filter(|name| settable(kind, name).is_some())
        .collect()
}

/// The steps that give a block this value. `null` takes it away.
pub(crate) async fn set(
    conn: &mut SqliteConnection,
    names: &mut Names,
    around: &Around,
    node: &Node,
    name: Option<&str>,
    value: &Value,
) -> Result<Vec<Op>, Problem> {
    let kind = node.kind.as_str();
    let own = |code, what| {
        refuse(code, what).allowed(say::names(&names_of(kind), around.design && kind != "part"))
    };
    let Some(name) = name.or_else(|| main_prop(kind)) else {
        return Err(own(Code::UnknownField, say::no_name(kind, "text")).into());
    };
    // `text` is what everybody calls the words of a block.
    let name = match blocks::block(kind).and_then(|block| block.text.as_deref()) {
        Some(text) if name == "text" => text,
        _ => name,
    };
    if let Some(key) = name.strip_prefix("style.") {
        return Ok(vec![style(around, node, key, value)?]);
    }
    if name == "binding" {
        return Ok(vec![binding(names, around, node, value)?]);
    }
    let Some(prop) = settable(kind, name) else {
        return Err(own(Code::UnknownField, say::no_name(kind, name)).into());
    };
    let set = |name: &str, value: Value| Op::Set {
        id: node.id.clone(),
        prop: name.to_owned(),
        value,
    };
    let unset = |name: &str| Op::Unset {
        id: node.id.clone(),
        prop: name.to_owned(),
    };
    if value.is_null() && !prop.required {
        return Ok(match node.props.contains_key(name) {
            true => vec![unset(name)],
            false => Vec::new(),
        });
    }
    let text = blocks::text_prop(kind) == name;
    Ok(match prop.kind {
        PropType::Text if text && blocks::prop(kind, "rich").is_some() => {
            let (said, rich) = formatted(conn, names, node, string(name, value)?).await?;
            let mut ops = vec![set(name, said.into())];
            match (rich, is_rich(node)) {
                (true, false) => ops.push(set("rich", true.into())),
                (false, true) => ops.push(unset("rich")),
                _ => {}
            }
            ops
        }
        PropType::Text if kind == "code" => {
            let said = string(name, value)?;
            // Spaces at the start of a line belong to a program.
            vec![set(name, said.trim_end().trim_start_matches('\n').into())]
        }
        PropType::Fields => vec![set(name, addon::said(conn, names, node, value).await?)],
        PropType::Own => vec![set(name, own::said(conn, names, node, value).await?)],
        PropType::Variant => vec![set(name, own::look(conn, names, node, value).await?.into())],
        PropType::Text => {
            let said = string(name, value)?.trim();
            if said.contains('\n') && name != "text" {
                return Err(wrong(name, value, say::ONE_LINE).into());
            }
            let mut ops = vec![set(name, said.into())];
            // Empty alt text says that the picture is only there to look good.
            if kind == "image" && name == "alt" {
                match (said.is_empty(), node.props.contains_key("decorative")) {
                    (true, _) => ops.push(set("decorative", true.into())),
                    (false, true) => ops.push(unset("decorative")),
                    _ => {}
                }
            }
            ops
        }
        PropType::Url if kind == "embed" => match embed(string(name, value)?)? {
            href if !href.is_empty() => vec![set(name, href.into())],
            _ if node.props.contains_key(name) => vec![unset(name)],
            _ => Vec::new(),
        },
        PropType::Url => match link(conn, names, string(name, value)?).await? {
            href if !href.is_empty() => vec![set(name, href.into())],
            _ if node.props.contains_key(name) => vec![unset(name)],
            _ => Vec::new(),
        },
        PropType::Picture => {
            let wants = match (kind, name) {
                ("video" | "audio", "src") => kind,
                _ => "image",
            };
            let (path, alt) = file(conn, names, name, value, Some(wants)).await?;
            // Whoever brings a file with an empty text says that it is decoration.
            let new = names
                .file_at(&path)
                .is_some_and(|file| file.waits.is_some());
            let decoration = kind == "image" && new && alt.is_empty();
            let mut ops = vec![set(name, path.into())];
            let bare = |name: &str| {
                let said = node.props.get(name).and_then(Value::as_str);
                said.is_none_or(str::is_empty)
            };
            if kind == "image" && bare("alt") && !alt.is_empty() {
                ops.push(set("alt", alt.into()));
            }
            if decoration {
                ops.push(set("decorative", true.into()));
            }
            ops
        }
        PropType::Form | PropType::Part => {
            let (what, all) = match prop.kind {
                PropType::Form => ("form", say::FORM),
                _ => ("part", say::PART),
            };
            let raw = string(name, value)?.trim();
            let tail = raw.rsplit('/').next().unwrap_or(raw);
            let ids = names::with_tail(conn, &names.site, what, tail).await?;
            let [id] = &ids[..] else {
                return Err(wrong(name, value, all).into());
            };
            let id = id.clone();
            names.learn_ids(conn, &[id.clone()].into()).await?;
            vec![set(name, id.into())]
        }
        _ => {
            let value = match prop.kind {
                // Kept as text that looks like a number.
                PropType::Look | PropType::Classes => {
                    let said = string(name, value)?.split_whitespace();
                    said.collect::<Vec<_>>().join(" ").into()
                }
                _ => loosely(value),
            };
            if !prop.accepts(&value) {
                return Err(wrong(name, &value, what_fits(prop, &value)).into());
            }
            vec![set(name, value)]
        }
    })
}

fn what_fits(prop: &Prop, value: &Value) -> String {
    match prop.kind {
        PropType::Addon | PropType::Options => say::ADDON_BLOCK.into(),
        PropType::Flag => say::FLAG.into(),
        PropType::Choice => {
            let options: Vec<&str> = prop.options.iter().map(String::as_str).collect();
            say::options(&options)
        }
        PropType::Icon => {
            let all: Vec<&str> = icons::all().map(|(name, _)| name).collect();
            let want = value.as_str().unwrap_or_default();
            let close = address::closest(want, all.iter().copied(), 8);
            match close.is_empty() {
                true => say::options(&all),
                false => super::say::closest(&close),
            }
        }
        PropType::Level => say::LEVEL.into(),
        PropType::Anchor => say::ANCHOR.into(),
        PropType::Look => say::LOOK.into(),
        PropType::Classes => say::CLASSES.into(),
        PropType::Number | PropType::Length => say::range(prop.min, prop.max),
        _ => say::TEXT.into(),
    }
}

/// Words for a block that can hold formatted ones, and whether these are.
pub(crate) async fn formatted(
    conn: &mut SqliteConnection,
    names: &mut Names,
    node: &Node,
    text: &str,
) -> Result<(String, bool), Problem> {
    fits_block(text)?;
    let form = form_of(&node.kind);
    let old = node_text(node).unwrap_or_default();
    let rich = is_rich(node);
    if !rich {
        // Plain words that look like Markdown were never meant as such, and
        // what takes their place is not either.
        let read = |text: &str| from_markdown(text, "", form, &|_| None);
        let looks = |text: &str| {
            let html = match read(text) {
                // Words about HTML, unless something else is formatted.
                Err(MarkdownError::Html(_)) => read(&text.replace('<', "\\<")),
                read => read,
            };
            html.map_or(true, |html| !is_plain(&html))
        };
        if !text.contains("{{keep") && (looks(&old) || !looks(text)) {
            return Ok((text.trim_end().to_owned(), false));
        }
    }
    let html = rich_text(conn, names, text, if rich { &old } else { "" }, form).await?;
    Ok((html, true))
}

/// Whether rich text says nothing that plain text does not.
fn is_plain(html: &str) -> bool {
    let inner = html
        .strip_prefix("<p>")
        .and_then(|rest| rest.strip_suffix("</p>"))
        .unwrap_or(html);
    !inner.contains('<')
}

/// Markdown as rich text that may be stored in the place of `old`.
pub(crate) async fn rich_text(
    conn: &mut SqliteConnection,
    names: &mut Names,
    text: &str,
    old: &str,
    form: Form,
) -> Result<String, Problem> {
    names.learn(conn, old).await?;
    names.learn(conn, text).await?;
    let find = |address: &str| {
        let file = names.named(address)?;
        Some(Picture {
            src: file.path.clone(),
            size: file.size,
        })
    };
    let refused = match from_markdown(text, old, form, &find) {
        Ok(html) => return led(conn, names, html, old).await,
        Err(error) => error,
    };
    Err(match refused {
        MarkdownError::Lost(what) => refuse(Code::WouldLose, say::lost(&what))
            .allowed(say::KEPT)
            .next(say::KEPT_NEXT),
        MarkdownError::UnknownKeep(what) => {
            refuse(Code::ValueRefused, say::no_keep(&what)).next(say::NO_KEEP)
        }
        MarkdownError::KeepInLine(what) => {
            refuse(Code::ValueRefused, say::keep_in_line(&what)).allowed(say::KEPT)
        }
        MarkdownError::Picture(what) => refuse(Code::ValueRefused, say::picture(&what))
            .allowed(say::PICTURE)
            .next(say::ADD_MEDIA),
        MarkdownError::Link(what) => {
            refuse(Code::ValueRefused, say::bad_link(&what)).allowed(say::LINK)
        }
        MarkdownError::Html(what) => {
            refuse(Code::ValueRefused, say::html(&what)).allowed(say::NO_HTML)
        }
        MarkdownError::Lines => refuse(Code::ValueRefused, say::ONE_LINE),
    }
    .into())
}

/// Addresses of links in rich text.
pub(super) fn hrefs_in(html: &str) -> impl Iterator<Item = &str> {
    let after = html.split("<a href=\"").skip(1);
    after.filter_map(|rest| rest.split_once('"').map(|(href, _)| href))
}

/// Links to entries lead to their pages, as they do on a button.
async fn led(
    conn: &mut SqliteConnection,
    names: &mut Names,
    mut html: String,
    old: &str,
) -> Result<String, Problem> {
    let known: Vec<&str> = hrefs_in(old).collect();
    let named =
        |href: &&str| !href.starts_with(['/', '#']) && !href.contains(':') && href.contains('/');
    let mut entries: Vec<String> = hrefs_in(&html)
        .filter(|href| named(href) && !known.contains(href))
        .map(str::to_owned)
        .collect();
    entries.sort();
    entries.dedup();
    for entry in entries {
        let path = Box::pin(link(conn, names, &entry)).await?;
        let to = |href: &str| format!("<a href=\"{href}\"");
        html = html.replace(&to(&entry), &to(&path));
    }
    Ok(html)
}

/// An address that looks like another one to whoever reads it.
fn unseen(href: &str) -> Refusal {
    refuse(Code::ValueRefused, say::unseen(&quoted(href))).allowed(say::LINK)
}

/// The address of something from another site, as it is stored. A place, or any
/// link to one in Google Maps, becomes a map of it, as for people in the editor.
/// What visitors would not see is refused: the page would only have a hole.
fn embed(raw: &str) -> Result<String, Refusal> {
    let raw = raw.trim();
    if has_unseen(raw) {
        return Err(unseen(raw));
    }
    if raw.is_empty() || gesso_render::parse_embed(raw).is_some() {
        return Ok(raw.to_owned());
    }
    let map = |place: &str| {
        let asked = [("q", place.trim()), ("output", "embed")];
        let map = url::Url::parse_with_params("https://maps.google.com/maps", asked).ok()?;
        Some(map.to_string()).filter(|map| gesso_render::parse_embed(map).is_some())
    };
    let found = match url::Url::parse(raw) {
        Ok(url) => place_in(&url).and_then(|place| map(&place)),
        // An address without its https://, or one of this site.
        Err(_) if !raw.contains(char::is_whitespace) && raw.contains(['/', '.', '#']) => None,
        Err(_) => map(raw),
    };
    found.ok_or_else(|| wrong("href", &json!(raw), say::EMBED))
}

/// The place that somebody looked at in Google Maps.
fn place_in(url: &url::Url) -> Option<String> {
    let host = url.host_str()?.trim_start_matches("www.");
    let mut path = url.path_segments()?.peekable();
    let maps = path.next_if_eq(&"maps").is_some() || host.starts_with("maps.");
    if !maps || !host.trim_start_matches("maps.").starts_with("google.") {
        return None;
    }
    let asked = url.query_pairs();
    let mut asked = asked.filter(|(key, _)| matches!(&**key, "q" | "query"));
    if let Some((_, place)) = asked.next() {
        return Some(place.into_owned());
    }
    path.next_if(|kind| matches!(*kind, "place" | "search"))?;
    // Written as in a form: a plus is a space.
    let mut place = url::form_urlencoded::parse(path.next()?.as_bytes());
    place.next().map(|(place, _)| place.into_owned())
}

/// Where a link leads, as it is stored.
pub(crate) async fn link(
    conn: &mut SqliteConnection,
    names: &mut Names,
    raw: &str,
) -> Result<String, Problem> {
    let raw = raw.trim();
    let refused = || wrong("href", &json!(raw), say::LINK);
    if raw.is_empty() {
        return Ok(String::new());
    }
    if raw.starts_with("//") || raw.contains(char::is_whitespace) {
        return Err(refused().into());
    }
    if has_unseen(raw) {
        return Err(unseen(raw).into());
    }
    if raw.starts_with("media/") || raw.starts_with("/media/") {
        return Ok(file(conn, names, "href", &json!(raw), None).await?.0);
    }
    let named = !raw.starts_with(['/', '#']) && !raw.contains(':') && raw.contains('/');
    if named {
        let parsed = address::parse(raw);
        if let Thing::Doc(target) = address::find(conn, names, parsed.thing).await? {
            let Some(mut path) = address::link_to(conn, &target).await? else {
                let what = say::no_page(parsed.thing);
                return Err(refuse(Code::ValueRefused, what).allowed(say::LINK).into());
            };
            if let Some(part) = parsed.part {
                path = format!("{path}#{part}");
            }
            return Ok(path);
        }
    }
    match looks_like_href(raw) {
        true => Ok(raw.to_owned()),
        false => Err(refused().into()),
    }
}

/// Links in `ops` to pages of this site that are not there: a mistake, or a
/// page that comes later.
pub(crate) async fn dead_links(
    conn: &mut SqliteConnection,
    names: &Names,
    ops: &[Op],
) -> Result<Vec<String>, Problem> {
    fn hrefs(node: &Node, out: &mut Vec<String>) {
        for (prop, value) in &node.props {
            said(prop, value, out);
        }
        node.children.iter().for_each(|child| hrefs(child, out));
    }
    fn said(prop: &str, value: &Value, out: &mut Vec<String>) {
        match value {
            Value::String(href) if prop == "href" => out.push(href.to_owned()),
            Value::String(html) => out.extend(hrefs_in(html).map(str::to_owned)),
            Value::Array(all) => all.iter().for_each(|value| said("", value, out)),
            // What a page says of its own in a shared part or a block of an add-on.
            Value::Object(all) => all.iter().for_each(|(prop, value)| said(prop, value, out)),
            _ => {}
        }
    }
    let mut all = Vec::new();
    for op in ops {
        match op {
            Op::Set { prop, value, .. } => said(prop, value, &mut all),
            Op::Insert { node, .. } => hrefs(node, &mut all),
            _ => {}
        }
    }
    all.retain(|href| href.starts_with('/') && !href.starts_with("/media/"));
    all.sort();
    all.dedup();
    let mut out = Vec::new();
    for href in all {
        let path = href.split(['#', '?']).next().unwrap_or_default();
        let path = path.trim_matches('/');
        let there = gesso_db::addresses::at(conn, &names.site, path)
            .await?
            .is_some()
            || leads_on(conn, &names.site, path).await?;
        if !there {
            out.push(say::dead_link(&href));
        }
    }
    Ok(out)
}

async fn leads_on(conn: &mut SqliteConnection, site: &str, path: &str) -> Result<bool, DbError> {
    let sql = "SELECT EXISTS (SELECT 1 FROM redirects WHERE site_id = ? AND source = ?)";
    let found = sqlx::query_scalar(sql).bind(site).bind(path);
    Ok(found.fetch_one(conn).await?)
}

/// The path of a file of the library, and its alt text.
pub(crate) async fn file(
    conn: &mut SqliteConnection,
    names: &mut Names,
    name: &str,
    value: &Value,
    wants: Option<&str>,
) -> Result<(String, String), Problem> {
    let raw = string(name, value)?;
    names.learn(conn, raw).await?;
    let Some(file) = names.named(raw) else {
        return Err(wrong(name, value, say::PICTURE).next(say::ADD_MEDIA).into());
    };
    if wants.is_some_and(|kind| kind != file.kind) {
        let what = say::wrong_file(&file.address, &file.kind);
        return Err(refuse(Code::ValueRefused, what).next(say::ADD_MEDIA).into());
    }
    // It would never arrive in another change than the one that brings it.
    if let Some(set) = file
        .waits
        .as_ref()
        .filter(|set| Some(*set) != names.change.as_ref())
    {
        let what = say::other_change(&file.address);
        let next = say::other_change_next(set);
        return Err(refuse(Code::ValueRefused, what).next(next).into());
    }
    Ok((file.path.clone(), file.alt.clone()))
}

fn style(around: &Around, node: &Node, key: &str, value: &Value) -> Result<Op, Refusal> {
    let known = normalize_style_key(key);
    let agent = |key: &String| style_prop(Key::split(key).prop).is_some_and(|prop| prop.agent);
    let Some(key) = known.filter(agent) else {
        // The property is right, and what stands before it is not.
        let prop = key.rsplit(':').next().unwrap_or_default();
        if prop != key && style_prop(prop).is_some_and(|prop| prop.agent) {
            return Err(refuse(Code::UnknownField, say::no_style(key)).allowed(moments(prop)));
        }
        let all = style_props().filter(|(_, prop)| prop.agent);
        let all: Vec<&str> = all.map(|(name, _)| name).collect();
        let close = address::closest(key, all.iter().copied(), 6);
        return Err(refuse(Code::UnknownField, say::no_style(key)).allowed(
            match close.is_empty() {
                true => say::options(&all),
                false => super::say::closest(&close),
            },
        ));
    };
    if !around.design || !blocks::block(&node.kind).is_some_and(|block| block.styled) {
        return Err(
            refuse(Code::NeedsDesign, say::design(&format!("style.{key}")))
                .allowed(say::DESIGN)
                .next(say::DESIGN_NEXT),
        );
    }
    let block = blocks::block(&node.kind);
    if let Some(state) = Key::split(&key).when() {
        if !block.is_some_and(|block| block.has_state(state)) {
            let what = say::no_state(&node.kind, &state.id);
            let there = css::states().iter().filter(|one| !one.is_enter());
            let there = there.filter(|one| block.is_some_and(|block| block.has_state(one)));
            let there: Vec<&str> = there.map(|one| one.id.as_str()).collect();
            return Err(refuse(Code::UnknownField, what).allowed(say::states(&there)));
        }
    }
    let id = node.id.clone();
    let text = match value {
        Value::Null => return Ok(Op::UnsetStyle { id, prop: key }),
        Value::Number(number) => number.to_string(),
        value => string(&key, value)?.trim().to_owned(),
    };
    if sanitize_style(&key, &text).is_none() {
        return Err(wrong(&format!("style.{key}"), value, say::STYLE));
    }
    Ok(Op::SetStyle {
        id,
        prop: key,
        value: text.into(),
    })
}

/// When this style can be another one.
fn moments(prop: &str) -> String {
    let takes = |state: &&css::State| {
        let key = format!("{}:{prop}", state.id);
        normalize_style_key(&key).is_some()
    };
    let (enter, states): (Vec<_>, Vec<_>) = css::states()
        .iter()
        .filter(takes)
        .partition(|one| one.is_enter());
    let states: Vec<&str> = states.iter().map(|one| one.id.as_str()).collect();
    say::moments(prop, &states, !enter.is_empty())
}

/// A binding must name a collection of this site and fields it has: a wrong
/// guess would publish as an empty list.
fn binding(names: &Names, around: &Around, node: &Node, value: &Value) -> Result<Op, Refusal> {
    let id = node.id.clone();
    if value.is_null() {
        return Ok(Op::SetBinding { id, binding: None });
    }
    let read = serde_json::from_value::<Binding>(value.clone());
    let read = read.map_err(|_| wrong("binding", value, say::BINDING))?;
    let shape = match node.kind.as_str() {
        "collection-list" => read.href.is_none(),
        "button" | "link" => read.field.is_some() || read.prop("href").is_some(),
        "image" => read.href.is_none() && (read.field.is_some() || read.prop("src").is_some()),
        "heading" | "text" => read.href.is_none() && read.field.is_some(),
        _ => return Err(refuse(Code::UnknownField, say::NO_BINDING)),
    };
    if !shape || read.validate().is_err() {
        return Err(wrong("binding", value, say::BINDING));
    }
    let template = around.template.as_deref();
    let checked = names.schema.check(&node.kind, &read, template);
    checked.map_err(|why| wrong("binding", value, why))?;
    Ok(Op::SetBinding {
        id,
        binding: Some(read),
    })
}

/// What one field of an entry takes: its key, its kind and its options.
#[derive(Clone, Copy)]
pub(crate) struct Slot<'a> {
    pub key: &'a str,
    pub kind: FieldType,
    pub options: &'a FieldOptions,
}

/// A value for a field of an entry, as it is stored. `old` is what is there.
pub(crate) fn field<'a>(
    conn: &'a mut SqliteConnection,
    names: &'a mut Names,
    slot: Slot<'a>,
    value: &'a Value,
    old: &'a Value,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Value, Problem>> + Send + 'a>> {
    use FieldType as T;
    let Slot { key, kind, options } = slot;
    Box::pin(async move {
        Ok(match kind {
            T::Text | T::LongText | T::Email | T::Color | T::Date | T::DateTime => {
                json!(string(key, value)?.trim_end())
            }
            T::RichText => {
                let old = old.as_str().unwrap_or_default();
                json!(rich_text(conn, names, string(key, value)?, old, Form::Text).await?)
            }
            T::Url => json!(link(conn, names, string(key, value)?).await?),
            T::Number | T::Bool => loosely(value),
            T::Image | T::File => {
                let wants = (kind == T::Image).then_some("image");
                json!(media_id(conn, names, key, value, wants).await?)
            }
            T::Gallery => {
                let mut out = Vec::new();
                for value in many(value) {
                    out.push(media_id(conn, names, key, value, Some("image")).await?);
                }
                json!(out)
            }
            T::Reference => json!(reference(conn, names, options, value).await?),
            T::MultiRef => {
                let mut out = Vec::new();
                for value in many(value) {
                    out.push(reference(conn, names, options, value).await?);
                }
                json!(out)
            }
            T::Select if options.multiple => json!(many(value)),
            T::Repeater => {
                let mut rows = Vec::new();
                for (at, row) in many(value).iter().enumerate() {
                    let Some(row) = row.as_object() else {
                        return Err(wrong(key, value, say::TEXT).into());
                    };
                    let mut out = Map::new();
                    for (name, value) in row {
                        let sub = options.fields.iter().find(|sub| sub.key == *name);
                        let Some(sub) = sub else {
                            let known: Vec<&str> =
                                options.fields.iter().map(|sub| sub.key.as_str()).collect();
                            let what = say::no_name(&format!("row of {key}"), name);
                            return Err(refuse(Code::UnknownField, what)
                                .allowed(say::names(&known, false))
                                .into());
                        };
                        let slot = Slot {
                            key: &sub.key,
                            kind: sub.field_type,
                            options: &sub.options,
                        };
                        let old = &old[at][name];
                        out.insert(
                            name.clone(),
                            field(&mut *conn, &mut *names, slot, value, old).await?,
                        );
                    }
                    rows.push(Value::Object(out));
                }
                json!(rows)
            }
            T::Select | T::Json => value.clone(),
        })
    })
}

/// A list, or the one thing that was sent in place of a list.
fn many(value: &Value) -> &[Value] {
    match value {
        Value::Array(list) => list,
        value => std::slice::from_ref(value),
    }
}

async fn media_id(
    conn: &mut SqliteConnection,
    names: &mut Names,
    key: &str,
    value: &Value,
    wants: Option<&str>,
) -> Result<String, Problem> {
    let (path, _) = file(conn, names, key, value, wants).await?;
    Ok(names
        .file_at(&path)
        .map_or(path.clone(), |file| file.id.clone()))
}

async fn reference(
    conn: &mut SqliteConnection,
    names: &mut Names,
    options: &FieldOptions,
    value: &Value,
) -> Result<String, Problem> {
    let raw = string("reference", value)?.trim();
    let of = options.collection.as_deref();
    let shape = names.schema.collections.iter().find(|shape| {
        of == Some(shape.collection.id.as_str()) || of == Some(shape.collection.slug.as_str())
    });
    // `ana` is clear when the field can only lead to authors.
    let full = match shape {
        Some(shape) if !raw.contains('/') => format!("{}/{raw}", shape.collection.slug),
        _ => raw.to_owned(),
    };
    let Thing::Doc(target) = address::find(conn, names, &full).await? else {
        return Err(wrong("reference", value, say::PICTURE).into());
    };
    names.learn_ids(conn, &[target.id.clone()].into()).await?;
    Ok(target.id)
}

/// What the collection says about a value.
pub(crate) fn problem(problem: &FieldProblem) -> Refusal {
    let what = format!("{}: {}", problem.field, problem.message);
    refuse(Code::ValueRefused, what)
}

pub(crate) fn field_text(kind: FieldType, value: &Value, names: &Names) -> Option<String> {
    let text = value.as_str()?;
    match kind {
        FieldType::RichText => Some(markdown(text, Form::Text, names)),
        FieldType::Text | FieldType::LongText => Some(text.to_owned()),
        _ => None,
    }
}
