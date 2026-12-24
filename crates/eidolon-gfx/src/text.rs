//! Cached `fontdue` text rasterizer bundling:
//! - **Newsreader** (`FontFamily::Serif` — Regular, SemiBold, Italic) for fine
//!   editorial typography, book titles, journal headers, and EPUB body prose
//! - **Atkinson Hyperlegible** (`FontFamily::Sans` — Regular, Bold) for calm UI labels
//! - **JetBrains Mono** (`FontFamily::Mono` — Regular, Bold) for quiet tabular numerals

use std::collections::HashMap;

use fontdue::{Font, FontSettings, Metrics};

use crate::canvas::Canvas;

const SERIF_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/Newsreader-Regular.ttf");
const SERIF_BOLD: &[u8] = include_bytes!("../../../assets/fonts/Newsreader-SemiBold.ttf");
const SERIF_ITALIC: &[u8] = include_bytes!("../../../assets/fonts/Newsreader-Italic.ttf");
const SANS_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegible-Regular.ttf");
const SANS_BOLD: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegible-Bold.ttf");
const MONO_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono-Regular.ttf");
const MONO_BOLD: &[u8] = include_bytes!("../../../assets/fonts/JetBrainsMono-Bold.ttf");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontFamily {
    Serif,
    Sans,
    Mono,
    /// User-supplied `.ttf`/`.otf` font loaded from `/mnt/onboard/fonts/`.
    Custom(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontWeight {
    Regular,
    Bold,
    Italic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone)]
struct CachedGlyph {
    metrics: Metrics,
    bitmap: Vec<u8>,
}

struct CustomFontEntry {
    name: String,
    font: Font,
}

/// Fast glyph-cached font renderer with zero runtime filesystem dependencies,
/// plus optional user `.ttf`/`.otf` font loading from `/mnt/onboard/fonts/`.
pub struct FontAtlas {
    serif_regular: Font,
    serif_bold: Font,
    serif_italic: Font,
    sans_regular: Font,
    sans_bold: Font,
    mono_regular: Font,
    mono_bold: Font,
    custom_fonts: Vec<CustomFontEntry>,
    cache: HashMap<(FontFamily, FontWeight, u16, char), CachedGlyph>,
}

impl Default for FontAtlas {
    fn default() -> Self {
        Self::new()
    }
}

impl FontAtlas {
    pub fn new() -> Self {
        let serif_regular = Font::from_bytes(SERIF_REGULAR, FontSettings::default())
            .expect("embedded Newsreader-Regular.ttf is valid");
        let serif_bold = Font::from_bytes(SERIF_BOLD, FontSettings::default())
            .expect("embedded Newsreader-SemiBold.ttf is valid");
        let serif_italic = Font::from_bytes(SERIF_ITALIC, FontSettings::default())
            .expect("embedded Newsreader-Italic.ttf is valid");
        let sans_regular = Font::from_bytes(SANS_REGULAR, FontSettings::default())
            .expect("embedded AtkinsonHyperlegible-Regular.ttf is valid");
        let sans_bold = Font::from_bytes(SANS_BOLD, FontSettings::default())
            .expect("embedded AtkinsonHyperlegible-Bold.ttf is valid");
        let mono_regular = Font::from_bytes(MONO_REGULAR, FontSettings::default())
            .expect("embedded JetBrainsMono-Regular.ttf is valid");
        let mono_bold = Font::from_bytes(MONO_BOLD, FontSettings::default())
            .expect("embedded JetBrainsMono-Bold.ttf is valid");
        Self {
            serif_regular,
            serif_bold,
            serif_italic,
            sans_regular,
            sans_bold,
            mono_regular,
            mono_bold,
            custom_fonts: Vec::new(),
            cache: HashMap::with_capacity(1536),
        }
    }

    /// Scan a user font directory (e.g. `/mnt/onboard/fonts/`) for `.ttf` and `.otf`
    /// fonts, loading up to 16 fonts for live selection inside the EPUB reader.
    pub fn load_user_fonts(&mut self, dir: &std::path::Path) -> usize {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return 0;
        };
        let mut files: Vec<std::path::PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                if name.starts_with('.') {
                    return false;
                }
                let ext = p
                    .extension()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                ext == "ttf" || ext == "otf"
            })
            .collect();
        files.sort();

        let mut loaded = 0;
        for path in files.into_iter().take(16) {
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) else {
                continue;
            };
            let label = path
                .file_stem()
                .map(|s| s.to_string_lossy().replace(['_', '-'], " "))
                .unwrap_or_else(|| "Custom".to_string());
            if !self.custom_fonts.iter().any(|c| c.name == label) {
                self.custom_fonts.push(CustomFontEntry { name: label, font });
                loaded += 1;
            }
        }
        loaded
    }

    pub fn reader_font_choices(&self) -> Vec<(FontFamily, String)> {
        let mut choices = vec![
            (FontFamily::Serif, "Newsreader".to_string()),
            (FontFamily::Sans, "Atkinson".to_string()),
        ];
        for (i, c) in self.custom_fonts.iter().enumerate() {
            choices.push((FontFamily::Custom(i), c.name.clone()));
        }
        choices
    }

    pub fn font_family_by_name(&self, name: &str) -> FontFamily {
        if name.eq_ignore_ascii_case("Atkinson") || name.eq_ignore_ascii_case("Sans") {
            return FontFamily::Sans;
        }
        for (i, c) in self.custom_fonts.iter().enumerate() {
            if c.name.eq_ignore_ascii_case(name) {
                return FontFamily::Custom(i);
            }
        }
        FontFamily::Serif
    }

    pub fn font_display_name(&self, family: FontFamily) -> String {
        match family {
            FontFamily::Serif => "Newsreader".to_string(),
            FontFamily::Sans => "Atkinson".to_string(),
            FontFamily::Mono => "Mono".to_string(),
            FontFamily::Custom(idx) => self
                .custom_fonts
                .get(idx)
                .map(|c| c.name.clone())
                .unwrap_or_else(|| "Newsreader".to_string()),
        }
    }

    pub fn next_reader_font(&self, current: FontFamily) -> (FontFamily, String) {
        let choices = self.reader_font_choices();
        let pos = choices
            .iter()
            .position(|(f, _)| *f == current)
            .unwrap_or(0);
        choices[(pos + 1) % choices.len()].clone()
    }

    fn font(&self, family: FontFamily, weight: FontWeight) -> &Font {
        match (family, weight) {
            (FontFamily::Serif, FontWeight::Regular) => &self.serif_regular,
            (FontFamily::Serif, FontWeight::Bold) => &self.serif_bold,
            (FontFamily::Serif, FontWeight::Italic) => &self.serif_italic,
            (FontFamily::Sans, FontWeight::Bold) => &self.sans_bold,
            (FontFamily::Sans, _) => &self.sans_regular,
            (FontFamily::Mono, FontWeight::Bold) => &self.mono_bold,
            (FontFamily::Mono, _) => &self.mono_regular,
            (FontFamily::Custom(idx), _) => self
                .custom_fonts
                .get(idx)
                .map(|c| &c.font)
                .unwrap_or(&self.serif_regular),
        }
    }

    fn glyph(
        &mut self,
        family: FontFamily,
        weight: FontWeight,
        size_px: f32,
        ch: char,
    ) -> &CachedGlyph {
        const MAX_CACHED_GLYPHS: usize = 4096;
        let size_key = (size_px.round().clamp(8.0, 240.0)) as u16;
        let key = (family, weight, size_key, ch);
        if !self.cache.contains_key(&key) {
            if self.cache.len() >= MAX_CACHED_GLYPHS {
                self.cache.clear();
            }
            let (metrics, bitmap) = self.font(family, weight).rasterize(ch, f32::from(size_key));
            self.cache.insert(key, CachedGlyph { metrics, bitmap });
        }
        self.cache.get(&key).expect("just inserted")
    }

    pub fn measure_width_ex(
        &mut self,
        text: &str,
        family: FontFamily,
        weight: FontWeight,
        size_px: f32,
    ) -> i32 {
        let mut width = 0.0f32;
        for ch in text.chars() {
            width += self.glyph(family, weight, size_px, ch).metrics.advance_width;
        }
        width.ceil() as i32
    }

    pub fn measure_width(&mut self, text: &str, weight: FontWeight, size_px: f32) -> i32 {
        self.measure_width_ex(text, FontFamily::Sans, weight, size_px)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_ex(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        x: i32,
        top_y: i32,
        family: FontFamily,
        weight: FontWeight,
        size_px: f32,
        gray: u8,
        align: TextAlign,
    ) -> i32 {
        let start_x = match align {
            TextAlign::Left => x,
            TextAlign::Center => x - self.measure_width_ex(text, family, weight, size_px) / 2,
            TextAlign::Right => x - self.measure_width_ex(text, family, weight, size_px),
        };
        let ascent = self
            .font(family, weight)
            .horizontal_line_metrics(size_px)
            .map(|m| m.ascent)
            .unwrap_or(size_px * 0.8);
        let baseline_y = top_y as f32 + ascent;

        let cw = canvas.width() as i32;
        let ch = canvas.height() as i32;
        let stride = canvas.width() as usize;
        let dst = canvas.pixels_mut();
        let fg = u32::from(gray);

        let mut pen_x = start_x as f32;
        for ch_val in text.chars() {
            let g = self.glyph(family, weight, size_px, ch_val);
            let gw = g.metrics.width as i32;
            let gh = g.metrics.height as i32;
            let adv = g.metrics.advance_width;

            if gw > 0 && gh > 0 {
                let gx = (pen_x + g.metrics.xmin as f32).round() as i32;
                let gy = (baseline_y - g.metrics.ymin as f32 - gh as f32).round() as i32;

                // Clip glyph bounding box once instead of per-pixel bounds checks.
                let x0 = gx.max(0);
                let y0 = gy.max(0);
                let x1 = (gx + gw).min(cw);
                let y1 = (gy + gh).min(ch);

                if x0 < x1 && y0 < y1 {
                    let src_x0 = (x0 - gx) as usize;
                    let src_y0 = (y0 - gy) as usize;
                    let copy_w = (x1 - x0) as usize;
                    let src_w = gw as usize;
                    let bitmap = g.bitmap.as_slice();

                    for row in 0..(y1 - y0) as usize {
                        let s_off = (src_y0 + row) * src_w + src_x0;
                        let d_off = (y0 as usize + row) * stride + (x0 as usize);
                        let s_row = &bitmap[s_off..s_off + copy_w];
                        let d_row = &mut dst[d_off..d_off + copy_w];
                        for (d_px, &alpha) in d_row.iter_mut().zip(s_row.iter()) {
                            if alpha == 255 {
                                *d_px = gray;
                            } else if alpha > 8 {
                                let a = u32::from(alpha);
                                let bg = u32::from(*d_px);
                                // Exact rounded division by 255 without hardware udiv:
                                let v = fg * a + bg * (255 - a) + 128;
                                *d_px = ((v + (v >> 8)) >> 8) as u8;
                            }
                        }
                    }
                }
            }
            pen_x += adv;
        }
        (pen_x - start_x as f32).ceil() as i32
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        x: i32,
        top_y: i32,
        weight: FontWeight,
        size_px: f32,
        gray: u8,
        align: TextAlign,
    ) -> i32 {
        self.draw_text_ex(
            canvas,
            text,
            x,
            top_y,
            FontFamily::Sans,
            weight,
            size_px,
            gray,
            align,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_ellipsis_ex(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        x: i32,
        top_y: i32,
        max_width: i32,
        family: FontFamily,
        weight: FontWeight,
        size_px: f32,
        gray: u8,
    ) {
        if max_width <= 0 {
            return;
        }
        if self.measure_width_ex(text, family, weight, size_px) <= max_width {
            self.draw_text_ex(canvas, text, x, top_y, family, weight, size_px, gray, TextAlign::Left);
            return;
        }
        let ell = "…";
        let ell_w = self.measure_width_ex(ell, family, weight, size_px);
        let budget = (max_width - ell_w).max(0);
        let mut out = String::new();
        let mut acc = 0.0f32;
        for ch in text.chars() {
            let adv = self.glyph(family, weight, size_px, ch).metrics.advance_width;
            if (acc + adv).ceil() as i32 > budget {
                break;
            }
            acc += adv;
            out.push(ch);
        }
        out.push_str(ell);
        self.draw_text_ex(canvas, &out, x, top_y, family, weight, size_px, gray, TextAlign::Left);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_ellipsis(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        x: i32,
        top_y: i32,
        max_width: i32,
        weight: FontWeight,
        size_px: f32,
        gray: u8,
    ) {
        self.draw_text_ellipsis_ex(
            canvas,
            text,
            x,
            top_y,
            max_width,
            FontFamily::Sans,
            weight,
            size_px,
            gray,
        );
    }

    /// Word-wrap `text` into lines that fit inside `max_width` pixels.
    pub fn wrap_lines(
        &mut self,
        text: &str,
        max_width: i32,
        family: FontFamily,
        weight: FontWeight,
        size_px: f32,
    ) -> Vec<String> {
        if max_width <= 0 {
            return Vec::new();
        }
        let mut lines = Vec::new();
        let mut current = String::new();
        let space_w = self.glyph(family, weight, size_px, ' ').metrics.advance_width;
        let mut cur_w = 0.0f32;

        for word in text.split_whitespace() {
            let word_w = self.measure_width_ex(word, family, weight, size_px) as f32;
            if current.is_empty() {
                current.push_str(word);
                cur_w = word_w;
            } else if cur_w + space_w + word_w <= max_width as f32 {
                current.push(' ');
                current.push_str(word);
                cur_w += space_w + word_w;
            } else {
                lines.push(std::mem::take(&mut current));
                current.push_str(word);
                cur_w = word_w;
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
        lines
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_wrapped_ex(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        x: i32,
        top_y: i32,
        max_width: i32,
        line_height: i32,
        max_lines: usize,
        family: FontFamily,
        weight: FontWeight,
        size_px: f32,
        gray: u8,
    ) -> i32 {
        if max_lines == 0 || max_width <= 0 {
            return 0;
        }
        let mut lines = self.wrap_lines(text, max_width, family, weight, size_px);
        let truncated = lines.len() > max_lines;
        lines.truncate(max_lines);
        let count = lines.len();
        for (i, line) in lines.into_iter().enumerate() {
            let y = top_y + (i as i32) * line_height;
            if truncated && i + 1 == max_lines {
                let with_ell = format!("{line}…");
                self.draw_text_ellipsis_ex(
                    canvas,
                    &with_ell,
                    x,
                    y,
                    max_width,
                    family,
                    weight,
                    size_px,
                    gray,
                );
            } else {
                self.draw_text_ex(canvas, &line, x, y, family, weight, size_px, gray, TextAlign::Left);
            }
        }
        (count as i32) * line_height
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_wrapped(
        &mut self,
        canvas: &mut Canvas,
        text: &str,
        x: i32,
        top_y: i32,
        max_width: i32,
        line_height: i32,
        max_lines: usize,
        weight: FontWeight,
        size_px: f32,
        gray: u8,
    ) -> i32 {
        self.draw_text_wrapped_ex(
            canvas,
            text,
            x,
            top_y,
            max_width,
            line_height,
            max_lines,
            FontFamily::Sans,
            weight,
            size_px,
            gray,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_atlas_renders_serif_sans_and_mono() {
        let mut atlas = FontAtlas::new();
        let mut canvas = Canvas::new(400, 200);
        let w1 = atlas.draw_text_ex(
            &mut canvas,
            "Eidolon",
            16,
            16,
            FontFamily::Serif,
            FontWeight::Bold,
            40.0,
            0x00,
            TextAlign::Left,
        );
        let w2 = atlas.draw_text_ex(
            &mut canvas,
            "Quiet Italic",
            16,
            72,
            FontFamily::Serif,
            FontWeight::Italic,
            30.0,
            0x00,
            TextAlign::Left,
        );
        let w3 = atlas.draw_text_ex(
            &mut canvas,
            "01 / 12",
            16,
            124,
            FontFamily::Mono,
            FontWeight::Regular,
            24.0,
            0x00,
            TextAlign::Left,
        );
        assert!(w1 > 80 && w2 > 80 && w3 > 40);
        assert!(canvas.pixels().iter().any(|&p| p < 0x80));
    }

    #[test]
    fn wrap_lines_splits_long_paragraphs() {
        let mut atlas = FontAtlas::new();
        let lines = atlas.wrap_lines(
            "The quick brown fox jumps over the lazy dog on an ultra fast e-ink display.",
            320,
            FontFamily::Serif,
            FontWeight::Regular,
            28.0,
        );
        assert!(lines.len() >= 3);
    }
}
