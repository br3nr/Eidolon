//! shadcn **Lyra** design system tokens adapted for 300 PPI 16-level e-ink.
//!
//! Signature Lyra traits:
//! - Strict `0px` border radius (boxy, geometric, ultra-crisp on e-ink)
//! - JetBrains Mono for all UI chrome, buttons, badges, tabs, and telemetry
//! - Atkinson Hyperlegible for book titles and long-form reading copy
//! - High-contrast Neutral/Zinc monochrome palette with sharp architectural borders

use eidolon_gfx::{color, FontFamily};

pub const RADIUS: u32 = 0;
pub const BORDER_THIN: u32 = 2;
pub const BORDER_STRONG: u32 = 3;
pub const SHADOW_OFFSET: i32 = 8;

pub const BACKGROUND: u8 = color::WHITE;
pub const FOREGROUND: u8 = color::BLACK;
pub const CARD: u8 = color::WHITE;
pub const MUTED: u8 = color::SOFT_WHITE;
pub const MUTED_FOREGROUND: u8 = color::DARK_GRAY;
pub const SUBTLE_FOREGROUND: u8 = color::MID_GRAY;
pub const BORDER: u8 = color::BLACK;
pub const BORDER_SUBTLE: u8 = color::BORDER_GRAY;

pub const PRIMARY: u8 = color::BLACK;
pub const PRIMARY_FOREGROUND: u8 = color::WHITE;
pub const SECONDARY: u8 = color::SOFT_WHITE;
pub const SECONDARY_FOREGROUND: u8 = color::BLACK;
pub const TRACK_BG: u8 = color::LIGHT_GRAY;

pub const UI_FONT: FontFamily = FontFamily::Mono;
pub const BODY_FONT: FontFamily = FontFamily::Sans;
