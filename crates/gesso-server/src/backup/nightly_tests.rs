use super::super::tests::cfg_for;
use super::super::{restore::restore, verify_archive};
use super::*;
use crate::testkit::{App, Person};
use serde_json::{json, Value};

fn utc(text: &str) -> i64 {
    Zone::default().moment(text).unwrap()
}

fn made(at: i64) -> StoredBackup {
    let id = format!("gesso-{at}{NIGHTLY}");
    StoredBackup {
        filename: format!("{id}.tar.gz"),
        id,
        created_at: at,
        bytes: 1,
        with_key: false,
        nightly: true,
    }
}

#[test]
fn it_is_night_where_the_site_is() {
    let now = utc("2026-12-29T01:00:00");
    let due = |at, zone: &str, spread| {
        let zone = Zone::named(zone).unwrap_or_default();
        zone.local_ms(quiet_after(at, &zone, spread))
    };
    assert_eq!(due(now, "UTC", 5), "2026-12-29T04:05:00");
    assert_eq!(due(now, "America/Sao_Paulo", 61), "2026-12-29T04:01:00");
    assert_eq!(due(now, "Asia/Tokyo", 0), "2026-12-30T04:00:00");
    let at = utc("2026-12-29T04:05:00");
    assert_eq!(due(at, "UTC", 5), "2026-12-30T04:05:00", "not twice");
}

#[test]
fn a_week_of_nights_stays_and_one_of_each_of_the_four_weeks_before() {
    let mut there: Vec<StoredBackup> = Vec::new();
    let start = utc("2026-01-01T04:00:00");
    for night in 0..200 {
        let now = start + night * DAY_MS;
        there.insert(0, made(now));
        let gone: Vec<_> = too_many(&there, now).iter().map(|b| b.id.clone()).collect();
        there.retain(|one| !gone.contains(&one.id));
        assert!(there.len() <= NEWEST + WEEKS);
        let days = |n: usize| (now - there[n].created_at) / DAY_MS;
        assert_eq!(days(there.len().min(NEWEST) - 1), night.min(6));
        if night > 40 {
            assert!((28..=42).contains(&days(there.len() - 1)), "{night}");
        }
    }
    // Made while the clock was ahead: it goes, and pushes none out.
    let now = there[0].created_at;
    let real: Vec<_> = there.iter().map(|one| one.id.clone()).collect();
    there.insert(0, made(now + 300 * DAY_MS));
    let gone: Vec<_> = too_many(&there, now).iter().map(|b| b.id.clone()).collect();
    assert!(gone.iter().all(|id| !real[..NEWEST].contains(id)));
}

/// A site on a disk whose server has run for a while.
async fn site(dir: &Path) -> (App, Person) {
    let data = dir.to_owned();
    let app = App::on_disk(dir, move |c| {
        c.database_url = Some(format!("sqlite://{}", data.join("gesso.db").display()));
        c.data_dir = data;
    });
    let app = app.await.changed(|state| state.started_at -= 3600);
    app.state.config.ensure_data_dirs().unwrap();
    let owner = app.person("olga", "owner").await;
    (app, owner)
}

fn nightly(app: &App) -> Vec<StoredBackup> {
    stored(&backups_dir(&app.state.config)).unwrap()
}

/// Everything in a folder that is no folder, by its path.
fn files(dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut open = vec![dir.to_path_buf()];
    while let Some(next) = open.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let entry = entry.unwrap();
            match entry.file_type().unwrap().is_dir() {
                true => open.push(entry.path()),
                false => {
                    let path = entry.path();
                    found.push(path.strip_prefix(dir).unwrap().display().to_string());
                }
            }
        }
    }
    found.sort();
    found
}

#[tokio::test]
async fn a_night_after_changes_makes_one_and_a_night_without_makes_none() {
    let dir = tempfile::tempdir().unwrap();
    let (app, owner) = site(dir.path()).await;
    let noted = gesso_db::wake::last_beside(&app.pool, QUIET);
    let look = |now| once(&app.state, now, &noted);
    // Nobody has done anything yet. Signing in is no change.
    let start = now_ms();
    assert_eq!(look(start).await.unwrap(), None);

    let photo = owner.upload(7).await["id"].as_str().unwrap().to_owned();
    let due = look(start).await.unwrap().expect("something changed");
    assert!(due > start && due <= start + DAY_MS + HOUR_MS, "{due}");
    assert!(nightly(&app).is_empty(), "not while people work");
    look(due + 1).await.unwrap();
    let first = nightly(&app);
    assert_eq!(first.len(), 1);
    assert_eq!(app.events("backup.%").await, ["backup.create"]);

    // The pictures take no room of their own.
    let config = &app.state.config;
    let shelf = backups_dir(config).join(shelf::FOLDER);
    let library = files(&config.media_dir());
    assert!(!library.is_empty());
    assert_eq!(files(&shelf), library);
    #[cfg(unix)]
    for file in &library {
        use std::os::unix::fs::MetadataExt;
        let inode = |dir: &Path| fs::metadata(dir.join(file)).unwrap().ino();
        assert_eq!(inode(&shelf), inode(&config.media_dir()));
    }

    assert_eq!(look(due + 3 * DAY_MS).await.unwrap(), None);
    assert_eq!(nightly(&app).len(), 1, "nothing changed");

    // What is deleted now is still in the first one, and not in the next.
    owner.delete(&format!("/media/{photo}")).await.expect(204);
    let now = now_ms();
    let due = look(now).await.unwrap().unwrap();
    look(due + 1).await.unwrap();
    let both = nightly(&app);
    assert_eq!(both.len(), 2);
    assert!(files(&config.media_dir()).is_empty());
    assert_eq!(files(&shelf), library);

    let to = tempfile::tempdir().unwrap();
    let place = cfg_for(&to.path().join("restored"));
    let archive = backups_dir(config).join(&first[0].filename);
    let done = restore(&place, &archive, &mut |_| Ok(true)).await.unwrap();
    assert_eq!(done.unwrap().lost, 0);
    assert_eq!(files(&place.media_dir()), library);
    // That site has the same bytes under names of its own.
    drop(to);

    // The last backup that knew them goes, and they do as well.
    remove(&backups_dir(config), &first[0]).unwrap();
    assert!(files(&shelf).is_empty());
}

#[tokio::test]
async fn a_computer_that_is_off_at_night_makes_it_after_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let (app, owner) = site(dir.path()).await;
    let noted = gesso_db::wake::last_beside(&app.pool, QUIET);
    owner.upload(1).await;
    let now = now_ms();
    once(&app.state, now, &noted).await.unwrap().unwrap();

    // Two days later it starts, and nobody has changed anything since.
    let later = now + 2 * DAY_MS;
    let app = app.changed(|state| state.started_at = later / 1000);
    let fresh = Arc::new(AtomicI64::new(0));
    let due = once(&app.state, later, &fresh).await.unwrap().unwrap();
    assert!((later..=later + AFTER_START_MS).contains(&due));
    assert!(nightly(&app).is_empty());
    once(&app.state, due + 1, &fresh).await.unwrap();
    assert_eq!(nightly(&app).len(), 1);
}

#[tokio::test]
async fn whoever_has_backups_of_their_own_gets_no_second_one() {
    let dir = tempfile::tempdir().unwrap();
    let (app, owner) = site(dir.path()).await;
    let noted = gesso_db::wake::last_beside(&app.pool, QUIET);
    owner.upload(1).await;
    let now = now_ms();
    let due = once(&app.state, now, &noted).await.unwrap().unwrap();
    // What cron runs at three o'clock.
    let elsewhere = tempfile::tempdir().unwrap();
    super::super::dated::write(&app.state.config, elsewhere.path(), Some(3), false)
        .await
        .unwrap();
    assert_eq!(once(&app.state, due + 1, &noted).await.unwrap(), None);
    assert!(nightly(&app).is_empty());
    // It stopped working one day.
    let page = json!({ "name": "Another name" });
    let site = format!("/sites/{}", crate::testkit::SITE);
    owner.patch(&site, page).await.expect(200);
    let due = once(&app.state, now_ms(), &noted).await.unwrap().unwrap();
    once(&app.state, due + 1, &noted).await.unwrap();
    assert_eq!(nightly(&app).len(), 1);
}

#[tokio::test]
async fn what_leaves_the_server_is_whole_and_what_is_lost_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let (app, owner) = site(dir.path()).await;
    owner.upload(1).await;
    owner.upload(2).await;
    let config = &app.state.config;
    let made = make(config).await.unwrap();
    // The manual one keeps its own count and takes no nightly one away.
    owner.post("/backups", Value::Null).await.expect(201);
    let listed = owner.get("/backups").await.expect(200).json();
    let of = |nightly: bool| {
        let all = listed["backups"].as_array().unwrap().iter();
        all.filter(|b| b["nightly"] == nightly).collect::<Vec<_>>()
    };
    assert_eq!((of(true).len(), of(false).len()), (1, 1));
    let media = crate::media::space::size_of(&config.media_dir());
    assert!(of(true)[0]["bytes"].as_u64().unwrap() > media);
    assert_eq!(listed["nightly"]["on"], true);

    let bytes = owner.bytes(&format!("/backups/{}", made.id)).await;
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join("copy.tar.gz");
    fs::write(&copy, bytes).unwrap();
    let whole = verify_archive(&copy).unwrap();
    assert_eq!(whole.files, files(&config.media_dir()).len() + 1);
    let place = cfg_for(&elsewhere.path().join("site"));
    restore(&place, &copy, &mut |_| Ok(true)).await.unwrap();
    assert_eq!(files(&place.media_dir()), files(&config.media_dir()));

    // The archive alone, without what is beside it.
    let archive = backups_dir(config).join(format!("{}.tar.gz", made.id));
    let alone = elsewhere.path().join("alone.tar.gz");
    fs::copy(&archive, &alone).unwrap();
    let place = cfg_for(&elsewhere.path().join("other"));
    let refused = restore(&place, &alone, &mut |_| Ok(true)).await;
    assert!(refused.unwrap_err().to_string().contains("beside it"));

    // One is gone and one is damaged. The rest comes back.
    let shelf = backups_dir(config).join(shelf::FOLDER);
    let all = files(&shelf);
    fs::remove_file(shelf.join(&all[0])).unwrap();
    fs::remove_file(shelf.join(&all[1])).unwrap();
    fs::write(shelf.join(&all[1]), b"something else").unwrap();
    assert!(verify_archive(&archive).is_err());
    let seen = owner.post("/backups/restore/look", json!({ "backup": made.id }));
    assert_eq!(seen.await.expect(200).json()["lost"], 2);
    let done = restore(&place, &archive, &mut |_| Ok(true)).await.unwrap();
    assert_eq!(done.unwrap().lost, 2);
    assert_eq!(files(&place.media_dir()), all[2..]);

    // The next one takes both from the library again.
    make(config).await.unwrap();
    assert_eq!(files(&shelf), all);
    let newest = &nightly(&app)[0];
    let archive = backups_dir(config).join(&newest.filename);
    verify_archive(&archive).unwrap();
}

#[tokio::test]
async fn near_the_end_of_the_disk_the_oldest_go_and_the_newest_never() {
    let dir = tempfile::tempdir().unwrap();
    let (app, owner) = site(dir.path()).await;
    owner.upload(1).await;
    for _ in 0..3 {
        make(&app.state.config).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    }
    let backups = backups_dir(&app.state.config);
    let newest = nightly(&app)[0].id.clone();
    // One of them is enough.
    let left = || 100 - 10 * nightly(&app).len() as u64;
    assert!(make_room(&backups, 80, left).unwrap());
    assert_eq!(nightly(&app).len(), 2);
    assert!(!make_room(&backups, 95, left).unwrap());
    let left = nightly(&app);
    assert_eq!((left.len(), &left[0].id), (1, &newest));
    verify_archive(&backups.join(&left[0].filename)).unwrap();

    // Never more than their share, but always two.
    for _ in 0..3 {
        make(&app.state.config).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    }
    let new = nightly(&app)[0].id.clone();
    tidy(&backups, &new, now_ms(), 1).unwrap();
    assert_eq!(nightly(&app).len(), 2);
}

#[tokio::test]
async fn only_an_owner_switches_them_off_and_deletes_them() {
    let dir = tempfile::tempdir().unwrap();
    let (app, owner) = site(dir.path()).await;
    let noted = gesso_db::wake::last_beside(&app.pool, QUIET);
    owner.upload(1).await;
    let editor = app.person("ann", "editor").await;
    let off = json!({ "on": false });
    editor
        .put("/backups/nightly", off.clone())
        .await
        .expect(403);
    let said = owner.put("/backups/nightly", off).await.expect(200).json();
    assert_eq!(said["on"], false);
    assert_eq!(app.events("backup.%").await, ["backup.nightly"]);
    let now = now_ms();
    once(&app.state, now, &noted).await.unwrap();
    once(&app.state, now + 2 * DAY_MS, &noted).await.unwrap();
    assert!(nightly(&app).is_empty());

    // The first screen speaks up once there is a week of work to lose.
    let home = format!("/sites/{}/home", crate::testkit::SITE);
    assert!(owner.get(&home).await.json().get("backup").is_none());
    let mut old = known(&app.pool).await.unwrap();
    old.since = Some(now - OLD_MS - HOUR_MS);
    store(&app.pool, &old).await.unwrap();
    let said = owner.get(&home).await.json();
    assert_eq!(said["backup"], json!({ "problem": null, "lastAt": null }));
    assert!(editor.get(&home).await.json().get("backup").is_none());

    make(&app.state.config).await.unwrap();
    let proof = json!({ "password": "not this one" });
    let refused = owner.post("/backups/nightly/delete", proof).await;
    assert!(refused.status.is_client_error());
    assert_eq!(nightly(&app).len(), 1);
}

#[tokio::test]
async fn one_that_fails_is_told_and_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let (app, owner) = site(dir.path()).await;
    let noted = gesso_db::wake::last_beside(&app.pool, QUIET);
    owner.upload(1).await;
    let now = now_ms();
    let due = once(&app.state, now, &noted).await.unwrap().unwrap();
    // Something else is where the folder has to be.
    let backups = backups_dir(&app.state.config);
    fs::write(&backups, b"").unwrap();
    once(&app.state, due + 1, &noted).await.unwrap();
    let home = format!("/sites/{}/home", crate::testkit::SITE);
    let said = owner.get(&home).await.json();
    assert_eq!(said["backup"]["problem"], "failed");
    fs::remove_file(&backups).unwrap();
    let next = once(&app.state, due + 2, &noted).await.unwrap().unwrap();
    assert_eq!(next, due + 1 + AGAIN_MS);
    once(&app.state, next + 1, &noted).await.unwrap();
    assert_eq!(nightly(&app).len(), 1);
    assert!(owner.get(&home).await.json().get("backup").is_none());
}
