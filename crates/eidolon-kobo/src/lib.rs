//! Kobo Sage (N778 / Allwinner B300 Sunxi) hardware backend for Eidolon.
//!
//! Includes a platform-independent coordinate transform module (`coords`) so
//! Kobo Sage touch/stylus axis mapping is unit-tested natively on macOS too.

pub mod coords;

#[cfg(target_os = "linux")]
pub mod display;
#[cfg(target_os = "linux")]
pub mod input;
#[cfg(target_os = "linux")]
pub mod system;

#[cfg(target_os = "linux")]
pub use display::KoboDisplay;
#[cfg(target_os = "linux")]
pub use input::KoboInput;
#[cfg(target_os = "linux")]
pub use system::KoboSystem;

/// Check whether this binary was built with the live Kobo Linux HAL enabled.
pub const fn is_kobo_target() -> bool {
    cfg!(target_os = "linux")
}
