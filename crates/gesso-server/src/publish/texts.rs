//! Where the long texts of a large site wait during a build.
//!
//! A build knows all items at once, because any page can list any of them, but
//! it only shows the long texts of a few at a time. A small site keeps them in
//! memory. Beyond that they go to a file next to the output folder, which has
//! no name while it is in use and is gone with the build.

use super::{out_dir, PublishError};
use gesso_render::{Html, Shelf};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Bytes of text that a build keeps in memory. Tests have less of both.
pub(super) const ROOM: usize = if cfg!(test) { 64 << 10 } else { 16 << 20 };
/// Shorter texts are not worth a trip to the disk.
const SHORT: usize = 1024;

/// Decides where each text of a build goes.
#[derive(Debug)]
pub(super) struct Texts {
    /// Output folder of the build. Without one everything stays in memory.
    root: Option<PathBuf>,
    held: usize,
    written: u64,
    file: Option<Arc<TextFile>>,
}

impl Texts {
    pub(super) fn new(root: Option<&Path>) -> Self {
        Self {
            root: root.map(Path::to_path_buf),
            held: 0,
            written: 0,
            file: None,
        }
    }

    pub(super) fn keep(&mut self, html: Html) -> Result<Html, PublishError> {
        let Html::Here(html) = html else {
            return Ok(html);
        };
        let bytes = html.len();
        let fits = bytes < SHORT || self.held + bytes <= ROOM;
        let Some(root) = self.root.as_deref().filter(|_| !fits) else {
            self.held += bytes;
            return Ok(html.into());
        };
        let file = match &self.file {
            Some(file) => file,
            None => self.file.insert(Arc::new(TextFile::new(root)?)),
        };
        let at = self.written;
        write_at(&file.file, html.as_bytes(), at)?;
        self.written += bytes as u64;
        Ok(Html::Away {
            shelf: file.clone(),
            at,
            bytes,
        })
    }

    /// Fails when a text could not be read back, so that a site with holes in
    /// it never goes live.
    pub(super) fn check(&self) -> Result<(), PublishError> {
        let failed = (self.file.as_ref())
            .and_then(|file| file.failed.lock().unwrap_or_else(|e| e.into_inner()).take());
        failed.map_or(Ok(()), |error| Err(error.into()))
    }
}

#[derive(Debug)]
struct TextFile {
    file: File,
    failed: Mutex<Option<std::io::Error>>,
    /// Windows cannot remove the name of an open file.
    #[cfg(not(unix))]
    path: PathBuf,
}

impl TextFile {
    fn new(root: &Path) -> Result<Self, PublishError> {
        let path = out_dir::text_file(root)?;
        let mut options = File::options();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let file = options.open(&path)?;
        #[cfg(unix)]
        std::fs::remove_file(&path)?;
        Ok(Self {
            file,
            failed: Mutex::default(),
            #[cfg(not(unix))]
            path,
        })
    }
}

#[cfg(not(unix))]
impl Drop for TextFile {
    fn drop(&mut self) {
        // What stays behind goes with the leftovers of the next start.
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Shelf for TextFile {
    fn read(&self, at: u64, bytes: usize) -> String {
        let mut text = vec![0; bytes];
        let read = read_at(&self.file, &mut text, at)
            .and_then(|()| String::from_utf8(text).map_err(std::io::Error::other));
        read.unwrap_or_else(|error| {
            *self.failed.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
            String::new()
        })
    }
}

#[cfg(unix)]
fn write_at(file: &File, text: &[u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::write_all_at(file, text, at)
}

#[cfg(unix)]
fn read_at(file: &File, text: &mut [u8], at: u64) -> std::io::Result<()> {
    std::os::unix::fs::FileExt::read_exact_at(file, text, at)
}

#[cfg(windows)]
fn write_at(file: &File, mut text: &[u8], mut at: u64) -> std::io::Result<()> {
    while !text.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_write(file, text, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::WriteZero.into());
        }
        text = &text[n..];
        at += n as u64;
    }
    Ok(())
}

#[cfg(windows)]
fn read_at(file: &File, mut text: &mut [u8], mut at: u64) -> std::io::Result<()> {
    while !text.is_empty() {
        let n = std::os::windows::fs::FileExt::seek_read(file, text, at)?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        text = &mut text[n..];
        at += n as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_texts_go_to_the_disk_only_when_there_are_many() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("public");
        let long = |n: usize| format!("{n}é").repeat(ROOM / 8);
        let mut texts = Texts::new(Some(&root));
        let kept: Vec<Html> = (0..8)
            .map(|n| texts.keep(long(n).into()).unwrap())
            .collect();
        let away = |html: &&Html| matches!(html, Html::Away { .. });
        assert_eq!(kept.iter().filter(away).count(), 6);
        for (n, html) in kept.iter().enumerate() {
            assert!(html.get() == long(n), "text {n}");
        }
        assert!(matches!(
            texts.keep(String::from("short").into()),
            Ok(Html::Here(_))
        ));
        #[cfg(unix)]
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        texts.check().unwrap();

        let mut small = Texts::new(None);
        let kept: Vec<Html> = (0..8)
            .map(|n| small.keep(long(n).into()).unwrap())
            .collect();
        assert_eq!(kept.iter().filter(away).count(), 0);
    }

    #[test]
    fn a_text_that_cannot_be_read_stops_the_build() {
        let dir = tempfile::tempdir().unwrap();
        let mut texts = Texts::new(Some(&dir.path().join("public")));
        texts.held = ROOM;
        let Html::Away { shelf, at, bytes } = texts.keep("x".repeat(SHORT).into()).unwrap() else {
            panic!("the text should be on the disk");
        };
        assert_eq!(shelf.read(at, bytes).len(), SHORT);
        texts.check().unwrap();
        assert_eq!(shelf.read(at + 1, bytes), "");
        assert!(texts.check().is_err());
    }
}
