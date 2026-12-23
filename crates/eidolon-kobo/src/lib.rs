//! Kobo Sage (N778 / Allwinner B300 Sunxi) hardware backend for Eidolon.
//!
//! Compiles with full FBInk + Linux `evdev` + sysfs support on Linux targets and
//! cleanly exposes a lightweight compile-checked stub on macOS so `cargo test --workspace`
//! always works natively on developer machines.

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
