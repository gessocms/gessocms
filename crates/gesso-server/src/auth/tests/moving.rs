//! A whole site goes from one server to another and back, over the addresses
//! the first screen and the Backups screen use.

use super::browser::Browser;
use super::*;
use crate::auth::totp;
use crate::config::{Config, Secret};
use crate::datadir::DataLock;
use crate::host::leave;
use crate::{secretbox, startup};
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
        Self::start(config, None).await
    }

    async fn start(config: Config, lock: Option<DataLock>) -> Self {
        let lock = lock.or_else(|| Some(startup::claim_data_dir(&config).unwrap()));
        let mut now = config.clone();
        let keys = secretbox::load(&now).unwrap();
        let pool = startup::open_database(&now).await.unwrap();
        secretbox::migrate(&pool, &keys).await.unwrap();
        now.secret = Some(keys.current);
        startup::remember_origin(&now, &pool).await;
        let state = AppState::new(&now, pool);
        let app = crate::http::app_for_test(state.clone());
        Self {
            env: Env { app, state },
            config,
            _lock: lock,
        }
    }

    /// Stop, do what somebody asked for, and start again.
    async fn next(self) -> Self {
        let Env { app, state } = self.env;
        let next = state.leaving.take().expect("nobody asked for anything");
        drop(app);
        state.pool.close().await;
        drop(state);
        let mut config = self.config;
        config.handed = leave::carry_out(&config, next).await;
        config.ensure_data_dirs().unwrap();
        Self::start(config, self._lock).await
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
        let code = totp::current_code(&codes, gesso_db::now_ms() - 30_000);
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
