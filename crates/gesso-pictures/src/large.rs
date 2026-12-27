//! Photos of current phones have 24 to 50 megapixels, more than a small server
//! can hold. A JPEG is made of blocks of 8 x 8, and the decoder can write each
//! of them smaller right away, so the whole picture is never in memory.

use crate::{bad_jpeg, check_dims, Limits, PictureError};
use image::metadata::Orientation;
use image::{DynamicImage, GrayImage, RgbImage};
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;
use zune_jpeg::{JpegDecoder, JpegScale};

/// How many times the pixels of another picture a JPEG can have, and how many
/// times its sides. More would only cost time: a page shows 1600 at most.
pub const JPEG_PIXELS: u64 = 4;
pub const JPEG_SIDES: u32 = 2;

/// From the most pixels to the fewest.
const SCALES: [JpegScale; 7] = [
    JpegScale::SevenEighths,
    JpegScale::ThreeQuarters,
    JpegScale::FiveEighths,
    JpegScale::Half,
    JpegScale::ThreeEighths,
    JpegScale::Quarter,
    JpegScale::Eighth,
];

/// Bytes for each pixel while it is read: three samples of 16 bits, and RGB.
const READING: u64 = 9;
/// What the caller counts for each pixel of a picture, reading and writing.
const COUNTED: u64 = 14;

pub(crate) struct Large<'a> {
    decoder: JpegDecoder<ZCursor<&'a [u8]>>,
    scale: JpegScale,
    /// Pixels of an ordinary picture that would take as much memory.
    pub(crate) counts: u64,
}

/// `None` for a JPEG that is read as it is.
pub(crate) fn large<'a>(
    data: &'a [u8],
    limits: &Limits,
) -> Result<Option<Large<'a>>, PictureError> {
    let options = DecoderOptions::default()
        .set_strict_mode(false)
        .set_max_width(usize::MAX)
        .set_max_height(usize::MAX);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    decoder.decode_headers().map_err(|_| bad_jpeg())?;
    let (width, height) = decoder.dimensions().ok_or_else(bad_jpeg)?;
    let (w, h) = (width as u32, height as u32);
    if check_dims(w, h, limits) != Err(PictureError::TooManyPixels) {
        return Ok(None);
    }
    let most = Limits {
        max_dimension: limits.max_dimension.saturating_mul(JPEG_SIDES),
        max_pixels: limits.max_pixels.saturating_mul(JPEG_PIXELS),
        ..*limits
    };
    check_dims(w, h, &most)?;
    // One in several passes is kept whole until the last of them: two bytes for
    // each sample, and a mask for each block.
    let passes = if decoder.buffers_all_coefficients() == Some(true) {
        let planes = decoder.raw_output().layout();
        let planes = planes.ok_or(PictureError::TooManyPixels)?;
        planes.iter().map(|p| p.byte_size as u64).sum::<u64>() * 9 / 4
    } else {
        0
    };
    // Smaller than the largest that is kept as it is, since nobody needs more.
    let enough = limits.max_pixels / 3 * 2;
    let fits = SCALES.into_iter().find_map(|scale| {
        let (w, h) = decoder.scaled_dimensions(scale)?;
        let pixels = w as u64 * h as u64;
        let reading = passes + pixels * READING;
        let counts = pixels.max(reading.div_ceil(COUNTED));
        let fits = w.max(h) <= limits.max_dimension as usize
            && pixels <= enough
            && reading <= limits.max_alloc
            && counts <= limits.max_pixels;
        fits.then_some((scale, counts))
    });
    let (scale, counts) = fits.ok_or(PictureError::TooManyPixels)?;
    Ok(Some(Large {
        decoder,
        scale,
        counts,
    }))
}

impl Large<'_> {
    /// The pixels, turned the way the camera was held.
    pub(crate) fn read(mut self) -> Result<DynamicImage, PictureError> {
        let grey = self.decoder.input_colorspace() == Some(ColorSpace::Luma);
        let color = if grey {
            ColorSpace::Luma
        } else {
            ColorSpace::RGB
        };
        let options = self.decoder.options().jpeg_set_out_colorspace(color);
        self.decoder.set_options(options);
        let exif = self.decoder.exif();
        let turned = exif.and_then(|exif| Orientation::from_exif_chunk(exif));
        let sizes = self.decoder.scaled_dimensions(self.scale);
        let bytes = self.decoder.scaled_output_buffer_size(self.scale);
        let ((w, h), bytes) = sizes.zip(bytes).ok_or_else(bad_jpeg)?;
        let mut pixels = vec![0; bytes];
        self.decoder
            .decode_scaled_into(self.scale, &mut pixels)
            .map_err(|_| bad_jpeg())?;
        drop(self);
        let (w, h) = (w as u32, h as u32);
        let mut img = if grey {
            GrayImage::from_raw(w, h, pixels).map(DynamicImage::from)
        } else {
            RgbImage::from_raw(w, h, pixels).map(DynamicImage::from)
        }
        .ok_or(PictureError::Internal)?;
        img.apply_orientation(turned.unwrap_or(Orientation::NoTransforms));
        Ok(img)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{encode, pixels, process, Kind};

    fn limits(max_dimension: u32, max_pixels: u64) -> Limits {
        Limits {
            max_dimension,
            max_pixels,
            max_gif_frames: 1,
            max_alloc: 256 << 20,
        }
    }

    /// 192 x 256 for whoever looks at it, red in the upper right corner, and
    /// made of several passes.
    const PASSES: &[u8] = include_bytes!("../fixtures/passes.jpg");

    #[test]
    fn a_large_photo_gets_smaller_and_stands_upright() {
        let whole = process(Kind::Jpeg, PASSES.into(), &limits(256, 60_000)).unwrap();
        assert_eq!((whole.original.width, whole.original.height), (192, 256));
        // Three quarters of the sides are more than two thirds of the pixels.
        for (most, width, height) in [(40_000, 120, 160), (20_000, 96, 128), (17_000, 72, 96)] {
            let small = process(Kind::Jpeg, PASSES.into(), &limits(256, most)).unwrap();
            assert_eq!(
                (small.original.width, small.original.height),
                (width, height)
            );
            let img = image::load_from_memory(&small.original.bytes).unwrap();
            let img = img.into_rgb8();
            let red = |x: u32, y: u32| {
                let [r, g, b] = img.get_pixel(x, y).0;
                r > 180 && g < 80 && b < 80
            };
            assert!(red(width - 4, 4) && !red(4, 4) && !red(width - 4, height - 4));
        }
    }

    #[test]
    fn it_looks_like_the_whole_picture_made_smaller() {
        let img = RgbImage::from_fn(256, 128, |x, y| image::Rgb([x as u8, 2 * y as u8, 128]));
        for img in [
            DynamicImage::from(img.clone()),
            DynamicImage::from(img).to_luma8().into(),
        ] {
            let file = encode(Kind::Jpeg, &img).unwrap().bytes;
            let large = large(&file, &limits(256, 13_000)).unwrap().unwrap();
            let own = large.read().unwrap();
            assert_eq!((own.width(), own.height()), (128, 64));
            let other = crate::shrink(&img, 128, 64).to_rgb8();
            let own = own.to_rgb8();
            let pairs = own.as_raw().iter().zip(other.as_raw());
            let off = pairs.map(|(a, b)| u64::from(a.abs_diff(*b))).sum::<u64>();
            assert!(off / (other.as_raw().len() as u64) < 3, "{off}");
        }
    }

    #[test]
    fn it_takes_no_more_than_the_largest_other_picture() {
        let refused = |data: &[u8], limits: &Limits| {
            let why = pixels(Kind::Jpeg, data, limits).err();
            assert_eq!(why, process(Kind::Jpeg, data.into(), limits).err());
            why == Some(PictureError::TooManyPixels)
        };
        // 49,152 pixels, and 4 times as many as others have at most.
        assert!(!refused(PASSES, &limits(256, 12_600)));
        assert!(refused(PASSES, &limits(256, 12_000)));
        assert!(!refused(PASSES, &limits(128, 60_000)));
        assert!(refused(PASSES, &limits(127, 60_000)));
        // What several passes need counts, and so does what may be reserved.
        let counts = pixels(Kind::Jpeg, PASSES, &limits(256, 17_000)).unwrap();
        assert!(counts > 2 * 72 * 96 && counts <= 17_000, "{counts}");
        let tight = Limits {
            max_alloc: 100_000,
            ..limits(256, 13_000)
        };
        assert!(refused(PASSES, &tight));
        // One that is cut off is no reason to stop the program.
        for cut in [3, 200, 1_000] {
            let _ = process(Kind::Jpeg, PASSES[..cut].into(), &limits(256, 13_000));
        }
    }
}
