//! `gesso restore`: put a backup in place without losing what was there.
//!
//! Only the database (with its `-wal` and `-shm`), `media/` and, when the
//! archive has one, the encryption key are replaced.
//! Everything else in the data directory, `backups/` first of all, is left
//! alone, and the replaced files are kept in a dated `pre-restore-…` folder.
//!
//! Order of work, so that a crash at any point loses nothing:
//!
//! 1. Take the data lock; refuse while a server or another program is using
//!    the data.
//! 2. Unpack and check the whole archive in a private folder next to the live
//!    files, open the database inside it, and end every sign-in it holds.
//!    Nothing live is touched yet.
//! 3. Flush all of it to the drive, see [`flush_all`]. Then write a journal that
//!    names every move, and flush that.
//! 4. Move the old files aside and the new ones in. Each move is one rename.
//! 5. Remove the journal.
//!
//! If the process dies in step 4, the journal is still there and the next
//! start (or restore) carries out the remaining moves. If a move fails while
//! the process is alive, the finished moves are undone.

use super::{unpack_problem, BackupError, Room, DB_NAME, MANIFEST_NAME, MEDIA_PREFIX};
use crate::config::{Config, Secret};
use crate::datadir::{self, LockError};
use crate::publish::out_dir;
use crate::secretbox::KEY_FILE;
use crate::startup::plain;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, BufRead, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

pub(crate) const JOURNAL: &str = ".gesso-restore.json";
const INCOMING: &str = "incoming";
/// In what is said when the disk does not take what was unpacked.
pub(crate) const NOT_WRITTEN: &str = "could not be written to the disk";
pub(crate) const PREVIOUS_PREFIX: &str = "pre-restore-";
const SQLITE_MAGIC: &[u8] = b"SQLite format 3\0";

/// Flags for `gesso restore`.
#[derive(Debug, Clone, clap::Args)]
pub struct RestoreArgs {
    /// Archive made by `gesso backup` or the Backups screen, or a
    /// `pre-upgrade-….db` copy (which replaces the database only).
    pub archive: PathBuf,

    /// Do not ask before replacing existing data. For scripts.
    #[arg(long, short = 'y')]
    pub yes: bool,
}

fn message(text: impl Into<String>) -> BackupError {
    BackupError::Message(text.into())
}

/// Everything a restore moves. Paths are relative to the data directory
/// unless the database lives elsewhere, so a volume can be mounted at another
/// place before the restore is finished.
#[derive(Debug, Serialize, Deserialize)]
struct Journal {
    version: u32,
    /// Folder with the unpacked archive. Deleted at the end.
    incoming: PathBuf,
    /// Folder that keeps the previous data.
    previous: PathBuf,
    items: Vec<Item>,
}

/// One live file or folder and its replacement. While `incoming` exists, the
/// thing at `live` is the old one; the rename that puts the new one in place
/// makes `incoming` disappear. That is all the state there is.
#[derive(Debug, Serialize, Deserialize)]
struct Item {
    incoming: PathBuf,
    live: PathBuf,
    previous: PathBuf,
    /// Files that belong to `live` and are only moved aside.
    #[serde(default)]
    along: Vec<(PathBuf, PathBuf)>,
}

/// What a finished restore did.
#[derive(Debug)]
pub struct Restored {
    /// When the backup was made. `None` for a plain database copy.
    pub created_at: Option<i64>,
    pub database_bytes: u64,
    /// `None` when media was left as it was.
    pub media: Option<Media>,
    /// Pictures and files that belong to it and are missing or damaged, by
    /// their path in the library.
    pub lost: Vec<String>,
    /// Folders that hold the replaced data. Empty when there was none.
    pub previous: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Media {
    pub files: usize,
    pub bytes: u64,
}

/// Asked once, after the archive is known to be good and before anything
/// live is touched. `true` goes ahead.
type Confirm<'a> = &'a mut dyn FnMut(&Restored) -> Result<bool, BackupError>;

/// Puts these files and folders on the drive, all of them on the disk of the
/// folder. It is [`flush_all`], or what a test has in its place.
type Flush<'a> = &'a dyn Fn(&Folder, &[PathBuf]) -> io::Result<()>;

/// A folder that files are about to be written to. Linux tells whoever has it
/// open which writes failed since then, also when another program was told already.
pub(crate) struct Folder {
    path: PathBuf,
    #[cfg(target_os = "linux")]
    handle: File,
}

impl Folder {
    fn open(path: &Path) -> io::Result<Self> {
        Ok(Self {
            path: path.to_path_buf(),
            #[cfg(target_os = "linux")]
            handle: File::open(path)?,
        })
    }
}

/// `gesso restore`: check, confirm, install, and say what happened.
pub async fn run_cli(config: &Config, args: RestoreArgs) -> Result<(), Box<dyn std::error::Error>> {
    let shown = config.data_dir.display();
    let mut confirm = |plan: &Restored| {
        if args.yes {
            return Ok(true);
        }
        if !io::stdin().is_terminal() {
            return Err(message(format!(
                "{shown} already has a site, and restore would replace it. Nothing was changed. Add --yes to go ahead without a question"
            )));
        }
        eprintln!("This replaces the site in {shown} with {}.", describe(plan));
        for dir in &plan.previous {
            eprintln!("The current data moves to {}.", dir.display());
        }
        eprint!("Continue? [y/N] ");
        io::stderr().flush()?;
        let mut answer = String::new();
        io::stdin().lock().read_line(&mut answer)?;
        Ok(matches!(
            answer.trim().to_ascii_lowercase().as_str(),
            "y" | "yes"
        ))
    };
    let Some(done) = restore(config, &args.archive, &mut confirm).await? else {
        return Err("restore cancelled; nothing was changed".into());
    };
    println!("Restored {} into {shown}", describe(&done));
    if done.media.is_none() {
        println!("  media     left as it was (this copy holds the database only)");
    }
    if done.previous.is_empty() {
        println!("  previous  none; there was no site here before");
    }
    for dir in &done.previous {
        println!("  previous  kept in {}", dir.display());
        println!("            delete that folder once you are happy with the result");
    }
    println!("  not touched: backups and any other files");
    println!("  sign-ins  everyone signs in again; open invites, reset links, preview links and");
    println!("            connected AI apps and keys no longer work");
    println!(
        "  people    members, roles, passwords, passkeys and two-step sign-in are as they were at"
    );
    println!(
        "            the time of the backup. Look at Settings, People for those removed since then."
    );
    println!(
        "  services  webhooks, hosts and saved keys are back too. Look through Settings for those"
    );
    println!("            that were removed since then.");
    println!(
        "  schedule  what was due between the backup and now does not go live by itself. Check"
    );
    println!("            the Calendar for later dates that were called off since then.");
    println!(
        "  waiting   mails and webhook deliveries that waited in the backup are not sent. Send a"
    );
    println!("            delivery again in Settings, Connections if its receiver never got it.");
    let key = config.data_dir.join(KEY_FILE);
    if config.secret.as_ref().and_then(Secret::expose).is_none() && !key.is_file() {
        println!("  no key    this backup has no encryption key that can be read. Before you start Gesso, put your copy at");
        println!(
            "            {} or set GESSO_SECRET. Without it, enter saved",
            key.display()
        );
        println!("            passwords and API keys again.");
    }
    println!("Start Gesso again. It rebuilds the public site from the restored data.");
    Ok(())
}

fn describe(r: &Restored) -> String {
    let mut text = match r.created_at {
        Some(at) => format!("the backup from {}", datadir::readable_time(at)),
        None => "the database copy".to_owned(),
    };
    text.push_str(&format!(" ({} database", size(r.database_bytes)));
    if let Some(m) = r.media {
        let s = if m.files == 1 { "" } else { "s" };
        text.push_str(&format!(", {} media file{s}, {}", m.files, size(m.bytes)));
    }
    text.push(')');
    if !r.lost.is_empty() {
        let first = r.lost.iter().take(10).map(String::as_str);
        let first = first.collect::<Vec<_>>().join(", ");
        let more = if r.lost.len() > 10 { " and more" } else { "" };
        text.push_str(&format!(
            ". {} of its pictures and files are missing or damaged: {first}{more}",
            r.lost.len()
        ));
    }
    text
}

pub(crate) fn size(bytes: u64) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => {
            let tenths = bytes * 10 / 1_048_576;
            format!("{}.{} MB", tenths / 10, tenths % 10)
        }
    }
}

/// Verify `archive` and install it. `Ok(None)` when `confirm` said no. On any
/// error the live data is as it was.
pub async fn restore(
    config: &Config,
    archive: &Path,
    confirm: Confirm<'_>,
) -> Result<Option<Restored>, BackupError> {
    if config.data_dir.as_os_str().is_empty() {
        return Err(message("--data-dir must not be empty"));
    }
    let dest = super::resolve_dest(&config.data_dir)?;
    if dest.parent().is_none() {
        return Err(message("refusing to restore into a filesystem root"));
    }
    super::check_dest(&dest)?;
    let database = config
        .database()
        .file()
        .ok_or_else(|| message("restore needs a SQLite file (not an in-memory database)"))?;
    let kind = Kind::of(archive)?;

    let created = !dest.exists();
    if created {
        fs::create_dir_all(&dest)?;
        datadir::restrict_dir(&dest)?;
    }
    // If this ends here, the next start looks at the whole site, as it does
    // after every restore.
    crate::publish::forget(config)?;
    let result = locked(&dest, &config.data_dir, &database, archive, kind, confirm).await;
    if created && !matches!(result, Ok(Some(_))) {
        // Nothing of value can be in a directory made a moment ago.
        let _ = fs::remove_dir_all(&dest);
    }
    result
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Archive,
    Database,
}

impl Kind {
    fn of(path: &Path) -> Result<Self, BackupError> {
        let shown = path.display();
        let read = File::open(path).and_then(|mut f| {
            let mut head = [0u8; 16];
            let n = f.read(&mut head)?;
            Ok(head[..n].to_vec())
        });
        match read {
            Ok(head) if head == SQLITE_MAGIC => Ok(Self::Database),
            Ok(head) if head.starts_with(&[0x1f, 0x8b]) => Ok(Self::Archive),
            Ok(_) => Err(message(format!(
                "{shown} is not a Gesso backup (expected a .tar.gz archive or a .db copy)"
            ))),
            Err(e) => Err(message(format!("cannot read {shown}: {}", plain(&e)))),
        }
    }
}

async fn locked(
    dest: &Path,
    shown: &Path,
    database: &Path,
    archive: &Path,
    kind: Kind,
    confirm: Confirm<'_>,
) -> Result<Option<Restored>, BackupError> {
    let _lock = datadir::lock(dest).map_err(|e| match e {
        LockError::Held => message(format!(
            "Gesso is running on {}. Stop it, then restore again. Nothing was changed",
            shown.display()
        )),
        LockError::Io(e) => message(format!("cannot use {}: {}", shown.display(), plain(&e))),
    })?;
    finish_interrupted(dest)?;
    let staged = stage(dest, archive, kind, None).await?;
    let done = put(dest, shown, database, staged, confirm, &flush_all).await?;
    Ok(done.map(|(done, _)| done))
}

/// An unpacked archive that was found to be good, in a folder of its own. Gone
/// when dropped, unless [`put`] moved it into place.
pub(crate) struct Staged {
    pub dir: PathBuf,
    /// When the backup was made. `None` for a plain database copy.
    pub created_at: Option<i64>,
    /// `None` when the archive has the database alone.
    pub media: Option<Media>,
    /// Pictures and files that belong to it and are missing or damaged, by
    /// their path in the library.
    pub lost: Vec<String>,
    /// Its pictures and files are on the drive already. Nothing changes them
    /// once they are unpacked.
    media_flushed: bool,
    folder: Folder,
    cleanup: Cleanup,
}

impl Staged {
    pub fn database(&self) -> PathBuf {
        self.dir.join(DB_NAME)
    }

    pub fn key(&self) -> PathBuf {
        self.dir.join(KEY_FILE)
    }
}

/// Unpack `archive` below `dest`, check it, and end every sign-in it holds.
/// Nothing live is touched. `limit` is for its media, in bytes.
async fn stage(
    dest: &Path,
    archive: &Path,
    kind: Kind,
    limit: Option<u64>,
) -> Result<Staged, BackupError> {
    let incoming = super::child_temp(dest, INCOMING)?;
    fs::create_dir(&incoming)?;
    datadir::restrict_dir(&incoming)?;
    let cleanup = Cleanup(vec![incoming.clone()]);
    let folder = Folder::open(&incoming)?;

    let mut lost = Vec::new();
    let mut with_media = kind == Kind::Archive;
    let created_at = match kind {
        Kind::Archive => {
            lost = super::unpack(archive, &incoming, Room::on(&incoming, limit))?;
            let report = super::report_staging(&incoming, Vec::new())?;
            fs::remove_file(incoming.join(MANIFEST_NAME))?;
            with_media = !report.database_only;
            // A site without media has a backup without media. One that left
            // them out leaves those here alone.
            if with_media {
                fs::create_dir_all(incoming.join(MEDIA_PREFIX))?;
            }
            drop_damaged_key(&incoming.join(KEY_FILE))?;
            Some(report.created_at)
        }
        Kind::Database => {
            copy_synced(archive, &incoming.join(DB_NAME)).map_err(|e| unpack_problem(e.into()))?;
            None
        }
    };
    check_database(&incoming.join(DB_NAME)).await?;
    gesso_db::open::end_access(&incoming.join(DB_NAME))
        .await
        .map_err(|e| {
            message(format!(
                "cannot prepare the database in this backup: {e}. Nothing was changed"
            ))
        })?;
    let media = match with_media {
        true => Some(measure(&incoming.join(MEDIA_PREFIX))?),
        false => None,
    };
    Ok(Staged {
        dir: incoming,
        created_at,
        media,
        lost,
        media_flushed: false,
        folder,
        cleanup,
    })
}

/// No server starts with a key it cannot read. The one in place stays.
fn drop_damaged_key(key: &Path) -> io::Result<()> {
    match crate::secretbox::read_key(key) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            tracing::warn!("the encryption key in this backup is damaged and is left out");
            fs::remove_file(key)
        }
        _ => Ok(()),
    }
}

/// [`stage`] for a server that arrives at a new place, which only takes whole
/// archives.
pub(crate) async fn arrive(config: &Config, archive: &Path) -> Result<Staged, BackupError> {
    arrive_with(config, archive, &flush_all).await
}

async fn arrive_with(
    config: &Config,
    archive: &Path,
    flush: Flush<'_>,
) -> Result<Staged, BackupError> {
    if Kind::of(archive)? != Kind::Archive {
        return Err(message(
            "this is a copy of a database, not a backup. Choose the .tar.gz file",
        ));
    }
    let dest = super::resolve_dest(&config.data_dir)?;
    let limit = config.host.storage_limit();
    let mut staged = stage(&dest, archive, Kind::Archive, limit).await?;
    // Now, while the site still answers: [`install`] runs after it has stopped.
    sync_tree(&dest, &staged.folder, true, flush)?;
    staged.media_flushed = true;
    Ok(staged)
}

/// What was put in place, and how to take it back.
pub(crate) struct Installed {
    dest: PathBuf,
    journal: Journal,
}

impl Installed {
    /// The server cannot start with it: put back what was here before. Call
    /// with the data lock held and the database closed. When this is cut
    /// short, the next start finishes it like a restore.
    pub(crate) fn take_back(self) -> Result<(), BackupError> {
        let mut cleanup = Cleanup(Vec::new());
        let back = self.way_back(&mut cleanup)?;
        let dest = self.dest;
        write_journal(&dest, &back)?;
        let mut moved = Vec::new();
        if let Err(e) = carry_out(&dest, &back, &mut moved, &mut || Ok(())) {
            return Err(undo(&dest, &back, &moved, &e, &mut cleanup));
        }
        clear_journal(&dest)?;
        for item in &self.journal.items {
            remove_if_empty(item.previous.parent().map(|folder| dest.join(folder)));
        }
        Ok(())
    }

    /// The moves the other way round. What came goes to `cleanup`.
    fn way_back(&self, cleanup: &mut Cleanup) -> Result<Journal, BackupError> {
        let Self { dest, journal } = self;
        let failed = super::child_temp(dest, INCOMING)?;
        cleanup.0.push(failed.clone());
        // A database elsewhere stays on its own disk.
        let elsewhere = match journal.items.first().map(|db| dest.join(&db.live)) {
            Some(live) if live.parent() != Some(dest) => {
                let folder = live.parent().unwrap_or(dest);
                let aside = super::child_temp(folder, INCOMING)?;
                cleanup.0.push(aside.clone());
                aside
            }
            _ => failed.clone(),
        };
        let relative = |path: &Path| path.strip_prefix(dest).unwrap_or(path).to_path_buf();
        let aside = |live: &Path| {
            let folder = if live.is_absolute() {
                &elsewhere
            } else {
                &failed
            };
            let to = folder.join(live.file_name().unwrap_or_default());
            (live.to_path_buf(), relative(&to))
        };
        let (mut items, mut new) = (Vec::new(), Vec::new());
        for item in &journal.items {
            let along = item.along.iter().map(|(live, _)| aside(live));
            if !dest.join(&item.previous).exists() {
                new.extend(along.chain([aside(&item.live)]));
                continue;
            }
            items.push(Item {
                incoming: item.previous.clone(),
                live: item.live.clone(),
                previous: aside(&item.live).1,
                along: along.collect(),
            });
            for (live, previous) in &item.along {
                if dest.join(previous).exists() {
                    items.push(Item {
                        incoming: previous.clone(),
                        live: live.clone(),
                        previous: aside(live).1,
                        along: Vec::new(),
                    });
                }
            }
        }
        let first = items
            .first_mut()
            .ok_or_else(|| message("there was no site here before"))?;
        first.along.extend(new);
        Ok(Journal {
            version: 1,
            incoming: relative(&failed),
            previous: journal.previous.clone(),
            items,
        })
    }
}

/// A folder with something in it stays.
fn remove_if_empty(folder: Option<PathBuf>) {
    if let Some(folder) = folder {
        let _ = fs::remove_dir(folder);
    }
}

/// Put what [`arrive`] unpacked in place. Call with the data lock held and the
/// database closed.
pub(crate) async fn install(config: &Config, staged: Staged) -> Result<Installed, BackupError> {
    let dest = super::resolve_dest(&config.data_dir)?;
    let database = config
        .database()
        .file()
        .ok_or_else(|| message("restore needs a SQLite file (not an in-memory database)"))?;
    let mut always = |_: &Restored| Ok(true);
    let shown = &config.data_dir;
    let done = put(&dest, shown, &database, staged, &mut always, &flush_all).await?;
    let (_, journal) = done.ok_or_else(|| message("nothing was restored"))?;
    Ok(Installed { dest, journal })
}

async fn put(
    dest: &Path,
    shown: &Path,
    database: &Path,
    staged: Staged,
    confirm: Confirm<'_>,
    flush: Flush<'_>,
) -> Result<Option<(Restored, Journal)>, BackupError> {
    let Staged {
        dir: incoming,
        created_at,
        media,
        lost,
        media_flushed,
        folder,
        mut cleanup,
    } = staged;
    if database.is_file() && gesso_db::open::in_use(database).await {
        return Err(message(format!(
            "another program has {} open. Stop Gesso and close any database tool, then restore again. Nothing was changed",
            database.display()
        )));
    }

    let journal = plan(dest, database, &incoming, &mut cleanup)?;
    let had_data = journal.items.iter().any(|item| {
        let live = dest.join(&item.live);
        live.is_file() || fs::read_dir(&live).is_ok_and(|mut d| d.next().is_some())
    });
    let mut done = Restored {
        created_at,
        database_bytes: journal
            .items
            .first()
            .map(|db| fs::metadata(dest.join(&db.incoming)).map(|m| m.len()))
            .transpose()?
            .unwrap_or(0),
        media,
        lost,
        previous: Vec::new(),
    };
    if had_data {
        done.previous = previous_dirs(shown, &journal);
        if !confirm(&done)? {
            return Ok(None);
        }
    }

    // From the journal on, the next start relies on every one of these files.
    sync_elsewhere(dest, &journal, flush)?;
    sync_tree(dest, &folder, !media_flushed, flush)?;
    write_journal(dest, &journal)?;
    let mut moved = Vec::new();
    if let Err(e) = carry_out(dest, &journal, &mut moved, &mut || Ok(())) {
        return Err(undo(dest, &journal, &moved, &e, &mut cleanup));
    }
    clear_journal(dest)?;
    done.previous.retain(|dir| dir.is_dir());
    Ok(Some((done, journal)))
}

/// Deletes unpacked files when a restore stops before it is committed.
struct Cleanup(Vec<PathBuf>);

impl Drop for Cleanup {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = fs::remove_dir_all(path);
            let _ = fs::remove_file(path);
        }
    }
}

/// The database inside the backup must open, be intact, and not come from a
/// newer Gesso, or the server could not start with it.
async fn check_database(file: &Path) -> Result<(), BackupError> {
    let schema = gesso_db::open::inspect(file)
        .await
        .map_err(|_| message("the database in this backup is damaged. Nothing was changed"))?;
    if schema.applied == 0 {
        return Err(message(
            "the database in this backup was not made by Gesso. Nothing was changed",
        ));
    }
    if let Some(found) = schema.unknown {
        return Err(message(format!(
            "this backup was made by a newer Gesso (database version {found}; Gesso {} knows up to {}). Install that version, then restore. Nothing was changed",
            gesso_core::VERSION,
            gesso_db::open::latest_schema()
        )));
    }
    Ok(())
}

/// Decide every move. A database outside the data directory is staged and
/// kept next to itself, so that each move stays within one filesystem.
fn plan(
    dest: &Path,
    database: &Path,
    incoming: &Path,
    cleanup: &mut Cleanup,
) -> Result<Journal, BackupError> {
    let stamp = datadir::stamp(gesso_db::now_ms());
    let previous = free_name(&dest.join(format!("{PREVIOUS_PREFIX}{stamp}")));
    let relative = |path: &Path| path.strip_prefix(dest).unwrap_or(path).to_path_buf();

    let folder = database
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(folder)?;
    let folder = folder.canonicalize()?;
    let name = database
        .file_name()
        .ok_or_else(|| message("the database path has no file name"))?;
    let live = folder.join(name);
    let (staged, kept_in) = if folder == dest {
        (incoming.join(DB_NAME), previous.clone())
    } else {
        let staged = super::child_temp(&folder, INCOMING)?;
        cleanup.0.push(staged.clone());
        copy_synced(&incoming.join(DB_NAME), &staged).map_err(|e| unpack_problem(e.into()))?;
        fs::remove_file(incoming.join(DB_NAME))?;
        (
            staged,
            free_name(&folder.join(format!("{PREVIOUS_PREFIX}{stamp}"))),
        )
    };
    datadir::restrict_file(&staged)?;
    let keep = |path: &Path| kept_in.join(path.file_name().unwrap_or(name));
    let [wal, shm, _] = datadir::database_files(&live);
    let mut items = vec![Item {
        incoming: relative(&staged),
        previous: relative(&keep(&live)),
        along: [wal, shm]
            .iter()
            .map(|p| (relative(p), relative(&keep(p))))
            .collect(),
        live: relative(&live),
    }];
    // Most archives have no key. The one in place then stays: it is what opens
    // the passwords and API keys in the restored database.
    let key = incoming.join(KEY_FILE);
    if key.is_file() {
        datadir::restrict_file(&key)?;
        items.push(Item {
            incoming: relative(&key),
            live: PathBuf::from(KEY_FILE),
            previous: relative(&previous.join(KEY_FILE)),
            along: Vec::new(),
        });
    }
    if incoming.join(MEDIA_PREFIX).is_dir() {
        items.push(Item {
            incoming: relative(&incoming.join(MEDIA_PREFIX)),
            live: PathBuf::from(MEDIA_PREFIX),
            previous: relative(&previous.join(MEDIA_PREFIX)),
            along: Vec::new(),
        });
    }
    Ok(Journal {
        version: 1,
        incoming: relative(incoming),
        previous: relative(&previous),
        items,
    })
}

/// The folders that will hold replaced data, as the user would write them.
fn previous_dirs(shown: &Path, journal: &Journal) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = journal
        .items
        .iter()
        .filter_map(|item| Some(shown.join(item.previous.parent()?)))
        .collect();
    dirs.dedup();
    dirs
}

/// `path`, or `path-2`, `path-3`… when it is taken. Never overwrites.
fn free_name(path: &Path) -> PathBuf {
    let mut candidate = path.to_path_buf();
    let mut n = 2;
    while fs::symlink_metadata(&candidate).is_ok() {
        let mut name = path.as_os_str().to_owned();
        name.push(format!("-{n}"));
        candidate = PathBuf::from(name);
        n += 1;
    }
    candidate
}

/// Carry out the moves that are still open. Safe to repeat. `before` runs
/// ahead of every rename; tests use it to stop halfway.
fn carry_out(
    dest: &Path,
    journal: &Journal,
    moved: &mut Vec<(PathBuf, PathBuf)>,
    before: &mut dyn FnMut() -> io::Result<()>,
) -> io::Result<()> {
    for item in &journal.items {
        let incoming = dest.join(&item.incoming);
        if fs::symlink_metadata(&incoming).is_err() {
            continue;
        }
        let live = dest.join(&item.live);
        let old = item
            .along
            .iter()
            .map(|(from, to)| (from.as_path(), to.as_path()))
            .chain([(item.live.as_path(), item.previous.as_path())]);
        for (from, to) in old {
            let from = dest.join(from);
            if fs::symlink_metadata(&from).is_err() {
                continue;
            }
            let to = free_name(&dest.join(to));
            if let Some(folder) = to.parent() {
                fs::create_dir_all(folder)?;
                datadir::restrict_dir(folder)?;
            }
            before()?;
            step(&from, &to, moved)?;
        }
        before()?;
        step(&incoming, &live, moved)?;
    }
    Ok(())
}

/// One rename, flushed on both sides before the next one starts.
fn step(from: &Path, to: &Path, moved: &mut Vec<(PathBuf, PathBuf)>) -> io::Result<()> {
    fs::rename(from, to)
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {}", from.display(), plain(&e))))?;
    moved.push((from.to_path_buf(), to.to_path_buf()));
    for folder in [to.parent(), from.parent()].into_iter().flatten() {
        datadir::sync_dir(folder)?;
    }
    Ok(())
}

/// A move failed while we are alive to notice: put everything back.
fn undo(
    dest: &Path,
    journal: &Journal,
    moved: &[(PathBuf, PathBuf)],
    cause: &io::Error,
    cleanup: &mut Cleanup,
) -> BackupError {
    for (from, to) in moved.iter().rev() {
        if fs::rename(to, from).is_err() {
            // Keep the journal and the unpacked files: together they still
            // describe a complete site.
            cleanup.0.clear();
            return message(format!(
                "restore stopped halfway ({cause}) and could not be undone. No data was lost: fix the cause and start Gesso, which finishes the restore"
            ));
        }
    }
    for folder in journal.items.iter().filter_map(|i| i.previous.parent()) {
        // Only removes an empty folder.
        let _ = fs::remove_dir(dest.join(folder));
    }
    let _ = clear_journal(dest);
    let hint = match cause.kind() {
        io::ErrorKind::ResourceBusy | io::ErrorKind::CrossesDevices => {
            " It may be a separate mount; restore needs the database and media on the same volume as the data folder."
        }
        _ => "",
    };
    message(format!(
        "could not replace {cause}.{hint} Everything was put back as it was"
    ))
}

fn write_journal(dest: &Path, journal: &Journal) -> Result<(), BackupError> {
    let body = serde_json::to_vec_pretty(journal)
        .map_err(|_| message("the database path is not valid UTF-8"))?;
    let partial = super::RemoveOnDrop(super::child_temp(dest, "journal")?);
    let mut file = datadir::create_private_file(&partial.0)?;
    file.write_all(&body)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&partial.0, dest.join(JOURNAL))?;
    datadir::sync_dir(dest)?;
    Ok(())
}

fn read_journal(dest: &Path) -> Result<Option<Journal>, BackupError> {
    let path = dest.join(JOURNAL);
    let raw = match fs::read(&path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(message(format!(
                "cannot read {}: {}",
                path.display(),
                plain(&e)
            )))
        }
    };
    serde_json::from_slice::<Journal>(&raw)
        .ok()
        .filter(|j| j.version == 1)
        .map(Some)
        .ok_or_else(|| {
            message(format!(
                "a restore was interrupted, and its record {} was written by another version of Gesso. Run that version once to finish it",
                path.display()
            ))
        })
}

fn clear_journal(dest: &Path) -> io::Result<()> {
    fs::remove_file(dest.join(JOURNAL))?;
    datadir::sync_dir(dest)
}

/// Finish a restore that was cut short. Call with the data lock held.
/// Returns the folder with the previous data, if there was something to do.
pub(crate) fn finish_interrupted(dest: &Path) -> Result<Option<PathBuf>, BackupError> {
    let Some(journal) = read_journal(dest)? else {
        // Unpacked files without a journal belong to a restore that died
        // before it touched anything.
        for entry in fs::read_dir(dest)?.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(&format!(".gesso-{INCOMING}-")) {
                let _ = fs::remove_dir_all(entry.path());
            } else if name.starts_with(".gesso-arriving-") {
                let _ = fs::remove_file(entry.path());
            }
        }
        return Ok(None);
    };
    carry_out(dest, &journal, &mut Vec::new(), &mut || Ok(())).map_err(|e| {
        message(format!(
            "a restore was interrupted and could not be finished: {e}. No data was lost; fix the cause and start Gesso again"
        ))
    })?;
    let _ = fs::remove_dir_all(dest.join(&journal.incoming));
    // After a way back there is nothing in it any more.
    remove_if_empty(Some(dest.join(&journal.previous)));
    clear_journal(dest)?;
    Ok(Some(dest.join(&journal.previous)))
}

/// For commands that read the database without holding the lock.
pub(crate) fn refuse_if_interrupted(dest: &Path) -> Result<(), BackupError> {
    if dest.join(JOURNAL).exists() {
        return Err(message(format!(
            "a restore into {} was interrupted. Start Gesso once to finish it",
            dest.display()
        )));
    }
    Ok(())
}

fn copy_synced(from: &Path, to: &Path) -> io::Result<()> {
    let mut source = File::open(from)?;
    let mut target = datadir::create_private_file(to)?;
    io::copy(&mut source, &mut target)?;
    target.sync_all()
}

fn measure(dir: &Path) -> Result<Media, BackupError> {
    let mut media = Media { files: 0, bytes: 0 };
    super::walk_regular(dir, Path::new(""), &mut |_, path| {
        media.files += 1;
        media.bytes += fs::metadata(path)?.len();
        Ok(())
    })?;
    Ok(media)
}

/// Flush everything in `incoming`, and the name it has in `dest`. Without `media`,
/// its pictures and files are left out.
fn sync_tree(
    dest: &Path,
    incoming: &Folder,
    media: bool,
    flush: Flush<'_>,
) -> Result<(), BackupError> {
    let mut all = Vec::new();
    let skip = (!media).then(|| incoming.path.join(MEDIA_PREFIX));
    list_tree(&incoming.path, skip.as_deref(), &mut all)?;
    // Windows cannot open folders for this and does not need it.
    if cfg!(unix) {
        all.push(dest.to_path_buf());
    }
    flush(incoming, &all).map_err(not_flushed)
}

/// The same for a database that is not in `dest`, on its own disk: the copy of
/// it that waits beside the one in use, and its name there.
fn sync_elsewhere(dest: &Path, journal: &Journal, flush: Flush<'_>) -> Result<(), BackupError> {
    let copies = journal.items.iter().map(|item| &item.incoming);
    for copy in copies.filter(|copy| !dest.join(copy).starts_with(dest)) {
        let folder = Folder::open(copy.parent().unwrap_or(dest))?;
        let mut all = vec![copy.clone()];
        if cfg!(unix) {
            all.push(folder.path.clone());
        }
        flush(&folder, &all).map_err(not_flushed)?;
    }
    Ok(())
}

fn not_flushed(e: io::Error) -> BackupError {
    match e.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => unpack_problem(e.into()),
        _ => message(format!(
            "the unpacked backup {NOT_WRITTEN}: {}. Nothing was changed",
            plain(&e)
        )),
    }
}

fn list_tree(dir: &Path, skip: Option<&Path>, all: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_dir() {
            all.push(path);
        } else if skip != Some(path.as_path()) {
            list_tree(&path, skip, all)?;
        }
    }
    if cfg!(unix) {
        all.push(dir.to_path_buf());
    }
    Ok(())
}

/// Together where the system can do that: waiting for the drive after each file
/// is what used to make a large library take minutes.
fn flush_all(folder: &Folder, all: &[PathBuf]) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    if all.len() > out_dir::FSYNC_EACH && can_flush_at_once(folder)? {
        match rustix::fs::syncfs(&folder.handle) {
            Err(rustix::io::Errno::NOSYS) => {}
            done => return Ok(done?),
        }
    }
    out_dir::sync_each(&folder.path, all)
}

/// Whether one flush of the whole file system of `folder` is as good as one of
/// each file.
#[cfg(target_os = "linux")]
fn can_flush_at_once(folder: &Folder) -> io::Result<bool> {
    let kind = rustix::fs::fstatfs(&folder.handle)?.f_type;
    let version = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
    // The number has 32 bits, and a sign on some systems.
    Ok(says_what_failed(kind as u32, &version))
}

/// Only file systems that are known to reach the drive with it, and to say when a
/// file could not be written. One of a program (FUSE) can answer that all is well
/// without a flush, and one in layers (overlayfs) keeps a failed write below it to
/// itself. Before Linux 5.8 none of them says it.
#[cfg(any(target_os = "linux", test))]
fn says_what_failed(kind: u32, version: &str) -> bool {
    const EXT4: u32 = 0xEF53;
    const XFS: u32 = 0x5846_5342;
    const BTRFS: u32 = 0x9123_683E;
    let mut parts = version.split(|c: char| !c.is_ascii_digit());
    let mut next = || parts.next().and_then(|n| n.parse().ok()).unwrap_or(0);
    let version: (u32, u32) = (next(), next());
    [EXT4, XFS, BTRFS].contains(&kind) && version >= (5, 8)
}

#[cfg(test)]
mod tests;
