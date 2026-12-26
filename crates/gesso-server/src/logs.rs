//! Lines of the log on their way to stderr.
//!
//! Every request writes a line, and only one thread can write at a time. With
//! many requests at once the others waited for it, which took a tenth of the
//! work of a busy server. Now a line that comes while another is being written
//! is left with whoever writes, who sends all that came in one go. A line on its
//! own still goes out at once, and none waits for a next one.

use std::io::{self, Write};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// So much may be left with the one who writes. Where stderr takes the lines
/// slower than they come, the rest wait as before.
const MOST: usize = 256 * 1024;

pub(crate) struct Lines<W> {
    out: W,
    left: Mutex<Left>,
    room: Condvar,
}

#[derive(Default)]
struct Left {
    text: Vec<u8>,
    writing: bool,
}

impl<W: Fn(&[u8]) -> io::Result<()>> Lines<W> {
    pub fn to(out: W) -> Self {
        Self {
            out,
            left: Mutex::default(),
            room: Condvar::new(),
        }
    }

    fn left(&self) -> MutexGuard<'_, Left> {
        self.left.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, line: &[u8]) -> io::Result<()> {
        let mut left = self.left();
        while left.writing && left.text.len() > MOST {
            left = self.room.wait(left).unwrap_or_else(PoisonError::into_inner);
        }
        if left.writing {
            left.text.extend_from_slice(line);
            return Ok(());
        }
        left.writing = true;
        drop(left);
        let mut done = (self.out)(line);
        let mut mine = Vec::new();
        loop {
            let mut left = self.left();
            if left.text.is_empty() {
                left.writing = false;
                // Room for a moment with many lines is not kept.
                left.text = Vec::new();
                self.room.notify_all();
                return done;
            }
            mine.clear();
            std::mem::swap(&mut mine, &mut left.text);
            self.room.notify_all();
            drop(left);
            done = done.and((self.out)(&mine));
        }
    }
}

/// One event is one call of `write_all`.
impl<W: Fn(&[u8]) -> io::Result<()>> Write for &Lines<W> {
    fn write(&mut self, line: &[u8]) -> io::Result<usize> {
        self.send(line).map(|()| line.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[test]
    fn lines_that_come_together_go_out_whole_and_in_fewer_calls() {
        let (got, calls) = (Mutex::new(Vec::new()), AtomicUsize::new(0));
        let lines = Lines::to(|text: &[u8]| {
            calls.fetch_add(1, Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(2));
            got.lock().unwrap().extend_from_slice(text);
            Ok(())
        });
        std::thread::scope(|scope| {
            for thread in 0..8 {
                let mut lines = &lines;
                scope.spawn(move || {
                    for n in 0..25 {
                        lines
                            .write_all(format!("{thread} {n}\n").as_bytes())
                            .unwrap();
                    }
                });
            }
        });
        let calls = calls.load(Ordering::Relaxed);
        assert!(calls < 200, "{calls}");
        let left = lines.left();
        assert!(!left.writing && left.text.is_empty());
        drop(left);
        let text = String::from_utf8(got.lock().unwrap().clone()).unwrap();
        for thread in 0..8 {
            let of = text.lines().filter_map(|l| l.split_once(' '));
            let of = of.filter(|(who, _)| *who == thread.to_string());
            let numbers: Vec<usize> = of.map(|(_, n)| n.parse().unwrap()).collect();
            assert!(numbers.into_iter().eq(0..25), "{thread}");
        }
    }

    #[test]
    fn nobody_leaves_more_than_there_is_room_for() {
        let most = AtomicUsize::new(0);
        let lines = Lines::to(|text: &[u8]| {
            most.fetch_max(text.len(), Ordering::Relaxed);
            std::thread::sleep(Duration::from_millis(1));
            Ok(())
        });
        let line = vec![b'x'; 100 * 1024];
        std::thread::scope(|scope| {
            for _ in 0..6 {
                let (mut lines, line) = (&lines, &line);
                scope.spawn(move || (0..5).for_each(|_| lines.write_all(line).unwrap()));
            }
        });
        assert!(most.load(Ordering::Relaxed) <= MOST + line.len());
    }
}
