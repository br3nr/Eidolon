//! Cached `fontdue` text rasterizer using embedded Atkinson Hyperlegible fonts.

use std::collections::HashMap;

use fontdue::{Font, FontSettings, Metrics};

use crate::canvas::Canvas;

const FONT_REGULAR: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegible-Regular.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../../../assets/fonts/AtkinsonHyperlegible-Bold.ttf");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontWeight {
    Regular,
    Bold,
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
    regular: Font,
    bold: Font,
    cache: HashMap<(FontWeight, u16, char), CachedGlyph>,
}

impl Default for FontAtlas {
    fn default() -> Self {
        Self::new()
    }
}

impl FontAtlas {
    pub fn new() -> Self {
        let regular = Font::from_bytes(FONT_REGULAR, FontSettings::default())
            .expect("embedded AtkinsonHyperlegible-Regular.ttf is valid");
        let bold = Font::from_bytes(FONT_BOLD, FontSettings::default())
            .expect("embedded AtkinsonHyperlegible-Bold.ttf is valid");
        Self {
            regular,
            bold,
            cache: HashMap::with_capacity(512),
        }
    }

    fn font(&self, weight: FontWeight) -> &Font {
        match weight {
            FontWeight::Regular => &self.regular,
            FontWeight::Bold => &self.bold,
        }
    }

    fn glyph(&mut self, weight: FontWeight, size_px: f32, ch: char) -> &CachedGlyph {
        let size_key = (size_px.round().clamp(8.0, 240.0)) as u16;
        let key = (weight, size_key, ch);
        if !self.cache.contains_key(&key) {
            let (metrics, bitmap) = self.font(weight).rasterize(ch, f32::from(size_key));
            self.cache.insert(key, CachedGlyph { metrics, bitmap });
        }
        self.cache.get(&key).expect("just inserted")
    }

    /// Measure the advance width of a single-line string in pixels.
    pub fn measure_width(&mut self, text: &str, weight: FontWeight, size_px: f32) -> i32 {
        let mut width = 0.0f32;
        for ch in text.chars() {
            width += self.glyph(weight, size_px, ch).metrics.advance_width;
        }
        width.ceil() as i32
    }

    /// Draw single-line text where `(x, top_y)` is the top-left of the line box
    /// (for `Center`/`Right`, `x` is the center or right anchor).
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
        let total_w = self.measure_width(text, weight, size_px);
        let start_x = match align {
            TextAlign::Left => x,
            TextAlign::Center => x - total_w / 2,
            TextAlign::Right => x - total_w,
        };
        let ascent = self
            .font(weight)
            .horizontal_line_metrics(size_px)
            .map(|m| m.ascent)
            .unwrap_or(size_px * 0.8);
        let baseline_y = top_y as f32 + ascent;

        let mut pen_x = start_x as f32;
        for ch in text.chars() {
            let g = self.glyph(weight, size_px, ch).clone();
            let gx = (pen_x + g.metrics.xmin as f32).round() as i32;
            let gy = (baseline_y - g.metrics.ymin as f32 - g.metrics.height as f32).round() as i32;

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

    /// Draw single-line text truncated cleanly with `...` if it exceeds `max_width`.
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
        if max_width <= 0 {
            return;
        }
        if self.measure_width(text, weight, size_px) <= max_width {
            self.draw_text(canvas, text, x, top_y, weight, size_px, gray, TextAlign::Left);
            return;
        }
        let ell = "...";
        let ell_w = self.measure_width(ell, weight, size_px);
        let budget = (max_width - ell_w).max(0);
        let mut out = String::new();
        let mut acc = 0.0f32;
        for ch in text.chars() {
            let adv = self.glyph(weight, size_px, ch).metrics.advance_width;
            if (acc + adv).ceil() as i32 > budget {
                break;
            }
            acc += adv;
            out.push(ch);
        }
        out.push_str(ell);
        self.draw_text(canvas, &out, x, top_y, weight, size_px, gray, TextAlign::Left);
    }

    /// Draw word-wrapped text up to `max_lines`, returning the total height consumed.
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
        if max_lines == 0 || max_width <= 0 {
            return 0;
        }
        let mut lines: Vec<String> = Vec::new();
        let mut current = String::new();

        for word in text.split_whitespace() {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if self.measure_width(&candidate, weight, size_px) <= max_width || current.is_empty() {
                current = candidate;
            } else {
                lines.push(current);
                current = word.to_string();
                if lines.len() == max_lines {
                    break;
                }
            }
        }
        if lines.len() < max_lines && !current.is_empty() {
            lines.push(current);
        }

        let count = lines.len();
        for (i, line) in lines.into_iter().enumerate() {
            let y = top_y + (i as i32) * line_height;
            if i + 1 == max_lines {
                self.draw_text_ellipsis(canvas, &line, x, y, max_width, weight, size_px, gray);
            } else {
                self.draw_text(canvas, &line, x, y, weight, size_px, gray, TextAlign::Left);
            }
        }
        (count as i32) * line_height
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_atlas_renders_non_empty_pixels() {
        let mut atlas = FontAtlas::new();
        let mut canvas = Canvas::new(400, 100);
        let w = atlas.draw_text(
            &mut canvas,
            "Eidolon",
            16,
            16,
            FontWeight::Bold,
            40.0,
            0x00,
            TextAlign::Left,
        );
        assert!(w > 80);
        assert!(canvas.pixels().iter().any(|&p| p < 0x80));
    }
}
