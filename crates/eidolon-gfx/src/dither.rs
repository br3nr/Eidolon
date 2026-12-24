//! Fast grayscale quantization & e-ink dithering routines.
//!
//! Kobo's E Ink Carta 1200 panel displays 16 discrete shades of gray (4-bit).
//! Pre-dithering book covers and manga frames to the exact 4-bit palette gives
//! dramatically cleaner gradients with zero banding on device.

const QUANT_4BIT_LUT: [u8; 256] = {
    let mut lut = [0u8; 256];
    let mut i = 0usize;
    while i < 256 {
        let level = ((i * 15 + 127) / 255) as u8;
        lut[i] = (level << 4) | level;
        i += 1;
    }
    lut
};

/// Snap an 8-bit luminance value to the nearest 4-bit e-ink level (`0x00, 0x11, ..., 0xFF`).
#[inline]
pub fn quantize_4bit(v: u8) -> u8 {
    QUANT_4BIT_LUT[v as usize]
}

/// Apply Floyd-Steinberg error-diffusion dithering in-place down to 16 grayscale levels.
///
/// Uses a 2-row rolling L1-cache error buffer (`~5.7 KB` at 1440px width instead of
/// a 5.5 MB full-frame `Vec<i16>`), eliminating heap churn and L2 cache misses on ARM.
pub fn floyd_steinberg_4bit(pixels: &mut [u8], width: usize, height: usize) {
    if width == 0 || height == 0 || pixels.len() < width * height {
        return;
    }
    // Padded by 1 column on left and right to avoid per-pixel x boundary branches.
    let stride = width + 2;
    let mut cur_err = vec![0i16; stride];
    let mut next_err = vec![0i16; stride];

    for y in 0..height {
        let row = &mut pixels[y * width..(y + 1) * width];
        next_err.fill(0);

        for (x, px) in row.iter_mut().enumerate() {
            let xi = x + 1;
            let old = (i16::from(*px) + cur_err[xi]).clamp(0, 255) as u8;
            let new = QUANT_4BIT_LUT[old as usize];
            *px = new;
            let err = i16::from(old) - i16::from(new);
            if err == 0 {
                continue;
            }
            cur_err[xi + 1] += (err * 7) >> 4;
            next_err[xi - 1] += (err * 3) >> 4;
            next_err[xi] += (err * 5) >> 4;
            next_err[xi + 1] += err >> 4;
        }
        std::mem::swap(&mut cur_err, &mut next_err);
    }
}

/// Apply Atkinson 1-bit monochrome dithering in-place (`0x00` or `0xFF`).
/// Preserves high-contrast detail ideal for `A2`/`DU` fast monochrome renders,
/// using a 3-row rolling L1-cache error buffer (`~8.6 KB` at 1440px width).
pub fn atkinson_1bit(pixels: &mut [u8], width: usize, height: usize) {
    if width == 0 || height == 0 || pixels.len() < width * height {
        return;
    }
    // Padded by 1 on left and 2 on right so `x+2` never needs bounds checks.
    let stride = width + 3;
    let mut err0 = vec![0i16; stride];
    let mut err1 = vec![0i16; stride];
    let mut err2 = vec![0i16; stride];

    for y in 0..height {
        let row = &mut pixels[y * width..(y + 1) * width];
        for (x, px) in row.iter_mut().enumerate() {
            let xi = x + 1;
            let old = (i16::from(*px) + err0[xi]).clamp(0, 255);
            let new: u8 = if old >= 128 { 0xFF } else { 0x00 };
            *px = new;
            let err = (old - i16::from(new)) / 8;
            if err == 0 {
                continue;
            }
            err0[xi + 1] += err;
            err0[xi + 2] += err;
            err1[xi - 1] += err;
            err1[xi] += err;
            err1[xi + 1] += err;
            err2[xi] += err;
        }
        std::mem::swap(&mut err0, &mut err1);
        std::mem::swap(&mut err1, &mut err2);
        err2.fill(0);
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
