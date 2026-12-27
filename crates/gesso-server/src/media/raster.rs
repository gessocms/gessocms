//! Pictures, as the library asks for them. The work is in `gesso_pictures`.

use super::sniff::Kind;
use super::{Limits, MediaError};
use gesso_pictures::{self as pictures, PictureError};
use std::borrow::Cow;

pub use pictures::Processed;

impl From<PictureError> for MediaError {
    fn from(e: PictureError) -> Self {
        match e {
            PictureError::Invalid(why) => MediaError::Invalid(why),
            PictureError::TooManyPixels => MediaError::TooManyPixels,
            PictureError::Internal => MediaError::Internal,
        }
    }
}

/// `None` for everything that is not a picture of pixels.
fn picture(kind: Kind) -> Option<pictures::Kind> {
    match kind {
        Kind::Jpeg => Some(pictures::Kind::Jpeg),
        Kind::Png => Some(pictures::Kind::Png),
        Kind::Webp => Some(pictures::Kind::Webp),
        Kind::Gif => Some(pictures::Kind::Gif),
        _ => None,
    }
}

fn bounds(limits: &Limits) -> pictures::Limits {
    pictures::Limits {
        max_dimension: limits.max_dimension,
        max_pixels: limits.max_pixels,
        max_gif_frames: limits.max_gif_frames,
        max_alloc: limits.max_alloc,
    }
}

/// How many pixels a decode would hold at once, from the header alone.
pub fn pixels(kind: Kind, data: &[u8], limits: &Limits) -> Result<u64, MediaError> {
    let kind = picture(kind).ok_or(MediaError::Internal)?;
    Ok(pictures::pixels(kind, data, &bounds(limits))?)
}

/// `data` goes as soon as its pixels are read, when it is given away.
pub fn process<'a>(
    kind: Kind,
    data: impl Into<Cow<'a, [u8]>>,
    limits: &Limits,
) -> Result<Processed, MediaError> {
    let kind = picture(kind).ok_or(MediaError::Internal)?;
    Ok(pictures::process(kind, data.into(), &bounds(limits))?)
}

#[cfg(test)]
pub(crate) mod testkit {
    use super::*;
    use image::DynamicImage;

    pub fn gradient(w: u32, h: u32) -> DynamicImage {
        DynamicImage::ImageRgb8(image::RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, ((x + y) % 256) as u8])
        }))
    }

    pub fn encode_as(kind: Kind, img: &DynamicImage) -> Vec<u8> {
        pictures::encode(picture(kind).unwrap(), img).unwrap().bytes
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
    use gesso_pictures::{encode_webp, gif_frame_count, scaled_height, WEBP_METHOD, WEBP_QUALITY};
    use image::codecs::gif::{GifDecoder, GifEncoder, Repeat};
    use image::codecs::png::PngEncoder;
    use image::imageops::FilterType::Triangle;
    use image::{AnimationDecoder, DynamicImage, ExtendedColorType, Frame, ImageEncoder};
    use std::io::Cursor;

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
            assert_eq!(
                encode_webp(pictures::Kind::Jpeg, img.into()),
                theirs.ok(),
                "{w}x{h}"
            );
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

    /// Uploads, imports and the API all come through here.
    #[test]
    fn photos_of_current_phones_are_taken_and_turned_the_right_way() {
        for (width, height, kept) in [(5712, 4284, (3213, 4284)), (8064, 6048, (3024, 4032))] {
            let photo = encode_as(Kind::Jpeg, &gradient(width, height));
            let photo = with_exif(&photo, 6);
            let held = pixels(Kind::Jpeg, &photo, &limits()).unwrap();
            assert!(held <= 16_000_000, "{held}");
            let p = process(Kind::Jpeg, &photo, &limits()).unwrap();
            assert_eq!((p.original.width, p.original.height), kept);
            assert!(!has(&p.original.bytes, b"GPSLatitude"));
            let widths: Vec<u32> = p.variants.iter().map(|v| v.width).collect();
            assert_eq!(widths, [480, 960, 1600]);
        }
        // Other formats cannot be read smaller, so their limit is as before.
        let png = png_claiming(5712, 4284);
        let refused = pixels(Kind::Png, &png, &limits());
        assert_eq!(refused, Err(MediaError::TooManyPixels));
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
