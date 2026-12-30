//! The `gesso` command: flags, logs and exit codes.

use crate::config::{Config, LogFormat};
use crate::startup::tell;
use std::io::{IsTerminal, Write};
use std::process::ExitCode;

/// Threads that take requests and send answers. What takes long runs on others:
/// the database, files, pictures, publishing. More of these wake each other and
/// wait for each other, and the same page costs up to eight times the processor.
const ANSWERING: usize = 2;

/// Windows gives the first thread of a program 1 MB of stack, Linux and macOS
/// 8 MB. So the server and every command run on a thread of their own, and
/// where it starts it does not make a difference. The threads that answer have as
/// much: publishing goes through large functions, and 2 MB, the usual size, is just
/// too little for them in a build without optimisation. Tests get the same from
/// `.cargo/config.toml`. Only what is used takes memory.
const STACK: usize = 8 << 20;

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
                tell(format_args!("{err}"));
                ExitCode::FAILURE
            }
        };
    }
    let work = move || Ok(runtime()?.block_on(serve(config)));
    let thread = std::thread::Builder::new()
        .name("gesso".to_owned())
        .stack_size(STACK);
    match thread.spawn(work).map(std::thread::JoinHandle::join) {
        Ok(Ok(Ok(code))) => code,
        // What a program ends with when it panics. The message is out already.
        Ok(Err(_)) => ExitCode::from(101),
        Ok(Ok(Err(err))) | Err(err) => {
            tell(format_args!("gesso: {err}"));
            ExitCode::FAILURE
        }
    }
}

fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    let mut runtime = tokio::runtime::Builder::new_multi_thread();
    // Whoever sets this variable, which tokio reads itself, knows better.
    if std::env::var_os("TOKIO_WORKER_THREADS").is_none() {
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        runtime.worker_threads(cores.min(ANSWERING));
    }
    runtime.thread_stack_size(STACK).enable_all().build()
}

async fn serve(config: Config) -> ExitCode {
    let format = config.log_format;
    start_logging(&config);
    match crate::run(config).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            let line = crate::startup::one_line(err.as_ref());
            match format {
                LogFormat::Text => tell(format_args!("gesso: {line}")),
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
        // A line that cannot be written would be reported with `eprintln!`,
        // which panics when it cannot be written either.
        .log_internal_errors(false)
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

#[cfg(test)]
mod tests {
    #[test]
    fn a_machine_with_many_cores_does_not_get_a_thread_for_each() {
        if std::env::var_os("TOKIO_WORKER_THREADS").is_none() {
            let workers = super::runtime().unwrap().metrics().num_workers();
            assert!((1..=super::ANSWERING).contains(&workers), "{workers}");
        }
    }
}
