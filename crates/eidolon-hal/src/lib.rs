//! Hardware Abstraction Layer (HAL) for Eidolon.
//!
//! All UI, library, reader, note-taking, and addon crates talk strictly to the
//! traits and types defined here so the macOS simulator (`eidolon-sim`) and the
//! Kobo Sage backend (`eidolon-kobo`) run identical application code.

use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};

/// Native Kobo Sage (N778) screen width in pixels (portrait).
pub const SAGE_WIDTH: u32 = 1440;
/// Native Kobo Sage (N778) screen height in pixels (portrait).
pub const SAGE_HEIGHT: u32 = 1920;
/// Native Kobo Sage screen DPI.
pub const SAGE_DPI: u32 = 300;

/// Axis-aligned pixel rectangle in screen coordinates `(x, y, width, height)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: u32, h: u32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }

    pub const fn right(&self) -> i32 {
        self.x.saturating_add(self.w as i32)
    }

    pub const fn bottom(&self) -> i32 {
        self.y.saturating_add(self.h as i32)
    }

    pub const fn contains(&self, px: i32, py: i32) -> bool {
        !self.is_empty()
            && px >= self.x
            && py >= self.y
            && px < self.right()
            && py < self.bottom()
    }

    pub fn inset(&self, dx: i32, dy: i32) -> Self {
        let nx = self.x + dx;
        let ny = self.y + dy;
        let nw = (self.w as i32 - dx * 2).max(0) as u32;
        let nh = (self.h as i32 - dy * 2).max(0) as u32;
        Self::new(nx, ny, nw, nh)
    }

    /// Clip this rectangle to `(0..max_w, 0..max_h)`.
    pub fn clamp_to(&self, max_w: u32, max_h: u32) -> Option<Self> {
        let x0 = self.x.clamp(0, max_w as i32);
        let y0 = self.y.clamp(0, max_h as i32);
        let x1 = self.right().clamp(0, max_w as i32);
        let y1 = self.bottom().clamp(0, max_h as i32);
        if x1 <= x0 || y1 <= y0 {
            None
        } else {
            Some(Self::new(x0, y0, (x1 - x0) as u32, (y1 - y0) as u32))
        }
    }

    /// Bounding union of two non-empty rectangles.
    pub fn union(&self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return *self;
        }
        let x0 = self.x.min(other.x);
        let y0 = self.y.min(other.y);
        let x1 = self.right().max(other.right());
        let y1 = self.bottom().max(other.bottom());
        Self::new(x0, y0, (x1 - x0) as u32, (y1 - y0) as u32)
    }

    pub fn area(&self) -> u64 {
        u64::from(self.w) * u64::from(self.h)
    }
}

/// Explicit e-ink waveform refresh strategy.
///
/// Every UI or reader draw pass declares the fastest acceptable waveform so
/// menus, taps, and stylus strokes stay ultra-snappy while full clearing
/// flashes happen only when needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum RefreshMode {
    /// Fastest 1-bit monochrome transition (~100-120 ms, `WFM_A2`).
    /// Ideal for live stylus strokes, rapid key taps, and high-contrast toggles.
    FastA2,
    /// Fast monochrome transition from any shade to B&W (~180-260 ms, `WFM_DU`).
    /// Ideal for menu clicks, focus highlights, and button state changes.
    FastDu,
    /// Partial grayscale update without flashing (~300-450 ms, `WFM_GL16`).
    /// Ideal for crisp text page turns and anti-aliased UI cards.
    PartialGray,
    /// Full high-fidelity grayscale flash (~450 ms, `WFM_GC16` + flashing).
    /// Clears accumulated e-ink ghosting on demand or every N page turns.
    FullClear,
}

impl RefreshMode {
    /// Returns the higher-fidelity (stronger) of two refresh modes when merging
    /// multiple dirty regions in one frame.
    pub fn merge(self, other: Self) -> Self {
        self.max(other)
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::FastA2 => "A2",
            Self::FastDu => "DU",
            Self::PartialGray => "GL16",
            Self::FullClear => "GC16",
        }
    }
}

/// Physical buttons present on the Kobo Sage (and mapped keys in simulator).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Button {
    PageNext,
    PagePrev,
    Power,
    /// Magnetic sleep cover opened (wakes from Sleep; ignored while awake).
    Wake,
    Home,
    Back,
}

/// Capacitive touch contact phase.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TouchPhase {
    Down,
    Move,
    Up,
}

/// Active stylus (MPP 2.0 on Kobo Sage) event payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StylusEvent {
    pub x: i32,
    pub y: i32,
    /// Normalized pressure `0..=4095`.
    pub pressure: u16,
    /// Side button / highlighter pressed.
    pub side_button: bool,
    /// Eraser button / tail active.
    pub eraser: bool,
    pub phase: TouchPhase,
}

/// Unified input events delivered to the Eidolon application loop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputEvent {
    Touch {
        x: i32,
        y: i32,
        phase: TouchPhase,
    },
    Stylus(StylusEvent),
    ButtonDown(Button),
    ButtonUp(Button),
    /// Request graceful shutdown (e.g., SIGTERM or simulator quit).
    Quit,
}

/// Basic telemetry and device identification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    pub model: String,
    pub width: u32,
    pub height: u32,
    pub dpi: u32,
    pub is_sunxi: bool,
    pub backend: String,
}

/// Runtime battery & system status snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SystemStatus {
    /// Battery level `0..=100`.
    pub battery_percent: u8,
    pub charging: bool,
    /// True when a USB cable / host is detected via Kobo PMIC sysfs.
    pub usb_connected: bool,
    /// Frontlight brightness `0..=100`.
    pub frontlight_brightness: u8,
    /// ComfortLight warmth `0..=100` (0 = cool white, 100 = warm amber).
    pub frontlight_warmth: u8,
    pub wifi_enabled: bool,
}

impl Default for SystemStatus {
    fn default() -> Self {
        Self {
            battery_percent: 87,
            charging: false,
            usb_connected: false,
            frontlight_brightness: 35,
            frontlight_warmth: 25,
            wifi_enabled: false,
        }
    }
}

/// Metrics returned after pushing a region to the e-ink display.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RefreshReport {
    pub region: Rect,
    pub mode: RefreshMode,
    pub duration: Duration,
}

/// Display backend abstraction (implemented by `eidolon-kobo` and `eidolon-sim`).
pub trait Display {
    fn width(&self) -> u32;
    fn height(&self) -> u32;
    fn device_info(&self) -> DeviceInfo;

    /// Blit a packed 8-bit grayscale sub-buffer (`region.w * region.h` bytes,
    /// `0 = black`, `255 = white`) to `region` and trigger the requested e-ink
    /// waveform refresh.
    fn blit_gray8(
        &mut self,
        region: Rect,
        pixels: &[u8],
        mode: RefreshMode,
    ) -> Result<RefreshReport>;

    /// Trigger an explicit full-screen refresh without altering pixels.
    fn full_refresh(&mut self) -> Result<RefreshReport>;
}

/// Input backend abstraction (touch, physical buttons, MPP 2.0 stylus).
pub trait InputSource {
    /// Block up to `timeout` waiting for the next input event.
    fn poll_event(&mut self, timeout: Duration) -> Result<Option<InputEvent>>;

    /// Return a human-readable summary of discovered input devices for the
    /// on-device hardware probe screen.
    fn probe_summary(&self) -> Vec<String> {
        Vec::new()
    }
}

/// Platform controls for lighting, Wi-Fi, battery, and power state.
pub trait SystemControl {
    fn status(&self) -> SystemStatus;
    fn set_frontlight(&mut self, brightness: u8, warmth: u8) -> Result<()>;
    fn set_wifi(&mut self, enabled: bool) -> Result<()>;
    /// Enter hardware suspend-to-RAM. Returns `Ok(true)` if the device actually
    /// suspended and later resumed from hardware wake, or `Ok(false)` if running
    /// in simulator or the kernel aborted suspend early (so UI should stay locked).
    fn request_sleep(&mut self) -> Result<bool>;
    /// Current LAN IPv4 address (e.g. `192.168.1.42`) when Wi-Fi is connected.
    fn local_ip(&self) -> Option<String> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_clamp_and_union() {
        let r = Rect::new(-10, 5, 30, 20);
        let clamped = r.clamp_to(100, 100).unwrap();
        assert_eq!(clamped, Rect::new(0, 5, 20, 20));
        assert!(clamped.contains(0, 5));
        assert!(!clamped.contains(20, 5));

        let a = Rect::new(10, 10, 20, 20);
        let b = Rect::new(25, 40, 10, 15);
        assert_eq!(a.union(b), Rect::new(10, 10, 25, 45));
    }

    #[test]
    fn refresh_mode_merge_picks_stronger() {
        assert_eq!(RefreshMode::FastA2.merge(RefreshMode::FastDu), RefreshMode::FastDu);
        assert_eq!(RefreshMode::FastDu.merge(RefreshMode::PartialGray), RefreshMode::PartialGray);
        assert_eq!(RefreshMode::PartialGray.merge(RefreshMode::FullClear), RefreshMode::FullClear);
    }
}
