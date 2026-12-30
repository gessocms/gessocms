//! The tools that suggest: `create_content`, `edit_content`, `undo_change`, and
//! `publish_change` for what a person has kept.
//!
//! What they do is in [`crate::suggest`]. Here is one transaction for each
//! call, a line in the activity list, and the answer.

use super::tools::{told, Answer, Call, Code, Problem, Refusal, Tool};
use super::words::done as say;
use crate::http::AppState;
use crate::notify::readable;
use crate::suggest::change::{self, Done, Edits, New};
use crate::suggest::decide::{self, Which};
use crate::suggest::outline::quoted;
use crate::suggest::read;
use crate::suggest::say::edit::which;
use crate::suggest::say::{site, whole};
use crate::suggest::site as whole_site;
use crate::suggest::value;
use gesso_core::content::value::ms_from_utc;
use gesso_db::change_sets::{ChangeSet, State};
use gesso_db::connections::Level;
use gesso_db::{change_sets, sites, standing, DbError};
use serde::Deserialize;
use serde_json::{json, Map, Value};

pub(super) const CREATE: Tool = Tool {
    name: "create_content",
    told,
    level: Level::Suggest,
    needs: &[],
    run: |call| Box::pin(create(call)),
};

pub(super) const EDIT: Tool = Tool {
    name: "edit_content",
    told,
    level: Level::Suggest,
    needs: &[],
    run: |call| Box::pin(edit(call)),
};

pub(super) const SITE: Tool = Tool {
    name: "edit_site",
    told,
    level: Level::Suggest,
    needs: &[],
    run: |call| Box::pin(edit_site(call)),
};

pub(super) const UNDO: Tool = Tool {
    name: "undo_change",
    told,
    level: Level::Suggest,
    needs: &[],
    run: |call| Box::pin(undo(call)),
};

pub(super) const PUBLISH: Tool = Tool {
    name: "publish_change",
    told,
    level: Level::Publish,
    needs: &[],
    run: |call| Box::pin(publish(call)),
};

/// A change in a few words for programs. Everything else is in the text.
pub(super) fn facts(
    state: &AppState,
    set: &ChangeSet,
    edits: usize,
    problems: usize,
) -> Map<String, Value> {
    let facts = json!({
        "change": set.id,
        "state": whole::state(set.state),
        "review": change::link(state, &set.id),
        "edits": edits,
        "problems": problems,
    });
    match facts {
        Value::Object(facts) => facts,
        _ => Map::new(),
    }
}

/// The answer to a call that suggested something.
pub(super) fn suggested(state: &AppState, done: &Done) -> Answer {
    let mut answer = Answer::text(done.text(&change::link(state, &done.set.id)));
    answer.data = Some(facts(state, &done.set, done.edits, done.notes.len()));
    answer
}

/// `/pricing, posts/my-post and 3 more`, for the activity list.
pub(super) fn places(done: &Done) -> String {
    const NAMED: usize = 3;
    let docs = done.docs.iter().map(|doc| doc.address.as_str());
    let files = done.files.iter().filter_map(|line| line.split(' ').next());
    let site = (!done.site.is_empty()).then_some(site::SITE);
    let all: Vec<&str> = docs.chain(files).chain(site).collect();
    let rest = all.len().saturating_sub(NAMED);
    let mut named = all[..all.len().min(NAMED)].join(", ");
    if rest > 0 {
        named.push_str(&format!(" and {rest} more"));
    }
    format!("{}: {named}", done.set.id)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Create {
    kind: String,
    title: String,
    slug: Option<String>,
    fields: Option<Map<String, Value>>,
    blocks: Option<Vec<Value>>,
    description: Option<String>,
    translation_of: Option<String>,
    language: Option<String>,
    change: Option<String>,
}

/// Whether each text of an edit can be stored at all. Asked before the call
/// begins: reading a long one takes a while, and nobody else can save during it.
fn short_enough(edit: &Map<String, Value>) -> Result<(), Refusal> {
    edit.iter()
        .try_for_each(|(name, value)| match name.as_str() {
            "blocks" => value::each_text(value, value::fits_block),
            _ => value::each_text(value, value::fits_field),
        })
}

async fn create(call: Call<'_>) -> Result<Answer, Problem> {
    let args: Create = call.args()?;
    for text in [&args.title].into_iter().chain(&args.description) {
        value::fits_field(text)?;
    }
    for value in args.fields.iter().flat_map(Map::values) {
        value::each_text(value, value::fits_field)?;
    }
    for block in args.blocks.iter().flatten() {
        value::each_text(block, value::fits_block)?;
    }
    let (caller, state) = (call.caller, call.state);
    let mut tx = caller.begin(state).await?;
    let new = New {
        kind: &args.kind,
        title: &args.title,
        slug: args.slug.as_deref(),
        description: args.description.as_deref(),
        fields: args.fields.as_ref(),
        blocks: args.blocks.as_deref(),
        note: None,
        change: args.change.as_deref(),
        translation_of: args.translation_of.as_deref(),
        language: args.language.as_deref(),
    };
    let done = change::create(&mut tx, state, &caller.site, caller.who(), new).await?;
    let detail = places(&done);
    caller
        .audit(&mut tx, "change.suggest", Some(&done.set.id), &detail)
        .await?;
    tx.commit().await?;
    crate::webhooks::wake(state);
    Ok(suggested(state, &done))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    edits: Vec<Value>,
    note: String,
    rev: Option<Map<String, Value>>,
    change: Option<String>,
}

async fn edit(call: Call<'_>) -> Result<Answer, Problem> {
    let args: Edit = call.args()?;
    for (at, edit) in args.edits.iter().enumerate() {
        let fits = edit.as_object().map_or(Ok(()), short_enough);
        fits.map_err(|refusal| refusal.before(&which(at + 1, args.edits.len())))?;
    }
    let (caller, state) = (call.caller, call.state);
    let mut tx = caller.begin(state).await?;
    let ask = Edits {
        edits: &args.edits,
        rev: args.rev.as_ref(),
        note: &args.note,
        change: args.change.as_deref(),
        most: caller.limits.edits,
    };
    let done = change::edit(&mut tx, &caller.site, caller.who(), ask).await?;
    let detail = places(&done);
    caller
        .audit(&mut tx, "change.suggest", Some(&done.set.id), &detail)
        .await?;
    tx.commit().await?;
    // A draft that the change made is written at once.
    crate::webhooks::wake(state);
    Ok(suggested(state, &done))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditSite {
    menu: Option<Vec<whole_site::Entry>>,
    design: Option<Map<String, Value>>,
    redirects: Option<Vec<whole_site::Lead>>,
    note: String,
    change: Option<String>,
}

async fn edit_site(call: Call<'_>) -> Result<Answer, Problem> {
    let args: EditSite = call.args()?;
    let (caller, state) = (call.caller, call.state);
    let mut tx = caller.begin(state).await?;
    let ask = whole_site::Ask {
        menu: args.menu.as_deref(),
        design: args.design.as_ref(),
        redirects: args.redirects.as_deref(),
        note: &args.note,
        change: args.change.as_deref(),
    };
    let done = whole_site::edit(&mut tx, &caller.site, caller.who(), ask).await?;
    let detail = places(&done);
    caller
        .audit(&mut tx, "change.suggest", Some(&done.set.id), &detail)
        .await?;
    tx.commit().await?;
    Ok(suggested(state, &done))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Undo {
    change: String,
}

async fn undo(call: Call<'_>) -> Result<Answer, Problem> {
    let args: Undo = call.args()?;
    let (caller, state) = (call.caller, call.state);
    let mut tx = caller.begin(state).await?;
    let set = change::own(&mut tx, &caller.site, caller.who(), &args.change).await?;
    if set.state != State::Open {
        let what = say::decided(&set.id, whole::state(set.state));
        return Err(Refusal::new(Code::ValueRefused, what)
            .next(say::REVERSE)
            .into());
    }
    let by = (Some(&*caller.user.0.user_id), caller.ip.as_deref());
    let back = decide::take_back(&mut tx, state, by, &set, Which::All).await?;
    let set = change_sets::get_in(&mut tx, &caller.site, &set.id).await?;
    let set = set.ok_or(DbError::NotFound)?;
    caller
        .audit(&mut tx, "change.undo", Some(&set.id), "")
        .await?;
    tx.commit().await?;
    crate::webhooks::wake(state);
    let mut text = say::taken_back(&set.id, &back);
    if matches!(set.state, State::Kept | State::PartlyKept) {
        text = format!("{text}\n{}", say::part_kept(&set.id));
    }
    let mut answer = Answer::text(text);
    answer.data = Some(facts(state, &set, 0, 0));
    Ok(answer)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Publish {
    change: String,
    when: Option<String>,
}

async fn publish(call: Call<'_>) -> Result<Answer, Problem> {
    let args: Publish = call.args()?;
    let (caller, state) = (call.caller, call.state);
    let due = match args.when.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(when) => {
            let due = ms_from_utc(when).filter(|due| *due > gesso_db::now_ms());
            let refusal = Refusal::new(Code::ValueRefused, say::WHEN)
                .allowed(say::WHEN_ALLOWED)
                .next(say::WHEN_NEXT);
            Some(due.ok_or(refusal)?)
        }
    };
    let mut tx = caller.begin(state).await?;
    let set = change::own(&mut tx, &caller.site, caller.who(), &args.change).await?;
    let (published, after) = decide::publish(&mut tx, state, caller.who(), &set, due).await?;
    let set = change_sets::get_in(&mut tx, &caller.site, &set.id).await?;
    let set = set.ok_or(DbError::NotFound)?;
    let zone = sites::zone_in(&mut tx, &caller.site).await?;
    // An entry can name a later day, and waits for it.
    let mut states = Vec::new();
    for target in &published.targets {
        let standing = standing::of(&mut tx, target).await?.unwrap_or_default();
        states.push(read::state(&standing, &zone));
    }
    tx.commit().await?;
    after.run(state).await;
    let mut text = match published.due {
        None => say::online(&set.id),
        Some(due) => say::planned(&set.id, &readable(&gesso_db::schedules::moment(due), &zone)),
    };
    for ((address, title), state) in published.docs.iter().zip(&states) {
        text.push_str(&format!("\n{address}  {}  {state}", quoted(title)));
    }
    let mut answer = Answer::text(text);
    answer.data = Some(facts(state, &set, published.docs.len(), 0));
    Ok(answer)
}
