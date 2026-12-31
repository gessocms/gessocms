use super::super::tests::cfg_for;
use super::super::{restore::restore, verify_archive};
use super::*;
use crate::testkit::{App, Person};
use argon2::password_hash::{PasswordHasher, SaltString};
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
        let gone: Vec<_> = too_many(&there).iter().map(|b| b.id.clone()).collect();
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
    let there = in_order(there, now);
    let gone: Vec<_> = too_many(&there).iter().map(|b| b.id.clone()).collect();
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
    stored(&backups_dir(&app.state.config), now_ms()).unwrap()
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
                    let rel = path.strip_prefix(dir).unwrap().display().to_string();
                    found.push(rel.replace(std::path::MAIN_SEPARATOR, "/"));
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
    assert!(done.unwrap().lost.is_empty());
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
    assert_eq!(verify_archive(&archive).unwrap().lost, all[..2]);
    // The list says it for what is gone or has another size.
    let listed = owner.get("/backups").await.expect(200).json();
    let of = |b: &&Value| b["nightly"] == true;
    let night = listed["backups"].as_array().unwrap().iter().find(of);
    // Both are sizes of one picture.
    assert_eq!(night.unwrap()["lost"], 1);
    assert_eq!(night.unwrap()["lostNames"][0], "a.png");
    let seen = owner.post("/backups/restore/look", json!({ "backup": made.id }));
    let seen = seen.await.expect(200).json();
    assert_eq!(
        (&seen["lost"], &seen["lostNames"]),
        (&json!(1), &night.unwrap()["lostNames"])
    );
    // So does what is downloaded, also of bytes that changed and no more.
    let size = fs::metadata(shelf.join(&all[2])).unwrap().len() as usize;
    let kept = fs::read(shelf.join(&all[2])).unwrap();
    fs::remove_file(shelf.join(&all[2])).unwrap();
    fs::write(shelf.join(&all[2]), vec![0; size]).unwrap();
    let copy = elsewhere.path().join("less.tar.gz");
    fs::write(&copy, owner.bytes(&format!("/backups/{}", made.id)).await).unwrap();
    assert_eq!(verify_archive(&copy).unwrap().lost, all[..3]);
    let less = cfg_for(&elsewhere.path().join("less"));
    let done = restore(&less, &copy, &mut |_| Ok(true)).await.unwrap();
    assert_eq!(done.unwrap().lost, all[..3]);
    assert_eq!(files(&less.media_dir()), all[3..]);
    fs::write(shelf.join(&all[2]), kept).unwrap();
    let done = restore(&place, &archive, &mut |_| Ok(true)).await.unwrap();
    assert_eq!(done.unwrap().lost, all[..2]);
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
    assert!(make_room(&backups, 80, now_ms(), left).unwrap());
    assert_eq!(nightly(&app).len(), 2);
    assert!(!make_room(&backups, 95, now_ms(), left).unwrap());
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
    let proof = json!({ "currentPassword": "not this one" });
    let refused = owner.post("/backups/nightly/delete", proof).await;
    refused.expect(401);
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
    // Not every hour: whatever is in the way, trying is work.
    assert!((HOUR_MS..=DAY_MS + HOUR_MS).contains(&(next - due)));
    let (zone, spread) = clock(&app.pool).await.unwrap();
    assert_eq!(next, quiet_after(due + 1, &zone, spread));
    once(&app.state, next + 1, &noted).await.unwrap();
    assert_eq!(nightly(&app).len(), 1);
    assert!(owner.get(&home).await.json().get("backup").is_none());
}

/// As on a disk that is not the one of the library.
fn apart(_: &Path, _: &Path) -> std::io::Result<()> {
    Err(ErrorKind::CrossesDevices.into())
}

/// A file in the library that the database does not know.
fn put(config: &Config, name: u8, size: usize) -> PathBuf {
    let name = format!("{name:02x}");
    let folder = config.media_dir().join(&name);
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join(format!("{}.pdf", name.repeat(32)));
    fs::write(&file, vec![7; size]).unwrap();
    file
}

async fn pause() {
    tokio::time::sleep(std::time::Duration::from_millis(2)).await;
}

#[tokio::test]
async fn a_large_library_that_cannot_be_shared_is_not_copied_and_that_is_said() {
    let dir = tempfile::tempdir().unwrap();
    let (app, owner) = site(dir.path()).await;
    let config = &app.state.config;
    owner.upload(1).await;
    put(config, 0xff, 100_000);
    let library = files(&config.media_dir());
    let backups = backups_dir(config);
    let shelf = backups.join(shelf::FOLDER);

    // All of it would fit but for one byte: nothing is copied, also not the start.
    let size = crate::media::space::size_of(&config.media_dir());
    let made = make_with(config, Some(size - 1), apart).await.unwrap();
    assert!(made.without_pictures);
    assert!(files(&shelf).is_empty(), "{:?}", files(&shelf));
    let archive = backups.join(format!("{}.tar.gz", made.id));
    assert_eq!(made.bytes, fs::metadata(&archive).unwrap().len());
    let listed = owner.get("/backups").await.expect(200).json();
    let night = &listed["backups"][0];
    assert_eq!(listed["nightly"]["withoutPictures"], true);
    assert_eq!(
        (&night["databaseOnly"], &night["lost"]),
        (&json!(true), &json!(0))
    );
    let seen = owner.post("/backups/restore/look", json!({ "backup": made.id }));
    let seen = seen.await.expect(200).json();
    assert_eq!(
        (&seen["databaseOnly"], &seen["lost"]),
        (&json!(true), &json!(0))
    );

    // What is downloaded says it as well, and lists what a new server lacks.
    let copy = dir.path().join("copy.tar.gz");
    fs::write(&copy, owner.bytes(&format!("/backups/{}", made.id)).await).unwrap();
    assert!(verify_archive(&copy).unwrap().database_only);
    let other = cfg_for(&dir.path().join("other"));
    other.ensure_data_dirs().unwrap();
    let arrived = crate::host::moving::arrive(&other, &copy, &app.pool);
    let report = arrived.await.unwrap().report;
    assert_eq!(
        (report.lost.lost, report.lost.lost_names),
        (1, vec!["a.png".to_owned()])
    );

    // Put in place, it leaves the pictures alone.
    for from in [&archive, &copy] {
        let place = cfg_for(&dir.path().join("place"));
        place.ensure_data_dirs().unwrap();
        let mine = put(&place, 0xee, 10);
        let done = restore(&place, from, &mut |_| Ok(true)).await.unwrap();
        assert!(done.unwrap().media.is_none());
        assert!(mine.is_file());
    }

    // Where nobody can tell how much is free, as on Windows, nothing is copied.
    if crate::host::health::disk(dir.path()).is_none() {
        return;
    }
    // With room for all of it, it is complete, and nothing is copied twice.
    pause().await;
    let made = make_with(config, Some(size), apart).await.unwrap();
    assert!(!made.without_pictures);
    assert_eq!(files(&shelf), library);
    assert!(made.bytes > size);
    pause().await;
    let made = make_with(config, Some(size), apart).await.unwrap();
    assert!(!made.without_pictures);
    // One more is too much. The others stay for the backups that have them.
    put(config, 0xaa, 10);
    pause().await;
    let made = make_with(config, Some(size), apart).await.unwrap();
    assert!(made.without_pictures);
    assert_eq!(files(&shelf), library);
}

#[cfg(unix)]
#[tokio::test]
async fn one_that_fails_leaves_nothing_behind() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let (app, _owner) = site(dir.path()).await;
    let config = &app.state.config;
    put(config, 1, 50_000);
    let closed = put(config, 2, 10);
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o0)).unwrap();
    if fs::read(&closed).is_ok() {
        return; // root reads everything
    }
    assert!(make_with(config, Some(1 << 20), apart).await.is_err());
    assert_eq!(files(&backups_dir(config)), Vec::<String>::new());
    // What a power cut left goes before room is looked for.
    let left = backups_dir(config).join(shelf::FOLDER).join("03/x.part");
    fs::create_dir_all(left.parent().unwrap()).unwrap();
    fs::write(&left, b"half").unwrap();
    clear(&backups_dir(config)).unwrap();
    assert!(!left.exists());
}

#[test]
fn where_the_disk_says_nothing_no_picture_is_copied_and_no_size_is_shown() {
    assert_eq!(copies(None), 0);
    assert_eq!(copies(Some(1 << 30)), (1 << 30) / 10);
    assert_eq!(copies(Some(1 << 50)), COPIES);
    assert_eq!((shown(5, false), shown(0, false)), (None, Some(0)));
    assert_eq!(shown(5, true), Some(5));
}

#[tokio::test]
async fn deleted_pictures_count_towards_the_share() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _owner) = site(dir.path()).await;
    let config = &app.state.config;
    for night in 0..6 {
        let file = put(config, night, 1_000_000);
        make(config).await.unwrap();
        fs::remove_file(file).unwrap();
        pause().await;
    }
    assert_eq!(nightly(&app).len(), 6);
    let backups = backups_dir(config);
    let archives: u64 = nightly(&app).iter().map(|one| one.bytes).sum();
    let new = nightly(&app)[0].id.clone();
    // Room for the archives and three of the six files.
    let share = archives + 3_500_000;
    let taken = tidy(&backups, &new, now_ms(), share).unwrap();
    assert_eq!(nightly(&app).len(), 3);
    assert_eq!(files(&backups.join(shelf::FOLDER)).len(), 3);
    assert!(taken <= share && taken > 3_000_000, "{taken}");
    let taken = tidy(&backups, &new, now_ms(), 1).unwrap();
    assert_eq!(nightly(&app).len(), 2);
    assert!(
        taken > 2_000_000,
        "said also when two are too much: {taken}"
    );
}

#[tokio::test]
async fn switched_off_nothing_is_said_about_the_last_try() {
    let dir = tempfile::tempdir().unwrap();
    let (app, owner) = site(dir.path()).await;
    let known_now = || known(&app.pool);
    let mut failed = known_now().await.unwrap();
    failed.since = Some(now_ms() - DAY_MS);
    (failed.problem, failed.tried) = (Some(Problem::Space), Some(now_ms()));
    store(&app.pool, &failed).await.unwrap();
    let home = format!("/sites/{}/home", crate::testkit::SITE);
    assert_eq!(owner.get(&home).await.json()["backup"]["problem"], "space");
    let off = json!({ "on": false });
    owner.put("/backups/nightly", off).await.expect(200);
    assert!(owner.get(&home).await.json().get("backup").is_none());
    let now = known_now().await.unwrap();
    assert_eq!((now.problem, now.tried), (None, None));
    assert_eq!(now.since, failed.since);
    // One that was under way meanwhile and failed.
    store(&app.pool, &failed).await.unwrap();
    assert!(owner.get(&home).await.json().get("backup").is_none());
}

#[tokio::test]
async fn a_start_with_the_clock_ahead_holds_up_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (app, owner) = site(dir.path()).await;
    let ahead = now_ms() / 1000 + 90 * 86_400;
    let app = app.changed(|state| state.started_at = ahead);
    let noted = gesso_db::wake::last_beside(&app.pool, QUIET);
    owner.upload(1).await;
    let now = now_ms();
    let due = once(&app.state, now, &noted).await.unwrap().unwrap();
    assert!(due <= now + DAY_MS + HOUR_MS, "{}", (due - now) / DAY_MS);
}

#[tokio::test]
async fn a_page_from_the_future_is_no_change_of_every_night() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _owner) = site(dir.path()).await;
    let page = app.page("a").await;
    let other = app.page("b").await;
    let noted = Arc::new(AtomicI64::new(0));
    let date = |id: String, at: i64| {
        let set = sqlx::query("UPDATE pages SET updated_at = ? WHERE id = ?");
        set.bind(at).bind(id).execute(&app.pool)
    };
    date(page, now_ms() + 300 * DAY_MS).await.unwrap();
    make_now(&app.state, Known::default(), now_ms())
        .await
        .unwrap();
    let look = |now| once(&app.state, now, &noted);
    assert_eq!(look(now_ms()).await.unwrap(), None);
    // It hides no real change behind it.
    pause().await;
    date(other, now_ms()).await.unwrap();
    assert!(look(now_ms()).await.unwrap().is_some());
}

#[test]
fn for_room_those_from_the_future_go_first() {
    let dir = tempfile::tempdir().unwrap();
    let now = now_ms();
    for at in [now + 300 * DAY_MS, now, now - DAY_MS] {
        let database = dir.path().join("db");
        let list = dir.path().join("list");
        fs::write(&database, b"x").unwrap();
        fs::write(&list, b"").unwrap();
        let to = dir.path().join(made(at).filename);
        let left = Left::default();
        shelf::pack((&database, &list), None, &to, &Watch::new(&left, false)).unwrap();
    }
    let left = || {
        stored(dir.path(), now)
            .unwrap()
            .iter()
            .map(|one| one.created_at)
            .collect::<Vec<_>>()
    };
    make_room(
        dir.path(),
        100,
        now,
        || if left().len() > 2 { 0 } else { 100 },
    )
    .unwrap();
    assert_eq!(left(), [now, now - DAY_MS]);
    make_room(dir.path(), 100, now, || 0).unwrap();
    assert_eq!(left(), [now]);
}

#[cfg(unix)]
#[tokio::test]
async fn after_a_move_that_made_copies_the_pictures_are_shared_again() {
    let dir = tempfile::tempdir().unwrap();
    let (app, _owner) = site(dir.path()).await;
    let config = &app.state.config;
    let file = put(config, 1, 1_000_000);
    let damaged = put(config, 2, 1_000_000);
    assert!(make(config).await.unwrap().bytes < 1_000_000);
    let shelf = backups_dir(config).join(shelf::FOLDER);
    let there = |file: &Path| shelf.join(file.strip_prefix(config.media_dir()).unwrap());
    for file in [&file, &damaged] {
        fs::remove_file(there(file)).unwrap();
        fs::copy(file, there(file)).unwrap();
    }
    // Other bytes in the library now: the backup keeps the ones it had.
    fs::write(&damaged, vec![8; 1_000_000]).unwrap();
    pause().await;
    let taken = make(config).await.unwrap().bytes;
    assert!((1_000_000..2_000_000).contains(&taken), "{taken}");
    assert_eq!(fs::read(there(&damaged)).unwrap()[0], 7);
    assert_eq!(files(&shelf).len(), 2);
}

#[tokio::test]
async fn the_last_backup_is_one_that_is_there() {
    let dir = tempfile::tempdir().unwrap();
    let (app, owner) = site(dir.path()).await;
    let backups = backups_dir(&app.state.config);
    let said = || async {
        let mut known = known(&app.pool).await.unwrap();
        known.since = Some(now_ms() - OLD_MS - HOUR_MS);
        store(&app.pool, &known).await.unwrap();
        let home = format!("/sites/{}/home", crate::testkit::SITE);
        owner.get(&home).await.json()["backup"]["lastAt"].as_i64()
    };
    assert_eq!(said().await, None);
    owner.post("/backups", Value::Null).await.expect(201);
    pause().await;
    make_now(&app.state, Known::default(), now_ms())
        .await
        .unwrap();
    let night = nightly(&app).remove(0);
    assert_eq!(said().await, Some(night.created_at));
    fs::remove_file(backups.join(&night.filename)).unwrap();
    let by_hand = list_stored(&backups).unwrap().remove(0);
    assert_eq!(said().await, Some(by_hand.created_at));
    fs::remove_file(backups.join(&by_hand.filename)).unwrap();
    assert_eq!(said().await, None);
    // Of one in another folder nobody here knows whether it is there.
    let elsewhere = tempfile::tempdir().unwrap();
    let began = now_ms();
    super::super::dated::write(&app.state.config, elsewhere.path(), None, false)
        .await
        .unwrap();
    assert!(said().await.is_some_and(|at| at >= began));
}

#[tokio::test]
async fn nobody_removes_a_backup_that_is_being_unpacked() {
    let dir = tempfile::tempdir().unwrap();
    let (app, owner) = site(dir.path()).await;
    let made = make(&app.state.config).await.unwrap();
    let look = || owner.post("/backups/restore/look", json!({ "backup": made.id }));
    let removes = app.state.backup_slots.clone().try_acquire_owned().unwrap();
    look().await.expect(503);
    drop(removes);
    look().await.expect(200);
    assert_eq!(app.state.backup_slots.available_permits(), 1);
}

/// The pool has one connection. Whoever holds it and asks for another waits for good.
#[tokio::test]
async fn they_are_switched_and_deleted_with_one_connection() {
    let dir = tempfile::tempdir().unwrap();
    let file = format!("sqlite://{}", dir.path().join("gesso.db").display());
    let app = App::with(|config| config.database_url = Some(file)).await;
    assert_eq!(app.pool.options().get_max_connections(), 1);
    let owner = app.person("olive", "owner").await;
    app.state.config.ensure_data_dirs().unwrap();
    let word = gesso_core::content::new_id();
    let hash = argon2::Argon2::default()
        .hash_password(
            word.as_bytes(),
            &SaltString::from_b64("c29tZSBzYWx0").unwrap(),
        )
        .unwrap()
        .to_string();
    sqlx::query(
        "INSERT INTO passwords (user_id, password_hash, recovery_hash) VALUES (?, ?, zeroblob(32))",
    )
    .bind(&owner.id)
    .bind(hash)
    .execute(&app.pool)
    .await
    .unwrap();
    let work = async {
        // The second time there is nothing to do.
        for on in [false, false, true, true] {
            let said = owner.put("/backups/nightly", json!({ "on": on })).await;
            assert_eq!(said.expect(200).json()["on"], on);
        }
        let proof = json!({ "currentPassword": word });
        let done = owner.post("/backups/nightly/delete", proof).await;
        done.expect(200);
        assert_eq!(known(&app.pool).await.unwrap().bytes, 0);
    };
    let work = tokio::time::timeout(std::time::Duration::from_secs(20), work).await;
    work.expect("it waits for another connection");
}
