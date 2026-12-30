//! `gesso --playground` as an operator runs it.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const CSRF: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn gesso(args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_gesso"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GESSO_") {
            cmd.env_remove(name);
        }
    }
    cmd.env_remove("RUST_LOG");
    cmd.args(args).stdin(Stdio::null());
    cmd
}

struct Play {
    child: Child,
    addr: String,
}

impl Play {
    fn start(data: &Path) -> Self {
        let addr = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .to_string();
        let data = data.to_str().unwrap();
        let child = gesso(&["--playground", "--addr", &addr, "--data-dir", data])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut play = Self { child, addr };
        let started = Instant::now();
        while !play.ask("GET", "/healthz", "", "").ends_with("ok") {
            let ended = play.child.try_wait().unwrap();
            assert!(ended.is_none(), "it ended: {ended:?}");
            assert!(started.elapsed() < Duration::from_secs(120), "no answer");
            std::thread::sleep(Duration::from_millis(50));
        }
        play
    }

    fn ask(&self, method: &str, path: &str, cookie: &str, body: &str) -> String {
        let Ok(mut stream) = TcpStream::connect(&self.addr) else {
            return String::new();
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let mut request = format!(
            "{method} {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\
             Cookie: gesso_csrf={CSRF}; {cookie}\r\nX-CSRF-Token: {CSRF}\r\n",
            self.addr
        );
        if !body.is_empty() {
            request += &format!(
                "Content-Type: application/json\r\nContent-Length: {}\r\n",
                body.len()
            );
        }
        write!(stream, "{request}\r\n{body}").unwrap();
        let mut bytes = Vec::new();
        let _ = stream.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

impl Drop for Play {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn it_connects_to_nobody_and_refuses_uploads() {
    let calls = Arc::new(AtomicUsize::new(0));
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = other.local_addr().unwrap().port();
    let seen = calls.clone();
    std::thread::spawn(move || {
        for stream in other.incoming() {
            drop(stream);
            seen.fetch_add(1, Ordering::SeqCst);
        }
    });
    let tmp = tempfile::tempdir().unwrap();
    let play = Play::start(tmp.path());
    let home = play.ask("GET", "/", "", "");
    assert!(home.contains("/editor/?page="), "{home}");
    let cookie = home
        .lines()
        .filter_map(|l| l.strip_prefix("set-cookie: "))
        .map(|l| l.split(';').next().unwrap())
        .collect::<Vec<_>>()
        .join("; ");
    let media = play.ask("POST", "/api/editor/media", &cookie, "{}");
    assert!(
        media.contains("403") || media.contains("switched off"),
        "{media}"
    );
    let import = play.ask(
        "POST",
        "/api/editor/sites/x/imports/feed",
        &cookie,
        &format!(r#"{{"url":"http://127.0.0.1:{port}/feed.xml"}}"#),
    );
    assert!(
        import.contains("403") || import.contains("switched off"),
        "{import}"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

#[test]
fn demo_and_playground_together_are_refused() {
    let out = gesso(&["--demo", "--playground"]).output().unwrap();
    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("--demo and --playground"), "{said}");
}
