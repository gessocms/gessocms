use clap::Parser;
use gesso_server::config::{Config, LogFormat};
use std::io::IsTerminal;
use std::process::ExitCode;

#[tokio::main]
async fn main() -> ExitCode {
    let config = Config::parse();
    if config.healthcheck {
        return match gesso_server::http::probe_health(config.addr) {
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
    let format = config.log_format;
    start_logging(&config);
    match gesso_server::run(config).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            let line = gesso_server::startup::one_line(err.as_ref());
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
    let logs = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr);
    match config.log_format {
        LogFormat::Json => logs.json().flatten_event(true).init(),
        LogFormat::Text => {
            // Colour codes are noise in a file or a log collector.
            let colour = std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none();
            logs.with_ansi(colour).init();
        }
    }
}
