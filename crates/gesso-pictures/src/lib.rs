//! Raster pipeline: size-checked decode, EXIF orientation, metadata-free
//! re-encode and resized variants.
//!
//! A crate of its own, because it is built for speed: an import of a few
//! thousand pictures spends nearly all its time here.
//!
//! Everything here is CPU-bound and synchronous; callers run it inside
//! `spawn_blocking` behind a semaphore. Nothing from the input file survives
//! except pixels: every output is produced by our own encoders, so EXIF, GPS,
//! XMP, ICC and text chunks are gone.

#![forbid(unsafe_code)]

use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
use image::codecs::jpeg::{JpegDecoder, JpegEncoder};
use image::codecs::webp::{WebPDecoder, WebPEncoder};
use image::metadata::Orientation;
use image::{
    AnimationDecoder, DynamicImage, ExtendedColorType, Frame, ImageDecoder, ImageEncoder,
    ImageError,
};
use png::{ColorType, Compression, Filter};
use std::borrow::Cow;
use std::io::{self, Cursor, Write};

mod large;
mod shrink;

pub use large::{JPEG_PIXELS, JPEG_SIDES};
use shrink::shrink;

/// Widths of the generated variants. Never upscaled.
pub const VARIANT_WIDTHS: [u32; 3] = [480, 960, 1600];

/// What is read and written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Jpeg,
    Png,
    Webp,
    Gif,
}

/// What a picture may take. A JPEG can have more, see [`JPEG_PIXELS`]: it is
/// made smaller while it is read, and takes no more memory than the others.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Longest allowed side, in pixels.
    pub max_dimension: u32,
    /// Width x height. For an animated GIF all frames together.
    pub max_pixels: u64,
    pub max_gif_frames: usize,
    /// Bytes the decoder may allocate.
    pub max_alloc: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PictureError {
    /// Corrupt, empty or otherwise unusable.
    Invalid(&'static str),
    /// Over the pixel, dimension or frame limits.
    TooManyPixels,
    Internal,
}

const JPEG_QUALITY: u8 = 85;
/// Looks like the JPEG at [`JPEG_QUALITY`] at well under half its size.
pub const WEBP_QUALITY: f32 = 80.0;
/// Speed against size, 0 to 6. Measured on photos at the three sizes, 2 takes
/// twice as long as 1 for files that are 5% smaller and look the same. An
/// import of a few thousand pictures spends nearly all its time here.
pub const WEBP_METHOD: u8 = 1;
/// One encoded file and its pixel size.
#[derive(Debug)]
pub struct Encoded {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// WebP version of a JPEG or PNG, for browsers that take it: lossy for
    /// photos, lossless for graphics. Omitted when it is not smaller than the
    /// file itself.
    pub webp: Option<Vec<u8>>,
}

#[derive(Debug)]
pub struct Processed {
    pub original: Encoded,
    /// Ascending by width, every one narrower than the original.
    pub variants: Vec<Encoded>,
}

/// Header-only size check: how many pixels a decode would hold at once, so the
/// caller can reserve memory for it. For an animated GIF that is every frame
/// (counted by walking the block structure, without decoding anything).
/// Applies the same limits as [`process`], before any pixel is read. A large JPEG
/// counts as what it takes while it is read smaller.
pub fn pixels(kind: Kind, data: &[u8], limits: &Limits) -> Result<u64, PictureError> {
    if let Some(large) = large_jpeg(kind, data, limits)? {
        return Ok(large.counts);
    }
    let cur = Cursor::new(data);
    let (w, h) = match kind {
        Kind::Jpeg => JpegDecoder::new(cur).map_err(bad)?.dimensions(),
        Kind::Png => png_decoder(cur, limits)?.dimensions(),
        Kind::Webp => WebPDecoder::new(cur).map_err(bad)?.dimensions(),
        Kind::Gif => GifDecoder::new(cur).map_err(bad)?.dimensions(),
    };
    check_dims(w, h, limits)?;
    let frames = if kind == Kind::Gif {
        gif_frame_count(data, limits.max_gif_frames)?
    } else {
        1
    };
    let total = u64::from(w) * u64::from(h) * frames as u64;
    if frames > limits.max_gif_frames || total > limits.max_pixels {
        return Err(PictureError::TooManyPixels);
    }
    Ok(total)
}

/// Image blocks in a GIF, stopping early once `cap` is passed. Fails when no
/// frame is found or a frame lies outside the canvas (the decoder allocates a
/// frame at its own size, not the canvas size). A truncated or odd file just
/// ends the count; the decoder has the final say.
pub fn gif_frame_count(data: &[u8], cap: usize) -> Result<usize, PictureError> {
    let u16_at = |i: usize| -> Option<u32> {
        Some(u32::from(u16::from_le_bytes([
            *data.get(i)?,
            *data.get(i + 1)?,
        ])))
    };
    let no_frames = PictureError::Invalid("the image has no frames");
    let (Some(canvas_w), Some(canvas_h), Some(&flags)) = (u16_at(6), u16_at(8), data.get(10))
    else {
        return Err(no_frames);
    };
    fn skip_sub_blocks(data: &[u8], mut i: usize) -> Option<usize> {
        loop {
            let n = usize::from(*data.get(i)?);
            i += 1 + n;
            if n == 0 {
                return Some(i);
            }
        }
    }
    let mut i = 13
        + if flags & 0x80 != 0 {
            3 << ((flags & 7) + 1)
        } else {
            0
        };
    let mut frames = 0usize;
    while let Some(&block) = data.get(i) {
        let next = match block {
            0x21 => skip_sub_blocks(data, i + 2),
            0x2C => {
                frames += 1;
                if frames > cap {
                    break;
                }
                let (Some(left), Some(top), Some(w), Some(h), Some(&local)) = (
                    u16_at(i + 1),
                    u16_at(i + 3),
                    u16_at(i + 5),
                    u16_at(i + 7),
                    data.get(i + 9),
                ) else {
                    break;
                };
                if left + w > canvas_w || top + h > canvas_h {
                    return Err(PictureError::Invalid(
                        "a GIF frame is larger than the image",
                    ));
                }
                let table = if local & 0x80 != 0 {
                    3 << ((local & 7) + 1)
                } else {
                    0
                };
                skip_sub_blocks(data, i + 10 + table + 1)
            }
            _ => None,
        };
        match next {
            Some(n) => i = n,
            None => break,
        }
    }
    if frames == 0 {
        return Err(no_frames);
    }
    Ok(frames)
}

/// `data` goes as soon as its pixels are read, when it is given away.
///
/// Nothing here is generic: that would be built by the crate that calls it, and
/// the server is built small, not fast.
pub fn process(
    kind: Kind,
    data: Cow<'_, [u8]>,
    limits: &Limits,
) -> Result<Processed, PictureError> {
    let read = decode(kind, &data, limits)?;
    drop(data);
    let img = match read {
        Read::Still(img) => img,
        // Resizing keeps only the first frame, so animated GIFs get no
        // variants: the original (all frames) is what gets served.
        Read::Animated(frames, w, h) => {
            return Ok(Processed {
                original: encode_gif_frames(frames, w, h)?,
                variants: Vec::new(),
            });
        }
    };
    let (src_w, src_h) = (img.width(), img.height());
    let mut widths = widths_for(src_w);
    // Each size is made of the next larger one: cheaper than making all of
    // them from the full image, and it need not stay in memory.
    let smaller = |img: &DynamicImage, width: Option<u32>| {
        width.map(|w| shrink(img, w, scaled_height(src_w, src_h, w)))
    };
    let mut next = smaller(&img, widths.pop());
    let original = encode_with_webp(kind, img)?;
    let mut variants = Vec::with_capacity(VARIANT_WIDTHS.len());
    while let Some(img) = next {
        next = smaller(&img, widths.pop());
        variants.push(encode_with_webp(kind, img)?);
    }
    variants.reverse();
    Ok(Processed { original, variants })
}

enum Read {
    Still(DynamicImage),
    /// Every frame, and the canvas size.
    Animated(Vec<Frame>, u32, u32),
}

fn large_jpeg<'a>(
    kind: Kind,
    data: &'a [u8],
    limits: &Limits,
) -> Result<Option<large::Large<'a>>, PictureError> {
    match kind {
        Kind::Jpeg => large::large(data, limits),
        _ => Ok(None),
    }
}

fn decode(kind: Kind, data: &[u8], limits: &Limits) -> Result<Read, PictureError> {
    if let Some(large) = large_jpeg(kind, data, limits)? {
        return Ok(Read::Still(large.read()?));
    }
    let cur = Cursor::new(data);
    let img = match kind {
        Kind::Jpeg => read(JpegDecoder::new(cur).map_err(bad)?, limits)?,
        Kind::Png => read(png_decoder(cur, limits)?, limits)?,
        Kind::Webp => {
            let d = WebPDecoder::new(cur).map_err(bad)?;
            if d.has_animation() {
                return Err(PictureError::Invalid("animated WebP is not supported"));
            }
            read(d, limits)?
        }
        Kind::Gif => return read_gif(cur, limits),
    };
    Ok(Read::Still(img))
}

fn bad(e: ImageError) -> PictureError {
    match e {
        ImageError::Limits(_) => PictureError::TooManyPixels,
        ImageError::Unsupported(_) => PictureError::Invalid("unsupported image encoding"),
        _ => PictureError::Invalid("the image is corrupt"),
    }
}

fn bad_jpeg() -> PictureError {
    PictureError::Invalid("the image is corrupt")
}

/// Reject on header dimensions before any pixel is decoded.
fn check_dims(w: u32, h: u32, limits: &Limits) -> Result<(), PictureError> {
    if w == 0 || h == 0 {
        return Err(PictureError::Invalid("the image is empty"));
    }
    if w > limits.max_dimension
        || h > limits.max_dimension
        || u64::from(w) * u64::from(h) > limits.max_pixels
    {
        return Err(PictureError::TooManyPixels);
    }
    Ok(())
}

fn image_limits(limits: &Limits) -> image::Limits {
    let mut l = image::Limits::default();
    l.max_image_width = Some(limits.max_dimension);
    l.max_image_height = Some(limits.max_dimension);
    l.max_alloc = Some(limits.max_alloc);
    l
}

/// Cap for what the png crate itself allocates: ancillary chunks (iCCP, text)
/// and its row buffers. The pixel buffer is allocated by `image` and checked
/// against `max_alloc` separately, so this can be much smaller than the 256 MiB
/// pixel budget. An upload is at most 10 MiB, so 32 MiB still leaves room for
/// large text chunks while bounding an iCCP bomb.
const PNG_DECODER_MAX_ALLOC: u64 = 32 * 1024 * 1024;

/// `PngDecoder::new` has no limits, and it inflates ancillary chunks (an iCCP
/// profile) while reading the header. Cap those allocations from the start;
/// dimensions are still checked by [`check_dims`] so its errors stay the same.
fn png_decoder<'a>(
    cur: Cursor<&'a [u8]>,
    limits: &Limits,
) -> Result<image::codecs::png::PngDecoder<Cursor<&'a [u8]>>, PictureError> {
    let mut l = image::Limits::no_limits();
    // Ancillary chunks (iCCP, text) only: the pixel buffer is allocated by `image`.
    l.max_alloc = Some(limits.max_alloc.min(PNG_DECODER_MAX_ALLOC));
    image::codecs::png::PngDecoder::with_limits(cur, l).map_err(bad)
}

fn read<D: ImageDecoder>(mut d: D, limits: &Limits) -> Result<DynamicImage, PictureError> {
    let (w, h) = d.dimensions();
    check_dims(w, h, limits)?;
    d.set_limits(image_limits(limits)).map_err(bad)?;
    // Bake the EXIF rotation into the pixels before the tag is thrown away.
    let orientation = d.orientation().unwrap_or(Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(d).map_err(bad)?;
    img.apply_orientation(orientation);
    Ok(eight_bits(img))
}

/// No file is written with more than 8 bits, so nothing larger is kept.
fn eight_bits(img: DynamicImage) -> DynamicImage {
    use image::ColorType::{La16, La8, Rgb8, Rgba8, L16, L8};
    match img.color() {
        L8 | La8 | Rgb8 | Rgba8 => img,
        L16 => img.into_luma8().into(),
        La16 => img.into_luma_alpha8().into(),
        color if color.has_alpha() => img.into_rgba8().into(),
        _ => img.into_rgb8().into(),
    }
}

fn read_gif(cur: Cursor<&[u8]>, limits: &Limits) -> Result<Read, PictureError> {
    gif_frame_count(cur.get_ref(), limits.max_gif_frames)?;
    let mut d = GifDecoder::new(cur).map_err(bad)?;
    let (w, h) = d.dimensions();
    check_dims(w, h, limits)?;
    d.set_limits(image_limits(limits)).map_err(bad)?;
    let per_frame = u64::from(w) * u64::from(h);
    let mut frames: Vec<Frame> = Vec::new();
    for frame in d.into_frames() {
        // Check before decoding the next frame, so a long GIF stops early.
        if frames.len() >= limits.max_gif_frames
            || per_frame * (frames.len() as u64 + 1) > limits.max_pixels
        {
            return Err(PictureError::TooManyPixels);
        }
        frames.push(frame.map_err(bad)?);
    }
    match frames.len() {
        0 => Err(PictureError::Invalid("the image has no frames")),
        1 => {
            let only = frames.remove(0);
            Ok(Read::Still(DynamicImage::ImageRgba8(only.into_buffer())))
        }
        _ => Ok(Read::Animated(frames, w, h)),
    }
}

/// The pixels as RGB, not copied when they are that already.
fn rgb(img: &DynamicImage) -> Cow<'_, [u8]> {
    match img {
        DynamicImage::ImageRgb8(rgb) => Cow::Borrowed(rgb.as_raw()),
        other => Cow::Owned(other.to_rgb8().into_raw()),
    }
}

fn rgba(img: &DynamicImage) -> Cow<'_, [u8]> {
    match img {
        DynamicImage::ImageRgba8(rgba) => Cow::Borrowed(rgba.as_raw()),
        other => Cow::Owned(other.to_rgba8().into_raw()),
    }
}

/// One picture as a file of this kind, without a WebP version.
pub fn encode(kind: Kind, img: &DynamicImage) -> Result<Encoded, PictureError> {
    let (width, height) = (img.width(), img.height());
    let mut out = Vec::new();
    let fail = |_| PictureError::Internal;
    match kind {
        Kind::Jpeg => {
            JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY)
                .write_image(&rgb(img), width, height, ExtendedColorType::Rgb8)
                .map_err(fail)?;
        }
        Kind::Png => {
            out = if img.color().has_alpha() {
                encode_png(&rgba(img), width, height, ColorType::Rgba)?
            } else {
                encode_png(&rgb(img), width, height, ColorType::Rgb)?
            };
        }
        Kind::Webp => {
            if img.color().has_alpha() {
                WebPEncoder::new_lossless(&mut out)
                    .write_image(&rgba(img), width, height, ExtendedColorType::Rgba8)
                    .map_err(fail)?;
            } else {
                WebPEncoder::new_lossless(&mut out)
                    .write_image(&rgb(img), width, height, ExtendedColorType::Rgb8)
                    .map_err(fail)?;
            }
        }
        Kind::Gif => {
            let mut enc = GifEncoder::new_with_speed(&mut out, 10);
            enc.encode_frame(Frame::new(img.to_rgba8())).map_err(fail)?;
        }
    }
    Ok(Encoded {
        bytes: out,
        width,
        height,
        webp: None,
    })
}

/// Try a stronger lossless compressor and keep the fast encoding as a size
/// ceiling. Both encoders use the same sanitized pixels.
fn encode_png(
    pixels: &[u8],
    width: u32,
    height: u32,
    color: ColorType,
) -> Result<Vec<u8>, PictureError> {
    let write = |how, most| write_png(pixels, (width, height), color, how, most);
    // What cannot be compressed gets longer by it. As it is, each row has one
    // byte more, each block five, and the rest of the file 63.
    let rows = pixels.len() + height as usize;
    let as_it_is = rows + (rows / 32_768 + 1) * 5 + 63;
    let fast = match write(Compression::Fast, as_it_is)? {
        Some(fast) => fast,
        None => write(Compression::NoCompression, usize::MAX)?.ok_or(PictureError::Internal)?,
    };
    // Bound the additional CPU of the optional pass.
    if u64::from(width) * u64::from(height) > 4_000_000 || fast.len() > 4 * 1024 * 1024 {
        return Ok(fast);
    }
    Ok(write(Compression::Balanced, fast.len() - 1)?.unwrap_or(fast))
}

/// `None` as soon as it gets longer than `most`. It goes into the file while it
/// is made, since the encoder would hold all of it a second time.
fn write_png(
    pixels: &[u8],
    (width, height): (u32, u32),
    color: ColorType,
    how: Compression,
    most: usize,
) -> Result<Option<Vec<u8>>, PictureError> {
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
        _ if out.exceeded => Ok(None),
        Ok(()) => {
            // It stays while the other sizes are made.
            out.bytes.shrink_to_fit();
            Ok(Some(out.bytes))
        }
        Err(_) => Err(PictureError::Internal),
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

fn encode_gif_frames(frames: Vec<Frame>, width: u32, height: u32) -> Result<Encoded, PictureError> {
    let mut out = Vec::new();
    {
        let mut enc = GifEncoder::new_with_speed(&mut out, 10);
        enc.set_repeat(Repeat::Infinite)
            .map_err(|_| PictureError::Internal)?;
        enc.encode_frames(frames)
            .map_err(|_| PictureError::Internal)?;
    }
    Ok(Encoded {
        bytes: out,
        width,
        height,
        webp: None,
    })
}

pub fn encode_webp(kind: Kind, img: DynamicImage) -> Option<Vec<u8>> {
    let (width, height) = (img.width(), img.height());
    if kind == Kind::Png {
        let lossless = encode(Kind::Webp, &img).ok()?.bytes;
        // Drawings, logos and screenshots shrink to far less than a byte per
        // pixel and must stay sharp. What does not is a photo saved as PNG.
        let photo = lossless.len() as u64 >= u64::from(width) * u64::from(height);
        if img.color().has_alpha() || !photo {
            return Some(lossless);
        }
    }
    let [y, u, v] = yuv420(width as usize, &rgb(&img));
    // The encoder needs three times this much, and the image no longer.
    drop(img);
    let config = webp_lossy::Config::new(WEBP_QUALITY).with_method(WEBP_METHOD);
    webp_lossy::Encoder::new(config)
        .encode_yuv420(width, height, &y, &u, &v)
        .ok()
}

/// Brightness of every pixel, and colour of every square of four: Rec. 601 in
/// the range from 16 on, as decoders of WebP expect it. At an odd edge the last
/// pixels count twice.
fn yuv420(width: usize, rgb: &[u8]) -> [Vec<u8>; 3] {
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

fn encode_with_webp(kind: Kind, img: DynamicImage) -> Result<Encoded, PictureError> {
    let mut encoded = encode(kind, &img)?;
    if matches!(kind, Kind::Jpeg | Kind::Png) {
        encoded.webp = encode_webp(kind, img).filter(|webp| webp.len() < encoded.bytes.len());
    }
    Ok(encoded)
}

/// Height for `width` at the source's aspect ratio, at least 1.
pub fn scaled_height(src_w: u32, src_h: u32, width: u32) -> u32 {
    let h = (u64::from(src_h) * u64::from(width) + u64::from(src_w) / 2) / u64::from(src_w);
    u32::try_from(h).unwrap_or(u32::MAX).max(1)
}

/// The variant widths that apply to a source this wide: strictly narrower
/// than the source, so nothing is ever upscaled (or duplicated). Ascending.
pub fn widths_for(src_w: u32) -> Vec<u32> {
    VARIANT_WIDTHS
        .iter()
        .copied()
        .filter(|w| *w < src_w)
        .collect()
}
