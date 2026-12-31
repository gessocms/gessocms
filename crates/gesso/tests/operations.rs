//! The `gesso` program as an operator sees it: starting, upgrading,
//! restoring, and what it says when something is wrong.

use serde_json::Value;
use sha2::Digest;
use sqlx::SqlitePool;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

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

fn run(args: &[&str]) -> Output {
    gesso(args).output().unwrap()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Run a command that must fail with one readable line.
fn problem(args: &[&str]) -> String {
    let out = run(args);
    assert!(!out.status.success(), "{args:?} should fail");
    let text = stderr(&out);
    let line = text
        .lines()
        .find_map(|l| l.strip_prefix("gesso: "))
        .unwrap_or_else(|| panic!("no message in {text:?}"));
    assert_eq!(text.lines().last(), Some(format!("gesso: {line}").as_str()));
    assert!(
        !line.contains("os error") && !line.contains("Error {"),
        "{line}"
    );
    line.to_owned()
}

struct Server {
    child: Child,
    addr: String,
    log: PathBuf,
}

impl Server {
    fn start(tmp: &Path, args: &[&str]) -> Self {
        Self::start_with(tmp, args, |log| fs::File::create(log).unwrap().into())
    }

    /// `stderr` gets the path where [`Server::log`] reads.
    fn start_with(tmp: &Path, args: &[&str], stderr: fn(&Path) -> Stdio) -> Self {
        Self::start_within(Duration::from_secs(30), tmp, args, stderr)
    }

    fn start_within(
        limit: Duration,
        tmp: &Path,
        args: &[&str],
        stderr: fn(&Path) -> Stdio,
    ) -> Self {
        // Another test may take the free port first.
        (0..5)
            .find_map(|_| Self::start_on_a_free_port(limit, tmp, args, stderr))
            .expect("a free port")
    }

    fn start_on_a_free_port(
        limit: Duration,
        tmp: &Path,
        args: &[&str],
        stderr: fn(&Path) -> Stdio,
    ) -> Option<Self> {
        let addr = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .to_string();
        let log = tmp.join(format!("server-{}.log", addr.replace(':', "-")));
        let mut all = vec!["--addr", addr.as_str()];
        all.extend(args);
        let child = gesso(&all)
            .stdout(Stdio::null())
            .stderr(stderr(&log))
            .spawn()
            .unwrap();
        let mut server = Self { child, addr, log };
        let started = Instant::now();
        while server.get("/healthz").0 != 200 {
            if server.child.try_wait().unwrap().is_some() {
                let log = server.log();
                assert!(log.contains("already in use"), "stopped: {log}");
                return None;
            }
            assert!(started.elapsed() < limit, "{}", server.log());
            std::thread::sleep(Duration::from_millis(30));
        }
        Some(server)
    }

    fn get(&self, path: &str) -> (u16, String) {
        let Ok(mut stream) = TcpStream::connect(&self.addr) else {
            return (0, String::new());
        };
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        write!(
            stream,
            "GET {path} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
            self.addr
        )
        .unwrap();
        let mut bytes = Vec::new();
        let _ = stream.read_to_end(&mut bytes);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let status = text
            .split(' ')
            .nth(1)
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        (status, text)
    }

    fn log(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const PAGE: &str = "01MAFBXSMBHPK0093D2ET2C9RJ";

async fn open(data: &Path) -> SqlitePool {
    fs::create_dir_all(data).unwrap();
    gesso_db::connect(&format!("sqlite://{}/gesso.db", data.display()))
        .await
        .unwrap()
}

/// A site with one published home page, and nothing in `public/`.
async fn published_site(data: &Path) -> SqlitePool {
    let pool = open(data).await;
    sqlx::query("INSERT INTO sites (id, name, domain, settings_json, created_at) VALUES ('01MAFBXSM8Z8RPHQB0YX3WWY50', 'Shop', 'shop.test', '{}', 0)")
        .execute(&pool)
        .await
        .unwrap();
    let tree = r#"{"id":"root","kind":"section","children":[]}"#;
    sqlx::query(
        "INSERT INTO pages (id, site_id, slug, title, tree_json, seo_json, updated_at)
         VALUES (?, '01MAFBXSM8Z8RPHQB0YX3WWY50', '', 'First title', ?, '{}', 0)",
    )
    .bind(PAGE)
    .bind(tree)
    .execute(&pool)
    .await
    .unwrap();
    gesso_db::published::publish_page(&pool, PAGE)
        .await
        .unwrap();
    pool
}

async fn rename_page(data: &Path, title: &str) {
    let pool = open(data).await;
    sqlx::query("UPDATE pages SET title = ?")
        .bind(title)
        .execute(&pool)
        .await
        .unwrap();
    gesso_db::published::publish_page(&pool, PAGE)
        .await
        .unwrap();
    pool.close().await;
}

#[tokio::test]
async fn the_public_site_is_built_at_startup_and_follows_a_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("my data");
    let dir = data.to_str().unwrap();
    published_site(&data).await.close().await;
    let archive = data.join("backups/gesso-1.tar.gz");
    let archive = archive.to_str().unwrap();

    {
        let server = Server::start(tmp.path(), &["--data-dir", dir]);
        let (status, page) = server.get("/");
        assert_eq!(status, 200, "{}", server.log());
        assert!(page.contains("First title"), "{page}");
        fs::create_dir_all(data.join("backups")).unwrap();
        let out = run(&["backup", "--data-dir", dir, "--out", archive]);
        assert!(out.status.success(), "{}", stderr(&out));

        let refused = problem(&["restore", "--yes", "--data-dir", dir, archive]);
        assert!(refused.contains("Gesso is running"), "{refused}");
    }

    rename_page(&data, "Second title").await;
    assert!(Server::start(tmp.path(), &["--data-dir", dir])
        .get("/")
        .1
        .contains("Second title"));

    let asks = problem(&["restore", "--data-dir", dir, archive]);
    assert!(asks.contains("--yes"), "{asks}");
    let out = run(&["restore", "--yes", "--data-dir", dir, archive]);
    assert!(out.status.success(), "{}", stderr(&out));
    let summary = String::from_utf8(out.stdout).unwrap();
    assert!(summary.contains("pre-restore-"), "{summary}");
    assert!(Path::new(archive).is_file(), "the backup is still there");

    let server = Server::start(tmp.path(), &["--data-dir", dir]);
    assert!(
        server.get("/").1.contains("First title"),
        "{}",
        server.log()
    );
    assert!(server.log().contains("it did not match the database"));
}

#[tokio::test]
async fn a_current_public_folder_is_not_built_again() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let args = ["--data-dir", data.to_str().unwrap()];
    published_site(&data).await.close().await;
    assert!(Server::start(tmp.path(), &args)
        .log()
        .contains("building the public site"));
    let again = Server::start(tmp.path(), &args);
    assert!(!again.log().contains("building"), "{}", again.log());
    drop(again);

    fs::remove_file(data.join("public/robots.txt")).unwrap();
    let repaired = Server::start(tmp.path(), &args);
    // Visitors had the pages before somebody looked at every file.
    let started = Instant::now();
    while repaired.get("/robots.txt").0 != 200
        || !repaired.log().contains("rendered=0 changed=true")
    {
        let log = repaired.log();
        assert!(started.elapsed() < Duration::from_secs(30), "{log}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// While something else holds the folder, nobody can look whether it is up to
/// date. Visitors get it at once when the database says so, and only then.
#[tokio::test]
async fn visitors_do_not_wait_for_the_look_at_a_current_site() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let args = ["--data-dir", data.to_str().unwrap()];
    published_site(&data).await.close().await;
    drop(Server::start(tmp.path(), &args));

    let hold = || {
        let lock = fs::File::create(data.join(".public.gesso-lock")).unwrap();
        lock.lock().unwrap();
        lock
    };
    let held = hold();
    let started = Instant::now();
    let server = Server::start(tmp.path(), &args);
    assert!(server.get("/").1.contains("First title"));
    // A look would have waited half a minute for the folder.
    assert!(started.elapsed() < Duration::from_secs(20));
    drop((server, held));

    rename_page(&data, "Second title").await;
    let held = hold();
    let wait = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        drop(held);
    });
    let server = Server::start(tmp.path(), &args);
    assert!(server.get("/").1.contains("Second title"));
    wait.join().unwrap();
}

/// Every file below `dir` and what is in it.
fn contents(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut found = std::collections::BTreeMap::new();
    let mut folders = vec![dir.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let body = fs::read(&path).unwrap();
            found.insert(path.strip_prefix(dir).unwrap().to_owned(), body);
        }
    }
    found
}

/// Whether somebody changes the published folder. The file of the lock is gone
/// afterwards, but on Windows it stays, and only the lock itself tells.
fn publishing(data: &Path) -> bool {
    let lock = data.join(".public.gesso-lock");
    let held = match fs::OpenOptions::new().write(true).open(&lock) {
        Ok(file) if cfg!(windows) => file.try_lock().is_err(),
        _ => lock.exists(),
    };
    held || data.join(".public.gesso-unfinished").exists()
}

/// A change of every page of a large site is cut off by `kill -9`. Visitors get
/// whole pages of before or of after, and the next start makes the rest.
#[tokio::test]
async fn a_large_change_that_is_killed_is_finished_by_the_next_start() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let args = ["--data-dir", data.to_str().unwrap()];
    let pool = published_site(&data).await;
    sqlx::query(
        "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 2500)
         INSERT INTO pages (id, site_id, slug, title, tree_json, seo_json, updated_at, published_slug,
                            published_title, published_tree_json, published_seo_json, published_at)
         SELECT printf('01MAFBXSMBHPK0093D2EP%05d', i), site_id, 'page-' || i, 'Page ' || i, tree_json, '{}', 0,
                'page-' || i, 'Page ' || i, tree_json, '{}', 1 FROM pages, n WHERE id = ?",
    )
    .bind(PAGE)
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;
    let public = data.join("public");
    let unfinished = data.join(".public.gesso-unfinished");
    let long = Duration::from_secs(90);
    let settle = |server: &Server| {
        let started = Instant::now();
        while publishing(&data) {
            assert!(started.elapsed() < long, "{}", server.log());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    // With no build at all the server itself waits up to 30 seconds for one.
    settle(&Server::start_within(long, tmp.path(), &args, |log| {
        fs::File::create(log).unwrap().into()
    }));

    let pool = open(&data).await;
    sqlx::query("UPDATE sites SET domain = 'garden.test'")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
    let mut server = Server::start(tmp.path(), &args);
    // It answers as soon as the front page is new.
    let home = server.get("/").1;
    assert!(home.contains("garden.test"), "{home} {}", server.log());
    assert!(unfinished.exists(), "{}", server.log());
    server.child.kill().unwrap();
    server.child.wait().unwrap();
    assert!(unfinished.exists());
    let mut old = 0;
    for (rel, body) in contents(&public) {
        if rel.extension().is_some_and(|kind| kind == "html") {
            let body = String::from_utf8(body).unwrap();
            assert!(body.trim_end().ends_with("</html>"), "{}", rel.display());
            old += usize::from(!body.contains("garden.test"));
        }
    }
    assert!(old > 0, "nothing was left to do");
    let copy = tmp.path().join("copy");
    let out = ["--out", copy.to_str().unwrap()];

    settle(&Server::start(tmp.path(), &args));
    let made = run(&["publish", args[0], args[1], out[0], out[1]]);
    assert!(made.status.success(), "{}", stderr(&made));
    let (live, whole) = (contents(&public), contents(&copy));
    assert!(live.keys().eq(whole.keys()));
    for (rel, body) in &live {
        assert!(whole[rel] == *body, "{}", rel.display());
    }
    let beside = names(&data);
    assert!(
        !beside.iter().any(|name| name.contains("gesso-new")),
        "{beside:?}"
    );
}

#[tokio::test]
async fn reset_owner_prints_a_one_time_link_beside_a_running_server() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let dir = data.to_str().unwrap();
    let missing = problem(&["reset-owner", "--data-dir", dir]);
    assert!(missing.contains("no database"), "{missing}");
    assert!(!data.exists());

    let server = Server::start(
        tmp.path(),
        &["--data-dir", dir, "--origin", "http://localhost:7000"],
    );
    let nobody = problem(&["reset-owner", "--data-dir", dir]);
    assert!(nobody.contains("nobody owns"), "{nobody}");
    let pool = open(&data).await;
    for (id, role) in [("ada", "owner"), ("bob", "editor")] {
        sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES (?, ?, ?, 0)")
            .bind(id)
            .bind(id)
            .bind(role)
            .execute(&pool)
            .await
            .unwrap();
    }
    let refused = problem(&["reset-owner", "--data-dir", dir, "--user", "bob"]);
    assert!(refused.contains("no owner is called"), "{refused}");

    let out = run(&["reset-owner", "--data-dir", dir]);
    assert!(out.status.success(), "{}", stderr(&out));
    let text = String::from_utf8(out.stdout).unwrap();
    let token = text
        // The address of the server, not this command's default.
        .split("http://localhost:7000/editor/?reset#")
        .nth(1)
        .and_then(|t| t.split_whitespace().next())
        .unwrap_or_else(|| panic!("{text}"));
    assert_eq!(token.len(), 43, "{text}");
    let stored: Vec<u8> =
        sqlx::query_scalar("SELECT token_hash FROM password_resets WHERE user_id = 'ada'")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(stored, sha2::Sha256::digest(token.as_bytes()).to_vec());
    pool.close().await;
    assert_eq!(server.get("/healthz").0, 200);
}

/// Bring a database to the state an older Gesso left it in.
async fn old_database(data: &Path, tmp: &Path, last: &str) {
    let steps = tmp.join("old-migrations");
    fs::create_dir_all(&steps).unwrap();
    let all = Path::new(env!("CARGO_MANIFEST_DIR")).join("../gesso-db/migrations");
    for entry in fs::read_dir(all).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name().to_str().unwrap() < last {
            fs::copy(entry.path(), steps.join(entry.file_name())).unwrap();
        }
    }
    fs::create_dir_all(data).unwrap();
    let file = gesso_db::Database::File(data.join("gesso.db"));
    let pool = gesso_db::open::open(&file, true).await.unwrap();
    sqlx::migrate::Migrator::new(steps)
        .await
        .unwrap()
        .run(&pool)
        .await
        .unwrap();
    pool.close().await;
}

#[tokio::test]
async fn an_upgrade_names_the_copy_that_still_holds_plain_secrets() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let dir = data.to_str().unwrap();
    old_database(&data, tmp.path(), "0020").await;
    let file = gesso_db::Database::File(data.join("gesso.db"));
    let pool = gesso_db::open::open(&file, false).await.unwrap();
    sqlx::query(
        "INSERT INTO webhooks (id, url, events, nonce, ciphertext, enabled, created_at, updated_at)
         VALUES ('w', 'https://hooks.example.com/T0/plain-token-value', '[\"page.published\"]',
                 zeroblob(12), zeroblob(32), 1, 0, 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;

    let server = Server::start(tmp.path(), &["--data-dir", dir]);
    let log = server.log();
    drop(server);
    let backups = fs::read_dir(data.join("backups")).unwrap();
    let copy = backups.map(|e| e.unwrap().path()).next().unwrap();
    let bytes = fs::read(&copy).unwrap();
    assert!(bytes.windows(17).any(|w| w == b"plain-token-value"));
    let told = log.lines().find(|line| line.contains("plain text"));
    assert!(told.is_some_and(|line| line.contains(copy.to_str().unwrap())));
    // Only the start that encrypted them says so.
    let server = Server::start(tmp.path(), &["--data-dir", dir]);
    assert!(!server.log().contains("plain text"), "{}", server.log());
}

#[tokio::test]
async fn an_upgrade_keeps_a_copy_that_can_be_restored() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let dir = data.to_str().unwrap();
    let backups = data.join("backups");
    fs::create_dir_all(&backups).unwrap();
    for day in ["01", "02", "03"] {
        fs::write(
            backups.join(format!("pre-upgrade-202001{day}-000000-schema3.db")),
            b"",
        )
        .unwrap();
    }
    fs::write(backups.join("gesso-1.tar.gz"), b"a backup").unwrap();
    old_database(&data, tmp.path(), "0020").await;

    // A command that only reads does not upgrade behind the server's back.
    let server = Server::start(tmp.path(), &["--data-dir", dir]);
    assert!(
        server.log().contains("upgrading the database"),
        "{}",
        server.log()
    );
    drop(server);

    let mut copies: Vec<String> = fs::read_dir(&backups)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    copies.sort();
    assert_eq!(copies.len(), 4, "{copies:?}");
    assert_eq!(copies[0], "gesso-1.tar.gz");
    assert!(copies[1].starts_with("pre-upgrade-20200102"), "{copies:?}");
    assert!(copies[3].ends_with("-schema19.db"), "{copies:?}");

    // What a user does after going back to the older program.
    let pool = open(&data).await;
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
         VALUES (9999, 'future', 1, x'00', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;
    let told = problem(&["--addr", "127.0.0.1:0", "--data-dir", dir]);
    assert!(
        told.contains("newer Gesso") && told.contains(&copies[3]),
        "{told}"
    );
    let copy = backups.join(&copies[3]);
    let out = run(&[
        "restore",
        "--yes",
        "--data-dir",
        dir,
        copy.to_str().unwrap(),
    ]);
    assert!(out.status.success(), "{}", stderr(&out));
    Server::start(tmp.path(), &["--data-dir", dir]);
}

/// As the page about updates has it. The first public version only knows that a step
/// is missing: it names no copy, and cannot read one.
#[tokio::test]
async fn the_way_back_to_the_first_public_version_is_the_one_of_the_docs() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let args = ["--data-dir", data.to_str().unwrap()];
    // What ed2ef9e has.
    old_database(&data, tmp.path(), "0026").await;
    let file = gesso_db::Database::File(data.join("gesso.db"));
    let old_program = || async {
        let steps = sqlx::migrate::Migrator::new(tmp.path().join("old-migrations"));
        let pool = gesso_db::open::open(&file, false).await.unwrap();
        let started = steps.await.unwrap().run(&pool).await;
        let name = sqlx::query_scalar::<_, String>("SELECT value FROM meta WHERE key = 'note'")
            .fetch_optional(&pool)
            .await
            .unwrap();
        pool.close().await;
        started.map(|()| name)
    };
    let pool = gesso_db::open::open(&file, false).await.unwrap();
    sqlx::query("INSERT INTO meta (key, value) VALUES ('note', 'from before')")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
    drop(Server::start(tmp.path(), &args));
    let refused = old_program().await.unwrap_err();
    assert!(
        matches!(refused, sqlx::migrate::MigrateError::VersionMissing(26)),
        "{refused:?}"
    );

    // Restore first, with the program that is there, and only then the old one.
    let page = docs("update.md");
    let way = page
        .split("## Go back to the version before")
        .nth(1)
        .unwrap();
    let at = |text: &str| way.find(text).unwrap_or_else(|| panic!("no {text:?}"));
    assert!(at("Stop Gesso") < at("gesso restore"));
    assert!(at("gesso restore") < at("Put the old program back"));
    let mut words = documented("update.md", "gesso restore ");
    let named = words.pop().unwrap();
    let (folder, _) = named.rsplit_once('/').unwrap();
    let [copy] = &names(&tmp.path().join(folder))[..] else {
        panic!("one copy");
    };
    assert!(copy.starts_with("pre-upgrade-") && copy.ends_with("-schema25.db"));
    let out = gesso(&["restore", "--yes"])
        .args(words)
        .arg(format!("{folder}/{copy}"))
        .current_dir(tmp.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(old_program().await.unwrap().as_deref(), Some("from before"));
}

#[tokio::test]
async fn startup_problems_are_one_line_with_advice() {
    let tmp = tempfile::tempdir().unwrap();
    let path = |name: &str| tmp.path().join(name).to_str().unwrap().to_owned();
    let data = path("data");
    let server = Server::start(tmp.path(), &["--data-dir", &data]);

    let said = problem(&["--addr", &server.addr, "--data-dir", &path("other")]);
    assert!(
        said.contains("already in use") && said.contains("--addr"),
        "{said}"
    );
    assert!(
        !Path::new(&path("other")).join("gesso.db").exists(),
        "a wrong port must not create a database"
    );

    let said = problem(&["--addr", "127.0.0.1:0", "--data-dir", &data]);
    assert!(
        said.contains("another Gesso") && said.contains("--data-dir"),
        "{said}"
    );

    fs::write(path("file"), b"x").unwrap();
    let said = problem(&["--addr", "127.0.0.1:0", "--data-dir", &path("file")]);
    assert!(said.contains("is a file"), "{said}");

    fs::create_dir(path("photos")).unwrap();
    fs::write(Path::new(&path("photos")).join("cat.jpg"), b"meow").unwrap();
    let (d, p) = (path("d1"), path("photos"));
    let said = problem(&[
        "--addr",
        "127.0.0.1:0",
        "--data-dir",
        &d,
        "--public-dir",
        &p,
    ]);
    assert!(
        said.contains("public folder") && said.contains("--public-dir"),
        "{said}"
    );
    assert!(Path::new(&p).join("cat.jpg").is_file());

    let said = problem(&["--data-dir", &d, "--origin", "http://cms.example.com"]);
    assert!(said.contains("https://cms.example.com"), "{said}");
    let said = problem(&["--data-dir", &d, "--origin", "https://cms.example.com"]);
    assert!(said.contains("--rp-id cms.example.com"), "{said}");

    fs::create_dir(path("junk")).unwrap();
    fs::write(Path::new(&path("junk")).join("gesso.db"), vec![b'x'; 4096]).unwrap();
    let said = problem(&["--addr", "127.0.0.1:0", "--data-dir", &path("junk")]);
    assert!(
        said.contains("damaged") && said.contains("gesso restore"),
        "{said}"
    );

    let said = problem(&[
        "publish",
        "--data-dir",
        &path("nothing"),
        "--out",
        &path("out"),
    ]);
    assert!(said.contains("no database"), "{said}");
    assert!(!Path::new(&path("nothing")).exists());
}

#[cfg(unix)]
#[tokio::test]
async fn an_unwritable_folder_is_explained() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let locked = tmp.path().join("locked");
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
    if fs::write(locked.join("probe"), b"").is_ok() {
        return; // root ignores permissions
    }
    let inside = locked.join("data");
    let said = problem(&[
        "--addr",
        "127.0.0.1:0",
        "--data-dir",
        inside.to_str().unwrap(),
    ]);
    assert!(said.contains("cannot write to the data folder"), "{said}");
    let data = tmp.path().join("data");
    let public = locked.join("public");
    let said = problem(&[
        "--addr",
        "127.0.0.1:0",
        "--data-dir",
        data.to_str().unwrap(),
        "--public-dir",
        public.to_str().unwrap(),
    ]);
    assert!(said.contains("cannot use the public folder"), "{said}");
}

#[cfg(unix)]
#[tokio::test]
async fn data_is_private_and_logs_are_plain() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let server = Server::start(tmp.path(), &["--data-dir", data.to_str().unwrap()]);
    assert_eq!(mode(&data), 0o700);
    for file in ["gesso.db", "gesso.db-wal", "gesso.db-shm", "gesso.lock"] {
        assert_eq!(mode(&data.join(file)), 0o600, "{file}");
    }
    let log = server.log();
    assert!(log.contains("listening on"), "{log}");
    assert!(!log.contains('\u{1b}'), "{log}");
    assert!(log.contains("Setup token"), "{log}");
}

/// A log that takes nothing any more, such as a file on a full disk or a pipe
/// that nobody reads, costs its lines and nothing else.
/// Windows gives the first thread of a program 1 MB of stack, and the server
/// needs more in a build for tests. Here the shell takes the rest away.
#[cfg(unix)]
#[test]
fn a_small_stack_as_on_windows_is_enough() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let log = tmp.path().join("log");
    let mut child = Command::new("sh")
        .args(["-c", "ulimit -s 1024 && exec \"$0\" \"$@\""])
        .args([env!("CARGO_BIN_EXE_gesso"), "--addr", "127.0.0.1:0"])
        .args(["--data-dir", data.to_str().unwrap()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(fs::File::create(&log).unwrap())
        .spawn()
        .unwrap();
    let started = Instant::now();
    let said = || fs::read_to_string(&log).unwrap();
    while !said().contains(" listening on ") {
        let ended = child.try_wait().unwrap();
        let late = started.elapsed() > Duration::from_secs(30);
        if ended.is_some() || late {
            let _ = child.kill();
            panic!("{ended:?}: {}", said());
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    child.kill().unwrap();
    child.wait().unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn a_log_that_cannot_be_written_does_not_stop_the_site() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    published_site(&data).await.close().await;
    let args = ["--data-dir", data.to_str().unwrap()];
    let owner = tmp.path().join("nobody owns this yet");
    let greets = ["--data-dir", owner.to_str().unwrap()];
    for (args, path) in [(args, "/"), (greets, "/editor/")] {
        let mut server = Server::start_with(tmp.path(), &args, |_| {
            let (reader, writer) = std::io::pipe().unwrap();
            drop(reader);
            writer.into()
        });
        for n in 0..40 {
            assert_eq!(server.get(path).0, 200, "{path} {n}");
        }
        let id = server.child.id().to_string();
        let kill = Command::new("kill").args(["-TERM", &id]).status();
        assert!(kill.unwrap().success());
        assert_eq!(server.child.wait().unwrap().code(), Some(0), "{path}");
    }
}

#[tokio::test]
async fn json_logs_are_one_object_per_line() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let args = ["--log-format", "json", "--data-dir", data.to_str().unwrap()];
    let server = Server::start(tmp.path(), &args);
    let log = server.log();
    let lines: Vec<Value> = log
        .lines()
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("{e}: {l}")))
        .collect();
    assert!(lines.iter().any(|l| l["setup_token"].is_string()));
    assert!(lines.iter().all(|l| l["level"].is_string()));

    // The failure is an object too.
    let mut all = vec!["--addr", server.addr.as_str()];
    all.extend(args);
    let out = run(&all);
    let last: Value = serde_json::from_str(stderr(&out).lines().last().unwrap()).unwrap();
    assert_eq!(last["level"], "ERROR");
}

fn docs(page: &str) -> String {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs-site/content/run");
    fs::read_to_string(Path::new(folder).join(page)).unwrap()
}

/// The command of a page of the docs that begins like this, without the program.
fn documented(page: &str, start: &str) -> Vec<String> {
    let page = docs(page);
    let found: Vec<&str> = page
        .lines()
        .filter_map(|line| line.strip_prefix(start))
        .collect();
    let [one] = found[..] else {
        panic!("{start}: {found:?}");
    };
    one.split_whitespace().map(str::to_owned).collect()
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

/// As the docs have it for every night, on a server and in the container.
#[cfg(unix)]
#[tokio::test]
async fn the_backup_of_the_docs_works_night_after_night() {
    use std::os::unix::fs::PermissionsExt;
    let compose = "docker compose -f deploy/docker-compose.yml exec -T gesso /gesso ";
    for (start, in_container) in [("gesso backup ", false), (compose, true)] {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let data = home.join("data");
        published_site(&data).await.close().await;
        let mut args = documented("backup.md", start);
        if !in_container {
            args.insert(0, "backup".to_owned());
        }
        let keep: usize = args.last().unwrap().parse().unwrap();
        let args: Vec<String> = args
            .iter()
            .map(|arg| arg.replace("/data/", &format!("{}/", data.display())))
            .collect();
        let backups = match in_container {
            true => data.join("backups"),
            false => home.join("backups"),
        };
        // In the container only the folder with the data can be written to.
        let elsewhere = home.join("read-only");
        fs::create_dir(&elsewhere).unwrap();
        fs::set_permissions(&elsewhere, fs::Permissions::from_mode(0o555)).unwrap();
        let night = || {
            let mut command = gesso(&args.iter().map(String::as_str).collect::<Vec<_>>());
            if in_container {
                command.current_dir(&elsewhere).env("GESSO_DATA_DIR", &data);
                for name in ["HOME", "TMPDIR", "SQLITE_TMPDIR"] {
                    command.env(name, &data);
                }
            } else {
                command.current_dir(home);
            }
            command.output().unwrap()
        };
        let nightly = |names: Vec<String>| -> Vec<String> {
            let made = |n: &String| n.starts_with("gesso-2");
            names.into_iter().filter(made).collect()
        };

        let first = night();
        assert!(first.status.success(), "{}", stderr(&first));
        let oldest = nightly(names(&backups));
        assert_eq!(oldest.len(), 1);
        rename_page(&data, "Second night").await;
        let second = night();
        assert!(second.status.success(), "{}", stderr(&second));
        let both = nightly(names(&backups));
        assert_eq!(both.len(), 2);
        assert_eq!(both[0], oldest[0]);

        // Weeks later.
        for day in 1..=keep {
            let old = format!("gesso-202001{day:02}-030000.tar.gz");
            fs::write(backups.join(old), b"old").unwrap();
        }
        let later = night();
        assert!(later.status.success(), "{}", stderr(&later));
        let left = nightly(names(&backups));
        assert_eq!(left.len(), keep);
        assert!(left.contains(&both[1]));
        assert!(!left.contains(&"gesso-20200101-030000.tar.gz".to_owned()));

        // Go back to the first night.
        let archive = backups.join(&oldest[0]);
        let mut back = gesso(&["restore", "--yes", "--data-dir"]);
        let back = back.arg(&data).arg(&archive).output().unwrap();
        assert!(back.status.success(), "{}", stderr(&back));
        let pool = open(&data).await;
        let title: String = sqlx::query_scalar("SELECT title FROM pages")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(title, "First title");
        pool.close().await;
    }
}

/// While Gesso runs, and without replacing a file that is there.
#[tokio::test]
async fn all_content_is_written_to_a_zip() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    published_site(&data).await.close().await;
    let out = tmp.path().join("new/folder/content.zip");
    let (dir, file) = (data.display().to_string(), out.display().to_string());
    let args = ["export", "--data-dir", &dir, "--out", &file];
    let done = run(&args);
    assert!(done.status.success(), "{}", stderr(&done));
    let said = String::from_utf8_lossy(&done.stdout).into_owned();
    assert!(said.starts_with("wrote 1 page(s), 0 item(s)"), "{said}");
    let bytes = fs::read(&out).unwrap();
    assert!(bytes.starts_with(b"PK"));
    let holds = |name: &str| {
        bytes
            .windows(name.len())
            .any(|part| part == name.as_bytes())
    };
    assert!(["README.txt", "site.json", "pages.json", "media.json"]
        .iter()
        .all(|name| holds(name)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&out).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "drafts are in it");
    }

    let again = problem(&args);
    assert!(again.contains("exists already"), "{again}");
    assert_eq!(fs::read(&out).unwrap(), bytes);

    let nobody = [
        "export",
        "--data-dir",
        &dir,
        "--out",
        "x.zip",
        "--site",
        "other.test",
    ];
    assert!(problem(&nobody).contains("other.test"));
    assert!(!Path::new("x.zip").exists());
    let uploads = fs::read_dir(data.join("uploads")).map_or(0, Iterator::count);
    assert_eq!(uploads, 0, "nothing unfinished stays");
}

/// A file in the media library that a compressor cannot make smaller.
fn large_file(data: &Path, bytes: u64) {
    let mut n = 1_u64;
    let noise: Vec<u8> = (0..bytes / 8)
        .flat_map(|_| {
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            n.to_le_bytes()
        })
        .collect();
    fs::create_dir_all(data.join("media")).unwrap();
    fs::write(data.join("media/large.bin"), noise).unwrap();
}

/// Ctrl+C, the time limit of a scheduler, and a program that is killed.
#[cfg(unix)]
#[tokio::test]
async fn a_backup_that_is_stopped_leaves_nothing_behind() {
    let tmp = tempfile::tempdir().unwrap();
    let (data, dir) = (tmp.path().join("data"), tmp.path().join("backups"));
    published_site(&data).await.close().await;
    large_file(&data, 24 << 20);
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("gesso-20200101-030000.tar.gz"), b"good").unwrap();
    let hidden = |dir: &Path| -> Vec<String> {
        let names = names(dir).into_iter();
        names.filter(|name| name.starts_with('.')).collect()
    };
    let begin = || {
        let mut backup = gesso(&["backup", "--keep", "1"]);
        backup.args([Path::new("--data-dir"), &data, Path::new("--dir"), &dir]);
        backup.stdout(Stdio::null()).stderr(Stdio::piped());
        backup.spawn().unwrap()
    };
    let stop = |signal: &str| {
        let child = begin();
        let from = Instant::now();
        while !hidden(&dir).iter().any(|name| name.contains("-tar-")) {
            assert!(from.elapsed() < Duration::from_secs(30), "no backup");
            std::thread::sleep(Duration::from_millis(5));
        }
        let id = child.id().to_string();
        assert!(Command::new("kill")
            .args([signal, &id])
            .status()
            .unwrap()
            .success());
        child.wait_with_output().unwrap()
    };
    for signal in ["-INT", "-TERM"] {
        let out = stop(signal);
        assert!(!out.status.success());
        assert!(stderr(&out).contains("gesso: stopped"), "{}", stderr(&out));
        assert_eq!(hidden(&data), [""; 0], "{signal}");
        assert_eq!(names(&dir), ["gesso-20200101-030000.tar.gz"], "{signal}");
    }

    // One that is killed cannot clear up, so the next one does.
    stop("-KILL");
    assert_eq!(hidden(&data).len(), 2, "{:?}", hidden(&data));
    assert_eq!(hidden(&dir).len(), 2, "{:?}", hidden(&dir));
    let next = begin().wait_with_output().unwrap();
    assert!(next.status.success(), "{}", stderr(&next));
    assert_eq!(hidden(&data), [""; 0]);
    assert_eq!(names(&dir).len(), 1);

    // Gesso clears up in its own folder when it starts, but not after a backup that
    // is still at work.
    stop("-KILL");
    assert_eq!(hidden(&data).len(), 2);
    let args = ["--data-dir", data.to_str().unwrap()];
    drop(Server::start(tmp.path(), &args));
    let ours = |name: &String| name.contains("-vac-") || name.contains("-at-work-");
    assert_eq!(hidden(&data).iter().filter(|name| ours(name)).count(), 0);
    let beside = begin();
    while !hidden(&dir).iter().any(|name| name.contains("-tar-")) {
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(Server::start(tmp.path(), &args));
    let beside = beside.wait_with_output().unwrap();
    assert!(beside.status.success(), "{}", stderr(&beside));
}

/// The disk is full in the middle: no file can grow any further.
#[cfg(unix)]
#[tokio::test]
async fn a_backup_that_breaks_off_removes_nothing_and_says_so() {
    let tmp = tempfile::tempdir().unwrap();
    let (data, dir) = (tmp.path().join("data"), tmp.path().join("backups"));
    published_site(&data).await.close().await;
    let database = fs::metadata(data.join("gesso.db")).unwrap().len();
    large_file(&data, database * 8);
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("gesso-20200101-030000.tar.gz"), b"good").unwrap();

    // In blocks of 512 or 1024 bytes, whichever this shell has.
    let limit = (database * 2 / 512).to_string();
    let out = Command::new("sh")
        .args([
            "-c",
            "trap '' XFSZ; ulimit -f \"$1\"; shift; exec \"$@\"",
            "sh",
        ])
        .args([&limit, env!("CARGO_BIN_EXE_gesso"), "backup", "--keep", "1"])
        .args([Path::new("--data-dir"), &data, Path::new("--dir"), &dir])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(stderr(&out).contains("gesso: "), "{}", stderr(&out));
    assert_eq!(names(&dir), ["gesso-20200101-030000.tar.gz"]);
    let left = names(&data).into_iter().filter(|n| n.contains("-vac-"));
    assert_eq!(left.count(), 0);
}

/// `kill -9` at any moment of a restore. The next start has a whole site: the one
/// from before, or the one of the backup, with the pictures that belong to it.
#[tokio::test]
async fn a_restore_that_is_killed_leaves_a_whole_site() {
    let tmp = tempfile::tempdir().unwrap();
    let old = tmp.path().join("old");
    let archive = tmp.path().join("gesso.tar.gz");
    let archive = archive.to_str().unwrap();
    let picture = |data: &Path, name: &str| {
        fs::create_dir_all(data.join("media")).unwrap();
        fs::write(data.join("media").join(name), vec![b'x'; 2_000_000]).unwrap();
    };
    published_site(&old).await.close().await;
    picture(&old, "of-the-backup.png");
    let made = ["backup", "--data-dir", old.to_str().unwrap()];
    let made = run(&[made[0], made[1], made[2], "--out", archive]);
    assert!(made.status.success(), "{}", stderr(&made));
    rename_page(&old, "Second title").await;
    fs::remove_file(old.join("media/of-the-backup.png")).unwrap();
    picture(&old, "of-today.png");

    let fresh = |at: usize| {
        let data = tmp.path().join(format!("data-{at}"));
        for (rel, body) in contents(&old) {
            let to = data.join(rel);
            fs::create_dir_all(to.parent().unwrap()).unwrap();
            fs::write(to, body).unwrap();
        }
        data
    };
    let restore = |data: &Path| {
        let args = ["restore", "--yes", "--data-dir", data.to_str().unwrap()];
        let mut child = gesso(&[args[0], args[1], args[2], args[3], archive])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let started = Instant::now();
        move |after: Option<Duration>, mark: Option<&Path>| loop {
            if child.try_wait().unwrap().is_some() {
                return (started.elapsed(), true);
            }
            let now = after.is_some_and(|after| started.elapsed() >= after)
                || mark.is_some_and(Path::exists);
            if now {
                child.kill().unwrap();
                return (started.elapsed(), child.wait().unwrap().success());
            }
            std::hint::spin_loop();
        }
    };
    let whole = |data: &Path| {
        let server = Server::start(tmp.path(), &["--data-dir", data.to_str().unwrap()]);
        let home = server.get("/").1;
        let there = |name: &str| data.join("media").join(name).is_file();
        let media = (there("of-the-backup.png"), there("of-today.png"));
        let beside = names(data);
        let left = beside.iter().any(|name| {
            ["-incoming-", "-journal-", "-arriving-", ".gesso-restore"]
                .iter()
                .any(|part| name.contains(part))
        });
        assert!(!left, "{beside:?} {}", server.log());
        match home.contains("First title") {
            true => assert_eq!(media, (true, false), "{}", server.log()),
            false => {
                assert!(home.contains("Second title"), "{home} {}", server.log());
                assert_eq!(media, (false, true), "{}", server.log());
            }
        }
        home.contains("First title")
    };

    // The first one can take far longer than all that follow, and then each of them
    // would be done before it is killed.
    let mut takes = Duration::MAX;
    for at in [0, 13, 14] {
        let data = fresh(at);
        takes = takes.min(restore(&data)(None, None).0);
        assert!(whole(&data));
    }
    let (mut before, mut after, mut halfway) = (0, 0, 0);
    let mut count = |new: bool| match new {
        true => after += 1,
        false => before += 1,
    };
    for at in 1..=12 {
        let data = fresh(at);
        // The renames are the last and shortest part: half of them wait for it.
        let journal = data.join(".gesso-restore.json");
        let (when, mark) = match at % 2 {
            0 => (Some(takes * at as u32 / 13), None),
            _ => (None, Some(&*journal)),
        };
        let (_, done) = restore(&data)(when, mark);
        halfway += usize::from(!done && journal.exists());
        count(whole(&data));
    }
    assert!(before > 0 && after > 0, "{before} before, {after} after");
    assert!(halfway > 0, "never between two renames");
}

/// `kill -9` while somebody publishes many pages at once. Each page is wholly
/// online or still a draft, with its line in the activity list, and the next
/// start shows visitors exactly the ones that are.
#[tokio::test]
async fn many_pages_at_once_that_are_cut_off_are_each_whole() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let args = ["--data-dir", data.to_str().unwrap()];
    let pool = published_site(&data).await;
    sqlx::query(
        "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100)
         INSERT INTO pages (id, site_id, slug, title, tree_json, seo_json, updated_at)
         SELECT printf('01MAFBXSMBHPK0093D2EP%05d', i), site_id, 'page-' || i, 'Page ' || i, tree_json, '{}', 0
         FROM pages, n WHERE id = ?",
    )
    .bind(PAGE)
    .execute(&pool)
    .await
    .unwrap();
    sqlx::query("INSERT INTO users (id, name, role, created_at) VALUES ('01MAFBXSMBHPK0093D2ET2C9RK', 'Ada', 'owner', 0)")
        .execute(&pool)
        .await
        .unwrap();
    let token = "a".repeat(43);
    let hash = sha2::Sha256::digest(token.as_bytes());
    let now = gesso_db::now_ms();
    gesso_db::sessions::create(
        &pool,
        &hash,
        "01MAFBXSMBHPK0093D2ET2C9RK",
        now,
        now + 3_600_000,
    )
    .await
    .unwrap();

    let mut server = Server::start(tmp.path(), &args);
    let ids: Vec<String> = (1..=100)
        .map(|at| format!("\"01MAFBXSMBHPK0093D2EP{at:05}\""))
        .collect();
    let body = format!("{{\"action\":\"publish\",\"ids\":[{}]}}", ids.join(","));
    let csrf = "c".repeat(64);
    let mut stream = TcpStream::connect(&server.addr).unwrap();
    write!(
        stream,
        "POST /api/editor/sites/01MAFBXSM8Z8RPHQB0YX3WWY50/pages/bulk HTTP/1.1\r\nHost: {0}\r\n\
         Origin: http://{0}\r\nCookie: __Host-gesso_session={token}; gesso_csrf={csrf}\r\n\
         X-CSRF-Token: {csrf}\r\nContent-Type: application/json\r\nContent-Length: {1}\r\n\r\n{body}",
        server.addr,
        body.len(),
    )
    .unwrap();
    let online = "SELECT count(*) FROM pages WHERE published_at IS NOT NULL";
    let started = Instant::now();
    loop {
        let count: i64 = sqlx::query_scalar(online).fetch_one(&pool).await.unwrap();
        if count > 5 {
            break;
        }
        if started.elapsed() > Duration::from_secs(20) {
            stream
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            let mut said = [0; 2000];
            let read = stream.read(&mut said).unwrap_or(0);
            let said = String::from_utf8_lossy(&said[..read]);
            panic!(
                "nothing went online: {} {}",
                said.split("\r\n\r\n").last().unwrap(),
                server.log()
            );
        }
    }
    server.child.kill().unwrap();
    server.child.wait().unwrap();
    let count: i64 = sqlx::query_scalar(online).fetch_one(&pool).await.unwrap();
    assert!(count < 101, "it was done already");
    let half: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pages WHERE (published_at IS NULL) <> (published_tree_json IS NULL)
             OR (published_at IS NULL) <> (published_title IS NULL)",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(half, 0);
    let noted: i64 = sqlx::query_scalar(
        "SELECT count(DISTINCT p.id) FROM pages p JOIN audit_log a ON a.subject = p.id
         WHERE p.published_at IS NOT NULL AND a.event = 'page.publish'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    // The front page was online before.
    assert_eq!(noted, count - 1);
    pool.close().await;

    let server = Server::start(tmp.path(), &args);
    let last = format!("/page-{}", count - 1);
    assert_eq!(server.get(&last).0, 200, "{}", server.log());
    let started = Instant::now();
    while publishing(&data) {
        assert!(started.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(5));
    }
    let copy = tmp.path().join("copy");
    let made = run(&["publish", args[0], args[1], "--out", copy.to_str().unwrap()]);
    assert!(made.status.success(), "{}", stderr(&made));
    assert!(contents(&data.join("public")) == contents(&copy));
}

/// The day on which a page ends came while the server was off, and the look at
/// the files takes long after the start.
#[tokio::test]
async fn what_ended_while_the_server_was_off_is_not_shown_again() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let args = ["--data-dir", data.to_str().unwrap()];
    let pool = published_site(&data).await;
    for sql in [
        "INSERT INTO pages (id, site_id, slug, title, tree_json, seo_json, updated_at, published_slug,
                            published_title, published_tree_json, published_seo_json, published_at)
         SELECT '01MAFBXSMBHPK0093D2EP00001', site_id, 'offer', 'Offer', tree_json, '{}', 0,
                'offer', 'Offer', tree_json, '{}', 1 FROM pages LIMIT 1",
        "INSERT INTO users (id, name, role, created_at) VALUES ('01MAFBXSMBHPK0093D2ET2C9RK', 'Ada', 'owner', 0)",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    pool.close().await;
    let server = Server::start(tmp.path(), &args);
    assert_eq!(server.get("/offer").0, 200);
    drop(server);

    let pool = open(&data).await;
    let ended = "INSERT INTO end_dates (target_kind, target_id, actor, end_at, due_at, bypass)
         VALUES ('page', '01MAFBXSMBHPK0093D2EP00001', '01MAFBXSMBHPK0093D2ET2C9RK',
                  '2024-01-01T00:00:00.000Z', 1704067200000, 1)";
    sqlx::query(ended).execute(&pool).await.unwrap();
    pool.close().await;
    let lock = fs::File::create(data.join(".public.gesso-lock")).unwrap();
    lock.lock().unwrap();
    let held = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        drop(lock);
    });
    let server = Server::start(tmp.path(), &args);
    assert_eq!(server.get("/offer").0, 404, "{}", server.log());
    held.join().unwrap();
    drop(server);

    // Nothing is due any more, and nobody waits for the look.
    let lock = fs::File::create(data.join(".public.gesso-lock")).unwrap();
    lock.lock().unwrap();
    let server = Server::start(tmp.path(), &args);
    assert_eq!(server.get("/offer").0, 404, "{}", server.log());
}
