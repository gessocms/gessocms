//! The bytes of a file on their way to a visitor.

use super::range::Span;
use axum::body::{Body, Bytes};
use std::fs::File;
use std::future::Future;
use std::io::{self, Read, Seek, SeekFrom};
use std::mem;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::task::JoinHandle;
use tokio_stream::Stream;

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
            Self::Rest(file, left) => Body::from_stream(Pieces {
                left,
                at: At::Rest(file),
            }),
        }
    }
}

/// The rest of a file, a piece at a time. Unlike a file of tokio it keeps no copy of
/// the last one while that waits for a visitor.
struct Pieces {
    /// What did not go out yet.
    left: u64,
    at: At,
}

enum At {
    Rest(File),
    Reading(JoinHandle<io::Result<(File, Bytes)>>),
    End,
}

/// Read the next of `left` bytes.
fn read(mut file: File, left: u64) -> io::Result<(File, Bytes)> {
    let mut piece = vec![0; left.min(PIECE as u64) as usize];
    file.read_exact(&mut piece)?;
    Ok((file, piece.into()))
}

impl Stream for Pieces {
    type Item = io::Result<Bytes>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let left = self.left;
        let mut reading = match mem::replace(&mut self.at, At::End) {
            At::Rest(file) if left > 0 => tokio::task::spawn_blocking(move || read(file, left)),
            At::Reading(reading) => reading,
            At::Rest(_) | At::End => return Poll::Ready(None),
        };
        let Poll::Ready(done) = Pin::new(&mut reading).poll(cx) else {
            self.at = At::Reading(reading);
            return Poll::Pending;
        };
        Poll::Ready(Some(done.map_err(io::Error::from).flatten().map(
            |(file, piece)| {
                self.left -= piece.len() as u64;
                self.at = At::Rest(file);
                piece
            },
        )))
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
    #[tokio::test]
    async fn a_file_that_got_shorter_does_not_end_as_if_it_were_whole() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("file");
        std::fs::write(&path, vec![1; 2 * PIECE]).unwrap();
        let file = File::open(&path).unwrap();
        let content = Content::of(file, Span::Whole, 2 * PIECE as u64).unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        file.set_len(PIECE as u64 + 9).unwrap();
        let got = axum::body::to_bytes(content.body(), usize::MAX).await;
        assert!(got.is_err());
    }
}
