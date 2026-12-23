//! macOS headless `1440×1920` e-ink simulator & PNG snapshot harness.
//!
//! Implements `Display`, `InputSource`, and `SystemControl` so every UI screen,
//! dirty-rectangle update, waveform selection, and stylus stroke can be tested
//! and visually inspected on macOS without needing physical Kobo hardware.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use eidolon_hal::{
    DeviceInfo, Display, InputEvent, InputSource, Rect, RefreshMode, RefreshReport, SystemControl,
    SystemStatus, SAGE_DPI, SAGE_HEIGHT, SAGE_WIDTH,
};

/// In-memory `1440×1920` 8-bit grayscale display simulator with refresh logging.
pub struct SimDisplay {
    width: u32,
    height: u32,
    framebuffer: Vec<u8>,
    pub history: Vec<RefreshReport>,
}

impl Default for SimDisplay {
    fn default() -> Self {
        Self::new(SAGE_WIDTH, SAGE_HEIGHT)
    }
}

impl SimDisplay {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            framebuffer: vec![0xFF; (width as usize) * (height as usize)],
            history: Vec::new(),
        }
    }

    pub fn framebuffer(&self) -> &[u8] {
        &self.framebuffer
    }

    /// Save the current simulated e-ink framebuffer as an 8-bit grayscale PNG.
    pub fn save_png(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = File::create(path)
            .with_context(|| format!("failed to create snapshot {}", path.display()))?;
        let writer = BufWriter::new(file);
        let mut encoder = png::Encoder::new(writer, self.width, self.height);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut png_writer = encoder.write_header()?;
        png_writer.write_image_data(&self.framebuffer)?;
        Ok(())
    }
}

impl Display for SimDisplay {
    fn width(&self) -> u32 {
        self.width
    }

    fn height(&self) -> u32 {
        self.height
    }

    fn device_info(&self) -> DeviceInfo {
        DeviceInfo {
            model: "Kobo Sage (Simulated N778)".to_string(),
            width: self.width,
            height: self.height,
            dpi: SAGE_DPI,
            is_sunxi: false,
            backend: "eidolon-sim (macOS 1440x1920 Gray8)".to_string(),
        }
    }

    fn blit_gray8(
        &mut self,
        region: Rect,
        pixels: &[u8],
        mode: RefreshMode,
    ) -> Result<RefreshReport> {
        let t0 = Instant::now();
        let Some(clamped) = region.clamp_to(self.width, self.height) else {
            return Ok(RefreshReport {
                region,
                mode,
                duration: t0.elapsed(),
            });
        };
        let expected = (region.w as usize) * (region.h as usize);
        if pixels.len() < expected {
            anyhow::bail!(
                "blit_gray8 buffer too small: got {} bytes, need {} for {}x{}",
                pixels.len(),
                expected,
                region.w,
                region.h
            );
        }
        let dst_stride = self.width as usize;
        let src_stride = region.w as usize;
        let sx0 = (clamped.x - region.x) as usize;
        let sy0 = (clamped.y - region.y) as usize;
        let copy_w = clamped.w as usize;

        for row in 0..clamped.h as usize {
            let s_off = (sy0 + row) * src_stride + sx0;
            let d_off = (clamped.y as usize + row) * dst_stride + (clamped.x as usize);
            self.framebuffer[d_off..d_off + copy_w]
                .copy_from_slice(&pixels[s_off..s_off + copy_w]);
        }

        let report = RefreshReport {
            region: clamped,
            mode,
            duration: t0.elapsed(),
        };
        self.history.push(report);
        Ok(report)
    }

    fn full_refresh(&mut self) -> Result<RefreshReport> {
        let report = RefreshReport {
            region: Rect::new(0, 0, self.width, self.height),
            mode: RefreshMode::FullClear,
            duration: Duration::from_millis(1),
        };
        self.history.push(report);
        Ok(report)
    }
}

/// Scriptable input queue for automated UI journeys and visual regression tests.
#[derive(Default)]
pub struct SimInput {
    queue: VecDeque<InputEvent>,
}

impl SimInput {
    pub fn new(events: impl IntoIterator<Item = InputEvent>) -> Self {
        Self {
            queue: events.into_iter().collect(),
        }
    }

    pub fn push(&mut self, ev: InputEvent) {
        self.queue.push_back(ev);
    }
}

impl InputSource for SimInput {
    fn poll_event(&mut self, _timeout: Duration) -> Result<Option<InputEvent>> {
        Ok(self.queue.pop_front())
    }

    fn probe_summary(&self) -> Vec<String> {
        vec![
            "/dev/input/event0 (sim): Kobo Sage Power & Page Buttons".to_string(),
            "/dev/input/event1 (sim): Elan Capacitive Touch (1440x1920)".to_string(),
            "/dev/input/event2 (sim): MPP 2.0 Active Stylus (4096 pressure)".to_string(),
        ]
    }
}

/// Simulated Kobo Sage system status & frontlight/Wi-Fi controller.
#[derive(Default)]
pub struct SimSystem {
    pub status: SystemStatus,
    pub sleep_requests: u32,
}

impl SimSystem {
    pub fn set_usb_connected(&mut self, connected: bool) {
        self.status.usb_connected = connected;
        self.status.charging = connected;
    }
}

impl SystemControl for SimSystem {
    fn status(&self) -> SystemStatus {
        self.status
    }

    fn set_frontlight(&mut self, brightness: u8, warmth: u8) -> Result<()> {
        self.status.frontlight_brightness = brightness.min(100);
        self.status.frontlight_warmth = warmth.min(100);
        Ok(())
    }

    fn set_wifi(&mut self, enabled: bool) -> Result<()> {
        self.status.wifi_enabled = enabled;
        Ok(())
    }

    fn request_sleep(&mut self) -> Result<bool> {
        self.sleep_requests += 1;
        Ok(false)
    }

    fn local_ip(&self) -> Option<String> {
        if self.status.wifi_enabled {
            Some("192.168.1.42".to_string())
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sim_display_blits_and_records_history() {
        let mut disp = SimDisplay::new(100, 100);
        let patch = vec![0x33u8; 20 * 10];
        let report = disp
            .blit_gray8(Rect::new(10, 15, 20, 10), &patch, RefreshMode::FastA2)
            .unwrap();
        assert_eq!(report.mode, RefreshMode::FastA2);
        assert_eq!(disp.framebuffer()[15 * 100 + 10], 0x33);
        assert_eq!(disp.history.len(), 1);
    }
}
