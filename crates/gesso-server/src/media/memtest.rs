//! Test-only helpers: a gate that holds decode jobs open, and a counting
//! allocator that measures the real peak memory of `raster::process`.
//!
//! The allocator is installed for the whole unit-test binary, so the peak is
//! only meaningful when the measuring test runs alone:
//! `cargo test -p gesso-server --release memtest -- --ignored --nocapture --test-threads=1`

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

/// Lets a test hold blocking decode jobs open and count how many started.
pub(crate) struct Gate {
    open: Mutex<bool>,
    cv: Condvar,
    started: AtomicUsize,
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            open: Mutex::new(true),
            cv: Condvar::new(),
            started: AtomicUsize::new(0),
        }
    }
}

impl Gate {
    pub fn close(&self) {
        *self.open.lock().unwrap() = false;
    }

    pub fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.cv.notify_all();
    }

    pub fn started(&self) -> usize {
        self.started.load(SeqCst)
    }

    /// Called by the job itself: counts it, then waits until the gate opens.
    pub fn enter(&self) {
        self.started.fetch_add(1, SeqCst);
        let guard = self.open.lock().unwrap();
        let _ = self
            .cv
            .wait_timeout_while(guard, Duration::from_secs(30), |open| !*open)
            .unwrap();
    }
}

struct Counting;

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn grow(by: usize) {
    let now = CURRENT.fetch_add(by, SeqCst) + by;
    PEAK.fetch_max(now, SeqCst);
}

// Forwards every call to the system allocator and only keeps counters.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            grow(l.size());
        }
        p
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc_zeroed(l) };
        if !p.is_null() {
            grow(l.size());
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        CURRENT.fetch_sub(l.size(), SeqCst);
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        let q = unsafe { System.realloc(p, l, new) };
        if !q.is_null() {
            CURRENT.fetch_sub(l.size(), SeqCst);
            grow(new);
        }
        q
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

/// Bytes allocated above the starting level at the high-water mark of `f`.
fn peak_of<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let base = CURRENT.load(SeqCst);
    PEAK.store(base, SeqCst);
    let out = f();
    (out, PEAK.load(SeqCst).saturating_sub(base))
}

#[cfg(test)]
mod tests {
    use super::super::raster::{self, testkit};
    use super::super::sniff::Kind;
    use super::super::{pixel_cost, BYTES_PER_PIXEL};
    use image::codecs::gif::{GifEncoder, Repeat};
    use image::{DynamicImage, Frame};

    fn gif(frames: usize, w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = GifEncoder::new_with_speed(&mut out, 30);
            enc.set_repeat(Repeat::Infinite).unwrap();
            for i in 0..frames {
                let px = image::Rgba([(i * 7 % 256) as u8, 40, 90, 255]);
                enc.encode_frame(Frame::new(image::RgbaImage::from_pixel(w, h, px)))
                    .unwrap();
            }
        }
        out
    }

    /// Measures the cases from the review. Run alone, see the module docs.
    #[test]
    #[ignore = "measurement: run alone with --ignored --nocapture --test-threads=1"]
    fn measure_process_peak() {
        let photo = |w, h| {
            DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| {
                image::Rgb([
                    (x * 7 % 251) as u8,
                    (y * 3 % 241) as u8,
                    ((x ^ y) % 256) as u8,
                ])
            }))
        };
        let big = photo(6000, 4000);
        let cases: Vec<(&str, Kind, Vec<u8>)> = vec![
            ("GIF 1 frame 4898x4898", Kind::Gif, gif(1, 4898, 4898)),
            ("GIF 2 frames 3464x3464", Kind::Gif, gif(2, 3464, 3464)),
            ("GIF 100 frames 489x489", Kind::Gif, gif(100, 489, 489)),
            (
                "PNG 6000x4000",
                Kind::Png,
                testkit::encode_as(Kind::Png, &big),
            ),
            (
                "JPEG 6000x4000",
                Kind::Jpeg,
                testkit::encode_as(Kind::Jpeg, &big),
            ),
            (
                "WebP 4000x4000",
                Kind::Webp,
                testkit::encode_as(Kind::Webp, &photo(4000, 4000)),
            ),
        ];
        drop(big);
        println!("BYTES_PER_PIXEL = {BYTES_PER_PIXEL}");
        println!("| case | input KB | measured peak MB | permits (MiB) |");
        for (name, kind, data) in cases {
            let permits = pixel_cost(raster::pixels(kind, &data, &testkit::limits()).unwrap());
            let (p, peak) = super::peak_of(|| raster::process(kind, &data, &testkit::limits()));
            let p = p.unwrap();
            println!(
                "| {name} | {} | {:.0} | {} |   (variants: {})",
                data.len() / 1024,
                peak as f64 / 1e6,
                permits,
                p.variants.len()
            );
            assert!(
                (peak as u64) <= u64::from(permits) * 1024 * 1024,
                "{name}: measured peak exceeds the permits taken"
            );
        }
    }
}
