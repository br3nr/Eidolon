//! Pre-dithered raw 8-bit grayscale thumbnail cache for zero-decode gallery rendering.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use eidolon_gfx::floyd_steinberg_4bit;
use image::imageops::FilterType;

/// Standard cover thumbnail width in pixels for the 3-column 1440×1920 Sage grid.
pub const THUMB_WIDTH: u32 = 360;
/// Standard cover thumbnail height in pixels (2:3 book cover aspect ratio).
pub const THUMB_HEIGHT: u32 = 510;

/// Raw packed 8-bit grayscale thumbnail ready for direct `Canvas::blit_gray8`.
#[derive(Debug, Clone)]
pub struct RawThumbnail {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// Decode encoded image bytes (JPEG/PNG/WEBP/GIF), resize to fit `(THUMB_WIDTH, THUMB_HEIGHT)`
/// with cover-fill cropping, convert to 8-bit grayscale, Floyd-Steinberg dither to 4-bit e-ink
/// levels, and write a raw `.gray8` cache file (8-byte `[u32 w, u32 h]` header + packed pixels).
pub fn build_and_cache_thumbnail(
    encoded_image: &[u8],
    cache_dir: &Path,
    cache_key: &str,
) -> Result<PathBuf> {
    let img = image::load_from_memory(encoded_image).context("failed to decode cover image")?;
    let resized = img.resize_to_fill(THUMB_WIDTH, THUMB_HEIGHT, FilterType::Triangle);
    let mut gray = resized.to_luma8().into_raw();
    floyd_steinberg_4bit(&mut gray, THUMB_WIDTH as usize, THUMB_HEIGHT as usize);

    fs::create_dir_all(cache_dir)?;
    let out_path = cache_dir.join(format!("{cache_key}.gray8"));
    let mut blob = Vec::with_capacity(8 + gray.len());
    blob.extend_from_slice(&THUMB_WIDTH.to_le_bytes());
    blob.extend_from_slice(&THUMB_HEIGHT.to_le_bytes());
    blob.extend_from_slice(&gray);
    fs::write(&out_path, blob)?;
    Ok(out_path)
}

/// Decode encoded cover bytes into a crisp, high-resolution 300 PPI Floyd-Steinberg
/// dithered grayscale image (`target_w × target_h`, cover-fill cropped) for the Sleep
/// Screen and cache it on disk so subsequent locks render in ~8 ms with zero decoding.
pub fn build_and_cache_hd_cover(
    encoded_image: &[u8],
    cache_dir: &Path,
    cache_key: &str,
    target_w: u32,
    target_h: u32,
) -> Result<RawThumbnail> {
    let out_path = cache_dir.join(format!("{cache_key}_{target_w}x{target_h}.gray8"));
    if let Ok(existing) = load_thumbnail(&out_path) {
        if existing.width == target_w && existing.height == target_h {
            return Ok(existing);
        }
    }

    let img = image::load_from_memory(encoded_image).context("failed to decode hd cover image")?;
    let resized = img.resize_to_fill(target_w, target_h, FilterType::Triangle);
    let mut gray = resized.to_luma8().into_raw();
    floyd_steinberg_4bit(&mut gray, target_w as usize, target_h as usize);

    let _ = fs::create_dir_all(cache_dir);
    let mut blob = Vec::with_capacity(8 + gray.len());
    blob.extend_from_slice(&target_w.to_le_bytes());
    blob.extend_from_slice(&target_h.to_le_bytes());
    blob.extend_from_slice(&gray);
    let _ = fs::write(&out_path, &blob);

    Ok(RawThumbnail {
        width: target_w,
        height: target_h,
        pixels: gray,
    })
}

/// Load a pre-dithered raw thumbnail in a single `fs::read` with zero image decoding.
pub fn load_thumbnail(path: &Path) -> Result<RawThumbnail> {
    let data = fs::read(path)?;
    if data.len() < 8 {
        anyhow::bail!("thumbnail file too small");
    }
    let width = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let height = u32::from_le_bytes([data[4], data[5], data[6], data[7]]);
    let expected = (width as usize).saturating_mul(height as usize);
    if data.len() < 8 + expected {
        anyhow::bail!("truncated thumbnail file");
    }
    Ok(RawThumbnail {
        width,
        height,
        pixels: data[8..8 + expected].to_vec(),
    })
}
