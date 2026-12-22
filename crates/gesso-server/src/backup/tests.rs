use super::*;
use crate::config::test_config;
use flate2::write::GzEncoder;
use gesso_core::content::{new_id, Site};
use serde_json::Map;
use std::io;
use std::path::Path;

fn cfg_for(dir: &Path) -> crate::config::Config {
    crate::config::Config {
        data_dir: dir.to_path_buf(),
        database_url: None,
        ..test_config()
    }
}

async fn seed(dir: &Path) -> (String, Vec<u8>) {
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

async fn marker(dir: &Path) -> Option<String> {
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

async fn site_name(dir: &Path, id: &str) -> Option<String> {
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
    prune_stored(dir, 1).unwrap();
    let kept = list_stored(dir).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].id, "gesso-20");
}

#[tokio::test]
async fn round_trip_preserves_sqlite_and_media() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let (site_id, media_bytes) = seed(&data).await;
    let archive = tmp.path().join("snap.tar.gz");
    let cfg = cfg_for(&data);
    // Online backup: the pool stays open (WAL) while VACUUM INTO runs.
    let live = gesso_db::connect(&cfg.database_url()).await.unwrap();
    backup(&cfg, &archive).await.unwrap();
    live.close().await;

    let pool = gesso_db::connect(&cfg.database_url()).await.unwrap();
    sqlx::query("UPDATE meta SET value = 'changed' WHERE key = 'backup_marker'")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE FROM sites")
        .execute(&pool)
        .await
        .unwrap();
    pool.close().await;
    fs::write(
        data.join("media").join("ab").join("original.bin"),
        b"replaced",
    )
    .unwrap();
    fs::write(data.join("media").join("ab").join("extra.bin"), b"new").unwrap();

    restore(&archive, &data).unwrap();

    assert!(!data.join("manifest.json").exists());
    assert!(leftover_gesso(&data).is_empty());
    assert_eq!(marker(&data).await.as_deref(), Some("keep-me"));
    assert_eq!(
        site_name(&data, &site_id).await.as_deref(),
        Some("Backup Co")
    );
    assert_eq!(
        fs::read(data.join("media").join("ab").join("original.bin")).unwrap(),
        media_bytes
    );
    assert!(!data.join("media").join("ab").join("extra.bin").exists());
}

#[tokio::test]
async fn restore_failure_leaves_existing_data() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    seed(&data).await;
    fs::write(data.join("keep.txt"), b"still here").unwrap();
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
    let err = restore(&archive, &data).unwrap_err();
    assert!(err.to_string().contains("checksum") || err.to_string().contains("manifest"));
    assert_eq!(fs::read(data.join("keep.txt")).unwrap(), b"still here");
    assert_eq!(marker(&data).await.as_deref(), Some("keep-me"));
    assert!(leftover_gesso(&data).is_empty());
}

#[test]
fn restore_rejects_path_traversal() {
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
    assert!(restore(&archive, &dest).is_err());
    assert_eq!(fs::read(dest.join("keep.txt")).unwrap(), b"ok");
    assert!(!tmp.path().join("evil.txt").exists());
    assert!(leftover_gesso(&dest).is_empty());
}

#[test]
fn restore_rejects_symlinks() {
    let tmp = tempfile::tempdir().unwrap();
    let dest = tmp.path().join("data");
    fs::create_dir_all(&dest).unwrap();
    fs::write(dest.join("keep.txt"), b"ok").unwrap();
    let archive = tmp.path().join("link.tar.gz");
    write_symlink_tar(&archive);
    assert!(restore(&archive, &dest).is_err());
    assert_eq!(fs::read(dest.join("keep.txt")).unwrap(), b"ok");
}

fn write_tar(path: &Path, files: &[(&str, &[u8])]) {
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

fn write_symlink_tar(path: &Path) {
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

fn leftover_gesso(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| {
            let n = e.unwrap().file_name().to_string_lossy().into_owned();
            n.starts_with(".gesso-").then_some(n)
        })
        .collect()
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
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

#[cfg(unix)]
#[tokio::test]
async fn restore_data_dir_is_private_and_drops_manifest() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    seed(&data).await;
    let archive = tmp.path().join("snap.tar.gz");
    backup(&cfg_for(&data), &archive).await.unwrap();
    let mut open = fs::metadata(&data).unwrap().permissions();
    open.set_mode(0o755);
    fs::set_permissions(&data, open).unwrap();
    restore(&archive, &data).unwrap();
    assert_eq!(mode(&data), 0o700);
    assert!(!data.join("manifest.json").exists());
    assert!(leftover_gesso(&data).is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn restore_stages_inside_data_dir_when_parent_is_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let parent = tmp.path().join("ro");
    let data = parent.join("data");
    seed(&data).await;
    let archive = tmp.path().join("snap.tar.gz");
    backup(&cfg_for(&data), &archive).await.unwrap();
    fs::write(data.join("extra.bin"), b"x").unwrap();

    let mut ro = fs::metadata(&parent).unwrap().permissions();
    ro.set_mode(0o555);
    fs::set_permissions(&parent, ro).unwrap();
    let result = restore(&archive, &data);
    let mut rw = fs::metadata(&parent).unwrap().permissions();
    rw.set_mode(0o755);
    fs::set_permissions(&parent, rw).unwrap();
    result.unwrap();

    assert!(!data.join("manifest.json").exists());
    assert!(!data.join("extra.bin").exists());
    assert_eq!(mode(&data), 0o700);
    assert_eq!(marker(&data).await.as_deref(), Some("keep-me"));
    assert!(leftover_gesso(&data).is_empty());
}

#[tokio::test]
async fn the_encryption_key_is_packed_only_on_request() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    seed(&data).await;
    let cfg = cfg_for(&data);
    assert!(write_backup(&cfg, &tmp.path().join("none.tar.gz"), true)
        .await
        .is_err());
    fs::write(data.join(KEY_FILE), "k".repeat(64)).unwrap();
    let plain = tmp.path().join("plain.tar.gz");
    let full = tmp.path().join("full.tar.gz");
    backup(&cfg, &plain).await.unwrap();
    write_backup(&cfg, &full, true).await.unwrap();

    // A new machine gets the key only from the archive that was asked to hold it.
    let fresh = tmp.path().join("fresh");
    restore(&plain, &fresh).unwrap();
    assert!(!fresh.join(KEY_FILE).exists());
    let moved = tmp.path().join("moved");
    restore(&full, &moved).unwrap();
    assert_eq!(
        fs::read_to_string(moved.join(KEY_FILE)).unwrap(),
        "k".repeat(64)
    );

    // Rolling back in place keeps the key that opens the restored rows.
    restore(&plain, &data).unwrap();
    assert_eq!(
        fs::read_to_string(data.join(KEY_FILE)).unwrap(),
        "k".repeat(64)
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for file in [moved.join(KEY_FILE), moved.join(DB_NAME)] {
            let mode = fs::metadata(file).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0);
        }
    }
}
