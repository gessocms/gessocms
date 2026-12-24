//! Raster pipeline: size-checked decode, EXIF orientation, metadata-free
//! re-encode and resized variants.
//!
//! Everything here is CPU-bound and synchronous; callers run it inside
//! `spawn_blocking` behind a semaphore. Nothing from the input file survives
//! except pixels: every output is produced by our own encoders, so EXIF, GPS,
//! XMP, ICC and text chunks are gone.

use super::shrink::shrink;
use super::sniff::Kind;
use super::{Limits, MediaError, VARIANT_WIDTHS};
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

const JPEG_QUALITY: u8 = 85;
/// Looks like the JPEG at [`JPEG_QUALITY`] at well under half its size.
const WEBP_QUALITY: f32 = 80.0;
/// Speed against size, 0 to 6. Measured on photos at the three sizes, 2 takes
/// twice as long as 1 for files that are 5% smaller and look the same. An
/// import of a few thousand pictures spends nearly all its time here.
const WEBP_METHOD: u8 = 1;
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
/// Applies the same limits as [`process`], before any pixel is read.
pub fn pixels(kind: Kind, data: &[u8], limits: &Limits) -> Result<u64, MediaError> {
    let cur = Cursor::new(data);
    let (w, h) = match kind {
        Kind::Jpeg => JpegDecoder::new(cur).map_err(bad)?.dimensions(),
        Kind::Png => png_decoder(cur, limits)?.dimensions(),
        Kind::Webp => WebPDecoder::new(cur).map_err(bad)?.dimensions(),
        Kind::Gif => GifDecoder::new(cur).map_err(bad)?.dimensions(),
        _ => return Err(MediaError::Internal),
    };
    check_dims(w, h, limits)?;
    let frames = if kind == Kind::Gif {
        gif_frame_count(data, limits.max_gif_frames)?
    } else {
        1
    };
    let total = u64::from(w) * u64::from(h) * frames as u64;
    if frames > limits.max_gif_frames || total > limits.max_pixels {
        return Err(MediaError::TooManyPixels);
    }
    Ok(total)
}

/// Image blocks in a GIF, stopping early once `cap` is passed. Fails when no
/// frame is found or a frame lies outside the canvas (the decoder allocates a
/// frame at its own size, not the canvas size). A truncated or odd file just
/// ends the count; the decoder has the final say.
fn gif_frame_count(data: &[u8], cap: usize) -> Result<usize, MediaError> {
    let u16_at = |i: usize| -> Option<u32> {
        Some(u32::from(u16::from_le_bytes([
            *data.get(i)?,
            *data.get(i + 1)?,
        ])))
    };
    let no_frames = MediaError::Invalid("the image has no frames");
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
                    return Err(MediaError::Invalid("a GIF frame is larger than the image"));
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
pub fn process<'a>(
    kind: Kind,
    data: impl Into<Cow<'a, [u8]>>,
    limits: &Limits,
) -> Result<Processed, MediaError> {
    let data = data.into();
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

fn decode(kind: Kind, data: &[u8], limits: &Limits) -> Result<Read, MediaError> {
    let cur = Cursor::new(data);
    let img = match kind {
        Kind::Jpeg => read(JpegDecoder::new(cur).map_err(bad)?, limits)?,
        Kind::Png => read(png_decoder(cur, limits)?, limits)?,
        Kind::Webp => {
            let d = WebPDecoder::new(cur).map_err(bad)?;
            if d.has_animation() {
                return Err(MediaError::Invalid("animated WebP is not supported"));
            }
            read(d, limits)?
        }
        Kind::Gif => return read_gif(cur, limits),
        _ => return Err(MediaError::Internal),
    };
    Ok(Read::Still(img))
}

fn bad(e: ImageError) -> MediaError {
    match e {
        ImageError::Limits(_) => MediaError::TooManyPixels,
        ImageError::Unsupported(_) => MediaError::Invalid("unsupported image encoding"),
        _ => MediaError::Invalid("the image is corrupt"),
    }
}

/// Reject on header dimensions before any pixel is decoded.
fn check_dims(w: u32, h: u32, limits: &Limits) -> Result<(), MediaError> {
    if w == 0 || h == 0 {
        return Err(MediaError::Invalid("the image is empty"));
    }
    if w > limits.max_dimension
        || h > limits.max_dimension
        || u64::from(w) * u64::from(h) > limits.max_pixels
    {
        return Err(MediaError::TooManyPixels);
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
) -> Result<image::codecs::png::PngDecoder<Cursor<&'a [u8]>>, MediaError> {
    let mut l = image::Limits::no_limits();
    // Ancillary chunks (iCCP, text) only: the pixel buffer is allocated by `image`.
    l.max_alloc = Some(limits.max_alloc.min(PNG_DECODER_MAX_ALLOC));
    image::codecs::png::PngDecoder::with_limits(cur, l).map_err(bad)
}

fn read<D: ImageDecoder>(mut d: D, limits: &Limits) -> Result<DynamicImage, MediaError> {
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

fn read_gif(cur: Cursor<&[u8]>, limits: &Limits) -> Result<Read, MediaError> {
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
            return Err(MediaError::TooManyPixels);
        }
        frames.push(frame.map_err(bad)?);
    }
    match frames.len() {
        0 => Err(MediaError::Invalid("the image has no frames")),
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

fn encode(kind: Kind, img: &DynamicImage) -> Result<Encoded, MediaError> {
    let (width, height) = (img.width(), img.height());
    let mut out = Vec::new();
    let fail = |_| MediaError::Internal;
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
        _ => return Err(MediaError::Internal),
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
) -> Result<Vec<u8>, MediaError> {
    let write = |how, most| write_png(pixels, (width, height), color, how, most);
    // What cannot be compressed gets longer by it. As it is, each row has one
    // byte more, each block five, and the rest of the file 63.
    let rows = pixels.len() + height as usize;
    let as_it_is = rows + (rows / 32_768 + 1) * 5 + 63;
    let fast = match write(Compression::Fast, as_it_is)? {
        Some(fast) => fast,
        None => write(Compression::NoCompression, usize::MAX)?.ok_or(MediaError::Internal)?,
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
) -> Result<Option<Vec<u8>>, MediaError> {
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
        Err(_) => Err(MediaError::Internal),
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

fn encode_gif_frames(frames: Vec<Frame>, width: u32, height: u32) -> Result<Encoded, MediaError> {
    let mut out = Vec::new();
    {
        let mut enc = GifEncoder::new_with_speed(&mut out, 10);
        enc.set_repeat(Repeat::Infinite)
            .map_err(|_| MediaError::Internal)?;
        enc.encode_frames(frames)
            .map_err(|_| MediaError::Internal)?;
    }
    Ok(Encoded {
        bytes: out,
        width,
        height,
        webp: None,
    })
}

fn encode_webp(kind: Kind, img: DynamicImage) -> Option<Vec<u8>> {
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

fn encode_with_webp(kind: Kind, img: DynamicImage) -> Result<Encoded, MediaError> {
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

#[cfg(test)]
pub(crate) mod testkit {
    use super::*;

    pub fn gradient(w: u32, h: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8])
        }))
    }

    pub fn encode_as(kind: Kind, img: &DynamicImage) -> Vec<u8> {
        encode(kind, img).unwrap().bytes
    }

    pub fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in data {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    /// A tiny valid PNG whose IHDR claims `w` x `h` pixels (CRC fixed up, so
    /// only the dimension limit can reject it).
    pub fn png_claiming(w: u32, h: u32) -> Vec<u8> {
        let mut png = encode_as(Kind::Png, &gradient(2, 2));
        png[16..20].copy_from_slice(&w.to_be_bytes());
        png[20..24].copy_from_slice(&h.to_be_bytes());
        let crc = crc32(&png[12..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        png
    }

    pub fn limits() -> Limits {
        Limits {
            max_bytes: 10 * 1024 * 1024,
            max_document_bytes: 0,
            max_av_bytes: 0,
            max_dimension: 8192,
            max_pixels: 24_000_000,
            max_gif_frames: 100,
            max_alloc: 256 * 1024 * 1024,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::memtest;
    use super::testkit::*;
    use super::*;
    use image::codecs::png::PngEncoder;
    use image::imageops::FilterType::Triangle;

    #[test]
    fn optimized_png_is_smaller_and_preserves_pixels_at_every_size() {
        let source = gradient(900, 450).to_rgba8();
        let baseline = |pixels: &image::RgbaImage| {
            let mut bytes = Vec::new();
            PngEncoder::new(&mut bytes)
                .write_image(
                    pixels.as_raw(),
                    pixels.width(),
                    pixels.height(),
                    ExtendedColorType::Rgba8,
                )
                .unwrap();
            bytes
        };
        let src = baseline(&source);
        let result = process(Kind::Png, &src, &limits()).unwrap();
        let resized = DynamicImage::ImageRgba8(source.clone()).resize_exact(480, 240, Triangle);
        for (encoded, expected) in [
            (&result.original, source),
            (&result.variants[0], resized.into_rgba8()),
        ] {
            assert!(encoded.bytes.len() < baseline(&expected).len());
            let decoded = image::load_from_memory(&encoded.bytes)
                .unwrap()
                .into_rgba8();
            assert_eq!(decoded, expected);
        }
    }

    #[test]
    fn tiny_png_can_keep_its_fast_encoding_without_variants() {
        let source = gradient(1, 1).to_rgb8();
        let mut fast = Vec::new();
        PngEncoder::new(&mut fast)
            .write_image(source.as_raw(), 1, 1, ExtendedColorType::Rgb8)
            .unwrap();
        let result = process(Kind::Png, &fast, &limits()).unwrap();
        assert!(result.variants.is_empty());
        assert!(result.original.bytes.len() <= fast.len());
        let decoded = image::load_from_memory(&result.original.bytes)
            .unwrap()
            .into_rgb8();
        assert_eq!(decoded, source);
    }

    #[test]
    fn variants_never_upscale_and_keep_the_aspect_ratio() {
        let img = gradient(2000, 1000);
        let src = encode_as(Kind::Png, &img);
        let p = process(Kind::Png, &src, &limits()).unwrap();
        assert_eq!((p.original.width, p.original.height), (2000, 1000));
        let dims: Vec<_> = p.variants.iter().map(|v| (v.width, v.height)).collect();
        assert_eq!(dims, [(480, 240), (960, 480), (1600, 800)]);
        // The encoded bytes really have those dimensions.
        for v in &p.variants {
            let decoded = image::load_from_memory(&v.bytes).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (v.width, v.height));
        }
        if let Some(webp) = &p.original.webp {
            assert!(webp.len() < p.original.bytes.len());
            assert_eq!(super::super::sniff::sniff(webp), Some(Kind::Webp));
        }
        for v in &p.variants {
            if let Some(webp) = &v.webp {
                assert!(
                    webp.len() < v.bytes.len(),
                    "kept WebP must beat the PNG fallback"
                );
                assert_eq!(super::super::sniff::sniff(webp), Some(Kind::Webp));
                let decoded = image::load_from_memory(webp).unwrap();
                assert_eq!((decoded.width(), decoded.height()), (v.width, v.height));
            }
        }
    }

    /// Detail everywhere, as in a photo.
    fn photo(w: u32, h: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| {
            let wave = ((x as f32 / 23.0).sin() + (y as f32 / 17.0).cos()) * 50.0 + 120.0;
            let grain = (x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503)) >> 7 & 31;
            let v = wave as u8 + grain as u8;
            image::Rgb([v, v / 2 + 40, 255 - v])
        }))
    }

    /// Mean difference per channel between an image and its encoded form.
    fn mean_error(img: &DynamicImage, encoded: &[u8]) -> f64 {
        let decoded = image::load_from_memory(encoded).unwrap().to_rgb8();
        let img = img.to_rgb8();
        assert_eq!(decoded.dimensions(), img.dimensions());
        let sum: u64 = decoded
            .as_raw()
            .iter()
            .zip(img.as_raw())
            .map(|(a, b)| u64::from(a.abs_diff(*b)))
            .sum();
        sum as f64 / img.as_raw().len() as f64
    }

    #[test]
    fn photos_get_a_much_smaller_webp_at_every_size() {
        let img = photo(1800, 900);
        for kind in [Kind::Jpeg, Kind::Png] {
            let p = process(kind, encode_as(kind, &img), &limits()).unwrap();
            for v in std::iter::once(&p.original).chain(&p.variants) {
                let webp = v.webp.as_ref().expect("a photo always gains");
                assert_eq!(super::super::sniff::sniff(webp), Some(Kind::Webp));
                assert!(
                    webp.len() * 10 < v.bytes.len() * 9,
                    "{kind:?} {}: {} against {}",
                    v.width,
                    webp.len(),
                    v.bytes.len()
                );
                let shown = image::load_from_memory(&v.bytes).unwrap();
                assert!(mean_error(&shown, webp) < 9.0);
            }
        }
    }

    #[test]
    fn a_webp_is_the_one_the_encoder_makes_of_the_same_pixels() {
        for (w, h) in [(64, 48), (65, 48), (64, 47), (33, 17), (1, 1)] {
            let img = photo(w, h).into_rgb8();
            let config = webp_lossy::Config::new(WEBP_QUALITY).with_method(WEBP_METHOD);
            let theirs = webp_lossy::Encoder::new(config).encode_rgb(w, h, &img);
            assert_eq!(encode_webp(Kind::Jpeg, img.into()), theirs.ok(), "{w}x{h}");
        }
    }

    /// Detail of so many bits in each sample, over a wave. With transparency, a
    /// part is cut out, and with all eight bits it is nothing but noise.
    fn grain((w, h): (u32, u32), bits: u32, transparent: bool) -> DynamicImage {
        let mut n = 1u32;
        let mut noise = || {
            n ^= n << 13;
            n ^= n >> 17;
            n ^= n << 5;
            (n >> 8) as u8 & ((1u16 << bits) - 1) as u8
        };
        let mut raw = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let wave = ((x / 9 + y / 7) % 160) as u8;
                raw.extend([(); 3].map(|()| wave.wrapping_add(noise())));
                raw.push(if bits == 8 {
                    noise()
                } else {
                    u8::from(x > w / 5) * 255
                });
            }
        }
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_raw(w, h, raw).unwrap());
        match transparent {
            true => img,
            false => img.into_rgb8().into(),
        }
    }

    /// The server lets pictures in side by side by what this says they take.
    #[test]
    fn a_picture_takes_no_more_than_is_reserved_for_it() {
        // Just wider than the largest variant, which is held beside it.
        let size = (1610, 620);
        for (kind, bits, transparent) in [
            (Kind::Jpeg, 0, false),
            (Kind::Jpeg, 8, false),
            (Kind::Png, 0, true),
            (Kind::Png, 5, false),
            (Kind::Png, 5, true),
            (Kind::Png, 8, true),
            (Kind::Webp, 0, true),
            (Kind::Webp, 8, true),
            (Kind::Gif, 5, true),
        ] {
            let data = encode_as(kind, &grain(size, bits, transparent));
            let pixels = pixels(kind, &data, &limits()).unwrap();
            let cost = u64::from(super::super::decode_cost(pixels, data.len() as u64)) << 20;
            let (_, peak) = memtest::thread_peak_of(|| process(kind, &data, &limits()).unwrap());
            let each = |bytes: u64| bytes as f64 / pixels as f64;
            println!(
                "{kind:?} {bits} bits: {:.1} of {:.1} bytes per pixel",
                each(peak as u64),
                each(cost)
            );
            assert!(peak as u64 <= cost, "{kind:?} {bits} bits");
        }
    }

    #[test]
    fn a_photo_takes_little_more_than_its_pixels_and_the_encoder() {
        let (w, h) = (2400, 1600);
        for (kind, most) in [(Kind::Jpeg, 11.0), (Kind::Png, 13.5)] {
            let data = encode_as(kind, &photo(w, h));
            let peak = memtest::thread_peak_of(|| process(kind, &data, &limits()).unwrap()).1;
            let per_pixel = peak as f64 / f64::from(w * h);
            println!("{kind:?}: {per_pixel:.2} bytes per pixel");
            assert!(per_pixel < most, "{kind:?}: {per_pixel}");
        }
    }

    #[test]
    fn graphics_and_transparency_stay_exact_in_webp() {
        let logo = DynamicImage::ImageRgba8(image::RgbaImage::from_fn(600, 300, |x, y| {
            let on = (x / 40 + y / 30) % 2 == 0;
            image::Rgba([200, 30, if on { 90 } else { 10 }, if on { 255 } else { 0 }])
        }));
        let flat = DynamicImage::ImageRgb8(logo.to_rgb8());
        for img in [logo, flat] {
            let p = process(Kind::Png, encode_as(Kind::Png, &img), &limits()).unwrap();
            let webp = p.original.webp.as_ref().unwrap();
            let decoded = image::load_from_memory(webp).unwrap();
            assert_eq!(decoded.to_rgba8(), img.to_rgba8());
        }
    }

    #[test]
    fn a_webp_that_is_not_smaller_is_dropped() {
        let p = process(
            Kind::Jpeg,
            encode_as(Kind::Jpeg, &gradient(1000, 500)),
            &limits(),
        )
        .unwrap();
        for v in std::iter::once(&p.original).chain(&p.variants) {
            assert!(v.webp.as_ref().is_none_or(|w| w.len() < v.bytes.len()));
        }
        let native = encode_as(Kind::Webp, &gradient(700, 300));
        let p = process(Kind::Webp, &native, &limits()).unwrap();
        assert!(p.original.webp.is_none() && p.variants[0].webp.is_none());
    }

    #[test]
    fn small_images_get_only_the_variants_that_shrink_them() {
        let widths = |w| process_widths(w);
        assert_eq!(widths(300), Vec::<u32>::new());
        assert_eq!(
            widths(480),
            Vec::<u32>::new(),
            "equal width is not a variant"
        );
        assert_eq!(widths(481), vec![480]);
        assert_eq!(widths(1000), vec![480, 960]);
        assert_eq!(widths(1601), vec![480, 960, 1600]);
    }

    fn process_widths(w: u32) -> Vec<u32> {
        let src = encode_as(Kind::Png, &gradient(w, 4));
        let p = process(Kind::Png, &src, &limits()).unwrap();
        p.variants.iter().map(|v| v.width).collect()
    }

    #[test]
    fn extreme_aspect_ratios_keep_at_least_one_pixel_of_height() {
        let src = encode_as(Kind::Png, &gradient(4000, 2));
        let p = process(Kind::Png, &src, &limits()).unwrap();
        assert_eq!(p.variants[0].height, 1);
        assert_eq!(scaled_height(1000, 333, 480), 160);
    }

    #[test]
    fn every_format_round_trips_through_reencode() {
        for kind in [Kind::Jpeg, Kind::Png, Kind::Webp, Kind::Gif] {
            let src = encode_as(kind, &gradient(700, 300));
            let p = process(kind, &src, &limits()).unwrap();
            assert_eq!(
                (p.original.width, p.original.height),
                (700, 300),
                "{kind:?}"
            );
            assert_eq!(p.variants.len(), 1, "{kind:?}");
            assert_eq!(super::super::sniff::sniff(&p.original.bytes), Some(kind));
        }
    }

    #[test]
    fn pixel_bomb_is_rejected_from_the_header_alone() {
        // A tiny PNG whose header claims 60000 x 60000: must fail without decoding.
        let err = process(Kind::Png, png_claiming(60_000, 60_000), &limits()).unwrap_err();
        assert_eq!(err, MediaError::TooManyPixels);
        // Within the side limit but over the pixel budget.
        let err = process(Kind::Png, png_claiming(8000, 8000), &limits()).unwrap_err();
        assert_eq!(err, MediaError::TooManyPixels);
    }

    #[test]
    fn pixel_count_limit_applies_even_within_the_dimension_limit() {
        let tight = Limits {
            max_pixels: 10_000,
            ..limits()
        };
        let src = encode_as(Kind::Png, &gradient(200, 200));
        assert_eq!(
            process(Kind::Png, &src, &tight).unwrap_err(),
            MediaError::TooManyPixels
        );
        let ok = encode_as(Kind::Png, &gradient(100, 100));
        assert!(process(Kind::Png, &ok, &tight).is_ok());
    }

    #[test]
    fn corrupt_and_truncated_files_are_invalid_not_panics() {
        let good = encode_as(Kind::Jpeg, &gradient(64, 64));
        for cut in [4, 20, good.len() / 2] {
            assert!(process(Kind::Jpeg, &good[..cut], &limits()).is_err());
        }
        assert!(process(Kind::Png, b"\x89PNG\r\n\x1a\nnonsense", &limits()).is_err());
        assert!(process(Kind::Gif, b"GIF89a", &limits()).is_err());
        assert!(process(Kind::Webp, b"RIFF\x04\0\0\0WEBP", &limits()).is_err());
    }

    #[test]
    fn animated_gifs_keep_their_frames_up_to_the_cap() {
        let frames = |n: usize| -> Vec<u8> {
            let mut out = Vec::new();
            {
                let mut enc = GifEncoder::new_with_speed(&mut out, 30);
                enc.set_repeat(Repeat::Infinite).unwrap();
                for i in 0..n {
                    let buf = image::RgbaImage::from_pixel(
                        8,
                        8,
                        image::Rgba([(i * 20) as u8, 0, 0, 255]),
                    );
                    enc.encode_frame(Frame::new(buf)).unwrap();
                }
            }
            out
        };
        let p = process(Kind::Gif, frames(5), &limits()).unwrap();
        let n = GifDecoder::new(Cursor::new(&p.original.bytes[..]))
            .unwrap()
            .into_frames()
            .count();
        assert_eq!(n, 5);
        let capped = Limits {
            max_gif_frames: 4,
            ..limits()
        };
        assert_eq!(
            process(Kind::Gif, frames(5), &capped).unwrap_err(),
            MediaError::TooManyPixels
        );
        // Total pixels across frames count against the pixel budget.
        let budget = Limits {
            max_pixels: 64 * 3,
            ..limits()
        };
        assert!(process(Kind::Gif, frames(5), &budget).is_err());
    }

    #[test]
    fn animated_gifs_get_no_variants_and_keep_every_frame() {
        let mut out = Vec::new();
        {
            let mut enc = GifEncoder::new_with_speed(&mut out, 30);
            enc.set_repeat(Repeat::Infinite).unwrap();
            for i in 0..2u8 {
                let buf = image::RgbaImage::from_pixel(1000, 10, image::Rgba([i * 90, 0, 0, 255]));
                enc.encode_frame(Frame::new(buf)).unwrap();
            }
        }
        let p = process(Kind::Gif, &out, &limits()).unwrap();
        assert!(p.variants.is_empty(), "a still variant would freeze it");
        assert_eq!((p.original.width, p.original.height), (1000, 10));
        let n = GifDecoder::new(Cursor::new(&p.original.bytes[..]))
            .unwrap()
            .into_frames()
            .count();
        assert_eq!(n, 2);
        // A single-frame GIF still gets its variants.
        let still = encode_as(Kind::Gif, &gradient(1000, 10));
        assert_eq!(
            process(Kind::Gif, &still, &limits())
                .unwrap()
                .variants
                .len(),
            2
        );
    }

    #[test]
    fn gif_frames_larger_than_the_canvas_are_rejected() {
        // Frames 2000x2000, logical screen patched down to 1x1.
        let mut out = Vec::new();
        {
            let mut enc = GifEncoder::new_with_speed(&mut out, 30);
            for _ in 0..3 {
                let px = image::Rgba([9, 9, 9, 255]);
                enc.encode_frame(Frame::new(image::RgbaImage::from_pixel(2000, 2000, px)))
                    .unwrap();
            }
        }
        out[6..10].copy_from_slice(&[1, 0, 1, 0]);
        let tight = Limits {
            max_pixels: 1_000_000,
            ..limits()
        };
        assert!(pixels(Kind::Gif, &out, &tight).is_err());
        assert!(process(Kind::Gif, &out, &tight).is_err());
    }

    /// A valid 2x2 PNG plus an iCCP chunk that inflates to `inflated` bytes.
    fn png_with_icc_bomb(inflated: usize) -> Vec<u8> {
        use std::io::Write;
        let png = encode_as(Kind::Png, &gradient(2, 2));
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        let zeros = vec![0u8; 1 << 20];
        for _ in 0..inflated / zeros.len() {
            z.write_all(&zeros).unwrap();
        }
        let mut data = b"iCCP".to_vec();
        data.extend_from_slice(b"bomb\0\0");
        data.extend_from_slice(&z.finish().unwrap());
        let mut chunk = u32::try_from(data.len() - 4)
            .unwrap()
            .to_be_bytes()
            .to_vec();
        chunk.extend_from_slice(&data);
        chunk.extend_from_slice(&crc32(&data).to_be_bytes());
        // iCCP must come before IDAT: right after the 8-byte signature + IHDR.
        let mut out = png[..33].to_vec();
        out.extend_from_slice(&chunk);
        out.extend_from_slice(&png[33..]);
        out
    }

    #[test]
    fn png_icc_profile_bombs_respect_the_alloc_limit() {
        use crate::media::memtest::thread_peak_of;
        // 64 MiB of profile from a ~64 KiB file, against the real limits. The
        // png crate drops an over-budget profile and keeps going, so the check
        // is on memory: the 32 MiB PNG decoder cap keeps the peak near 33 MiB
        // instead of the ~264 MiB it reached with the 256 MiB pixel budget.
        let src = png_with_icc_bomb(64 << 20);
        assert!(src.len() < 200 * 1024);
        let real = limits();
        assert_eq!(real.max_alloc, 256 << 20);
        let (count, peak) = thread_peak_of(|| pixels(Kind::Png, &src, &real));
        assert_eq!(count.unwrap(), 4);
        assert!(peak < 40 << 20, "header probe allocated {peak} bytes");
        let (out, peak) = thread_peak_of(|| process(Kind::Png, &src, &real));
        assert!(out.is_ok());
        assert!(peak < 40 << 20, "decode allocated {peak} bytes");

        // A profile under the cap is still accepted (and dropped on re-encode).
        let ok = png_with_icc_bomb(8 << 20);
        assert_eq!(pixels(Kind::Png, &ok, &real).unwrap(), 4);
        assert!(process(Kind::Png, &ok, &real).is_ok());
        // A smaller caller limit still bounds memory.
        let tight = Limits {
            max_alloc: 4 << 20,
            ..real
        };
        let (_, peak) = thread_peak_of(|| process(Kind::Png, &ok, &tight));
        assert!(peak < 12 << 20, "decode allocated {peak} bytes");
    }

    #[test]
    fn pixels_reads_only_the_header_and_counts_gif_frames() {
        let src = encode_as(Kind::Png, &gradient(300, 200));
        assert_eq!(pixels(Kind::Png, &src, &limits()).unwrap(), 60_000);
        let tight = Limits {
            max_pixels: 100,
            ..limits()
        };
        assert_eq!(
            pixels(Kind::Png, &src, &tight).unwrap_err(),
            MediaError::TooManyPixels
        );
        for kind in [Kind::Jpeg, Kind::Webp, Kind::Gif] {
            let src = encode_as(kind, &gradient(64, 32));
            assert_eq!(pixels(kind, &src, &limits()).unwrap(), 2048);
        }
        // Every frame counts, so frame-heavy GIFs reserve what they really use.
        let mut out = Vec::new();
        {
            let mut enc = GifEncoder::new_with_speed(&mut out, 30);
            for i in 0..5u8 {
                let px = image::Rgba([i * 40, 0, 0, 255]);
                enc.encode_frame(Frame::new(image::RgbaImage::from_pixel(8, 8, px)))
                    .unwrap();
            }
        }
        assert_eq!(pixels(Kind::Gif, &out, &limits()).unwrap(), 5 * 64);
        assert_eq!(gif_frame_count(&out, 100), Ok(5));
        assert_eq!(
            gif_frame_count(&out[..out.len() - 40], 100).map(|n| n < 5),
            Ok(true)
        );
        assert!(gif_frame_count(b"GIF89a", 100).is_err());
    }

    /// Minimal EXIF APP1 segment: orientation tag plus a GPS-looking payload.
    fn exif_app1(orientation: u16) -> Vec<u8> {
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"MM\0\x2A\0\0\0\x08");
        tiff.extend_from_slice(&1u16.to_be_bytes());
        tiff.extend_from_slice(&0x0112u16.to_be_bytes());
        tiff.extend_from_slice(&3u16.to_be_bytes());
        tiff.extend_from_slice(&1u32.to_be_bytes());
        tiff.extend_from_slice(&orientation.to_be_bytes());
        tiff.extend_from_slice(&[0, 0]);
        tiff.extend_from_slice(&0u32.to_be_bytes());
        tiff.extend_from_slice(b"GPSLatitude=51.5007N GPSLongitude=0.1246W SecretCamera");
        let mut seg = vec![0xFF, 0xE1];
        let len = u16::try_from(2 + 6 + tiff.len()).unwrap();
        seg.extend_from_slice(&len.to_be_bytes());
        seg.extend_from_slice(b"Exif\0\0");
        seg.extend_from_slice(&tiff);
        seg
    }

    fn with_exif(jpeg: &[u8], orientation: u16) -> Vec<u8> {
        let mut out = jpeg[..2].to_vec(); // SOI
        out.extend_from_slice(&exif_app1(orientation));
        out.extend_from_slice(&jpeg[2..]);
        out
    }

    fn has(hay: &[u8], needle: &[u8]) -> bool {
        hay.windows(needle.len()).any(|w| w == needle)
    }

    #[test]
    fn exif_and_gps_are_gone_from_the_original_and_every_variant() {
        let base = encode_as(Kind::Jpeg, &gradient(1200, 800));
        let src = with_exif(&base, 1);
        assert!(has(&src, b"GPSLatitude"), "fixture must carry the GPS data");
        let p = process(Kind::Jpeg, &src, &limits()).unwrap();
        assert!(!p.variants.is_empty());
        for f in std::iter::once(&p.original).chain(&p.variants) {
            for needle in [
                &b"Exif"[..],
                b"GPSLatitude",
                b"SecretCamera",
                b"MM\0*",
                b"II*\0",
            ] {
                assert!(
                    !has(&f.bytes, needle),
                    "{:?} survived",
                    String::from_utf8_lossy(needle)
                );
            }
            // No APP1 (EXIF/XMP) or APP2 (ICC) marker segments at all.
            assert!(!f
                .bytes
                .windows(2)
                .any(|w| w == [0xFF, 0xE1] || w == [0xFF, 0xE2]));
        }
    }

    #[test]
    fn exif_orientation_is_applied_before_it_is_stripped() {
        // 40x20 landscape tagged "rotate 90 CW" must come out 20x40 and untagged.
        let base = encode_as(Kind::Jpeg, &gradient(40, 20));
        let src = with_exif(&base, 6);
        let p = process(Kind::Jpeg, &src, &limits()).unwrap();
        assert_eq!((p.original.width, p.original.height), (20, 40));
        let out = image::load_from_memory(&p.original.bytes).unwrap();
        assert_eq!((out.width(), out.height()), (20, 40));
        assert!(!has(&p.original.bytes, b"Exif"));
    }

    fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut c = Vec::new();
        c.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        c.extend_from_slice(&body);
        c.extend_from_slice(&crc32(&body).to_be_bytes());
        c
    }

    #[test]
    fn png_text_exif_and_icc_chunks_are_dropped() {
        let base = encode_as(Kind::Png, &gradient(900, 300));
        // Insert metadata chunks right after IHDR (8 sig + 25 IHDR bytes).
        let mut src = base[..33].to_vec();
        src.extend(png_chunk(b"tEXt", b"Comment\0GPSLatitude=51.5N secret"));
        src.extend(png_chunk(b"eXIf", b"MM\0*GPSLongitude"));
        src.extend(png_chunk(
            b"iTXt",
            b"XML:com.adobe.xmp\0\0\0\0\0<x:xmpmeta>secret</x:xmpmeta>",
        ));
        src.extend_from_slice(&base[33..]);
        assert!(has(&src, b"GPSLatitude"));
        let p = process(Kind::Png, &src, &limits()).unwrap();
        for f in std::iter::once(&p.original).chain(&p.variants) {
            for needle in [
                &b"tEXt"[..],
                b"eXIf",
                b"iTXt",
                b"iCCP",
                b"GPSLatitude",
                b"secret",
                b"xmpmeta",
            ] {
                assert!(
                    !has(&f.bytes, needle),
                    "{:?} survived",
                    String::from_utf8_lossy(needle)
                );
            }
        }
    }

    #[test]
    fn png_transparency_survives_and_jpeg_has_none() {
        let rgba = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            600,
            10,
            image::Rgba([1, 2, 3, 77]),
        ));
        let src = encode_as(Kind::Png, &rgba);
        let p = process(Kind::Png, &src, &limits()).unwrap();
        let out = image::load_from_memory(&p.variants[0].bytes)
            .unwrap()
            .to_rgba8();
        assert_eq!(out.get_pixel(0, 0).0[3], 77);
    }
}
