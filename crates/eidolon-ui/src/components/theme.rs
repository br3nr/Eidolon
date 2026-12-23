//! Paper & Ink editorial stationery design tokens for 300 PPI e-ink.
//!
//! Calm paper surfaces, whisper-thin graphite hairlines, restrained ink
//! emphasis, and classical Newsreader serif + Atkinson Hyperlegible sans
//! typography with tabular numerals reserved strictly for counts and folios.

use eidolon_gfx::{color, FontFamily};

pub const PAPER: u8 = color::WHITE;
pub const PAPER_TINT: u8 = color::SOFT_WHITE;
pub const GRID_FAINT: u8 = color::SOFT_WHITE;
pub const GRID_RULE: u8 = color::LIGHT_GRAY;
pub const HAIRLINE: u8 = color::BORDER_GRAY;
pub const GRAPHITE: u8 = color::MUTED_GRAY;
pub const SLATE: u8 = color::MID_GRAY;
pub const CHARCOAL: u8 = color::CHARCOAL;
pub const INK: u8 = color::BLACK;

pub const SERIF: FontFamily = FontFamily::Serif;
pub const SANS: FontFamily = FontFamily::Sans;
pub const NUM: FontFamily = FontFamily::Mono;
