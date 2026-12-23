//! Pure-Rust 8-bit grayscale e-ink graphics engine for Eidolon.
//!
//! Optimized for the Kobo Sage (`1440×1920`, 300 PPI, 16-level grayscale) with
//! dirty-rectangle tracking, explicit waveform routing, fast cached `fontdue`
//! typography (Atkinson Hyperlegible + JetBrains Mono for shadcn Lyra), and
//! e-ink dithering.

pub mod canvas;
pub mod dither;
pub mod text;

pub use canvas::{Canvas, DirtyUpdate};
pub use dither::{atkinson_1bit, floyd_steinberg_4bit, quantize_4bit};
pub use text::{FontAtlas, FontFamily, FontWeight, TextAlign};

/// Standard e-ink 8-bit grayscale palette constants (aligned to 4-bit e-ink levels).
pub mod color {
    pub const BLACK: u8 = 0x00;
    pub const CHARCOAL: u8 = 0x22;
    pub const DARK_GRAY: u8 = 0x44;
    pub const MID_GRAY: u8 = 0x66;
    pub const MUTED_GRAY: u8 = 0x88;
    pub const BORDER_GRAY: u8 = 0xAA;
    pub const LIGHT_GRAY: u8 = 0xCC;
    pub const SOFT_WHITE: u8 = 0xEE;
    pub const WHITE: u8 = 0xFF;
}
