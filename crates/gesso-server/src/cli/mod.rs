//! `gesso content`, `schema`, `media`, `promote` and `types`: a site from the command
//! line. Everything goes over the management API with a key, so it works with
//! a site on another machine as with one here, and can do what the key can.

pub(crate) mod api;
mod content;
mod media;
pub(crate) mod promote;
mod schema;
#[cfg(test)]
mod tests;
mod types;

pub use content::ContentCommand;
pub use media::MediaCommand;
pub use promote::PromoteArgs;
pub use schema::SchemaCommand;
pub use types::TypesArgs;

use crate::config::Secret;
use api::Api;

/// Which site, and the key for it.
#[derive(Debug, Clone, clap::Args)]
pub struct Site {
    /// Address of the site or its editor. Has to begin with https:// unless it
    /// is on this computer.
    #[arg(
        long,
        global = true,
        env = "GESSO_URL",
        default_value = "http://127.0.0.1:4848"
    )]
    pub url: String,

    /// API key, made in the editor under Settings, Connections, API keys. Give
    /// it in the environment, where other programs cannot see it. Never logged.
    #[arg(long, global = true, env = "GESSO_KEY", hide_env_values = true)]
    pub key: Option<Secret>,
}

#[derive(Debug, Clone, clap::Args)]
pub struct ContentArgs {
    #[command(flatten)]
    pub site: Site,
    #[command(subcommand)]
    pub command: ContentCommand,
}

#[derive(Debug, Clone, clap::Args)]
pub struct SchemaArgs {
    #[command(flatten)]
    pub site: Site,
    #[command(subcommand)]
    pub command: SchemaCommand,
}

#[derive(Debug, Clone, clap::Args)]
pub struct MediaArgs {
    #[command(flatten)]
    pub site: Site,
    #[command(subcommand)]
    pub command: MediaCommand,
}

type Done<T = ()> = Result<T, Box<dyn std::error::Error>>;

pub async fn content(args: ContentArgs) -> Done {
    say(&content::run(&Api::new(&args.site)?, args.command).await?)
}

pub async fn schema(args: SchemaArgs) -> Done {
    let ask = |question: &str| ask(question);
    say(&schema::run(&Api::new(&args.site)?, args.command, &ask).await?)
}

pub async fn media(args: MediaArgs) -> Done {
    say(&media::run(&Api::new(&args.site)?, args.command).await?)
}

pub async fn promote(args: PromoteArgs) -> Done {
    let ask = |question: &str| ask(question);
    say(&promote::run(args, &ask).await?)
}

pub async fn types(args: TypesArgs) -> Done {
    let made = types::run(&Api::new(&args.site)?, &args).await?;
    say(&made)
}

/// Print to standard output. A reader that has enough, like `head`, is no
/// failure.
fn say(text: &str) -> Done {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Err(err) if err.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        done => Ok(done?),
    }
}

/// Ask on the terminal. Without one the answer is no.
fn ask(question: &str) -> bool {
    use std::io::{BufRead, IsTerminal, Write};
    if !std::io::stdin().is_terminal() {
        return false;
    }
    eprint!("{question} [y/N] ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    let read = std::io::stdin().lock().read_line(&mut line);
    read.is_ok() && matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

/// JSON from a file, or from standard input for `-`.
fn read_json(path: &str) -> Done<serde_json::Value> {
    let text = match path {
        "-" => std::io::read_to_string(std::io::stdin().lock())?,
        path => std::fs::read_to_string(path).map_err(|err| format!("{path}: {err}"))?,
    };
    Ok(serde_json::from_str(&text).map_err(|err| format!("{path} is not JSON: {err}"))?)
}

fn pretty(value: &serde_json::Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_default() + "\n"
}
