//! Runs the commands and requests that the docs show, page by page, against a real site.
//!
//! A block with `sh` in `docs-site/content` is run by bash, in a folder of its own, after the ones above
//! it. Addresses and keys of the examples are replaced by those of the test. What stands in the line before
//! a block says something else:
//!
//! - `<!-- not run: why -->` leaves it out, for what needs a download, containers or another service.
//! - `<!-- keeps running -->` starts it, waits until it answers, and stops it.
//! - `<!-- file: name -->` is the file that the next block shows.
//!
//! A `json` block with the name Answer has to hold only what the answer to the block before it holds.
//! `DOCS_SHOW=1 cargo test -p gesso --test docs -- --nocapture` prints every answer.
#![cfg(unix)]

use serde_json::{json, Value};
use std::fmt::Write as _;
use std::fs;
use std::net::TcpListener;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const REPO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
const PASSWORD: &str = "a long password for the docs";
const METRICS: &str = "a-token-for-the-monitor";

struct Block {
    page: String,
    line: usize,
    kind: String,
    name: Option<String>,
    mark: Option<String>,
    text: String,
}

fn blocks(page: &Path) -> Vec<Block> {
    let name = page
        .strip_prefix(format!("{REPO}/docs-site/content"))
        .unwrap();
    let text = fs::read_to_string(page).unwrap();
    let mut out: Vec<Block> = Vec::new();
    let mut open: Option<Block> = None;
    let mut before = "";
    for (at, line) in text.lines().enumerate() {
        match (&mut open, line.strip_prefix("```")) {
            (Some(_), Some("")) => out.extend(open.take()),
            (Some(block), _) => writeln!(block.text, "{line}").unwrap(),
            (None, Some(info)) => {
                let mut info = info.split(',');
                open = Some(Block {
                    page: name.display().to_string(),
                    line: at + 1,
                    kind: info.next().unwrap().to_owned(),
                    name: info.find_map(|one| Some(one.strip_prefix("name=")?.to_owned())),
                    mark: before
                        .strip_prefix("<!-- ")
                        .and_then(|mark| mark.strip_suffix(" -->"))
                        .map(str::to_owned),
                    text: String::new(),
                });
            }
            (None, None) => {}
        }
        before = line;
    }
    assert!(open.is_none(), "{}: a block without an end", name.display());
    out
}

fn pages(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            pages(&path, out);
        } else if path.extension().is_some_and(|end| end == "md") {
            out.push(path);
        }
    }
}

fn said(out: &Output) -> String {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    format!("{}{}", text(&out.stdout), text(&out.stderr))
}

/// A site with an owner, posts and keys, and the folder in which the examples are run.
struct Site {
    dir: tempfile::TempDir,
    server: Child,
    base: String,
    cookies: String,
    key: String,
    ai_key: String,
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}

fn free_port() -> u16 {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().port()
}

fn clean(command: &mut Command) -> &mut Command {
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GESSO_") {
            command.env_remove(name);
        }
    }
    command.env_remove("RUST_LOG").stdin(Stdio::null())
}

fn answers(base: &str, child: &mut Child) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(60) {
        let healthz = format!("{base}/healthz");
        let out = Command::new("curl").args(["-fsS", &healthz]).output();
        if out.expect("curl is installed").status.success() {
            return true;
        }
        if child.try_wait().unwrap().is_some() {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

impl Site {
    fn new() -> Self {
        // Another test may take the free port first.
        (0..5).find_map(|_| Self::start()).expect("a free port")
    }

    fn start() -> Option<Self> {
        let dir = tempfile::tempdir().unwrap();
        let port = free_port();
        let base = format!("http://localhost:{port}");
        let server = clean(&mut Command::new(env!("CARGO_BIN_EXE_gesso")))
            .args(["--addr", &format!("127.0.0.1:{port}"), "--data-dir"])
            .arg(dir.path().join("server"))
            .env("GESSO_METRICS_TOKEN", METRICS)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut site = Self {
            dir,
            server,
            base,
            cookies: String::new(),
            key: String::new(),
            ai_key: String::new(),
        };
        if !answers(&site.base.clone(), &mut site.server) {
            return None;
        }
        site.fill();
        Some(site)
    }

    /// What a person does in the editor before an example begins.
    fn fill(&mut self) {
        let jar = self.dir.path().join("cookies");
        let at = self.base.clone();
        let mut visit = Command::new("curl");
        visit.args(["-fsS", "-o", "/dev/null", "-c"]).arg(&jar);
        assert!(visit
            .arg(format!("{at}/editor/"))
            .status()
            .unwrap()
            .success());
        let owner = json!({ "name": "Ada", "email": "ada@example.com", "password": PASSWORD });
        self.edit("POST", "/api/auth/setup", &owner);
        let start = json!({ "title": "Rosa writes", "slug": "", "starter": "blog" });
        self.edit("POST", "/api/editor/pages", &start);
        let scopes = self.edit("GET", "/api/editor/api-keys", &Value::Null)["scopes"].take();
        let scopes: Vec<Value> = match scopes {
            Value::Array(all) => all
                .into_iter()
                .map(|one| match one {
                    Value::Object(mut one) => one.remove("scope").unwrap(),
                    one => one,
                })
                .collect(),
            other => panic!("no scopes: {other}"),
        };
        let key = json!({ "name": "Docs", "scopes": scopes, "collections": null, "days": 30 });
        self.key = self.edit("POST", "/api/editor/api-keys", &key)["key"]
            .as_str()
            .unwrap()
            .to_owned();
        let key = json!({ "name": "App", "level": "publish", "days": 30 });
        self.ai_key = self.edit("POST", "/api/editor/connect/keys", &key)["key"]
            .as_str()
            .unwrap()
            .to_owned();
        for id in self.edit("GET", "/api/editor/pages", &Value::Null)["pages"]
            .as_array()
            .unwrap()
        {
            let path = format!("/api/editor/pages/{}/publish", id["id"].as_str().unwrap());
            self.edit("POST", &path, &json!({}));
        }
        let page = json!({ "title": "Setup", "slug": "docs/setup" });
        self.edit("POST", "/api/editor/pages", &page);

        // The posts of the examples have a price, and an author.
        let filled = self.run(&[(
            0,
            r##"gesso schema pull
python3 - <<'END'
import json
site = json.load(open("gesso.schema.json"))
posts = next(one for one in site["collections"] if one["slug"] == "posts")
posts["fields"].append({"key": "price", "name": "Price", "type": "number"})
json.dump(site, open("gesso.schema.json", "w"))
END
gesso schema push
rm gesso.schema.json
gesso content publish authors/ida-holm
ida=$(gesso content get authors/ida-holm | python3 -c 'import json, sys; print(json.load(sys.stdin)["id"])')
echo "{ \"title\": \"Opening hours\", \"price\": 12, \"author\": \"$ida\" }" | gesso content set posts/opening-hours - --publish
echo '{ "title": "Price list", "price": 14 }' | gesso content set posts/price-list - --publish"##
                .to_owned(),
        )]);
        assert!(filled.is_ok(), "{}", filled.unwrap_err());
    }

    /// A request of the editor, with the session of the owner.
    fn edit(&mut self, method: &str, path: &str, body: &Value) -> Value {
        let jar = self.dir.path().join("cookies");
        let read = fs::read_to_string(&jar).unwrap();
        let cookie = |name: &str| {
            read.lines().find_map(|line| {
                let mut parts = line.split('\t').skip(5);
                (parts.next()? == name).then(|| parts.next().unwrap().to_owned())
            })
        };
        let csrf = cookie("gesso_csrf").expect("a token");
        let mut command = Command::new("curl");
        command
            .args(["-sS", "--fail-with-body", "-X", method, "-b"])
            .arg(&jar)
            .arg("-c")
            .arg(&jar);
        command.args(["-H", &format!("x-csrf-token: {csrf}")]);
        command.args(["-H", &format!("origin: {}", self.base)]);
        if !body.is_null() {
            command.args(["-H", "content-type: application/json", "-d"]);
            command.arg(body.to_string());
        }
        let out = command
            .arg(format!("{}{path}", self.base))
            .output()
            .unwrap();
        assert!(out.status.success(), "{method} {path}: {}", said(&out));
        self.cookies = fs::read_to_string(&jar).unwrap();
        serde_json::from_slice(&out.stdout).unwrap_or(Value::Null)
    }

    fn session(&self) -> String {
        let line = self
            .cookies
            .lines()
            .find(|line| line.contains("gesso_session"))
            .expect("a session");
        line.split('\t').next_back().unwrap().to_owned()
    }

    /// Runs the examples of a page one after the other in one shell, and gives what each printed.
    fn run(&self, blocks: &[(usize, String)]) -> Result<Vec<String>, String> {
        let dir = self.dir.path().join("work");
        let bin = self.dir.path().join("bin");
        if !dir.exists() {
            fs::create_dir_all(dir.join("target/release")).unwrap();
            fs::create_dir_all(dir.join("src")).unwrap();
            fs::create_dir_all(&bin).unwrap();
            let gesso = env!("CARGO_BIN_EXE_gesso");
            symlink(gesso, dir.join("target/release/gesso")).unwrap();
            symlink(format!("{REPO}/examples"), dir.join("examples")).unwrap();
            let picture = format!("{REPO}/docs-site/static/og.png");
            fs::copy(picture, dir.join("harbour.jpg")).unwrap();
            // Two commands ask on a terminal before they change something. Here is none.
            let asks = format!(
                "#!/bin/sh\ncase \"$1 $2 $3\" in\n  'schema push ') set -- schema push --yes ;;\n  'restore --data-dir'*) shift; set -- restore --yes \"$@\" ;;\nesac\nexec '{gesso}' \"$@\"\n"
            );
            fs::write(bin.join("gesso"), asks).unwrap();
            // A refusal is an answer like any other to curl. Here it ends the example.
            let curl = "#!/bin/sh\ncase \"$1\" in *f*) ;; *) set -- --fail-with-body \"$@\" ;; esac\nPATH=\"$REAL_PATH\" exec curl \"$@\"\n";
            fs::write(bin.join("curl"), curl).unwrap();
            for name in ["gesso", "curl"] {
                let runs = fs::Permissions::from_mode(0o755);
                fs::set_permissions(bin.join(name), runs).unwrap();
            }
        }
        let mut script = String::from("set -eo pipefail\n");
        for (at, text) in blocks {
            write!(script, "printf '\\n@@ %s\\n' {at}\n{text}\n").unwrap();
        }
        let path = std::env::var("PATH").unwrap();
        let out = clean(&mut Command::new("bash"))
            .arg("-c")
            .arg(&script)
            .current_dir(&dir)
            .env("PATH", format!("{}:{path}", bin.display()))
            .env("REAL_PATH", path)
            .env("GESSO_URL", &self.base)
            .env("GESSO_KEY", &self.key)
            .env("GESSO_METRICS_TOKEN", METRICS)
            .env("SESSION", self.session())
            .output()
            .expect("bash is installed");
        let printed = String::from_utf8_lossy(&out.stdout).into_owned();
        if !out.status.success() {
            return Err(said(&out));
        }
        let parts = printed.split("\n@@ ").skip(1);
        Ok(parts
            .map(|part| part.split_once('\n').unwrap().1.to_owned())
            .collect())
    }

    /// The example with the addresses and keys of this site.
    fn own(&self, text: &str) -> String {
        let text = text
            .replace(
                "GESSO_AI_KEY=gso_…",
                &format!("GESSO_AI_KEY={}", self.ai_key),
            )
            .replace("gso_…", &self.key)
            .replace("https://www.example.com", &self.base)
            .replace("http://localhost:4848", &self.base)
            .replace("/var/www/gesso/", "./dist/")
            .replace("/etc/nginx/", "./")
            .replace("/etc/caddy/", "./");
        assert!(!text.contains('…'), "something is left out of {text}");
        text
    }
}

/// The names in a JSON value, as `data.0.slug` without the numbers.
fn names(of: &Value, at: &str, out: &mut Vec<String>) {
    match of {
        Value::Object(map) => {
            for (name, value) in map {
                out.push(format!("{at}{name}"));
                names(value, &format!("{at}{name}."), out);
            }
        }
        Value::Array(list) => list.iter().for_each(|one| names(one, at, out)),
        _ => {}
    }
}

/// Every name of a shown answer is in the real one.
fn fits(shown: &str, real: &str) -> Result<(), String> {
    let shown: Value = serde_json::from_str(shown).map_err(|e| e.to_string())?;
    let real: Value = serde_json::from_str(real.trim()).map_err(|e| format!("{e}: {real}"))?;
    let (mut said, mut given) = (Vec::new(), Vec::new());
    names(&shown, "", &mut said);
    names(&real, "", &mut given);
    match said.iter().find(|name| !given.contains(name)) {
        Some(name) => Err(format!("the answer has no {name}: {real}")),
        None => Ok(()),
    }
}

/// Starts a server as the example does, until it answers.
fn starts(site: &Site, block: &Block) -> Result<(), String> {
    let port = free_port();
    let base = format!("http://127.0.0.1:{port}");
    let text = block
        .text
        .replace("127.0.0.1:4848", &format!("127.0.0.1:{port}"));
    let dir = site.dir.path().join("work");
    let mut child = clean(&mut Command::new("bash"))
        .arg("-c")
        .arg(format!("exec {text}"))
        .current_dir(&dir)
        .env(
            "PATH",
            format!(
                "{}:{}",
                site.dir.path().join("bin").display(),
                std::env::var("PATH").unwrap()
            ),
        )
        .env("GESSO_ADDR", format!("127.0.0.1:{port}"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let up = answers(&base, &mut child);
    let _ = child.kill();
    let _ = child.wait();
    up.then_some(()).ok_or_else(|| "it does not start".into())
}

fn check(page: &Path) -> Vec<String> {
    let blocks = blocks(page);
    let runs = |block: &Block| matches!(block.kind.as_str(), "sh" | "bash");
    let left = |block: &Block| {
        let mark = block.mark.as_deref();
        mark.is_some_and(|mark| mark.starts_with("not run: ") || mark == "keeps running")
    };
    if !blocks.iter().any(|block| runs(block) && !left(block))
        && !blocks
            .iter()
            .any(|b| b.mark.as_deref() == Some("keeps running"))
    {
        return Vec::new();
    }
    let site = Site::new();
    let mut wrong = Vec::new();
    let mut script = Vec::new();
    for block in &blocks {
        match block.mark.as_deref().and_then(|m| m.strip_prefix("file: ")) {
            Some(file) => script.push((
                block.line,
                format!(
                    "mkdir -p \"$(dirname '{file}')\"; cat > '{file}' <<'END'\n{}END",
                    block.text
                ),
            )),
            None if runs(block) && !left(block) => script.push((block.line, site.own(&block.text))),
            None => {}
        }
    }
    // The commands of the server read a folder that no other program has open.
    let data = site.dir.path().join("work/data");
    if script
        .iter()
        .any(|(_, text)| text.contains("--data-dir ./data") || text.contains("dist"))
    {
        let _ = site.run(&[]);
        let made = Command::new(env!("CARGO_BIN_EXE_gesso"))
            .args(["backup", "--data-dir"])
            .arg(site.dir.path().join("server"))
            .arg("--out")
            .arg(site.dir.path().join("copy.tar.gz"))
            .output()
            .unwrap();
        assert!(made.status.success(), "{}", said(&made));
        let made = Command::new(env!("CARGO_BIN_EXE_gesso"))
            .args(["restore", "--yes", "--data-dir"])
            .arg(&data)
            .arg(site.dir.path().join("copy.tar.gz"))
            .output()
            .unwrap();
        assert!(made.status.success(), "{}", said(&made));
        let made = site.run(&[(0, "gesso publish --out dist".to_owned())]);
        assert!(made.is_ok(), "{}", made.unwrap_err());
    }
    match site.run(&script) {
        Err(why) => wrong.push(format!("{}: {why}", blocks[0].page)),
        Ok(printed) => {
            let mut last: Option<&str> = None;
            for block in &blocks {
                let at = script.iter().position(|(line, _)| *line == block.line);
                if let Some(at) = at {
                    if std::env::var_os("DOCS_SHOW").is_some() {
                        println!("=== {}:{}\n{}", block.page, block.line, printed[at]);
                    }
                    if ["\"isError\":true", "\"errors\":", "\"error\":{"]
                        .iter()
                        .any(|bad| printed[at].contains(bad))
                    {
                        wrong.push(format!("{}:{}: {}", block.page, block.line, printed[at]));
                    }
                    last = Some(&printed[at]);
                } else if block.name.as_deref() == Some("Answer") {
                    if let Err(why) = fits(&block.text, last.expect("a question before it")) {
                        wrong.push(format!("{}:{}: {why}", block.page, block.line));
                    }
                }
            }
        }
    }
    for block in blocks
        .iter()
        .filter(|b| b.mark.as_deref() == Some("keeps running"))
    {
        let _ = site.run(&[]);
        if let Err(why) = starts(&site, block) {
            wrong.push(format!("{}:{}: {why}", block.page, block.line));
        }
    }
    wrong
}

#[test]
fn every_command_and_request_in_the_docs_works() {
    let mut all = Vec::new();
    pages(&Path::new(REPO).join("docs-site/content"), &mut all);
    all.sort();
    let one = std::env::var("DOCS_PAGE").unwrap_or_default();
    all.retain(|page| page.to_string_lossy().contains(&one));
    // A few at a time: each page has a server of its own.
    let queue = std::sync::Mutex::new(all.into_iter());
    let wrong: Vec<String> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..4)
            .map(|_| {
                scope.spawn(|| {
                    let mut wrong = Vec::new();
                    loop {
                        let next = queue.lock().unwrap().next();
                        let Some(page) = next else { return wrong };
                        wrong.extend(check(&page));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|one| one.join().unwrap())
            .collect()
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}
