//! The pictures and files of the nightly backups. A file of the library never
//! changes under its name, so all these backups share one copy, in a folder
//! beside them: a second name for the same bytes where the disk can do that,
//! which takes no room, and a real copy elsewhere. Each archive has a list of
//! the files that belong to it, with their checksums. That way a night costs a
//! copy of the database, and no gigabytes of pictures.
//!
//! What was deleted in the library stays here until the last backup that lists
//! it is gone.

use super::{
    append_bytes, append_file, archive_path_ok, damaged, hash, hex, unpack_problem, BackupError,
    Manifest, ManifestFile, RemoveOnDrop, Room, Watch, DB_NAME, MANIFEST_NAME, MANIFEST_VERSION,
    MEDIA_PREFIX,
};
use crate::datadir::{create_private_file, sync_dir};
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::fs::{self, File, Metadata};
use std::io::{self, BufRead, BufReader, BufWriter, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

/// Below the folder of the backups.
pub(super) const FOLDER: &str = "files";
/// In each nightly archive, right after the manifest.
pub(super) const LIST: &str = "files.txt";

/// What an archive has on the shelf.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct Beside {
    pub files: usize,
    pub bytes: u64,
}

/// One line of a list.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Kept {
    /// Below the library, with `/`.
    path: String,
    size: u64,
    sha256: String,
}

impl Kept {
    fn read(line: &str) -> Option<Self> {
        let mut parts = line.splitn(3, ' ');
        let (sha256, size, path) = (parts.next()?, parts.next()?, parts.next()?);
        Some(Self {
            path: path.to_owned(),
            size: size.parse().ok()?,
            sha256: sha256.to_owned(),
        })
    }

    fn write(&self, to: &mut impl Write) -> io::Result<()> {
        writeln!(to, "{} {} {}", self.sha256, self.size, self.path)
    }
}

/// The order of every list, which is also the one in which folders are walked.
fn order(a: &str, b: &str) -> Ordering {
    a.split('/').cmp(b.split('/'))
}

/// A list, read one line after the other: a large library has a long one.
struct List(io::Lines<BufReader<File>>);

impl List {
    fn open(file: &Path) -> io::Result<Self> {
        Ok(Self(BufReader::new(File::open(file)?).lines()))
    }
}

impl Iterator for List {
    type Item = Result<Kept, BackupError>;

    fn next(&mut self) -> Option<Self::Item> {
        let line = self.0.next()?;
        Some(match line {
            Ok(line) => {
                Kept::read(&line).ok_or_else(|| damaged("a line in its list of files is not valid"))
            }
            Err(error) => Err(error.into()),
        })
    }
}

/// Copy the list out of `archive`. `false` when it has none.
fn take_list(archive: &Path, to: &Path) -> Result<bool, BackupError> {
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(File::open(archive)?));
    for entry in tar.entries()?.take(2) {
        let mut entry = entry?;
        if entry.path()?.as_ref() == Path::new(LIST) {
            io::copy(&mut entry, &mut create_private_file(to)?)?;
            return Ok(true);
        }
    }
    Ok(false)
}

/// How much belongs to `archive` beside it, without reading all of it.
pub(super) fn beside(archive: &Path) -> Option<Beside> {
    let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(File::open(archive).ok()?));
    let mut first = tar.entries().ok()?.next()?.ok()?;
    if first.path().ok()?.as_ref() != Path::new(MANIFEST_NAME) {
        return None;
    }
    let mut text = Vec::new();
    first.by_ref().take(1 << 20).read_to_end(&mut text).ok()?;
    serde_json::from_slice::<Manifest>(&text).ok()?.beside
}

// ------------------------------------------------------------ into the shelf

/// Puts what is new in a library on the shelf, and writes the list of all of it.
pub(super) struct Shelving<'a> {
    pub media: &'a Path,
    pub shelf: &'a Path,
    /// The disk keeps this much for everybody else.
    pub reserve: u64,
    pub watch: &'a Watch,
}

/// What the backup before this one listed. A file that is still on the shelf as
/// it was then is not read again.
struct Before {
    list: Option<List>,
    next: Option<Kept>,
}

impl Before {
    fn new(list: Option<List>) -> Self {
        let mut before = Self { list, next: None };
        before.go_on();
        before
    }

    fn go_on(&mut self) {
        // One that cannot be read says nothing. All files are read then.
        self.next = self.list.as_mut().and_then(|list| list.next()?.ok());
    }

    fn find(&mut self, path: &str) -> Option<Kept> {
        while let Some(next) = &self.next {
            match order(&next.path, path) {
                Ordering::Less => self.go_on(),
                Ordering::Equal => return self.next.clone(),
                Ordering::Greater => return None,
            }
        }
        None
    }
}

impl Shelving<'_> {
    /// `previous` is an archive whose list saves reading what is known.
    /// `scratch` is a name for a file that this may write.
    pub fn run(
        &self,
        previous: Option<&Path>,
        scratch: &Path,
        list: &Path,
    ) -> Result<Beside, BackupError> {
        let known = previous.is_some_and(|archive| take_list(archive, scratch).unwrap_or(false));
        let mut before = Before::new(match known {
            true => List::open(scratch).ok(),
            false => None,
        });
        let mut out = BufWriter::new(create_private_file(list)?);
        let mut all = Beside::default();
        fs::create_dir_all(self.shelf)?;
        if self.media.is_dir() {
            self.folder("", &mut before, &mut out, &mut all)?;
        }
        out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        Ok(all)
    }

    fn folder(
        &self,
        rel: &str,
        before: &mut Before,
        out: &mut impl Write,
        all: &mut Beside,
    ) -> Result<(), BackupError> {
        let mut entries: Vec<_> = match fs::read_dir(self.media.join(rel)) {
            Ok(entries) => entries.collect::<Result<_, _>>()?,
            // The last picture in it was deleted a moment ago.
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        entries.sort_unstable_by_key(fs::DirEntry::file_name);
        let mut wrote = false;
        for entry in entries {
            self.watch.look()?;
            let name = entry.file_name();
            // Files that are being written begin with a dot. The server makes
            // all other names, so none of them has anything special in it.
            let Some(name) = name.to_str().filter(|n| !n.starts_with('.')) else {
                continue;
            };
            if name.chars().any(char::is_control) {
                continue;
            }
            let path = match rel {
                "" => name.to_owned(),
                _ => format!("{rel}/{name}"),
            };
            let kind = entry.file_type()?;
            if kind.is_dir() {
                self.folder(&path, before, out, all)?;
            } else if kind.is_file() {
                if let Some(kept) = self.file(path, before, &mut wrote)? {
                    kept.write(out)?;
                    all.files += 1;
                    all.bytes += kept.size;
                }
            }
        }
        if wrote {
            sync_dir(&self.shelf.join(rel))?;
        }
        Ok(())
    }

    /// `None` when it was deleted meanwhile.
    fn file(
        &self,
        path: String,
        before: &mut Before,
        wrote: &mut bool,
    ) -> Result<Option<Kept>, BackupError> {
        let there = self.shelf.join(&path);
        let known = before.find(&path);
        match (&known, fs::symlink_metadata(&there)) {
            (Some(kept), Ok(meta)) if meta.is_file() && meta.len() == kept.size => {
                return Ok(known);
            }
            // Not what it was: take it from the library once more.
            (Some(_), Ok(_)) => fs::remove_file(&there)?,
            _ => {}
        }
        if !there.exists() {
            if let Some(folder) = there.parent() {
                fs::create_dir_all(folder)?;
            }
            match self.put(&self.media.join(&path), &there) {
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
                done => done?,
            }
            *wrote = true;
        }
        let hashed = hash(self.watch.over(File::open(&there)?))?;
        Ok(Some(Kept {
            path,
            size: hashed.size,
            sha256: hex(&hashed.hash),
        }))
    }

    fn put(&self, from: &Path, to: &Path) -> io::Result<()> {
        match fs::hard_link(from, to) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Err(e),
            Err(_) => {}
            Ok(()) => return Ok(()),
        }
        let source = File::open(from)?;
        let size = source.metadata()?.len();
        let free = crate::host::health::disk(self.shelf).map_or(u64::MAX, |(free, _)| free);
        if free < size.saturating_add(self.reserve) {
            return Err(ErrorKind::StorageFull.into());
        }
        let part = RemoveOnDrop(to.with_extension("part"));
        let _ = fs::remove_file(&part.0);
        let mut file = create_private_file(&part.0)?;
        io::copy(&mut self.watch.over(source), &mut file)?;
        file.sync_all()?;
        fs::rename(&part.0, to)
    }
}

// ------------------------------------------------------------- off the shelf

/// Whether nothing but the shelf has these bytes.
#[cfg(unix)]
fn only_here(meta: &Metadata) -> bool {
    std::os::unix::fs::MetadataExt::nlink(meta) < 2
}

#[cfg(not(unix))]
fn only_here(_meta: &Metadata) -> bool {
    true
}

struct Lone {
    path: String,
    size: u64,
    wanted: bool,
}

/// Remove what none of `archives` lists any more. Returns how many bytes the
/// shelf takes that the library does not have as well. When a list cannot be
/// read, nothing goes.
pub(super) fn sweep(backups: &Path, archives: &[PathBuf]) -> Result<u64, BackupError> {
    let shelf = backups.join(FOLDER);
    let mut lone = Vec::new();
    match lone_in(&shelf, "", &mut lone) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(0),
        done => done?,
    }
    if lone.is_empty() {
        return Ok(0);
    }
    for archive in archives {
        let scratch = RemoveOnDrop(super::child_temp(backups, "snapshot")?);
        if !take_list(archive, &scratch.0)? {
            return Err(damaged("the list of its pictures and files is missing"));
        }
        let mut at = 0;
        for kept in List::open(&scratch.0)? {
            let kept = kept?;
            while at < lone.len() && order(&lone[at].path, &kept.path).is_lt() {
                at += 1;
            }
            match lone.get_mut(at) {
                Some(one) if one.path == kept.path => one.wanted = true,
                Some(_) => {}
                None => break,
            }
        }
    }
    let mut taken = 0;
    for one in &lone {
        if one.wanted {
            taken += one.size;
            continue;
        }
        let file = shelf.join(&one.path);
        fs::remove_file(&file)?;
        // Fails unless it is empty now.
        let _ = file.parent().map(fs::remove_dir);
    }
    Ok(taken)
}

/// In the order of the lists.
fn lone_in(shelf: &Path, rel: &str, out: &mut Vec<Lone>) -> io::Result<()> {
    let mut entries = fs::read_dir(shelf.join(rel))?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_unstable_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let path = match rel {
            "" => name.to_owned(),
            _ => format!("{rel}/{name}"),
        };
        let meta = entry.metadata()?;
        if meta.is_dir() {
            lone_in(shelf, &path, out)?;
        } else if only_here(&meta) {
            out.push(Lone {
                path,
                size: meta.len(),
                wanted: false,
            });
        }
    }
    Ok(())
}

/// Fill the library in `staging` with what belongs to `archive`, by the list that
/// was unpacked there. Returns how many files are missing or damaged: a site
/// without some pictures is better than none.
pub(super) fn take_back(
    archive: &Path,
    staging: &Path,
    room: &mut Room,
) -> Result<usize, BackupError> {
    let shelf = archive.with_file_name(FOLDER);
    let list = staging.join(LIST);
    let mut lost = 0;
    for kept in List::open(&list)? {
        let kept = kept?;
        let name = archive_path_ok(Path::new(&format!("{MEDIA_PREFIX}/{}", kept.path)))?;
        if !shelf.is_dir() {
            return Err(BackupError::Message(format!(
                "the pictures of a nightly backup are kept in the folder {FOLDER} beside it, and that is not here. Download the backup in Settings, Backups, or copy that folder too"
            )));
        }
        let from = shelf.join(&kept.path);
        let good = fs::symlink_metadata(&from).is_ok_and(|meta| meta.is_file())
            && File::open(&from).is_ok_and(|file| {
                hash(file).is_ok_and(|now| now.size == kept.size && hex(&now.hash) == kept.sha256)
            });
        if !good {
            tracing::warn!(file = kept.path, "missing or damaged beside this backup");
            lost += 1;
            continue;
        }
        let to = staging.join(&name);
        if let Some(folder) = to.parent() {
            fs::create_dir_all(folder)?;
        }
        if fs::hard_link(&from, &to).is_err() {
            room.take(Path::new(&name), kept.size)?;
            fs::copy(&from, &to).map_err(|e| unpack_problem(e.into()))?;
            File::open(&to)?.sync_all()?;
        }
    }
    fs::remove_file(&list)?;
    Ok(lost)
}

/// What goes through, counted and with its checksum.
struct Counted<R> {
    from: R,
    sum: Sha256,
    size: u64,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.from.read(buf)?;
        self.sum.update(&buf[..n]);
        self.size += n as u64;
        Ok(n)
    }
}

/// Write a nightly archive as one that has everything in it, for another
/// computer. It is made while it is sent and takes no room here.
pub(super) fn write_whole(archive: &Path, to: impl Write) -> Result<(), BackupError> {
    let shelf = archive.with_file_name(FOLDER);
    let folder = archive.parent().unwrap_or(Path::new("."));
    let scratch = RemoveOnDrop(super::child_temp(folder, "snapshot")?);
    let mut from = tar::Archive::new(flate2::read::GzDecoder::new(File::open(archive)?));
    let gz = flate2::write::GzEncoder::new(to, flate2::Compression::fast());
    let mut tar = tar::Builder::new(gz);
    let mut whole = None;
    for entry in from.entries()? {
        let mut entry = entry?;
        let name = entry.path()?.into_owned();
        if name == Path::new(MANIFEST_NAME) {
            let read: Manifest =
                serde_json::from_reader(&mut entry).map_err(|_| damaged("manifest.json"))?;
            whole = Some(Manifest {
                version: MANIFEST_VERSION,
                beside: None,
                files: read.files.into_iter().filter(|f| f.path != LIST).collect(),
                ..read
            });
        } else if name == Path::new(LIST) {
            io::copy(&mut entry, &mut create_private_file(&scratch.0)?)?;
        } else if name == Path::new(DB_NAME) {
            let header = entry.header().clone();
            tar.append(&header, &mut entry)?;
        }
    }
    let Some(mut whole) = whole else {
        return Err(damaged("manifest.json is missing"));
    };
    for kept in List::open(&scratch.0)? {
        let kept = kept?;
        let name = archive_path_ok(Path::new(&format!("{MEDIA_PREFIX}/{}", kept.path)))?;
        let mut file = match File::open(shelf.join(&kept.path)) {
            Ok(file) => Counted {
                from: file,
                sum: Sha256::new(),
                size: 0,
            },
            // The backup itself has gone meanwhile, or only this file has.
            Err(e) if !archive.exists() => return Err(e.into()),
            Err(e) => {
                tracing::warn!(file = kept.path, error = %e, "missing beside a nightly backup");
                continue;
            }
        };
        let size = file.from.metadata()?.len();
        tar.append(&super::header_for(&name, size)?, &mut file)?;
        whole.files.push(ManifestFile {
            path: name,
            sha256: hex(&file.sum.finalize()),
            size: file.size,
        });
    }
    let text =
        serde_json::to_vec_pretty(&whole).map_err(|e| BackupError::Message(e.to_string()))?;
    append_bytes(&mut tar, MANIFEST_NAME, &text)?;
    tar.into_inner()?.finish()?.flush()?;
    Ok(())
}

/// Write the archive itself: the manifest and the list first, so that both can be
/// read without the database behind them.
pub(super) fn pack(
    (database, list): (&Path, &Path),
    beside: Beside,
    archive_tmp: &Path,
    watch: &Watch,
) -> Result<(), BackupError> {
    let mut files = Vec::new();
    for (name, path) in [(LIST, list), (DB_NAME, database)] {
        let hashed = hash(watch.over(File::open(path)?))?;
        files.push(ManifestFile {
            path: name.to_owned(),
            sha256: hex(&hashed.hash),
            size: hashed.size,
        });
    }
    let manifest = Manifest {
        version: super::NIGHTLY_VERSION,
        created_at: gesso_db::now_ms(),
        files,
        beside: Some(beside),
    };
    let text =
        serde_json::to_vec_pretty(&manifest).map_err(|e| BackupError::Message(e.to_string()))?;
    let file = create_private_file(archive_tmp)?;
    let gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
    let mut tar = tar::Builder::new(gz);
    append_bytes(&mut tar, MANIFEST_NAME, &text)?;
    append_file(&mut tar, list, LIST, watch)?;
    append_file(&mut tar, database, DB_NAME, watch)?;
    tar.into_inner()?.finish()?.sync_all()?;
    Ok(())
}
