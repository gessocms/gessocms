//! What whoever runs the server sets, as the people on it see it.

use super::health::LAST_BACKUP;
use super::switch::Flags;
use crate::testkit::{App, Person};
use axum::http::{header, Method, StatusCode};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::{Arc, Mutex};

fn noise(seed: u8) -> Vec<u8> {
    let mut at = u32::from(seed) + 1;
    let picture = image::RgbImage::from_fn(200, 200, |_, _| {
        at = at.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let [r, g, b, _] = at.to_le_bytes();
        image::Rgb([r, g, b])
    });
    let mut png = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
    png.into_inner()
}

#[tokio::test]
async fn uploads_stop_at_the_limit_and_go_on_when_there_is_room_again() {
    let app = App::with(|c| c.host.storage_limit_mib = Some(1)).await;
    let owner = app.person("olga", "owner").await;
    let mut kept = Vec::new();
    let refused = loop {
        let sent = owner
            .send_file("/media", "a.png", &noise(kept.len() as u8), &[])
            .await;
        if sent.status != 201 {
            break sent.expect(507);
        }
        kept.push(sent.json()["id"].as_str().unwrap().to_owned());
        assert!(kept.len() < 20);
    };
    assert_eq!(refused.json()["error"], "no_room");
    assert!(kept.len() >= 2, "{}", kept.len());
    let used = app.state.media.space.used().await;
    assert_eq!(used, crate::media::space::size_of(&app.state.media.dir));
    assert!(used <= 1 << 20 && used > 1 << 19);

    let one = format!("/media/{}", kept[0]);
    owner.delete(&one).await.expect(204);
    let again = owner.send_file("/media", "b.png", &noise(0), &[]).await;
    again.expect(201);
}

/// Each is counted before it is written, so the last bit of room is not given
/// to several of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn uploads_at_the_same_time_stop_at_the_limit_too() {
    let app = App::with(|c| {
        c.host.storage_limit_mib = Some(1);
        c.media_max_uploads = 16;
        c.rate_limit_burst = 1000;
    })
    .await;
    let owner = std::sync::Arc::new(app.person("olga", "owner").await);
    // Refused ones, and a file that goes meanwhile, change nothing about it.
    let first = owner.send_file("/media", "a.png", &noise(200), &[]).await;
    let first = first.expect(201).json()["id"].as_str().unwrap().to_owned();
    let sent = (0..24).map(|n| {
        let owner = owner.clone();
        tokio::spawn(async move {
            let name = format!("{n}.png");
            owner
                .send_file("/media", &name, &noise(n), &[])
                .await
                .status
        })
    });
    let sent: Vec<_> = sent.collect();
    owner.delete(&format!("/media/{first}")).await.expect(204);
    let mut kept = 0;
    for one in sent {
        let status = one.await.unwrap();
        assert!([201, 507, 503].contains(&status.as_u16()), "{status}");
        kept += u32::from(status == 201);
    }
    assert!(kept >= 2, "{kept}");
    let folder = &app.state.media.dir;
    let there = crate::media::space::size_of(folder);
    assert!(there <= 1 << 20, "{there}");
    assert_eq!(app.state.media.space.used().await, there);
}

#[tokio::test]
async fn as_many_backups_stay_as_somebody_chose() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().to_owned();
    let app = App::on_disk(dir.path(), move |c| {
        c.host.backups_keep = 2;
        c.database_url = Some(format!("sqlite://{}", data.join("gesso.db").display()));
        c.data_dir = data;
    })
    .await;
    let owner = app.person("olga", "owner").await;
    let mut made = Vec::new();
    for _ in 0..3 {
        let one = owner.post("/backups", Value::Null).await.expect(201).json();
        made.push(one["id"].as_str().unwrap().to_owned());
    }
    let list = owner.get("/backups").await.json();
    let left: Vec<_> = list["backups"].as_array().unwrap().iter().collect();
    assert_eq!(left.len(), 2);
    assert!(left.iter().all(|b| b["id"] != made[0].as_str()));
    assert_eq!(list["keep"], 2);
    let noted = gesso_db::meta::get(&app.pool, LAST_BACKUP).await.unwrap();
    assert!(noted.unwrap().parse::<i64>().unwrap() > gesso_db::now_ms() - 60_000);
}

async fn details(app: &App, header: Option<(&str, &str)>) -> (StatusCode, Value) {
    use tower::ServiceExt;
    let mut request = axum::http::Request::get("/healthz/details");
    if let Some((name, value)) = header {
        request = request.header(name, value);
    }
    let request = request.body(axum::body::Body::empty()).unwrap();
    let router = crate::http::app_for_test(app.state.clone());
    let response = router.oneshot(request).await.unwrap();
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (status, serde_json::from_slice(&body).unwrap())
}

#[tokio::test]
async fn a_monitor_with_the_key_hears_what_is_wrong_and_nobody_else_does() {
    let app = App::with(|c| {
        c.metrics_token = Some(crate::config::Secret::new("monitor-token-123456"));
        c.host.backup_max_age_hours = Some(24);
    })
    .await;
    let key = Some((
        header::AUTHORIZATION.as_str(),
        "Bearer monitor-token-123456",
    ));
    assert_eq!(details(&app, None).await.0, 401);
    let wrong = Some((
        header::AUTHORIZATION.as_str(),
        "Bearer monitor-token-000000",
    ));
    assert_eq!(details(&app, wrong).await.0, 401);
    let editor = app.person("ann", "editor").await;
    let asked = |who: Person| async move { who.whole("/healthz/details").await.status };
    assert_eq!(asked(editor).await, 403);
    let owner = app.person("olga", "owner").await;
    assert_eq!(asked(owner).await, 200);

    std::fs::create_dir_all(&app.state.config.data_dir).unwrap();
    let (status, well) = details(&app, key).await;
    assert_eq!(
        (status.as_u16(), &well["ok"]),
        (200, &json!(true)),
        "{well}"
    );
    assert!(well["disk"]["freeBytes"].as_u64().unwrap() > 0 && well.get("switch").is_none());

    let old = (gesso_db::now_ms() - 30 * 3_600_000).to_string();
    gesso_db::meta::set(&app.pool, LAST_BACKUP, Some(&old))
        .await
        .unwrap();
    for sql in [
        "INSERT INTO mail_outbox (site_id, recipient, subject, body, status, next_attempt_at, created_at)
         SELECT id, 'a@b.test', 'S', 'B', 'failed', unixepoch() * 1000, 1 FROM sites",
        "INSERT INTO deploy_targets (kind, config, auto_deploy, last_status, last_error, updated_at)
         VALUES ('netlify', '{}', 1, 'failed', 'no', 1)",
    ] {
        sqlx::query(sql).execute(&app.pool).await.unwrap();
    }
    // The server itself is well, so that is what the status says.
    let (status, ill) = details(&app, key).await;
    assert_eq!((status.as_u16(), &ill["ok"]), (200, &json!(false)));
    assert_eq!(
        ill["problems"],
        json!(["deploy", "backup", "mail"]),
        "{ill}"
    );
    assert_eq!(ill["mail"]["failed"], 1);
    let owner = app.person("ola", "owner").await;
    let gauges = owner.whole("/metrics").await.expect(200).text;
    for line in [
        "gesso_ok{part=\"mail\"} 0",
        "gesso_ok{part=\"disk\"} 1",
        "gesso_mail_failed 1",
        "gesso_last_backup_timestamp_seconds ",
    ] {
        assert!(gauges.contains(line), "{gauges}");
    }
}

fn guide(page: &str) -> String {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs-site/content/");
    std::fs::read_to_string(format!("{dir}{page}")).unwrap()
}

#[tokio::test]
async fn the_example_in_the_docs_has_what_a_monitor_gets() {
    let app = App::with(|c| c.metrics_token = Some(crate::config::Secret::new("monitor-token-1")));
    let app = app.await;
    std::fs::create_dir_all(&app.state.config.data_dir).unwrap();
    sqlx::query(
        "INSERT INTO deploy_targets (kind, config, auto_deploy, updated_at) VALUES ('workers', '{}', 1, 1)",
    )
    .execute(&app.pool)
    .await
    .unwrap();
    let owner = app.person("olga", "owner").await;
    let on = json!({ "readOnly": true, "offline": false });
    owner.put("/switch", on).await.expect(200);
    let key = (header::AUTHORIZATION.as_str(), "Bearer monitor-token-1");
    let (_, real) = details(&app, Some(key)).await;
    /// Every name in it, with what it is in.
    fn names(of: &Value, at: &str, out: &mut Vec<String>) {
        match of {
            Value::Object(map) => map.iter().for_each(|(name, value)| {
                out.push(format!("{at}{name}"));
                names(value, &format!("{at}{name}."), out);
            }),
            Value::Array(list) => list.iter().take(1).for_each(|one| names(one, at, out)),
            _ => {}
        }
    }
    let page = guide("run/monitor.md");
    let example = page.split("```json\n").nth(1).unwrap();
    let example: Value = serde_json::from_str(example.split("```").next().unwrap()).unwrap();
    let (mut said, mut given) = (Vec::new(), Vec::new());
    names(&example, "", &mut said);
    names(&real, "", &mut given);
    said.sort();
    given.sort();
    assert_eq!(said, given);
}

#[test]
fn the_docs_name_every_command() {
    use clap::CommandFactory;
    let page = guide("run/settings.md");
    let mut said: Vec<&str> = (page.lines())
        .filter_map(|line| line.strip_prefix("| `gesso "))
        .filter_map(|line| line.split([' ', '`']).next())
        .collect();
    let cli = crate::Config::command();
    let mut real: Vec<&str> = cli.get_subcommands().map(|one| one.get_name()).collect();
    said.sort_unstable();
    real.sort_unstable();
    assert_eq!(said, real);
}

#[tokio::test]
async fn the_log_forgets_what_is_older_than_the_owners_want() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let day = 24 * 3_600_000;
    let now = gesso_db::now_ms();
    for (days, event) in [(40, "login"), (20, "logout")] {
        sqlx::query("INSERT INTO audit_log (at, event) VALUES (?, ?)")
            .bind(now - days * day)
            .bind(event)
            .execute(&app.pool)
            .await
            .unwrap();
    }
    let once = || super::chores::once(&app.state, now);
    assert_eq!(once().await.unwrap(), None);
    assert_eq!(app.events("log%").await.len(), 2, "forever, unless told");

    let editor = app.person("ann", "editor").await;
    let month = json!({ "days": 30 });
    editor.put("/audit/keep", month.clone()).await.expect(403);
    owner
        .put("/audit/keep", json!({ "days": 1 }))
        .await
        .expect(422);
    owner.put("/audit/keep", month).await.expect(200);
    let due = once().await.unwrap().unwrap();
    assert_eq!(app.events("log%").await, ["logout"]);
    assert!((now + 9 * day..now + 11 * day).contains(&due));
    let said = app.audit("audit.keep").await.remove(0).2.unwrap();
    assert!(said.contains("\"forever\" to \"30 days\""), "{said}");
}

fn host_switch(app: &App, flags: &Flags) {
    let dir = &app.state.config.data_dir;
    std::fs::create_dir_all(dir).unwrap();
    let text = serde_json::to_vec(flags).unwrap();
    std::fs::write(dir.join("switch.json"), text).unwrap();
}

#[tokio::test]
async fn nothing_changes_while_it_is_read_only_and_everybody_can_still_look() {
    let app = App::with(|c| c.rate_limit_burst = 100_000).await;
    let owner = app.person("olga", "owner").await;
    let ann = app.person("ann", "editor").await;
    let page = format!("/pages/{}", app.page("about").await);
    let on = json!({ "readOnly": true, "offline": false, "message": "We are moving <today>" });
    ann.put("/switch", on.clone()).await.expect(403);
    let said = owner.put("/switch", on).await.expect(200).json();
    assert_eq!(said["readOnly"], true);

    // Every address that takes a change, by whoever.
    let before = app.events("%").await.len();
    let mut refused = 0;
    for path in crate::http::gate::tests::addresses() {
        if !path.starts_with("/api/editor/") {
            continue;
        }
        for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            let open = super::switch::only_asks(&method, &path);
            let answer = owner.call(method, &path, json!({})).await;
            if !open {
                assert_eq!(answer.status, 503, "{path}");
                assert_eq!(answer.json()["error"], "read_only", "{path}");
                refused += 1;
            }
        }
    }
    assert!(refused > 400, "{refused}");
    assert_eq!(app.events("%").await.len(), before, "nothing happened");
    ann.get(&page).await.expect(200);
    let status = owner.get("/api/auth/status").await.expect(200).json();
    assert_eq!(status["switch"]["readOnly"], true);
    assert_eq!(status["switch"]["byHost"], false);
    let seen = app.visit(Method::GET, "/api/auth/status", "", "").await;
    assert!(seen.json().get("switch").is_none(), "nobody else is told");

    let off = json!({ "readOnly": false, "offline": false });
    owner.put("/switch", off).await.expect(200);
    ann.patch(&page, json!({ "title": "New" }))
        .await
        .expect(200);
    assert_eq!(app.events("site.switch").await.len(), 2);
}

#[tokio::test]
async fn visitors_get_a_page_in_their_language_while_it_is_offline() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    owner
        .patch("/sites/s", json!({ "lang": "pt-BR" }))
        .await
        .expect(200);
    let look = |path: &'static str| app.visit(Method::GET, path, "", "http://localhost:4848");
    assert_ne!(look("/about").await.status, 503);
    let on = json!({ "readOnly": false, "offline": true, "message": "" });
    owner.put("/switch", on).await.expect(200);
    for path in ["/", "/about", "/forms/x", "/sitemap.xml"] {
        let answer = look(path).await;
        assert_eq!(answer.status, 503, "{path}");
        assert_eq!(answer.headers[header::RETRY_AFTER], "3600");
        assert!(
            answer.text.contains("<html lang=\"pt-BR\">"),
            "{}",
            answer.text
        );
        assert!(answer.text.contains("Indisponível no momento"));
    }
    assert_eq!(look("/api/v1/pages").await.json()["error"], "unavailable");
    // What the search box reads says what the pages say, however it is asked for.
    for path in [
        "/search-index.json",
        "/media/gesso/words-ab.txt",
        "/media/gesso/pages-ab.json",
        "/media/gesso/%77ords-ab.txt",
        "/media//gesso/./pages-ab.json",
    ] {
        assert_eq!(look(path).await.status, 503, "{path}");
    }
    assert_ne!(look("/media/gesso/search-ab.js").await.status, 503);
    assert_eq!(look("/healthz").await.status, 200);
    assert_eq!(look("/editor/").await.status, 200);
    owner.get("/sites").await.expect(200);
    owner
        .post("/pages", json!({ "title": "A", "slug": "a" }))
        .await
        .expect(201);
}

/// A script on another website reads why it gets nothing, and when to come back.
#[tokio::test]
async fn other_websites_can_read_that_a_site_is_offline() {
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let from = "https://shop.example";
    let open = app.visit(Method::GET, "/api/v1/pages", "", from).await;
    let on = json!({ "readOnly": false, "offline": true });
    owner.put("/switch", on).await.expect(200);
    for (method, path, status) in [
        (Method::GET, "/api/v1/pages", 503),
        (Method::GET, "/api/v1/nothing", 503),
        (Method::POST, "/graphql", 503),
        (Method::OPTIONS, "/api/v1/pages", 204),
        (Method::OPTIONS, "/graphql", 204),
    ] {
        let answer = app.visit(method, path, "", from).await;
        assert_eq!(answer.status, status, "{path}");
        for name in [
            "access-control-allow-origin",
            "access-control-expose-headers",
            "x-robots-tag",
        ] {
            assert_eq!(answer.headers.get(name), open.headers.get(name), "{name}");
        }
        assert!(status == 204 || answer.headers.contains_key("retry-after"));
    }
}

/// A closed site can stay so for months: nothing asks again and again.
#[tokio::test]
async fn work_waits_for_the_switch_without_asking_and_goes_on_at_once() {
    use std::time::Duration;
    let app = App::new().await;
    let owner = app.person("olga", "owner").await;
    let state = &app.state;
    let on = |on: bool| json!({ "readOnly": on, "offline": false });
    owner.put("/switch", on(true)).await.expect(200);
    let waits = || {
        tokio::spawn({
            let state = state.clone();
            async move { state.switch.writable().await }
        })
    };
    let work = waits();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!work.is_finished());
    owner.put("/switch", on(false)).await.expect(200);
    let soon = Duration::from_millis(500);
    tokio::time::timeout(soon, work).await.unwrap().unwrap();

    // Opened with the command: the next request finds out for everybody.
    let closed = Flags {
        read_only: true,
        ..Flags::default()
    };
    host_switch(&app, &closed);
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let work = waits();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!work.is_finished());
    std::fs::remove_file(state.config.data_dir.join("switch.json")).unwrap();
    tokio::time::sleep(Duration::from_millis(1100)).await;
    owner.get("/sites").await.expect(200);
    tokio::time::timeout(soon, work).await.unwrap().unwrap();
}

#[tokio::test]
async fn what_the_host_switched_no_owner_turns_back() {
    let app = App::new().await;
    host_switch(
        &app,
        &Flags {
            read_only: true,
            offline: true,
            message: "Closed by the host".into(),
        },
    );
    let app = app.changed(|state| {
        state.switch = std::sync::Arc::new(super::switch::Switch::new(&state.config));
    });
    let owner = app.person("olga", "owner").await;
    let off = json!({ "readOnly": false, "offline": false });
    let view = owner.put("/switch", off).await.expect(200).json();
    assert_eq!(view["host"]["message"], "Closed by the host");
    let refused = owner
        .post("/pages", json!({ "title": "A", "slug": "a" }))
        .await;
    assert_eq!(refused.json()["error"], "read_only");
    let page = app.visit(Method::GET, "/about", "", "").await;
    assert_eq!(page.status, 503);
    assert!(page.text.contains("Closed by the host"));
}

#[tokio::test]
async fn the_command_writes_the_file_and_takes_it_away() {
    use super::switch::{run_cli, SwitchArgs};
    use clap::Parser;
    #[derive(Parser)]
    struct Line {
        #[command(flatten)]
        args: SwitchArgs,
    }
    let dir = tempfile::tempdir().unwrap();
    let mut config = crate::config::test_config();
    config.data_dir = dir.path().to_owned();
    let file: &Path = &dir.path().join("switch.json");
    let run = async |line: &[&str]| {
        let line = Line::parse_from([&["x"], line].concat());
        run_cli(&config, line.args).await.unwrap();
    };
    run(&["--read-only", "on", "--message", " We\nmove "]).await;
    let flags: Flags = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert!(flags.read_only && !flags.offline && flags.message == "We move");
    run(&["--offline", "on"]).await;
    run(&["--read-only", "off"]).await;
    let flags: Flags = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert!(!flags.read_only && flags.offline);
    run(&["--offline", "off"]).await;
    assert!(!file.exists());
}

/// `off` ends only what was switched with the command, and says so.
#[tokio::test]
async fn the_command_tells_what_an_owner_has_closed() {
    use super::switch::{report, KEY};
    let dir = tempfile::tempdir().unwrap();
    let app = App::on_disk(dir.path(), |_| {}).await;
    let file = dir.path().join("gesso.db");
    assert_eq!(gesso_db::open::peek(&file, KEY).await, None);
    assert_eq!(
        gesso_db::open::peek(&dir.path().join("x.db"), KEY).await,
        None
    );
    let owner = app.person("olga", "owner").await;
    let on = json!({ "readOnly": true, "offline": false });
    owner.put("/switch", on).await.expect(200);
    // While the server has it open.
    let owners = gesso_db::open::peek(&file, KEY).await.unwrap();
    let owners: Flags = serde_json::from_str(&owners).unwrap();
    let off = Flags::default();
    let said = report(&off, &owners);
    assert!(said.starts_with("read-only  on, by an owner\noffline    off\n"));
    assert!(
        said.contains("closed the site to changes in the editor"),
        "{said}"
    );
    assert_eq!(report(&off, &off), "read-only  off\noffline    off\n");
}

#[tokio::test]
async fn who_has_access_can_lose_it_while_it_is_read_only() {
    let app = App::with(|c| c.rate_limit_burst = 100_000).await;
    let owner = app.person("olga", "owner").await;
    let ann = app.person("ann", "editor").await;
    let bob = app.person("bob", "editor").await;
    let page = format!("/pages/{}", app.page("about").await);
    let link = json!({ "days": 30 });
    let mut links = Vec::new();
    for _ in 0..2 {
        let made = ann
            .post(&format!("{page}/preview-links"), link.clone())
            .await;
        let made = made.expect(201).json();
        links.push(format!("/preview-links/{}", made["id"].as_str().unwrap()));
    }
    let made = owner
        .post("/api/auth/invites", json!({ "role": "editor" }))
        .await;
    made.expect(200);
    let invites = owner.get("/api/auth/invites").await.expect(200).json();
    let invite = invites["invites"][0]["id"].as_str().unwrap().to_owned();
    let on = json!({ "readOnly": true, "offline": false });
    owner.put("/switch", on).await.expect(200);

    ann.get(&page).await.expect(200);
    let out = format!("/api/auth/users/{}/logout", ann.id);
    let out = owner.post(&out, json!({})).await;
    assert!(out.status.is_success(), "{}", out.text);
    ann.get(&page).await.expect(401);
    owner.delete(&links[0]).await.expect(204);
    // This also deletes what guests wrote.
    let more = format!("{}?comments=true", links[1]);
    owner.delete(&more).await.expect(503);
    let invite = format!("/api/auth/invites/{invite}");
    assert!(owner.delete(&invite).await.status.is_success());
    let reset = format!("/api/auth/users/{}/reset", bob.id);
    assert_ne!(owner.delete(&reset).await.status, 503);
    owner.post(&reset, json!({})).await.expect(503);
    let gone = format!("/api/auth/users/{}", bob.id);
    let raise = json!({ "role": "owner" });
    owner.patch(&gone, raise).await.expect(503);
    assert!(owner.delete(&gone).await.status.is_success());
    bob.get(&page).await.expect(401);
    // Known, and nothing more than that.
    for (method, path) in [
        (Method::DELETE, "/connect/x"),
        (Method::DELETE, "/ai/key"),
        (Method::DELETE, "/ai/team"),
        (Method::POST, "/api/auth/roles/places"),
        (Method::DELETE, "/api/auth/support/x"),
    ] {
        assert_ne!(owner.call(method, path, json!({})).await.status, 503);
    }
    for (method, path) in [
        (Method::DELETE, "/connect/x/more"),
        (Method::PUT, "/connect/x"),
        (Method::PUT, "/ai/key"),
        (Method::PUT, "/ai/team"),
        (Method::POST, "/api/auth/roles"),
        (Method::POST, "/sites/s/ai/ask"),
        (Method::DELETE, "/sites/s/ai/drafts/x"),
        (Method::POST, "/sites/s/changes/ch_x/discard"),
        (Method::DELETE, "/api/auth/support/x/y"),
        (Method::DELETE, "/api/auth/sso"),
        (Method::POST, "/api/auth/support/x/logout"),
    ] {
        let answer = owner.call(method, path, json!({})).await;
        assert_eq!(answer.status, 503, "{path}");
    }
}

#[tokio::test]
async fn one_mail_that_cannot_be_delivered_does_not_make_a_server_ill_for_long() {
    let app = App::with(|c| {
        c.metrics_token = Some(crate::config::Secret::new("monitor-token-123456"));
    })
    .await;
    std::fs::create_dir_all(&app.state.config.data_dir).unwrap();
    let key = Some((
        header::AUTHORIZATION.as_str(),
        "Bearer monitor-token-123456",
    ));
    // It was refused for good at this time.
    let refused = async |ago: i64| {
        sqlx::query("DELETE FROM mail_outbox")
            .execute(&app.pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO mail_outbox (site_id, recipient, subject, body, status, next_attempt_at, created_at)
             SELECT id, 'a@b.test', 'S', 'B', 'failed', ?, 1 FROM sites",
        )
        .bind(gesso_db::now_ms() - ago)
        .execute(&app.pool)
        .await
        .unwrap();
    };
    refused(3_600_000).await;
    let (status, ill) = details(&app, key).await;
    assert_eq!((status.as_u16(), &ill["ok"]), (200, &json!(false)), "{ill}");
    assert_eq!(ill["problems"], json!(["mail"]));
    refused(25 * 3_600_000).await;
    let (status, well) = details(&app, key).await;
    assert_eq!(
        (status.as_u16(), &well["ok"]),
        (200, &json!(true)),
        "{well}"
    );

    app.pool.close().await;
    let (status, gone) = details(&app, key).await;
    assert_eq!(status, 503);
    assert_eq!(gone["problems"], json!(["database"]));
}

/// What GitHub answers for the releases of a repository, with notes as it writes
/// them.
fn feed(releases: &[(&str, &str)]) -> String {
    let entries: String = releases
        .iter()
        .map(|(tag, notes)| {
            let notes = notes.replace('<', "&lt;").replace('>', "&gt;");
            format!(
                r#"<entry><id>tag:github.com,2008:Repository/1/{tag}</id>
                <updated>2027-01-10T10:00:00Z</updated>
                <link rel="alternate" type="text/html" href="https://github.com/gessocms/gessocms/releases/tag/{tag}"/>
                <title>Gesso {tag}</title><content type="html">{notes}</content>
                <author><name>somebody</name></author></entry>"#
            )
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
        <feed xmlns="http://www.w3.org/2005/Atom" xmlns:media="http://search.yahoo.com/mrss/" xml:lang="en-US">
        <id>tag:github.com,2008:https://github.com/gessocms/gessocms/releases</id>
        <link type="application/atom+xml" rel="self" href="https://github.com/gessocms/gessocms/releases.atom"/>
        <title>Release notes from gessocms</title>{entries}</feed>"#
    )
}

/// Stands in for GitHub: gives this answer, and keeps what it was asked.
struct StandIn {
    answer: Arc<Mutex<(StatusCode, String)>>,
    asked: Arc<Mutex<Vec<String>>>,
    url: String,
}

impl StandIn {
    async fn start() -> Self {
        let answer = Arc::new(Mutex::new((StatusCode::OK, feed(&[]))));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (says, keeps) = (answer.clone(), asked.clone());
        let router = axum::Router::new().fallback(move |request: axum::extract::Request| {
            let (says, keeps) = (says.clone(), keeps.clone());
            async move {
                let (parts, body) = request.into_parts();
                let body = axum::body::to_bytes(body, 1 << 20).await.unwrap();
                let whole = format!(
                    "{} {} {:?} {}",
                    parts.method,
                    parts.uri,
                    parts.headers,
                    String::from_utf8_lossy(&body)
                );
                keeps.lock().unwrap().push(whole);
                says.lock().unwrap().clone()
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/releases.atom", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        Self { answer, asked, url }
    }

    fn says(&self, status: u16, text: String) {
        *self.answer.lock().unwrap() = (StatusCode::from_u16(status).unwrap(), text);
    }

    fn asked(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

const DAY: i64 = 24 * 3_600_000;

#[tokio::test]
async fn nobody_is_asked_for_updates_until_an_owner_wants_it() {
    let github = StandIn::start().await;
    let url = github.url.clone();
    let app = App::with(|c| c.host.updates_test_url = Some(url)).await;
    let owner = app.person("olga", "owner").await;
    let editor = app.person("ed", "editor").await;
    let now = gesso_db::now_ms();
    let look = |days: i64| super::chores::once(&app.state, now + days * DAY);

    let view = owner.get("/updates").await.expect(200).json();
    assert_eq!(view["on"], false);
    assert_eq!(view["news"], Value::Null);
    let feed_url = "https://github.com/gessocms/gessocms/releases.atom";
    assert_eq!(view["feed"], feed_url);
    let host = url::Url::parse(feed_url).unwrap();
    assert!(super::updates::HOSTS.contains(&host.host_str().unwrap()));
    for days in 0..3 {
        look(days).await.unwrap();
    }
    editor.get("/updates").await.expect(403);
    editor
        .put("/updates", json!({ "on": true }))
        .await
        .expect(403);
    assert_eq!(github.asked(), 0);

    // The first answer comes with switching it on. There is no release.
    let view = owner.put("/updates", json!({ "on": true })).await;
    let view = view.expect(200).json();
    assert_eq!(view["on"], true);
    assert_eq!(view["newest"], Value::Null);
    assert_eq!(view["problem"], Value::Null);
    assert!(view["news"]["readAt"].as_i64().unwrap() >= now, "{view}");
    assert_eq!(github.asked(), 1);

    // One request, which says nothing about this site or its version.
    let asked = github.asked.lock().unwrap()[0].clone();
    assert!(asked.starts_with("GET /releases.atom "), "{asked}");
    let told = asked.to_lowercase().replace("127.0.0.1", "");
    for word in [gesso_core::VERSION, "cookie", "referer", "olga", "origin"] {
        assert!(!told.contains(word), "{word} in {asked}");
    }

    // Once a day, also after many looks.
    let due = look(0).await.unwrap().unwrap();
    assert!(due > now + DAY / 2 && due <= gesso_db::now_ms() + DAY);
    look(0).await.unwrap();
    assert_eq!(github.asked(), 1);
    look(2).await.unwrap();
    until(|| github.asked() == 2).await;
    look(2).await.unwrap();
    assert_eq!(github.asked(), 2);

    // Off means off.
    let off = owner.put("/updates", json!({ "on": false })).await;
    assert_eq!(off.expect(200).json()["on"], false);
    look(9).await.unwrap();
    assert_eq!(github.asked(), 2);
    let log = owner.get("/audit").await.expect(200).json();
    let switched = log["entries"].as_array().unwrap().iter();
    let switched = switched.filter(|e| e["event"] == "updates.check").count();
    assert_eq!(switched, 2, "{log}");
}

async fn until(done: impl Fn() -> bool) {
    for _ in 0..200 {
        if done() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("it did not happen");
}

#[tokio::test]
async fn owners_and_monitors_hear_of_a_fix_and_only_of_what_is_newer() {
    let github = StandIn::start().await;
    let url = github.url.clone();
    let app = App::with(|c| c.host.updates_test_url = Some(url)).await;
    let owner = app.person("olga", "owner").await;
    let editor = app.person("ed", "editor").await;
    let home = format!("/sites/{}/home", crate::testkit::SITE);
    let again = || async {
        owner.put("/updates", json!({ "on": false })).await;
        let on = owner.put("/updates", json!({ "on": true })).await;
        on.expect(200).json()
    };

    // The one that runs, an older one, and one for trying out.
    let own = format!("v{}", gesso_core::VERSION);
    let fix = "<h3>Security</h3><ul><li>x</li></ul>";
    github.says(
        200,
        feed(&[("v99.0.0-rc.1", fix), (own.as_str(), fix), ("v0.0.0", fix)]),
    );
    let view = again().await;
    assert_eq!(view["newest"], gesso_core::VERSION);
    assert_eq!(view["news"]["newer"], Value::Null);
    assert_eq!(view["news"]["security"], false);
    let shown = owner.get(&home).await.expect(200).json();
    assert_eq!(shown["update"], Value::Null);

    // A newer one without a fix is news, and no problem.
    let talk = "<h3>Added</h3><p>Security is a word in the text.</p>";
    github.says(200, feed(&[("v98.0.0", talk)]));
    assert_eq!(again().await["news"]["security"], false);
    let shown = owner.get(&home).await.expect(200).json();
    assert_eq!(shown["update"]["newer"], "98.0.0");
    let health = super::health::look(&app.state).await.unwrap();
    assert!(!health.problems.contains(&"update"));

    // The fix is in a version between, so whoever is behind needs it.
    let heading =
        r#"<div class="markdown-heading"><h3 class="heading-element">Security</h3></div>"#;
    github.says(200, feed(&[("v98.0.0", talk), ("v97.1.0", heading)]));
    let view = again().await;
    assert_eq!(view["newest"], "98.0.0");
    assert_eq!(view["news"]["security"], true);
    let shown = owner.get(&home).await.expect(200).json();
    assert_eq!(shown["update"]["security"], true);
    let shown = editor.get(&home).await.expect(200).json();
    assert_eq!(shown["update"], Value::Null);
    let health = super::health::look(&app.state).await.unwrap();
    assert!(health.problems.contains(&"update"));
    assert!(super::health::gauges(&health).contains("gesso_ok{part=\"update\"} 0"));

    // What was known stays when nobody answers, or something else does.
    let later = |days: i64| super::chores::once(&app.state, gesso_db::now_ms() + days * DAY);
    let nothing = || (404, "Not Found".to_owned(), "missing");
    let page = "<html><p>sign in</p></html>".to_owned();
    let cut = feed(&[]).replace("</feed>", "");
    let answers = [
        nothing(),
        (200, page, "unreadable"),
        // Each one gives another reason than the one before, so it is seen.
        nothing(),
        (200, cut, "unreadable"),
        nothing(),
        (302, String::new(), "unreadable"),
    ];
    for (day, (status, text, problem)) in (2..).step_by(2).zip(answers) {
        github.says(status, text);
        later(day).await.unwrap();
        let mut view = Value::Null;
        for _ in 0..200 {
            view = owner.get("/updates").await.expect(200).json();
            if view["problem"] == problem {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert_eq!(view["problem"], problem, "{view}");
        assert_eq!(view["news"]["security"], true, "{view}");
    }
}
