//! `gesso --demo` as an operator runs it.

use std::fs;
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

struct Demo {
    child: Child,
    addr: String,
}

impl Demo {
    fn start(data: &Path, more: &[&str]) -> Self {
        let addr = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .to_string();
        let mut args = vec!["--demo", "--addr", &addr, "--data-dir"];
        args.push(data.to_str().unwrap());
        args.extend(more);
        let child = gesso(&args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut demo = Self { child, addr };
        let started = Instant::now();
        while !demo.ask("GET", "/healthz", "", "").ends_with("ok") {
            // It builds a whole site first, which takes long beside other tests.
            let ended = demo.child.try_wait().unwrap();
            assert!(ended.is_none(), "it ended: {ended:?}");
            assert!(started.elapsed() < Duration::from_secs(120), "no answer");
            std::thread::sleep(Duration::from_millis(30));
        }
        demo
    }

    fn ask(&self, method: &str, path: &str, cookie: &str, body: &str) -> String {
        self.send(method, path, cookie, "application/json", body)
    }

    fn send(&self, method: &str, path: &str, cookie: &str, kind: &str, body: &str) -> String {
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
            request += &format!("Content-Type: {kind}\r\nContent-Length: {}\r\n", body.len());
        }
        write!(stream, "{request}\r\n{body}").unwrap();
        let mut bytes = Vec::new();
        let _ = stream.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn enter(&self) -> String {
        let answer = self.ask("POST", "/demo", "", "");
        let cookie = answer
            .lines()
            .find_map(|l| l.strip_prefix("set-cookie: "))
            .unwrap_or_else(|| panic!("{answer}"));
        cookie.split(';').next().unwrap().to_owned()
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn json(answer: &str) -> serde_json::Value {
    let body = answer.split_once("\r\n\r\n").unwrap().1;
    serde_json::from_str(body).unwrap_or_else(|e| panic!("{e}: {answer}"))
}

#[test]
fn it_connects_to_nobody_even_when_it_is_asked_to() {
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
    // Without this setting an import never goes to this computer anyway.
    let demo = Demo::start(tmp.path(), &["--import-test-allow-loopback"]);
    let guest = demo.enter();
    let sites = json(&demo.ask("GET", "/api/editor/sites", &guest, ""));
    let site = sites["sites"][0]["id"].as_str().unwrap();
    // A feed and a file are refused, and the answer says why.
    let path = format!("/api/editor/sites/{site}/imports");
    let feed = format!(r#"{{"url":"http://127.0.0.1:{port}/feed.xml"}}"#);
    for path in [format!("{path}/feed"), path] {
        let refused = json(&demo.ask("POST", &path, &guest, &feed));
        let why = refused["message"].as_str().unwrap();
        assert!(why.contains("switched off in the demo"), "{refused}");
    }
    // A picture from somewhere else is an address on the page, and nobody
    // looks what is there: not when it is saved, and not when it goes online.
    let page = r#"{"title":"Mine","slug":"mine"}"#;
    let page = json(&demo.ask("POST", "/api/editor/pages", &guest, page));
    let id = page["id"].as_str().unwrap();
    let page = json(&demo.ask("GET", &format!("/api/editor/pages/{id}"), &guest, ""));
    let root = page["root"]["id"].as_str().unwrap();
    let change = format!(
        r#"{{"keep":true,"patch":[{{"op":"insert","parent":"{root}","index":0,"node":{{
            "id":"01J00000000000000000000001","kind":"image","children":[],
            "props":{{"src":"http://127.0.0.1:{port}/a.png","alt":""}}}}}}]}}"#
    );
    let path = format!("/api/editor/sites/{site}/pages/{id}/changes");
    let made = demo.ask("POST", &path, &guest, &change);
    assert!(made.starts_with("HTTP/1.1 201"), "{made}");
    let path = format!("/api/editor/pages/{id}/publish");
    let done = demo.ask("POST", &path, &guest, "{}");
    assert!(done.starts_with("HTTP/1.1 200"), "{done}");
    let shown = demo.ask("GET", "/mine/", &guest, "");
    assert!(
        shown.contains(&format!("127.0.0.1:{port}/a.png")),
        "{shown}"
    );
    assert_eq!(calls.load(Ordering::SeqCst), 0, "{done}");
}

#[test]
fn the_real_site_beside_it_is_never_opened() {
    let tmp = tempfile::tempdir().unwrap();
    let real = tmp.path().join("gesso.db");
    fs::write(&real, "a real site").unwrap();
    let demo = Demo::start(tmp.path(), &[]);
    demo.enter();
    drop(demo);
    assert_eq!(fs::read_to_string(&real).unwrap(), "a real site");
    let sites = |root: &Path| {
        fs::read_dir(root.join("demo"))
            .unwrap()
            .filter(|e| {
                let name = e.as_ref().unwrap().file_name();
                name.to_string_lossy().starts_with("site-")
            })
            .count()
    };
    // Killed, so it could not clean up: the copy of the visitor, and what all
    // copies begin as. The next start does.
    assert_eq!(sites(tmp.path()), 2);
    let _demo = Demo::start(tmp.path(), &[]);
    assert_eq!(sites(tmp.path()), 1);

    for (flag, value) in [
        ("--database-url", "sqlite::memory:"),
        ("--public-dir", "somewhere"),
    ] {
        let out = gesso(&["--demo", flag, value]).output().unwrap();
        assert!(!out.status.success());
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(said.contains(flag), "{said}");
    }
}

/// Whoever only says that a lot will come uses up nothing.
#[test]
fn an_announced_length_takes_no_room_from_others() {
    let tmp = tempfile::tempdir().unwrap();
    let demo = Demo::start(tmp.path(), &[]);
    let guest = demo.enter();
    for cookie in ["", guest.as_str()] {
        for path in ["/api/x", "/api/editor/pages", "/graphql"] {
            let mut stream = TcpStream::connect(&demo.addr).unwrap();
            write!(
                stream,
                "POST {path} HTTP/1.1\r\nHost: {}\r\nCookie: gesso_csrf={CSRF}; {cookie}\r\n\
                 X-CSRF-Token: {CSRF}\r\nContent-Type: application/json\r\n\
                 Content-Length: 134217728\r\n\r\n",
                demo.addr
            )
            .unwrap();
            stream
                .set_read_timeout(Some(Duration::from_millis(500)))
                .unwrap();
            let _ = stream.read(&mut [0; 64]);
        }
    }
    let page = r#"{"title":"Mine","slug":"mine"}"#;
    let saved = demo.ask("POST", "/api/editor/pages", &guest, page);
    assert!(saved.starts_with("HTTP/1.1 201"), "{saved}");
}
