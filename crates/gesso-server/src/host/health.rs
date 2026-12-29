//! What a monitor wants to know: `GET /healthz/details` for one look at
//! everything, and the same numbers as gauges in `/metrics`. Both ask for the
//! same key. `/healthz` stays what it is, open and cheap, for whoever only
//! wants to know whether to send requests here.

use super::HostConfig;
use crate::http::AppState;
use gesso_db::{now_ms, DbError};
use serde::Serialize;
use serde_json::{json, Value};
use std::path::Path;

/// `meta` key: when the last backup was made, in the editor or by the command.
pub(crate) const LAST_BACKUP: &str = "last_backup";
/// Less free space than this is a problem.
const LEAST_FREE: u64 = 256 << 20;
/// Mail that waits this long does not go out.
const MAIL_LATE_MS: i64 = 6 * 3_600_000;
const HOUR_MS: i64 = 3_600_000;
/// Two computers, or one before and after it asked for the time, are not further
/// apart than this.
const CLOCKS_DIFFER_MS: i64 = 5 * 60_000;
/// A mail that could not be sent is a problem of this server for so long. One
/// wrong address is none for the whole month its row is kept.
const MAIL_FAILED_MS: i64 = 24 * HOUR_MS;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Health {
    pub ok: bool,
    /// What is wrong, one word for each: the names of the parts below.
    pub problems: Vec<&'static str>,
    version: &'static str,
    started_at: i64,
    pub database: Database,
    /// `None` where the system does not say.
    pub disk: Option<Disk>,
    pub storage: Storage,
    pub publish: Publish,
    pub deploy: Vec<Deploy>,
    pub backup: Backup,
    pub mail: Mail,
    /// Only where an owner lets this server look for a newer Gesso.
    #[serde(skip_serializing_if = "Option::is_none")]
    update: Option<Update>,
    #[serde(skip_serializing_if = "Option::is_none")]
    switch: Option<Value>,
}

#[derive(Serialize)]
pub(crate) struct Database {
    ok: bool,
    pub bytes: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Disk {
    ok: bool,
    pub free_bytes: u64,
    pub total_bytes: u64,
}

/// Pictures and files.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Storage {
    ok: bool,
    pub used_bytes: u64,
    pub limit_bytes: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Publish {
    pub ok: bool,
    pub last_at: Option<i64>,
    error: Option<String>,
}

/// One of the hosts that get a copy of the site.
#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Deploy {
    pub kind: String,
    pub ok: bool,
    pub last_at: Option<i64>,
    error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Backup {
    ok: bool,
    pub last_at: Option<i64>,
    max_age_hours: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Mail {
    ok: bool,
    pub waiting: i64,
    /// Given up in the last [`MAIL_FAILED_MS`].
    pub failed: i64,
    oldest_waiting_at: Option<i64>,
}

/// A newer version is no problem of this server, unless it closes a hole.
#[derive(Serialize)]
struct Update {
    ok: bool,
    #[serde(flatten)]
    news: super::updates::News,
}

pub(crate) async fn look(state: &AppState) -> Result<Health, DbError> {
    let now = now_ms();
    let config = &state.config;
    // Reads and is answered, or this whole answer is an error.
    let (last_backup, waiting, failed, oldest): (Option<String>, i64, i64, Option<i64>) =
        sqlx::query_as(
            "SELECT (SELECT value FROM meta WHERE key = ?),
                 count(*) FILTER (WHERE status = 'pending' AND after_message IS NULL),
                 -- When it failed for good is when it would have gone next.
                 count(*) FILTER (WHERE status = 'failed' AND next_attempt_at > ?),
                 min(created_at) FILTER (WHERE status = 'pending' AND after_message IS NULL)
             FROM mail_outbox",
        )
        .bind(LAST_BACKUP)
        .bind(now - MAIL_FAILED_MS)
        .fetch_one(&state.pool)
        .await?;
    let deploy: Vec<Deploy> = sqlx::query_as(
        "SELECT kind, last_status IS NOT 'failed' AS ok, last_deployed_at AS last_at,
             last_error AS error
         FROM deploy_targets ORDER BY kind",
    )
    .fetch_all(&state.pool)
    .await?;
    let update = super::updates::news(&state.pool).await?;
    let open_since = crate::backup::nightly::open_since(state).await?;
    let file = config.database().file();
    let (folder, backups) = (config.data_dir.clone(), crate::backup::backups_dir(config));
    let on_disk = tokio::task::spawn_blocking(move || {
        let bytes = file.and_then(|file| {
            let sizes = crate::datadir::database_files(&file)
                .map(|f| std::fs::metadata(f).map_or(0, |meta| meta.len()));
            (sizes[2] > 0).then(|| sizes.iter().sum::<u64>())
        });
        let kept = crate::backup::list_stored(&backups).unwrap_or_default();
        let kept: Vec<i64> = kept.iter().map(|one| one.created_at).collect();
        (bytes, disk(&folder), kept)
    });
    let (bytes, space, kept) = on_disk.await.unwrap_or_default();

    let used = state.media.space.used().await;
    let limit = state.media.space.limit();
    let (last_at, error) = crate::publish::last_build(state);
    let noted = last_backup.and_then(|at| at.parse().ok());
    let backup_at = newest(noted.into_iter().chain(kept), now);
    let mut health = Health {
        ok: true,
        problems: Vec::new(),
        version: gesso_core::VERSION,
        started_at: state.started_at * 1000,
        database: Database { ok: true, bytes },
        disk: space.map(|(free, total)| Disk {
            // Changing the database or packing a backup needs its size again.
            ok: free >= LEAST_FREE.max(bytes.unwrap_or(0).saturating_mul(2)),
            free_bytes: free,
            total_bytes: total,
        }),
        storage: Storage {
            // Nearly full: somebody is refused soon.
            ok: limit.is_none_or(|limit| used < limit - limit / 20),
            used_bytes: used,
            limit_bytes: limit,
        },
        publish: Publish {
            ok: error.is_none(),
            last_at,
            error,
        },
        deploy,
        backup: judge_backup(
            &config.host,
            backup_at,
            open_since,
            state.started_at * 1000,
            now,
        ),
        mail: Mail {
            ok: failed == 0 && oldest.is_none_or(|at| now - at < MAIL_LATE_MS),
            waiting,
            failed,
            oldest_waiting_at: oldest,
        },
        update: update.map(|news| Update {
            ok: !news.security,
            news,
        }),
        switch: state.switch.now().told(),
    };
    let parts = [
        ("disk", health.disk.as_ref().is_none_or(|d| d.ok)),
        ("storage", health.storage.ok),
        ("publish", health.publish.ok),
        ("deploy", health.deploy.iter().all(|d| d.ok)),
        ("backup", health.backup.ok),
        ("mail", health.mail.ok),
        ("update", health.update.as_ref().is_none_or(|u| u.ok)),
    ];
    health.problems = parts.iter().filter(|p| !p.1).map(|p| p.0).collect();
    health.ok = health.problems.is_empty();
    Ok(health)
}

/// The latest of these times. One from the future only when there is no other.
/// When the last backup was made, by the note of it or a file that is there.
pub(crate) async fn last_backup(state: &AppState) -> Result<Option<i64>, DbError> {
    let noted: Option<String> = sqlx::query_scalar("SELECT value FROM meta WHERE key = ?")
        .bind(LAST_BACKUP)
        .fetch_optional(&state.pool)
        .await?;
    let backups = crate::backup::backups_dir(&state.config);
    let kept = tokio::task::spawn_blocking(move || crate::backup::list_stored(&backups));
    let kept = kept.await.ok().and_then(Result::ok).unwrap_or_default();
    let kept = kept.iter().map(|one| one.created_at);
    let noted = noted.and_then(|at| at.parse().ok());
    Ok(newest(noted.into_iter().chain(kept), now_ms()))
}

fn newest(all: impl IntoIterator<Item = i64>, now: i64) -> Option<i64> {
    let known = |at: i64| at <= now + CLOCKS_DIFFER_MS;
    all.into_iter().max_by_key(|at| (known(*at), *at))
}

/// A server without any backup has as long as one may be old, from its start.
/// One from the future proves nothing: the clock was wrong then or is now.
/// Where Gesso makes them by itself, `open` says since when something is in none:
/// a site that nobody changes needs no new one.
fn judge_backup(
    host: &HostConfig,
    last: Option<i64>,
    open: Option<Option<i64>>,
    started: i64,
    now: i64,
) -> Backup {
    let most = host.backup_max_age_hours;
    let since = match open {
        Some(open) if last.is_some_and(|at| at <= now) => open.unwrap_or(now),
        _ => last.unwrap_or(started),
    };
    Backup {
        ok: most.is_none_or(|hours| {
            (-CLOCKS_DIFFER_MS..=i64::from(hours) * HOUR_MS).contains(&(now - since))
        }),
        last_at: last,
        max_age_hours: most,
    }
}

/// Free and total bytes of the disk that holds `folder`, for this user.
#[cfg(unix)]
pub(crate) fn disk(folder: &Path) -> Option<(u64, u64)> {
    let stat = rustix::fs::statvfs(folder).ok()?;
    let unit = stat.f_frsize;
    Some((
        stat.f_bavail.saturating_mul(unit),
        stat.f_blocks.saturating_mul(unit),
    ))
}

#[cfg(not(unix))]
pub(crate) fn disk(_folder: &Path) -> Option<(u64, u64)> {
    None
}

/// The same for `/metrics`. Times are in seconds, as is usual there.
pub(crate) fn gauges(health: &Health) -> String {
    let mut out = String::new();
    let mut gauge = |name: &str, help: &str, values: &[(String, String)]| {
        if values.is_empty() {
            return;
        }
        out.push_str(&format!("# HELP {name} {help}\n# TYPE {name} gauge\n"));
        for (labels, value) in values {
            out.push_str(&format!("{name}{labels} {value}\n"));
        }
    };
    let one = |value: Option<String>| -> Vec<(String, String)> {
        value.map(|v| (String::new(), v)).into_iter().collect()
    };
    let seconds = |ms: Option<i64>| one(ms.map(|ms| (ms / 1000).to_string()));
    let parts = ["disk", "storage", "publish", "deploy", "backup", "mail"];
    // The look for updates is one only where somebody wants it.
    let parts = parts
        .into_iter()
        .chain(health.update.as_ref().map(|_| "update"));
    let well: Vec<_> = parts
        .map(|part| {
            let ok = u8::from(!health.problems.contains(&part));
            (format!("{{part=\"{part}\"}}"), ok.to_string())
        })
        .collect();
    gauge("gesso_ok", "1 while this part has no problem.", &well);
    gauge(
        "gesso_database_bytes",
        "Size of the database files.",
        &one(health.database.bytes.map(|b| b.to_string())),
    );
    let disk = health.disk.as_ref();
    gauge(
        "gesso_disk_free_bytes",
        "Free space of the disk with the data folder.",
        &one(disk.map(|d| d.free_bytes.to_string())),
    );
    gauge(
        "gesso_storage_bytes",
        "Size of the pictures and files.",
        &one(Some(health.storage.used_bytes.to_string())),
    );
    gauge(
        "gesso_storage_limit_bytes",
        "How large they may get.",
        &one(health.storage.limit_bytes.map(|b| b.to_string())),
    );
    gauge(
        "gesso_last_publish_timestamp_seconds",
        "When the published site was last brought up to date, since the start.",
        &seconds(health.publish.last_at),
    );
    gauge(
        "gesso_last_backup_timestamp_seconds",
        "When the last backup was made.",
        &seconds(health.backup.last_at),
    );
    let hosts: Vec<_> = health
        .deploy
        .iter()
        .filter_map(|d| {
            Some((
                format!("{{host=\"{}\"}}", d.kind),
                (d.last_at? / 1000).to_string(),
            ))
        })
        .collect();
    gauge(
        "gesso_last_deploy_timestamp_seconds",
        "When this host last got a copy of the site.",
        &hosts,
    );
    gauge(
        "gesso_mail_waiting",
        "Mails that are still to be sent.",
        &one(Some(health.mail.waiting.to_string())),
    );
    gauge(
        "gesso_mail_failed",
        "Mails of the last day that could not be sent.",
        &one(Some(health.mail.failed.to_string())),
    );
    out
}

/// For somebody who may not see more: that something is wrong.
pub(crate) fn unknown(error: &DbError) -> Value {
    tracing::error!(%error, "the check of this server failed");
    json!({ "ok": false, "problems": ["database"], "database": { "ok": false } })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_is_missed_only_when_somebody_said_how_old_it_may_be() {
        let now = 100 * HOUR_MS;
        let with = |hours, last| {
            let host = HostConfig {
                backup_max_age_hours: hours,
                ..HostConfig::default()
            };
            judge_backup(&host, last, None, 98 * HOUR_MS, now).ok
        };
        let by_itself = |open: Option<i64>| {
            let host = HostConfig {
                backup_max_age_hours: Some(24),
                ..HostConfig::default()
            };
            judge_backup(&host, Some(HOUR_MS), Some(open), 0, now).ok
        };
        assert!(by_itself(None), "nothing has changed since");
        assert!(by_itself(Some(90 * HOUR_MS)) && !by_itself(Some(70 * HOUR_MS)));
        assert!(with(None, None) && with(None, Some(1)));
        assert!(with(Some(24), Some(90 * HOUR_MS)) && !with(Some(24), Some(70 * HOUR_MS)));
        assert!(with(Some(24), None), "it started two hours ago");
        assert!(!with(Some(1), None));
        assert!(!with(Some(24), Some(500 * HOUR_MS)), "the clock was ahead");
        assert!(with(Some(24), Some(now + 60_000)), "clocks differ a little");
        assert_eq!(newest([5, 500 * HOUR_MS, 7], now), Some(7));
        assert_eq!(newest([500 * HOUR_MS], now), Some(500 * HOUR_MS));
    }
}
