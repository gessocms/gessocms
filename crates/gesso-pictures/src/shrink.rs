//! Making a picture smaller, row by row.
//!
//! The same result as `image`'s `Triangle` filter, which first builds the whole
//! picture in floating point: 77 MB for a photo of 12 megapixels. This keeps
//! only the rows that the next one is made of.

use image::{DynamicImage, ImageBuffer, Pixel};
use std::collections::VecDeque;

/// `img` in a smaller size. Samples of 8 bits only, others as `image` does it.
#[must_use]
pub fn shrink(img: &DynamicImage, width: u32, height: u32) -> DynamicImage {
    match img {
        DynamicImage::ImageLuma8(px) => DynamicImage::ImageLuma8(rows::<_, 1>(px, width, height)),
        DynamicImage::ImageLumaA8(px) => DynamicImage::ImageLumaA8(rows::<_, 2>(px, width, height)),
        DynamicImage::ImageRgb8(px) => DynamicImage::ImageRgb8(rows::<_, 3>(px, width, height)),
        DynamicImage::ImageRgba8(px) => DynamicImage::ImageRgba8(rows::<_, 4>(px, width, height)),
        other => other.resize_exact(width, height, image::imageops::FilterType::Triangle),
    }
}

/// What one sample of the result is made of.
struct Mix {
    first: usize,
    weights: Vec<f32>,
}

/// A triangle as wide as the distance of two new samples, over the old ones.
fn mixes(old: usize, new: usize) -> Vec<Mix> {
    let ratio = old as f32 / new as f32;
    let reach = ratio.max(1.0);
    let mix = |at: usize| {
        let middle = (at as f32 + 0.5) * ratio;
        let first = ((middle - reach).floor().max(0.0) as usize).min(old - 1);
        let end = ((middle + reach).ceil() as usize).clamp(first + 1, old);
        let weight = |i: usize| (1.0 - ((i as f32 - (middle - 0.5)) / reach).abs()).max(0.0);
        let mut weights: Vec<f32> = (first..end).map(weight).collect();
        let sum: f32 = weights.iter().sum();
        weights.iter_mut().for_each(|w| *w /= sum);
        Mix { first, weights }
    };
    (0..new).map(mix).collect()
}

/// `N` is the number of channels of `P`.
fn rows<P: Pixel<Subpixel = u8>, const N: usize>(
    old: &ImageBuffer<P, Vec<u8>>,
    width: u32,
    height: u32,
) -> ImageBuffer<P, Vec<u8>> {
    let mut new = ImageBuffer::new(width, height);
    if old.is_empty() || new.is_empty() {
        return new;
    }
    let across = mixes(old.width() as usize, width as usize);
    let down = mixes(old.height() as usize, height as usize);
    let (old_row, new_row) = (old.width() as usize * N, width as usize * N);
    let mut next = old.as_raw().chunks_exact(old_row);
    // The old rows from `first` on, already as narrow as the new ones.
    let mut first = 0;
    let mut held: VecDeque<Vec<f32>> = VecDeque::new();
    let mut spare = Vec::new();
    let mut sum = vec![0f32; new_row];
    for (mix, out) in down.iter().zip(new.as_mut().chunks_exact_mut(new_row)) {
        while first < mix.first {
            spare.extend(held.pop_front().or_else(|| next.next().map(|_| Vec::new())));
            first += 1;
        }
        while held.len() < mix.weights.len() {
            let Some(row) = next.next() else { break };
            let mut narrow = spare.pop().unwrap_or_default();
            narrow.resize(new_row, 0.0);
            narrow_into::<N>(row, &across, &mut narrow);
            held.push_back(narrow);
        }
        sum.fill(0.0);
        for (row, weight) in held.iter().zip(&mix.weights) {
            for (sum, value) in sum.iter_mut().zip(row) {
                *sum += value * weight;
            }
        }
        for (out, sum) in out.iter_mut().zip(&sum) {
            // Between 0 and 255: the weights add up to 1.
            *out = (sum + 0.5) as u8;
        }
    }
    new
}

fn narrow_into<const N: usize>(row: &[u8], across: &[Mix], out: &mut [f32]) {
    for (mix, out) in across.iter().zip(out.as_chunks_mut::<N>().0) {
        let mut sum = [0f32; N];
        let from = &row[mix.first * N..];
        for (pixel, weight) in from.as_chunks::<N>().0.iter().zip(&mix.weights) {
            for (sum, value) in sum.iter_mut().zip(pixel) {
                *sum += f32::from(*value) * weight;
            }
        }
        *out = sum;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::imageops::FilterType::Triangle;

    #[test]
    fn it_gives_what_the_whole_picture_would() {
        let dots = image::RgbaImage::from_fn(331, 207, |x, y| {
            let n = x.wrapping_mul(2_654_435_761) ^ y.wrapping_mul(40_503).rotate_left(9);
            image::Rgba(n.to_le_bytes())
        });
        let dots = DynamicImage::ImageRgba8(dots);
        for img in [
            DynamicImage::ImageLuma8(dots.to_luma8()),
            DynamicImage::ImageLumaA8(dots.to_luma_alpha8()),
            DynamicImage::ImageRgb8(dots.to_rgb8()),
            dots.clone(),
        ] {
            for (w, h) in [(330, 206), (165, 103), (48, 30), (7, 200), (300, 3), (1, 1)] {
                let (own, other) = (shrink(&img, w, h), img.resize_exact(w, h, Triangle));
                assert_eq!((own.width(), own.height()), (w, h));
                assert_eq!(own.color(), other.color());
                let pairs = own.as_bytes().iter().zip(other.as_bytes());
                let off = pairs.map(|(a, b)| a.abs_diff(*b)).max();
                assert!(off <= Some(1), "{w}x{h} {:?}: {off:?}", img.color());
            }
        }
        // One of a single colour keeps it.
        let plain = image::RgbImage::from_pixel(97, 41, image::Rgb([255, 1, 128]));
        let plain = shrink(&DynamicImage::ImageRgb8(plain), 13, 9).into_rgb8();
        assert!(plain.pixels().all(|p| p.0 == [255, 1, 128]));
    }
}
