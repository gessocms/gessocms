//! The `gesso` command: flags, logs and exit codes.

use crate::config::{Config, LogFormat};
use std::io::{IsTerminal, Write};
use std::process::ExitCode;

/// What `main.rs` of the package `gesso` runs. It is here and not there, or the compiler would make
/// everything the server waits for once for the library and once for the command.
pub fn main() -> ExitCode {
    let config = Config::from_command_line();
    // A container asks every few seconds, so this comes before the threads of
    // the server.
    if config.healthcheck {
        return match crate::http::probe_health(config.addr) {
            Ok(()) => {
                println!("ok");
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        };
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build();
    match runtime {
        Ok(runtime) => runtime.block_on(serve(config)),
        Err(err) => {
            eprintln!("gesso: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn serve(config: Config) -> ExitCode {
    let format = config.log_format;
    start_logging(&config);
    match crate::run(config).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            let line = crate::startup::one_line(err.as_ref());
            match format {
                LogFormat::Text => eprintln!("gesso: {line}"),
                LogFormat::Json => tracing::error!("{line}"),
            }
            ExitCode::FAILURE
        }
    }
}

/// Logs go to stderr, so that a command's result on stdout stays clean.
fn start_logging(config: &Config) {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| config.log_level.clone().into());
    let lines = crate::logs::Lines::to(|text: &[u8]| std::io::stderr().write_all(text));
    let logs = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::sync::Arc::new(lines));
    match config.log_format {
        LogFormat::Json => logs.json().flatten_event(true).init(),
        LogFormat::Text => {
            // Colour codes are noise in a file or a log collector.
            let colour = std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none();
            logs.with_ansi(colour).init();
        }
    }
}
