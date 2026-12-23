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

/// Fast glyph-cached font renderer with zero runtime filesystem dependencies.
pub struct FontAtlas {
    serif_regular: Font,
    serif_bold: Font,
    serif_italic: Font,
    sans_regular: Font,
    sans_bold: Font,
    mono_regular: Font,
    mono_bold: Font,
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
            cache: HashMap::with_capacity(1536),
        }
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
        }
    }

    fn glyph(
        &mut self,
        family: FontFamily,
        weight: FontWeight,
        size_px: f32,
        ch: char,
    ) -> &CachedGlyph {
        let size_key = (size_px.round().clamp(8.0, 240.0)) as u16;
        let key = (family, weight, size_key, ch);
        if !self.cache.contains_key(&key) {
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
        let total_w = self.measure_width_ex(text, family, weight, size_px);
        let start_x = match align {
            TextAlign::Left => x,
            TextAlign::Center => x - total_w / 2,
            TextAlign::Right => x - total_w,
        };
        let ascent = self
            .font(family, weight)
            .horizontal_line_metrics(size_px)
            .map(|m| m.ascent)
            .unwrap_or(size_px * 0.8);
        let baseline_y = top_y as f32 + ascent;

        let mut pen_x = start_x as f32;
        for ch in text.chars() {
            let g = self.glyph(family, weight, size_px, ch).clone();
            let gx = (pen_x + g.metrics.xmin as f32).round() as i32;
            let gy =
                (baseline_y - g.metrics.ymin as f32 - g.metrics.height as f32).round() as i32;

            for row in 0..g.metrics.height {
                let row_off = row * g.metrics.width;
                for col in 0..g.metrics.width {
                    let alpha = g.bitmap[row_off + col];
                    if alpha > 8 {
                        canvas.blend_pixel(gx + col as i32, gy + row as i32, gray, alpha);
                    }
                }
            }
            pen_x += g.metrics.advance_width;
        }
        total_w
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
