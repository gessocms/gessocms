//! The bytes of a file on their way to a visitor.

use super::range::Span;
use axum::body::{Body, Bytes};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use tokio::io::AsyncReadExt;
use tokio_util::io::ReaderStream;

/// A file up to this size is read in the step that opens it. A larger one goes
/// out in pieces like this, so a slow visitor holds one of them and not all.
pub(crate) const PIECE: usize = 64 * 1024;

pub(crate) enum Content {
    Read(Bytes),
    Rest(File, u64),
}

impl Content {
    /// `span` of a file with `whole` bytes. Blocks.
    pub(crate) fn of(mut file: File, span: Span, whole: u64) -> std::io::Result<Self> {
        if let Span::Part(first, _) = span {
            file.seek(SeekFrom::Start(first))?;
        }
        let len = span.len(whole);
        if len > PIECE as u64 {
            return Ok(Self::Rest(file, len));
        }
        let mut bytes = vec![0; len as usize];
        file.read_exact(&mut bytes)?;
        Ok(Self::Read(bytes.into()))
    }

    pub(crate) fn body(self) -> Body {
        match self {
            Self::Read(bytes) => bytes.into(),
            Self::Rest(file, len) => Body::from_stream(ReaderStream::with_capacity(
                tokio::fs::File::from_std(file).take(len),
                PIECE,
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn every_part_of_a_small_and_a_large_file_arrives() {
        let dir = tempfile::tempdir().unwrap();
        for whole in [0, 10, PIECE, PIECE + 1, 3 * PIECE + 7] {
            let bytes: Vec<u8> = (0..whole).map(|n| (n % 251) as u8).collect();
            let path = dir.path().join("file");
            std::fs::write(&path, &bytes).unwrap();
            let last = whole.saturating_sub(1);
            for (span, wanted) in [
                (Span::Whole, &bytes[..]),
                (Span::Part(3, last as u64), bytes.get(3..).unwrap_or(&[])),
                (Span::Unsatisfiable, &[]),
            ] {
                if whole < 4 && matches!(span, Span::Part(..)) {
                    continue;
                }
                let file = File::open(&path).unwrap();
                let body = Content::of(file, span, whole as u64).unwrap().body();
                let got = axum::body::to_bytes(body, usize::MAX).await.unwrap();
                assert_eq!(got, wanted, "{whole} {span:?}");
            }
        }
    }
}
