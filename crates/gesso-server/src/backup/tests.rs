use super::*;
use crate::config::test_config;
use flate2::write::GzEncoder;
use gesso_core::content::{new_id, Site};
use serde_json::Map;
use std::io;
use std::path::Path;

pub(super) fn cfg_for(dir: &Path) -> crate::config::Config {
    crate::config::Config {
        data_dir: dir.to_path_buf(),
        database_url: None,
        ..test_config()
    }
}

pub(super) async fn seed(dir: &Path) -> (String, Vec<u8>) {
    let cfg = cfg_for(dir);
    cfg.ensure_data_dirs().unwrap();
    let pool = gesso_db::connect(&cfg.database_url()).await.unwrap();
    let site = gesso_db::sites::create(
        &pool,
        Site {
            id: new_id(),
            name: "Backup Co".into(),
            domain: "backup.test".into(),
            settings: Map::new(),
            created_at: 0,
        },
    )
    .await
    .unwrap();
    sqlx::query("INSERT INTO meta (key, value) VALUES (?, ?)")
        .bind("backup_marker")
        .bind("keep-me")
        .execute(&pool)
        .await
        .unwrap();
    let media = dir.join("media").join("ab");
    fs::create_dir_all(&media).unwrap();
    let bytes = b"original-media-bytes".to_vec();
    fs::write(media.join("original.bin"), &bytes).unwrap();
    pool.close().await;
    (site.id, bytes)
}

pub(super) async fn marker(dir: &Path) -> Option<String> {
    let cfg = cfg_for(dir);
    let pool = gesso_db::connect(&cfg.database_url()).await.unwrap();
    let value: Option<(String,)> =
        sqlx::query_as("SELECT value FROM meta WHERE key = 'backup_marker'")
            .fetch_optional(&pool)
            .await
            .unwrap();
    pool.close().await;
    value.map(|v| v.0)
}

pub(super) async fn site_name(dir: &Path, id: &str) -> Option<String> {
    let cfg = cfg_for(dir);
    let pool = gesso_db::connect(&cfg.database_url()).await.unwrap();
    let name: Option<(String,)> = sqlx::query_as("SELECT name FROM sites WHERE id = ?")
        .bind(id)
        .fetch_optional(&pool)
        .await
        .unwrap();
    pool.close().await;
    name.map(|v| v.0)
}

#[tokio::test]
async fn verify_archive_accepts_a_fresh_backup() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    seed(&data).await;
    let archive = tmp.path().join("snap.tar.gz");
    backup(&cfg_for(&data), &archive).await.unwrap();
    let report = verify_archive(&archive).unwrap();
    assert!(report.files >= 1);
    assert!(report.bytes > 0);
}

#[test]
fn remove_on_drop_unlinks_staging_files() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("staging.db");
    fs::write(&path, b"vac").unwrap();
    {
        let _guard = RemoveOnDrop(path.clone());
        assert!(path.exists());
    }
    assert!(!path.exists());
}

#[test]
fn list_stored_skips_foreign_names_and_sorts_newest_first() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("gesso-20.tar.gz"), b"a").unwrap();
    fs::write(dir.join("gesso-10.tar.gz"), b"bb").unwrap();
    fs::write(dir.join("notes.txt"), b"nope").unwrap();
    fs::write(dir.join(".gesso-verifyup-aa.tar.gz"), b"tmp").unwrap();
    let listed = list_stored(dir).unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].id, "gesso-20");
    assert_eq!(listed[1].bytes, 2);
    prune_stored(dir, "gesso-20", 1).unwrap();
    let kept = list_stored(dir).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].id, "gesso-20");
}

/// The clock was ahead when some of them were made.
#[test]
fn an_archive_from_the_future_pushes_no_real_one_out() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for at in [10, 20, 30, 900, 901, 902] {
        fs::write(dir.join(format!("gesso-{at}.tar.gz")), b"a").unwrap();
    }
    prune_stored(dir, "gesso-30", 4).unwrap();
    let kept = list_stored(dir).unwrap();
    let kept: Vec<i64> = kept.iter().map(|one| one.created_at).collect();
    assert_eq!(kept, [902, 30, 20, 10]);
    prune_stored(dir, "gesso-30", 3).unwrap();
    assert_eq!(list_stored(dir).unwrap()[0].id, "gesso-30");
    assert_eq!(list_stored(dir).unwrap().len(), 3);
}

pub(super) fn write_tar(path: &Path, files: &[(&str, &[u8])]) {
    let file = File::create(path).unwrap();
    let enc = GzEncoder::new(file, flate2::Compression::default());
    let mut tar = tar::Builder::new(enc);
    for (name, bytes) in files {
        let mut header = tar::Header::new_gnu();
        // Bypass `set_path`, which refuses `..`. Restore must still reject it.
        raw_name(&mut header, name.as_bytes());
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        tar.append(&header, *bytes).unwrap();
    }
    tar.finish().unwrap();
}

fn raw_name(header: &mut tar::Header, name: &[u8]) {
    let slot = &mut header.as_old_mut().name;
    slot.fill(0);
    slot[..name.len()].copy_from_slice(name);
}

pub(super) fn write_symlink_tar(path: &Path) {
    let file = File::create(path).unwrap();
    let enc = GzEncoder::new(file, flate2::Compression::default());
    let mut tar = tar::Builder::new(enc);
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Symlink);
    header.set_path("gesso.db").unwrap();
    header.set_link_name("/tmp/gesso-backup-target").unwrap();
    header.set_size(0);
    header.set_cksum();
    tar.append(&header, io::empty()).unwrap();
    tar.finish().unwrap();
}

pub(super) fn leftover_gesso(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| {
            let n = e.unwrap().file_name().to_string_lossy().into_owned();
            n.starts_with(".gesso-").then_some(n)
        })
        .collect()
}

#[cfg(unix)]
pub(super) fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[cfg(unix)]
#[tokio::test]
async fn backup_archive_is_owner_readable_only() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    seed(&data).await;
    let archive = tmp.path().join("snap.tar.gz");
    backup(&cfg_for(&data), &archive).await.unwrap();
    assert_eq!(mode(&archive), 0o600);
}

#[tokio::test]
async fn a_backup_does_not_upgrade_the_database() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    seed(&data).await;
    let cfg = cfg_for(&data);
    let db = cfg.database();
    let pool = gesso_db::open::open(&db, false).await.unwrap();
    sqlx::query("DELETE FROM _sqlx_migrations WHERE version = ?")
        .bind(gesso_db::open::latest_schema())
        .execute(&pool)
        .await
        .unwrap();
    backup(&cfg, &tmp.path().join("snap.tar.gz")).await.unwrap();
    assert_eq!(gesso_db::open::schema(&pool).await.unwrap().pending, 1);
    pool.close().await;
}

#[test]
fn an_archive_gets_no_more_room_than_there_is() {
    let room = |media, all| Room { media, all };
    let take = |room: &mut Room, name: &str, size| room.take(Path::new(name), size);
    let said = |r: Result<(), BackupError>| r.unwrap_err().to_string();

    let mut small = room(u64::MAX, 100);
    take(&mut small, "gesso.db", 60).unwrap();
    take(&mut small, "media/a", 40).unwrap();
    let why = said(take(&mut small, "media/b", 1));
    assert!(why.contains("not enough disk space"), "{why}");

    // A database is not among the pictures and files.
    let mut limited = room(50, 1 << 40);
    take(&mut limited, "gesso.db", 1 << 30).unwrap();
    take(&mut limited, "media/a", 50).unwrap();
    let why = said(take(&mut limited, "media/b", 1));
    assert!(why.contains("storage limit"), "{why}");

    take(&mut limited, "secret.key", 64).unwrap();
    take(&mut limited, "manifest.json", 9 << 20).unwrap();
    for name in ["secret.key", "manifest.json"] {
        take(&mut limited, name, 1 << 30).unwrap_err();
    }
    let here = Room::on(&std::env::temp_dir(), Some(7));
    assert!(here.media == 7 && here.all > 0);
}

#[tokio::test]
async fn a_full_disk_is_named_with_its_folder() {
    let out = Path::new("/srv/backups/gesso-1.tar.gz");
    let tmp = tempfile::tempdir().unwrap();
    let file = gesso_db::Database::File(tmp.path().join("small.db"));
    let pool = gesso_db::open::open(&file, true).await.unwrap();
    sqlx::query("CREATE TABLE t (b BLOB)")
        .execute(&pool)
        .await
        .unwrap();
    gesso_db::open::limit(&pool, 64 * 1024).await.unwrap();
    let full = sqlx::query("INSERT INTO t VALUES (zeroblob(100000))")
        .execute(&pool)
        .await
        .unwrap_err();
    for error in [
        BackupError::Db(full.into()),
        BackupError::Io(io::ErrorKind::StorageFull.into()),
    ] {
        let said = on_full(error, out).to_string();
        assert!(
            said.starts_with("the disk that holds /srv/backups is full"),
            "{said}"
        );
        assert!(said.contains("Nothing was changed"), "{said}");
    }

    // Any other reason is said too, without the layers around it.
    let other = sqlx::query("SELECT 1 FROM nowhere")
        .execute(&pool)
        .await
        .unwrap_err();
    let said = on_full(BackupError::Db(other.into()), out).to_string();
    assert_eq!(said, "database: no such table: nowhere");
}

/// Whichever byte is wrong, people read the same sentence, and it is the one that the
/// docs explain.
#[tokio::test]
async fn a_damaged_backup_says_that_it_is_damaged() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    seed(&data).await;
    let good = tmp.path().join("good.tar.gz");
    backup(&cfg_for(&data), &good).await.unwrap();
    let bytes = fs::read(&good).unwrap();
    let bad = tmp.path().join("bad.tar.gz");
    let mut found = 0;
    for part in 1..60 {
        let mut bytes = bytes.clone();
        // The head of the file says what it is, and is another sentence.
        let at = 16 + (bytes.len() - 17) * part / 60;
        bytes[at] ^= 0x10;
        fs::write(&bad, &bytes).unwrap();
        let Err(error) = verify_archive(&bad) else {
            continue;
        };
        found += 1;
        let said = error.to_string();
        assert!(
            said.starts_with("the backup is damaged or incomplete (")
                && said.ends_with("Nothing was changed"),
            "byte {at}: {said}"
        );
    }
    assert!(found > 50, "{found}");
}
