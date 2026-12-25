//! What goes over every pixel of an upload: smaller sizes and encoders.
//!
//! The server is built to be small, because nearly all it does is to wait for
//! the database. These loops are a crate of their own so that they are built to
//! be fast. The compiler builds a generic function of `image` for the crate that
//! calls it, so calls to its encoders belong in here as well.

#![forbid(unsafe_code)]

mod shrink;

pub use shrink::shrink;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::webp::WebPEncoder;
use image::{ExtendedColorType, ImageEncoder};
use png::{ColorType, Compression, Filter};
use std::io::{self, Write};

/// `rgb` as a JPEG of `quality` 1 to 100.
#[must_use]
pub fn jpeg(rgb: &[u8], width: u32, height: u32, quality: u8) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .write_image(rgb, width, height, ExtendedColorType::Rgb8)
        .ok()?;
    Some(out)
}

/// A WebP that loses nothing.
#[must_use]
pub fn webp_lossless(pixels: &[u8], width: u32, height: u32, has_alpha: bool) -> Option<Vec<u8>> {
    let color = match has_alpha {
        true => ExtendedColorType::Rgba8,
        false => ExtendedColorType::Rgb8,
    };
    let mut out = Vec::new();
    WebPEncoder::new_lossless(&mut out)
        .write_image(pixels, width, height, color)
        .ok()?;
    Some(out)
}

/// A WebP for photos, of `quality` 0 to 100 and `method` 0 (fast) to 6 (small).
/// It takes what [`yuv420`] gives, so that the picture itself can go before: the
/// encoder needs three times as much memory.
#[must_use]
pub fn webp(
    [y, u, v]: &[Vec<u8>; 3],
    width: u32,
    height: u32,
    quality: f32,
    method: u8,
) -> Option<Vec<u8>> {
    let config = webp_lossy::Config::new(quality).with_method(method);
    webp_lossy::Encoder::new(config)
        .encode_yuv420(width, height, y, u, v)
        .ok()
}

/// Brightness of every pixel, and colour of every square of four: Rec. 601 in
/// the range from 16 on, as decoders of WebP expect it. At an odd edge the last
/// pixels count twice.
#[must_use]
pub fn yuv420(width: usize, rgb: &[u8]) -> [Vec<u8>; 3] {
    // Shares of red, green and blue, times 2^16.
    let mix = |[r, g, b]: [i32; 3], p: [i32; 3]| r * p[0] + g * p[1] + b * p[2];
    let light = |p: &[u8; 3]| {
        let sum = mix([16_829, 33_039, 6_416], p.map(i32::from));
        ((sum + (16 << 16) + (1 << 15)) >> 16) as u8
    };
    let y = rgb.as_chunks().0.iter().map(light).collect();
    let rows: Vec<&[u8]> = rgb.chunks_exact(width * 3).collect();
    let size = width.div_ceil(2) * rows.len().div_ceil(2);
    let (mut u, mut v) = (Vec::with_capacity(size), Vec::with_capacity(size));
    for pair in rows.chunks(2) {
        let (above, below) = (pair[0], pair[pair.len() - 1]);
        for (a, b) in above.chunks(6).zip(below.chunks(6)) {
            let (last, mut sum) = (a.len() - 3, [0; 3]);
            for p in [&a[..3], &a[last..], &b[..3], &b[last..]] {
                for (sum, value) in sum.iter_mut().zip(p) {
                    *sum += i32::from(*value);
                }
            }
            let colour = |by| ((mix(by, sum) + (128 << 18) + (1 << 17)) >> 18).clamp(0, 255) as u8;
            u.push(colour([-9_714, -19_070, 28_784]));
            v.push(colour([28_784, -24_103, -4_681]));
        }
    }
    [y, u, v]
}

/// Try a stronger lossless compressor and keep the fast encoding as a size
/// ceiling. Both encoders use the same sanitized pixels.
#[must_use]
pub fn png(pixels: &[u8], width: u32, height: u32, has_alpha: bool) -> Option<Vec<u8>> {
    let color = match has_alpha {
        true => ColorType::Rgba,
        false => ColorType::Rgb,
    };
    let write = |how, most| write_png(pixels, (width, height), color, how, most);
    // What cannot be compressed gets longer by it. As it is, each row has one
    // byte more, each block five, and the rest of the file 63.
    let rows = pixels.len() + height as usize;
    let as_it_is = rows + (rows / 32_768 + 1) * 5 + 63;
    let fast = match write(Compression::Fast, as_it_is)? {
        Some(fast) => fast,
        None => write(Compression::NoCompression, usize::MAX)??,
    };
    // Bound the additional CPU of the optional pass.
    if u64::from(width) * u64::from(height) > 4_000_000 || fast.len() > 4 * 1024 * 1024 {
        return Some(fast);
    }
    Some(write(Compression::Balanced, fast.len() - 1)?.unwrap_or(fast))
}

/// `Some(None)` as soon as it gets longer than `most`, `None` if it fails. It goes into the file while it
/// is made, since the encoder would hold all of it a second time.
fn write_png(
    pixels: &[u8],
    (width, height): (u32, u32),
    color: ColorType,
    how: Compression,
    most: usize,
) -> Option<Option<Vec<u8>>> {
    const CHUNK: usize = 256 * 1024;
    let mut out = Capped {
        bytes: Vec::new(),
        most,
        exceeded: false,
    };
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(color);
    encoder.set_compression(how);
    encoder.set_filter(Filter::Adaptive);
    let written = (|| {
        let mut writer = encoder.write_header()?;
        if pixels.len() > CHUNK {
            let mut stream = writer.stream_writer_with_size(CHUNK)?;
            stream.write_all(pixels)?;
            stream.finish()?;
        } else {
            writer.write_image_data(pixels)?;
        }
        writer.finish()
    })();
    match written {
        _ if out.exceeded => Some(None),
        Ok(()) => {
            // It stays while the other sizes are made.
            out.bytes.shrink_to_fit();
            Some(Some(out.bytes))
        }
        Err(_) => None,
    }
}

/// Grows by a quarter. By doubling, a large picture would take three times its
/// own size for a moment.
struct Capped {
    bytes: Vec<u8>,
    most: usize,
    exceeded: bool,
}

impl Write for Capped {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let len = self.bytes.len() + buf.len();
        if self.exceeded || len > self.most {
            self.exceeded = true;
            return Err(io::Error::other("the picture is longer than it may be"));
        }
        if len > self.bytes.capacity() {
            let more = buf.len().max(self.bytes.len() / 4);
            self.bytes.reserve_exact(more);
        }
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
