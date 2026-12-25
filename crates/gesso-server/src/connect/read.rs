//! The tools that look: `find_content`, `read_content` and `read_change`.

use super::tools::{told, Answer, Call, Picture, Problem, Tool};
use super::words::done as say;
use crate::suggest::names::Names;
use crate::suggest::outline::View;
use crate::suggest::read::{self, Read};
use crate::suggest::refusal::{Code, Refusal};
use crate::suggest::{address, find, tell};
use gesso_db::connections::Level;
use gesso_db::search;
use serde::Deserialize;

pub(super) const FIND: Tool = Tool {
    name: "find_content",
    told,
    level: Level::Look,
    needs: &[],
    run: |call| Box::pin(find(call)),
};

pub(super) const CONTENT: Tool = Tool {
    name: "read_content",
    told,
    level: Level::Look,
    needs: &[],
    run: |call| Box::pin(content(call)),
};

pub(super) const CHANGE: Tool = Tool {
    name: "read_change",
    told,
    level: Level::Look,
    needs: &[],
    run: |call| Box::pin(change(call)),
};

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Draft,
    Live,
    Changed,
    Scheduled,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Find {
    text: Option<String>,
    links_to: Option<String>,
    missing: Option<find::Missing>,
    r#in: Option<String>,
    status: Option<Status>,
    limit: Option<usize>,
    after: Option<String>,
}

async fn find(call: Call<'_>) -> Result<Answer, Problem> {
    let args: Find = call.args()?;
    let ask = find::Ask {
        text: args.text.as_deref(),
        links_to: args.links_to.as_deref(),
        missing: args.missing,
        within: args.r#in.as_deref(),
        status: args.status.map(|status| match status {
            Status::Draft => search::Status::Draft,
            Status::Live => search::Status::Live,
            Status::Changed => search::Status::Changed,
            Status::Scheduled => search::Status::Scheduled,
        }),
        limit: args.limit.unwrap_or(find::USUAL),
        after: args.after.as_deref(),
    };
    let mut tx = call.state.pool.begin().await?;
    let names = Names::load(&mut tx, &call.caller.site).await?;
    let mut names = names.of(Some(&call.caller.connection), None);
    let text = find::find(&mut tx, &mut names, ask).await?;
    tx.commit().await?;
    Ok(Answer::text(text))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Content {
    at: String,
    #[serde(default)]
    view: View,
    #[serde(default)]
    live: bool,
}

/// Files that one call shows.
const FILES: usize = 12;
/// Bytes of all pictures in one answer.
const PICTURES: usize = 1024 * 1024;

async fn content(call: Call<'_>) -> Result<Answer, Problem> {
    let args: Content = call.args()?;
    let several = |at: &str| at.contains(',') && at.trim_start().starts_with("media/");
    let all: Vec<&str> = match several(&args.at) {
        true => (args.at.split(',').map(str::trim))
            .filter(|at| !at.is_empty())
            .collect(),
        false => vec![args.at.as_str()],
    };
    if all.len() > FILES {
        return Err(Refusal::new(Code::ValueRefused, say::many_files(all.len(), FILES)).into());
    }
    // One moment of the site, whatever people do meanwhile.
    let mut tx = call.state.pool.begin().await?;
    let names = Names::load(&mut tx, &call.caller.site).await?;
    let mut names = names.of(Some(&call.caller.connection), None);
    let mut texts = Vec::with_capacity(all.len());
    for at in &all {
        let ask = Read {
            at,
            view: args.view,
            live: args.live,
        };
        texts.push(read::read(&mut tx, &mut names, ask).await?);
    }
    tx.commit().await?;
    let mut pictures = Vec::new();
    let mut bytes = 0;
    for (at, text) in all.iter().zip(&mut texts) {
        let file = names.named(address::parse(at).thing);
        let file = file.filter(|file| file.kind == "image" && text.starts_with(&file.address));
        let Some(file) = file else {
            continue;
        };
        match crate::media::small(&call.state.media.dir, &file.path).await {
            Some((_, more)) if bytes + more.len() > PICTURES => {
                text.push_str(&format!("\n{}", say::NEXT_CALL));
            }
            Some((mime, more)) => {
                bytes += more.len();
                pictures.push(Picture { mime, bytes: more });
                if all.len() > 1 {
                    text.push_str(&format!("\n{}", say::picture(pictures.len())));
                }
            }
            None => text.push_str(&format!("\n{}", say::NO_PREVIEW)),
        }
    }
    let mut answer = Answer::text(texts.join("\n\n"));
    answer.pictures = pictures;
    Ok(answer)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Change {
    #[serde(default)]
    change: Option<String>,
}

async fn change(call: Call<'_>) -> Result<Answer, Problem> {
    let args: Change = call.args()?;
    let (caller, state) = (call.caller, call.state);
    let id = args.change.as_deref().map(str::trim);
    let id = id.filter(|id| !id.is_empty());
    let mut tx = state.pool.begin().await?;
    let read = tell::read(&mut tx, state, &caller.site, caller.who(), id).await?;
    tx.commit().await?;
    let mut answer = Answer::text(read.text);
    if let Some(set) = &read.set {
        answer.data = Some(super::write::facts(state, set, read.edits, read.problems));
    }
    Ok(answer)
}
