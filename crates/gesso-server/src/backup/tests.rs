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
    prune_stored(dir, 1).unwrap();
    let kept = list_stored(dir).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].id, "gesso-20");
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
