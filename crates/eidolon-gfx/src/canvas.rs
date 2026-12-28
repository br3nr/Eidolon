use anyhow::Result;
use eidolon_hal::{Display, Rect, RefreshMode, RefreshReport};

/// A dirty region pending flush to the e-ink display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirtyUpdate {
    pub rect: Rect,
    pub mode: RefreshMode,
}

/// Packed 8-bit grayscale framebuffer (`0 = black`, `255 = white`) with dirty-rect
/// tracking for minimal-area e-ink updates.
pub struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    dirty: Option<DirtyUpdate>,
    scratch: Vec<u8>,
}

impl Canvas {
    pub fn new(width: u32, height: u32) -> Self {
        let len = (width as usize) * (height as usize);
        Self {
            width,
            height,
            pixels: vec![0xFF; len],
            dirty: None,
            scratch: Vec::new(),
        }
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub fn pixels_mut(&mut self) -> &mut [u8] {
        &mut self.pixels
    }

    pub fn pending_dirty(&self) -> Option<DirtyUpdate> {
        self.dirty
    }

    pub fn mark_dirty(&mut self, rect: Rect, mode: RefreshMode) {
        let Some(clamped) = rect.clamp_to(self.width, self.height) else {
            return;
        };
        self.dirty = match self.dirty {
            None => Some(DirtyUpdate { rect: clamped, mode }),
            Some(existing) => Some(DirtyUpdate {
                rect: existing.rect.union(clamped),
                mode: existing.mode.merge(mode),
            }),
        };
    }

    pub fn mark_full_dirty(&mut self, mode: RefreshMode) {
        self.mark_dirty(self.bounds(), mode);
    }

    pub fn clear_dirty(&mut self) {
        self.dirty = None;
    }

    /// Clear the entire canvas to a grayscale value and mark full screen dirty.
    pub fn clear(&mut self, gray: u8, mode: RefreshMode) {
        self.pixels.fill(gray);
        self.mark_full_dirty(mode);
    }

    #[inline]
    pub fn set_pixel(&mut self, x: i32, y: i32, gray: u8) {
        if x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height {
            self.pixels[(y as usize) * (self.width as usize) + (x as usize)] = gray;
        }
    }

    #[inline]
    pub fn get_pixel(&self, x: i32, y: i32) -> u8 {
        if x >= 0 && y >= 0 && (x as u32) < self.width && (y as u32) < self.height {
            self.pixels[(y as usize) * (self.width as usize) + (x as usize)]
        } else {
            0xFF
        }
    }

    /// Alpha-blend a grayscale foreground value (`alpha` in `0..=255`) onto `(x, y)`.
    #[inline]
    pub fn blend_pixel(&mut self, x: i32, y: i32, fg: u8, alpha: u8) {
        if alpha == 0 {
            return;
        }
        if x < 0 || y < 0 || (x as u32) >= self.width || (y as u32) >= self.height {
            return;
        }
        let idx = (y as usize) * (self.width as usize) + (x as usize);
        if alpha == 255 {
            self.pixels[idx] = fg;
        } else {
            let bg = u32::from(self.pixels[idx]);
            let a = u32::from(alpha);
            let blended = (u32::from(fg) * a + bg * (255 - a) + 127) / 255;
            self.pixels[idx] = blended as u8;
        }
    }

    pub fn fill_rect(&mut self, rect: Rect, gray: u8) {
        let Some(r) = rect.clamp_to(self.width, self.height) else {
            return;
        };
        let stride = self.width as usize;
        if r.x == 0 && r.w == self.width {
            let start = (r.y as usize) * stride;
            let len = (r.h as usize) * stride;
            self.pixels[start..start + len].fill(gray);
            return;
        }
        let x0 = r.x as usize;
        let x1 = x0 + r.w as usize;
        for row in r.y as usize..(r.y as usize + r.h as usize) {
            let start = row * stride + x0;
            self.pixels[start..start + (x1 - x0)].fill(gray);
        }
    }

    pub fn invert_rect(&mut self, rect: Rect) {
        let Some(r) = rect.clamp_to(self.width, self.height) else {
            return;
        };
        let stride = self.width as usize;
        if r.x == 0 && r.w == self.width {
            let start = (r.y as usize) * stride;
            let len = (r.h as usize) * stride;
            for px in &mut self.pixels[start..start + len] {
                *px = !*px;
            }
            return;
        }
        let x0 = r.x as usize;
        let w = r.w as usize;
        for row in r.y as usize..(r.y as usize + r.h as usize) {
            let start = row * stride + x0;
            for px in &mut self.pixels[start..start + w] {
                *px = !*px;
            }
        }
    }

    pub fn stroke_rect(&mut self, rect: Rect, thickness: u32, gray: u8) {
        if rect.is_empty() || thickness == 0 {
            return;
        }
        let t = thickness.min(rect.w / 2).min(rect.h / 2).max(1);
        self.fill_rect(Rect::new(rect.x, rect.y, rect.w, t), gray);
        self.fill_rect(Rect::new(rect.x, rect.bottom() - t as i32, rect.w, t), gray);
        self.fill_rect(Rect::new(rect.x, rect.y, t, rect.h), gray);
        self.fill_rect(Rect::new(rect.right() - t as i32, rect.y, t, rect.h), gray);
    }

    pub fn fill_rounded_rect(&mut self, rect: Rect, radius: u32, gray: u8) {
        if rect.is_empty() {
            return;
        }
        let r = radius.min(rect.w / 2).min(rect.h / 2) as i32;
        if r <= 0 {
            self.fill_rect(rect, gray);
            return;
        }
        // Center horizontal band
        self.fill_rect(
            Rect::new(rect.x, rect.y + r, rect.w, rect.h - (r as u32) * 2),
            gray,
        );
        // Top and bottom rounded scanlines
        let r_sq = (r * r) as f32;
        for dy in 0..r {
            let cy = (r - 1 - dy) as f32 + 0.5;
            let dx = (r_sq - cy * cy).max(0.0).sqrt().round() as i32;
            let inset = (r - dx).max(0);
            let span_w = (rect.w as i32 - inset * 2).max(0) as u32;
            if span_w > 0 {
                self.fill_rect(Rect::new(rect.x + inset, rect.y + dy, span_w, 1), gray);
                self.fill_rect(
                    Rect::new(rect.x + inset, rect.bottom() - 1 - dy, span_w, 1),
                    gray,
                );
            }
        }
    }

    pub fn stroke_rounded_rect(&mut self, rect: Rect, radius: u32, thickness: u32, gray: u8) {
        if rect.is_empty() || thickness == 0 {
            return;
        }
        let r_outer = radius.min(rect.w / 2).min(rect.h / 2) as i32;
        let t = thickness as i32;
        if r_outer <= 1 {
            self.stroke_rect(rect, thickness, gray);
            return;
        }
        let r_inner = (r_outer - t).max(0);
        let ro_sq = r_outer * r_outer;
        let ri_sq = r_inner * r_inner;

        // Straight edges
        let mid_w = (rect.w as i32 - r_outer * 2).max(0) as u32;
        let mid_h = (rect.h as i32 - r_outer * 2).max(0) as u32;
        if mid_w > 0 {
            self.fill_rect(Rect::new(rect.x + r_outer, rect.y, mid_w, thickness), gray);
            self.fill_rect(
                Rect::new(rect.x + r_outer, rect.bottom() - t, mid_w, thickness),
                gray,
            );
        }
        if mid_h > 0 {
            self.fill_rect(Rect::new(rect.x, rect.y + r_outer, thickness, mid_h), gray);
            self.fill_rect(
                Rect::new(rect.right() - t, rect.y + r_outer, thickness, mid_h),
                gray,
            );
        }

        // Four rounded corners
        for dy in 0..r_outer {
            let cy = r_outer - 1 - dy;
            for dx in 0..r_outer {
                let cx = r_outer - 1 - dx;
                let dist_sq = cx * cx + cy * cy;
                if dist_sq <= ro_sq && dist_sq >= ri_sq {
                    self.set_pixel(rect.x + dx, rect.y + dy, gray);
                    self.set_pixel(rect.right() - 1 - dx, rect.y + dy, gray);
                    self.set_pixel(rect.x + dx, rect.bottom() - 1 - dy, gray);
                    self.set_pixel(rect.right() - 1 - dx, rect.bottom() - 1 - dy, gray);
                }
            }
        }
    }

    pub fn draw_hline(&mut self, x: i32, y: i32, len: u32, thickness: u32, gray: u8) {
        self.fill_rect(Rect::new(x, y, len, thickness), gray);
    }

    pub fn draw_vline(&mut self, x: i32, y: i32, len: u32, thickness: u32, gray: u8) {
        self.fill_rect(Rect::new(x, y, thickness, len), gray);
    }

    pub fn fill_circle(&mut self, cx: i32, cy: i32, radius: i32, gray: u8) {
        if radius <= 0 {
            return;
        }
        let r2 = radius * radius;
        for dy in -radius..=radius {
            let dx_max = ((r2 - dy * dy) as f32).sqrt().floor() as i32;
            self.fill_rect(
                Rect::new(cx - dx_max, cy + dy, (dx_max * 2 + 1) as u32, 1),
                gray,
            );
        }
    }

    /// Bresenham line with optional square brush thickness (handy for stylus & icons).
    pub fn draw_line(&mut self, mut x0: i32, mut y0: i32, x1: i32, y1: i32, thickness: i32, gray: u8) {
        let dx = (x1 - x0).abs();
        let sx = if x0 < x1 { 1 } else { -1 };
        let dy = -(y1 - y0).abs();
        let sy = if y0 < y1 { 1 } else { -1 };
        let mut err = dx + dy;
        let r = (thickness / 2).max(0);
        loop {
            if r == 0 {
                self.set_pixel(x0, y0, gray);
            } else {
                self.fill_circle(x0, y0, r, gray);
            }
            if x0 == x1 && y0 == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x0 += sx;
            }
            if e2 <= dx {
                err += dx;
                y0 += sy;
            }
        }
    }

    /// Copy a packed 8-bit grayscale bitmap (`src_w * src_h`) into the canvas at `(dst_x, dst_y)`.
    pub fn blit_gray8(&mut self, dst_x: i32, dst_y: i32, src_w: u32, src_h: u32, src: &[u8]) {
        let need = (src_w as usize) * (src_h as usize);
        if src_w == 0 || src_h == 0 || src.len() < need {
            return;
        }
        // Single-memcpy fast path for full-screen Reader page blits (zero row-loop overhead).
        if dst_x == 0 && dst_y == 0 && src_w == self.width && src_h == self.height {
            self.pixels.copy_from_slice(&src[..need]);
            return;
        }
        let dst_rect = Rect::new(dst_x, dst_y, src_w, src_h);
        let Some(clipped) = dst_rect.clamp_to(self.width, self.height) else {
            return;
        };
        let src_x0 = (clipped.x - dst_x) as usize;
        let src_y0 = (clipped.y - dst_y) as usize;
        let copy_w = clipped.w as usize;
        let dst_stride = self.width as usize;
        let src_stride = src_w as usize;

        for row in 0..clipped.h as usize {
            let s_off = (src_y0 + row) * src_stride + src_x0;
            let d_off = (clipped.y as usize + row) * dst_stride + (clipped.x as usize);
            self.pixels[d_off..d_off + copy_w].copy_from_slice(&src[s_off..s_off + copy_w]);
        }
    }

    /// Blit an 8-bit grayscale image scaled to fit strictly inside `dst` (never
    /// overflowing `dst` bounds). Uses zero-division 16.16 fixed-point stepping
    /// for 32-bit ARM Cortex-A7 speed (fast nearest-neighbor on upscale, crisp
    /// box-averaged downsampling on shrink), and delegates directly to `blit_gray8`
    /// when dimensions already match.
    pub fn blit_gray8_scaled(&mut self, dst: Rect, src_w: u32, src_h: u32, src: &[u8]) {
        let need = (src_w as usize) * (src_h as usize);
        if dst.w == 0 || dst.h == 0 || src_w == 0 || src_h == 0 || src.len() < need {
            return;
        }
        if dst.w == src_w && dst.h == src_h {
            self.blit_gray8(dst.x, dst.y, src_w, src_h, src);
            return;
        }
        let Some(clipped) = dst.clamp_to(self.width, self.height) else {
            return;
        };
        let dst_stride = self.width as usize;
        let src_stride = src_w as usize;
        let step_x: u32 = (((src_w as u64) << 16) / (dst.w as u64)).max(1) as u32;
        let step_y: u32 = (((src_h as u64) << 16) / (dst.h as u64)).max(1) as u32;
        let start_dx = (clipped.x - dst.x) as u32;
        let start_dy = (clipped.y - dst.y) as u32;
        let clip_x = clipped.x as usize;
        let clip_w = clipped.w as usize;

        // Fast path for upscaling or near-1:1 covers (e.g. 360x510 -> 408x578 grid covers):
        // zero divisions in the inner loop — 1 add + 1 shift per pixel (~30x faster on Cortex-A7).
        if dst.w >= src_w && dst.h >= src_h {
            let mut sy_fp = start_dy.wrapping_mul(step_y);
            let max_sx = src_w as usize - 1;
            let max_sy = src_h as usize - 1;
            for cy in 0..clipped.h as usize {
                let sy = ((sy_fp >> 16) as usize).min(max_sy);
                let s_row = &src[sy * src_stride..(sy + 1) * src_stride];
                let d_row = &mut self.pixels
                    [(clipped.y as usize + cy) * dst_stride + clip_x
                        ..(clipped.y as usize + cy) * dst_stride + clip_x + clip_w];
                let mut sx_fp = start_dx.wrapping_mul(step_x);
                for dst_px in d_row.iter_mut() {
                    let sx = ((sx_fp >> 16) as usize).min(max_sx);
                    *dst_px = s_row[sx];
                    sx_fp = sx_fp.wrapping_add(step_x);
                }
                sy_fp = sy_fp.wrapping_add(step_y);
            }
            return;
        }

        // Crisp box-averaged downsampling (e.g. 360x510 -> 102x146 desk spotlight)
        // using 16.16 fixed-point stepping with zero per-pixel 64-bit divisions.
        let mut sy_fp = start_dy.wrapping_mul(step_y);
        for cy in 0..clipped.h as usize {
            let next_sy_fp = sy_fp.wrapping_add(step_y);
            let sy0 = ((sy_fp >> 16) as usize).min(src_h as usize - 1);
            let sy1 = ((next_sy_fp >> 16) as usize).max(sy0 + 1).min(src_h as usize);
            let d_row = (clipped.y as usize + cy) * dst_stride + clip_x;
            let mut sx_fp = start_dx.wrapping_mul(step_x);

            for cx in 0..clip_w {
                let next_sx_fp = sx_fp.wrapping_add(step_x);
                let sx0 = ((sx_fp >> 16) as usize).min(src_w as usize - 1);
                let sx1 = ((next_sx_fp >> 16) as usize).max(sx0 + 1).min(src_w as usize);

                let mut sum = 0u32;
                let mut cnt = 0u32;
                for sy in sy0..sy1 {
                    let s_off = sy * src_stride;
                    for sx in sx0..sx1 {
                        sum += u32::from(src[s_off + sx]);
                        cnt += 1;
                    }
                }
                self.pixels[d_row + cx] = (sum / cnt.max(1)) as u8;
                sx_fp = next_sx_fp;
            }
            sy_fp = next_sy_fp;
        }
    }

    /// Extract a tightly packed sub-region into the internal scratch buffer and
    /// push it to the display with the accumulated dirty refresh mode.
    pub fn flush(&mut self, display: &mut dyn Display) -> Result<Option<RefreshReport>> {
        let Some(update) = self.dirty.take() else {
            return Ok(None);
        };
        let r = update.rect;
        let stride = self.width as usize;
        let row_bytes = r.w as usize;
        let total = row_bytes * (r.h as usize);

        if r.x == 0 && r.w == self.width {
            // Fast path: full-width slice needs zero extra copy!
            let start = (r.y as usize) * stride;
            let slice = &self.pixels[start..start + total];
            return Ok(Some(display.blit_gray8(r, slice, update.mode)?));
        }

        self.scratch.clear();
        self.scratch.reserve(total);
        for row in r.y as usize..(r.y as usize + r.h as usize) {
            let start = row * stride + (r.x as usize);
            self.scratch.extend_from_slice(&self.pixels[start..start + row_bytes]);
        }
        Ok(Some(display.blit_gray8(r, &self.scratch, update.mode)?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_tracking_unions_and_merges_modes() {
        let mut c = Canvas::new(100, 100);
        assert!(c.pending_dirty().is_none());
        c.mark_dirty(Rect::new(10, 10, 20, 20), RefreshMode::FastA2);
        c.mark_dirty(Rect::new(40, 20, 10, 30), RefreshMode::FastDu);
        let dirty = c.pending_dirty().unwrap();
        assert_eq!(dirty.rect, Rect::new(10, 10, 40, 40));
        assert_eq!(dirty.mode, RefreshMode::FastDu);
    }

    #[test]
    fn blit_clips_safely() {
        let mut c = Canvas::new(16, 16);
        let src = vec![0x40u8; 8 * 8];
        c.blit_gray8(12, 12, 8, 8, &src);
        assert_eq!(c.get_pixel(12, 12), 0x40);
        assert_eq!(c.get_pixel(15, 15), 0x40);
        assert_eq!(c.get_pixel(11, 12), 0xFF);
    }
}
