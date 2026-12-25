//! Translations as suggestions: a copy of a page or an entry in another
//! language, which an app then fills with [`super::change::edit`].

use super::address::{self, Thing};
use super::change::{take, translated, Done, New, Who};
use super::names::Names;
use super::refs::Refs;
use super::refusal::{Code, Problem};
use super::say::translate as say;
use super::value::{self, refuse, Slot};
use crate::content::languages::{self, Said, Start, Text, Texts};
use crate::http::wire::Fail;
use crate::http::AppState;
use gesso_core::content::Target;
use gesso_core::languages::{state, Languages, State as Worth};
use gesso_db::targets::Doc;
use gesso_db::{change_sets, translations, DbError};
use serde_json::Value;
use sqlx::SqliteConnection;

/// Places in one line about a translation.
const PLACES: usize = 40;

/// The language that a call names, as the site spells it.
pub(crate) fn language<'a>(all: &'a Languages, asked: Option<&str>) -> Result<&'a str, Problem> {
    let known: Vec<&str> = all.all().collect();
    if !all.several() {
        return Err(refuse(Code::ValueRefused, say::ONE_LANGUAGE)
            .next(say::ADD_LANGUAGE)
            .into());
    }
    let Some(asked) = asked.map(str::trim).filter(|asked| !asked.is_empty()) else {
        return Err(refuse(Code::ValueRefused, say::WHICH_LANGUAGE)
            .allowed(say::languages(&known))
            .into());
    };
    let found = all.find(asked).ok_or_else(|| {
        refuse(Code::ValueRefused, say::no_language(asked)).allowed(say::languages(&known))
    });
    Ok(found?)
}

/// Make the translation of what is at `of`, with the title, the description and
/// the fields of the call. Everything else says what the original says.
pub(crate) async fn create(
    conn: &mut SqliteConnection,
    state: &AppState,
    site: &str,
    who: Who<'_>,
    of: &str,
    (new, title, description): (New<'_>, &str, String),
) -> Result<Done, Problem> {
    let all = translations::languages_in(conn, site).await?;
    let lang = language(&all, new.language)?.to_owned();
    if new.blocks.is_some() {
        return Err(refuse(Code::UnknownField, say::NO_BLOCKS)
            .next(say::FILL_IT)
            .into());
    }
    let mut names = Names::load(conn, site).await?;
    let target = match address::find(conn, &mut names, address::parse(of).thing).await? {
        Thing::Doc(target) => target,
        Thing::File(_) => return Err(refuse(Code::ValueRefused, say::NO_FILE).into()),
    };
    let original = Text::read(conn, &target).await?.ok_or(DbError::NotFound)?;
    let kind = new.kind.trim().trim_matches('/');
    let own_kind = original.collection.as_ref().map(|c| c.slug.as_str());
    if kind != own_kind.unwrap_or("page") {
        let what = say::other_kind(of.trim(), own_kind.unwrap_or("page"));
        return Err(refuse(Code::UnknownKind, what).into());
    }
    let units = original.units();
    let has = |key: &str| units.iter().any(|unit| unit.key == key);
    let mut texts = Texts::new();
    let mut notes = Vec::new();
    let mut say_at = |key: &str, text: String| {
        let said = Said { text, seen: None };
        texts.insert(key.to_owned(), said);
    };
    let title_key = match &original.collection {
        Some(collection) => collection.title_field.as_deref().unwrap_or_default(),
        None => languages::TITLE,
    };
    if has(title_key) {
        say_at(title_key, title.to_owned());
    }
    if !description.is_empty() {
        match has("$seo.description") {
            true => say_at("$seo.description", description),
            false => notes.push(say::NO_DESCRIPTION.to_owned()),
        }
    }
    let shapes = names.schema.collections.clone();
    for (name, value) in new.fields.into_iter().flatten() {
        let shape = original.collection.as_ref();
        let shape = shape.and_then(|own| shapes.iter().find(|s| s.collection.id == own.id));
        let key = match name.as_str() {
            "title" if !title_key.is_empty() => title_key,
            name => name,
        };
        let field = shape.and_then(|shape| shape.field(key));
        let Some(field) = field.filter(|_| has(key)) else {
            let what = say::no_text(name);
            return Err(refuse(Code::UnknownField, what).next(say::FILL_IT).into());
        };
        let slot = Slot {
            key: &field.key,
            kind: field.field_type,
            options: &field.options,
        };
        let value = value::field(conn, &mut names, slot, value, &Value::Null).await?;
        if let Value::String(text) = value {
            say_at(key, text);
        }
    }
    let default = say::note(&original.title(), all.name(&lang).as_str());
    let note = new.note.filter(|note| !note.trim().is_empty());
    let note = note.or(new.change.is_none().then_some(default.as_str()));
    let set = take(conn, site, who, new.change, note).await?;
    let start = Start {
        slug: new.slug.map(str::to_owned),
        texts,
    };
    let made = languages::start_in(conn, state, who.actor(), &target, &lang, &start).await;
    let made = made.map_err(refused)?;
    change_sets::made_in(conn, &set.id, &made, (who.id(), who.app)).await?;
    let mut names = names.of(who.connection, Some(&set.id));
    let mut done = translated(conn, &mut names, set, &made).await?;
    done.notes = notes;
    Ok(done)
}

/// What the editor says about it, for an app.
fn refused(error: Fail) -> Problem {
    match error {
        Fail::Field { message, .. } => refuse(Code::ValueRefused, message).into(),
        Fail::Body(_, body) => {
            let message = body["message"].as_str().unwrap_or(say::REFUSED);
            refuse(Code::ValueRefused, message).into()
        }
        Fail::Api(error) => match error.body() {
            (status, body) if status.is_client_error() => {
                let message = body["message"].as_str().unwrap_or(say::REFUSED);
                refuse(Code::ValueRefused, message).into()
            }
            _ => DbError::Conflict.into(),
        },
    }
}

/// The language of a page or an entry, and what there is of it in the others.
/// `None` on a site with one language.
pub(crate) async fn about(
    conn: &mut SqliteConnection,
    all: &Languages,
    target: &Target,
    doc: &Doc,
) -> Result<Option<(String, Vec<String>)>, DbError> {
    if !all.several() {
        return Ok(None);
    }
    let group = translations::group_in(conn, &target.id).await?;
    let link = group.iter().find(|one| one.target.id == target.id);
    let lang = match (link, doc) {
        (Some(link), _) => link.lang.clone(),
        (None, Doc::Page(page)) => all.at(&page.slug).to_owned(),
        (None, Doc::Item { item, .. }) => all.of_item(&item.slug).to_owned(),
    };
    let mut lines = Vec::new();
    if let Some(original) = link.and_then(|link| link.original.as_deref()) {
        let target = Target {
            kind: target.kind,
            id: original.to_owned(),
        };
        if let Some(text) = Text::read(conn, &target).await? {
            let at = address::of(conn, &text.doc).await?;
            let own = Text::read(conn, &doc.target()).await?;
            let own = own.map(|own| Text {
                doc: doc.clone(),
                ..own
            });
            lines.push(match (own, link) {
                (Some(own), Some(link)) => standing(&at, &text, &own, &link.seen),
                _ => say::translation_of(&at),
            });
        }
        return Ok(Some((lang, lines)));
    }
    let mut there = Vec::new();
    let mut missing = Vec::new();
    for other in all.all().filter(|other| *other != lang) {
        let own = group.iter().find(|one| one.lang == other);
        let own = match own {
            Some(own) => Doc::get_in(conn, &own.target).await?,
            None => None,
        };
        match own {
            Some(own) => there.push(format!("{other} {}", address::of(conn, &own).await?)),
            None => missing.push(other),
        }
    }
    lines.push(say::translations(&there, &missing));
    Ok(Some((lang, lines)))
}

/// What of `own` is not translated, and what is from before the original
/// changed.
fn standing(at: &str, original: &Text, own: &Text, seen: &gesso_core::languages::Seen) -> String {
    let node = own.doc.node();
    let refs = Refs::of(&node);
    let (mut missing, mut outdated) = (Vec::new(), Vec::new());
    for unit in original.units() {
        let place = match unit.key.strip_prefix('$') {
            Some("title") => "#title".to_owned(),
            Some(setting) => format!("#{}", setting.trim_start_matches("seo.")),
            None if unit.kind == "field" => format!("#{}", unit.key),
            None => {
                let block = unit.key.split('.').next().unwrap_or_default();
                format!("#{}", refs.short(block))
            }
        };
        let list = match state(&unit, own.say(&node, &unit.key), seen.get(&unit.key)) {
            Worth::Missing => &mut missing,
            Worth::Outdated => &mut outdated,
            Worth::Done => continue,
        };
        if list.last() != Some(&place) {
            list.push(place);
        }
    }
    let mut out = say::translation_of(at);
    for (list, what) in [(missing, say::MISSING), (outdated, say::OUTDATED)] {
        if list.is_empty() {
            continue;
        }
        let rest = list.len().saturating_sub(PLACES);
        let named = list[..list.len().min(PLACES)].join(" ");
        out.push_str(&format!("\n{what} {named}"));
        if rest > 0 {
            out.push_str(&say::and_more(rest));
        }
    }
    out
}

/// The other languages that something in the main one is not in.
pub(crate) async fn missing(
    conn: &mut SqliteConnection,
    all: &Languages,
    target: &Target,
) -> Result<String, DbError> {
    let group = translations::group_in(conn, &target.id).await?;
    let missing = all.more().iter();
    let missing = missing.filter(|lang| !group.iter().any(|one| one.lang == **lang));
    let missing: Vec<&str> = missing.map(String::as_str).collect();
    Ok(say::not_in(&missing))
}
