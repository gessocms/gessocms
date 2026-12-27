//! `gesso import`: a whole import from a terminal, by whoever runs the server.
//! The plan, the work and the way back are those of the editor.

use super::routes::{self, Made};
use super::{folder, remove_folder, run, to_json, work_on, Choices, SOURCE};
use crate::config::Config;
use crate::http::wire::Fail;
use crate::http::AppState;
use crate::import::migrate::Publish;
use crate::media::clean_name;
use crate::startup;
use gesso_core::content::new_id;
use gesso_db::imports::{self, Job, NewJob, State};
use gesso_db::sessions::Asked;
use gesso_db::users::User;
use gesso_db::DbError;
use serde_json::Value;
use std::error::Error;
use std::fmt::Write as _;
use std::io::{self, BufRead, IsTerminal, Write as _};
use std::path::PathBuf;

#[derive(Debug, Clone, clap::Args)]
pub struct ImportArgs {
    /// The export of the old site: WordPress, Ghost, Webflow, Markdown, a
    /// zip of HTML, CSV or JSON.
    pub file: PathBuf,
    /// Address of the old site, when the file does not say it.
    #[arg(long, value_name = "ADDRESS")]
    pub site_url: Option<String>,
    /// Bring everything in as drafts, also what was public.
    #[arg(long)]
    pub drafts: bool,
    /// Name or email address of the owner who imports. Needed when there are
    /// several.
    #[arg(long, value_name = "EMAIL")]
    pub user: Option<String>,
    /// Begin without a question. For scripts.
    #[arg(long, short = 'y')]
    pub yes: bool,
}

pub(crate) async fn run_cli(config: &mut Config, args: ImportArgs) -> Result<(), Box<dyn Error>> {
    if let Some(problem) = config.auth_problem() {
        return Err(problem.into());
    }
    let shown = args.file.display();
    let size = std::fs::metadata(&args.file).map_err(|err| format!("{shown}: {err}"))?;
    if !size.is_file() {
        return Err(format!("{shown} is no file. Pack a folder into a zip first").into());
    }
    routes::fits(size.len())?;
    let site_url = routes::address(args.site_url.as_deref().unwrap_or_default(), "site_url");
    let site_url = site_url.map_err(|fail| words(&fail))?;

    let _data = startup::claim_data_dir(config)?;
    let state = startup::open_alone(config).await?;
    let owner = crate::auth::owner(&state.pool, args.user.as_deref()).await?;
    let sites = gesso_db::sites::list(&state.pool).await?;
    let site = sites.first();
    let site = site.ok_or("there is no website yet. Start Gesso and create it in the editor")?;

    let id = new_id();
    let dir = folder(&state, &id);
    std::fs::create_dir_all(&dir)?;
    let name = args.file.file_name().map(|name| name.to_string_lossy());
    let job = NewJob {
        id: &id,
        site_id: &site.id,
        user_id: &owner.id,
        source: &clean_name(name.as_deref().unwrap_or("export")),
        is_feed: false,
        site_url: site_url.as_deref(),
    };
    let done = match std::fs::copy(&args.file, dir.join(SOURCE)) {
        Ok(_) => carry_out(&state, &owner, &job, &args).await,
        Err(err) => Err(err.into()),
    };
    if !matches!(done, Ok(true)) {
        give_up(&state, &id).await?;
    }
    state.pool.close().await;
    match done? {
        true => Ok(()),
        false => Err("nothing was imported, and nothing was changed".into()),
    }
}

/// False when somebody has looked at the plan and does not want it.
async fn carry_out(
    state: &AppState,
    owner: &User,
    new: &NewJob<'_>,
    args: &ImportArgs,
) -> Result<bool, Box<dyn Error>> {
    let mut tx = gesso_db::begin_immediate(&state.pool).await?;
    imports::create_in(&mut tx, new).await?;
    tx.commit().await.map_err(DbError::from)?;
    let mut job = work(state, new.id, State::Reading).await?;
    if args.drafts {
        let mut choices: Choices = serde_json::from_str(&job.choices)?;
        choices.publish = Publish::Drafts;
        let mut tx = gesso_db::begin_immediate(&state.pool).await?;
        imports::set_choices(&mut tx, new.id, &to_json(&choices)?).await?;
        tx.commit().await.map_err(DbError::from)?;
        job = found(state, new.id).await?;
    }

    let plan = routes::plan_value(state, &job, owner.access()).await;
    let plan = plan.map_err(|fail| words(&fail))?;
    let made = routes::make_plan(state, &job, owner.access()).await;
    let made = made.map_err(|fail| words(&fail))?;
    print!("{}", describe(&plan, &made.choices));
    if let Some(problem) = run::problems(&made.plan, &made.current.snapshot).first() {
        return Err(problem.as_str().into());
    }
    if !args.yes && !agreed()? {
        return Ok(false);
    }
    start(state, &job, owner, &made).await?;
    println!("Importing. Pictures come from the old site, so this can take a while.");
    let job = work(state, new.id, State::Running).await?;
    let now = routes::view(state, &job)
        .await
        .map_err(|fail| words(&fail))?;
    print!("{}", came_to(&now));
    Ok(true)
}

async fn start(state: &AppState, job: &Job, who: &User, made: &Made) -> Result<(), Box<dyn Error>> {
    let parts = (&*made.bundle, &made.plan, &made.current, &made.choices);
    let who = (Asked::Here, who.id.as_str(), None);
    let begun = run::begin(state, job, who, parts, &made.rights).await;
    match begun.map_err(|stop| words(&stop.into()))? {
        true => Ok(()),
        false => Err(
            "another import is at work on this site. Start Gesso and look under Settings, Import"
                .into(),
        ),
    }
}

async fn found(state: &AppState, id: &str) -> Result<Job, DbError> {
    imports::get(&state.pool, id)
        .await?
        .ok_or(DbError::NotFound)
}

/// Only this job: others go on when the server starts.
async fn work(state: &AppState, id: &str, is: State) -> Result<Job, Box<dyn Error>> {
    loop {
        let job = found(state, id).await?;
        match job.state {
            now if now == is => work_on(state, job, &[is]).await?,
            State::Failed => {
                return Err(job
                    .problem
                    .unwrap_or_else(|| "The import stopped.".into())
                    .into())
            }
            _ => return Ok(job),
        }
    }
}

/// What was read and never begun leaves nothing behind. What was begun stays,
/// so that the editor can go on with it or take it back.
async fn give_up(state: &AppState, id: &str) -> Result<(), DbError> {
    let job = imports::get(&state.pool, id).await?;
    if job.as_ref().is_some_and(|job| job.started_at.is_some()) {
        eprintln!("Part of it is there. Start Gesso and open Settings, Import, to go on with it or to take it back.");
        return Ok(());
    }
    if job.is_some() {
        let mut tx = gesso_db::begin_immediate(&state.pool).await?;
        imports::delete_in(&mut tx, id).await?;
        tx.commit().await?;
    }
    remove_folder(state, id).await;
    Ok(())
}

/// The sentence for people in an answer of the API.
fn words(fail: &Fail) -> String {
    match fail {
        Fail::Api(err) => err.message().to_owned(),
        Fail::Field { message, .. } => message.to_string(),
        Fail::Body(_, body) => body["message"].as_str().unwrap_or_default().to_owned(),
    }
}

fn number(value: &Value) -> i64 {
    value.as_i64().unwrap_or_default()
}

/// One line of a list: what, how many, and what about them.
fn line(out: &mut String, name: &str, n: i64, more: &[(i64, &str)]) {
    if n > 0 {
        let more = more.iter().filter(|(n, _)| *n > 0);
        let more: Vec<_> = more.map(|(n, what)| format!("{n} {what}")).collect();
        let row = format!("  {name:<34}{n:>7}  {}", more.join(", "));
        out.push_str(row.trim_end());
        out.push('\n');
    }
}

/// The plan in a few lines, with the numbers that the editor shows.
fn describe(plan: &Value, choices: &Choices) -> String {
    let title = plan["site"]["title"].as_str().unwrap_or_default();
    let title = if title.is_empty() { "this file" } else { title };
    let mut out = format!("What comes in from {title}:\n");
    let reason = plan["publish"]["reason"].as_str();
    let drafts = choices.publish == Publish::Drafts || reason.is_some();
    let online = |counts: &Value| if drafts { 0 } else { number(&counts["public"]) };
    let mut all = 0;
    let mut silent = Vec::new();
    let pages = [("Pages", &plan["pages"]["counts"])];
    let lists = plan["collections"].as_array().into_iter().flatten();
    let lists = lists.map(|list| {
        let name = list["name"].as_str().unwrap_or_default();
        if list["is_silent"] == true {
            silent.push(name);
        }
        (name, &list["counts"])
    });
    for (name, counts) in lists.chain(pages).collect::<Vec<_>>() {
        all += online(counts);
        let about = [
            (online(counts), "online"),
            (number(&counts["known"]), "here already"),
            (number(&counts["renamed"]), "at another address"),
        ];
        line(&mut out, name, number(&counts["total"]), &about);
    }
    let wait = [(
        number(&plan["feeds_wait"]),
        "once the site has its web address",
    )];
    line(
        &mut out,
        "Pictures and files",
        number(&plan["files"]["total"]),
        &[],
    );
    line(&mut out, "Forms", number(&plan["forms"]["total"]), &[]);
    line(
        &mut out,
        "Old addresses that lead here",
        number(&plan["redirects"]["total"]),
        &wait,
    );
    line(
        &mut out,
        "Old addresses that lead nowhere",
        number(&plan["lost"]["total"]),
        &[],
    );
    line(
        &mut out,
        "Comments that stay behind",
        number(&plan["comments"]),
        &[],
    );
    if !silent.is_empty() && !drafts {
        let _ = writeln!(
            out,
            "Drafts, because the file does not say what was public: {}.",
            silent.join(", ")
        );
    }
    let asked = number(&plan["decisions"]["total"]);
    if asked > 0 {
        let _ = writeln!(
            out,
            "{asked} differences between locations stay as they are. The editor asks about each."
        );
    }
    out += &match reason {
        Some("approval") => {
            "Everything comes in as drafts, because this site asks for an approval.\n".into()
        }
        _ if drafts => "Everything comes in as drafts.\n".into(),
        _ => format!("Online afterwards: {all}. Everything else is a draft.\n"),
    };
    out
}

fn came_to(job: &Value) -> String {
    let mut out = String::from("Done.\n");
    for part in job["progress"].as_array().into_iter().flatten() {
        let name = match part["step"].as_str() {
            Some("collection") => "New content types",
            Some("file") => "Pictures and files",
            Some("item") => "Entries",
            Some("page") => "Pages",
            Some("redirect") => "Old addresses that lead here",
            Some("form") => "Forms",
            _ => continue,
        };
        let about = [
            (number(&part["published"]), "online"),
            (number(&part["failed"]), "failed"),
        ];
        let n = number(&part["done"]) + number(&part["failed"]);
        line(&mut out, name, n, &about);
    }
    out += "The report says what is missing, and there you can take all of it back:\nstart Gesso and open Settings, Import.\n";
    out
}

fn agreed() -> Result<bool, Box<dyn Error>> {
    if !io::stdin().is_terminal() {
        return Err("This is the plan. Add --yes to carry it out without a question".into());
    }
    eprint!("Import this? [y/N] ");
    io::stderr().flush()?;
    let mut answer = String::new();
    io::stdin().lock().read_line(&mut answer)?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}
