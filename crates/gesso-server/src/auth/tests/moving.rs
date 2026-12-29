//! A whole site goes from one server to another and back, over the addresses
//! the first screen and the Backups screen use.

use super::browser::Browser;
use super::*;
use crate::auth::totp;
use crate::backup::restore::Installed;
use crate::config::{Config, Secret};
use crate::datadir::DataLock;
use crate::host::leave;
use crate::startup;
use std::path::{Path, PathBuf};

const OWNER: &str = "owner@example.test";
const TOKEN: &str = "token-for-the-first-screen";
const GZIP: &str = "application/gzip";

/// A server with a data folder, put together as `serve` does it.
struct Server {
    env: Env,
    /// As from the command line.
    config: Config,
    _lock: Option<DataLock>,
}

impl Server {
    async fn open(dir: &Path, change: impl FnOnce(&mut Config)) -> Self {
        let mut config = test_config();
        config.data_dir = dir.join("data");
        config.database_url = None;
        config.secret = None;
        config.public_dir = None;
        config.origin = ORIGIN.into();
        config.setup_token = Some(Secret::new(TOKEN));
        config.rate_limit_burst = 10_000;
        change(&mut config);
        Self::start(config, None, None).await
    }

    async fn start(
        mut config: Config,
        lock: Option<DataLock>,
        installed: Option<Installed>,
    ) -> Self {
        let lock = lock.or_else(|| Some(startup::claim_data_dir(&config).unwrap()));
        let state = crate::start(&mut config, installed).await.unwrap();
        let app = crate::http::app_for_test(state.clone());
        Self {
            env: Env { app, state },
            config,
            _lock: lock,
        }
    }

    /// Stop, do what somebody asked for, and start again.
    async fn next(self) -> Self {
        self.next_with(|_| {}).await
    }

    /// `spoil` may break what is about to be done.
    async fn next_with(self, spoil: impl FnOnce(&leave::Next)) -> Self {
        let Env { app, state } = self.env;
        let next = state.leaving.take().expect("nobody asked for anything");
        spoil(&next);
        drop(app);
        leave::close(&state).await;
        drop(state);
        let mut config = self.config;
        let installed;
        (config.handed, installed) = leave::carry_out(&config, next).await;
        config.ensure_data_dirs().unwrap();
        Self::start(config, self._lock, installed).await
    }

    fn data(&self) -> &Path {
        &self.config.data_dir
    }

    async fn browser(&self) -> Browser {
        let mut browser = Browser::new(&self.env, "10.0.0.1");
        browser.get("/editor/").await;
        browser
    }

    async fn run(&self, sql: &'static str) {
        let pool = &self.env.state.pool;
        sqlx::query(sql).execute(pool).await.unwrap();
    }

    async fn one(&self, sql: &'static str) -> String {
        let pool = &self.env.state.pool;
        sqlx::query_scalar(sql).fetch_one(pool).await.unwrap()
    }

    /// Bring an archive to the first screen.
    async fn bring(&self, archive: &[u8]) -> (Browser, StatusCode, Value) {
        let mut browser = self.browser().await;
        browser.setup_token = Some(self.token());
        let body = Some((GZIP, archive.to_vec()));
        let (status, _, bytes) = browser.send(Method::POST, "/api/auth/move", body).await;
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (browser, status, body)
    }

    fn token(&self) -> String {
        let handed = self.config.handed.setup_token.as_ref();
        handed.and_then(Secret::expose).unwrap_or(TOKEN).to_owned()
    }
}

/// A site with an owner who has a second step, and a picture.
struct Site {
    password: String,
    codes: String,
    picture: (String, Vec<u8>),
}

impl Site {
    async fn make(server: &Server) -> (Self, Browser) {
        server
            .run(
                "INSERT INTO sites (id, name, domain, created_at) VALUES ('s','Studio','s.test',1)",
            )
            .await;
        let password = test_secret();
        let mut owner = server.browser().await;
        owner.setup_token = Some(TOKEN.into());
        owner.set_up(OWNER, &password).await;
        let ask = json!({ "currentPassword": password });
        let begun = owner.post("/api/auth/two-factor/begin", ask).await;
        let codes = begun.body["secret"].as_str().unwrap().to_owned();
        // The code of this moment stays good while the next half minute begins.
        let code = totp::current_code(&codes, gesso_db::now_ms());
        let on = json!({ "code": code });
        let on = owner.post("/api/auth/two-factor/enable", on).await;
        assert_eq!(on.status, 200, "{:?}", on.body);

        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(40, 40, image::Rgb([90; 3]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let mut body =
            b"--cut\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.png\"\r\n\r\n"
                .to_vec();
        body.extend(png.into_inner());
        body.extend(b"\r\n--cut--\r\n");
        let body = Some(("multipart/form-data; boundary=cut", body));
        let (status, _, sent) = owner.send(Method::POST, "/api/editor/media", body).await;
        assert_eq!(status, 201, "{}", String::from_utf8_lossy(&sent));
        let sent: Value = serde_json::from_slice(&sent).unwrap();
        let url = sent["src"].as_str().unwrap().to_owned();
        let (_, _, bytes) = owner.send(Method::GET, &url, None).await;
        let site = Self {
            password,
            codes,
            picture: (url, bytes),
        };
        (site, owner)
    }

    /// Everything is there: the password, the second step, the picture.
    async fn lives_at(&self, server: &Server) -> Browser {
        let mut owner = server.browser().await;
        let body = json!({ "email": OWNER, "password": self.password });
        let half = owner.post("/api/auth/password/login", body).await;
        assert_eq!(half.body["twoFactorRequired"], true, "{:?}", half.body);
        // A code works once, also after a move, and this test is quick.
        let code = totp::current_code(&self.codes, gesso_db::now_ms());
        server.run("UPDATE two_factor SET last_step = 0").await;
        let body = json!({ "email": OWNER, "password": self.password, "code": code });
        let done = owner.post("/api/auth/password/login", body).await;
        assert_eq!(done.status, 200, "{:?}", done.body);
        let (status, _, bytes) = owner.send(Method::GET, &self.picture.0, None).await;
        assert!(status == 200 && bytes == self.picture.1);
        owner
    }

    fn proof(&self) -> Value {
        json!({ "currentPassword": self.password })
    }
}

async fn download(owner: &mut Browser, made: Reply) -> Vec<u8> {
    assert_eq!(made.status, 201, "{:?}", made.body);
    let at = format!("/api/editor/backups/{}", made.body["id"].as_str().unwrap());
    let (status, _, archive) = owner.send(Method::GET, &at, None).await;
    assert_eq!(status, 200);
    archive
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn a_site_goes_to_an_empty_server_and_back() {
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let a = Server::open(one.path(), |_| {}).await;
    let (site, mut owner) = Site::make(&a).await;
    let with_key = "/api/editor/backups/with-key";
    let wrong = json!({ "currentPassword": test_secret() });
    assert_eq!(owner.post(with_key, wrong).await.status, 401);
    let made = owner.post(with_key, site.proof()).await;
    assert_eq!(made.body["withKey"], true);
    let archive = download(&mut owner, made).await;
    let listed = owner.get("/api/editor/backups").await.body;
    assert_eq!(listed["backups"][0]["withKey"], true);

    let b = Server::open(two.path(), |_| {}).await;
    let mut stranger = b.browser().await;
    let body = Some((GZIP, archive.clone()));
    let refused = stranger.send(Method::POST, "/api/auth/move", body).await;
    assert_eq!(refused.0, 403, "without the token");
    let (mut new, status, report) = b.bring(&archive).await;
    assert_eq!(status, 200, "{report}");
    assert_eq!(report["site"], "Studio");
    assert_eq!(
        (&report["key"], &report["twoFactor"]),
        (&json!("here"), &json!(1))
    );
    assert_eq!(report["owners"][0]["password"], true);
    assert!(report["files"].as_u64().unwrap() >= 1 && report["from"] == ORIGIN);
    let settle = json!({ "id": report["id"] });
    let done = new.post("/api/auth/move/finish", settle).await;
    assert_eq!(
        (done.status.as_u16(), &done.body["resetKey"]),
        (202, &Value::Null)
    );
    let b = b.next().await;
    let status = b.browser().await.get("/api/auth/status").await.body;
    assert_eq!(status["setupRequired"], false);
    let mut owner = site.lives_at(&b).await;
    let said = b
        .one("SELECT detail FROM audit_log WHERE event = 'site.moved'")
        .await;
    assert!(said.contains(ORIGIN), "{said}");
    assert!(names(b.data()).iter().all(|n| !n.starts_with(".gesso-")));

    // The first server is empty again, down to the last file.
    let mut last = site.lives_at(&a).await;
    let erase = |name: &str, proof: Value| json!({ "name": name, "proof": proof });
    let at = "/api/editor/erase";
    assert_eq!(last.post(at, erase("Stud", site.proof())).await.status, 422);
    let wrong = json!({ "currentPassword": test_secret() });
    assert_eq!(last.post(at, erase("Studio", wrong)).await.status, 401);
    let done = last.post(at, erase("Studio", site.proof())).await;
    assert_eq!(done.status, 202, "{:?}", done.body);
    let a = a.next().await;
    assert_eq!(done.body["setupToken"], a.token());
    let status = a.browser().await.get("/api/auth/status").await.body;
    assert_eq!(status["setupRequired"], true);
    assert!(names(&a.data().join("media")).is_empty());
    let left = names(a.data());
    let gone = |n: &String| !n.starts_with(".gesso") && !n.starts_with("pre-") && n != "backups";
    assert!(left.iter().all(gone), "{left:?}");

    // And back, with the key on another way.
    let archive = {
        let made = owner.post("/api/editor/backups", json!({})).await;
        download(&mut owner, made).await
    };
    let (mut new, status, report) = a.bring(&archive).await;
    assert_eq!((status.as_u16(), &report["key"]), (200, &json!("missing")));
    let with = |key: &str| json!({ "id": report["id"], "key": key });
    let to = "/api/auth/move/finish";
    let refused = new.post(to, with(&"0".repeat(64))).await;
    assert_eq!(refused.status, 422);
    let key = std::fs::read_to_string(b.data().join("secret.key")).unwrap();
    let done = new.post(to, with(&key)).await;
    assert_eq!(done.status, 202, "{:?}", done.body);
    let a = a.next().await;
    site.lives_at(&a).await;
}

#[tokio::test]
async fn the_secret_of_a_server_stays_there_and_its_passwords_open_elsewhere() {
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let secret = test_secret();
    let a = Server::open(one.path(), |c| {
        c.secret = Some(Secret::new(secret.as_str()))
    })
    .await;
    let (site, mut owner) = Site::make(&a).await;
    let made = owner
        .post("/api/editor/backups/with-key", site.proof())
        .await;
    let archive = download(&mut owner, made).await;
    site.lives_at(&a).await;
    let mut inside = Vec::new();
    let plain = flate2::read::GzDecoder::new(archive.as_slice());
    std::io::Read::read_to_end(&mut { plain }, &mut inside).unwrap();
    let holds = inside.windows(secret.len()).any(|w| w == secret.as_bytes());
    assert!(!holds, "GESSO_SECRET itself is never packed");

    // To a server with a secret of its own.
    let b = Server::open(two.path(), |c| c.secret = Some(Secret::new(test_secret()))).await;
    let (mut new, _, report) = b.bring(&archive).await;
    assert_eq!(report["key"], "here", "{report}");
    let settle = json!({ "id": report["id"] });
    assert_eq!(new.post("/api/auth/move/finish", settle).await.status, 202);
    site.lives_at(&b.next().await).await;
}

#[tokio::test]
async fn an_owner_who_cannot_sign_in_at_the_new_address_gets_a_new_password() {
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let a = Server::open(one.path(), |c| c.origin = "https://old.test".into()).await;
    let (_, mut owner) = Site::make(&a).await;
    // Only a passkey is left, which belongs to the old address.
    let made = owner.post("/api/editor/backups", json!({})).await;
    a.run("DELETE FROM passwords").await;
    let _ = download(&mut owner, made).await;
    let made = owner.post("/api/editor/backups", json!({})).await;
    let archive = download(&mut owner, made).await;

    let b = Server::open(two.path(), |_| {}).await;
    let (mut new, status, report) = b.bring(&archive).await;
    assert_eq!(status, 200, "{report}");
    assert_eq!(
        (&report["passkeysWork"], &report["key"]),
        (&json!(false), &json!("missing"))
    );
    let who = &report["owners"][0];
    assert_eq!(who["password"], false);
    let to = "/api/auth/move/finish";
    let nobody = new.post(to, json!({ "id": report["id"] })).await;
    assert_eq!(nobody.status, 422, "nobody could sign in");
    let settle = json!({ "id": report["id"], "owner": who["id"] });
    let done = new.post(to, settle).await;
    let key = done.body["resetKey"].as_str().unwrap().to_owned();
    let b = b.next().await;
    let mut owner = b.browser().await;
    let password = test_secret();
    let body = json!({ "key": key, "password": password });
    let set = owner.post("/api/auth/password/recover", body).await;
    assert_eq!(set.status, 200, "{:?}", set.body);
    // Nobody could check codes without the key, so there is no second step.
    let signed = owner.sign_in(OWNER, &password).await;
    assert_eq!(signed.status, 200, "{:?}", signed.body);
}

#[tokio::test]
async fn what_cannot_move_here_is_refused_and_leaves_nothing_behind() {
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let a = Server::open(one.path(), |_| {}).await;
    let (site, mut owner) = Site::make(&a).await;
    let made = owner.post("/api/editor/backups", json!({})).await;
    let archive = download(&mut owner, made).await;
    let (_, status, _) = a.bring(&archive).await;
    assert_eq!(status, 409, "somebody owns this one");

    let b = Server::open(two.path(), |c| c.host.storage_limit_mib = Some(1)).await;
    let mut cut = archive.clone();
    cut.truncate(archive.len() / 2);
    for (bytes, why) in [
        (&b"not a backup at all"[..], "not a backup"),
        (&cut, "damaged"),
    ] {
        let (_, status, body) = b.bring(bytes).await;
        assert_eq!(status, 422);
        assert!(body["message"].as_str().unwrap().contains(why), "{body}");
    }
    let big = a.data().join("media/big");
    std::fs::write(&big, vec![0; 2 << 20]).unwrap();
    let made = owner.post("/api/editor/backups", site.proof()).await;
    let large = download(&mut owner, made).await;
    let (_, status, body) = b.bring(&large).await;
    assert!(status == 422 && body["message"].as_str().unwrap().contains("storage limit"));
    let left: Vec<PathBuf> = names(b.data())
        .into_iter()
        .filter(|n| n.starts_with(".gesso-"))
        .map(PathBuf::from)
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[tokio::test]
async fn deleting_everything_goes_on_where_a_stop_interrupted_it() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::open(dir.path(), |_| {}).await;
    Site::make(&server).await;
    let config = server.config.clone();
    let args = crate::backup::EraseArgs { yes: true };
    let refused = crate::backup::erase::run_cli(&config, &args).unwrap_err();
    assert!(refused.to_string().contains("Stop it first"), "{refused}");
    server.env.state.pool.close().await;
    drop(server);

    // As if the computer stopped after the first file.
    std::fs::write(config.data_dir.join(".gesso-erase"), b"").unwrap();
    std::fs::remove_file(config.data_dir.join("gesso.db")).unwrap();
    std::fs::create_dir_all(config.data_dir.join("pre-restore-1")).unwrap();
    std::fs::write(config.data_dir.join("switch.json"), b"{}").unwrap();
    let lock = startup::claim_data_dir(&config).unwrap();
    let left = names(&config.data_dir);
    assert_eq!(left, ["gesso.lock", "media", "switch.json", "uploads"]);
    assert!(names(&config.media_dir()).is_empty());
    drop(lock);
    crate::backup::erase::run_cli(&config, &args).unwrap();
}

const TO: &str = "/api/auth/move/finish";

/// The archive with another key in it, and a list that agrees with that.
fn with_other_key(archive: &[u8], key: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(archive));
    let mut out = tar::Builder::new(flate2::write::GzEncoder::new(
        Vec::new(),
        flate2::Compression::fast(),
    ));
    for entry in tar.entries().unwrap() {
        let mut entry = entry.unwrap();
        let name = entry.path().unwrap().display().to_string();
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut bytes).unwrap();
        if name == "secret.key" {
            bytes = key.to_vec();
        }
        if name == "manifest.json" {
            let mut list: Value = serde_json::from_slice(&bytes).unwrap();
            let files = list["files"].as_array_mut().unwrap();
            let own = files.iter_mut().find(|f| f["path"] == "secret.key");
            let own = own.expect("an archive with a key");
            let hash = Sha256::digest(key);
            own["sha256"] = json!(hash.iter().map(|b| format!("{b:02x}")).collect::<String>());
            own["size"] = json!(key.len());
            bytes = serde_json::to_vec(&list).unwrap();
        }
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        out.append_data(&mut header, name, bytes.as_slice())
            .unwrap();
    }
    out.into_inner().unwrap().finish().unwrap()
}

#[tokio::test]
async fn a_key_that_is_damaged_or_opens_nothing_does_not_come_along() {
    let one = tempfile::tempdir().unwrap();
    let a = Server::open(one.path(), |_| {}).await;
    let (site, mut owner) = Site::make(&a).await;
    let with_key = "/api/editor/backups/with-key";
    let made = owner.post(with_key, site.proof()).await;
    let archive = download(&mut owner, made).await;
    let right = std::fs::read_to_string(a.data().join("secret.key")).unwrap();
    let wrong = "0".repeat(64);
    for bad in ["zz", wrong.as_str(), ""] {
        let two = tempfile::tempdir().unwrap();
        let b = Server::open(two.path(), |_| {}).await;
        let own = std::fs::read(b.data().join("secret.key")).unwrap();
        let (mut new, status, report) = b.bring(&with_other_key(&archive, bad.as_bytes())).await;
        assert_eq!((status.as_u16(), &report["key"]), (200, &json!("missing")));
        let done = new.post(TO, json!({ "id": report["id"] })).await;
        assert_eq!(done.status, 202, "{:?}", done.body);
        let b = b.next().await;
        let status = b.browser().await.get("/api/auth/status").await.body;
        assert_eq!(status["setupRequired"], false, "the site is here");
        let left = std::fs::read(b.data().join("secret.key")).unwrap();
        assert_eq!(left, own, "the server keeps its key");
    }

    // The right one can still be typed.
    let two = tempfile::tempdir().unwrap();
    let b = Server::open(two.path(), |_| {}).await;
    let (mut new, _, report) = b.bring(&with_other_key(&archive, b"zz")).await;
    let settle = json!({ "id": report["id"], "key": right });
    assert_eq!(new.post(TO, settle).await.status, 202);
    site.lives_at(&b.next().await).await;

    // Nothing is saved that it could open.
    a.run("DELETE FROM two_factor").await;
    let made = owner.post(with_key, site.proof()).await;
    let archive = download(&mut owner, made).await;
    let two = tempfile::tempdir().unwrap();
    let b = Server::open(two.path(), |_| {}).await;
    let (mut new, _, report) = b.bring(&with_other_key(&archive, b"zz")).await;
    assert_eq!(report["key"], "unused", "{report}");
    let done = new.post(TO, json!({ "id": report["id"] })).await;
    assert_eq!(done.status, 202);
    let mut owner = b.next().await.browser().await;
    assert_eq!(owner.sign_in(OWNER, &site.password).await.status, 200);
}

/// Bytes below a folder, however deep.
fn weight(dir: &Path) -> u64 {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let each = entries.map(|entry| match entry.path().is_dir() {
        true => weight(&entry.path()),
        false => entry.metadata().map_or(0, |meta| meta.len()),
    });
    each.sum()
}

#[tokio::test]
async fn an_archive_is_unpacked_no_further_than_there_is_room() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::open(dir.path(), |c| c.host.storage_limit_mib = Some(1)).await;
    let archive = |files: &[(&str, u64)]| {
        let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gzip);
        for (name, size) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(*size);
            header.set_mode(0o644);
            header.set_cksum();
            let zeros = std::io::Read::take(std::io::repeat(0), *size);
            tar.append_data(&mut header, name, zeros).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap()
    };
    let most = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let (seen, data) = (most.clone(), server.data().to_owned());
    let watch = std::thread::spawn(move || {
        while std::sync::Arc::strong_count(&seen) > 1 {
            seen.fetch_max(weight(&data), std::sync::atomic::Ordering::Relaxed);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    });
    let before = weight(server.data());
    for (files, why) in [
        (&[("media/a", 200 << 20)][..], "storage limit"),
        (
            &[("media/a", 900 << 10), ("media/b", 200 << 20)],
            "storage limit",
        ),
        (&[("manifest.json", 200 << 20)], "damaged"),
        (&[("secret.key", 200 << 20)], "damaged"),
    ] {
        let (_, status, body) = server.bring(&archive(files)).await;
        assert_eq!(status, 422, "{body}");
        assert!(body["message"].as_str().unwrap().contains(why), "{body}");
    }
    let unpacked = most.load(std::sync::atomic::Ordering::Relaxed) - before;
    drop(most);
    watch.join().unwrap();
    assert!(unpacked < 80 << 20, "{unpacked}");
}

#[tokio::test]
async fn a_server_that_was_closed_is_open_after_the_command_deleted_everything() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server::open(dir.path(), |_| {}).await;
    Site::make(&server).await;
    let config = server.config.clone();
    server.env.state.pool.close().await;
    drop(server);
    let switch = config.data_dir.join("switch.json");
    let args = crate::backup::EraseArgs { yes: true };
    std::fs::write(&switch, br#"{"readOnly":true}"#).unwrap();
    crate::backup::erase::run_cli(&config, &args).unwrap();
    assert!(!switch.exists());

    // Also when the command was interrupted and a start goes on with it.
    std::fs::write(&switch, br#"{"readOnly":true}"#).unwrap();
    std::fs::write(config.data_dir.join(".gesso-erase"), b"switch").unwrap();
    let server = Server::start(config, None, None).await;
    let mut owner = server.browser().await;
    owner.setup_token = Some(TOKEN.into());
    owner.set_up(OWNER, &test_secret()).await;
}

/// The last step of moving away from a server that was closed for it. An answer
/// that is still being written has the database open for the content API too,
/// and nobody waits for that.
#[tokio::test]
async fn everything_can_be_deleted_on_a_closed_site_and_at_once() {
    for by_host in [false, true] {
        let one = tempfile::tempdir().unwrap();
        let a = Server::open(one.path(), |_| {}).await;
        let (site, mut owner) = Site::make(&a).await;
        if by_host {
            let switch = a.data().join("switch.json");
            std::fs::write(&switch, br#"{"readOnly":true}"#).unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        } else {
            let on = json!({ "readOnly": true, "offline": false });
            assert_eq!(owner.put("/api/editor/switch", on).await.status, 200);
        }
        assert_eq!(owner.get("/api/v1/pages").await.status, 200);
        let busy = a.env.state.clone();
        let refused = owner.post("/api/editor/pages", json!({})).await;
        assert_eq!(refused.status, 503, "{:?}", refused.body);
        let all = json!({ "name": "Studio", "proof": site.proof() });
        let done = owner.post("/api/editor/erase", all).await;
        assert_eq!(done.status, 202, "{:?}", done.body);
        // It took ten seconds and more, all of them waiting for `busy`. What
        // is left to wait for is counted, because a clock would also measure
        // how long the next server takes to start on a busy computer.
        leave::close(&a.env.state).await;
        assert!(a.config.database().file().unwrap().is_file());
        assert_eq!(leave::closed(&a.config).await, 0);
        let a = a.next().await;
        let status = a.browser().await.get("/api/auth/status").await.body;
        assert_eq!(status["setupRequired"], true);
        // Only whoever runs the server opens what they closed.
        assert_eq!(a.data().join("switch.json").exists(), by_host);
        drop(busy);
    }
}

#[tokio::test]
async fn a_server_that_does_not_start_with_what_came_goes_back_to_what_it_had() {
    let one = tempfile::tempdir().unwrap();
    let a = Server::open(one.path(), |_| {}).await;
    let (site, mut owner) = Site::make(&a).await;
    let with_key = "/api/editor/backups/with-key";
    let made = owner.post(with_key, site.proof()).await;
    let archive = download(&mut owner, made).await;
    for elsewhere in [false, true] {
        let two = tempfile::tempdir().unwrap();
        let place = two.path().join("disk");
        std::fs::create_dir(&place).unwrap();
        let url = format!("sqlite://{}", place.join("site.db").display());
        let b = Server::open(two.path(), |c| {
            c.database_url = elsewhere.then_some(url);
        })
        .await;
        b.run("INSERT INTO meta (key, value) VALUES ('mine', 'yes')")
            .await;
        let key = b.data().join("secret.key");
        let own = std::fs::read(&key).unwrap();
        let (mut new, _, report) = b.bring(&archive).await;
        assert_eq!(report["key"], "here", "{report}");
        let done = new.post(TO, json!({ "id": report["id"] })).await;
        assert_eq!(done.status, 202);
        let b = b
            .next_with(|next| {
                let leave::Next::Install(arrived, _) = next else {
                    panic!("something else was asked for")
                };
                std::fs::write(arrived.staged.key(), "zz").unwrap();
            })
            .await;
        let status = b.browser().await.get("/api/auth/status").await.body;
        assert_eq!(status["setupRequired"], true, "{status}");
        assert!(status["moveProblem"].is_string(), "{status}");
        let mine = "SELECT value FROM meta WHERE key = 'mine'";
        assert_eq!(b.one(mine).await, "yes");
        assert_eq!(std::fs::read(&key).unwrap(), own);
        for left in names(b.data()).into_iter().chain(names(&place)) {
            let ours = left.starts_with(".gesso") || left.starts_with("pre-restore");
            assert!(!ours, "{left} stayed");
        }
        // And it can be tried again.
        let (mut new, _, report) = b.bring(&archive).await;
        let done = new.post(TO, json!({ "id": report["id"] })).await;
        assert_eq!(done.status, 202, "{:?}", done.body);
        site.lives_at(&b.next().await).await;
    }
}

const RESTORE: &str = "/api/editor/backups/restore";
const RESTORE_FILE: &str = "/api/editor/backups/restore/file";

/// A backup of the site as `Site::make` left it, and then a change.
async fn with_a_backup(a: &Server, owner: &mut Browser) -> String {
    a.run("INSERT INTO meta (key, value) VALUES ('mine', 'then')")
        .await;
    let made = owner.post("/api/editor/backups", json!({})).await;
    assert_eq!(made.status, 201, "{:?}", made.body);
    a.run("UPDATE meta SET value = 'now' WHERE key = 'mine'")
        .await;
    made.body["id"].as_str().unwrap().to_owned()
}

const MINE: &str = "SELECT value FROM meta WHERE key = 'mine'";

#[tokio::test]
async fn an_owner_puts_a_backup_in_place_of_a_site_that_runs_and_goes_back() {
    let one = tempfile::tempdir().unwrap();
    let a = Server::open(one.path(), |_| {}).await;
    let (site, mut owner) = Site::make(&a).await;
    let old = with_a_backup(&a, &mut owner).await;
    let look = format!("{RESTORE}/look");
    let missing = owner.post(&look, json!({ "backup": "0-nothing" })).await;
    assert_eq!(missing.status, 404, "{:?}", missing.body);
    let report = owner.post(&look, json!({ "backup": old })).await.body;
    assert_eq!(report["site"], "Studio", "{report}");
    assert_eq!(report["key"], "here", "its own key opens it: {report}");
    let ask = |proof: Value| json!({ "id": report["id"], "proof": proof });

    // Neither without the password nor without having looked.
    let wrong = json!({ "currentPassword": test_secret() });
    assert_eq!(owner.post(RESTORE, ask(wrong)).await.status, 401);
    let unseen = json!({ "id": "another", "proof": site.proof() });
    assert_eq!(owner.post(RESTORE, unseen).await.status, 404);
    let listed = owner.get("/api/editor/backups").await.body;
    assert_eq!(listed["backups"].as_array().unwrap().len(), 1);
    assert_eq!(a.one(MINE).await, "now");

    let done = owner.post(RESTORE, ask(site.proof())).await;
    assert_eq!(done.status, 202, "{:?}", done.body);
    assert_eq!(done.body["run"], listed["run"]);
    let kept = done.body["kept"].as_str().unwrap().to_owned();
    let a = a.next().await;
    assert_eq!(a.one(MINE).await, "then");
    // The browser that asked is signed out with everybody else.
    let mut same = Browser::new(&a.env, "10.0.0.1");
    same.cookies = owner.cookies.clone();
    assert_eq!(same.get("/api/editor/backups").await.status, 401);
    let mut owner = site.lives_at(&a).await;
    let log = "SELECT count(*) || '' FROM audit_log WHERE event = 'site.restored'";
    assert_eq!(a.one(log).await, "1");
    assert!(names(a.data()).iter().all(|n| !n.starts_with(".gesso-")));

    // What was there a moment ago is in the list, and comes back the same way.
    let listed = owner.get("/api/editor/backups").await.body;
    let ids: Vec<_> = listed["backups"].as_array().unwrap().iter().collect();
    assert_eq!(ids.len(), 2, "{listed}");
    assert!(ids.iter().any(|row| row["id"] == *kept));
    let at = format!("/api/editor/backups/{kept}");
    let (_, _, archive) = owner.send(Method::GET, &at, None).await;
    let body = Some((GZIP, archive));
    let (status, _, bytes) = owner.send(Method::POST, RESTORE_FILE, body).await;
    let report: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(status, 200, "{report}");
    let ask = json!({ "id": report["id"], "proof": site.proof() });
    assert_eq!(owner.post(RESTORE, ask).await.status, 202);
    let a = a.next().await;
    assert_eq!(a.one(MINE).await, "now");
    site.lives_at(&a).await;
}

#[tokio::test]
async fn a_restore_says_how_many_messages_of_visitors_go() {
    let one = tempfile::tempdir().unwrap();
    let a = Server::open(one.path(), |_| {}).await;
    let (site, mut owner) = Site::make(&a).await;
    let made = owner.post("/api/editor/backups", json!({})).await;
    a.run(
        "INSERT INTO forms (id, site_id, title, fields, created_at)
         SELECT 'f', id, 'Contact', '[]', 1 FROM sites",
    )
    .await;
    let write = "INSERT INTO form_submissions (form_id, answers, created_at) VALUES ('f', '[]', 1)";
    a.run(write).await;
    let later = owner.post("/api/editor/backups", json!({})).await;
    a.run(write).await;
    a.run(write).await;
    for (backup, gone) in [(made, 3), (later, 2)] {
        let ask = json!({ "backup": backup.body["id"] });
        let report = owner.post(&format!("{RESTORE}/look"), ask).await.body;
        assert_eq!(report["messages"], gone, "{report}");
    }

    // Those of the night go with a proof, and the others stay.
    let folder = a.data().join("backups");
    std::fs::write(folder.join("gesso-5-nightly.tar.gz"), b"x").unwrap();
    let delete = "/api/editor/backups/nightly/delete";
    let wrong = json!({ "currentPassword": test_secret() });
    assert_eq!(owner.post(delete, wrong).await.status, 401);
    assert_eq!(names(&folder).len(), 3);
    let done = owner.post(delete, site.proof()).await;
    assert_eq!(done.status, 200, "{:?}", done.body);
    assert_eq!(names(&folder).len(), 2);
}

/// People go on saving while the backup before a restore is made. Whatever was
/// answered as saved is in that backup, and the others hear why it was not.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_that_was_saved_is_missing_from_the_backup_before_a_restore() {
    let one = tempfile::tempdir().unwrap();
    let a = Server::open(one.path(), |_| {}).await;
    let (site, mut owner) = Site::make(&a).await;
    // Pages want a site with an id like any other.
    a.run("UPDATE sites SET id = '01HSTVD10AAAAAAAAAAAAAAAAA'")
        .await;
    let old = with_a_backup(&a, &mut owner).await;
    let look = json!({ "backup": old });
    let report = owner.post(&format!("{RESTORE}/look"), look).await.body;
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let writers = (0..6).map(|who| {
        let (mut person, done) = (owner.clone(), done.clone());
        tokio::spawn(async move {
            let (mut saved, mut refused) = (Vec::new(), 0);
            for nr in 0.. {
                let slug = format!("page-{who}-{nr}");
                let page = json!({ "title": slug, "slug": slug });
                let reply = person.post("/api/editor/pages", page).await;
                match reply.status.as_u16() {
                    201 => saved.push(slug),
                    503 => {
                        assert_eq!(reply.body["error"], "read_only", "{:?}", reply.body);
                        refused += 1;
                    }
                    other => panic!("{other} {:?}", reply.body),
                }
                if done.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
            (saved, refused)
        })
    });
    let writers: Vec<_> = writers.collect();
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let ask = json!({ "id": report["id"], "proof": site.proof() });
    let restored = owner.post(RESTORE, ask).await;
    assert_eq!(restored.status, 202, "{:?}", restored.body);
    // Between the answer and the end of the server, too.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    done.store(true, std::sync::atomic::Ordering::Relaxed);
    let (mut saved, mut refused) = (Vec::new(), 0);
    for writer in writers {
        let (theirs, not) = writer.await.unwrap();
        saved.extend(theirs);
        refused += not;
    }
    assert!(saved.len() > 5 && refused > 0, "{} {refused}", saved.len());

    let a = a.next().await;
    let mut owner = site.lives_at(&a).await;
    let new = json!({ "title": "After", "slug": "after" });
    let after = owner.post("/api/editor/pages", new).await;
    assert_eq!(after.status, 201, "it is open again: {:?}", after.body);
    let kept = restored.body["kept"].as_str().unwrap();
    let archive = a.data().join(format!("backups/{kept}.tar.gz"));
    let there = one.path().join("there");
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(
        std::fs::File::open(archive).unwrap(),
    ));
    archive.unpack(&there).unwrap();
    let file = gesso_db::Database::File(there.join("gesso.db"));
    let pool = gesso_db::open::open(&file, false).await.unwrap();
    let there: Vec<String> = sqlx::query_scalar("SELECT slug FROM pages")
        .fetch_all(&pool)
        .await
        .unwrap();
    pool.close().await;
    let missing: Vec<_> = saved.iter().filter(|slug| !there.contains(slug)).collect();
    assert!(missing.is_empty(), "{missing:?}");
}

/// Without room for the backup nothing is put in place, and work goes on.
#[tokio::test]
async fn a_restore_that_cannot_begin_opens_the_site_again() {
    let one = tempfile::tempdir().unwrap();
    let a = Server::open(one.path(), |_| {}).await;
    let (site, mut owner) = Site::make(&a).await;
    // Pages want a site with an id like any other.
    a.run("UPDATE sites SET id = '01HSTVD10AAAAAAAAAAAAAAAAA'")
        .await;
    let old = with_a_backup(&a, &mut owner).await;
    let look = json!({ "backup": old });
    let report = owner.post(&format!("{RESTORE}/look"), look).await.body;
    let _taken = a.env.state.backup_slots.clone().try_acquire_owned();
    let ask = json!({ "id": report["id"], "proof": site.proof() });
    assert_eq!(owner.post(RESTORE, ask).await.status, 503);
    let page = json!({ "title": "On", "slug": "on" });
    let made = owner.post("/api/editor/pages", page).await;
    assert_eq!(made.status, 201, "{:?}", made.body);
    assert!(a.env.state.switch.now().told().is_none());
}

#[tokio::test]
async fn a_backup_that_does_not_start_leaves_the_site_as_it_was_and_says_so() {
    let one = tempfile::tempdir().unwrap();
    let a = Server::open(one.path(), |_| {}).await;
    let (site, mut owner) = Site::make(&a).await;
    let old = with_a_backup(&a, &mut owner).await;
    let look = format!("{RESTORE}/look");
    let report = owner.post(&look, json!({ "backup": old })).await.body;
    let ask = json!({ "id": report["id"], "proof": site.proof() });
    let done = owner.post(RESTORE, ask).await;
    assert_eq!(done.status, 202, "{:?}", done.body);
    let a = a
        .next_with(|next| {
            let leave::Next::Install(arrived, _) = next else {
                panic!("something else was asked for")
            };
            std::fs::write(arrived.staged.key(), "zz").unwrap();
        })
        .await;
    assert_eq!(a.one(MINE).await, "now");
    let mut same = Browser::new(&a.env, "10.0.0.1");
    same.cookies = owner.cookies.clone();
    let listed = same.get("/api/editor/backups").await;
    assert_eq!(listed.status, 200, "nobody was signed out");
    assert!(listed.body["problem"].is_string(), "{:?}", listed.body);
    assert_ne!(listed.body["run"], done.body["run"]);
    site.lives_at(&a).await;
}

#[tokio::test]
async fn only_an_owner_restores_and_not_where_the_host_has_closed_the_site() {
    let one = tempfile::tempdir().unwrap();
    let a = Server::open(one.path(), |_| {}).await;
    let (_, mut owner) = Site::make(&a).await;
    let old = with_a_backup(&a, &mut owner).await;
    let look = format!("{RESTORE}/look");
    a.run("UPDATE users SET role = 'editor'").await;
    for (at, body) in [
        (look.as_str(), json!({ "backup": old })),
        (
            RESTORE,
            json!({ "id": "x", "proof": { "currentPassword": "x" } }),
        ),
    ] {
        let refused = owner.post(at, body).await;
        assert_eq!(refused.status, 403, "{at}: {:?}", refused.body);
    }
    let body = Some((GZIP, b"x".to_vec()));
    let sent = owner.send(Method::POST, RESTORE_FILE, body).await;
    assert_eq!(sent.0, 403);
    a.run("UPDATE users SET role = 'owner'").await;
    let allowed = owner.post(&look, json!({ "backup": old })).await;
    assert_eq!(allowed.status, 200, "{:?}", allowed.body);
    // What an owner closed, an owner puts back. What the host closed waits.
    let on = json!({ "readOnly": true, "offline": false });
    assert_eq!(owner.put("/api/editor/switch", on).await.status, 200);
    let allowed = owner.post(&look, json!({ "backup": old })).await;
    assert_eq!(allowed.status, 200, "{:?}", allowed.body);
    std::fs::write(a.data().join("switch.json"), br#"{"readOnly":true}"#).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let refused = owner.post(&look, json!({ "backup": old })).await;
    assert_eq!(refused.status, 409, "{:?}", refused.body);
}
