//! While the disk is so full that the database does not open: visitors get the
//! published site as it is, everything else is told why it has to wait, and the
//! server starts by itself once there is space.

use super::leave::Next;
use crate::config::Config;
use crate::http::{self, AppState};
use crate::media;
use crate::site::has_published_site;
use crate::startup::{self, one_line};
use sqlx::sqlite::SqlitePoolOptions;
use std::error::Error;
use std::time::Duration;
use tokio::net::TcpListener;

const LOOK_AGAIN: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 15 });

/// The server did not start because of `error`. Show the site until it is worth
/// trying again, or until somebody stops the server: `false`. Any other reason
/// than a full disk comes back, and so does that one while nothing is published.
pub(crate) async fn wait(
    config: &Config,
    listener: &TcpListener,
    error: Box<dyn Error>,
) -> Result<bool, Box<dyn Error>> {
    if !startup::is_about_room(config, &*error) || !has_published_site(&config.public_dir()) {
        return Err(error);
    }
    tracing::error!(
        reason = %one_line(&*error),
        "the website is online as it was published last. The editor and the API answer again once there is space"
    );
    // Nothing here asks a database, and a file could not be opened.
    let pool = SqlitePoolOptions::new().connect_lazy("sqlite::memory:")?;
    let state = AppState::without_work(config, pool, media::Media::new(config));
    let (up, _) = tokio::sync::oneshot::channel();
    let router = http::app_while_full(state.clone());
    let has_room = async {
        loop {
            tokio::time::sleep(LOOK_AGAIN).await;
            let dir = config.data_dir.clone();
            let tried = tokio::task::spawn_blocking(move || startup::try_room(&dir)).await;
            if tried.is_ok_and(|tried| tried.is_ok()) {
                state.leaving.leave(Next::Again);
                return std::future::pending::<()>().await;
            }
        }
    };
    tokio::select! {
        done = http::serve(listener, router, &state.leaving, up) => done?,
        () = has_room => {}
    }
    Ok(state.leaving.take().is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::startup::Problem;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn ask(listener: &TcpListener, line: &str) -> String {
        let to = listener.local_addr().unwrap();
        let mut stream = tokio::net::TcpStream::connect(to).await.unwrap();
        let text = format!("{line} HTTP/1.1\r\nHost: {to}\r\nConnection: close\r\n\r\n");
        stream.write_all(text.as_bytes()).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        answer
    }

    #[tokio::test]
    async fn the_site_is_shown_until_there_is_space() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = crate::config::test_config();
        config.data_dir = dir.path().to_path_buf();
        let listener = http::listen(([127, 0, 0, 1], 0).into()).await.unwrap();
        let full = || Box::new(std::io::Error::from(std::io::ErrorKind::StorageFull));
        // Nothing is published yet, so there is nothing to show.
        assert!(wait(&config, &listener, full()).await.is_err());
        let public = config.public_dir();
        std::fs::create_dir_all(public.join("about")).unwrap();
        std::fs::write(public.join("index.html"), "Welcome").unwrap();
        std::fs::write(public.join("about/index.html"), "Who we are").unwrap();
        let other = Box::new(Problem::new("the key is missing"));
        assert!(wait(&config, &listener, other).await.is_err());

        let asked = async {
            for (line, status, says) in [
                ("GET /", "200", "Welcome"),
                ("GET /about/", "200", "Who we are"),
                ("GET /healthz", "200", "ok"),
                ("GET /editor/", "507", "insufficient_storage"),
                ("GET /api/v1/sites", "507", "insufficient_storage"),
                ("POST /api/auth/login", "507", "insufficient_storage"),
                ("POST /", "507", "insufficient_storage"),
            ] {
                let answer = ask(&listener, line).await;
                assert_eq!(answer.split(' ').nth(1), Some(status), "{line} {answer}");
                assert!(answer.contains(says), "{line} {answer}");
            }
        };
        let (again, ()) = tokio::join!(wait(&config, &listener, full()), asked);
        assert!(again.unwrap(), "there is space, so the server starts");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
