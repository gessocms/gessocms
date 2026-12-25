//! The tools that look: `find_content`, `read_content` and `read_change`.

use super::tools::{told, Answer, Call, Picture, Problem, Tool};
use super::words::done as say;
use crate::suggest::names::Names;
use crate::suggest::outline::View;
use crate::suggest::read::{self, Read};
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

async fn content(call: Call<'_>) -> Result<Answer, Problem> {
    let args: Content = call.args()?;
    // One moment of the site, whatever people do meanwhile.
    let mut tx = call.state.pool.begin().await?;
    let names = Names::load(&mut tx, &call.caller.site).await?;
    let mut names = names.of(Some(&call.caller.connection), None);
    let ask = Read {
        at: &args.at,
        view: args.view,
        live: args.live,
    };
    let mut answer = Answer::text(read::read(&mut tx, &mut names, ask).await?);
    tx.commit().await?;
    let file = names.named(address::parse(&args.at).thing);
    let file = file.filter(|file| answer.text.starts_with(&file.address));
    if let Some(file) = file.filter(|file| file.kind == "image") {
        let small = crate::media::small(&call.state.media.dir, &file.path).await;
        match small {
            Some((mime, bytes)) => answer.picture = Some(Picture { mime, bytes }),
            None => answer.text = format!("{}\n{}", answer.text, say::NO_PREVIEW),
        }
    }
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
