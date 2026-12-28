//! Quiet, paper-first stationery UI primitives rendered directly onto `Canvas`.
//!
//! Avoids heavy boxed buttons and badge clutter in favor of open whitespace,
//! 1px graphite hairlines, crisp editorial typography, and restrained ink accents.

pub mod theme;

use eidolon_gfx::{Canvas, FontAtlas, FontWeight, TextAlign};
use eidolon_hal::Rect;

use crate::state::{Action, HitTarget};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyle {
    /// Quiet bare-paper text link; underlined in crisp ink when active.
    Quiet,
    /// Whisper-thin 1px graphite frame on white paper.
    Hairline,
    /// Restrained solid charcoal fill (reserved for a single primary CTA).
    Ink,
    /// Soft paper tint (`0xEE`) with subtle hairline border.
    Tinted,
}

/// Draw a quiet stationery button and register its exact touch hit target.
#[allow(clippy::too_many_arguments)]
pub fn button(
    canvas: &mut Canvas,
    atlas: &mut FontAtlas,
    hits: &mut Vec<HitTarget>,
    rect: Rect,
    label: &str,
    style: ButtonStyle,
    size_px: f32,
    action: Action,
) {
    let (bg, fg, border, weight) = match style {
        ButtonStyle::Quiet => (None, theme::INK, None, FontWeight::Regular),
        ButtonStyle::Hairline => (
            Some(theme::PAPER),
            theme::INK,
            Some(theme::HAIRLINE),
            FontWeight::Regular,
        ),
        ButtonStyle::Ink => (
            Some(theme::CHARCOAL),
            theme::PAPER,
            Some(theme::INK),
            FontWeight::Bold,
        ),
        ButtonStyle::Tinted => (
            Some(theme::PAPER_TINT),
            theme::INK,
            Some(theme::HAIRLINE),
            FontWeight::Regular,
        ),
    };

    if let Some(fill) = bg {
        canvas.fill_rect(rect, fill);
    }
    if let Some(bc) = border {
        canvas.stroke_rect(rect, 1, bc);
    }

    let text_y = rect.y + ((rect.h as i32) - (size_px.round() as i32)) / 2 - 2;
    atlas.draw_text_ex(
        canvas,
        label,
        rect.x + rect.w as i32 / 2,
        text_y,
        theme::SANS,
        weight,
        size_px,
        fg,
        TextAlign::Center,
    );

    hits.push(HitTarget { rect, action });
}

/// Quiet editorial navigation/filter word resting directly on paper.
/// Active state uses crisp black ink + a delicate bottom ink rule.
#[allow(clippy::too_many_arguments)]
pub fn nav_item(
    canvas: &mut Canvas,
    atlas: &mut FontAtlas,
    hits: &mut Vec<HitTarget>,
    rect: Rect,
    label: &str,
    active: bool,
    size_px: f32,
    action: Action,
) {
    let fg = if active { theme::INK } else { theme::SLATE };
    let weight = if active {
        FontWeight::Bold
    } else {
        FontWeight::Regular
    };
    let text_w = atlas.measure_width_ex(label, theme::SANS, weight, size_px);
    let cx = rect.x + rect.w as i32 / 2;
    let ty = rect.y + ((rect.h as i32) - (size_px.round() as i32)) / 2 - 2;
    atlas.draw_text_ex(
        canvas,
        label,
        cx,
        ty,
        theme::SANS,
        weight,
        size_px,
        fg,
        TextAlign::Center,
    );
    if active {
        let line_w = (text_w + 8).max(24) as u32;
        canvas.fill_rect(
            Rect::new(cx - (line_w as i32) / 2, rect.bottom() - 4, line_w, 3),
            theme::INK,
        );
    }
    hits.push(HitTarget { rect, action });
}

/// Quiet filter/tool word with a small ink marker dot when active.
#[allow(clippy::too_many_arguments)]
pub fn marker_item(
    canvas: &mut Canvas,
    atlas: &mut FontAtlas,
    hits: &mut Vec<HitTarget>,
    rect: Rect,
    label: &str,
    active: bool,
    size_px: f32,
    action: Action,
) {
    let fg = if active { theme::INK } else { theme::SLATE };
    let weight = if active {
        FontWeight::Bold
    } else {
        FontWeight::Regular
    };
    let text_w = atlas.measure_width_ex(label, theme::SANS, weight, size_px);
    let ty = rect.y + ((rect.h as i32) - (size_px.round() as i32)) / 2 - 2;
    let start_x = rect.x + (rect.w as i32 - text_w) / 2;

    if active {
        // Tiny 6×6 stationery ink square dot immediately left of label
        canvas.fill_rect(
            Rect::new(start_x - 16, rect.y + rect.h as i32 / 2 - 3, 6, 6),
            theme::INK,
        );
    }
    atlas.draw_text_ex(
        canvas,
        label,
        start_x,
        ty,
        theme::SANS,
        weight,
        size_px,
        fg,
        TextAlign::Left,
    );
    hits.push(HitTarget { rect, action });
}

/// Classic fine-print double-hairline paper sheet (outer 2px ink + 8px inset 1px hairline).
pub fn paper_sheet(canvas: &mut Canvas, rect: Rect) {
    canvas.fill_rect(rect, theme::PAPER);
    canvas.stroke_rect(rect, 2, theme::INK);
    canvas.stroke_rect(rect.inset(8, 8), 1, theme::HAIRLINE);
}

/// Subtle 1px horizontal graphite rule.
pub fn rule(canvas: &mut Canvas, x: i32, y: i32, width: u32) {
    canvas.draw_hline(x, y, width, 1, theme::HAIRLINE);
}

/// Crisp 2px ink horizontal rule.
pub fn ink_rule(canvas: &mut Canvas, x: i32, y: i32, width: u32) {
    canvas.draw_hline(x, y, width, 2, theme::INK);
}

/// Classic fine-press double hairline rule (2px ink + 2px paper gap + 1px hairline).
pub fn double_rule(canvas: &mut Canvas, x: i32, y: i32, width: u32) {
    canvas.draw_hline(x, y, width, 2, theme::INK);
    canvas.draw_hline(x, y + 4, width, 1, theme::HAIRLINE);
}

/// Subtle printmaker corner registration ticks around `rect` (clean open edges).
pub fn corner_ticks(canvas: &mut Canvas, rect: Rect, len: u32, gray: u8) {
    let l = len.min(rect.w / 3).min(rect.h / 3);
    // Top-left
    canvas.draw_hline(rect.x, rect.y, l, 1, gray);
    canvas.draw_vline(rect.x, rect.y, l, 1, gray);
    // Top-right
    canvas.draw_hline(rect.right() - l as i32, rect.y, l, 1, gray);
    canvas.draw_vline(rect.right() - 1, rect.y, l, 1, gray);
    // Bottom-left
    canvas.draw_hline(rect.x, rect.bottom() - 1, l, 1, gray);
    canvas.draw_vline(rect.x, rect.bottom() - l as i32, l, 1, gray);
    // Bottom-right
    canvas.draw_hline(rect.right() - l as i32, rect.bottom() - 1, l, 1, gray);
    canvas.draw_vline(rect.right() - 1, rect.bottom() - l as i32, l, 1, gray);
}

/// Tactile crisp hard-edge printed book-block depth (2px ink edge + 1px fore-edge page line).
pub fn book_edge_shadow(canvas: &mut Canvas, rect: Rect) {
    // Hard 2px right & bottom shadow offset
    canvas.fill_rect(Rect::new(rect.right(), rect.y + 4, 3, rect.h - 2), theme::CHARCOAL);
    canvas.fill_rect(Rect::new(rect.x + 4, rect.bottom(), rect.w - 1, 3), theme::CHARCOAL);
    // Delicate 1px paper fore-edge accent
    canvas.draw_vline(rect.right() + 5, rect.y + 8, rect.h.saturating_sub(8), 1, theme::HAIRLINE);
}

/// Crisp 1px drafted battery cell (28x14) with proportional ink charge fill.
pub fn battery_glyph(canvas: &mut Canvas, x: i32, y: i32, percent: u8, charging: bool) {
    let body = Rect::new(x, y, 28, 14);
    canvas.stroke_rect(body, 1, theme::SLATE);
    // Positive terminal nub
    canvas.fill_rect(Rect::new(body.right(), y + 4, 3, 6), theme::SLATE);
    let inner_w = 22u32;
    let fill_w = ((u32::from(percent.min(100)) * inner_w) + 50) / 100;
    if fill_w > 0 {
        let shade = if charging || percent <= 15 {
            theme::INK
        } else {
            theme::CHARCOAL
        };
        canvas.fill_rect(Rect::new(x + 3, y + 3, fill_w.min(inner_w), 8), shade);
    }
}

/// Minimalist 3-bar ascending signal mark for active Wi-Fi radio.
pub fn wifi_glyph(canvas: &mut Canvas, x: i32, y: i32, active: bool) {
    let shade = if active { theme::INK } else { theme::HAIRLINE };
    canvas.fill_rect(Rect::new(x, y + 8, 3, 6), shade);
    canvas.fill_rect(Rect::new(x + 5, y + 4, 3, 10), shade);
    canvas.fill_rect(Rect::new(x + 10, y, 3, 14), shade);
}

/// Subtle dotted editorial leader line.
pub fn dotted_rule(canvas: &mut Canvas, x: i32, y: i32, width: u32) {
    let mut px = x;
    let end = x + width as i32;
    while px < end {
        canvas.fill_rect(Rect::new(px, y, 2, 1), theme::GRAPHITE);
        px += 8;
    }
}

/// Whisper-thin 3px reading progress thread.
pub fn progress_thread(canvas: &mut Canvas, rect: Rect, value: f32) {
    canvas.fill_rect(rect, theme::GRID_RULE);
    let fill_w = ((rect.w as f32) * value.clamp(0.0, 1.0)).round() as u32;
    if fill_w > 0 {
        canvas.fill_rect(Rect::new(rect.x, rect.y, fill_w, rect.h), theme::INK);
    }
}

/// Quiet stepped slider row with `-` / hairline scale / `+` controls.
#[allow(clippy::too_many_arguments)]
pub fn slider_row(
    canvas: &mut Canvas,
    atlas: &mut FontAtlas,
    hits: &mut Vec<HitTarget>,
    x: i32,
    y: i32,
    width: i32,
    label: &str,
    value: u8,
    dec: Action,
    inc: Action,
) {
    atlas.draw_text_ex(
        canvas,
        label,
        x,
        y,
        theme::SERIF,
        FontWeight::Bold,
        28.0,
        theme::INK,
        TextAlign::Left,
    );
    atlas.draw_text_ex(
        canvas,
        &format!("{value}%"),
        x + width,
        y + 3,
        theme::SERIF,
        FontWeight::Regular,
        24.0,
        theme::SLATE,
        TextAlign::Right,
    );

    let ctrl_y = y + 46;
    let minus_r = Rect::new(x, ctrl_y, 84, 52);
    let plus_r = Rect::new(x + width - 84, ctrl_y, 84, 52);
    button(
        canvas,
        atlas,
        hits,
        minus_r,
        "−",
        ButtonStyle::Hairline,
        28.0,
        dec,
    );
    button(
        canvas,
        atlas,
        hits,
        plus_r,
        "+",
        ButtonStyle::Hairline,
        28.0,
        inc,
    );

    let track_x = minus_r.right() + 24;
    let track_w = (plus_r.x - 24 - track_x).max(100) as u32;
    // Clean graduated ruler track with 10% ticks
    let cy = ctrl_y + 26;
    canvas.draw_hline(track_x, cy, track_w, 2, theme::GRID_RULE);
    for step in 0..=10 {
        let tx = track_x + (track_w as i32 * step) / 10;
        let tick_h = if step % 5 == 0 { 14 } else { 8 };
        canvas.draw_vline(tx, cy - tick_h / 2, tick_h as u32, 1, theme::GRAPHITE);
    }
    let fill_w = ((track_w as f32) * (f32::from(value.min(100)) / 100.0)).round() as u32;
    canvas.draw_hline(track_x, cy - 1, fill_w, 4, theme::INK);
    let knob_x = track_x + fill_w as i32;
    canvas.fill_rect(Rect::new(knob_x - 5, cy - 11, 10, 22), theme::INK);
}
