//! Fast grayscale quantization & e-ink dithering routines.
//!
//! Kobo's E Ink Carta 1200 panel displays 16 discrete shades of gray (4-bit).
//! Pre-dithering book covers and manga frames to the exact 4-bit palette gives
//! dramatically cleaner gradients with zero banding on device.

/// Snap an 8-bit luminance value to the nearest 4-bit e-ink level (`0x00, 0x11, ..., 0xFF`).
#[inline]
pub fn quantize_4bit(v: u8) -> u8 {
    let level = ((u16::from(v) * 15 + 127) / 255) as u8;
    (level << 4) | level
}

/// Apply Floyd-Steinberg error-diffusion dithering in-place down to 16 grayscale levels.
pub fn floyd_steinberg_4bit(pixels: &mut [u8], width: usize, height: usize) {
    if width == 0 || height == 0 || pixels.len() < width * height {
        return;
    }
    let mut buf: Vec<i16> = pixels[..width * height].iter().map(|&p| i16::from(p)).collect();

    for y in 0..height {
        let row = y * width;
        for x in 0..width {
            let idx = row + x;
            let old = buf[idx].clamp(0, 255) as u8;
            let new = quantize_4bit(old);
            pixels[idx] = new;
            let err = i16::from(old) - i16::from(new);
            if err == 0 {
                continue;
            }
            if x + 1 < width {
                buf[idx + 1] += (err * 7) >> 4;
            }
            if y + 1 < height {
                let next_row = (y + 1) * width;
                if x > 0 {
                    buf[next_row + x - 1] += (err * 3) >> 4;
                }
                buf[next_row + x] += (err * 5) >> 4;
                if x + 1 < width {
                    buf[next_row + x + 1] += err >> 4;
                }
            }
        }
    }
}

/// Apply Atkinson 1-bit monochrome dithering in-place (`0x00` or `0xFF`).
/// Preserves high-contrast detail ideal for `A2`/`DU` fast monochrome renders.
pub fn atkinson_1bit(pixels: &mut [u8], width: usize, height: usize) {
    if width == 0 || height == 0 || pixels.len() < width * height {
        return;
    }
    let mut buf: Vec<i16> = pixels[..width * height].iter().map(|&p| i16::from(p)).collect();

    for y in 0..height {
        let row = y * width;
        for x in 0..width {
            let idx = row + x;
            let old = buf[idx].clamp(0, 255);
            let new: u8 = if old >= 128 { 0xFF } else { 0x00 };
            pixels[idx] = new;
            let err = (old - i16::from(new)) / 8;
            if err == 0 {
                continue;
            }
            if x + 1 < width {
                buf[idx + 1] += err;
            }
            if x + 2 < width {
                buf[idx + 2] += err;
            }
            if y + 1 < height {
                let r1 = (y + 1) * width;
                if x > 0 {
                    buf[r1 + x - 1] += err;
                }
                buf[r1 + x] += err;
                if x + 1 < width {
                    buf[r1 + x + 1] += err;
                }
            }
            if y + 2 < height {
                buf[(y + 2) * width + x] += err;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floyd_steinberg_outputs_valid_4bit_levels() {
        let mut img: Vec<u8> = (0..64).map(|i| (i * 4) as u8).collect();
        floyd_steinberg_4bit(&mut img, 8, 8);
        for &px in &img {
            assert_eq!(px & 0x0F, px >> 4, "pixel {px:#x} is not a 4-bit gray level");
        }
    }

    #[test]
    fn atkinson_outputs_only_black_or_white() {
        let mut img = vec![128u8; 16 * 16];
        atkinson_1bit(&mut img, 16, 16);
        assert!(img.iter().all(|&p| p == 0x00 || p == 0xFF));
    }
}
