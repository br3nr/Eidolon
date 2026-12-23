//! Composable shadcn **Lyra** UI primitives rendered directly onto `Canvas`.
//!
//! Every interactive component registers its exact rendered `Rect` into `hits`
//! so touch/stylus hit-testing can never drift from painted geometry.

pub mod theme;

use eidolon_gfx::{Canvas, FontAtlas, FontWeight, TextAlign};
use eidolon_hal::Rect;

use crate::state::{Action, HitTarget};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    /// Solid black fill, white monospace label (primary CTA / active toggle).
    Default,
    /// Muted zinc fill (`0xEE`), black border & text.
    Secondary,
    /// Pure white fill, sharp 2px black border.
    Outline,
    /// Borderless white surface with crisp text.
    Ghost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeVariant {
    Default,
    Secondary,
    Outline,
}

/// Draw a sharp `0px` Lyra button and register its hit target.
#[allow(clippy::too_many_arguments)]
pub fn button(
    canvas: &mut Canvas,
    atlas: &mut FontAtlas,
    hits: &mut Vec<HitTarget>,
    rect: Rect,
    label: &str,
    variant: ButtonVariant,
    size_px: f32,
    action: Action,
) {
    let (bg, fg, border) = match variant {
        ButtonVariant::Default => (theme::PRIMARY, theme::PRIMARY_FOREGROUND, Some(theme::PRIMARY)),
        ButtonVariant::Secondary => (
            theme::SECONDARY,
            theme::SECONDARY_FOREGROUND,
            Some(theme::BORDER_SUBTLE),
        ),
        ButtonVariant::Outline => (theme::BACKGROUND, theme::FOREGROUND, Some(theme::BORDER)),
        ButtonVariant::Ghost => (theme::BACKGROUND, theme::FOREGROUND, None),
    };

    canvas.fill_rect(rect, bg);
    if let Some(bc) = border {
        canvas.stroke_rect(rect, theme::BORDER_THIN, bc);
    }

    let text_y = rect.y + ((rect.h as i32) - (size_px.round() as i32)) / 2 - 1;
    atlas.draw_text_ex(
        canvas,
        label,
        rect.x + rect.w as i32 / 2,
        text_y,
        theme::UI_FONT,
        FontWeight::Bold,
        size_px,
        fg,
        TextAlign::Center,
    );

    hits.push(HitTarget { rect, action });
}

/// Draw a sharp `0px` Lyra badge (non-interactive metadata pill).
pub fn badge(
    canvas: &mut Canvas,
    atlas: &mut FontAtlas,
    rect: Rect,
    label: &str,
    variant: BadgeVariant,
) {
    let (bg, fg, border) = match variant {
        BadgeVariant::Default => (theme::PRIMARY, theme::PRIMARY_FOREGROUND, Some(theme::PRIMARY)),
        BadgeVariant::Secondary => (theme::MUTED, theme::FOREGROUND, Some(theme::BORDER_SUBTLE)),
        BadgeVariant::Outline => (theme::BACKGROUND, theme::FOREGROUND, Some(theme::BORDER)),
    };
    canvas.fill_rect(rect, bg);
    if let Some(bc) = border {
        canvas.stroke_rect(rect, theme::BORDER_THIN, bc);
    }
    atlas.draw_text_ex(
        canvas,
        label,
        rect.x + rect.w as i32 / 2,
        rect.y + ((rect.h as i32) - 20) / 2 - 1,
        theme::UI_FONT,
        FontWeight::Bold,
        19.0,
        fg,
        TextAlign::Center,
    );
}

/// Sharp `0px` Lyra card container.
pub fn card(canvas: &mut Canvas, rect: Rect, bg: u8, border_color: u8, thickness: u32) {
    canvas.fill_rect(rect, bg);
    canvas.stroke_rect(rect, thickness, border_color);
}

/// Sharp `0px` Lyra modal/sheet frame with hard architectural offset shadow.
pub fn dialog_frame(canvas: &mut Canvas, rect: Rect) {
    canvas.fill_rect(
        Rect::new(
            rect.x + theme::SHADOW_OFFSET,
            rect.y + theme::SHADOW_OFFSET,
            rect.w,
            rect.h,
        ),
        theme::FOREGROUND,
    );
    canvas.fill_rect(rect, theme::CARD);
    canvas.stroke_rect(rect, theme::BORDER_STRONG, theme::BORDER);
}

/// Sharp `0px` horizontal separator line.
pub fn separator(canvas: &mut Canvas, x: i32, y: i32, width: u32, strong: bool) {
    let (thick, c) = if strong {
        (theme::BORDER_THIN, theme::BORDER)
    } else {
        (theme::BORDER_THIN, theme::BORDER_SUBTLE)
    };
    canvas.draw_hline(x, y, width, thick, c);
}

/// Sharp `0px` Lyra progress bar.
pub fn progress(canvas: &mut Canvas, rect: Rect, value: f32) {
    canvas.fill_rect(rect, theme::TRACK_BG);
    canvas.stroke_rect(rect, 1, theme::BORDER);
    let fill_w = ((rect.w as f32) * value.clamp(0.0, 1.0)).round() as u32;
    if fill_w > 0 {
        canvas.fill_rect(Rect::new(rect.x, rect.y, fill_w, rect.h), theme::PRIMARY);
    }
}

/// Lyra stepped slider row with `-` / progress track / `+` controls.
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
    let title = format!("{label}  [{value:3}%]");
    atlas.draw_text_ex(
        canvas,
        &title,
        x,
        y,
        theme::UI_FONT,
        FontWeight::Bold,
        25.0,
        theme::FOREGROUND,
        TextAlign::Left,
    );

    let ctrl_y = y + 40;
    let minus_r = Rect::new(x, ctrl_y, 96, 60);
    let plus_r = Rect::new(x + width - 96, ctrl_y, 96, 60);
    button(
        canvas,
        atlas,
        hits,
        minus_r,
        "-10",
        ButtonVariant::Outline,
        24.0,
        dec,
    );
    button(
        canvas,
        atlas,
        hits,
        plus_r,
        "+10",
        ButtonVariant::Outline,
        24.0,
        inc,
    );

    let track_x = minus_r.right() + 20;
    let track_w = (plus_r.x - 20 - track_x).max(100) as u32;
    let track_r = Rect::new(track_x, ctrl_y + 17, track_w, 26);
    progress(canvas, track_r, f32::from(value) / 100.0);
}
