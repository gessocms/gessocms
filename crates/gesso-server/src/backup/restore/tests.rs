use super::*;
use crate::backup::tests::{
    cfg_for, leftover_gesso, marker, seed, site_name, write_symlink_tar, write_tar,
};
use crate::backup::{backup, write_backup};
use sha2::Digest;

type Outcome = Result<Option<Restored>, BackupError>;

async fn restore_yes(config: &Config, archive: &Path) -> Outcome {
    restore(config, archive, &mut |_| Ok(true)).await
}

/// Change the live site after a backup was taken.
async fn edit(dir: &Path) {
    let pool = gesso_db::connect(&cfg_for(dir).database_url())
        .await
        .unwrap();
    sqlx::query("UPDATE meta SET value = 'changed' WHERE key = 'backup_marker'")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
    fs::write(dir.join("media/ab/original.bin"), b"replaced").unwrap();
    fs::write(dir.join("media/ab/extra.bin"), b"new").unwrap();
}

/// A site with a backup inside `backups/`, edited since.
async fn edited_site(tmp: &Path) -> (Config, PathBuf) {
    let data = tmp.join("data");
    seed(&data).await;
    let cfg = cfg_for(&data);
    let dir = crate::backup::backups_dir(&cfg);
    fs::create_dir_all(&dir).unwrap();
    let archive = dir.join("gesso-20.tar.gz");
    backup(&cfg, &archive).await.unwrap();
    fs::write(dir.join("gesso-10.tar.gz"), b"older backup").unwrap();
    edit(&data).await;
    (cfg, archive)
}

fn previous(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            let name = p.file_name().unwrap().to_string_lossy();
            name.starts_with(PREVIOUS_PREFIX)
        })
        .collect()
}

async fn assert_restored(dir: &Path) {
    assert_eq!(marker(dir).await.as_deref(), Some("keep-me"));
    assert_eq!(
        fs::read(dir.join("media/ab/original.bin")).unwrap(),
        b"original-media-bytes"
    );
    assert!(!dir.join("media/ab/extra.bin").exists());
    assert!(leftover_gesso(dir).is_empty(), "{:?}", leftover_gesso(dir));
}

async fn assert_unchanged(dir: &Path) {
    assert_eq!(marker(dir).await.as_deref(), Some("changed"));
    assert_eq!(
        fs::read(dir.join("media/ab/original.bin")).unwrap(),
        b"replaced"
    );
    assert!(previous(dir).is_empty());
    assert!(leftover_gesso(dir).is_empty(), "{:?}", leftover_gesso(dir));
}

#[tokio::test]
async fn restoring_from_the_backups_folder_keeps_every_backup() {
    let tmp = tempfile::tempdir().unwrap();
    let (cfg, archive) = edited_site(tmp.path()).await;
    let data = &cfg.data_dir;
    fs::write(data.join("notes.txt"), b"mine").unwrap();
    fs::create_dir_all(data.join("public")).unwrap();
    fs::write(data.join("public/index.html"), b"site").unwrap();
    let before = fs::read(&archive).unwrap();

    let done = restore_yes(&cfg, &archive).await.unwrap().unwrap();

    assert_eq!(fs::read(&archive).unwrap(), before);
    assert_eq!(
        fs::read(data.join("backups/gesso-10.tar.gz")).unwrap(),
        b"older backup"
    );
    assert_eq!(fs::read(data.join("notes.txt")).unwrap(), b"mine");
    assert_eq!(fs::read(data.join("public/index.html")).unwrap(), b"site");
    assert_restored(data).await;

    // The replaced data is complete and usable on its own.
    let kept = previous(data);
    assert_eq!(done.previous, kept);
    assert_eq!(kept.len(), 1);
    assert_eq!(marker(&kept[0]).await.as_deref(), Some("changed"));
    assert_eq!(
        fs::read(kept[0].join("media/ab/extra.bin")).unwrap(),
        b"new"
    );
    assert_eq!(done.media.unwrap().files, 1);
}

#[tokio::test]
async fn round_trip_into_a_new_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let (site_id, media) = seed(&data).await;
    let archive = tmp.path().join("snap.tar.gz");
    // Online backup: the pool stays open (WAL) while the copy is made.
    let live = gesso_db::connect(&cfg_for(&data).database_url())
        .await
        .unwrap();
    backup(&cfg_for(&data), &archive).await.unwrap();
    live.close().await;

    let fresh = tmp.path().join("new/data");
    let mut ask = |_: &Restored| panic!("there is nothing to replace, so nothing to ask");
    let done = restore(&cfg_for(&fresh), &archive, &mut ask)
        .await
        .unwrap()
        .unwrap();
    assert!(done.previous.is_empty());
    assert!(previous(&fresh).is_empty());
    assert!(!fresh.join("manifest.json").exists());
    assert_eq!(
        site_name(&fresh, &site_id).await.as_deref(),
        Some("Backup Co")
    );
    assert_eq!(
        fs::read(fresh.join("media/ab/original.bin")).unwrap(),
        media
    );
}

/// Rows that let someone in, and one used invite that is only a record.
async fn sign_ins(dir: &Path) -> Vec<i64> {
    let pool = gesso_db::connect(&cfg_for(dir).database_url())
        .await
        .unwrap();
    let mut found = Vec::new();
    for count in [
        "SELECT COUNT(*) FROM sessions",
        "SELECT COUNT(*) FROM password_resets",
        "SELECT COUNT(*) FROM challenges",
        "SELECT COUNT(*) FROM preview_links",
        "SELECT COUNT(*) FROM invites WHERE used_at IS NULL",
        "SELECT COUNT(*) FROM invites WHERE used_at IS NOT NULL",
    ] {
        found.push(sqlx::query_scalar(count).fetch_one(&pool).await.unwrap());
    }
    pool.close().await;
    found
}

#[tokio::test]
async fn a_restore_ends_the_sign_ins_and_links_in_the_backup() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    seed(&data).await;
    let pool = gesso_db::connect(&cfg_for(&data).database_url())
        .await
        .unwrap();
    for query in [
        "INSERT INTO users (id, name, role, created_at) VALUES ('gone', 'Gone', 'owner', 1)",
        "INSERT INTO sessions (token_hash, user_id, created_at, expires_at)
         VALUES (zeroblob(32), 'gone', 1, 9e15)",
        "INSERT INTO password_resets (token_hash, user_id, created_at, expires_at)
         VALUES (zeroblob(32), 'gone', 1, 9e15)",
        "INSERT INTO challenges (challenge_hash, kind, ip, expires_at)
         VALUES (zeroblob(32), 'login', '127.0.0.1', 9e15)",
        "INSERT INTO preview_links (id, token_hash, site_id, comments, created_by, created_at, expires_at)
         SELECT 'link', zeroblob(32), id, 0, 'gone', 1, 9e15 FROM sites LIMIT 1",
        "INSERT INTO schedules (target_kind, target_id, publish_at, due_at)
         VALUES ('page', 'due', '', 1), ('page', 'later', '', 9e15)",
        "INSERT INTO invites (token_hash, role, created_at, expires_at, used_at)
         VALUES (zeroblob(32), 'editor', 1, 9e15, NULL), (randomblob(32), 'editor', 1, 9e15, 2)",
    ] {
        sqlx::query(query).execute(&pool).await.unwrap();
    }
    pool.close().await;
    assert_eq!(sign_ins(&data).await, [1, 1, 1, 1, 1, 1]);

    let archive = tmp.path().join("snap.tar.gz");
    backup(&cfg_for(&data), &archive).await.unwrap();
    let copy = tmp.path().join("pre-upgrade-1.db");
    fs::copy(data.join("gesso.db"), &copy).unwrap();
    for (name, source) in [("from-archive", &archive), ("from-copy", &copy)] {
        let fresh = tmp.path().join(name);
        restore_yes(&cfg_for(&fresh), source)
            .await
            .unwrap()
            .unwrap();
        for extra in ["gesso.db-wal", "gesso.db-shm"] {
            assert!(!fresh.join(extra).exists(), "{name} left {extra}");
        }
        assert_eq!(sign_ins(&fresh).await, [0, 0, 0, 0, 0, 1], "{name}");
        let pool = gesso_db::connect(&cfg_for(&fresh).database_url())
            .await
            .unwrap();
        let plans: Vec<(String, bool)> =
            sqlx::query_as("SELECT status, reason IS NOT NULL FROM schedules ORDER BY target_id")
                .fetch_all(&pool)
                .await
                .unwrap();
        pool.close().await;
        let kept = [("stale".to_owned(), true), ("pending".to_owned(), false)];
        assert_eq!(plans, kept, "{name}");
    }
    // The backup itself is only read.
    assert_eq!(sign_ins(&data).await, [1, 1, 1, 1, 1, 1]);
}

#[tokio::test]
async fn saying_no_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (cfg, archive) = edited_site(tmp.path()).await;
    let done = restore(&cfg, &archive, &mut |plan| {
        assert_eq!(plan.previous.len(), 1);
        Ok(false)
    })
    .await
    .unwrap();
    assert!(done.is_none());
    assert_unchanged(&cfg.data_dir).await;
}

#[tokio::test]
async fn refuses_while_a_server_uses_the_data() {
    let tmp = tempfile::tempdir().unwrap();
    let (cfg, archive) = edited_site(tmp.path()).await;
    let lock = datadir::lock(&cfg.data_dir).unwrap();
    let err = restore_yes(&cfg, &archive).await.unwrap_err().to_string();
    assert!(err.contains("Gesso is running"), "{err}");
    drop(lock);

    // A version from before the lock, or a database tool.
    let other = gesso_db::connect(&cfg.database_url()).await.unwrap();
    let err = restore_yes(&cfg, &archive).await.unwrap_err().to_string();
    assert!(err.contains("another program"), "{err}");
    other.close().await;
    assert_unchanged(&cfg.data_dir).await;

    restore_yes(&cfg, &archive).await.unwrap().unwrap();
    assert_restored(&cfg.data_dir).await;
}

/// Unpack and write the journal, then run at most `steps` renames.
async fn interrupted(
    cfg: &Config,
    archive: &Path,
    steps: usize,
) -> (Journal, Vec<(PathBuf, PathBuf)>, bool) {
    let dest = cfg.data_dir.canonicalize().unwrap();
    let incoming = crate::backup::child_temp(&dest, INCOMING).unwrap();
    fs::create_dir(&incoming).unwrap();
    crate::backup::unpack(archive, &incoming, Room::on(&incoming, None)).unwrap();
    fs::remove_file(incoming.join(MANIFEST_NAME)).unwrap();
    let mut cleanup = Cleanup(Vec::new());
    let journal = plan(
        &dest,
        &cfg.database().file().unwrap(),
        &incoming,
        &mut cleanup,
    )
    .unwrap();
    std::mem::forget(cleanup);
    write_journal(&dest, &journal).unwrap();
    let mut left = steps;
    let mut moved = Vec::new();
    let result = carry_out(&dest, &journal, &mut moved, &mut || {
        if left == 0 {
            return Err(io::Error::other("power cut"));
        }
        left -= 1;
        Ok(())
    });
    (journal, moved, result.is_ok())
}

#[tokio::test]
async fn a_crash_at_any_step_is_finished_at_the_next_start() {
    for steps in 0.. {
        let tmp = tempfile::tempdir().unwrap();
        let (cfg, archive) = edited_site(tmp.path()).await;
        // A log without its database would be lost data.
        let [wal, shm, _] = datadir::database_files(&cfg.data_dir.join("gesso.db"));
        fs::write(wal, b"").unwrap();
        fs::write(shm, b"").unwrap();
        let (_, _, complete) = interrupted(&cfg, &archive, steps).await;
        assert!(refuse_if_interrupted(&cfg.data_dir).is_err());

        let kept = finish_interrupted(&cfg.data_dir).unwrap().unwrap();
        assert_restored(&cfg.data_dir).await;
        assert_eq!(previous(&cfg.data_dir), std::slice::from_ref(&kept));
        assert_eq!(marker(&kept).await.as_deref(), Some("changed"));
        assert_eq!(fs::read(kept.join("media/ab/extra.bin")).unwrap(), b"new");
        assert!(refuse_if_interrupted(&cfg.data_dir).is_ok());
        assert!(finish_interrupted(&cfg.data_dir).unwrap().is_none());
        if complete {
            assert_eq!(steps, 6, "wal, shm, database out and in, media out and in");
            break;
        }
    }
}

#[tokio::test]
async fn a_failed_step_puts_everything_back() {
    for steps in 0..4 {
        let tmp = tempfile::tempdir().unwrap();
        let (cfg, archive) = edited_site(tmp.path()).await;
        let dest = cfg.data_dir.canonicalize().unwrap();
        let (journal, moved, complete) = interrupted(&cfg, &archive, steps).await;
        assert!(!complete);
        let mut cleanup = Cleanup(vec![dest.join(&journal.incoming)]);
        let err = undo(
            &dest,
            &journal,
            &moved,
            &io::Error::other("disk"),
            &mut cleanup,
        );
        assert!(err.to_string().contains("put back"), "{err}");
        drop(cleanup);
        assert_unchanged(&cfg.data_dir).await;
    }
}

#[tokio::test]
async fn a_restore_that_died_while_unpacking_leaves_no_trace() {
    let tmp = tempfile::tempdir().unwrap();
    let (cfg, _) = edited_site(tmp.path()).await;
    let half = cfg.data_dir.join(".gesso-incoming-0011223344556677");
    fs::create_dir(&half).unwrap();
    fs::write(half.join("gesso.db"), b"half").unwrap();
    assert!(finish_interrupted(&cfg.data_dir).unwrap().is_none());
    assert_unchanged(&cfg.data_dir).await;
}

#[tokio::test]
async fn a_database_copy_replaces_only_the_database() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    seed(&data).await;
    let cfg = cfg_for(&data);
    let copy = tmp.path().join("pre-upgrade-1-schema1.db");
    let pool = gesso_db::connect(&cfg.database_url()).await.unwrap();
    gesso_db::open::copy_into(&pool, &copy).await.unwrap();
    pool.close().await;
    edit(&data).await;

    let done = restore_yes(&cfg, &copy).await.unwrap().unwrap();
    assert_eq!(done.media, None);
    assert_eq!(marker(&data).await.as_deref(), Some("keep-me"));
    assert_eq!(fs::read(data.join("media/ab/extra.bin")).unwrap(), b"new");
}

#[tokio::test]
async fn a_database_outside_the_data_directory_is_replaced_where_it_is() {
    let tmp = tempfile::tempdir().unwrap();
    let (cfg, archive) = edited_site(tmp.path()).await;
    let elsewhere = tmp.path().join("db folder");
    fs::create_dir(&elsewhere).unwrap();
    let file = elsewhere.join("live.db");
    fs::rename(cfg.data_dir.join("gesso.db"), &file).unwrap();
    let cfg = Config {
        database_url: Some(format!("sqlite://{}", file.display())),
        ..cfg
    };

    let done = restore_yes(&cfg, &archive).await.unwrap().unwrap();
    assert!(!cfg.data_dir.join("gesso.db").exists());
    let pool = gesso_db::connect(&cfg.database_url()).await.unwrap();
    let value: String = sqlx::query_scalar("SELECT value FROM meta WHERE key = 'backup_marker'")
        .fetch_one(&pool)
        .await
        .unwrap();
    pool.close().await;
    assert_eq!(value, "keep-me");
    assert_eq!(done.previous.len(), 2, "{:?}", done.previous);
    assert!(previous(&elsewhere)[0].join("live.db").is_file());
    assert!(previous(&cfg.data_dir)[0]
        .join("media/ab/extra.bin")
        .is_file());
}

/// An archive whose checksums are right for whatever `database` holds.
fn archive_of(path: &Path, database: &[u8]) {
    let sum = crate::backup::hex(&sha2::Sha256::digest(database));
    let manifest = format!(
        r#"{{"version":1,"created_at":1,"files":[{{"path":"gesso.db","sha256":"{sum}","size":{}}}]}}"#,
        database.len()
    );
    write_tar(
        path,
        &[
            ("gesso.db", database),
            ("manifest.json", manifest.as_bytes()),
        ],
    );
}

#[tokio::test]
async fn a_backup_the_server_could_not_open_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let (cfg, _) = edited_site(tmp.path()).await;
    let archive = tmp.path().join("x.tar.gz");

    archive_of(&archive, b"SQLite format 3\0 and then nothing useful");
    let err = restore_yes(&cfg, &archive).await.unwrap_err().to_string();
    assert!(err.contains("damaged"), "{err}");

    let newer = tmp.path().join("newer.db");
    let pool = gesso_db::connect(&cfg.database_url()).await.unwrap();
    gesso_db::open::copy_into(&pool, &newer).await.unwrap();
    pool.close().await;
    let pool = gesso_db::connect(&format!("sqlite://{}", newer.display()))
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO _sqlx_migrations (version, description, success, checksum, execution_time)
         VALUES (9999, 'future', 1, x'00', 0)",
    )
    .execute(&pool)
    .await
    .unwrap();
    pool.close().await;
    archive_of(&archive, &fs::read(&newer).unwrap());
    let err = restore_yes(&cfg, &archive).await.unwrap_err().to_string();
    assert!(err.contains("newer Gesso"), "{err}");

    let (_, whole) = edited_site(&tmp.path().join("cut")).await;
    let bytes = fs::read(&whole).unwrap();
    fs::write(&archive, &bytes[..bytes.len() / 2]).unwrap();
    let err = restore_yes(&cfg, &archive).await.unwrap_err().to_string();
    assert!(err.contains("damaged or incomplete"), "{err}");

    fs::write(&archive, b"holiday.jpg").unwrap();
    let err = restore_yes(&cfg, &archive).await.unwrap_err().to_string();
    assert!(err.contains("not a Gesso backup"), "{err}");
    let err = restore_yes(&cfg, &tmp.path().join("gone.tar.gz"))
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("cannot read"), "{err}");
    assert_unchanged(&cfg.data_dir).await;
}

#[tokio::test]
async fn a_bad_checksum_is_refused_and_a_new_directory_is_not_left_behind() {
    let tmp = tempfile::tempdir().unwrap();
    let (cfg, _) = edited_site(tmp.path()).await;
    let archive = tmp.path().join("bad.tar.gz");
    write_tar(
        &archive,
        &[
            ("gesso.db", b"not-a-database"),
            (
                "manifest.json",
                br#"{"version":1,"created_at":1,"files":[{"path":"gesso.db","sha256":"00","size":4}]}"#,
            ),
        ],
    );
    let err = restore_yes(&cfg, &archive).await.unwrap_err().to_string();
    assert!(
        err.contains("checksum") || err.contains("manifest"),
        "{err}"
    );
    assert_unchanged(&cfg.data_dir).await;

    let fresh = tmp.path().join("fresh");
    assert!(restore_yes(&cfg_for(&fresh), &archive).await.is_err());
    assert!(!fresh.exists());
}

#[tokio::test]
async fn path_traversal_and_links_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("data");
    fs::create_dir_all(&dest).unwrap();
    fs::write(dest.join("keep.txt"), b"ok").unwrap();
    let archive = tmp.path().join("slip.tar.gz");
    write_tar(
        &archive,
        &[
            ("gesso.db", b"db"),
            ("../evil.txt", b"nope"),
            (
                "manifest.json",
                br#"{"version":1,"created_at":1,"files":[{"path":"gesso.db","sha256":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","size":2}]}"#,
            ),
        ],
    );
    assert!(restore_yes(&cfg_for(&dest), &archive).await.is_err());
    assert!(!tmp.path().join("evil.txt").exists());
    write_symlink_tar(&archive);
    assert!(restore_yes(&cfg_for(&dest), &archive).await.is_err());
    assert_eq!(fs::read(dest.join("keep.txt")).unwrap(), b"ok");
    assert!(leftover_gesso(&dest).is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn works_inside_a_read_only_parent_and_keeps_data_private() {
    use crate::backup::tests::mode;
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().join("ro");
    fs::create_dir(&parent).unwrap();
    let (cfg, archive) = edited_site(&parent).await;
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o555)).unwrap();
    let result = restore_yes(&cfg, &archive).await;
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o755)).unwrap();
    result.unwrap().unwrap();
    assert_restored(&cfg.data_dir).await;
    assert_eq!(mode(&cfg.data_dir.join("gesso.db")), 0o600);
    assert_eq!(mode(&previous(&cfg.data_dir)[0]), 0o700);
}

#[tokio::test]
async fn the_encryption_key_travels_only_when_it_was_asked_for() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    seed(&data).await;
    let mut cfg = cfg_for(&data);
    // Without GESSO_SECRET. With it a key is made for the copy, see
    // `auth::tests::moving`.
    cfg.secret = None;
    let key = "k".repeat(64);
    let (plain, full) = (tmp.path().join("a.tar.gz"), tmp.path().join("b.tar.gz"));
    assert!(write_backup(&cfg, &full, true, true).await.is_err());
    fs::write(data.join(KEY_FILE), &key).unwrap();
    backup(&cfg, &plain).await.unwrap();
    write_backup(&cfg, &full, true, true).await.unwrap();

    // A new machine gets the key only from the archive that was asked to hold it.
    let fresh = tmp.path().join("fresh");
    restore_yes(&cfg_for(&fresh), &plain).await.unwrap();
    assert!(!fresh.join(KEY_FILE).exists());
    let moved = tmp.path().join("moved");
    restore_yes(&cfg_for(&moved), &full).await.unwrap();
    assert_eq!(fs::read_to_string(moved.join(KEY_FILE)).unwrap(), key);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for file in [moved.join(KEY_FILE), moved.join(DB_NAME)] {
            let mode = fs::metadata(file).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0);
        }
    }

    // Rolling back in place keeps the key that opens the restored rows.
    restore_yes(&cfg, &plain).await.unwrap();
    assert_eq!(fs::read_to_string(data.join(KEY_FILE)).unwrap(), key);

    // An archive with another key replaces it, and the old one is kept.
    fs::write(data.join(KEY_FILE), "x".repeat(64)).unwrap();
    let done = restore_yes(&cfg, &full).await.unwrap().unwrap();
    assert_eq!(fs::read_to_string(data.join(KEY_FILE)).unwrap(), key);
    assert_eq!(
        fs::read_to_string(done.previous[0].join(KEY_FILE)).unwrap(),
        "x".repeat(64)
    );
}

#[tokio::test]
async fn a_way_back_that_is_cut_short_is_finished_at_the_next_start() {
    for steps in 0.. {
        let tmp = tempfile::tempdir().unwrap();
        let (cfg, archive) = edited_site(tmp.path()).await;
        let live = cfg.data_dir.join(DB_NAME);
        let [wal, shm, _] = datadir::database_files(&live);
        let staged = arrive(&cfg, &archive).await.unwrap();
        fs::write(staged.key(), "k".repeat(64)).unwrap();
        let installed = install(&cfg, staged).await.unwrap();
        assert_eq!(marker(&cfg.data_dir).await.as_deref(), Some("keep-me"));
        // A log that was moved aside with its database comes back with it.
        for (_, log) in &installed.journal.items[0].along {
            fs::write(installed.dest.join(log), b"").unwrap();
        }

        let mut cleanup = Cleanup(Vec::new());
        let back = installed.way_back(&mut cleanup).unwrap();
        std::mem::forget(cleanup);
        let dest = installed.dest;
        write_journal(&dest, &back).unwrap();
        let mut left = steps;
        let result = carry_out(&dest, &back, &mut Vec::new(), &mut || {
            if left == 0 {
                return Err(io::Error::other("power cut"));
            }
            left -= 1;
            Ok(())
        });
        finish_interrupted(&dest).unwrap();
        assert!(wal.exists() && shm.exists(), "step {steps}");
        assert!(!dest.join(KEY_FILE).exists(), "step {steps}");
        assert_unchanged(&dest).await;
        if result.is_ok() {
            assert!(steps > 6, "{steps}");
            break;
        }
    }
}

/// Every file and folder below `dir`, and `dir` itself.
fn tree(dir: &Path) -> Vec<PathBuf> {
    let mut all = vec![dir.to_path_buf()];
    for entry in fs::read_dir(dir).unwrap() {
        let entry = entry.unwrap();
        match entry.file_type().unwrap().is_dir() {
            true => all.extend(tree(&entry.path())),
            false => all.push(entry.path()),
        }
    }
    all
}

/// [`put`] with `flush` in place of the one that reaches the drive.
async fn put_with(cfg: &Config, staged: Staged, flush: Flush<'_>) -> Result<(), BackupError> {
    let dest = cfg.data_dir.canonicalize().unwrap();
    let database = cfg.database().file().unwrap();
    let mut yes = |_: &Restored| Ok(true);
    let done = put(&dest, &cfg.data_dir, &database, staged, &mut yes, flush).await?;
    assert!(done.is_some());
    Ok(())
}

/// If the power fails, the journal must never name a file that is not on the drive.
#[tokio::test]
async fn everything_is_flushed_once_before_the_journal_and_the_first_move() {
    let tmp = tempfile::tempdir().unwrap();
    let (cfg, _) = edited_site(tmp.path()).await;
    let dest = cfg.data_dir.canonicalize().unwrap();
    // More files than are flushed one by one on Linux, in folders within folders.
    let source = tmp.path().join("large");
    seed(&source).await;
    for i in 0..100 {
        let folder = source.join(format!("media/{:02x}/sizes", i % 7));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(format!("{i}.jpg")), [i; 3000]).unwrap();
    }
    fs::write(source.join(KEY_FILE), "k".repeat(64)).unwrap();
    let source = Config {
        secret: None,
        ..cfg_for(&source)
    };
    let archive = tmp.path().join("large.tar.gz");
    write_backup(&source, &archive, true, true).await.unwrap();

    let staged = stage(&dest, &archive, Kind::Archive, None).await.unwrap();
    let flushes = std::cell::Cell::new(0);
    let flush = |folder: &Path, all: &[PathBuf]| {
        flushes.set(flushes.get() + 1);
        assert!(!dest.join(JOURNAL).exists());
        assert!(previous(&dest).is_empty());
        assert_eq!(
            fs::read(dest.join("media/ab/original.bin")).unwrap(),
            b"replaced"
        );
        let mut wanted = tree(folder);
        wanted.push(dest.clone());
        // Windows has no flush for folders.
        wanted.retain(|path| cfg!(unix) || path.is_file());
        let mut given = all.to_vec();
        given.sort();
        wanted.sort();
        assert_eq!(given, wanted);
        assert!(given.iter().filter(|path| path.is_file()).count() > 100);
        flush_all(folder, all)
    };
    put_with(&cfg, staged, &flush).await.unwrap();
    assert_eq!(flushes.get(), 1);
    assert_eq!(marker(&dest).await.as_deref(), Some("keep-me"));
    assert_eq!(
        fs::read(dest.join("media/06/sizes/97.jpg")).unwrap(),
        [97; 3000]
    );
    assert!(leftover_gesso(&dest).is_empty());
}

#[tokio::test]
async fn a_flush_that_fails_stops_the_restore_and_nothing_was_changed() {
    let tmp = tempfile::tempdir().unwrap();
    let (cfg, archive) = edited_site(tmp.path()).await;
    let dest = cfg.data_dir.canonicalize().unwrap();
    for (kind, says) in [
        (io::ErrorKind::StorageFull, "not enough disk space"),
        (io::ErrorKind::QuotaExceeded, "not enough disk space"),
        (io::ErrorKind::Other, "could not be written to the disk"),
    ] {
        let staged = stage(&dest, &archive, Kind::Archive, None).await.unwrap();
        let fail = |_: &Path, _: &[PathBuf]| Err(kind.into());
        let error = put_with(&cfg, staged, &fail).await.unwrap_err();
        let said = error.to_string();
        assert!(said.contains(says), "{said}");
        assert!(said.contains("Nothing was changed"), "{said}");
        assert_unchanged(&dest).await;
    }
    // The real one says so too when a file of it is not there.
    flush_all(&dest, &[dest.join("gone")]).unwrap_err();
}

/// What a server unpacks is flushed before it stops. Then only what was changed
/// since is left to do, and the site is away for a shorter time.
#[tokio::test]
async fn a_server_flushes_the_pictures_before_it_stops() {
    let tmp = tempfile::tempdir().unwrap();
    let (cfg, archive) = edited_site(tmp.path()).await;
    let dest = cfg.data_dir.canonicalize().unwrap();
    let staged = arrive(&cfg, &archive).await.unwrap();
    fs::write(staged.key(), "k".repeat(64)).unwrap();
    let flush = |folder: &Path, all: &[PathBuf]| {
        assert!(!dest.join(JOURNAL).exists());
        let mut files: Vec<_> = all.iter().filter(|path| path.is_file()).collect();
        files.sort();
        assert_eq!(files, [&folder.join(DB_NAME), &folder.join(KEY_FILE)]);
        flush_all(folder, all)
    };
    put_with(&cfg, staged, &flush).await.unwrap();
    assert_restored(&dest).await;
}
