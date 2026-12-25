//! Embedded KCC-style native Rust Manga Pipeline for CBZ archives.
//!
//! Pipeline steps per manga page (executed ahead of time on a background thread):
//! 1. Natural numeric filename sorting inside the CBZ archive
//! 2. Fast header-only dimension probing to detect double-page landscape spreads
//! 3. Automatic spread splitting in RTL (manga) or LTR (comic) order
//! 4. Fast white-margin auto-crop
//! 5. Precomputed 256-entry gamma/contrast LUT for crisp black manga lineart
//! 6. Aspect-preserving resize to native Kobo Sage `1440×1920`
//! 7. Floyd-Steinberg 4-bit grayscale or Atkinson 1-bit e-ink dithering

use std::cmp::Ordering;
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use eidolon_gfx::{atkinson_1bit, floyd_steinberg_4bit};
use image::imageops::FilterType;
use image::{DynamicImage, GrayImage, ImageReader};
use zip::ZipArchive;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DitherMode {
    FloydSteinberg4Bit,
    Atkinson1Bit,
}

impl DitherMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::FloydSteinberg4Bit => "FS-4BIT",
            Self::Atkinson1Bit => "ATK-1BIT",
        }
    }

    pub const fn toggle(self) -> Self {
        match self {
            Self::FloydSteinberg4Bit => Self::Atkinson1Bit,
            Self::Atkinson1Bit => Self::FloydSteinberg4Bit,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MangaOptions {
    pub auto_crop: bool,
    pub split_spreads: bool,
    /// Right-to-left reading order (true for manga: right half of a spread comes first).
    pub rtl: bool,
    /// Contrast/gamma curve (`> 1.0` deepens dark lineart on e-ink; `1.6` default).
    pub gamma: f32,
    pub dither: DitherMode,
}

impl Default for MangaOptions {
    fn default() -> Self {
        Self {
            auto_crop: true,
            split_spreads: true,
            rtl: true,
            gamma: 1.6,
            dither: DitherMode::FloydSteinberg4Bit,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HalfCrop {
    Full,
    LeftHalf,
    RightHalf,
}

#[derive(Debug, Clone)]
pub struct VirtualMangaPage {
    pub archive_entry: String,
    pub half: HalfCrop,
    pub label: String,
}

#[derive(Clone)]
pub struct MangaVolume {
    pub path: PathBuf,
    pub title: String,
    pub options: MangaOptions,
    pub pages: Vec<VirtualMangaPage>,
    /// Preserves explicit spine image order for image-based `.epub` / `.kepub.epub` manga.
    pub source_entries: Option<Vec<String>>,
    pub is_synthetic_demo: bool,
    gamma_lut: [u8; 256],
    /// Keeps the ZIP central directory open across page turns so large (~1 GB)
    /// manga volumes never re-parse thousands of ZIP entries on every turn.
    zip_cache: Arc<Mutex<Option<ZipArchive<File>>>>,
}

impl MangaVolume {
    /// Open a real `.cbz` archive, naturally sort image entries, probe dimensions
    /// cheaply, and construct the virtual page list (including split spreads).
    pub fn open_cbz(path: &Path, options: MangaOptions) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
        let mut zip = ZipArchive::new(file)?;

        let mut names = Vec::new();
        for i in 0..zip.len() {
            if let Ok(entry) = zip.by_index(i) {
                let name = entry.name().to_string();
                if entry.is_dir() || name.starts_with("__MACOSX") {
                    continue;
                }
                let lower = name.to_ascii_lowercase();
                if lower.ends_with(".jpg")
                    || lower.ends_with(".jpeg")
                    || lower.ends_with(".png")
                    || lower.ends_with(".webp")
                    || lower.ends_with(".gif")
                {
                    names.push(name);
                }
            }
        }
        names.sort_by(|a, b| natural_cmp(a, b));

        let title = path
            .file_stem()
            .map(|s| s.to_string_lossy().replace(['_', '.'], " "))
            .unwrap_or_else(|| "Manga Volume".to_string());

        Self::open_zip_entries_inner(path, title, names, None, options, zip)
    }

    /// Open an image-based `.epub` / `.kepub.epub` manga archive using the exact
    /// spine image order extracted by `extract_epub_image_spine`.
    pub fn open_epub_images(
        path: &Path,
        title: String,
        entries: Vec<String>,
        options: MangaOptions,
    ) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("failed to open {}", path.display()))?;
        let zip = ZipArchive::new(file)?;
        Self::open_zip_entries_inner(path, title, entries.clone(), Some(entries), options, zip)
    }

    fn open_zip_entries_inner(
        path: &Path,
        title: String,
        names: Vec<String>,
        source_entries: Option<Vec<String>>,
        options: MangaOptions,
        mut zip: ZipArchive<File>,
    ) -> Result<Self> {
        let mut pages = Vec::with_capacity(names.len());
        let mut raw_buf = Vec::new();

        for name in names {
            let is_spread = if options.split_spreads {
                raw_buf.clear();
                if let Ok(entry) = zip.by_name(&name) {
                    // Header-only probe (first 64 KB) keeps opening 200+ page manga fast.
                    let _ = entry.take(65_536).read_to_end(&mut raw_buf);
                    probe_is_spread(&raw_buf)
                } else {
                    false
                }
            } else {
                false
            };

            let short = Path::new(&name)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| name.clone());

            if is_spread {
                let (first, second) = if options.rtl {
                    (HalfCrop::RightHalf, HalfCrop::LeftHalf)
                } else {
                    (HalfCrop::LeftHalf, HalfCrop::RightHalf)
                };
                pages.push(VirtualMangaPage {
                    archive_entry: name.clone(),
                    half: first,
                    label: format!("{short} [1/2]"),
                });
                pages.push(VirtualMangaPage {
                    archive_entry: name,
                    half: second,
                    label: format!("{short} [2/2]"),
                });
            } else {
                pages.push(VirtualMangaPage {
                    archive_entry: name,
                    half: HalfCrop::Full,
                    label: short,
                });
            }
        }

        Ok(Self {
            path: path.to_path_buf(),
            title,
            options,
            pages,
            source_entries,
            is_synthetic_demo: false,
            gamma_lut: build_gamma_lut(options.gamma),
            zip_cache: Arc::new(Mutex::new(Some(zip))),
        })
    }

    /// Create a crisp synthetic multi-panel manga volume for simulator testing.
    pub fn demo(title: &str, options: MangaOptions) -> Self {
        let pages = (1..=8)
            .map(|i| VirtualMangaPage {
                archive_entry: format!("demo_page_{i:03}.png"),
                half: HalfCrop::Full,
                label: format!("Page {i:03}"),
            })
            .collect();
        Self {
            path: PathBuf::from("/mnt/onboard/demo_manga.cbz"),
            title: title.to_string(),
            options,
            pages,
            source_entries: None,
            is_synthetic_demo: true,
            gamma_lut: build_gamma_lut(options.gamma),
            zip_cache: Arc::new(Mutex::new(None)),
        }
    }

    /// Decode and run the full KCC-style pipeline for a single page index.
    pub fn render_page(&self, page_idx: usize, target_w: u32, target_h: u32) -> Result<Vec<u8>> {
        let Some(vpage) = self.pages.get(page_idx) else {
            return Ok(vec![0xFF; (target_w * target_h) as usize]);
        };

        if self.is_synthetic_demo {
            let demo_img = synthesize_manga_panel_image(page_idx, &self.title);
            return Ok(process_manga_image_with_lut(
                demo_img,
                HalfCrop::Full,
                self.options,
                &self.gamma_lut,
                target_w,
                target_h,
            ));
        }

        let bytes = {
            let mut guard = self.zip_cache.lock().unwrap();
            if guard.is_none() {
                let file = File::open(&self.path)?;
                *guard = Some(ZipArchive::new(file)?);
            }
            let zip = guard.as_mut().expect("zip initialized");
            let mut entry = zip.by_name(&vpage.archive_entry)?;
            let mut buf = Vec::with_capacity(entry.size().min(32 * 1024 * 1024) as usize);
            entry.read_to_end(&mut buf)?;
            buf
        };

        let img = image::load_from_memory(&bytes)?;
        Ok(process_manga_image_with_lut(
            img,
            vpage.half,
            self.options,
            &self.gamma_lut,
            target_w,
            target_h,
        ))
    }
}

/// Core KCC-style image pipeline: spread half-crop -> white border auto-crop ->
/// gamma LUT -> fit to `(target_w, target_h)` -> e-ink dithering.
pub fn process_manga_image(
    img: DynamicImage,
    half: HalfCrop,
    opts: MangaOptions,
    target_w: u32,
    target_h: u32,
) -> Vec<u8> {
    let lut = build_gamma_lut(opts.gamma);
    process_manga_image_with_lut(img, half, opts, &lut, target_w, target_h)
}

fn process_manga_image_with_lut(
    img: DynamicImage,
    half: HalfCrop,
    opts: MangaOptions,
    lut: &[u8; 256],
    target_w: u32,
    target_h: u32,
) -> Vec<u8> {
    // Zero-copy conversion when source is already 8-bit grayscale (typical for KCC manga).
    let mut gray = img.into_luma8();

    // 1. Optional spread split
    let (w, h) = gray.dimensions();
    gray = match half {
        HalfCrop::Full => gray,
        HalfCrop::LeftHalf => image::imageops::crop_imm(&gray, 0, 0, w / 2, h).to_image(),
        HalfCrop::RightHalf => {
            image::imageops::crop_imm(&gray, w / 2, 0, w - w / 2, h).to_image()
        }
    };

    // 2. Optional white-margin auto-crop (takes ownership to avoid 2.7 MB clone when uncropped)
    if opts.auto_crop {
        gray = auto_crop_margins(gray, 240);
    }

    // 3. Aspect-preserving fit onto exact target resolution (fast-path skip resize if exact match!)
    let (cw, ch) = gray.dimensions();
    let scale = (target_w as f32 / cw.max(1) as f32).min(target_h as f32 / ch.max(1) as f32);
    let new_w = ((cw as f32 * scale).round() as u32).clamp(1, target_w);
    let new_h = ((ch as f32 * scale).round() as u32).clamp(1, target_h);
    let mut raw_resized = if new_w == cw && new_h == ch {
        gray.into_raw()
    } else {
        image::imageops::resize(&gray, new_w, new_h, FilterType::Triangle).into_raw()
    };

    // 4. Gamma / contrast LUT (deepens lineart & lifts paper whites)
    for px in &mut raw_resized {
        *px = lut[*px as usize];
    }

    // 5. E-ink dithering
    match opts.dither {
        DitherMode::FloydSteinberg4Bit => {
            floyd_steinberg_4bit(&mut raw_resized, new_w as usize, new_h as usize);
        }
        DitherMode::Atkinson1Bit => {
            atkinson_1bit(&mut raw_resized, new_w as usize, new_h as usize);
        }
    }

    // 6. Fast-path return when already exact target dimensions (zero extra copy!)
    if new_w == target_w && new_h == target_h {
        return raw_resized;
    }

    // Otherwise center on white `target_w x target_h` framebuffer
    let mut out = vec![0xFFu8; (target_w as usize) * (target_h as usize)];
    let ox = ((target_w - new_w) / 2) as usize;
    let oy = ((target_h - new_h) / 2) as usize;
    let dst_stride = target_w as usize;
    let src_stride = new_w as usize;
    for row in 0..new_h as usize {
        let s = row * src_stride;
        let d = (oy + row) * dst_stride + ox;
        out[d..d + src_stride].copy_from_slice(&raw_resized[s..s + src_stride]);
    }
    out
}

fn build_gamma_lut(gamma: f32) -> [u8; 256] {
    let g = gamma.clamp(0.4, 3.0);
    let mut lut = [0u8; 256];
    for (i, slot) in lut.iter_mut().enumerate() {
        let norm = i as f32 / 255.0;
        // Gentle white-clip above 244 keeps scanned paper pure white on e-ink
        let adjusted = if i >= 244 {
            1.0
        } else {
            norm.powf(g)
        };
        *slot = (adjusted * 255.0).round().clamp(0.0, 255.0) as u8;
    }
    lut
}

fn auto_crop_margins(img: GrayImage, white_threshold: u8) -> GrayImage {
    let (w, h) = img.dimensions();
    if w < 16 || h < 16 {
        return img;
    }
    let raw = img.as_raw();
    let stride = w as usize;
    let step = 4usize;

    // 4x4 strided scan: ~16x faster on ARM while keeping crop bounds within 3px.
    let row_is_blank = |y: u32| -> bool {
        let off = (y as usize) * stride;
        raw[off..off + stride]
            .iter()
            .step_by(step)
            .all(|&p| p >= white_threshold)
    };
    let col_is_blank = |x: u32, y0: u32, y1: u32| -> bool {
        let mut y = y0;
        while y < y1 {
            if raw[(y as usize) * stride + (x as usize)] < white_threshold {
                return false;
            }
            y += step as u32;
        }
        true
    };

    let mut top = 0;
    while top + 4 < h && row_is_blank(top) {
        top += 4;
    }
    let mut bottom = h;
    while bottom > top + 4 && row_is_blank(bottom - 1) {
        bottom -= 4;
    }
    let mut left = 0;
    while left + 4 < w && col_is_blank(left, top, bottom) {
        left += 4;
    }
    let mut right = w;
    while right > left + 4 && col_is_blank(right - 1, top, bottom) {
        right -= 4;
    }

    let pad = 4;
    let x0 = left.saturating_sub(pad);
    let y0 = top.saturating_sub(pad);
    let x1 = (right + pad).min(w);
    let y1 = (bottom + pad).min(h);
    let cw = (x1 - x0).max(1);
    let ch = (y1 - y0).max(1);

    if (x0 == 0 && y0 == 0 && x1 == w && y1 == h) || cw < w / 5 || ch < h / 5 {
        return img;
    }
    image::imageops::crop_imm(&img, x0, y0, cw, ch).to_image()
}

fn probe_is_spread(bytes: &[u8]) -> bool {
    let Ok(reader) = ImageReader::new(Cursor::new(bytes)).with_guessed_format() else {
        return false;
    };
    if let Ok((w, h)) = reader.into_dimensions() {
        return w > 0 && h > 0 && (w * 100) > (h * 115);
    }
    false
}

/// Natural numeric sort so `page_2.jpg` comes before `page_10.jpg`.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut ai = a.chars().peekable();
    let mut bi = b.chars().peekable();
    loop {
        match (ai.peek(), bi.peek()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(&ac), Some(&bc)) if ac.is_ascii_digit() && bc.is_ascii_digit() => {
                let mut an = 0u64;
                while let Some(&c) = ai.peek() {
                    if let Some(d) = c.to_digit(10) {
                        an = an.saturating_mul(10).saturating_add(u64::from(d));
                        ai.next();
                    } else {
                        break;
                    }
                }
                let mut bn = 0u64;
                while let Some(&c) = bi.peek() {
                    if let Some(d) = c.to_digit(10) {
                        bn = bn.saturating_mul(10).saturating_add(u64::from(d));
                        bi.next();
                    } else {
                        break;
                    }
                }
                match an.cmp(&bn) {
                    Ordering::Equal => continue,
                    ord => return ord,
                }
            }
            (Some(&ac), Some(&bc)) => {
                let ord = ac.to_ascii_lowercase().cmp(&bc.to_ascii_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
                ai.next();
                bi.next();
            }
        }
    }
}

/// Generate a crisp multi-panel grayscale manga sample page (with white margins
/// and screentone gradients) so the KCC auto-crop + dithering pipeline can be
/// visually verified in the macOS simulator.
fn synthesize_manga_panel_image(page_idx: usize, _title: &str) -> DynamicImage {
    let w = 1200u32;
    let h = 1700u32;
    let mut img = GrayImage::from_pixel(w, h, image::Luma([252u8]));

    // Outer manga page margin (tests auto-crop!)
    let margin = 90u32;
    let draw_box = |img: &mut GrayImage, x0: u32, y0: u32, bw: u32, bh: u32, shade: u8| {
        for y in y0..(y0 + bh).min(h) {
            for x in x0..(x0 + bw).min(w) {
                let border = x < x0 + 6 || x >= x0 + bw - 6 || y < y0 + 6 || y >= y0 + bh - 6;
                let px = if border {
                    12u8
                } else {
                    // Diagonal manga speedline / screentone gradient
                    let grad = ((x - x0) as f32 / bw.max(1) as f32 * 110.0) as u8;
                    let stripe = if ((x + y + (page_idx as u32 * 17)) % 18) < 2 {
                        35u8
                    } else {
                        0u8
                    };
                    shade.saturating_add(grad).saturating_sub(stripe)
                };
                img.put_pixel(x, y, image::Luma([px]));
            }
        }
    };

    // Top wide establishing panel
    draw_box(&mut img, margin, margin, w - margin * 2, 480, 120);
    // Middle two dynamic panels
    let mid_y = margin + 510;
    draw_box(&mut img, margin, mid_y, 480, 500, 80);
    draw_box(&mut img, margin + 510, mid_y, w - margin * 2 - 510, 500, 150);
    // Bottom dramatic panel with speech bubble cutout
    let bot_y = mid_y + 530;
    draw_box(&mut img, margin, bot_y, w - margin * 2, 460, 60);
    // Crisp white speech bubble inside bottom panel
    for y in (bot_y + 70)..(bot_y + 250) {
        for x in (margin + 660)..(margin + 940) {
            let border = x < margin + 666
                || x >= margin + 934
                || y < bot_y + 76
                || y >= bot_y + 244;
            img.put_pixel(x, y, image::Luma([if border { 0 } else { 255 }]));
        }
    }

    DynamicImage::ImageLuma8(img)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural_sort_orders_manga_pages_correctly() {
        let mut names = vec!["ch1_p10.jpg", "ch1_p2.jpg", "ch1_p1.jpg", "ch1_p20.jpg"];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(names, vec!["ch1_p1.jpg", "ch1_p2.jpg", "ch1_p10.jpg", "ch1_p20.jpg"]);
    }

    #[test]
    fn kcc_pipeline_splits_spreads_rtl_and_crops_margins() {
        use std::io::Write;
        use zip::write::SimpleFileOptions;
        use zip::ZipWriter;

        let tmp = std::env::temp_dir().join(format!("eidolon_manga_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        // Create a landscape double-page spread (400x200) with dark right half and light left half
        let spread = GrayImage::from_fn(400, 200, |x, y| {
            if !(20..380).contains(&x) || !(20..180).contains(&y) {
                image::Luma([255])
            } else if x >= 200 {
                image::Luma([40]) // Right page (comes FIRST in RTL manga!)
            } else {
                image::Luma([180]) // Left page (comes SECOND in RTL manga!)
            }
        });
        let mut buf = Cursor::new(Vec::new());
        spread.write_to(&mut buf, image::ImageFormat::Png).unwrap();

        let cbz = tmp.join("spread_test.cbz");
        {
            let f = File::create(&cbz).unwrap();
            let mut zw = ZipWriter::new(f);
            zw.start_file("001_spread.png", SimpleFileOptions::default()).unwrap();
            zw.write_all(&buf.into_inner()).unwrap();
            zw.finish().unwrap();
        }

        let vol = MangaVolume::open_cbz(&cbz, MangaOptions::default()).unwrap();
        assert_eq!(vol.pages.len(), 2, "landscape spread must split into 2 virtual pages");
        assert_eq!(vol.pages[0].half, HalfCrop::RightHalf);
        assert_eq!(vol.pages[1].half, HalfCrop::LeftHalf);

        let p0 = vol.render_page(0, 360, 480).unwrap();
        let p1 = vol.render_page(1, 360, 480).unwrap();
        assert_eq!(p0.len(), 360 * 480);
        // Right half (page 0 in RTL) should be significantly darker on average than Left half (page 1)
        let avg0: u64 = p0.iter().map(|&v| u64::from(v)).sum::<u64>() / p0.len() as u64;
        let avg1: u64 = p1.iter().map(|&v| u64::from(v)).sum::<u64>() / p1.len() as u64;
        assert!(avg0 < avg1, "RTL page 0 avg ({avg0}) should be darker than page 1 avg ({avg1})");

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
