//! Delete everything Gesso keeps, so that the next start is the first one.
//!
//! A note is written before the first file goes and deleted after the last. A
//! start that finds it goes on, so nothing is left half deleted.

use super::{backups_dir, resolve_dest, restore, BackupError};
use crate::config::Config;
use crate::datadir;
use crate::publish::managed;
use crate::secretbox::KEY_FILE;
use std::fs;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

const NOTE: &str = ".gesso-erase";
/// In the note when the switches of `gesso switch` go too.
const OPEN: &[u8] = b"switch";

/// Flags for `gesso erase`.
#[derive(Debug, Clone, clap::Args)]
pub struct EraseArgs {
    /// Do not ask. For scripts.
    #[arg(long, short = 'y')]
    pub yes: bool,
}

/// `gesso erase`: for a server that is stopped.
pub fn run_cli(config: &Config, args: &EraseArgs) -> Result<(), Box<dyn std::error::Error>> {
    let shown = config.data_dir.display();
    if !config.data_dir.is_dir() {
        return Err(format!("there is no folder {shown}").into());
    }
    let _lock = datadir::lock(&config.data_dir).map_err(|e| match e {
        datadir::LockError::Held => {
            format!("Gesso is running on {shown}. Stop it first. Nothing was deleted")
        }
        datadir::LockError::Io(e) => format!("cannot use {shown}: {e}"),
    })?;
    if !args.yes {
        if !io::stdin().is_terminal() {
            return Err("nothing was deleted. Add --yes to go ahead without a question".into());
        }
        eprintln!(
            "This deletes the site in {shown}: every page, picture, form answer and account,"
        );
        eprintln!("the published copy on this server, the key, and the backups kept here.");
        eprint!("Nothing can bring them back. Type delete to go on: ");
        io::stderr().flush()?;
        let mut answer = String::new();
        io::stdin().lock().read_line(&mut answer)?;
        if answer.trim() != "delete" {
            return Err("nothing was deleted".into());
        }
    }
    write_note(config, OPEN)?;
    everything(config)?;
    println!("Deleted the site in {shown}. The next start of Gesso is like the first one.");
    println!("Copies at other hosts, in object storage and on other computers are still there.");
    Ok(())
}

fn write_note(config: &Config, says: &[u8]) -> Result<(), BackupError> {
    let dir = resolve_dest(&config.data_dir)?;
    let part = dir.join(".gesso-erase.part");
    remove_file(&part)?;
    let mut file = datadir::create_private_file(&part)?;
    file.write_all(says)?;
    file.sync_all()?;
    fs::rename(part, dir.join(NOTE))?;
    datadir::sync_dir(&dir)?;
    Ok(())
}

/// Call with the data lock held and the database closed. What whoever runs the
/// server has switched stays, unless they are the one who deletes: an owner
/// cannot open a site that was closed on the server.
pub(crate) fn everything(config: &Config) -> Result<(), BackupError> {
    let dir = resolve_dest(&config.data_dir)?;
    let database = config
        .database()
        .file()
        .ok_or_else(|| BackupError::Message("the database is not a file".into()))?;
    let note = dir.join(NOTE);
    if !note.exists() {
        write_note(config, b"")?;
    }
    if fs::read(&note)? == OPEN {
        remove_file(&dir.join(crate::host::switch::FILE))?;
    }
    // Of the three, the log goes last: a database without it is an older
    // state, and a log without a database is nothing.
    let [log, index, file] = datadir::database_files(&database);
    for path in [file, index, log] {
        remove_file(&path)?;
    }
    for name in [KEY_FILE, restore::JOURNAL] {
        remove_file(&dir.join(name))?;
    }
    managed::remove(config)?;
    let folders = [
        config.media_dir(),
        config.uploads_dir(),
        backups_dir(config),
        dir.join(crate::import::jobs::FOLDER),
    ];
    for folder in folders {
        remove_folder(&folder)?;
    }
    // What restores left behind, here and beside a database elsewhere.
    let mut places = vec![dir.clone()];
    places.extend(database.parent().map(Path::to_path_buf));
    for place in places {
        for path in leftovers(&place)? {
            match path.is_dir() {
                true => remove_folder(&path)?,
                false => remove_file(&path)?,
            }
        }
    }
    datadir::sync_dir(&dir)?;
    remove_file(&note)?;
    Ok(())
}

/// Go on where a stop interrupted it. Call with the data lock held.
pub(crate) fn finish_interrupted(config: &Config) -> Result<(), BackupError> {
    match config.data_dir.join(NOTE).exists() {
        true => everything(config),
        false => Ok(()),
    }
}

fn leftovers(place: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(place)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let ours = name.starts_with(restore::PREVIOUS_PREFIX)
            || (name.starts_with(".gesso") && name != NOTE)
            || (name.starts_with(".gesso.db.gesso-"));
        if ours {
            found.push(entry.path());
        }
    }
    Ok(found)
}

fn remove_file(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// A link to a folder elsewhere loses what is in it, and stays.
fn remove_folder(path: &Path) -> io::Result<()> {
    let is_link = match fs::symlink_metadata(path) {
        Ok(meta) => meta.is_symlink(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let whole = match is_link {
        true => Err(io::Error::other("a link")),
        false => fs::remove_dir_all(path),
    };
    if whole.is_ok() {
        return Ok(());
    }
    // Also for a mount, which cannot be removed itself.
    for entry in fs::read_dir(path)? {
        let path = entry?.path();
        match fs::symlink_metadata(&path)?.is_dir() {
            true => fs::remove_dir_all(&path)?,
            false => fs::remove_file(&path)?,
        }
    }
    Ok(())
}
